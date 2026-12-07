//! Shared geometry, clump lighting/rasterizing, and Lua helpers for legacy modules.

use crate::api::{err, points};
use crate::draw_outline::outline_path;
use mlua::{Lua, Result, Table, Value};
use paint::noise::Fbm;
use paint::{Frame, Mask, smoothstep};
use rayon::prelude::*;
use std::collections::HashMap;
use std::f32::consts::TAU;

pub type P = (f32, f32);
pub type V3 = [f32; 3];

#[inline] pub fn add3(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
#[inline] pub fn sub3(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
#[inline] pub fn mul3(a: V3, k: f32) -> V3 { [a[0] * k, a[1] * k, a[2] * k] }
#[inline] pub fn fma3(a: V3, b: V3, t: f32) -> V3 { [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t] }
#[inline] pub fn dot3(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
#[inline] pub fn cross3(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
#[inline] pub fn len3(a: V3) -> f32 { dot3(a, a).sqrt() }
#[inline] pub fn unit3(a: V3) -> V3 { let l = len3(a).max(1e-6); mul3(a, 1.0 / l) }
#[inline] pub fn basis3(d: V3) -> (V3, V3) {
    let h = if d[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = unit3(cross3(d, h));
    (u, unit3(cross3(d, u)))
}

#[inline] pub fn dist2(a: P, b: P) -> f32 { ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() }
#[inline] pub fn norm2(v: P) -> P { let d = (v.0 * v.0 + v.1 * v.1).sqrt().max(1e-6); (v.0 / d, v.1 / d) }

#[inline]
pub fn seg_dist(p: P, a: P, b: P) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-9 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (((p.0 - a.0 - dx * t).powi(2) + (p.1 - a.1 - dy * t).powi(2)).sqrt(), t)
}

pub fn inside_poly(poly: &[P], x: f32, y: f32) -> bool {
    let (n, mut c) = (poly.len(), false);
    let mut j = n - 1;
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

pub fn poly_spans(poly: &[P], y: f32) -> Vec<(f32, f32)> {
    let n = poly.len();
    let mut xs = Vec::new();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 <= y && b.1 > y) || (b.1 <= y && a.1 > y) {
            xs.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
        }
    }
    xs.sort_by(f32::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

pub fn poly_span(poly: &[P], y: f32) -> Option<(f32, f32)> {
    let n = poly.len();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 <= y && b.1 > y) || (b.1 <= y && a.1 > y) {
            let x = a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0);
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (hi > lo).then_some((lo, hi))
}

pub fn bounds_of(pts: &[P]) -> (f32, f32, f32, f32) {
    pts.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
}

// ---- shared clump rasterization & O(N) spatial-grid lighting

#[derive(Clone, Copy)]
pub struct ClumpGeom {
    pub at: P,
    pub z: f32,
    pub r: f32,
    pub squash: f32,
    pub tilt: f32,
    pub fill: f32,
    pub lit: f32,
}

#[derive(Clone, Copy)]
pub struct ClumpStyle {
    pub ragged: f32,
    pub lobe_amp: f32,
    pub lo: f32,
    pub hi: f32,
    pub box_pad: f32,
    pub leaf_period: f32,
    pub mask_lo: f32,
    pub mask_hi: f32,
    pub local_base: f32,
    pub local_amp: f32,
    pub rotated_uv: bool,
    pub seed: u64,
}

fn clump_cover(c: &ClumpGeom, k: usize, st: &ClumpStyle, x: f32, y: f32) -> (f32, f32, f32) {
    let (dx, dy) = (x - c.at.0, y - c.at.1);
    let (ct, stt) = (c.tilt.cos(), c.tilt.sin());
    let u = (dx * ct + dy * stt) / c.r;
    let v = (-dx * stt + dy * ct) / (c.r * c.squash);
    let d = (u * u + v * v).sqrt();
    let th = v.atan2(u);
    let h = paint::rng::hash2(k as i64, 17, st.seed);
    let h2 = paint::rng::hash2(k as i64, 29, st.seed);
    let lobe = 1.0 + st.ragged * st.lobe_amp * (0.6 * (3.0 * th + h * TAU).sin() + 0.4 * (5.0 * th + h2 * TAU).sin());
    let cov = 1.0 - smoothstep(lobe * st.lo, lobe * st.hi, d);
    if st.rotated_uv { (cov, u, v) } else { (cov, dx / c.r, dy / (c.r * c.squash)) }
}

fn clump_px_box(f: &Frame, c: &ClumpGeom, pad: f32) -> Option<(usize, usize, usize, usize)> {
    let rr = c.r * c.squash.max(1.0) * pad;
    let x0 = (((c.at.0 - rr) * f.scale).floor() as isize - f.x0 as isize).max(0);
    let y0 = (((c.at.1 - rr) * f.scale).floor() as isize - f.y0 as isize).max(0);
    let x1 = (((c.at.0 + rr) * f.scale).ceil() as isize - f.x0 as isize).min(f.w as isize - 1);
    let y1 = (((c.at.1 + rr) * f.scale).ceil() as isize - f.y0 as isize).min(f.h as isize - 1);
    (x1 >= x0 && y1 >= y0).then_some((x0 as usize, y0 as usize, x1 as usize, y1 as usize))
}

pub fn raster_clumps_mask(f: Frame, clumps: &[ClumpGeom], st: &ClumpStyle, pick: impl Fn(usize) -> bool) -> Mask {
    let mut cov = vec![0.0f32; f.w * f.h];
    for (k, c) in clumps.iter().enumerate() {
        if !pick(k) { continue; }
        let Some((x0, y0, x1, y1)) = clump_px_box(&f, c, st.box_pad) else { continue };
        for py in y0..=y1 {
            let y = (py + f.y0) as f32 / f.scale + 0.5 / f.scale;
            for px in x0..=x1 {
                let x = (px + f.x0) as f32 / f.scale + 0.5 / f.scale;
                let (cv, _, _) = clump_cover(c, k, st, x, y);
                if cv > 0.0 {
                    let i = py * f.w + px;
                    cov[i] = 1.0 - (1.0 - cov[i]) * (1.0 - cv * c.fill);
                }
            }
        }
    }
    let leaf = Fbm::new(st.seed as u32 ^ 0x1eaf, 3, st.leaf_period.max(0.5));
    let inv = 1.0 / f.scale;
    let data = cov.par_iter().enumerate().map(|(i, &c)| {
        if c <= 0.0 { return 0.0; }
        let (x, y) = (((i % f.w) + f.x0) as f32 * inv, ((i / f.w) + f.y0) as f32 * inv);
        smoothstep(st.mask_lo, st.mask_hi, c + 0.35 * leaf.get(x, y))
    }).collect();
    Mask { f, data }
}

pub fn raster_clumps_light(f: Frame, clumps: &[ClumpGeom], order: &[usize], sun: V3, st: &ClumpStyle, mask: &Mask) -> Mask {
    let mut val = vec![0.0f32; f.w * f.h];
    let mut cov = vec![0.0f32; f.w * f.h];
    for &k in order {
        let c = &clumps[k];
        if c.fill <= 0.0 { continue; }
        let Some((x0, y0, x1, y1)) = clump_px_box(&f, c, st.box_pad) else { continue };
        for py in y0..=y1 {
            let y = (py + f.y0) as f32 / f.scale + 0.5 / f.scale;
            for px in x0..=x1 {
                let x = (px + f.x0) as f32 / f.scale + 0.5 / f.scale;
                let (cv, u, v) = clump_cover(c, k, st, x, y);
                let a = c.fill * smoothstep(0.4, 0.6, cv);
                if a > 0.0 {
                    let w = (1.0 - u * u - v * v).max(0.0).sqrt();
                    let local = (u * sun[0] + v * sun[1] + w * sun[2]).clamp(-1.0, 1.0);
                    let i = py * f.w + px;
                    val[i] = val[i] * (1.0 - a) + a * (c.lit * (st.local_base + st.local_amp * local)).clamp(0.0, 1.0);
                    cov[i] = cov[i] * (1.0 - a) + a;
                }
            }
        }
    }
    for (v, c) in val.iter_mut().zip(&cov) { if *c > 0.0 { *v /= *c; } }
    Mask { f, data: val }.mul(mask)
}

pub struct LightSpec {
    pub cell: f32,
    pub t_min: f32,
    pub perp2_k: f32,
    pub shade_k: f32,
    pub facing_pow: f32,
    pub outer_lo: f32,
    pub outer_hi: f32,
    pub outer_base: f32,
    pub shade_att: f32,
}

/// O(N) spatial-grid lighting for leaf clumps along the sun direction.
pub fn light_clumps(pos: &[V3], radii: &[f32], fills: &[f32], s: V3, center: V3, half: V3, sp: &LightSpec) -> Vec<(f32, f32)> {
    let n = pos.len();
    if n == 0 { return vec![]; }
    let (u, v) = basis3(s);
    let cell = sp.cell.max(1e-3);
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, &p) in pos.iter().enumerate() {
        grid.entry(((dot3(p, u) / cell).floor() as i32, (dot3(p, v) / cell).floor() as i32)).or_default().push(i);
    }
    (0..n).map(|i| {
        let p = pos[i];
        let (ku, kv) = ((dot3(p, u) / cell).floor() as i32, (dot3(p, v) / cell).floor() as i32);
        let mut through = 1.0f32;
        for gu in ku - 1..=ku + 1 {
            for gv in kv - 1..=kv + 1 {
                let Some(list) = grid.get(&(gu, gv)) else { continue };
                for &j in list {
                    if j == i { continue; }
                    let dd = sub3(pos[j], p);
                    let t = dot3(dd, s);
                    if t <= sp.t_min * radii[i] { continue; }
                    let perp2 = dot3(dd, dd) - t * t;
                    if perp2 < radii[j] * radii[j] * sp.perp2_k {
                        through *= 1.0 - sp.shade_k * fills[j];
                    }
                }
            }
        }
        let q = [(p[0] - center[0]) / half[0], (p[1] - center[1]) / half[1], (p[2] - center[2]) / half[2]];
        let m = len3(q).max(1e-6);
        let facing = 0.5 + 0.5 * dot3(q, s) / m;
        let outer = smoothstep(sp.outer_lo, sp.outer_hi, m);
        let shade = 1.0 - through;
        let lit = (facing.powf(sp.facing_pow) * (sp.outer_base + (1.0 - sp.outer_base) * outer) * (1.0 - sp.shade_att * shade)).clamp(0.0, 1.0);
        (lit, shade)
    }).collect()
}

// ---- shared Lua helpers

pub fn pt(lua: &Lua, p: P) -> Result<Table> { lua.create_sequence_from([p.0, p.1]) }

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
        Value::Number(n) => (n as f32, dflt.1),
        Value::Integer(n) => (n as f32, dflt.1),
        v => return err(format!("{k}: want {{lo, hi}}, got {}", v.type_name())),
    })
}

pub fn sun_vec(o: &Table) -> Result<V3> {
    Ok(match o.get::<Value>("sun")? {
        Value::Nil => [-0.55, -0.75, 0.35],
        Value::Table(t) => [t.get::<Option<f32>>(1)?.unwrap_or(-0.55), t.get::<Option<f32>>(2)?.unwrap_or(-0.75), t.get::<Option<f32>>(3)?.unwrap_or(0.35)],
        Value::UserData(u) => match u.borrow::<crate::world::WorldU>() {
            Ok(w) => {
                let d = if w.w.sun.up() { w.w.sun.dir() } else { w.w.sun.glow_dir() };
                [d[0], -d[1], -d[2]]
            }
            Err(_) => return err("sun: want {x, y, z} (toward the sun: x right, y down, z to you) or a world{}"),
        },
        v => return err(format!("sun: want {{x, y, z}} or a world{{}}, got {}", v.type_name())),
    })
}
