//! Craquelure: sequential age cracks in a stress field, rasterized into relief and paint.

use crate::canvas::Canvas;
use crate::noise::Fbm;
use crate::pigment::Pigment;
use crate::rng::{Rng, hash2};
use crate::surface::COAT_UM;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug)]
pub struct Cracks {
    pub island_mm: Option<f32>,
    pub ground_um: Option<f32>,
    pub width_um: Option<f32>,
    pub depth_um: f32,
    pub cupping_um: f32,
    pub dirt: f32,
    pub corners: bool,
    pub vary: f32,
    pub veil: f32,
    pub hierarchy: f32,
    pub patchy: f32,
    pub grain: f32,
    pub grime: f32,
    pub seed: u64,
}

pub const ISLAND_PER_UM: f32 = 14.0e-3;
const PAINT_UM: f32 = 20.0;
pub const STRAIN: f32 = 0.009;

impl Cracks {
    pub fn aged(seed: u64) -> Self {
        Cracks {
            island_mm: None, ground_um: None, width_um: None, depth_um: 20.0, cupping_um: 15.0, dirt: 0.4,
            corners: true, vary: 1.0, veil: 0.5, hierarchy: 1.0, patchy: 1.0, grain: 0.15, grime: 1.0, seed,
        }
    }
    pub fn even(seed: u64) -> Self { Cracks { hierarchy: 0.0, patchy: 0.0, grain: 0.0, grime: 0.0, ..Cracks::aged(seed) } }
    pub fn fit(&self, ground_um: f32) -> Cracks {
        let ground = self.ground_um.unwrap_or(ground_um);
        let island = self.island_mm.unwrap_or_else(|| island_for(ground));
        Cracks { ground_um: Some(ground), island_mm: Some(island), width_um: Some(self.width_um.unwrap_or(STRAIN * island * 1000.0)), ..*self }
    }
    pub fn ground(&self) -> f32 { self.ground_um.unwrap_or(0.0) }
    pub fn island(&self) -> f32 { self.island_mm.unwrap_or_else(|| island_for(self.ground())) }
    pub fn width(&self) -> f32 { self.width_um.unwrap_or(STRAIN * self.island() * 1000.0) }
    pub fn weave(&self) -> f32 { (1.0 - self.ground() / 100.0).clamp(0.0, 1.0) }
}

pub fn island_for(ground_um: f32) -> f32 { (ISLAND_PER_UM * (ground_um + PAINT_UM)).clamp(1.2, 7.0) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End { Crack(u32), Border, Free }

#[derive(Clone, Debug)]
pub struct Arm { pub crack: u32, pub pts: Vec<[f32; 2]>, pub end: End, pub opening: f32, pub generation: u8 }

#[derive(Clone, Debug)]
pub struct Network { pub size_mm: [f32; 2], pub arms: Vec<Arm> }

const R_FIRST: f32 = 1.6;
const R_LAST: f32 = 0.42;
const GENERATIONS: usize = 5;
const SB_OVER_SC: f32 = 1.5;
const RELAX: f32 = 0.5;
const RELAX_CUT: f32 = 3.0;
const GRID: f32 = 1.0 / 6.0;
const STRENGTH_SD: f32 = 0.22;
const STEER: f32 = 0.6;
const LINK: f32 = 0.45;
const FATIGUE: f32 = 0.6;
const CORNER_STRESS: f32 = 0.7;
const CORNER_ZONE: f32 = 0.08;
const CORNER_UNIAXIAL: f32 = 0.75;
const GRAIN: f32 = 0.25;
const PATCHY: f32 = 1.1;

type V2 = [f32; 2];
#[inline] fn sub(a: V2, b: V2) -> V2 { [a[0] - b[0], a[1] - b[1]] }
#[inline] fn addv(a: V2, b: V2) -> V2 { [a[0] + b[0], a[1] + b[1]] }
#[inline] fn mul(a: V2, k: f32) -> V2 { [a[0] * k, a[1] * k] }
#[inline] fn dot(a: V2, b: V2) -> f32 { a[0] * b[0] + a[1] * b[1] }
#[inline] fn norm(a: V2) -> V2 { let l = dot(a, a).sqrt().max(1e-12); [a[0] / l, a[1] / l] }
#[inline] fn perp(a: V2) -> V2 { [-a[1], a[0]] }
#[inline] fn rot(a: V2, t: f32) -> V2 { let (s, c) = t.sin_cos(); [a[0] * c - a[1] * s, a[0] * s + a[1] * c] }

#[inline]
fn closest(p: V2, a: V2, b: V2) -> (f32, V2) {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0.0 { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (t, addv(a, mul(ab, t)))
}

fn cross(p: V2, q: V2, a: V2, b: V2) -> Option<f32> {
    let (r, s) = (sub(q, p), sub(b, a));
    let den = r[0] * s[1] - r[1] * s[0];
    if den.abs() < 1e-12 { return None; }
    let ap = sub(a, p);
    let (t, u) = ((ap[0] * s[1] - ap[1] * s[0]) / den, (ap[0] * r[1] - ap[1] * r[0]) / den);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

#[inline]
fn principal(s: [f32; 3]) -> (f32, f32, V2) {
    let m = 0.5 * (s[0] + s[1]);
    let r = (0.25 * (s[0] - s[1]).powi(2) + s[2] * s[2]).sqrt();
    let th = 0.5 * (2.0 * s[2]).atan2(s[0] - s[1]);
    (m + r, m - r, [th.cos(), th.sin()])
}

#[inline]
fn normal_stress(s: [f32; 3], n: V2) -> f32 { s[0] * n[0] * n[0] + s[1] * n[1] * n[1] + 2.0 * s[2] * n[0] * n[1] }

#[inline]
fn relief(d2: f32, l: f32) -> f32 {
    let lc = 1.0 / (1.0 + RELAX_CUT * RELAX_CUT);
    ((1.0 / (1.0 + d2 / (l * l)) - lc) / (1.0 - lc)).max(0.0)
}

#[inline]
fn bilinear_weights(p: V2, o: V2, cell: f32, nx: usize, ny: usize) -> [(usize, f32); 4] {
    let fx = ((p[0] - o[0]) / cell - 0.5).clamp(0.0, (nx - 1) as f32);
    let fy = ((p[1] - o[1]) / cell - 0.5).clamp(0.0, (ny - 1) as f32);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1, tx, ty) = ((x0 + 1).min(nx - 1), (y0 + 1).min(ny - 1), fx - x0 as f32, fy - y0 as f32);
    [(y0 * nx + x0, (1.0 - tx) * (1.0 - ty)), (y0 * nx + x1, tx * (1.0 - ty)), (y1 * nx + x0, (1.0 - tx) * ty), (y1 * nx + x1, tx * ty)]
}

struct Seg { a: V2, b: V2, crack: u32, arm: u32, k: u32 }
#[derive(Clone, Copy)]
struct Who { crack: u32, arm: u32, k: u32 }
impl Who {
    fn skips(&self, s: &Seg) -> bool {
        s.crack == self.crack && ((s.arm == self.arm && s.k + 4 > self.k) || (s.arm != self.arm && s.k < 3 && self.k < 3))
    }
}

#[derive(Clone)]
struct ArmState { arm: Arm, h: V2, omega: f32, wob: f32, acc: V2, stair: (V2, u32), ideal: V2, rng: Rng, rel: (f32, f32) }

struct Field {
    size: V2, s: f32, step: f32, sub: u32, pitch: V2, weave: f32, grain: f32,
    gc: f32, gx: usize, gy: usize, sig: Vec<[f32; 3]>, strength: Vec<f32>,
    ic: f32, ix: usize, iy: usize, cells: Vec<Vec<u32>>, segs: Vec<Seg>,
    mark: Vec<u32>, best: Vec<(f32, V2)>, touched: Vec<u32>, epoch: u32,
    r: f32, limit: Option<usize>, seed: u64,
}

struct Builder { f: Field, arms: Vec<ArmState>, ncracks: u32 }

impl Field {
    fn sample(&self, p: V2) -> ([f32; 3], f32) {
        let (mut s, mut st) = ([0.0; 3], 0.0);
        for (i, w) in bilinear_weights(p, [0.0; 2], self.gc, self.gx, self.gy) {
            for c in 0..3 { s[c] += self.sig[i][c] * w; }
            st += self.strength[i] * w;
        }
        (s, st)
    }

    fn cell_box(&self, lo: V2, hi: V2) -> (usize, usize, usize, usize) {
        (
            ((lo[0] / self.ic).floor().max(0.0) as usize).min(self.ix - 1),
            ((lo[1] / self.ic).floor().max(0.0) as usize).min(self.iy - 1),
            ((hi[0] / self.ic).floor().max(0.0) as usize).min(self.ix - 1),
            ((hi[1] / self.ic).floor().max(0.0) as usize).min(self.iy - 1),
        )
    }

    fn add_seg(&mut self, a: V2, b: V2, who: Who) {
        let id = self.segs.len() as u32;
        self.segs.push(Seg { a, b, crack: who.crack, arm: who.arm, k: who.k });
        let (x0, y0, x1, y1) = self.cell_box([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        for y in y0..=y1 { for x in x0..=x1 { self.cells[y * self.ix + x].push(id); } }
    }

    fn hit(&self, p: V2, q: V2, who: Who) -> Option<(V2, u32)> {
        let eps = 0.01 * self.s;
        let (x0, y0, x1, y1) = self.cell_box([p[0].min(q[0]) - eps, p[1].min(q[1]) - eps], [p[0].max(q[0]) + eps, p[1].max(q[1]) + eps]);
        let mut best: Option<(f32, V2, u32)> = None;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &id in &self.cells[y * self.ix + x] {
                    let sg = &self.segs[id as usize];
                    if who.skips(sg) { continue; }
                    if let Some(t) = cross(p, q, sg.a, sg.b) {
                        if best.is_none_or(|b| t < b.0) { best = Some((t, addv(p, mul(sub(q, p), t)), sg.crack)); }
                    } else {
                        let (_, cx) = closest(q, sg.a, sg.b);
                        let d2 = dot(sub(q, cx), sub(q, cx));
                        if d2 < eps * eps && best.is_none_or(|b| b.0 > 1.0) { best = Some((1.0 + d2.sqrt(), cx, sg.crack)); }
                    }
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }

    fn border(&self, p: V2, q: V2) -> Option<V2> {
        let (w, h) = (self.size[0], self.size[1]);
        if q[0] >= 0.0 && q[0] <= w && q[1] >= 0.0 && q[1] <= h { return None; }
        let (d, mut t) = (sub(q, p), 1.0f32);
        for (pc, dc, lim) in [(p[0], d[0], w), (p[1], d[1], h)] {
            if dc < 0.0 { t = t.min(-pc / dc); } else if dc > 0.0 { t = t.min((lim - pc) / dc); }
        }
        Some(addv(p, mul(d, t.clamp(0.0, 1.0))))
    }

    fn snap(h: V2, k: f32) -> V2 {
        let a = if h[0].abs() >= h[1].abs() { [h[0].signum(), 0.0] } else { [0.0, h[1].signum()] };
        norm(addv(h, mul(sub(a, h), k)))
    }

    fn grow_arm(&mut self, ai: usize, a: &mut ArmState) -> std::ops::Range<usize> {
        let (first, w, crack) = (self.segs.len(), self.weave, a.arm.crack);
        let max_steps = self.limit.unwrap_or((4.0 * (self.size[0] + self.size[1]) / self.step) as usize + 16);
        let c_corr = (-self.step / self.s).exp();
        let s_corr = (1.0 - c_corr * c_corr).sqrt();
        a.arm.end = End::Free;
        for _ in 0..max_steps {
            let p = *a.arm.pts.last().unwrap();
            let who = Who { crack, arm: ai as u32, k: a.arm.pts.len() as u32 - 1 };
            let (sig, st) = self.sample(p);
            let snn = normal_stress(sig, perp(a.h));
            if snn < self.r * st / SB_OVER_SC {
                if let Some((x, c)) = self.hit(p, addv(p, mul(a.h, LINK * self.s)), who) {
                    self.add_seg(p, x, who);
                    a.arm.pts.push(x);
                    a.arm.end = End::Crack(c);
                }
                break;
            }
            a.rel = (a.rel.0 + snn, a.rel.1 + 1.0);
            let (s1, s2, e1) = principal(sig);
            let conf = ((s1 - s2) / (s1.abs() + s2.abs() + 1e-6)).clamp(0.0, 1.0);
            let mut t = perp(e1);
            if dot(t, a.h) < 0.0 { t = mul(t, -1.0); }
            let mut h = norm(addv(a.h, mul(t, STEER * conf)));
            a.omega = c_corr * a.omega + s_corr * (1.0 - w) / (8.0 * self.s) * a.rng.normal();
            h = Self::snap(rot(h, a.omega * self.step + 0.03 * a.rng.normal()), 0.3 * w);
            a.h = h;
            a.wob = c_corr * a.wob + s_corr * 0.2 * a.rng.normal();
            let smooth = mul(h, self.step);
            let d = if w > 0.0 {
                if a.stair.1 == 0 {
                    let ((px, py), hw) = ((self.pitch[0], self.pitch[1]), rot(h, a.wob));
                    a.acc = addv(a.acc, mul(hw, 1.0 / (hw[0].abs() / px + hw[1].abs() / py).max(1e-6)));
                    for (e, hc) in a.acc.iter_mut().zip(hw) { if *e * hc < 0.0 { *e = 0.0; } }
                    let st = if (a.acc[0] / px).abs() >= (a.acc[1] / py).abs() { [px * a.acc[0].signum(), 0.0] } else { [0.0, py * a.acc[1].signum()] };
                    a.acc = sub(a.acc, st);
                    a.stair = (mul(st, 1.0 / self.sub as f32), self.sub);
                }
                a.stair.1 -= 1;
                addv(mul(smooth, 1.0 - w), mul(a.stair.0, w))
            } else { smooth };
            a.ideal = addv(a.ideal, d);
            let q = addv(a.ideal, mul(norm(perp(d)), self.step * (0.12 - 0.06 * w) * a.rng.normal()));
            if let Some((x, c)) = self.hit(p, q, who) { self.add_seg(p, x, who); a.arm.pts.push(x); a.arm.end = End::Crack(c); break; }
            if let Some(x) = self.border(p, q) { self.add_seg(p, x, who); a.arm.pts.push(x); a.arm.end = End::Border; break; }
            self.add_seg(p, q, who);
            a.arm.pts.push(q);
        }
        first..self.segs.len()
    }

    fn relax(&mut self, chords: &[(V2, V2, bool)]) {
        self.epoch += 1;
        let ep = self.epoch;
        self.touched.clear();
        let (l, reach) = (RELAX * self.s, RELAX_CUT * RELAX * self.s);
        let reach2 = reach * reach;
        for &(a, b, free_tip) in chords {
            let ab = sub(b, a);
            let l2 = dot(ab, ab);
            if l2 <= 0.0 { continue; }
            let nrm = norm(perp(ab));
            let x0 = ((a[0].min(b[0]) - reach) / self.gc - 0.5).floor().max(0.0) as usize;
            let y0 = ((a[1].min(b[1]) - reach) / self.gc - 0.5).floor().max(0.0) as usize;
            let x1 = (((a[0].max(b[0]) + reach) / self.gc - 0.5).ceil().max(0.0) as usize).min(self.gx - 1);
            let y1 = (((a[1].max(b[1]) + reach) / self.gc - 0.5).ceil().max(0.0) as usize).min(self.gy - 1);
            for y in y0..=y1 {
                let cy = (y as f32 + 0.5) * self.gc;
                for x in x0..=x1 {
                    let c = [(x as f32 + 0.5) * self.gc, cy];
                    let tr = dot(sub(c, a), ab) / l2;
                    if free_tip && tr > 1.0 { continue; }
                    let d = sub(c, addv(a, mul(ab, tr.clamp(0.0, 1.0))));
                    let dd = dot(d, d);
                    if dd >= reach2 { continue; }
                    let i = y * self.gx + x;
                    if self.mark[i] != ep { self.mark[i] = ep; self.best[i] = (dd, nrm); self.touched.push(i as u32); }
                    else if dd < self.best[i].0 { self.best[i] = (dd, nrm); }
                }
            }
        }
        for &i in &self.touched {
            let (i, (d2, n)) = (i as usize, self.best[i as usize]);
            let r = relief(d2, l);
            if r <= 0.0 { continue; }
            let (a, s) = (1.0 - (1.0 - r).max(0.0).sqrt(), self.sig[i]);
            let v = [s[0] * n[0] + s[2] * n[1], s[2] * n[0] + s[1] * n[1]];
            let nv = dot(n, v);
            self.sig[i] = [
                s[0] - 2.0 * a * n[0] * v[0] + a * a * nv * n[0] * n[0],
                s[1] - 2.0 * a * n[1] * v[1] + a * a * nv * n[1] * n[1],
                s[2] - a * (n[0] * v[1] + v[0] * n[1]) + a * a * nv * n[0] * n[1],
            ];
        }
    }
}

impl Builder {
    fn new(k: &Cracks, size: V2, pitch: V2) -> Self {
        let (s, seed) = (k.island().max(0.2), k.seed);
        let (gc, diag) = (s * GRID, (size[0] * size[0] + size[1] * size[1]).sqrt());
        let (gx, gy, zone) = ((size[0] / gc).ceil() as usize + 1, (size[1] / gc).ceil() as usize + 1, CORNER_ZONE * diag);
        let (broad, patchy_s, uneven, wob, patch, drift) = (
            Fbm::new(seed as u32 ^ 0x51, 3, 12.0 * s), Fbm::new(seed as u32 ^ 0x52, 3, 2.5 * s),
            Fbm::new(seed as u32 ^ 0x54, 3, 60.0), Fbm::new(seed as u32 ^ 0x55, 2, 40.0),
            Fbm::new(seed as u32 ^ 0x56, 3, 110.0), Fbm::new(seed as u32 ^ 0x57, 2, 180.0),
        );
        let (bars, vary, patchy, grain, along_x) = (stretcher(size), k.vary.clamp(0.0, 1.0), k.patchy.clamp(0.0, 1.0), GRAIN * k.grain.clamp(0.0, 1.0), size[0] >= size[1]);
        let (sig, strength): (Vec<_>, Vec<_>) = (0..gx * gy).into_par_iter().map(|i| {
            let p = [(i % gx) as f32 * gc + 0.5 * gc, (i / gx) as f32 * gc + 0.5 * gc];
            let mut m = 1.0 + 0.12 * broad.get(p[0], p[1]) + 0.3 * vary * uneven.get(p[0], p[1]);
            let mut t = [m, m, 0.0];
            if vary > 0.0 {
                let (over, edge) = bars.at(p, s, &wob);
                m *= 1.0 - 0.15 * vary * over;
                t = [m + 0.35 * vary * edge[0], m + 0.35 * vary * edge[1], 0.0];
            }
            if grain > 0.0 {
                let (s2, c2) = (2.0 * (if along_x { 0.0 } else { std::f32::consts::FRAC_PI_2 } + 0.45 * drift.get(p[0], p[1]))).sin_cos();
                t = [t[0] + grain * m * c2, t[1] - grain * m * c2, t[2] + grain * m * s2];
            }
            if k.corners {
                for (cx, cy) in [(0.0, 0.0), (size[0], 0.0), (0.0, size[1]), (size[0], size[1])] {
                    let d = sub(p, [cx, cy]);
                    let r = dot(d, d).sqrt();
                    if r < zone {
                        let u = norm([size[0] * if cx > 0.0 { -1.0 } else { 1.0 }, size[1] * if cy > 0.0 { -1.0 } else { 1.0 }]);
                        let f = 1.0 - crate::smoothstep(0.5 * zone, zone, r);
                        let (scale, along) = (1.0 - CORNER_UNIAXIAL * f, m * CORNER_UNIAXIAL * f + CORNER_STRESS * f);
                        t = [t[0] * scale + along * u[0] * u[0], t[1] * scale + along * u[1] * u[1], t[2] * scale + along * u[0] * u[1]];
                    }
                }
            }
            let white = hash2((i % gx) as i64, (i / gx) as i64, seed ^ 0x53) - 0.5;
            let mut st = (STRENGTH_SD * (1.4 * patchy_s.get(p[0], p[1]) + 0.9 * white)).exp();
            if patchy > 0.0 { let v = crate::smoothstep(-0.35, 0.55, patch.get(p[0], p[1])); st *= (PATCHY * patchy * v * v).exp(); }
            (t, st)
        }).unzip();
        let pitch = [pitch[0].min(s / 3.0), pitch[1].min(s / 3.0)];
        let pm = pitch[0].min(pitch[1]);
        let sub = (pm / 0.25f32.min(s / 10.0)).ceil().max(1.0) as u32;
        let step = pm / sub as f32;
        let ic = (0.25 * s).max(step);
        let (ix, iy) = ((size[0] / ic).ceil() as usize + 1, (size[1] / ic).ceil() as usize + 1);
        Builder {
            f: Field {
                size, s, step, sub, pitch, weave: k.weave(), grain, gc, gx, gy, sig, strength, ic, ix, iy,
                cells: vec![Vec::new(); ix * iy], segs: Vec::new(), mark: vec![0; gx * gy], best: vec![(0.0, [0.0; 2]); gx * gy],
                touched: Vec::new(), epoch: 0, r: R_FIRST, limit: None, seed,
            },
            arms: Vec::new(), ncracks: 0,
        }
    }

    fn relax_arms(&mut self, grown: &[(usize, std::ops::Range<usize>)]) {
        let (lc, mut chords) = (0.5 * RELAX_CUT * RELAX * self.f.s, Vec::new());
        for (ai, r) in grown {
            if r.is_empty() { continue; }
            let (free, mut a, mut run) = (self.arms[*ai].arm.end == End::Free, self.f.segs[r.start].a, 0.0);
            for si in r.clone() {
                let (sa, sb) = (self.f.segs[si].a, self.f.segs[si].b);
                run += dot(sub(sb, sa), sub(sb, sa)).sqrt();
                let last = si + 1 == r.end;
                if run >= lc || last { chords.push((a, sb, free && last)); a = sb; run = 0.0; }
            }
        }
        self.f.relax(&chords);
    }

    fn ratio(&self, i: usize) -> f32 { principal(self.f.sig[i]).0 / (self.f.r * self.f.strength[i]) }

    fn nucleate(&mut self, i: usize, generation: u8) {
        let (cx, cy) = (i % self.f.gx, i / self.f.gx);
        let j = |k: u64| hash2(cx as i64, cy as i64, self.f.seed ^ k) - 0.5;
        let p = [((cx as f32 + 0.5 + j(0x61)) * self.f.gc).clamp(0.0, self.f.size[0]), ((cy as f32 + 0.5 + j(0x62)) * self.f.gc).clamp(0.0, self.f.size[1])];
        let (s1, s2, e1) = principal(self.f.sig[i]);
        let conf = (s1 - s2) / (s1.abs() + s2.abs() + 1e-6);
        let mut h = if conf > 0.05 { perp(e1) } else { rot([1.0, 0.0], std::f32::consts::PI * (j(0x63) + 0.5)) };
        if self.f.grain > 0.0 && conf > 0.05 { h = rot(h, 1.75 * j(0x64) * (1.0 - (conf / 0.3).min(1.0))); }
        let (h, crack) = (Field::snap(h, self.f.weave), self.ncracks);
        self.ncracks += 1;
        let mut grown = Vec::with_capacity(2);
        for side in [1.0f32, -1.0] {
            let ai = self.arms.len();
            self.arms.push(ArmState {
                arm: Arm { crack, pts: vec![p], end: End::Free, opening: 0.0, generation },
                h: mul(h, side), omega: 0.0, wob: 0.0, acc: [0.0; 2], stair: ([0.0; 2], 0), ideal: p,
                rng: Rng::new(self.f.seed ^ ((crack as u64) << 1 | (side > 0.0) as u64).wrapping_mul(0x9E37_79B9)), rel: (0.0, 0.0),
            });
            let r = self.f.grow_arm(ai, &mut self.arms[ai]);
            grown.push((ai, r));
        }
        let (a, b) = (self.arms.len() - 2, self.arms.len() - 1);
        let rel = (self.arms[a].rel.0 + self.arms[b].rel.0) / (self.arms[a].rel.1 + self.arms[b].rel.1).max(1.0);
        self.arms[a].arm.opening = rel;
        self.arms[b].arm.opening = rel;
        self.relax_arms(&grown);
    }

    fn run(mut self) -> Network {
        for g in 0..GENERATIONS {
            self.f.r = R_FIRST * (R_LAST / R_FIRST).powf(g as f32 / (GENERATIONS - 1) as f32);
            for ai in 0..self.arms.len() {
                if self.arms[ai].arm.end == End::Free {
                    let r = self.f.grow_arm(ai, &mut self.arms[ai]);
                    if !r.is_empty() { self.relax_arms(&[(ai, r)]); }
                }
            }
            let mut heap: BinaryHeap<(u32, Reverse<u32>)> = (0..self.f.gx * self.f.gy).filter_map(|i| {
                let q = self.ratio(i);
                (q > 1.0).then_some((q.to_bits(), Reverse(i as u32)))
            }).collect();
            while let Some((qb, Reverse(i))) = heap.pop() {
                let q = self.ratio(i as usize);
                if q <= 1.0 { continue; }
                if q.to_bits() < qb { heap.push((q.to_bits(), Reverse(i))); continue; }
                self.nucleate(i as usize, g as u8);
            }
        }
        self.f.r = 0.0;
        self.f.limit = Some((FATIGUE * self.f.s / self.f.step).ceil() as usize);
        for ai in 0..self.arms.len() {
            if self.arms[ai].arm.end != End::Free { continue; }
            let keep = self.arms[ai].clone();
            let r = self.f.grow_arm(ai, &mut self.arms[ai]);
            if !matches!(self.arms[ai].arm.end, End::Crack(_)) {
                for si in r.rev() {
                    let (a, b) = (self.f.segs[si].a, self.f.segs[si].b);
                    let (x0, y0, x1, y1) = self.f.cell_box([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
                    for y in y0..=y1 { for x in x0..=x1 { if self.f.cells[y * self.f.ix + x].last() == Some(&(si as u32)) { self.f.cells[y * self.f.ix + x].pop(); } } }
                    self.f.segs.pop();
                }
                self.arms[ai] = keep;
            }
        }
        Network { size_mm: self.f.size, arms: self.arms.into_iter().map(|a| a.arm).collect() }
    }
}

struct Stretcher { size: V2, bar: f32, cx: Vec<f32>, cy: Vec<f32> }
fn stretcher(size: V2) -> Stretcher {
    let cross = |l: f32| if l > 900.0 { vec![0.5 * l] } else { vec![] };
    Stretcher { size, bar: (0.1 * size[0].min(size[1])).clamp(30.0, 70.0), cx: cross(size[0]), cy: cross(size[1]) }
}
impl Stretcher {
    fn at(&self, p: V2, s: f32, wob: &Fbm) -> (f32, [f32; 2]) {
        let ((w, h, b), band) = ((self.size[0], self.size[1], self.bar), 0.8 * s);
        let ridge = |d: f32| (-(d / band).powi(2)).exp();
        let mut dx = (p[0] - (b + 0.6 * s * wob.get(0.0, p[1]))).abs().min((w - (b + 0.6 * s * wob.get(250.0, p[1])) - p[0]).abs());
        let mut dy = (p[1] - (b + 0.6 * s * wob.get(p[0], 500.0))).abs().min((h - (b + 0.6 * s * wob.get(p[0], 750.0)) - p[1]).abs());
        let mut over = 1.0 - crate::smoothstep(0.0, 0.5 * s, p[0] - b).min(crate::smoothstep(0.0, 0.5 * s, w - b - p[0]))
            .min(crate::smoothstep(0.0, 0.5 * s, p[1] - b)).min(crate::smoothstep(0.0, 0.5 * s, h - b - p[1]));
        for (cs, pv, qv, d) in [(&self.cx, p[0], p[1], &mut dx), (&self.cy, p[1], p[0], &mut dy)] {
            for &c in cs {
                let o = if std::ptr::eq(cs, &self.cx) { wob.get(c, qv) } else { wob.get(qv, c) } * 0.6 * s;
                *d = d.min((pv - (c - 0.5 * b) - o).abs()).min((pv - (c + 0.5 * b) - o).abs());
                over = over.max(1.0 - crate::smoothstep(0.5 * b - 0.5 * s, 0.5 * b, (pv - c).abs()));
            }
        }
        (over, [ridge(dx), ridge(dy)])
    }
}

pub fn network(k: &Cracks, size_mm: [f32; 2], pitch_mm: [f32; 2]) -> Network { Builder::new(k, size_mm, pitch_mm).run() }

struct RSeg { a: V2, b: V2, wa: f32, wb: f32, generation: f32, cup: f32, grime: f32, amber: f32 }
const HIER_EXP: i32 = 2;
const HIER_PRIMARY: f32 = 1.7;

fn along_noise(s: f32, l: f32, crack: u32, salt: u64) -> f32 {
    let x = s / l;
    let (i, f) = (x.floor(), x - x.floor());
    let f = f * f * (3.0 - 2.0 * f);
    let (v0, v1) = (hash2(crack as i64, i as i64 + 1, salt), hash2(crack as i64, i as i64 + 2, salt));
    v0 + (v1 - v0) * f
}

pub(crate) struct Local { cell: f32, o: V2, nx: usize, ny: usize, reach: Vec<f32>, open: Vec<f32>, walls: Vec<f32> }
impl Local {
    pub(crate) fn uniform() -> Self { Local { cell: 1e9, o: [0.0; 2], nx: 1, ny: 1, reach: vec![GENERATIONS as f32], open: vec![1.0], walls: vec![WALL_THIN] } }
    fn wall(&self, p: V2) -> f32 { bilinear_weights(p, self.o, self.cell, self.nx, self.ny).iter().map(|&(i, w)| self.walls[i] * w).sum() }
    fn at(&self, p: V2) -> (f32, f32) {
        bilinear_weights(p, self.o, self.cell, self.nx, self.ny).iter().fold((0.0, 0.0), |(r, o), &(i, w)| (r + self.reach[i] * w, o + self.open[i] * w))
    }
}

pub(crate) struct Raster { pub cover: Vec<f32>, pub shoulder: Vec<f32>, pub dz: Vec<f32>, pub grime: Vec<f32>, pub amber: Vec<f32> }

#[inline]
fn band_cover(d: f32, w: f32, r: f32) -> f32 {
    let cdf = |u: f32| if u <= -r { 0.0 } else if u < 0.0 { (u + r).powi(2) / (2.0 * r * r) } else if u < r { 1.0 - (r - u).powi(2) / (2.0 * r * r) } else { 1.0 };
    (cdf(0.5 * w - d) - cdf(-0.5 * w - d)).clamp(0.0, 1.0)
}

fn rsegs(net: &Network, k: &Cracks) -> Vec<RSeg> {
    let (taper, h, gr, cleaned, mut out) = (0.35 * k.island(), k.hierarchy.clamp(0.0, 1.0), k.grime.clamp(0.0, 1.0), Fbm::new(k.seed as u32 ^ 0x74, 3, 90.0), Vec::new());
    for a in &net.arms {
        let n = a.pts.len();
        if n < 2 { continue; }
        let open0 = (a.opening * (0.51 * (hash2(a.crack as i64, 0, k.seed ^ 0x71) - 0.5)).exp()).clamp(0.2, 1.4);
        let rel = a.opening.clamp(0.3, 1.2);
        let gf = rel.powi(HIER_EXP);
        let open = open0 + h * (HIER_PRIMARY * gf * (0.765 * (hash2(a.crack as i64, 0, k.seed ^ 0x73) - 0.5)).exp() - open0);
        let cup = 1.0 + h * (1.3 * rel - 1.0);
        let (grime, amber) = if gr > 0.0 {
            let clean = crate::smoothstep(0.1, 0.6, cleaned.get(a.pts[0][0], a.pts[0][1]));
            let fill = (0.35 + 0.65 * (open / HIER_PRIMARY).min(1.0)) * (0.4 + 1.2 * hash2(a.crack as i64, 2, k.seed ^ 0x75)) * (1.0 - 0.8 * clean);
            (1.0 + gr * (fill.min(1.3) - 1.0), gr * if hash2(a.crack as i64, 3, k.seed ^ 0x76) < 0.18 { 0.8 } else { 0.0 })
        } else { (1.0, 0.0) };
        let mut arc = vec![0.0f32; n];
        for i in 1..n { let d = sub(a.pts[i], a.pts[i - 1]); arc[i] = arc[i - 1] + dot(d, d).sqrt(); }
        let (total, shut) = (arc[n - 1], 0.55 * (1.0 - gf.min(1.0)) * h);
        let wf = |i: usize| {
            let old = 0.7 + 0.6 * along_noise(arc[i], 0.7, a.crack, k.seed ^ 0x72);
            let along = if h <= 0.0 { old } else {
                let slow = (1.1 * (along_noise(arc[i], 3.5, a.crack, k.seed ^ 0x77) - 0.5)).exp();
                old + h * (old * slow * crate::smoothstep(shut - 0.12, shut + 0.12, along_noise(arc[i], 5.0, a.crack, k.seed ^ 0x78)) - old)
            };
            open * along * if a.end == End::Free { 0.15 + 0.85 * ((total - arc[i]) / taper).min(1.0) } else { 1.0 }
        };
        for i in 0..n - 1 {
            out.push(RSeg { a: a.pts[i], b: a.pts[i + 1], wa: wf(i), wb: wf(i + 1), generation: a.generation as f32, cup, grime, amber });
        }
    }
    out
}

pub(crate) fn raster_window(net: &Network, k: &Cracks, local: &Local, (ox, oy, w, h): (usize, usize, usize, usize), px: f32) -> Raster {
    let (segs, width, lc, l0, hp, fr) = (rsegs(net, k), k.width() * 1e-3, 0.18 * k.island(), 0.06 * k.island(), 0.5 * px, 0.75 * px);
    let (sh, tail) = (0.4 * width, l0 / (l0 + lc));
    let prim = |u: f32| { let a = u.abs().min(lc); (l0 * (1.0 + a / l0).ln() - tail * a) / (1.0 - tail) * u.signum() };
    let reach = lc.max(0.5 * width * 1.8 + sh) + 1.5 * px;
    let reach2 = reach * reach;
    const BAND: usize = 16;
    let nb = h.div_ceil(BAND);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
    for (i, s) in segs.iter().enumerate() {
        let (ga, gb) = (((s.a[1].min(s.b[1]) - reach) / px).floor().max(0.0) as usize, ((s.a[1].max(s.b[1]) + reach) / px).floor().max(0.0) as usize);
        if gb < oy || ga >= oy + h { continue; }
        for b in &mut bins[ga.saturating_sub(oy) / BAND..=((gb - oy) / BAND).min(nb - 1)] { b.push(i as u32); }
    }
    let (mut cover, mut shoulder, mut dz, mut grime, mut amber) = (vec![0.0f32; w * h], vec![0.0f32; w * h], vec![0.0f32; w * h], vec![1.0f32; w * h], vec![0.0f32; w * h]);
    cover.par_chunks_mut(w * BAND).zip(shoulder.par_chunks_mut(w * BAND)).zip(dz.par_chunks_mut(w * BAND))
        .zip(grime.par_chunks_mut(w * BAND).zip(amber.par_chunks_mut(w * BAND))).enumerate()
        .for_each(|(bi, (((cv, shv), dzv), (grv, amv)))| {
            let (rows, y0) = (cv.len() / w, bi * BAND);
            let (mut deep, mut cup, mut gsum) = (vec![0.0f32; w * rows], vec![0.0f32; w * rows], vec![[0.0f32; 3]; w * rows]);
            let (gy0, gy1) = (oy + y0, oy + y0 + rows - 1);
            for &si in &bins[bi] {
                let s = &segs[si as usize];
                let xa = (((s.a[0].min(s.b[0]) - reach) / px).floor().max(0.0) as usize).max(ox);
                let xb = (((s.a[0].max(s.b[0]) + reach) / px).ceil().max(0.0) as usize).min(ox + w - 1);
                let ya = (((s.a[1].min(s.b[1]) - reach) / px).floor().max(gy0 as f32) as usize).max(gy0);
                let yb = (((s.a[1].max(s.b[1]) + reach) / px).ceil().max(0.0) as usize).min(gy1);
                if ya > yb || xa > xb { continue; }
                for y in ya..=yb {
                    let cy = (y as f32 + 0.5) * px;
                    for x in xa..=xb {
                        let c = [(x as f32 + 0.5) * px, cy];
                        let (t, p) = closest(c, s.a, s.b);
                        let d2 = dot(sub(c, p), sub(c, p));
                        if d2 > reach2 { continue; }
                        let (rch, of) = local.at(c);
                        let vis = (rch - s.generation).clamp(0.0, 1.0);
                        if vis <= 0.0 { continue; }
                        let (d, wf) = (d2.sqrt(), (s.wa + (s.wb - s.wa) * t) * of * vis);
                        let (core, shd, i) = (band_cover(d, width * wf, fr), band_cover(d, width * wf + 2.0 * sh * wf, fr), (y - gy0) * w + x - ox);
                        cv[i] = cv[i].max(core);
                        shv[i] = shv[i].max(shd);
                        deep[i] = deep[i].max(wf * (core + 0.3 * (shd - core)));
                        cup[i] = cup[i].max(vis * s.cup * ((prim(d + hp) - prim(d - hp)) / px).max(0.0));
                        if shd > 0.0 { gsum[i][0] += shd * s.grime; gsum[i][1] += shd * s.amber; gsum[i][2] += shd; }
                    }
                }
            }
            for i in 0..w * rows {
                dzv[i] = k.cupping_um * cup[i] - k.depth_um * deep[i];
                if gsum[i][2] > 0.0 { grv[i] = gsum[i][0] / gsum[i][2]; amv[i] = gsum[i][1] / gsum[i][2]; }
            }
        });
    Raster { cover, shoulder, dz, grime, amber }
}

impl Canvas {
    pub fn crack(&mut self, k: &Cracks) {
        self.dry();
        let (k, f, px) = (&k.fit(self.ground_um), self.f, self.px_mm());
        let pitch = self.linen.map_or([10.0 / 14.0, 10.0 / 12.0], |l| [10.0 / l.warp_per_cm, 10.0 / l.weft_per_cm]);
        let net = network(k, [f.full_w as f32 * px, f.full_h as f32 * px], pitch);
        let local = self.crack_local(k);
        let mut r = raster_window(&net, k, &local, (f.x0, f.y0, f.w, f.h), px);
        if self.soak.is_some() {
            let film = &self.film;
            (&mut r.cover, &mut r.shoulder, &mut r.dz).into_par_iter().enumerate().for_each(|(i, (c, sh, dz))| {
                let t = crate::smoothstep(0.0, RAW_FILM, film[i]);
                *c *= t; *sh *= t; *dz *= t;
            });
        }
        self.surf_gen += 1;
        self.height.par_iter_mut().zip(&r.dz).for_each(|(z, d)| *z += d);
        let dirt = Pigment::from_appearance([0.065, 0.054, 0.042], [0.014, 0.012, 0.01]);
        let grime = Pigment::from_appearance([0.26, 0.22, 0.18], [0.045, 0.039, 0.032]);
        let amber = Pigment::from_appearance([0.62, 0.45, 0.2], [0.02, 0.016, 0.01]);
        let (th, gr, under) = (2.5 * k.dirt, k.grime.clamp(0.0, 1.0), self.soak.as_ref().map_or(GROUND_WALL, |s| s.fabric.color));
        self.px.par_iter_mut().enumerate().for_each(|(i, p)| {
            let c = (r.cover[i] + 0.25 * (r.shoulder[i] - r.cover[i])).min(1.0);
            if c <= 0.0 { return; }
            let mut d = dirt.over([p[0] * SLOT, p[1] * SLOT, p[2] * SLOT], th);
            if gr > 0.0 {
                let fg = local.wall([((i % f.w + f.x0) as f32 + 0.5) * px, ((i / f.w + f.y0) as f32 + 0.5) * px]);
                let wall = std::array::from_fn(|ch| SLOT * (p[ch] + (under[ch] - p[ch]) * fg));
                let (amt, am) = (th * r.grime[i], r.amber[i]);
                let g = amber.over(grime.over(wall, amt * (1.0 - am)), 0.6 * amt * am);
                for ch in 0..3 { d[ch] += (g[ch] - d[ch]) * gr; }
            }
            for ch in 0..3 { p[ch] += (d[ch] - p[ch]) * c; }
        });
        if k.veil > 0.0 { self.varnish_veil(k, px); }
    }

    fn crack_local(&self, k: &Cracks) -> Local {
        if k.vary <= 0.0 { return Local::uniform(); }
        let (f, px, ground) = (self.f, self.px_mm(), k.ground());
        let n = ((1.0 / px).round() as usize).max(2);
        let (gx0, gy0) = (f.x0 / n, f.y0 / n);
        let (nx, ny) = ((f.x0 + f.w).div_ceil(n) - gx0, (f.y0 + f.h).div_ceil(n) - gy0);
        let cells: Vec<(f32, f32, f32)> = (0..nx * ny).into_par_iter().map(|ci| {
            let (cx, cy) = (gx0 + ci % nx, gy0 + ci / nx);
            let (xa, xb, ya, yb) = ((cx * n).max(f.x0) - f.x0, ((cx + 1) * n).min(f.x0 + f.w) - f.x0, (cy * n).max(f.y0) - f.y0, ((cy + 1) * n).min(f.y0 + f.h) - f.y0);
            let (mut t, mut y, mut m) = (0.0, 0.0, 0.0);
            for yy in ya..yb {
                for xx in xa..xb {
                    let (i, p) = (yy * f.w + xx, self.px[yy * f.w + xx]);
                    t += self.film[i] * COAT_UM;
                    y += 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
                    m += 1.0;
                }
            }
            let (tough, thick) = (2.0 * (1.0 - crate::smoothstep(0.02, 0.25, y / m)), crate::smoothstep(THICK_UM[0], THICK_UM[1], (t / m - ground).max(0.0)));
            let film = PAINT_UM + (300.0 - PAINT_UM) * thick;
            (GENERATIONS as f32 - k.vary * (tough + thick), (1.0 + k.vary * (((ground + film) / (ground + PAINT_UM).max(1.0)).sqrt() - 1.0)).clamp(0.7, 1.8), WALL_THIN + (WALL_THICK - WALL_THIN) * thick)
        }).collect();
        let (mut reach, mut open, mut walls) = (Vec::with_capacity(nx * ny), Vec::with_capacity(nx * ny), Vec::with_capacity(nx * ny));
        for (r, o, w) in cells { reach.push(r); open.push(o); walls.push(w); }
        Local { cell: n as f32 * px, o: [(gx0 * n) as f32 * px, (gy0 * n) as f32 * px], nx, ny, reach, open, walls }
    }

    fn varnish_veil(&mut self, k: &Cracks, px: f32) {
        let (f, patches, cell, scatter_w, seed, milk) = (self.f, Fbm::new(k.seed as u32 ^ 0x81, 5, 120.0).with_persistence(0.6), VEIL_CELL, 0.04, k.seed ^ 0x82, [0.52f32, 0.53, 0.55]);
        let (mean, resolve, film) = ((2.0 * scatter_w / cell).min(1.0), 1.0 - crate::smoothstep(0.5 * cell, 1.5 * cell, px), self.soak.is_some().then_some(&self.film));
        self.px.par_chunks_mut(f.w).enumerate().for_each(|(y, row)| {
            let gy = (y + f.y0) as f32 * px + 0.5 * px;
            for (x, p) in row.iter_mut().enumerate() {
                let gx = (x + f.x0) as f32 * px + 0.5 * px;
                let patch = crate::smoothstep(0.0, 0.45, patches.get(gx, gy)) * k.veil;
                if patch <= 0.0 { continue; }
                let lines = if resolve > 0.0 { mean + resolve * (band_cover(voronoi_edge(gx / cell, gy / cell, seed) * cell, scatter_w, 0.75 * px) - mean) } else { mean };
                let a = VEIL * patch * lines * film.map_or(1.0, |m| crate::smoothstep(0.0, RAW_FILM, m[y * f.w + x]));
                for ch in 0..3 { p[ch] += (milk[ch] - p[ch]) * a; }
            }
        });
    }
}

const THICK_UM: [f32; 2] = [150.0, 700.0];
const WALL_THIN: f32 = 0.5;
const WALL_THICK: f32 = 0.15;
const SLOT: f32 = 0.35;
const RAW_FILM: f32 = 0.2;
const GROUND_WALL: [f32; 3] = [0.52, 0.44, 0.32];
const VEIL_CELL: f32 = 0.3;
const VEIL: f32 = 0.05;

fn voronoi_edge(x: f32, y: f32, seed: u64) -> f32 {
    let ((cx, cy), mut d1, mut d2, mut s1, mut sites, mut k) = ((x.floor() as i64, y.floor() as i64), f32::MAX, f32::MAX, [0.0; 2], [[0.0; 2]; 9], 0);
    for j in -1..=1 {
        for i in -1..=1 {
            let s = [(cx + i) as f32 + hash2(cx + i, cy + j, seed), (cy + j) as f32 + hash2(cx + i, cy + j, seed ^ 0x5)];
            sites[k] = s; k += 1;
            let dd = (s[0] - x).powi(2) + (s[1] - y).powi(2);
            if dd < d1 { d1 = dd; s1 = s; }
        }
    }
    for s in sites {
        if s != s1 { d2 = d2.min(dot(sub([(s[0] + s1[0]) * 0.5, (s[1] + s1[1]) * 0.5], [x, y]), norm(sub(s, s1)))); }
    }
    d2.max(0.0)
}
