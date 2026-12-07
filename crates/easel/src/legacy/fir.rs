//! Legacy firs and fir woods grown into drawn silhouettes/skylines.

#![allow(dead_code)]

use super::geom::{P, dist2, norm2, poly_spans};
use paint::noise::Fbm;
use paint::{Frame, Mask, Rng, Shape, lerp, smoothstep};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug)]
pub struct FirHabit {
    pub tiers: f32, pub per_whorl: (u32, u32), pub inter: f32, pub fill: (f32, f32),
    pub gap: f32, pub broken: f32, pub dead_below: f32, pub crook: f32, pub kink: f32,
    pub rise: (f32, f32), pub droop: f32, pub upturn: f32, pub pad: f32, pub clumpy: f32,
    pub bare_inner: f32, pub wind: f32, pub trunk: f32, pub dead_top: f32,
}

impl FirHabit {
    pub fn spire() -> Self { FirHabit { tiers: 28.0, per_whorl: (4, 6), inter: 1.2, fill: (0.78, 1.02), gap: 0.06, broken: 0.04, dead_below: 0.1, crook: 0.006, kink: 0.12, rise: (0.55, -0.35), droop: 0.35, upturn: 0.35, pad: 1.3, clumpy: 0.3, bare_inner: 0.1, wind: 0.0, trunk: 0.028, dead_top: 0.0 } }
    pub fn old() -> Self { FirHabit { tiers: 20.0, inter: 1.0, fill: (0.6, 1.05), gap: 0.18, broken: 0.22, dead_below: 0.32, crook: 0.02, kink: 0.6, rise: (0.35, -0.7), droop: 0.6, upturn: 0.22, pad: 1.5, clumpy: 0.7, bare_inner: 0.28, trunk: 0.04, dead_top: 0.35, ..Self::spire() } }
    pub fn young() -> Self { FirHabit { tiers: 13.0, inter: 1.8, fill: (0.84, 1.02), gap: 0.02, broken: 0.0, dead_below: 0.0, crook: 0.004, kink: 0.0, rise: (0.8, -0.05), droop: 0.2, upturn: 0.3, pad: 1.35, clumpy: 0.12, bare_inner: 0.04, trunk: 0.03, ..Self::spire() } }
    pub fn storm() -> Self { FirHabit { tiers: 22.0, per_whorl: (3, 5), inter: 0.8, fill: (0.5, 1.02), gap: 0.16, broken: 0.16, dead_below: 0.22, crook: 0.02, kink: 0.3, rise: (0.3, -0.45), droop: 0.45, upturn: 0.15, pad: 1.05, clumpy: 0.55, bare_inner: 0.22, wind: 0.8, trunk: 0.035, dead_top: 0.15 } }
    pub fn named(name: &str) -> Option<Self> {
        Some(match name { "spire" | "spruce" => Self::spire(), "old" | "ragged" => Self::old(), "young" => Self::young(), "storm" => Self::storm(), _ => return None })
    }
}

#[derive(Clone, Debug)]
pub struct Bough {
    pub pts: Vec<P>, pub w: Vec<f32>, pub pad: Vec<P>,
    pub z: f32, pub side: f32, pub t: f32, pub dead: bool, pub broken: bool, pub minor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Under, Top, Twig }
impl Kind { pub fn name(self) -> &'static str { match self { Kind::Under => "under", Kind::Top => "top", Kind::Twig => "twig" } } }

#[derive(Clone, Debug)]
pub struct Hatch { pub pts: [P; 3], pub w: f32, pub lit: f32, pub z: f32, pub bough: usize, pub kind: Kind }

#[derive(Clone, Debug)]
pub struct Fir {
    pub leader: Vec<P>, pub leader_w: Vec<f32>, pub leader_dead_from: usize,
    pub boughs: Vec<Bough>, pub strokes: Vec<Hatch>,
    pub apex: P, pub foot: P, pub crown_base: f32, pub tier: f32, pub hatch: f32,
    pub envelope: Vec<P>, pub sun: (f32, f32, f32), pub seed: u64,
}

fn span_at(poly: &[P], y: f32, x: f32) -> Option<(f32, f32)> {
    poly_spans(poly, y).into_iter().min_by(|a, b| {
        let d = |s: &(f32, f32)| if x < s.0 { s.0 - x } else if x > s.1 { x - s.1 } else { 0.0 };
        d(a).total_cmp(&d(b))
    })
}

fn x_at_y(line: &[P], y: f32) -> f32 {
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
        if y >= lo && y <= hi && hi > lo { return a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0); }
    }
    let (f, l) = (line[0], line[line.len() - 1]);
    if (y - f.1).abs() < (y - l.1).abs() { f.0 } else { l.0 }
}

fn width_at_y(line: &[P], w: &[f32], y: f32) -> f32 {
    line.iter().zip(w).min_by(|a, b| (a.0.1 - y).abs().total_cmp(&(b.0.1 - y).abs())).map_or(w[0], |(_, &wi)| wi)
}

impl Fir {
    pub fn grow(envelope: &[P], foot: Option<P>, habit: &FirHabit, sun: (f32, f32, f32), seed: u64) -> Fir {
        let mut rng = Rng::new(seed ^ 0xF1F1_2024);
        let env = envelope.to_vec();
        let apex = *env.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let y_bot = env.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        let hc = (y_bot - apex.1).max(1.0);
        let foot = foot.unwrap_or_else(|| {
            let x = span_at(&env, y_bot - 0.04 * hc, apex.0).map_or(apex.0, |s| 0.5 * (s.0 + s.1));
            (x, y_bot + 0.015 * hc)
        });
        let h = (foot.1 - apex.1).max(1.0);
        let m = 48usize;
        let wander = Fbm::new((seed as u32) ^ 0x1ead, 3, 0.35);
        let kink = rng.chance(habit.kink).then(|| (rng.range(0.7, 0.9), rng.range(-1.0, 1.0) * rng.range(0.012, 0.03) * h));
        let (mut leader, mut leader_w) = (Vec::with_capacity(m + 1), Vec::with_capacity(m + 1));
        for i in 0..=m {
            let t = i as f32 / m as f32;
            let mut x = lerp(foot.0, apex.0, t) + wander.get(t * 2.0, 0.5) * habit.crook * h * 4.0 * t * (1.0 - t) + habit.wind * 0.03 * h * (PI * t).sin();
            if let Some((tk, d)) = kink && t > tk { x += d * (1.0 - (t - tk) / (1.0 - tk)) * smoothstep(tk, tk + 0.015, t); }
            leader.push((x, lerp(foot.1, apex.1, t)));
            leader_w.push((habit.trunk * h * (1.0 - t).powf(0.85)).max(0.35));
        }
        let leader_dead_from = if rng.chance(habit.dead_top) { (m as f32 * rng.range(0.9, 0.96)) as usize } else { m + 1 };
        let sp = hc / (habit.tiers * rng.range(0.9, 1.1)).max(3.0);
        let (gapz, tuft) = (Fbm::new((seed as u32) ^ 0x9a95, 2, 0.12), Fbm::new((seed as u32) ^ 0x7af7, 2, 0.22));
        let mut boughs = Vec::new();
        let bough = |rng: &mut Rng, y0: f32, phi: f32, scale: f32, minor: bool, stub: bool| {
            let t = ((y0 - apex.1) / hc).clamp(0.0, 1.2);
            let (ax, c, sz) = (x_at_y(&leader, y0), phi.cos(), phi.sin());
            let reach = |y: f32| span_at(&env, y, ax).map_or(0.0, |(xl, xr)| lerp((ax - xl).max(0.0), (xr - ax).max(0.0), 0.5 * (1.0 + c)));
            let dead = stub || (habit.dead_below > 0.0 && rng.f() < smoothstep(1.0 - habit.dead_below, 1.0, t) * 1.15);
            let mut fill = rng.range(habit.fill.0, habit.fill.1) * scale;
            if habit.wind != 0.0 && c * habit.wind < 0.0 { fill *= 1.0 - 0.65 * habit.wind.abs() * c.abs(); }
            if dead { fill *= rng.range(0.35, 0.8); }
            let a0 = lerp(habit.rise.0, habit.rise.1, t.min(1.0)) + rng.normal() * 0.1 - if dead { 0.2 } else { 0.0 };
            let sag = habit.droop * (0.2 + 0.8 * t.min(1.0)) * (1.0 + 0.25 * rng.normal()).max(0.3);
            let up = if dead { 0.0 } else { habit.upturn * (0.6 + 0.4 * t.min(1.0)) };
            let lift = |s: f32| a0.tan() * s - sag * s * s + up * 2.2 * (s - 0.55).max(0.0).powi(2);
            let mut l = if stub { hc * 0.05 * rng.range(0.4, 1.4) } else { reach(y0) * fill };
            if !stub {
                for _ in 0..2 {
                    let r = reach(y0 - l * lift(1.0) - 0.1 * l * sz);
                    if l * c.abs() > r * 1.02 && c.abs() > 0.2 { l = r * 1.02 / c.abs(); }
                }
            }
            if l < 0.6 { return None; }
            let broken = !stub && rng.chance(if dead { 0.5 } else { habit.broken });
            let end = if broken { rng.range(0.35, 0.8) } else { 1.0 };
            let w0 = (width_at_y(&leader, &leader_w, y0) * 0.5 * (l / (0.25 * h)).sqrt().min(1.0)).max(0.25) * if minor { 0.7 } else { 1.0 };
            let pad_d = habit.pad * sp * rng.range(0.8, 1.25) * (l / (0.07 * h)).sqrt().clamp(0.55, 1.0);
            let tseed = rng.range(0.0, 100.0);
            let (mut pts, mut w, mut pad) = (Vec::with_capacity(11), Vec::with_capacity(11), Vec::with_capacity(11));
            for k in 0..=10 {
                let s = end * k as f32 / 10.0;
                let r = l * s;
                pts.push((ax + r * c + habit.wind * 0.3 * l * s * s, y0 - l * lift(s) - 0.1 * r * sz));
                w.push((w0 * (1.0 - 0.8 * s)).max(0.15));
                if dead {
                    pad.push((0.0, 0.0));
                } else {
                    let inner = if minor { 0.0 } else { 0.5 * (1.0 - habit.bare_inner * 2.5).max(0.0) };
                    let mut e = lerp(inner, 1.0, smoothstep(habit.bare_inner, habit.bare_inner + 0.2, s)) * (1.0 - 0.3 * smoothstep(0.8, 1.0, s));
                    e *= lerp(1.0, smoothstep(-0.15, 0.35, tuft.get(tseed + s * 3.0, tseed)), habit.clumpy);
                    if broken { e *= 1.0 - smoothstep(end - 0.15, end, s) * 0.6; }
                    pad.push((0.28 * pad_d * e, pad_d * e));
                }
            }
            let side = if pts.last().unwrap().0 < ax { -1.0 } else { 1.0 };
            Some(Bough { side, pts, w, pad, z: l * sz, t, dead, broken, minor })
        };

        let mut y = apex.1 + sp * rng.range(0.25, 0.5);
        while y < y_bot {
            let t = (y - apex.1) / hc;
            let pmiss = habit.gap * (0.4 + 1.8 * smoothstep(0.0, 0.45, gapz.get(t * 3.0, 1.0)));
            let n = rng.range(habit.per_whorl.0 as f32, habit.per_whorl.1 as f32 + 1.0) as u32;
            let phi0 = rng.range(0.0, TAU);
            for k in 0..n {
                if !rng.chance(pmiss) {
                    let phi = phi0 + k as f32 * TAU / n as f32 + rng.normal() * 0.3;
                    let yy = y + rng.normal() * sp * 0.05;
                    if let Some(b) = bough(&mut rng, yy, phi, 1.0, false, false) { boughs.push(b); }
                }
            }
            for _ in 0..(habit.inter + rng.f()) as u32 {
                if !rng.chance(pmiss) {
                    let yy = y + rng.range(0.2, 0.9) * sp;
                    let (phi, sc) = (rng.range(0.0, TAU), rng.range(0.3, 0.6));
                    if yy < y_bot && let Some(b) = bough(&mut rng, yy, phi, sc, true, false) { boughs.push(b); }
                }
            }
            y += sp * rng.range(0.72, 1.28) * (1.0 + 0.2 * (t - 0.5));
        }
        let mut yb = y_bot + sp * rng.range(0.3, 1.0);
        while yb < foot.1 - sp * 0.5 {
            let phi = rng.range(0.0, TAU);
            if rng.chance(0.55) && let Some(b) = bough(&mut rng, yb, phi, 1.0, true, true) { boughs.push(b); }
            yb += sp * rng.range(0.5, 1.4);
        }
        boughs.sort_by(|a, b| a.z.total_cmp(&b.z));

        let mut fir = Fir { leader, leader_w, leader_dead_from, boughs, strokes: vec![], apex, foot, crown_base: y_bot, tier: sp, hatch: (sp * 0.17).clamp(0.45, 3.0), envelope: env, sun, seed };
        fir.strokes = fir.lay_strokes(&mut rng);
        fir
    }

    fn light(&self, b: &Bough, s: f32, top: bool, q: P) -> f32 {
        let (sx, sy, sz) = self.sun;
        let ax = x_at_y(&self.leader, q.1);
        let r = span_at(&self.envelope, q.1, ax).map_or(1.0, |(l, r)| (r - l) * 0.5).max(1.0);
        let d = (sx * sx + sy * sy + sz * sz).sqrt().max(1e-6);
        let (sx, sy, sz) = (sx / d, sy / d, sz / d);
        let side = ((q.0 - ax) / r).clamp(-1.2, 1.2) * sx * 1.4;
        let front = (b.z / (r + 1.0)).clamp(-1.0, 1.0) * sz * 0.5;
        let upper = if top { -sy * 0.35 } else { -0.05 };
        (0.42 + 0.45 * side + front + upper + (0.5 - b.t) * 0.3 + (s - 0.5) * 0.35).clamp(0.0, 1.0)
    }

    fn lay_strokes(&self, rng: &mut Rng) -> Vec<Hatch> {
        let (mut out, hw) = (Vec::new(), self.hatch);
        for (bi, b) in self.boughs.iter().enumerate() {
            let n = b.pts.len();
            let seg: Vec<f32> = b.pts.windows(2).map(|p| dist2(p[0], p[1])).collect();
            let len: f32 = seg.iter().sum();
            if len < 0.5 { continue; }
            if b.dead {
                for _ in 0..(len / (self.tier * 0.6)).ceil() as usize {
                    let i = ((rng.range(0.25, 0.95) * (n - 1) as f32) as usize).min(n - 2);
                    let p = b.pts[i];
                    let dir = norm2((b.pts[i + 1].0 - p.0, b.pts[i + 1].1 - p.1));
                    let (sn, c) = (rng.range(0.4, 0.9) * if rng.chance(0.6) { 1.0 } else { -1.0 }).sin_cos();
                    let (d2, l) = ((dir.0 * c - dir.1 * sn, dir.0 * sn + dir.1 * c), self.tier * rng.range(0.25, 0.6));
                    let e = (p.0 + d2.0 * l, p.1 + d2.1 * l + l * 0.2);
                    out.push(Hatch { pts: [p, ((p.0 + e.0) * 0.5, (p.1 + e.1) * 0.5), e], w: hw * 0.35, lit: 0.3, z: b.z, bough: bi, kind: Kind::Twig });
                }
                continue;
            }
            let step = hw * rng.range(0.9, 1.25);
            let (mut at, mut i, mut acc) = (rng.range(0.0, step), 0, 0.0);
            while at < len {
                while i < seg.len() - 1 && acc + seg[i] < at { acc += seg[i]; i += 1; }
                let f = ((at - acc) / seg[i].max(1e-6)).clamp(0.0, 1.0);
                let (a, c) = (b.pts[i], b.pts[i + 1]);
                let (p, pa, pb, s) = ((lerp(a.0, c.0, f), lerp(a.1, c.1, f)), lerp(b.pad[i].0, b.pad[i + 1].0, f), lerp(b.pad[i].1, b.pad[i + 1].1, f), at / len);
                at += step * rng.range(0.7, 1.3);
                if pb < hw * 0.6 || rng.chance(0.08) { continue; }
                let dir = norm2((c.0 - a.0, c.1 - a.1));
                let nu = if dir.0 >= 0.0 { (dir.1, -dir.0) } else { (-dir.1, dir.0) };
                let start = (p.0 + nu.0 * pa * rng.range(0.2, 1.0), p.1 + nu.1 * pa * rng.range(0.2, 1.0));
                let k = rng.range(0.4, 0.78);
                let hang = norm2((lerp(dir.0, 0.0, k) + rng.normal() * 0.08, lerp(dir.1, 1.0, k)));
                let l = (pa + pb) * rng.range(0.7, 1.15);
                let bend = rng.normal() * 0.12 * l;
                let mid = (start.0 + hang.0 * l * 0.5 - hang.1 * bend, start.1 + hang.1 * l * 0.5 + hang.0 * bend);
                let end = (start.0 + hang.0 * l, start.1 + hang.1 * l);
                out.push(Hatch { pts: [start, mid, end], w: hw, lit: (self.light(b, s, false, start) + rng.normal() * 0.07).clamp(0.0, 1.0), z: b.z, bough: bi, kind: Kind::Under });
                if pa > hw * 0.3 && rng.chance(0.3) {
                    let (l2, d2) = (self.tier * rng.range(0.25, 0.5), norm2((dir.0, dir.1 - rng.range(0.0, 0.25))));
                    let s0 = (p.0 + nu.0 * pa, p.1 + nu.1 * pa);
                    let e2 = (s0.0 + d2.0 * l2, s0.1 + d2.1 * l2);
                    out.push(Hatch { pts: [s0, ((s0.0 + e2.0) * 0.5, (s0.1 + e2.1) * 0.5 - l2 * 0.04), e2], w: hw * 0.8, lit: (self.light(b, s, true, s0) + rng.normal() * 0.07).clamp(0.0, 1.0), z: b.z, bough: bi, kind: Kind::Top });
                }
            }
        }
        out
    }

    fn needle_shape(&self, mut shape: Shape) -> Shape {
        for b in self.boughs.iter().filter(|b| !b.dead && !b.pad.iter().all(|p| p.1 < 0.05)) {
            let (mut up, mut down, n) = (Vec::with_capacity(b.pts.len() * 2), Vec::with_capacity(b.pts.len()), b.pts.len());
            for k in 0..n {
                let (a, c) = (b.pts[k.saturating_sub(1)], b.pts[(k + 1).min(n - 1)]);
                let dir = norm2((c.0 - a.0, c.1 - a.1));
                let nu = if dir.0 >= 0.0 { (dir.1, -dir.0) } else { (-dir.1, dir.0) };
                let ((pa, pb), p) = (b.pad[k], b.pts[k]);
                up.push((p.0 + nu.0 * pa, p.1 + nu.1 * pa));
                down.push((p.0 + dir.0 * pb * 0.15, p.1 + pb * 0.78));
            }
            down.reverse();
            up.extend(down);
            shape = shape.add(Shape::new().poly(&up));
        }
        for s in self.strokes.iter().filter(|s| s.kind != Kind::Twig) {
            shape = shape.ribbon(&s.pts, &[s.w * 0.9, s.w * 0.75, s.w * 0.2]);
        }
        shape
    }

    fn wood_shape(&self, mut shape: Shape, from: usize) -> Shape {
        let i = from.min(self.leader.len() - 2);
        shape = shape.ribbon(&self.leader[i..], &self.leader_w[i..]);
        for b in &self.boughs { shape = shape.ribbon(&b.pts, &b.w); }
        shape
    }

    pub fn needles(&self, f: Frame) -> Mask { Mask::from_shape(f, self.needle_shape(Shape::new())) }
    pub fn wood(&self, f: Frame) -> Mask { Mask::from_shape(f, self.wood_shape(Shape::new(), 0)) }
    pub fn mask(&self, f: Frame) -> Mask { Mask::from_shape(f, self.wood_shape(self.needle_shape(Shape::new()), 0)) }
    pub fn trunk(&self, f: Frame) -> Mask {
        let cut = self.crown_base - self.tier;
        let (pts, w): (Vec<_>, Vec<_>) = self.leader.iter().copied().zip(&self.leader_w).filter(|(p, _)| p.1 >= cut).unzip();
        let mut shape = if pts.len() >= 2 { Shape::new().ribbon(&pts, &w) } else { Shape::new() };
        for b in self.boughs.iter().filter(|b| b.dead && b.t > 1.0) { shape = shape.ribbon(&b.pts, &b.w); }
        Mask::from_shape(f, shape)
    }
    pub fn lit(&self, f: Frame, from: f32) -> Mask {
        let mut shape = Shape::new();
        for s in self.strokes.iter().filter(|s| s.kind != Kind::Twig && s.lit >= from) {
            shape = shape.ribbon(&s.pts, &[s.w * 1.3, s.w * 1.1, s.w * 0.4]);
        }
        Mask::from_shape(f, shape).mul(&self.needles(f))
    }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut add = |p: P, r: f32| b = (b.0.min(p.0 - r), b.1.min(p.1 - r), b.2.max(p.0 + r), b.3.max(p.1 + r));
        for &p in &self.leader { add(p, 1.0); }
        for bo in &self.boughs { for (&p, pd) in bo.pts.iter().zip(&bo.pad) { add(p, pd.1); } }
        b
    }
}

pub fn envelope_for(habit: &str, apex: P, base: f32, halfw: f32, seed: u64) -> Vec<P> {
    let mut rng = Rng::new(seed ^ 0xE57E);
    let h = (base - apex.1).max(1.0);
    let lean = rng.normal() * 0.02 * h;
    let (pw, bulge) = match habit { "young" => (0.85, 0.05), "old" | "ragged" => (0.6, 0.12), "storm" => (0.7, 0.08), _ => (0.9, 0.0) };
    let rough = Fbm::new(seed as u32 ^ 0x5eed, 2, 0.3);
    let side = |sgn: f32, rng: &mut Rng| -> Vec<P> {
        let asym = 1.0 + rng.normal() * 0.1;
        (0..=16).map(|i| {
            let t = i as f32 / 16.0;
            let r = halfw * asym * (t.powf(pw) + bulge * (PI * t).sin()) * (1.0 + 0.18 * rough.get(t * 3.0, sgn * 5.0)) * (1.0 - 0.15 * smoothstep(0.92, 1.0, t));
            (apex.0 + lean * (1.0 - t) + sgn * r.max(0.0), apex.1 + t * h)
        }).collect()
    };
    let mut pts = side(1.0, &mut rng);
    let mut left = side(-1.0, &mut rng);
    left.reverse();
    pts.extend(left);
    pts.pop();
    pts
}

#[derive(Clone, Debug)]
pub struct Wood { pub rows: Vec<Row>, pub skyline: Vec<P>, pub foot: Vec<P>, pub horizon: f32 }
#[derive(Clone, Debug)]
pub struct Row { pub trees: Vec<Fir>, pub scale: f32, pub haze: f32, pub foot: Vec<P> }
#[derive(Clone, Debug)]
pub struct WoodSpec {
    pub rows: usize, pub count: usize, pub horizon: Option<f32>, pub recede: f32, pub air: f32,
    pub width: (f32, f32), pub mix: (f32, f32, f32), pub bare: (f32, f32), pub sun: (f32, f32, f32),
}
impl Default for WoodSpec {
    fn default() -> Self { WoodSpec { rows: 4, count: 12, horizon: None, recede: 0.5, air: 0.4, width: (0.2, 0.32), mix: (0.7, 0.18, 0.12), bare: (0.06, 0.18), sun: (-0.55, -0.75, 0.35) } }
}

fn along(line: &[P], x: f32) -> f32 {
    if line.len() == 1 { return line[0].1; }
    for w in line.windows(2) {
        let (a, b) = if w[0].0 <= w[1].0 { (w[0], w[1]) } else { (w[1], w[0]) };
        if x >= a.0 && x <= b.0 && b.0 > a.0 { return a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1); }
    }
    let (f, l) = (line[0], line[line.len() - 1]);
    if (x - f.0).abs() < (x - l.0).abs() { f.1 } else { l.1 }
}

impl Wood {
    pub fn grow(skyline: &[P], foot: &[P], spec: &WoodSpec, seed: u64) -> Wood {
        let mut rng = Rng::new(seed ^ 0x3001);
        let (x0, x1) = skyline.iter().fold((f32::MAX, f32::MIN), |b, p| (b.0.min(p.0), b.1.max(p.0)));
        let mean_h = ((0..16).map(|i| { let x = lerp(x0, x1, (i as f32 + 0.5) / 16.0); along(foot, x) - along(skyline, x) }).sum::<f32>() / 16.0).max(4.0);
        let horizon = spec.horizon.unwrap_or(foot.iter().map(|p| p.1).sum::<f32>() / foot.len() as f32 - 0.12 * mean_h);
        let mut rows = Vec::new();
        for r in 0..spec.rows.max(1) {
            let (s, haze) = (1.0 / (1.0 + r as f32 * spec.recede), 1.0 - (-(r as f32) * spec.air).exp());
            let n = ((spec.count as f32) * (1.0 + r as f32 * 0.55)).round().max(1.0) as usize;
            let pad = (x1 - x0) * 0.02;
            let xs = paint::noise::uneven(n, x0 + pad, x1 - pad, 0.6, 0.45, (seed as u32).wrapping_add(r as u32 * 7919));
            let row_foot: Vec<P> = (0..=24).map(|i| { let x = lerp(x0, x1, i as f32 / 24.0); (x, horizon + (along(foot, x) - horizon) * s) }).collect();
            let mut trees = Vec::new();
            for (k, &x) in xs.iter().enumerate() {
                let x = x + rng.normal() * (x1 - x0) / n as f32 * 0.12;
                let ft = along(&row_foot, x);
                let mut h = (along(foot, x) - along(skyline, x)) * s;
                h *= if r == 0 {
                    let u = rng.f();
                    if u < 0.1 { rng.range(1.04, 1.12) } else if u < 0.35 { rng.range(0.78, 0.94) } else { rng.range(0.94, 1.02) }
                } else { rng.range(0.78, 1.18) };
                if h < 3.0 { continue; }
                let u = rng.f() * (spec.mix.0 + spec.mix.1 + spec.mix.2);
                let hab = if u < spec.mix.0 { "spire" } else if u < spec.mix.0 + spec.mix.1 { "old" } else { "young" };
                let mut habit = FirHabit::named(hab).unwrap();
                habit.tiers = (habit.tiers * (h / 220.0).clamp(0.3, 1.0)).max(6.0);
                let bare = if hab == "young" { rng.range(0.0, 0.04) } else { rng.range(spec.bare.0, spec.bare.1) };
                let halfw = 0.5 * h * rng.range(spec.width.0, spec.width.1);
                let tseed = seed.wrapping_mul(31).wrapping_add((r * 1000 + k) as u64);
                let env = envelope_for(hab, (x, ft - h), ft - h * bare, halfw, tseed);
                trees.push(Fir::grow(&env, Some((x + rng.normal() * halfw * 0.05, ft)), &habit, spec.sun, tseed));
            }
            rows.push(Row { trees, scale: s, haze, foot: row_foot });
        }
        Wood { rows, skyline: skyline.to_vec(), foot: foot.to_vec(), horizon }
    }

    pub fn needles(&self, f: Frame, r: usize) -> Mask { Mask::from_shape(f, self.rows[r].trees.iter().fold(Shape::new(), |s, t| t.needle_shape(s))) }
    pub fn wood(&self, f: Frame, r: usize) -> Mask { Mask::from_shape(f, self.rows[r].trees.iter().fold(Shape::new(), |s, t| t.wood_shape(s, 0))) }
    pub fn all(&self, f: Frame, r: usize) -> Mask { Mask::from_shape(f, self.rows[r].trees.iter().fold(Shape::new(), |s, t| t.wood_shape(t.needle_shape(s), 0))) }
    pub fn lit(&self, f: Frame, r: usize, from: f32) -> Mask {
        let mut shape = Shape::new();
        for t in &self.rows[r].trees {
            for s in t.strokes.iter().filter(|s| s.kind != Kind::Twig && s.lit >= from) { shape = shape.ribbon(&s.pts, &[s.w * 1.3, s.w * 1.1, s.w * 0.4]); }
        }
        Mask::from_shape(f, shape).mul(&self.needles(f, r))
    }
    pub fn floor(&self, f: Frame) -> Mask {
        let (x0, x1) = self.skyline.iter().fold((f32::MAX, f32::MIN), |b, p| (b.0.min(p.0), b.1.max(p.0)));
        let back = self.rows.last().unwrap();
        let (mut top, mut bot) = (Vec::with_capacity(98), Vec::with_capacity(49));
        for i in 0..=48 {
            let x = lerp(x0, x1, i as f32 / 48.0);
            let mut cb = along(&back.foot, x) - 0.35 * (along(&self.foot, x) - along(&self.skyline, x)) * back.scale;
            for t in &self.rows[0].trees {
                let (bx0, _, bx1, _) = t.bounds();
                if x >= bx0 && x <= bx1 { cb = cb.max(t.crown_base - t.tier); }
            }
            top.push((x, cb.min(along(&self.foot, x) - 1.0)));
            bot.push((x, along(&self.foot, x) + 1.0));
        }
        bot.reverse();
        top.extend(bot);
        Mask::from_shape(f, Shape::new().poly(&top))
    }
}
