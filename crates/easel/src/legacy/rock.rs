//! Legacy rocks inferred from a drawn outline and optional crack/plane lines.

#![allow(dead_code)]

use super::geom::{P, bounds_of, edge_dist, inside_poly, seg_dist};
use paint::form::{Light, Shade, V3, fall_angle, unit};
use paint::noise::Fbm;
use paint::path::{arclen, length};
use paint::{Frame, Mask, Rng, Shape, smoothstep};
use rayon::prelude::*;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RockKind { Granite, Sandstone, Chalk }
impl RockKind {
    pub fn named(s: &str) -> Option<RockKind> {
        Some(match s { "granite" | "erratic" => RockKind::Granite, "sandstone" => RockKind::Sandstone, "chalk" => RockKind::Chalk, _ => return None })
    }
    pub fn name(self) -> &'static str { match self { RockKind::Granite => "granite", RockKind::Sandstone => "sandstone", RockKind::Chalk => "chalk" } }
}

#[derive(Clone, Debug)]
pub struct RockSpec {
    pub kind: RockKind, pub round: f32, pub facets: usize, pub profile: f32, pub sink: (f32, f32),
    pub tilt: (f32, f32), pub bulge: f32, pub bed: f32, pub bed_tilt: f32, pub bed_recess: f32,
    pub crack_depth: f32, pub crack_width: f32, pub joints: f32, pub lumps: f32, pub grain: f32,
    pub flutes: f32, pub ground: f32,
}

impl RockSpec {
    pub fn granite() -> Self { RockSpec { kind: RockKind::Granite, round: 0.035, facets: 13, profile: 2.2, sink: (0.12, 0.3), tilt: (0.4, 1.1), bulge: 0.8, bed: 0.0, bed_tilt: 0.0, bed_recess: 0.0, crack_depth: 0.1, crack_width: 2.0, joints: 0.6, lumps: 0.06, grain: 0.005, flutes: 0.0, ground: 4.0 } }
    pub fn sandstone() -> Self { RockSpec { kind: RockKind::Sandstone, round: 0.025, facets: 6, profile: 4.0, sink: (0.03, 0.09), tilt: (0.1, 0.4), bulge: 0.6, bed: -1.0, bed_tilt: 0.03, bed_recess: 0.26, crack_depth: 0.16, crack_width: 2.4, joints: 0.9, lumps: 0.015, grain: 0.008, ..Self::granite() } }
    pub fn chalk() -> Self { RockSpec { kind: RockKind::Chalk, round: 0.03, facets: 6, profile: 3.5, sink: (0.03, 0.09), tilt: (0.1, 0.4), bulge: 0.55, crack_width: 1.8, joints: 0.4, lumps: 0.02, grain: 0.006, flutes: 0.02, ..Self::granite() } }
    pub fn of(kind: RockKind) -> Self { match kind { RockKind::Granite => Self::granite(), RockKind::Sandstone => Self::sandstone(), RockKind::Chalk => Self::chalk() } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaneKind { Rim, Face, Fracture }
impl PlaneKind { pub fn name(self) -> &'static str { match self { PlaneKind::Rim => "rim", PlaneKind::Face => "face", PlaneKind::Fracture => "fracture" } } }

#[derive(Clone, Debug)]
pub struct Plane { pub kind: PlaneKind, pub at: P, pub h: f32, pub g: P, pub n: V3 }
impl Plane {
    fn new(kind: PlaneKind, at: P, h: f32, g: P) -> Plane { Plane { kind, at, h, g, n: unit([g.0, g.1, 1.0]) } }
    #[inline] fn z(&self, x: f32, y: f32) -> f32 { self.h - self.g.0 * (x - self.at.0) - self.g.1 * (y - self.at.1) }
}

#[derive(Clone, Debug)]
pub struct Seam { pub pts: Vec<P>, pub crack: bool, pub grown: bool, cum: Vec<f32> }
impl Seam { fn new(pts: Vec<P>, crack: bool, grown: bool) -> Self { let cum = arclen(&pts); Seam { pts, crack, grown, cum } } }

pub struct Rock {
    pub kind: RockKind, pub outline: Vec<P>, pub seams: Vec<Seam>, pub planes: Vec<Plane>, pub light: Light,
    pub r: f32, pub bounds: (f32, f32, f32, f32), pub base: f32, pub foot: Vec<P>, pub tops: Vec<P>,
    bed: f32, bed_tilt: f32, bed_y0: f32, beds: Vec<f32>,
    x0: f32, y0: f32, step: f32, nx: usize, ny: usize,
    inside: Vec<bool>, h: Vec<f32>, n: Vec<V3>, facet: Vec<u16>, crack: Vec<f32>, ao: Vec<f32>, cast: Vec<f32>,
    gx0: f32, gy0: f32, gstep: f32, gnx: usize, gny: usize, gcast: Vec<f32>, hmin: f32, seed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct RockSample { pub n: V3, pub z: f32, pub plane: usize, pub shade: Shade, pub ao: f32, pub crack: f32 }
impl RockSample {
    pub fn value(&self) -> f32 { (self.shade.value * (1.0 - 0.65 * self.ao)).clamp(0.0, 1.0) }
    pub fn up(&self) -> f32 { (-self.n[1]).clamp(0.0, 1.0) }
    pub fn core(&self) -> f32 {
        let past = smoothstep(0.06, -0.04, self.shade.turn) * smoothstep(-0.55, -0.12, self.shade.turn);
        let cast = smoothstep(0.3, 0.8, self.shade.cast) * smoothstep(0.02, -0.1, -self.shade.turn) * 0.6;
        (past.max(cast) * (1.0 - smoothstep(0.08, 0.4, self.shade.bounce))).clamp(0.0, 1.0)
    }
    pub fn reflected(&self) -> f32 { (1.0 - self.shade.lit(0.12)) * smoothstep(0.25, 0.65, self.shade.bounce) * (1.0 - 0.7 * self.ao) }
}

fn near_line(l: &[P], cum: &[f32], x: f32, y: f32) -> (f32, f32, f32, P) {
    let (mut best, total) = ((f32::MAX, 0.0, 0.0, (1.0, 0.0)), cum.last().copied().unwrap_or(1.0).max(1e-6));
    for i in 0..l.len().saturating_sub(1) {
        let (d, t) = seg_dist((x, y), l[i], l[i + 1]);
        if d < best.0 {
            let (dx, dy) = (l[i + 1].0 - l[i].0, l[i + 1].1 - l[i].1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            best = (d, (cum[i] + t * len) / total, (dx * (y - l[i].1) - dy * (x - l[i].0)).signum(), (dx / len, dy / len));
        }
    }
    best
}

fn resample_closed(p: &[P], n: usize) -> Vec<P> {
    let mut l = p.to_vec(); l.push(p[0]);
    let c = arclen(&l);
    let total = *c.last().unwrap();
    let (mut out, mut k) = (Vec::with_capacity(n), 0);
    for i in 0..n {
        let s = total * i as f32 / n as f32;
        while k + 1 < c.len() - 1 && c[k + 1] < s { k += 1; }
        let t = ((s - c[k]) / (c[k + 1] - c[k]).max(1e-6)).clamp(0.0, 1.0);
        out.push((l[k].0 + (l[k + 1].0 - l[k].0) * t, l[k].1 + (l[k + 1].1 - l[k].1) * t));
    }
    out
}

fn find_corners(p: &[P], w: usize, min_turn: f32, given: &[P]) -> Vec<usize> {
    let n = p.len();
    let dir = |a: P, b: P| (b.1 - a.1).atan2(b.0 - a.0);
    let turn: Vec<f32> = (0..n).map(|i| {
        let mut d = dir(p[i], p[(i + w) % n]) - dir(p[(i + n - w) % n], p[i]);
        while d > PI { d -= 2.0 * PI; }
        while d < -PI { d += 2.0 * PI; }
        d.abs()
    }).collect();
    let mut out: Vec<usize> = (0..n).filter(|&i| turn[i] > min_turn && (1..=w / 2 + 1).all(|k| turn[i] >= turn[(i + k) % n] && turn[i] >= turn[(i + n - k) % n])).collect();
    for g in given {
        if let Some(i) = (0..n).min_by(|&a, &b| ((p[a].0 - g.0).powi(2) + (p[a].1 - g.1).powi(2)).total_cmp(&((p[b].0 - g.0).powi(2) + (p[b].1 - g.1).powi(2)))) { out.push(i); }
    }
    out.sort_unstable(); out.dedup();
    let mut merged: Vec<usize> = Vec::new();
    for i in out {
        if let Some(&l) = merged.last() && i - l < w {
            if turn[i] > turn[l] { *merged.last_mut().unwrap() = i; }
            continue;
        }
        merged.push(i);
    }
    if merged.len() > 1 && merged[0] + n - merged[merged.len() - 1] < w { merged.pop(); }
    merged
}

/// 2-pass separable box blur with O(1) sliding windows along BOTH axes.
fn box_blur(src: &[f32], nx: usize, ny: usize, rad: usize) -> Vec<f32> {
    let (mut a, mut b) = (src.to_vec(), vec![0.0; nx * ny]);
    for _ in 0..2 {
        b.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
            let src_row = &a[j * nx..(j + 1) * nx];
            let (mut acc, mut cnt) = (0.0f32, 0.0f32);
            for &v in &src_row[..(rad + 1).min(nx)] { acc += v; cnt += 1.0; }
            for (i, o) in row.iter_mut().enumerate() {
                *o = acc / cnt;
                if i + rad + 1 < nx { acc += src_row[i + rad + 1]; cnt += 1.0; }
                if i >= rad { acc -= src_row[i - rad]; cnt -= 1.0; }
            }
        });
        let mut c = vec![0.0; nx * ny];
        // O(1) per pixel sliding vertical sum over contiguous rows (cache-friendly!)
        let mut acc = vec![0.0f32; nx];
        let mut cnt = 0.0f32;
        for j in 0..(rad + 1).min(ny) {
            for i in 0..nx { acc[i] += b[j * nx + i]; }
            cnt += 1.0;
        }
        for j in 0..ny {
            let inv = 1.0 / cnt;
            let dst = &mut c[j * nx..(j + 1) * nx];
            for i in 0..nx { dst[i] = acc[i] * inv; }
            if j + rad + 1 < ny {
                let add_row = &b[(j + rad + 1) * nx..(j + rad + 2) * nx];
                for i in 0..nx { acc[i] += add_row[i]; }
                cnt += 1.0;
            }
            if j >= rad {
                let sub_row = &b[(j - rad) * nx..(j - rad + 1) * nx];
                for i in 0..nx { acc[i] -= sub_row[i]; }
                cnt -= 1.0;
            }
        }
        a = c;
    }
    a
}

impl Rock {
    pub fn grow(outline: &[P], corners: &[P], cracks: &[Vec<P>], plane_lines: &[Vec<P>], spec: &RockSpec, light: Light, seed: u64) -> Rock {
        assert!(outline.len() >= 3, "a rock's outline needs at least three points");
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(17));
        let bounds = bounds_of(outline);
        let (bw, bh) = (bounds.2 - bounds.0, bounds.3 - bounds.1);
        let size = bw.max(bh).max(1.0);
        let per = length(&[outline, &outline[..1]].concat()).max(1.0);
        let m = ((per / (size / 160.0)).round() as usize).clamp(48, 480);
        let poly = resample_closed(outline, m);
        let orient = (0..m).map(|i| poly[i].0 * poly[(i + 1) % m].1 - poly[(i + 1) % m].0 * poly[i].1).sum::<f32>().signum();
        let outward = |i: usize, k: usize| -> P {
            let (a, b) = (poly[(i + m - k) % m], poly[(i + k) % m]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-6);
            (dy / l * orient, -dx / l * orient)
        };
        let step = (size / 520.0).clamp(0.25, 1.2);
        let (x0, y0, nx, ny) = (bounds.0 - 2.0 * step, bounds.1 - 2.0 * step, ((bw / step).ceil() as usize) + 5, ((bh / step).ceil() as usize) + 5);
        let at = |i: usize, j: usize| (x0 + i as f32 * step, y0 + j as f32 * step);
        let inside: Vec<bool> = (0..nx * ny).into_par_iter().map(|k| { let (x, y) = at(k % nx, k / nx); inside_poly(&poly, x, y) }).collect();
        let dist: Vec<f32> = (0..nx * ny).into_par_iter().map(|k| if inside[k] { let (x, y) = at(k % nx, k / nx); edge_dist(&poly, x, y) } else { 0.0 }).collect();
        let (mut r, mut center) = (1.0f32, ((bounds.0 + bounds.2) * 0.5, (bounds.1 + bounds.3) * 0.5));
        for (k, &d) in dist.iter().enumerate() { if d > r { r = d; center = at(k % nx, k / nx); } }
        let grid_at = |v: &[f32], x: f32, y: f32| -> f32 {
            let (i, j) = (((x - x0) / step).round() as isize, ((y - y0) / step).round() as isize);
            if i < 0 || j < 0 || i >= nx as isize || j >= ny as isize { 0.0 } else { v[j as usize * nx + i as usize] }
        };
        let d_at = |x: f32, y: f32| grid_at(&dist, x, y);

        let w = (m / 40).max(2);
        let mut cs = find_corners(&poly, w, 0.45, corners);
        if cs.len() < 3 { cs = (0..5).map(|k| k * m / 5).collect(); }
        let max_span = (m as f32 / 7.0) as usize;
        let mut spans = Vec::new();
        for k in 0..cs.len() {
            let (a, b) = (cs[k], cs[(k + 1) % cs.len()]);
            let len = match (b + m - a) % m { 0 => m, l => l };
            let (parts, mut s) = (len.div_ceil(max_span).max(1), a);
            for q in 1..=parts {
                let e = if q == parts { (a + len) % m } else { (a + len * q / parts + (rng.normal() * len as f32 / parts as f32 * 0.12) as usize) % m };
                spans.push((s, e)); s = e;
            }
        }
        let (bulge, pw) = (spec.bulge * r, spec.profile.max(1.2));
        let mass: Vec<f32> = dist.iter().zip(&inside).map(|(&d, &i)| if i { bulge * (1.0 - (1.0 - (d / r).clamp(0.0, 1.0)).powf(pw)).max(0.0).powf(1.0 / pw) } else { 0.0 }).collect();
        let mass_at = |x: f32, y: f32| grid_at(&mass, x, y);
        let (t_lo, t_hi, k_lo, k_hi, half_h) = (spec.tilt.0, spec.tilt.1, spec.sink.0, spec.sink.1, (bh * 0.5).max(1.0));
        let cut = |rng: &mut Rng, kind: PlaneKind, site: P, sink: f32, jitter: f32, bias: P| -> Plane {
            let e = (r * 0.06).max(step * 2.0);
            let gb = ((mass_at(site.0 + e, site.1) - mass_at(site.0 - e, site.1)) / (2.0 * e), (mass_at(site.0, site.1 + e) - mass_at(site.0, site.1 - e)) / (2.0 * e));
            let a = rng.range(0.0, 2.0 * PI);
            let mut g = (-gb.0 + jitter * a.cos() + bias.0, -gb.1 + jitter * a.sin() + bias.1);
            if spec.kind != RockKind::Granite { g.0 *= 0.8; }
            Plane::new(kind, site, mass_at(site.0, site.1) - sink * bulge, g)
        };
        let mut planes = Vec::new();
        for &(a, b) in &spans {
            let len = (b + m - a) % m;
            let mid = (a + len / 2) % m;
            let o = outward(mid, (len / 2).max(1));
            let inset = r * rng.range(0.1, 0.2);
            let site = (poly[mid].0 - o.0 * inset, poly[mid].1 - o.1 * inset);
            if d_at(site.0, site.1) <= 0.0 { continue; }
            let bias = if o.1 > 0.5 { (0.0, 0.4 * t_hi) } else if o.1 < -0.5 { (0.0, -0.3 * t_hi) } else { (0.0, 0.0) };
            let (sink, jit) = (rng.range(k_lo, k_hi) * 0.5, rng.range(t_lo, t_hi) * 0.6);
            planes.push(cut(&mut rng, PlaneKind::Rim, site, sink, jit, bias));
        }
        let (mut sites, mut tries) = (Vec::new(), 0);
        while sites.len() < spec.facets && tries < 600 {
            tries += 1;
            let p = (rng.range(bounds.0, bounds.2), rng.range(bounds.1, bounds.3));
            if d_at(p.0, p.1) < r * 0.3 { continue; }
            if sites.iter().any(|s: &P| ((s.0 - p.0).powi(2) + (s.1 - p.1).powi(2)).sqrt() < r * 0.55 * (1.0 - tries as f32 / 700.0)) { continue; }
            sites.push(p);
        }
        if spec.kind != RockKind::Chalk {
            let top = (center.0 + rng.normal() * r * 0.3, bounds.1 + (center.1 - bounds.1) * 0.5);
            if d_at(top.0, top.1) > r * 0.2 {
                let (lift, sink) = (-rng.range(0.5, 1.0) * t_hi, rng.range(k_lo, k_hi));
                planes.push(cut(&mut rng, PlaneKind::Face, top, sink, t_lo, (0.0, lift)));
            }
        }
        for st in &sites {
            let v = ((st.1 - center.1) / half_h).clamp(-1.0, 1.0);
            let bias = (0.0, if v < 0.0 { 0.6 * v * t_hi } else { 0.3 * v * t_hi });
            let q = rng.f();
            let (sink, jit) = (k_lo + (k_hi - k_lo) * q * q, rng.range(t_lo, t_hi));
            planes.push(cut(&mut rng, PlaneKind::Face, *st, sink, jit, bias));
        }

        let mut seams: Vec<Seam> = cracks.iter().filter(|c| c.len() >= 2).map(|c| Seam::new(c.clone(), true, false))
            .chain(plane_lines.iter().filter(|c| c.len() >= 2).map(|c| Seam::new(c.clone(), false, false))).collect();
        for &c in &cs {
            if !rng.chance(spec.joints) { continue; }
            let (a, b) = (poly[(c + m - w) % m], poly[(c + w) % m]);
            if ((poly[c].0 - a.0) * (b.1 - poly[c].1) - (poly[c].1 - a.1) * (b.0 - poly[c].0)) * orient >= 0.0 { continue; }
            let o = outward(c, w);
            let mut dir = (-o.0, -o.1);
            if spec.kind == RockKind::Sandstone { dir = (dir.0 * 0.35, dir.1 * 0.35 + if poly[c].1 < center.1 { 0.65 } else { -0.65 }); }
            let l = (dir.0 * dir.0 + dir.1 * dir.1).sqrt().max(1e-6);
            dir = (dir.0 / l, dir.1 / l);
            let len = r * rng.range(0.6, 1.3);
            let (mut pts, mut p) = (vec![(poly[c].0 + o.0 * step, poly[c].1 + o.1 * step)], poly[c]);
            for k in 1..=6 {
                let wob = rng.normal() * 0.18;
                p = (p.0 + (dir.0 - dir.1 * wob) * len / 6.0, p.1 + (dir.1 + dir.0 * wob) * len / 6.0);
                if d_at(p.0, p.1) <= 0.0 && k > 1 { break; }
                pts.push(p);
            }
            if pts.len() >= 3 { seams.push(Seam::new(pts, true, true)); }
        }
        if spec.kind == RockKind::Sandstone {
            let k = ((bw / r) * 0.6).round() as usize;
            let kc = k.clamp(1, 4);
            for q in 0..kc {
                let x = bounds.0 + bw * (q as f32 + 0.5 + rng.normal() * 0.15) / kc as f32;
                let (ya, yb) = (bounds.1 + rng.range(0.0, 0.4) * bh, bounds.1 + rng.range(0.6, 1.1) * bh);
                let mut pts = Vec::new();
                for i in 0..=6 {
                    let y = ya + (yb - ya) * i as f32 / 6.0;
                    let px = x + rng.normal() * r * 0.04 + (y - ya) * rng.range(-0.08, 0.08);
                    if d_at(px, y) > 0.0 { pts.push((px, y)); }
                }
                if pts.len() >= 3 { seams.push(Seam::new(pts, true, true)); }
            }
        }
        for sm in &seams {
            let (a, b) = (sm.pts[0], *sm.pts.last().unwrap());
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (nrm, mid) = ((-dy / len, dx / len), sm.pts[sm.pts.len() / 2]);
            for (sgn, k) in [(1.0, rng.range(0.35, 1.0)), (-1.0, rng.range(0.35, 1.0))] {
                let site = (mid.0 + sgn * nrm.0 * r * 0.2, mid.1 + sgn * nrm.1 * r * 0.2);
                if d_at(site.0, site.1) <= r * 0.05 { continue; }
                let sink = rng.range(k_lo, k_hi) * if sm.crack { 1.0 } else { 0.7 };
                planes.push(cut(&mut rng, PlaneKind::Fracture, site, sink, t_lo * 0.5, (sgn * nrm.0 * k * t_hi, sgn * nrm.1 * k * t_hi)));
            }
        }

        struct Groove { pts: Vec<P>, cum: Vec<f32>, bb: (f32, f32, f32, f32), depth: f32, wide: (f32, f32), crevice: f32, ends: (bool, bool) }
        let grooves: Vec<Groove> = seams.iter().filter(|s| s.crack).map(|s| {
            let w0 = (r * rng.range(0.12, 0.3), r * rng.range(0.04, 0.12));
            let wide = if rng.chance(0.5) { w0 } else { (w0.1, w0.0) };
            let pad = wide.0.max(wide.1) + spec.crack_width * 2.0;
            let bb = s.pts.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0 - pad), b.1.min(p.1 - pad), b.2.max(p.0 + pad), b.3.max(p.1 + pad)));
            let (e0, e1) = (s.pts[0], *s.pts.last().unwrap());
            Groove { pts: s.pts.clone(), cum: s.cum.clone(), bb, depth: spec.crack_depth * r * rng.range(0.7, 1.3) * if s.grown { 0.8 } else { 1.0 }, wide, crevice: spec.crack_width * rng.range(0.8, 1.2), ends: (d_at(e0.0, e0.1) > r * 0.08, d_at(e1.0, e1.1) > r * 0.08) }
        }).collect();

        let bed = if spec.bed < 0.0 { (bh / 5.5).max(6.0) } else { spec.bed };
        let bed_y0 = bounds.1 - rng.range(0.0, 1.0) * bed;
        let mut beds = vec![0.0f32];
        if bed > 0.0 {
            let span = bh + bw * spec.bed_tilt.abs() + 4.0 * bed;
            while *beds.last().unwrap() < span { beds.push(beds.last().unwrap() + bed * rng.range(0.55, 1.5)); }
        }
        let bed_recess: Vec<f32> = (0..beds.len()).map(|_| rng.range(0.0, 1.0)).collect();
        let (lumps, grain, wav, flute) = (Fbm::new(seed as u32 ^ 0x51, 3, r * 0.9), Fbm::new(seed as u32 ^ 0x77, 3, (r * 0.08).max(3.0)), Fbm::new(seed as u32 ^ 0x93, 2, r * 1.2), Fbm::new(seed as u32 ^ 0xa1, 3, 1.0));
        let bed_of = |x: f32, y: f32| -> (f32, usize) {
            let v = y - bed_y0 + (x - bounds.0) * spec.bed_tilt.tan() + wav.get(x, y) * bed * 0.18;
            let i = beds.partition_point(|b| *b <= v).max(1) - 1;
            let (b0, b1) = (beds[i], beds[(i + 1).min(beds.len() - 1)].max(beds[i] + 1e-3));
            ((v - b0) / (b1 - b0), i)
        };
        let k_round = (spec.round * r).max(step * 0.5);
        let hs: Vec<(f32, u16, f32)> = (0..nx * ny).into_par_iter().map(|k| {
            if !inside[k] { return (0.0, 0, 0.0); }
            let ((x, y), d) = (at(k % nx, k / nx), dist[k]);
            let (mut best, mut all, mut n_all) = ((f32::MAX, 0usize), [0.0f32; 96], 0usize);
            for (i, p) in planes.iter().enumerate() {
                let v = p.z(x, y);
                if v < best.0 { best = (v, i); }
                if n_all < 96 { all[n_all] = v; n_all += 1; }
            }
            let mut h = best.0 - k_round * all[..n_all].iter().map(|&v| (-(v - best.0) / k_round).exp()).sum::<f32>().ln();
            let (e, lo) = (mass[k], h.min(mass[k]));
            h = lo - k_round * ((-(h - lo) / k_round).exp() + (-(e - lo) / k_round).exp()).ln();
            let mut crack = 0.0f32;
            for g in &grooves {
                if x < g.bb.0 || x > g.bb.2 || y < g.bb.1 || y > g.bb.3 { continue; }
                let (dc, t, side, _) = near_line(&g.pts, &g.cum, x, y);
                let taper = ((if g.ends.0 { smoothstep(0.0, 0.25, t) } else { 1.0 }) * (if g.ends.1 { smoothstep(1.0, 0.75, t) } else { 1.0 })).max(0.08);
                let v = (1.0 - dc / if side > 0.0 { g.wide.0 } else { g.wide.1 }).max(0.0);
                let c = (1.0 - dc / g.crevice).max(0.0);
                h -= taper * (g.depth * v + g.depth * 0.6 * c.powf(1.5));
                crack = crack.max(c.powf(0.7) * taper.sqrt());
            }
            if bed > 0.0 {
                let (u, i) = bed_of(x, y);
                h -= spec.bed_recess * r * (0.25 * (1.0 - u).powi(8) + 0.9 * u.powi(3) + 0.8 * bed_recess[i]) * smoothstep(0.0, r * 0.2, d);
                let joint = (1.0 - (u.min(1.0 - u) * (beds[(i + 1).min(beds.len() - 1)] - beds[i])) / (spec.crack_width * 0.8)).max(0.0);
                crack = crack.max(joint * 0.8 * smoothstep(0.0, r * 0.1, d));
            }
            if spec.flutes > 0.0 {
                let per = (r * 0.16).max(6.0);
                h -= spec.flutes * r * (1.0 - flute.get(x / per, y / (per * 14.0)).abs()).powi(3) * smoothstep(0.0, r * 0.15, d);
            }
            h += spec.lumps * r * lumps.get(x, y) * smoothstep(0.0, r * 0.2, d) + spec.grain * r * grain.get(x, y);
            (h, best.1 as u16, crack)
        }).collect();
        let (h, facet, crack): (Vec<_>, Vec<_>, Vec<_>) = (hs.iter().map(|v| v.0).collect(), hs.iter().map(|v| v.1).collect(), hs.iter().map(|v| v.2).collect());
        let hz = |i: isize, j: isize| -> Option<f32> {
            (i >= 0 && j >= 0 && i < nx as isize && j < ny as isize && inside[j as usize * nx + i as usize]).then(|| h[j as usize * nx + i as usize])
        };
        let diff = |a: Option<f32>, c: f32, b: Option<f32>| match (a, b) { (Some(a), Some(b)) => (b - a) / (2.0 * step), (None, Some(b)) => (b - c) / step, (Some(a), None) => (c - a) / step, _ => 0.0 };
        let n: Vec<V3> = (0..nx * ny).into_par_iter().map(|k| {
            if !inside[k] { return [0.0, 0.0, 1.0]; }
            let ((i, j), c) = (((k % nx) as isize, (k / nx) as isize), h[k]);
            unit([-diff(hz(i - 1, j), c, hz(i + 1, j)), -diff(hz(i, j - 1), c, hz(i, j + 1)), 1.0])
        }).collect();
        let floor = h.iter().zip(&inside).filter(|(_, i)| **i).map(|(v, _)| *v).fold(f32::MAX, f32::min) - r;
        let hf: Vec<f32> = h.iter().zip(&inside).map(|(&v, &i)| if i { v } else { floor }).collect();
        let (b1, b2) = (box_blur(&hf, nx, ny, ((r * 0.05 / step).round() as usize).max(2)), box_blur(&hf, nx, ny, ((r * 0.18 / step).round() as usize).max(3)));
        let ao: Vec<f32> = (0..nx * ny).into_par_iter().map(|k| {
            if !inside[k] { return 0.0; }
            let c1 = (b1[k] - h[k]).max(0.0) / (r * 0.02);
            let c2 = (b2[k] - h[k] - r * 0.04).max(0.0) / (r * 0.08);
            (1.0 - (-(c1 + c2)).exp()).max(crack[k] * 0.7).min(1.0)
        }).collect();
        if bed > 0.0 {
            for bi in 1..beds.len() {
                let (mut run, mut x) = (Vec::new(), bounds.0);
                while x <= bounds.2 {
                    let (mut ya, mut yb) = (bounds.1 - bed, bounds.3 + bed);
                    for _ in 0..24 { let ym = 0.5 * (ya + yb); if bed_of(x, ym).1 >= bi { yb = ym } else { ya = ym } }
                    let y = 0.5 * (ya + yb);
                    if d_at(x, y) > spec.crack_width { run.push((x, y)); }
                    else if run.len() >= 3 { seams.push(Seam::new(std::mem::take(&mut run), true, true)); }
                    else { run.clear(); }
                    x += (r * 0.04).max(step * 2.0);
                }
                if run.len() >= 3 { seams.push(Seam::new(run, true, true)); }
            }
        }
        let foot: Vec<P> = (0..m).filter(|&i| outward(i, w).1 > 0.3 && poly[i].1 > bounds.1 + bh * 0.55).map(|i| poly[i]).collect();
        let tops: Vec<P> = (0..m).filter(|&i| outward(i, w).1 < -0.45).map(|i| poly[i]).collect();
        let mut rock = Rock {
            kind: spec.kind, outline: poly, seams, planes, light, r, bounds, base: bounds.3, foot, tops,
            bed, bed_tilt: spec.bed_tilt, bed_y0, beds, x0, y0, step, nx, ny, inside, h, n, facet, crack, ao,
            cast: vec![], gx0: 0.0, gy0: 0.0, gstep: 1.0, gnx: 0, gny: 0, gcast: vec![], hmin: 0.0, seed,
        };
        rock.relight(light, spec.ground);
        rock
    }

    pub fn relight(&mut self, l: Light, ground: f32) {
        self.light = l;
        let lxy = (l.dir[0] * l.dir[0] + l.dir[1] * l.dir[1]).sqrt();
        if lxy < 1e-3 { self.cast = vec![0.0; self.nx * self.ny]; self.gcast.clear(); return; }
        let (sx, sy, rise) = (l.dir[0] / lxy, l.dir[1] / lxy, l.dir[2] / lxy);
        self.hmin = self.h.iter().zip(&self.inside).filter(|(_, i)| **i).map(|(v, _)| *v).fold(0.0f32, f32::min);
        let (hmax, step, pen) = (self.h.iter().copied().fold(0.0f32, f32::max), self.step, l.penumbra);
        self.cast = (0..self.nx * self.ny).into_par_iter().map(|k| {
            if !self.inside[k] { return 0.0; }
            self.trace(self.x0 + (k % self.nx) as f32 * step, self.y0 + (k / self.nx) as f32 * step, self.h[k] + step * 0.5, sx, sy, rise, hmax, pen, false)
        }).collect();
        let (b, size) = (self.bounds, (self.bounds.2 - self.bounds.0).max(self.bounds.3 - self.bounds.1));
        let reach = if rise > 0.02 { ((hmax - self.hmin) / rise).min(size * 2.5) } else { size * 2.5 };
        let gstep = (step * 2.0).max(0.5);
        let (gx0, gx1, gy0, gy1) = (b.0.min(b.0 - sx * reach) - size * 0.05, b.2.max(b.2 - sx * reach) + size * 0.05, b.1, (b.3 - sy * reach).max(b.3) + size * 0.2);
        let (gnx, gny, base) = (((gx1 - gx0) / gstep).ceil() as usize + 1, ((gy1 - gy0) / gstep).ceil() as usize + 1, self.base);
        self.gcast = (0..gnx * gny).into_par_iter().map(|k| {
            let (x, y) = (gx0 + (k % gnx) as f32 * gstep, gy0 + (k / gnx) as f32 * gstep);
            if self.inside_at(x, y) { 0.0 } else { self.trace(x, y, (y - base) * ground + 0.3, sx, sy, rise, hmax, pen, true) }
        }).collect();
        (self.gx0, self.gy0, self.gstep, self.gnx, self.gny) = (gx0, gy0, gstep, gnx, gny);
    }

    #[allow(clippy::too_many_arguments)]
    fn trace(&self, x: f32, y: f32, z0: f32, sx: f32, sy: f32, rise: f32, hmax: f32, pen: f32, ground: bool) -> f32 {
        let (mut t, mut occl, far) = (self.step * 1.5, 0.0f32, (self.bounds.2 - self.bounds.0) + (self.bounds.3 - self.bounds.1) + 4.0 * hmax.max(1.0));
        while t < far * 2.0 {
            let ray = z0 + rise * t;
            if rise >= 0.0 && ray > if ground { hmax - self.hmin } else { hmax } { break; }
            let (i, j) = ((x + sx * t - self.x0) / self.step, (y + sy * t - self.y0) / self.step);
            if (i < -1.0 && sx <= 0.0) || (j < -1.0 && sy <= 0.0) || (i > self.nx as f32 && sx >= 0.0) || (j > self.ny as f32 && sy >= 0.0) { break; }
            if i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny {
                let k = j as usize * self.nx + i as usize;
                if self.inside[k] {
                    let hq = if ground { self.h[k] - self.hmin } else { self.h[k] };
                    if !ground || ray > -hq {
                        occl = occl.max(0.5 + 0.5 * (hq - ray) / (pen * t + 0.3));
                        if occl >= 1.0 { break; }
                    }
                }
            }
            t += self.step;
        }
        smoothstep(0.0, 1.0, occl)
    }

    fn inside_at(&self, x: f32, y: f32) -> bool {
        let (i, j) = (((x - self.x0) / self.step).round() as isize, ((y - self.y0) / self.step).round() as isize);
        i >= 0 && j >= 0 && (i as usize) < self.nx && (j as usize) < self.ny && self.inside[j as usize * self.nx + i as usize]
    }

    pub fn sample(&self, x: f32, y: f32) -> Option<RockSample> {
        if x < self.x0 || y < self.y0 || x > self.x0 + (self.nx - 1) as f32 * self.step || y > self.y0 + (self.ny - 1) as f32 * self.step { return None; }
        let (fx, fy) = (((x - self.x0) / self.step).clamp(0.0, (self.nx - 1) as f32 - 1e-3), ((y - self.y0) / self.step).clamp(0.0, (self.ny - 1) as f32 - 1e-3));
        let ((i, j), (tx, ty)) = ((fx as usize, fy as usize), (fx - fx.floor(), fy - fy.floor()));
        let (mut acc, mut wsum, mut best) = ([0.0f32; 7], 0.0, (0.0f32, 0usize));
        for (a, b, wgt) in [(i, j, (1.0 - tx) * (1.0 - ty)), (i + 1, j, tx * (1.0 - ty)), (i, j + 1, (1.0 - tx) * ty), (i + 1, j + 1, tx * ty)] {
            let k = b * self.nx + a;
            if !self.inside[k] { continue; }
            let n = self.n[k];
            for (q, v) in [n[0], n[1], n[2], self.h[k], self.ao[k], self.crack[k], self.cast[k]].into_iter().enumerate() { acc[q] += v * wgt; }
            wsum += wgt;
            if wgt > best.0 { best = (wgt, k); }
        }
        if wsum <= 1e-6 { return None; }
        for v in &mut acc { *v /= wsum; }
        let n = unit([acc[0], acc[1], acc[2]]);
        Some(RockSample { n, z: acc[3], plane: self.facet[best.1] as usize, shade: self.light.shade(n, acc[6].clamp(0.0, 1.0)), ao: acc[4], crack: acc[5] })
    }

    fn over(&self, f: Frame, g: impl Fn(&RockSample) -> f32 + Sync) -> Mask {
        let (sil, b) = (self.mask(f), self.bounds);
        let mut m = Mask::from_fn(f, |x, y| if x < b.0 - 1.0 || x > b.2 + 1.0 || y < b.1 - 1.0 || y > b.3 + 1.0 { 0.0 } else { self.sample(x, y).map_or(0.0, |s| g(&s)) });
        for (v, s) in m.data.iter_mut().zip(&sil.data) { *v *= s; }
        m
    }
    pub fn mask(&self, f: Frame) -> Mask { Mask::from_shape(f, Shape::new().poly(&self.outline)) }
    pub fn lit(&self, f: Frame, soft: f32) -> Mask { self.over(f, |s| s.shade.lit(soft) * (1.0 - 0.8 * s.crack)) }
    pub fn shadow(&self, f: Frame, soft: f32) -> Mask { self.over(f, |s| 1.0 - s.shade.lit(soft) * (1.0 - 0.8 * s.crack)) }
    pub fn halftone(&self, f: Frame) -> Mask { self.over(f, |s| smoothstep(0.0, 0.18, s.shade.direct) * smoothstep(0.62, 0.3, s.shade.direct)) }
    pub fn core(&self, f: Frame) -> Mask { self.over(f, |s| s.core()) }
    pub fn reflected(&self, f: Frame) -> Mask { self.over(f, |s| s.reflected()) }
    pub fn value(&self, f: Frame) -> Mask { self.over(f, |s| s.value()) }
    pub fn occlusion(&self, f: Frame) -> Mask { self.over(f, |s| s.ao) }
    pub fn cracks(&self, f: Frame) -> Mask { self.over(f, |s| s.crack) }
    pub fn up(&self, f: Frame, lo: f32, hi: f32) -> Mask { self.over(f, |s| smoothstep(lo, hi, s.up())) }
    pub fn plane(&self, f: Frame, i: usize) -> Mask { self.over(f, |s| if s.plane == i { 1.0 } else { 0.0 }) }
    pub fn arrises(&self, f: Frame, span: f32) -> Mask {
        self.over(f, |_| 1.0).mul(&Mask::from_fn(f, |x, y| if x < self.bounds.0 || x > self.bounds.2 || y < self.bounds.1 || y > self.bounds.3 { 0.0 } else { smoothstep(0.25, 0.7, self.bend(x, y, span)) }))
    }
    pub fn bend(&self, x: f32, y: f32, span: f32) -> f32 {
        let mut best = 0.0f32;
        for (dx, dy) in [(span, 0.0), (0.0, span)] {
            if let (Some(a), Some(b)) = (self.sample(x - dx, y - dy), self.sample(x + dx, y + dy)) {
                let p = [2.0 * dx, 2.0 * dy, b.z - a.z];
                let k = (p[0] * (b.n[0] - a.n[0]) + p[1] * (b.n[1] - a.n[1]) + p[2] * (b.n[2] - a.n[2])) / (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-6);
                if k.abs() > best.abs() { best = k; }
            }
        }
        best
    }
    pub fn contact(&self, f: Frame, inside: f32, outside: f32) -> Mask {
        let foot: Vec<P> = self.foot.iter().step_by((self.foot.len() / 120).max(1)).copied().collect();
        if foot.is_empty() { return Mask::empty(f); }
        let (b, reach, sil) = (self.bounds, inside.max(outside) * 3.0, self.mask(f));
        let mut m = Mask::from_fn(f, |x, y| {
            if x < b.0 - reach || x > b.2 + reach || y < b.1 || y > b.3 + reach { return 0.0; }
            let d = foot.iter().map(|p| ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            if d > reach { 0.0 } else { (-(d / inside.max(0.1))).exp() }
        });
        let mo = Mask::from_fn(f, |x, y| {
            if x < b.0 - reach || x > b.2 + reach || y < b.1 || y > b.3 + reach { return 0.0; }
            let d = foot.iter().filter(|p| y >= p.1 - 1.0).map(|p| ((p.0 - x).powi(2) + ((p.1 - y) * 1.6).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            if d > reach { 0.0 } else { (-(d / outside.max(0.1))).exp() }
        });
        for ((v, s), o) in m.data.iter_mut().zip(&sil.data).zip(&mo.data) { *v = *v * s + o * (1.0 - s); }
        m
    }
    pub fn cast(&self, f: Frame) -> Mask {
        if self.gcast.is_empty() { return Mask::empty(f); }
        let (sil, gx1, gy1) = (self.mask(f), self.gx0 + (self.gnx - 1) as f32 * self.gstep, self.gy0 + (self.gny - 1) as f32 * self.gstep);
        let mut m = Mask::from_fn(f, |x, y| {
            if x < self.gx0 || y < self.gy0 || x > gx1 || y > gy1 { return 0.0; }
            let (fx, fy) = (((x - self.gx0) / self.gstep).min((self.gnx - 1) as f32 - 1e-3), ((y - self.gy0) / self.gstep).min((self.gny - 1) as f32 - 1e-3));
            let ((i, j), (tx, ty)) = ((fx as usize, fy as usize), (fx - fx.floor(), fy - fy.floor()));
            let g = |a: usize, b: usize| self.gcast[b * self.gnx + a];
            (g(i, j) * (1.0 - tx) + g(i + 1, j) * tx) * (1.0 - ty) + (g(i, j + 1) * (1.0 - tx) + g(i + 1, j + 1) * tx) * ty
        });
        for (v, s) in m.data.iter_mut().zip(&sil.data) { *v *= 1.0 - s; }
        m
    }
    pub fn snow(&self, f: Frame, amount: f32, depth: f32, seed: u32) -> Mask {
        let (nz, fine, lo, b, sil) = (Fbm::new(seed ^ (self.seed as u32), 4, (self.r * 0.35).max(6.0)), Fbm::new(seed ^ 0x3c ^ (self.seed as u32), 3, (self.r * 0.07).max(2.5)), 0.62 - 0.5 * amount, self.bounds, self.mask(f));
        let tops: Vec<P> = self.tops.iter().step_by((self.tops.len() / 150).max(1)).copied().collect();
        let mut m = Mask::from_fn(f, |x, y| {
            if x < b.0 - depth * 2.0 || x > b.2 + depth * 2.0 || y < b.1 - depth * 2.0 || y > b.3 { return 0.0; }
            let brk = 0.2 * nz.get(x, y) + 0.05 * fine.get(x, y);
            match self.sample(x, y) {
                Some(s) if self.inside_at(x, y) => smoothstep(lo, lo + 0.12, s.up() + brk - 0.4 * s.crack),
                _ => {
                    let best = tops.iter().map(|p| (((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt(), p.1 - y)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f32::MAX, 0.0));
                    if best.0 > depth * 2.0 || best.1 < -0.5 { return 0.0; }
                    let th = depth * (0.55 + 1.2 * brk + 0.5 * amount).max(0.0);
                    smoothstep(th, th * 0.6, best.0)
                }
            }
        });
        for (v, s) in m.data.iter_mut().zip(&sil.data) { *v = v.clamp(0.0, 1.0) * if *s > 0.0 && *s < 1.0 { s.max(*v) } else { 1.0 }; }
        m
    }

    pub fn fall(&self, x: f32, y: f32) -> f32 { self.sample(x, y).map_or(PI * 0.5, |s| fall_angle(s.n)) }
    pub fn across(&self, x: f32, y: f32) -> f32 { self.fall(x, y) - PI * 0.5 }
    pub fn plane_fall(&self, x: f32, y: f32) -> f32 {
        self.sample(x, y).map_or(PI * 0.5, |s| { let n = self.planes[s.plane].n; if n[0].abs() + n[1].abs() < 0.08 { PI * 0.5 } else { fall_angle(n) } })
    }
    pub fn along_crack(&self, x: f32, y: f32) -> f32 {
        let mut best = (f32::MAX, 0.0f32);
        for s in &self.seams {
            let (d, _, _, dir) = near_line(&s.pts, &s.cum, x, y);
            if d < best.0 { best = (d, dir.1.atan2(dir.0)); }
        }
        if self.bed > 0.0 {
            let v = y - self.bed_y0 + (x - self.bounds.0) * self.bed_tilt.tan();
            let i = self.beds.partition_point(|b| *b <= v).max(1) - 1;
            let d = (v - self.beds[i]).min(self.beds[(i + 1).min(self.beds.len() - 1)] - v).abs();
            if d < best.0 { best = (d, self.bed_tilt); }
        }
        best.1
    }
    pub fn bedding(&self) -> f32 { self.bed_tilt }
    pub fn plane_areas(&self) -> Vec<(usize, usize)> {
        let mut c = vec![0usize; self.planes.len()];
        for (k, &f) in self.facet.iter().enumerate() { if self.inside[k] { c[f as usize] += 1; } }
        let mut v: Vec<(usize, usize)> = c.into_iter().enumerate().filter(|(_, n)| *n > 0).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        v
    }
    pub fn levels(&self, lo: f32, hi: f32) -> (f32, f32) {
        let mut v: Vec<f32> = (0..self.nx * self.ny).filter(|&k| self.inside[k]).map(|k| (self.light.shade(self.n[k], self.cast[k]).value * (1.0 - 0.65 * self.ao[k])).clamp(0.0, 1.0)).collect();
        if v.is_empty() { return (0.0, 1.0); }
        v.sort_by(f32::total_cmp);
        let q = |t: f32| v[((v.len() - 1) as f32 * t.clamp(0.0, 1.0)) as usize];
        (q(lo), q(hi))
    }
    pub fn lit_share(&self) -> f32 {
        let (mut lit, mut all) = (0.0f32, 0.0f32);
        for k in 0..self.nx * self.ny { if self.inside[k] { all += 1.0; lit += self.light.shade(self.n[k], self.cast[k]).lit(0.12); } }
        lit / all.max(1.0)
    }
}
