//! Shared geometry, clump lighting/rasterizing, and Lua helpers for legacy modules.

use crate::api::{err, points};
use crate::draw_outline::outline_path;
use mlua::{Lua, Result, Table, Value};
use paint::noise::Fbm;
use paint::{Frame, Mask, smoothstep};
use rayon::prelude::*;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

pub type P = (f32, f32);
pub type V3 = [f32; 3];

#[inline] pub fn add3(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
#[inline] pub fn sub3(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
#[inline] pub fn mul3(a: V3, k: f32) -> V3 { [a[0] * k, a[1] * k, a[2] * k] }
#[inline] pub fn fma3(a: V3, b: V3, t: f32) -> V3 { [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t] }
#[inline] pub fn lerp3(a: V3, b: V3, t: f32) -> V3 { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t] }
#[inline] pub fn dot3(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
#[inline] pub fn cross3(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
#[inline] pub fn len3(a: V3) -> f32 { dot3(a, a).sqrt() }
#[inline] pub fn unit3(a: V3) -> V3 { mul3(a, 1.0 / len3(a).max(1e-6)) }
#[inline] pub fn basis3(d: V3) -> (V3, V3) {
    let u = unit3(cross3(d, if d[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
    (u, unit3(cross3(d, u)))
}

#[inline] pub fn dist2_sq(a: P, b: P) -> f32 { (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) }
#[inline] pub fn dist2(a: P, b: P) -> f32 { dist2_sq(a, b).sqrt() }
#[inline] pub fn norm2(v: P) -> P { let d = (v.0 * v.0 + v.1 * v.1).sqrt().max(1e-6); (v.0 / d, v.1 / d) }
#[inline] pub fn lerp2(a: P, b: P, t: f32) -> P { (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) }
#[inline] pub fn wrap_half_pi(a: f32) -> f32 { if a > PI * 0.5 { a - PI } else if a < -PI * 0.5 { a + PI } else { a } }

#[inline]
pub fn seg_dist(p: P, a: P, b: P) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-9 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (((p.0 - a.0 - dx * t).powi(2) + (p.1 - a.1 - dy * t).powi(2)).sqrt(), t)
}

pub fn inside_poly(poly: &[P], x: f32, y: f32) -> bool {
    let (n, mut c, mut j) = (poly.len(), false, poly.len() - 1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 { c = !c; }
        j = i;
    }
    c
}

pub fn edge_dist(poly: &[P], x: f32, y: f32) -> f32 {
    let n = poly.len();
    (0..n).map(|i| seg_dist((x, y), poly[i], poly[(i + 1) % n]).0).fold(f32::MAX, f32::min)
}

#[inline]
fn poly_crossings(poly: &[P], y: f32, mut f: impl FnMut(f32)) {
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 <= y && b.1 > y) || (b.1 <= y && a.1 > y) { f(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0)); }
    }
}

pub fn poly_spans(poly: &[P], y: f32) -> Vec<(f32, f32)> {
    let mut xs = Vec::new();
    poly_crossings(poly, y, |x| xs.push(x));
    xs.sort_by(f32::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

pub fn poly_span(poly: &[P], y: f32) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    poly_crossings(poly, y, |x| { lo = lo.min(x); hi = hi.max(x); });
    (hi > lo).then_some((lo, hi))
}

#[inline] pub fn expand_bounds(b: (f32, f32, f32, f32), p: P, rx: f32, ry: f32) -> (f32, f32, f32, f32) {
    (b.0.min(p.0 - rx), b.1.min(p.1 - ry), b.2.max(p.0 + rx), b.3.max(p.1 + ry))
}

pub fn bounds_of(pts: &[P]) -> (f32, f32, f32, f32) {
    pts.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, &p| expand_bounds(b, p, 0.0, 0.0))
}

#[inline]
pub fn bilinear<T: Copy>(v: &[T], x0: f32, y0: f32, cell: f32, nx: usize, ny: usize, x: f32, y: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    let (u, w) = (((x - x0) / cell).clamp(0.0, (nx - 1) as f32 - 1e-3), ((y - y0) / cell).clamp(0.0, (ny - 1) as f32 - 1e-3));
    let ((i, j), (fu, fw)) = ((u as usize, w as usize), (u - u.floor(), w - w.floor()));
    let at = |i: usize, j: usize| v[j * nx + i];
    lerp(lerp(at(i, j), at(i + 1, j), fu), lerp(at(i, j + 1), at(i + 1, j + 1), fu), fw)
}

// ---- shared clump rasterization & O(N) spatial-grid lighting

#[derive(Clone, Copy)]
pub struct ClumpGeom { pub at: P, pub z: f32, pub r: f32, pub squash: f32, pub tilt: f32, pub fill: f32, pub lit: f32 }

#[derive(Clone, Copy)]
pub struct ClumpStyle {
    pub ragged: f32, pub lobe_amp: f32, pub lo: f32, pub hi: f32, pub box_pad: f32,
    pub leaf_period: f32, pub mask_lo: f32, pub mask_hi: f32,
    pub local_base: f32, pub local_amp: f32, pub rotated_uv: bool, pub seed: u64,
}

#[inline]
fn for_clump_px(f: &Frame, c: &ClumpGeom, k: usize, st: &ClumpStyle, mut body: impl FnMut(usize, f32, f32, f32)) {
    let rr = c.r * c.squash.max(1.0) * st.box_pad;
    let x0 = (((c.at.0 - rr) * f.scale).floor() as isize - f.x0 as isize).max(0);
    let y0 = (((c.at.1 - rr) * f.scale).floor() as isize - f.y0 as isize).max(0);
    let x1 = (((c.at.0 + rr) * f.scale).ceil() as isize - f.x0 as isize).min(f.w as isize - 1);
    let y1 = (((c.at.1 + rr) * f.scale).ceil() as isize - f.y0 as isize).min(f.h as isize - 1);
    if x1 < x0 || y1 < y0 { return; }
    let ((stt, ct), h, h2) = (c.tilt.sin_cos(), paint::rng::hash2(k as i64, 17, st.seed), paint::rng::hash2(k as i64, 29, st.seed));
    for py in y0 as usize..=y1 as usize {
        let y = (py + f.y0) as f32 / f.scale + 0.5 / f.scale;
        let dy = y - c.at.1;
        for px in x0 as usize..=x1 as usize {
            let dx = (px + f.x0) as f32 / f.scale + 0.5 / f.scale - c.at.0;
            let (u, v) = ((dx * ct + dy * stt) / c.r, (-dx * stt + dy * ct) / (c.r * c.squash));
            let (d, th) = ((u * u + v * v).sqrt(), v.atan2(u));
            let lobe = 1.0 + st.ragged * st.lobe_amp * (0.6 * (3.0 * th + h * TAU).sin() + 0.4 * (5.0 * th + h2 * TAU).sin());
            let cov = 1.0 - smoothstep(lobe * st.lo, lobe * st.hi, d);
            let (ru, rv) = if st.rotated_uv { (u, v) } else { (dx / c.r, dy / (c.r * c.squash)) };
            body(py * f.w + px, cov, ru, rv);
        }
    }
}

pub fn raster_clumps_mask(f: Frame, clumps: &[ClumpGeom], st: &ClumpStyle, pick: impl Fn(usize) -> bool) -> Mask {
    let mut cov = vec![0.0f32; f.w * f.h];
    for (k, c) in clumps.iter().enumerate() {
        if !pick(k) { continue; }
        for_clump_px(&f, c, k, st, |i, cv, _, _| if cv > 0.0 { cov[i] = 1.0 - (1.0 - cov[i]) * (1.0 - cv * c.fill); });
    }
    let (leaf, inv) = (Fbm::new(st.seed as u32 ^ 0x1eaf, 3, st.leaf_period.max(0.5)), 1.0 / f.scale);
    let data = cov.par_iter().enumerate().map(|(i, &c)| {
        if c <= 0.0 { return 0.0; }
        let (x, y) = (((i % f.w) + f.x0) as f32 * inv, ((i / f.w) + f.y0) as f32 * inv);
        smoothstep(st.mask_lo, st.mask_hi, c + 0.35 * leaf.get(x, y))
    }).collect();
    Mask { f, data }
}

pub fn raster_clumps_lit(f: Frame, clumps: &[ClumpGeom], sort_z: bool, sun: V3, st: &ClumpStyle) -> Mask {
    let mut order: Vec<usize> = (0..clumps.len()).collect();
    if sort_z { order.sort_by(|&a, &b| clumps[a].z.total_cmp(&clumps[b].z)); }
    let (mask, mut val, mut cov) = (raster_clumps_mask(f, clumps, st, |_| true), vec![0.0f32; f.w * f.h], vec![0.0f32; f.w * f.h]);
    for &k in &order {
        let c = &clumps[k];
        if c.fill <= 0.0 { continue; }
        for_clump_px(&f, c, k, st, |i, cv, u, v| {
            let a = c.fill * smoothstep(0.4, 0.6, cv);
            if a > 0.0 {
                let local = (u * sun[0] + v * sun[1] + (1.0 - u * u - v * v).max(0.0).sqrt() * sun[2]).clamp(-1.0, 1.0);
                val[i] = val[i] * (1.0 - a) + a * (c.lit * (st.local_base + st.local_amp * local)).clamp(0.0, 1.0);
                cov[i] = cov[i] * (1.0 - a) + a;
            }
        });
    }
    for (v, c) in val.iter_mut().zip(&cov) { if *c > 0.0 { *v /= *c; } }
    Mask { f, data: val }.mul(&mask)
}

pub struct LightSpec {
    pub cell: f32, pub t_min: f32, pub perp2_k: f32, pub shade_k: f32,
    pub facing_pow: f32, pub outer_lo: f32, pub outer_hi: f32, pub outer_base: f32, pub shade_att: f32,
}

/// O(N) spatial-grid lighting for leaf clumps along the sun direction.
pub fn light_clumps(clumps: &[ClumpGeom], s: V3, center: V3, half: V3, sp: &LightSpec) -> Vec<(f32, f32)> {
    if clumps.is_empty() { return vec![]; }
    let ((u, v), cell) = (basis3(s), sp.cell.max(1e-3));
    let pos = |c: &ClumpGeom| [c.at.0, c.at.1, c.z];
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, c) in clumps.iter().enumerate() {
        let p = pos(c);
        grid.entry(((dot3(p, u) / cell).floor() as i32, (dot3(p, v) / cell).floor() as i32)).or_default().push(i);
    }
    clumps.iter().enumerate().map(|(i, ci)| {
        let p = pos(ci);
        let (ku, kv, mut through) = ((dot3(p, u) / cell).floor() as i32, (dot3(p, v) / cell).floor() as i32, 1.0f32);
        for gu in ku - 1..=ku + 1 {
            for gv in kv - 1..=kv + 1 {
                if let Some(list) = grid.get(&(gu, gv)) {
                    for &j in list {
                        if j == i { continue; }
                        let (cj, dd) = (&clumps[j], sub3(pos(&clumps[j]), p));
                        let t = dot3(dd, s);
                        if t > sp.t_min * ci.r && dot3(dd, dd) - t * t < cj.r * cj.r * sp.perp2_k { through *= 1.0 - sp.shade_k * cj.fill; }
                    }
                }
            }
        }
        let q = [(p[0] - center[0]) / half[0], (p[1] - center[1]) / half[1], (p[2] - center[2]) / half[2]];
        let m = len3(q).max(1e-6);
        let (facing, outer, shade) = (0.5 + 0.5 * dot3(q, s) / m, smoothstep(sp.outer_lo, sp.outer_hi, m), 1.0 - through);
        ((facing.powf(sp.facing_pow) * (sp.outer_base + (1.0 - sp.outer_base) * outer) * (1.0 - sp.shade_att * shade)).clamp(0.0, 1.0), shade)
    }).collect()
}

// ---- shared Lua helpers

pub fn pt(lua: &Lua, p: P) -> Result<Table> { lua.create_sequence_from([p.0, p.1]) }
pub fn bounds_tbl(lua: &Lua, b: (f32, f32, f32, f32)) -> Result<Table> { lua.create_sequence_from([b.0, b.1, b.2, b.3]) }
pub fn seq_f32(lua: &Lua, v: &[f32]) -> Result<Table> { lua.create_sequence_from(v.iter().copied()) }
pub fn set_f32s(t: &Table, kvs: &[(&str, f32)]) -> Result<()> { for &(k, v) in kvs { t.set(k, v)?; } Ok(()) }

pub fn pts_table(lua: &Lua, pts: &[P]) -> Result<Table> {
    let t = lua.create_table_with_capacity(pts.len(), 0)?;
    for (i, &p) in pts.iter().enumerate() { t.raw_set(i + 1, pt(lua, p)?)?; }
    Ok(t)
}

pub fn line_of(v: &Value, what: &str) -> Result<Vec<P>> {
    match v {
        Value::UserData(u) => outline_path(u).map(|(p, _)| p).ok_or_else(|| mlua::Error::runtime(format!("{what}: want an outline{{}} or points {{{{x, y}}, ...}}"))),
        Value::Table(_) => points(v),
        Value::Nil => err(format!("{what}: missing")),
        o => err(format!("{what}: want an outline{{}} or points, got {}", o.type_name())),
    }
}

pub fn range_of(o: &Table, k: &str, dflt: (f32, f32)) -> Result<(f32, f32)> {
    Ok(match o.get::<Value>(k)? {
        Value::Nil => dflt,
        Value::Table(t) => (t.get::<Option<f32>>(1)?.unwrap_or(dflt.0), t.get::<Option<f32>>(2)?.unwrap_or(dflt.1)),
        Value::Number(n) => (n as f32, dflt.1), Value::Integer(n) => (n as f32, dflt.1),
        v => return err(format!("{k}: want {{lo, hi}}, got {}", v.type_name())),
    })
}

pub fn sun_vec(o: &Table) -> Result<V3> {
    Ok(match o.get::<Value>("sun")? {
        Value::Nil => [-0.55, -0.75, 0.35],
        Value::Table(t) => [t.get::<Option<f32>>(1)?.unwrap_or(-0.55), t.get::<Option<f32>>(2)?.unwrap_or(-0.75), t.get::<Option<f32>>(3)?.unwrap_or(0.35)],
        Value::UserData(u) => match u.borrow::<crate::world::WorldU>() {
            Ok(w) => { let d = if w.w.sun.up() { w.w.sun.dir() } else { w.w.sun.glow_dir() }; [d[0], -d[1], -d[2]] }
            Err(_) => return err("sun: want {x, y, z} (toward the sun: x right, y down, z to you) or a world{}"),
        },
        v => return err(format!("sun: want {{x, y, z}} or a world{{}}, got {}", v.type_name())),
    })
}
