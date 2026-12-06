//! Drawn outlines: Catmull-Rom paths with hand displacement, strokes, masks, offsets and skeletons.

use crate::bristle::{Gesture, Held, Orient};
use crate::canvas::{Canvas, Frame};
use crate::mask::Mask;
use crate::noise::Fbm;
use crate::path::{arclen, dist, length};
use crate::rng::Rng;
use crate::shape::Shape;
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub type P = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Character {
    pub wobble: f32,
    pub wobble_period: f32,
    pub facet: f32,
    pub facet_amp: f32,
    pub notch: f32,
    pub lobe: f32,
    pub lobe_height: f32,
    pub stroke_len: (f32, f32),
    pub gap: f32,
    pub gap_len: f32,
    pub overshoot: f32,
    pub overshoot_len: f32,
    pub restate: f32,
    pub restate_off: f32,
    pub pressure: f32,
    pub pressure_var: f32,
    pub underside: f32,
    pub ramps: (f32, f32),
    pub edge: f32,
    pub edge_var: f32,
    pub irregularity: f32,
}

impl Character {
    pub fn firm() -> Self {
        Character {
            wobble: 0.009, wobble_period: 0.3, facet: 0.0, facet_amp: 0.0, notch: 0.0, lobe: 0.0, lobe_height: 0.0,
            stroke_len: (0.35, 0.8), gap: 0.15, gap_len: 0.012, overshoot: 0.45, overshoot_len: 0.02, restate: 0.0,
            restate_off: 0.002, pressure: 0.75, pressure_var: 0.2, underside: 0.15, ramps: (0.08, 0.2), edge: 0.0, edge_var: 0.0, irregularity: 1.0,
        }
    }
    pub fn searching() -> Self {
        Character {
            wobble: 0.01, wobble_period: 0.18, stroke_len: (0.1, 0.28), gap: 0.3, gap_len: 0.012, overshoot: 0.85, overshoot_len: 0.045,
            restate: 0.7, restate_off: 0.008, pressure: 0.55, pressure_var: 0.35, underside: 0.2, ramps: (0.15, 0.3), edge: 0.004, edge_var: 0.5, ..Self::firm()
        }
    }
    pub fn broken() -> Self {
        Character {
            wobble: 0.006, wobble_period: 0.25, facet: 0.045, facet_amp: 0.009, notch: 0.18, stroke_len: (0.06, 0.22), gap: 0.45, gap_len: 0.01,
            overshoot: 0.3, overshoot_len: 0.015, restate: 0.1, restate_off: 0.003, pressure: 0.7, pressure_var: 0.35, underside: 0.25, ramps: (0.05, 0.15), ..Self::firm()
        }
    }
    pub fn soft() -> Self {
        Character {
            wobble: 0.01, wobble_period: 0.3, lobe: 0.06, lobe_height: 0.35, stroke_len: (0.04, 0.14), gap: 0.5, gap_len: 0.01,
            overshoot: 0.0, overshoot_len: 0.0, restate: 0.2, restate_off: 0.004, pressure: 0.45, pressure_var: 0.4, underside: 0.1, ramps: (0.2, 0.3), edge: 0.012, edge_var: 0.8, ..Self::firm()
        }
    }
    pub fn named(name: &str) -> Option<Self> {
        Some(match name { "firm" => Self::firm(), "searching" | "sketch" => Self::searching(), "broken" => Self::broken(), "soft" => Self::soft(), _ => return None })
    }
    pub fn amount(mut self, k: f32) -> Self { self.irregularity *= k.max(0.0); self }
    pub fn applied(mut self) -> Self {
        let k = self.irregularity.max(0.0);
        self.wobble *= k;
        self.facet_amp *= k;
        self.lobe_height *= k;
        self.restate_off *= k;
        self.overshoot_len *= k;
        self.notch = (self.notch * k).min(1.0);
        self.irregularity = 1.0;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Line { pub pts: Vec<P>, pub pressure: Vec<f32>, pub closed: bool, pub corners: Vec<usize> }
#[derive(Clone, Debug)]
pub struct Stroke { pub pts: Vec<P>, pub pressure: Vec<f32> }
#[derive(Clone, Debug)]
pub struct Bone { pub pts: Vec<P>, pub widths: Vec<f32> }
#[derive(Clone, Debug)]
pub struct Outline { pub lines: Vec<Line>, pub strokes: Vec<Stroke>, pub ch: Character, pub scale: f32, pub seed: u64 }

pub fn hand_scale(size: f32) -> f32 { size.max(1.0).powf(0.7) * 100f32.powf(0.3) }

fn bbox(pts: impl Iterator<Item = P>) -> (f32, f32, f32, f32) {
    pts.fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
}

fn area2(pts: &[P]) -> f32 {
    let n = pts.len();
    (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum()
}

fn cr(p0: P, p1: P, p2: P, p3: P, u: f32) -> P {
    let k = |a: P, b: P| dist(a, b).sqrt().max(1e-4);
    let t1 = k(p0, p1);
    let t2 = t1 + k(p1, p2);
    let t3 = t2 + k(p2, p3);
    let t = t1 + u * (t2 - t1);
    let l = |a: P, b: P, ta: f32, tb: f32| {
        let (wa, wb) = ((tb - t) / (tb - ta), (t - ta) / (tb - ta));
        (a.0 * wa + b.0 * wb, a.1 * wa + b.1 * wb)
    };
    let (a1, a2, a3) = (l(p0, p1, 0.0, t1), l(p1, p2, t1, t2), l(p2, p3, t2, t3));
    l(l(a1, a2, 0.0, t2), l(a2, a3, t1, t3), t1, t2)
}

fn spline(q: &[P], periodic: bool, step: f32) -> Vec<P> {
    let n = q.len();
    if n < 2 { return q.to_vec(); }
    let at = |i: isize| -> P {
        if periodic { q[i.rem_euclid(n as isize) as usize] }
        else if i < 0 { (2.0 * q[0].0 - q[1].0, 2.0 * q[0].1 - q[1].1) }
        else if i as usize >= n { (2.0 * q[n - 1].0 - q[n - 2].0, 2.0 * q[n - 1].1 - q[n - 2].1) }
        else { q[i as usize] }
    };
    let mut out = Vec::new();
    for i in 0..(if periodic { n } else { n - 1 }) as isize {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let m = ((dist(p1, p2) / (step * 0.5)).ceil() as usize).clamp(1, 4000);
        for j in 0..m { out.push(cr(p0, p1, p2, p3, j as f32 / m as f32)); }
    }
    if !periodic { out.push(q[n - 1]); }
    out
}

fn resample(pts: &[P], closed: bool, step: f32) -> Vec<P> {
    let mut p = pts.to_vec();
    if closed && p.len() > 1 { p.push(p[0]); }
    if p.len() < 2 { return pts.to_vec(); }
    let cum = arclen(&p);
    let total = *cum.last().unwrap();
    if total < 1e-6 { return vec![p[0]]; }
    let n = ((total / step).round() as usize).max(if closed { 3 } else { 1 });
    let count = if closed { n } else { n + 1 };
    let (mut out, mut k) = (Vec::with_capacity(count), 0);
    for i in 0..count {
        let s = total * i as f32 / n as f32;
        while k + 2 < cum.len() && cum[k + 1] < s { k += 1; }
        let t = ((s - cum[k]) / (cum[k + 1] - cum[k]).max(1e-9)).clamp(0.0, 1.0);
        out.push((p[k].0 + (p[k + 1].0 - p[k].0) * t, p[k].1 + (p[k + 1].1 - p[k].1) * t));
    }
    out
}

fn turning(pts: &[P], closed: bool, k: usize) -> Vec<f32> {
    let n = pts.len();
    (0..n).map(|i| {
        let (a, b) = if closed { (pts[(i + n - k % n) % n], pts[(i + k) % n]) }
            else if i < k || i + k >= n { return 0.0; }
            else { (pts[i - k], pts[i + k]) };
        let (u, v) = ((pts[i].0 - a.0, pts[i].1 - a.1), (b.0 - pts[i].0, b.1 - pts[i].1));
        let (lu, lv) = ((u.0 * u.0 + u.1 * u.1).sqrt(), (v.0 * v.0 + v.1 * v.1).sqrt());
        if lu < 1e-6 || lv < 1e-6 { 0.0 } else { ((u.0 * v.0 + u.1 * v.1) / (lu * lv)).clamp(-1.0, 1.0).acos() }
    }).collect()
}

pub fn auto_corners(pts: &[P], closed: bool, degrees: f32) -> Vec<bool> {
    let (n, t, th) = (pts.len(), turning(pts, closed, 1), degrees.to_radians());
    (0..n).map(|i| (!closed && (i == 0 || i + 1 == n)) || t[i] > th).collect()
}

fn dense_corners(pts: &[P], closed: bool, k: usize, degrees: f32) -> Vec<usize> {
    let (n, t, th) = (pts.len(), turning(pts, closed, k), degrees.to_radians());
    (0..n).filter(|&i| t[i] > th && (1..=k).all(|j| {
        let (a, b) = if closed { ((i + n - j % n) % n, (i + j) % n) } else { (i.saturating_sub(j), (i + j).min(n - 1)) };
        t[i] >= t[a] && t[i] > t[b]
    })).collect()
}

struct Along { n: Fbm, total: f32, closed: bool }
impl Along {
    fn new(seed: u32, octaves: usize, period: f32, total: f32, closed: bool) -> Self { Along { n: Fbm::new(seed, octaves, period.max(1e-3)), total, closed } }
    fn get(&self, s: f32) -> f32 {
        if self.closed {
            let (r, a) = (self.total / TAU, s / self.total.max(1e-6) * TAU);
            1.4 * self.n.get(r * a.cos() + 7.3, r * a.sin() - 3.1)
        } else {
            1.4 * self.n.get(s, 11.7)
        }
    }
}

const MAX_KNOTS: usize = 100_000;

fn knots_ln(rng: &mut Rng, total: f32, mean: f32, sigma: f32) -> Vec<f32> {
    let mean = mean.max(total / MAX_KNOTS as f32);
    let (mut s, mut x) = (vec![0.0], 0.0);
    loop {
        let nx = x + mean * (sigma * rng.normal()).exp().clamp(0.3, 3.0);
        if nx <= x || s.len() >= MAX_KNOTS { break; }
        x = nx;
        if x >= total - mean * 0.4 { break; }
        s.push(x);
    }
    s.push(total);
    s
}

fn knot_value(ks: &[f32], vs: &[f32], s: f32) -> f32 {
    let i = ks.partition_point(|&k| k <= s).clamp(1, ks.len() - 1);
    let t = ((s - ks[i - 1]) / (ks[i] - ks[i - 1]).max(1e-6)).clamp(0.0, 1.0);
    vs[i - 1] + (vs[i] - vs[i - 1]) * t
}

fn tangents(pts: &[P], closed: bool, k: usize) -> Vec<P> {
    let n = pts.len();
    (0..n).map(|i| {
        let (a, b) = if closed { (pts[(i + n - k % n) % n], pts[(i + k) % n]) } else { (pts[i.saturating_sub(k)], pts[(i + k).min(n - 1)]) };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-9);
        (dx / l, dy / l)
    }).collect()
}

fn normals(pts: &[P], closed: bool, k: usize) -> Vec<P> {
    tangents(pts, closed, k).into_iter().map(|(tx, ty)| if closed { (-ty, tx) } else { (ty, -tx) }).collect()
}

fn relax(pts: &mut [P], closed: bool, passes: usize, keep: &[usize]) {
    let n = pts.len();
    if n < 3 { return; }
    for _ in 0..passes {
        let old = pts.to_vec();
        for i in 0..n {
            if (!closed && (i == 0 || i + 1 == n)) || keep.contains(&i) { continue; }
            let (a, b) = (old[(i + n - 1) % n], old[(i + 1) % n]);
            pts[i] = (0.25 * a.0 + 0.5 * old[i].0 + 0.25 * b.0, 0.25 * a.1 + 0.5 * old[i].1 + 0.25 * b.1);
        }
    }
}

#[inline]
fn cap_eval(x: f32, y: f32, a: P, b: P, ra: f32, rb: f32) -> (f32, f32) {
    let ((bx, by), (px, py)) = ((b.0 - a.0, b.1 - a.1), (x - a.0, y - a.1));
    let h = ((px * bx + py * by) / (bx * bx + by * by).max(1e-12)).clamp(0.0, 1.0);
    let r = ra + (rb - ra) * h;
    (((px - bx * h).powi(2) + (py - by * h).powi(2)).sqrt() - r, r)
}

struct Plan { pts: Vec<P>, closed: bool, corners: Vec<usize>, room: Vec<f32> }

impl Outline {
    pub fn draw(pts: &[P], corners: &[bool], closed: bool, ch: Character, seed: u64, size: Option<f32>) -> Outline {
        let mut q = pts.to_vec();
        q.dedup_by(|a, b| dist(*a, *b) < 1e-4);
        let mut cor = if corners.len() == pts.len() && q.len() == pts.len() { corners.to_vec() } else { auto_corners(&q, closed, 60.0) };
        if closed && q.len() > 2 && area2(&q) > 0.0 { q.reverse(); cor.reverse(); }
        let (x0, y0, x1, y1) = bbox(q.iter().copied());
        let scale = size.unwrap_or_else(|| hand_scale(((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt()));
        let (step, n) = ((scale / 400.0).clamp(0.1, 1.0), q.len());
        if n < 2 { return Outline { lines: Vec::new(), strokes: Vec::new(), ch, scale, seed }; }
        let plan = if closed && n >= 3 && !cor.iter().any(|&c| c) {
            Plan { pts: resample(&spline(&q, true, step), true, step), closed: true, corners: Vec::new(), room: Vec::new() }
        } else {
            let mut idx: Vec<usize> = (0..n).filter(|&i| cor[i]).collect();
            if !closed { idx.retain(|&i| i != 0 && i != n - 1); idx.insert(0, 0); idx.push(n - 1); }
            else if n < 3 { idx = vec![0, 1]; }
            let m = idx.len();
            let mut spans: Vec<Vec<P>> = (0..if closed { m } else { m - 1 }).map(|s| {
                let (a, b) = (idx[s], idx[(s + 1) % m]);
                let (mut span, mut i) = (vec![q[a]], a);
                loop { i = (i + 1) % n; span.push(q[i]); if i == b { break; } }
                span
            }).collect();
            let (mut brng, bow) = (Rng::new(seed ^ 0xB0B0_5EED), 0.025 * (ch.applied().wobble / 0.01).min(2.0));
            for span in spans.iter_mut().filter(|s| s.len() == 2) {
                let ((a, b), k) = ((span[0], span[1]), brng.normal() * bow);
                span.insert(1, (0.5 * (a.0 + b.0) - (b.1 - a.1) * k, 0.5 * (a.1 + b.1) + (b.0 - a.0) * k));
            }
            let (mut pts, mut corners) = (Vec::new(), Vec::new());
            for span in &spans {
                let d = resample(&spline(span, false, step), false, step);
                if closed || !pts.is_empty() { corners.push(pts.len()); }
                pts.extend_from_slice(&d[..d.len() - 1]);
            }
            if !closed { pts.push(*spans.last().unwrap().last().unwrap()); corners.retain(|&c| c > 0); }
            Plan { pts, closed, corners, room: Vec::new() }
        };
        Self::from_plans(vec![plan], ch, seed, scale, step)
    }

    pub fn body(limbs: &[Bone], blend: f32, ch: Character, seed: u64, size: Option<f32>, nearest: bool) -> Outline {
        let limbs: Vec<Bone> = limbs.iter().enumerate().map(|(k, l)| {
            let mut l = l.clone();
            if k == 0 || l.pts.is_empty() || limbs[0].pts.is_empty() { return l; }
            let (r, s0, mut best) = (l.widths.first().copied().unwrap_or(1.0) * 0.5, l.pts[0], (f32::MAX, l.pts[0], 0.0));
            for (j, spine) in limbs.iter().enumerate() {
                if (!nearest && j != 0) || (nearest && j == k) { continue; }
                for i in 0..spine.pts.len() {
                    let (a, b) = (spine.pts[i], spine.pts[(i + 1).min(spine.pts.len() - 1)]);
                    let (wa, wb) = (spine.widths.get(i).or(spine.widths.last()).copied().unwrap_or(1.0), spine.widths.get(i + 1).or(spine.widths.last()).copied().unwrap_or(1.0));
                    let (bx, by) = (b.0 - a.0, b.1 - a.1);
                    let h = (((s0.0 - a.0) * bx + (s0.1 - a.1) * by) / (bx * bx + by * by).max(1e-12)).clamp(0.0, 1.0);
                    let c = (a.0 + bx * h, a.1 + by * h);
                    let d = dist(s0, c);
                    if d < best.0 { best = (d, c, 0.5 * (wa + (wb - wa) * h)); }
                }
            }
            let (d, c, rs) = best;
            if d > rs - r * 0.5 && d > 1e-4 && (!nearest || d - rs <= 2.0 * r) {
                let reach = d - rs + r;
                l.pts.insert(0, (s0.0 + (c.0 - s0.0) / d * reach, s0.1 + (c.1 - s0.1) / d * reach));
                l.widths.insert(0, l.widths.first().copied().unwrap_or(1.0));
            }
            l
        }).collect();
        let (mut caps, mut min_r, mut all) = (Vec::new(), f32::MAX, Vec::new());
        for l in &limbs {
            if l.pts.is_empty() { continue; }
            let w = |i: usize| l.widths.get(i).or(l.widths.last()).copied().unwrap_or(1.0).max(0.02) * 0.5;
            let (n, mut c) = (l.pts.len(), Vec::new());
            if n == 1 { c.push((l.pts[0], l.pts[0], w(0), w(0))); }
            for i in 0..n.saturating_sub(1) {
                let (p0, p1, p2, p3) = (
                    if i == 0 { (2.0 * l.pts[0].0 - l.pts[1].0, 2.0 * l.pts[0].1 - l.pts[1].1) } else { l.pts[i - 1] },
                    l.pts[i], l.pts[i + 1],
                    if i + 2 < n { l.pts[i + 2] } else { (2.0 * l.pts[n - 1].0 - l.pts[n - 2].0, 2.0 * l.pts[n - 1].1 - l.pts[n - 2].1) },
                );
                let (k, mut prev) = (((dist(p1, p2) / (w(i).min(w(i + 1)) * 0.5)).ceil() as usize).clamp(2, 200), p1);
                for j in 1..=k {
                    let u = j as f32 / k as f32;
                    let p = cr(p0, p1, p2, p3, u);
                    c.push((prev, p, w(i) + (w(i + 1) - w(i)) * (j - 1) as f32 / k as f32, w(i) + (w(i + 1) - w(i)) * u));
                    prev = p;
                }
            }
            for &(a, b, ra, rb) in &c {
                min_r = min_r.min(ra.min(rb));
                all.extend([(a.0 - ra, a.1 - ra), (b.0 + rb, b.1 + rb), (a.0 + ra, a.1 + ra), (b.0 - rb, b.1 - rb)]);
            }
            caps.push(c);
        }
        if caps.is_empty() { return Outline { lines: Vec::new(), strokes: Vec::new(), ch, scale: 1.0, seed }; }
        let (x0, y0, x1, y1) = bbox(all.into_iter());
        let scale = size.unwrap_or_else(|| hand_scale(((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt()));
        let (step, g) = ((scale / 400.0).clamp(0.1, 1.0), (scale / 250.0).min(min_r * 0.6).max(0.02));
        let mean_r: Vec<f32> = caps.iter().map(|c| c.iter().map(|q| q.2 + q.3).sum::<f32>() / (2.0 * c.len() as f32)).collect();
        let pad = 3.0 * g + blend * mean_r.iter().copied().fold(0.0, f32::max);
        let loops = contour_of(x0 - pad, y0 - pad, x1 + pad, y1 + pad, g, |x, y| {
            -caps.iter().enumerate().fold(f32::MAX, |acc, (li, c)| {
                let d = c.iter().fold(f32::MAX, |d, &(a, b, ra, rb)| d.min(cap_eval(x, y, a, b, ra, rb).0));
                if li == 0 { d } else { smin(acc, d, blend * mean_r[li]) }
            })
        }, 0.0);
        let mut plans = loops_to_plans(loops, step, scale);
        for pl in &mut plans {
            pl.room = pl.pts.par_iter().map(|&(x, y)| {
                caps.iter().flatten().fold((f32::MAX, 0.0), |best, &(a, b, ra, rb)| {
                    let (e, r) = cap_eval(x, y, a, b, ra, rb);
                    if e.abs() < best.0 { (e.abs(), r) } else { best }
                }).1
            }).collect();
        }
        Self::from_plans(plans, ch, seed, scale, step)
    }

    pub fn offset(&self, d: f32, amount: f32) -> Outline {
        let ch = self.ch.amount(amount);
        let seed = self.seed.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add((d * 1000.0) as i64 as u64);
        let (step, mut plans) = ((self.scale / 400.0).clamp(0.1, 1.0), Vec::new());
        let closed: Vec<&Line> = self.lines.iter().filter(|l| l.closed).collect();
        if !closed.is_empty() {
            let segs: Vec<(P, P)> = closed.iter().flat_map(|l| (0..l.pts.len()).map(|i| (l.pts[i], l.pts[(i + 1) % l.pts.len()]))).collect();
            let (x0, y0, x1, y1) = bbox(closed.iter().flat_map(|l| l.pts.iter().copied()));
            let g = (self.scale / 300.0).clamp(0.03, 1.0).min(d.abs().max(0.1) * 0.5);
            let pad = d.max(0.0) + 3.0 * g;
            plans.extend(loops_to_plans(contour_of(x0 - pad, y0 - pad, x1 + pad, y1 + pad, g, |x, y| signed_distance(&segs, x, y), -d), step, self.scale));
        }
        for l in self.lines.iter().filter(|l| !l.closed) {
            let pts: Vec<P> = l.pts.iter().zip(normals(&l.pts, false, 2)).map(|(p, n)| (p.0 + n.0 * d, p.1 + n.1 * d)).collect();
            plans.push(Plan { pts: resample(&pts, false, step), closed: false, corners: Vec::new(), room: Vec::new() });
        }
        Self::from_plans(plans, ch, seed, self.scale, step)
    }

    fn from_plans(plans: Vec<Plan>, ch: Character, seed: u64, scale: f32, step: f32) -> Outline {
        let (drawn, mut rng) = (ch.applied(), Rng::new(seed ^ 0xD1B54A32D192ED03));
        let lines: Vec<Line> = plans.into_iter().enumerate().filter(|(_, p)| p.pts.len() >= 2)
            .map(|(li, plan)| hand_line(plan, &drawn, (seed as u32).wrapping_add(li as u32 * 7919), scale, step, &mut rng)).collect();
        let mut strokes = Vec::new();
        for l in &lines { plan_strokes(l, &drawn, scale, step, &mut rng, &mut strokes); }
        Outline { lines, strokes, ch, scale, seed }
    }

    pub fn is_open(&self) -> bool { !self.lines.is_empty() && !self.lines.iter().any(|l| l.closed) }

    fn edge(&self, m: Mask) -> Mask {
        let e = self.ch.edge * self.scale;
        if e <= 0.0 { return m; }
        let (var, k) = (Fbm::new(self.seed as u32 ^ 0x5eed, 3, self.scale * 0.15), self.ch.edge_var);
        m.soften(move |x, y| e * (1.0 + k * 1.3 * var.get(x, y)).max(0.1))
    }

    pub fn mask(&self, f: Frame) -> Mask {
        let s = self.lines.iter().filter(|l| l.closed).fold(Shape::new(), |s, l| s.poly(&l.pts));
        self.edge(Mask::from_shape(f, s))
    }

    pub fn below(&self, f: Frame, bottom: f32) -> Mask {
        let s = self.lines.iter().fold(Shape::new(), |s, l| if l.closed { s.poly(&l.pts) } else { s.below(&l.pts, bottom) });
        self.edge(Mask::from_shape(f, s))
    }
    pub fn above(&self, f: Frame) -> Mask { self.below(f, -1.0) }

    pub fn band(&self, f: Frame, width: f32, taper: f32) -> Mask {
        let (mut s, sp) = (Shape::new(), (width * 0.4).max(0.2));
        for l in &self.lines {
            let pmax = l.pressure.iter().copied().fold(1e-3, f32::max);
            let (mut pts, mut pr) = (l.pts.clone(), l.pressure.clone());
            if l.closed { pts.push(pts[0]); pr.push(pr[0]); }
            let (mut keep_p, mut keep_w, mut acc) = (Vec::new(), Vec::new(), f32::MAX);
            for i in 0..pts.len() {
                if i > 0 { acc += dist(pts[i - 1], pts[i]); }
                if acc >= sp || i + 1 == pts.len() {
                    keep_p.push(pts[i]);
                    keep_w.push(width * (1.0 - taper + taper * pr[i] / pmax));
                    acc = 0.0;
                }
            }
            s = s.add(Shape::new().ribbon(&keep_p, &keep_w));
        }
        Mask::from_shape(f, s)
    }

    pub fn length(&self) -> f32 { self.lines.iter().map(line_len).sum() }

    pub fn at(&self, t: f32) -> Option<(P, P, P)> {
        let l = self.lines.first()?;
        let n = l.pts.len();
        if n < 2 { return None; }
        let (want, segs, mut acc, tan) = (t.clamp(0.0, 1.0) * line_len(l), if l.closed { n } else { n - 1 }, 0.0, tangents(&l.pts, l.closed, 2));
        for i in 0..segs {
            let ((a, b), d) = ((l.pts[i], l.pts[(i + 1) % n]), dist(l.pts[i], l.pts[(i + 1) % n]));
            if acc + d >= want || i + 1 == segs {
                let u = ((want - acc) / d.max(1e-9)).clamp(0.0, 1.0);
                let (t0, t1) = (tan[i], tan[(i + 1) % n]);
                let (tx, ty) = (t0.0 + (t1.0 - t0.0) * u, t0.1 + (t1.1 - t0.1) * u);
                let tl = (tx * tx + ty * ty).sqrt().max(1e-9);
                let tg = (tx / tl, ty / tl);
                return Some(((a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u), tg, if l.closed { (-tg.1, tg.0) } else { (tg.1, -tg.0) }));
            }
            acc += d;
        }
        None
    }

    pub fn gestures(&self, pressure: f32, shake: f32) -> Vec<Gesture> {
        self.strokes.iter().filter(|s| s.pts.len() >= 2).map(|s| {
            let pm = s.pressure.iter().sum::<f32>() / s.pressure.len() as f32;
            let knots = 12.min(s.pressure.len());
            let swell: Vec<f32> = (0..knots).map(|k| {
                s.pressure[((k as f32 / (knots - 1).max(1) as f32) * (s.pressure.len() - 1) as f32).round() as usize] / pm.max(1e-3)
            }).collect();
            let p = (pm * pressure).clamp(0.0, 1.0);
            Gesture::new(s.pts.clone()).pressure(p, p).ramps(self.ch.ramps.0, self.ch.ramps.1).swell(swell).shake(shake).orient(Orient::Across)
        }).collect()
    }

    pub fn paint(&self, c: &mut Canvas, held: &mut Held, pressure: f32, clip: Option<&Mask>) {
        for g in self.gestures(pressure, 0.3) { c.drag(held, &g, clip); }
    }
}

fn line_len(l: &Line) -> f32 {
    length(&l.pts) + if l.closed && l.pts.len() > 1 { dist(*l.pts.last().unwrap(), l.pts[0]) } else { 0.0 }
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-6 { return a.min(b); }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn signed_distance(segs: &[(P, P)], x: f32, y: f32) -> f32 {
    let (mut d2, mut inside) = (f32::MAX, false);
    for &(a, b) in segs {
        let ((bx, by), (px, py)) = ((b.0 - a.0, b.1 - a.1), (x - a.0, y - a.1));
        let h = ((px * bx + py * by) / (bx * bx + by * by).max(1e-12)).clamp(0.0, 1.0);
        d2 = d2.min((px - bx * h).powi(2) + (py - by * h).powi(2));
        if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * bx { inside = !inside; }
    }
    if inside { d2.sqrt() } else { -d2.sqrt() }
}

fn contour_of(x0: f32, y0: f32, x1: f32, y1: f32, g: f32, field: impl Fn(f32, f32) -> f32 + Sync, level: f32) -> Vec<Vec<P>> {
    let (nx, ny) = ((((x1 - x0) / g).ceil() as usize + 1).clamp(2, 3000), (((y1 - y0) / g).ceil() as usize + 1).clamp(2, 3000));
    let (gx, gy) = ((x1 - x0) / (nx - 1) as f32, (y1 - y0) / (ny - 1) as f32);
    let v: Vec<f32> = (0..nx * ny).into_par_iter().map(|k| field(x0 + (k % nx) as f32 * gx, y0 + (k / nx) as f32 * gy) - level).collect();
    let point = |e: usize| -> P {
        let (k, i, j) = (e / 2, (e / 2) % nx, (e / 2) / nx);
        let (i2, j2) = if e.is_multiple_of(2) { (i + 1, j) } else { (i, j + 1) };
        let (a, b) = (v[k], v[j2 * nx + i2]);
        let t = (a / (a - b)).clamp(0.0, 1.0);
        (x0 + (i as f32 + (i2 - i) as f32 * t) * gx, y0 + (j as f32 + (j2 - j) as f32 * t) * gy)
    };
    const NONE: u32 = u32::MAX;
    let mut next = vec![NONE; 2 * nx * ny];
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let idx = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
            let c = idx.map(|q| v[q] > 0.0);
            if c.iter().all(|&b| b) || c.iter().all(|&b| !b) { continue; }
            let edges = [2 * idx[0], 2 * idx[1] + 1, 2 * idx[3], 2 * idx[0] + 1];
            let (mut cross, mut m) = ([(0usize, false); 4], 0);
            for k in 0..4 {
                if c[k] != c[(k + 1) % 4] { cross[m] = (edges[k], c[(k + 1) % 4]); m += 1; }
            }
            let center_in = idx.iter().map(|&q| v[q]).sum::<f32>() > 0.0;
            for k in 0..m {
                if cross[k].1 {
                    next[cross[k].0] = (if m == 4 && center_in { cross[(k + m - 1) % m].0 } else { cross[(k + 1) % m].0 }) as u32;
                }
            }
        }
    }
    let mut loops = Vec::new();
    for s in 0..next.len() {
        if next[s] == NONE { continue; }
        let (mut lp, mut e) = (Vec::new(), s);
        while next[e] != NONE {
            let n = next[e] as usize;
            next[e] = NONE;
            lp.push(point(e));
            e = n;
        }
        if lp.len() >= 4 { loops.push(lp); }
    }
    loops
}

fn loops_to_plans(loops: Vec<Vec<P>>, step: f32, scale: f32) -> Vec<Plan> {
    let (min_area, min_hole) = ((scale * 0.01).powi(2), (scale * 0.08).powi(2));
    loops.into_iter().filter(|l| { let a = area2(l) * 0.5; if a > 0.0 { a > min_hole } else { -a > min_area } }).map(|l| {
        let mut pts = resample(&l, true, step);
        relax(&mut pts, true, 3, &[]);
        let corners = dense_corners(&pts, true, ((scale * 0.012 / step).round() as usize).max(2), 55.0);
        Plan { pts, closed: true, corners, room: Vec::new() }
    }).collect()
}

fn hand_line(plan: Plan, ch: &Character, seed: u32, scale: f32, step: f32, rng: &mut Rng) -> Line {
    let Plan { pts, closed, corners, room } = plan;
    let fit = |i: usize, size: f32| room.get(i).map_or(1.0, |&r| (r / size.max(1e-6)).clamp(0.12, 1.0));
    let (n, cum) = (pts.len(), arclen(&pts));
    let total = cum[n - 1] + if closed { dist(pts[n - 1], pts[0]) } else { 0.0 };
    let nrm = normals(&pts, closed, ((scale * 0.01 / step).round() as usize).clamp(1, n / 4 + 1));
    let wob = Along::new(seed, 3, ch.wobble_period * scale, total, closed);
    let press = Along::new(seed.wrapping_add(101), 3, 0.2 * scale, total, closed);
    let facet = (ch.facet > 0.0).then(|| {
        let ks = knots_ln(rng, total, ch.facet * scale, 0.5);
        let mut vs: Vec<f32> = ks.iter().map(|_| rng.normal() * ch.facet_amp * scale).collect();
        for v in &mut vs { if rng.f() < ch.notch { *v -= ch.facet_amp * scale * rng.range(1.2, 2.6); } }
        if closed { let l = vs.len(); vs[l - 1] = vs[0]; }
        (ks, vs, Along::new(seed.wrapping_add(505), 2, 0.3 * scale, total, closed))
    });
    let lobes = (ch.lobe > 0.0).then(|| {
        let group = Along::new(seed.wrapping_add(303), 2, ch.lobe * scale * 4.0, total, closed);
        [(1.0f32, 1.0f32), (0.32, 0.8)].into_iter().map(|(size, height)| {
            let ks = knots_ln(rng, total, ch.lobe * scale * size, 0.45);
            let hs: Vec<f32> = ks.windows(2).map(|w| {
                let g = if size == 1.0 { (1.0 + 0.6 * group.get(0.5 * (w[0] + w[1]))).max(0.2) } else { 1.0 };
                (w[1] - w[0]) * ch.lobe_height * height * (0.35 * rng.normal()).exp() * g
            }).collect();
            let bs = lobe_troughs(&hs, closed);
            (ks, hs, bs)
        }).collect::<Vec<_>>()
    });
    let (mut out, mut pressure) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let s = cum[i];
        let mut d = ch.wobble * scale * wob.get(s);
        if let Some((ks, vs, env)) = &facet {
            d += knot_value(ks, vs, s) * (0.5 + 1.1 * env.get(s)).clamp(0.08, 1.8) * fit(i, ch.facet * scale);
        }
        for (ks, hs, bs) in lobes.iter().flatten() {
            d += lobe_offset(ks, hs, bs, s) * fit(i, ch.lobe * scale);
        }
        out.push((pts[i].0 + nrm[i].0 * d, pts[i].1 + nrm[i].1 * d));
        pressure.push((ch.pressure * (1.0 + ch.pressure_var * press.get(s)) + ch.underside * nrm[i].1.max(0.0)).clamp(0.05, 1.0));
    }
    Line { pts: out, pressure, closed, corners }
}

fn lobe_troughs(hs: &[f32], closed: bool) -> Vec<f32> {
    let m = hs.len();
    if m == 0 { return vec![0.0]; }
    let ends = if closed { 0.5 * (hs[0] + hs[m - 1]) } else { hs[0] };
    let mut bs = Vec::with_capacity(m + 1);
    bs.push(-0.55 * ends);
    for k in 1..m { bs.push(-0.275 * (hs[k - 1] + hs[k])); }
    bs.push(-0.55 * if closed { ends } else { hs[m - 1] });
    bs
}

fn lobe_offset(ks: &[f32], hs: &[f32], bs: &[f32], s: f32) -> f32 {
    if hs.is_empty() { return 0.0; }
    let j = ks.partition_point(|&x| x <= s).clamp(1, ks.len() - 1);
    let u = ((s - ks[j - 1]) / (ks[j] - ks[j - 1]).max(1e-6)).clamp(0.0, 1.0);
    bs[j - 1] + (bs[j] - bs[j - 1]) * u + hs[j - 1] * (PI * u).sin().max(0.0).powf(0.6)
}

fn plan_strokes(l: &Line, ch: &Character, scale: f32, step: f32, rng: &mut Rng, out: &mut Vec<Stroke>) {
    let n = l.pts.len();
    if n < 2 { return; }
    let steps = |len: f32| ((len / step).round() as isize).max(1);
    let start = if l.closed { l.corners.first().copied().unwrap_or_else(|| (rng.f() * n as f32) as usize % n) } else { 0 };
    let (span, is_corner) = (if l.closed { n } else { n - 1 }, |i: usize| l.corners.contains(&(i % n)));
    let (mut lifts, mut next_lift) = (vec![0], steps(scale * rng.range(ch.stroke_len.0, ch.stroke_len.1)) as usize);
    for o in 1..span {
        if is_corner((start + o) % n) || o >= next_lift {
            if span - o > 3 { lifts.push(o); }
            next_lift = o + steps(scale * rng.range(ch.stroke_len.0, ch.stroke_len.1)) as usize;
        }
    }
    lifts.push(span);
    let (tan, nrm) = (tangents(&l.pts, l.closed, 2), normals(&l.pts, l.closed, 2));
    let idx = |o: isize| {
        if l.closed { Some((start as isize + o).rem_euclid(n as isize) as usize) }
        else if o >= 0 && (o as usize) < n { Some(o as usize) } else { None }
    };
    let gap = steps(ch.gap_len * scale);
    for w in lifts.windows(2) {
        let (a, b) = (w[0] as isize, w[1] as isize);
        let mut a2 = a;
        if a > 0 || l.closed {
            if rng.f() < ch.gap { a2 += (gap as f32 * rng.range(0.4, 1.4)) as isize; }
            else { a2 -= (gap as f32 * rng.range(0.0, 1.0)) as isize; }
        }
        if b - a2 < 2 { continue; }
        let (drift, pk, m) = ((rng.normal() * ch.restate_off * scale, rng.normal() * ch.restate_off * scale), rng.range(0.85, 1.1), (b - a2) as f32);
        let mut s = Stroke { pts: Vec::new(), pressure: Vec::new() };
        for o in a2..=b {
            let Some(i) = idx(o) else { continue };
            let off = drift.0 * (1.0 - (o - a2) as f32 / m) + drift.1 * ((o - a2) as f32 / m);
            s.pts.push((l.pts[i].0 + nrm[i].0 * off, l.pts[i].1 + nrm[i].1 * off));
            s.pressure.push((l.pressure[i] * pk).min(1.0));
        }
        let over = |rng: &mut Rng, at: usize, dir: f32, s: &mut Stroke, front: bool| {
            let (len, bend, t) = (ch.overshoot_len * scale * rng.range(0.5, 1.4), rng.normal() * 0.25, tan[at]);
            let (p0, pr, k) = (if front { s.pts[0] } else { *s.pts.last().unwrap() }, if front { s.pressure[0] } else { *s.pressure.last().unwrap() }, steps(len).max(2));
            for j in 1..=k {
                let u = j as f32 / k as f32;
                let (sa, ca) = (bend * u).sin_cos();
                let (pt, p) = ((p0.0 + dir * (t.0 * ca - t.1 * sa) * len * u, p0.1 + dir * (t.0 * sa + t.1 * ca) * len * u), pr * (1.0 - 0.6 * u));
                if front { s.pts.insert(0, pt); s.pressure.insert(0, p); } else { s.pts.push(pt); s.pressure.push(p); }
            }
        };
        if let (Some(ia), Some(ib)) = (idx(a), idx(b)) && s.pts.len() >= 2 {
            if is_corner(ib) && (l.closed || (b as usize) < n - 1) && rng.f() < ch.overshoot { over(rng, ib, 1.0, &mut s, false); }
            if is_corner(ia) && (l.closed || a > 0) && rng.f() < ch.overshoot * 0.5 { over(rng, ia, -1.0, &mut s, true); }
        }
        if s.pts.len() >= 2 { out.push(s); }
        let mut r = ch.restate;
        while r > 0.0 {
            if rng.f() < r.min(1.0) {
                let len = (b - a) as f32 * rng.range(0.4, 0.9);
                let o0 = a + (((b - a) as f32 - len).max(0.0) * rng.f()) as isize;
                let off = rng.normal() * ch.restate_off * scale * 1.5;
                let mut s = Stroke { pts: Vec::new(), pressure: Vec::new() };
                for o in o0..=o0 + len as isize {
                    if let Some(i) = idx(o) { s.pts.push((l.pts[i].0 + nrm[i].0 * off, l.pts[i].1 + nrm[i].1 * off)); s.pressure.push(l.pressure[i] * 0.7); }
                }
                if s.pts.len() >= 3 { out.push(s); }
            }
            r -= 1.0;
        }
    }
}
