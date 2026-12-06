//! Drawing on the ground: graphite pencils, black chalk, and shared drawing cell bookkeeping.

use crate::canvas::{Canvas, Frame};
use crate::color::Rgb;
use crate::mask::Mask;
use crate::path::arclen;
use crate::rng::{Rng, hash2};
use crate::surface::vnoise;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Medium { Graphite, Chalk }

#[derive(Clone, Debug)]
pub struct Lead {
    pub medium: Medium,
    pub soft: f32,
    pub flake: f32,
    pub rate: f32,
    pub cap: f32,
    pub point_mm: f32,
    pub blunt_mm: f32,
    pub bite_um: f32,
    pub crumble: f32,
}

pub fn softness(grade: &str) -> Option<f32> {
    let g = grade.trim().to_ascii_uppercase();
    match g.as_str() {
        "HB" => return Some(0.0),
        "F" => return Some(-0.5),
        _ => {}
    }
    let (num, sign) = match g.strip_suffix('H') { Some(n) => (n, -1.0), None => (g.strip_suffix('B')?, 1.0) };
    if !num.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let n: f32 = if num.is_empty() { 1.0 } else { num.parse().ok()? };
    (1.0..=9.0).contains(&n).then_some(sign * n)
}

impl Lead {
    pub fn graphite(soft: f32) -> Lead {
        let s = soft.clamp(-9.0, 9.0);
        let t = (s + 9.0) / 18.0;
        Lead {
            medium: Medium::Graphite, soft: s, flake: 0.30 - 0.25 * t.powf(0.8),
            rate: (0.8 * 1.1f32.powf(s)).min(1.0), cap: (0.64 + 0.035 * s).clamp(0.35, 0.92),
            point_mm: 0.32 + 0.04 * s.max(0.0), blunt_mm: 4000.0 * 0.72f32.powf(s),
            bite_um: 90.0 * 1.1f32.powf(s), crumble: 0.2 + 0.03 * s.max(0.0),
        }
    }
    pub fn pencil(grade: &str) -> Option<Lead> { softness(grade).map(Lead::graphite) }
    pub fn chalk() -> Lead {
        Lead { medium: Medium::Chalk, soft: 6.0, flake: 0.022, rate: 1.0, cap: 0.93, point_mm: 0.9, blunt_mm: 350.0, bite_um: 150.0, crumble: 0.5 }
    }
    pub fn width_mm(&self, worn_mm: f32) -> f32 { self.point_mm * (1.0 + 2.0 * (1.0 - (-worn_mm.max(0.0) / self.blunt_mm).exp())) }
    fn lift(&self) -> f32 { match self.medium { Medium::Graphite => 0.9, Medium::Chalk => 0.72 } }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Cell {
    pub(crate) a: f32,
    pub(crate) r: Rgb,
    pub(crate) lift: f32,
    pub(crate) floor: f32,
    pub(crate) film: f32,
    pub(crate) loose: f32,
    pub(crate) bound: f32,
    pub(crate) non_pastel: f32,
    pub(crate) non_pastel_floor: f32,
    pub(crate) optics: Option<Optics>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Optics {
    pub(crate) fixed: f32,
    pub(crate) graphite: f32,
    pub(crate) bound: Rgb,
    pub(crate) under: Rgb,
}

#[inline]
pub(crate) fn resin_darken(rgb: Rgb, wet: f32) -> Rgb {
    if wet == 0.0 { return rgb; }
    let s_k = 1.0 - wet + wet / 5.0;
    rgb.map(|r| {
        let r = r.clamp(1e-4, 0.9999);
        let ks = (1.0 - r) * (1.0 - r) / (2.0 * r) / s_k;
        1.0 + ks - (ks * ks + 2.0 * ks).sqrt()
    })
}

#[inline]
pub(crate) fn blend_into(acc_w: &mut f32, acc_c: &mut Rgb, w: f32, c: Rgb) {
    let tot = *acc_w + w;
    let den = tot.max(1e-9);
    for k in 0..3 { acc_c[k] = (acc_c[k] * *acc_w + c[k] * w) / den; }
    *acc_w = tot;
}

impl Cell {
    #[inline]
    pub(crate) fn is_sealed(&self, film: f32) -> bool { self.film < 0.0 || film > self.film + 1e-4 }
    #[inline]
    pub(crate) fn ensure_open(&mut self, film: f32, pixel: Rgb) { if self.is_sealed(film) { self.restart(film, pixel); } }

    pub(crate) fn restart(&mut self, film: f32, pixel: Rgb) {
        *self = Cell { film, optics: self.optics.map(|_| Optics { under: pixel, ..Optics::default() }), ..Cell::default() };
    }

    pub(crate) fn repaint(&self, pixel: Rgb, before: (f32, Rgb)) -> Rgb {
        let r = self.reflectance();
        cover(self.optics.map_or_else(|| uncover(pixel, before.0, before.1), |o| o.under), self.a, r)
    }

    pub(crate) fn reflectance(&self) -> Rgb {
        let Some(optics) = self.optics else { return self.r };
        let g = (self.non_pastel - self.non_pastel_floor).max(0.0);
        let b = 1.0 - (-self.bound / crate::pastel::PARTICLE_UM).exp();
        let l = 1.0 - (-self.loose / crate::pastel::PARTICLE_UM).exp();
        let base = (1.0 - b) * (1.0 - l);
        let total = self.non_pastel * base + b * (1.0 - l) + l;
        if total <= 0.0 { return [0.0; 3]; }
        [0, 1, 2].map(|k| ((optics.fixed * self.non_pastel_floor + optics.graphite * g) * base + optics.bound[k] * b * (1.0 - l) + self.r[k] * l) / total)
    }

    pub(crate) fn add_pastel(&mut self, q: f32, color: Rgb, volume: f32) {
        let a1 = (self.a + (1.0 - self.a) * q).min(0.995);
        let (old, added) = if self.optics.is_some() { (self.loose, volume) } else { (self.a * (1.0 - q), q) };
        let w = old + added;
        if w > 0.0 || self.optics.is_none() {
            let d = if self.optics.is_some() { w } else { w.max(1e-6) };
            self.r = [0, 1, 2].map(|k| ((old * self.r[k] + added * color[k]) / d).clamp(0.0, 1.0));
        }
        self.lift = (self.a * (1.0 - q) * self.lift + q * 0.55) / (self.a * (1.0 - q) + q).max(1e-6);
        self.a = a1;
    }

    pub(crate) fn deposit_pastel(&mut self, px: &mut Rgb, film: f32, dv: f32, q: f32, color: Rgb) {
        self.ensure_open(film, *px);
        let before = (self.a, self.reflectance());
        self.add_pastel(q, color, dv);
        self.loose += dv;
        *px = self.repaint(*px, before);
    }

    pub(crate) fn bind(&mut self, wet: f32) {
        let Some(mut optics) = self.optics else { return };
        let (g, b, l, dark) = ((self.non_pastel - self.non_pastel_floor).max(0.0), self.bound, self.loose, resin_darken(self.r, wet));
        if self.non_pastel > 0.0 {
            optics.fixed = (optics.fixed * self.non_pastel_floor + optics.graphite * g) / self.non_pastel;
        }
        if b + l > 0.0 {
            for k in 0..3 { optics.bound[k] = (optics.bound[k] * b + dark[k] * l) / (b + l); }
        }
        self.optics = Some(optics);
        self.floor = self.a;
        self.non_pastel_floor = self.non_pastel;
        self.bound += self.loose;
        self.loose = 0.0;
    }

    pub(crate) fn free_bound(&mut self, floor: f32, freed: f32) {
        if let Some(optics) = self.optics && self.loose + freed > 0.0 {
            let l = self.loose;
            self.r = [0, 1, 2].map(|k| (self.r[k] * l + optics.bound[k] * freed) / (l + freed));
        }
        self.floor = floor;
    }
}

#[derive(Clone)]
pub struct Drawing {
    pub(crate) cells: Vec<Cell>,
    guide: Vec<f32>,
    guide_floor: Option<Vec<f32>>,
    pub(crate) sticks: bool,
    optics: bool,
}

pub fn touch(p: f32) -> f32 {
    let t = (p / 0.12).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const GUIDE_LIFT: f32 = 0.85;
const LOOSE_RESIDUE_UM: f32 = 1e-3;

#[derive(Clone, Debug, Default)]
pub struct Mark { pub pts: Vec<(f32, f32)>, pub pressure: Vec<f32> }

impl Mark {
    pub fn length(&self) -> f32 {
        self.pts.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum()
    }
}

pub fn resample(pts: &[(f32, f32)], smooth: bool, step: f32) -> Vec<(f32, f32)> {
    if pts.len() < 2 { return pts.to_vec(); }
    let (step, n) = (step.max(0.01), pts.len());
    let at = |i: isize| pts[i.clamp(0, n as isize - 1) as usize];
    let mut out = vec![pts[0]];
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        let k = ((((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt() / step).ceil() as usize).max(1);
        for j in 1..=k {
            let t = j as f32 / k as f32;
            out.push(if smooth {
                let (t2, t3) = (t * t, t * t * t);
                let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3);
                (f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1))
            } else {
                (p1.0 + (p2.0 - p1.0) * t, p1.1 + (p2.1 - p1.1) * t)
            });
        }
    }
    out
}

fn normal(p: &[(f32, f32)], i: usize) -> (f32, f32) {
    let (a, b) = (p[i.saturating_sub(1)], p[(i + 1).min(p.len() - 1)]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
    (-dy / l, dx / l)
}

pub fn pressure_along(profile: &[f32], s: &[f32]) -> Vec<f32> {
    let total = s.last().copied().unwrap_or(0.0).max(1e-6);
    s.iter().map(|&si| match profile.len() {
        0 => 0.5,
        1 => profile[0],
        m => {
            let u = (si / total).clamp(0.0, 1.0) * (m - 1) as f32;
            let k = (u.floor() as usize).min(m - 2);
            profile[k] + (profile[k + 1] - profile[k]) * (u - k as f32)
        }
    }.clamp(0.0, 1.0)).collect()
}

pub fn hand_line(pts: &[(f32, f32)], profile: &[f32], smooth: bool, ruler: bool, tremor: f32, seed: u64) -> Mark {
    let mut p = resample(pts, smooth && !ruler, 0.25);
    if !ruler && tremor > 0.0 {
        let (s, q) = (arclen(&p), p.clone());
        for i in 0..p.len() {
            let n = normal(&q, i);
            let w = tremor * (1.4 * (vnoise(s[i] / 30.0, 0.5, seed) - 0.5) + 0.6 * (vnoise(s[i] / 4.0, 3.5, seed + 1) - 0.5));
            p[i] = (q[i].0 + n.0 * w, q[i].1 + n.1 * w);
        }
    }
    let s = arclen(&p);
    Mark { pressure: pressure_along(profile, &s), pts: p }
}

pub fn sketch_marks(pts: &[(f32, f32)], pressure: f32, passes: usize, wander: f32, smooth: bool, tremor: f32, seed: u64) -> Vec<Mark> {
    let base = resample(pts, smooth, 0.25);
    let s = arclen(&base);
    let total = s.last().copied().unwrap_or(0.0);
    if total <= 0.0 { return Vec::new(); }
    let (mut rng, mut out) = (Rng::new(seed), Vec::new());
    for k in 0..passes.max(1) {
        let (ps, amp, side) = (seed.wrapping_add(k as u64 * 7919), wander * rng.range(0.6, 1.2), wander * rng.range(-0.6, 0.6));
        let press = pressure * if k == 0 { 0.75 } else { rng.range(0.85, 1.15) };
        let (a0, a1) = (rng.range(-0.04, 0.06) * total, total + rng.range(-0.06, 0.05) * total);
        let pieces = 1 + (total / 120.0 * rng.range(0.3, 1.2)) as usize;
        let mut cuts: Vec<f32> = (1..pieces).map(|j| a0 + (a1 - a0) * (j as f32 + rng.range(-0.25, 0.25)) / pieces as f32).collect();
        cuts.insert(0, a0);
        cuts.push(a1);
        for w in cuts.windows(2) {
            let (lo, hi) = (w[0] + rng.range(0.0, 0.015) * total, w[1]);
            if hi - lo < 0.5 { continue; }
            let n = ((hi - lo) / 0.25).ceil() as usize + 1;
            let p: Vec<(f32, f32)> = (0..n).map(|j| {
                let a = lo + (hi - lo) * j as f32 / (n - 1) as f32;
                let (pt, nm) = point_at(&base, &s, a);
                let d = side + amp * (2.0 * vnoise(a / 45.0, k as f32 * 3.1, ps) - 1.0) + tremor * (vnoise(a / 4.0, 1.7, ps + 1) - 0.5);
                (pt.0 + nm.0 * d, pt.1 + nm.1 * d)
            }).collect();
            let sp = arclen(&p);
            out.push(Mark { pressure: pressure_along(&[press * 0.5, press, press * rng.range(0.8, 1.1), press * 0.4], &sp), pts: p });
        }
    }
    out
}

fn point_at(p: &[(f32, f32)], s: &[f32], a: f32) -> ((f32, f32), (f32, f32)) {
    let k = s.partition_point(|&v| v < a).clamp(1, p.len() - 1);
    let t = (a - s[k - 1]) / (s[k] - s[k - 1]).max(1e-6);
    ((p[k - 1].0 + (p[k].0 - p[k - 1].0) * t, p[k - 1].1 + (p[k].1 - p[k - 1].1) * t), normal(p, k))
}

pub(crate) fn mask_bounds(m: &Mask, level: f32, pad: f32) -> Option<(f32, f32, f32, f32)> {
    let f = m.f;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (i, &v) in m.data.iter().enumerate() {
        if v > level {
            let (x, y) = (f.ux(i % f.w), f.uy(i / f.w));
            x0 = x0.min(x - pad); y0 = y0.min(y - pad); x1 = x1.max(x + pad); y1 = y1.max(y + pad);
        }
    }
    (x0 <= x1).then_some((x0, y0, x1, y1))
}

pub(crate) fn project_rect((x0, y0, x1, y1): (f32, f32, f32, f32), ca: f32, sa: f32) -> (f32, f32, f32, f32) {
    [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].into_iter().fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |(u0, u1, v0, v1), (x, y)| {
        let (u, v) = (x * ca + y * sa, -x * sa + y * ca);
        (u0.min(u), u1.max(u), v0.min(v), v1.max(v))
    })
}

pub fn hatch_marks(m: &Mask, angle: f32, spacing: f32, length: f32, pressure: f32, seed: u64) -> Vec<Mark> {
    hatch_marks_graded(m, angle, spacing, length, pressure, false, seed)
}

pub fn hatch_marks_graded(m: &Mask, angle: f32, spacing: f32, length: f32, pressure: f32, graded: bool, seed: u64) -> Vec<Mark> {
    let level = if graded { 0.04 } else { 0.5 };
    let Some(bb) = mask_bounds(m, level, 0.0) else { return Vec::new() };
    let (f, (sa, ca)) = (m.f, angle.sin_cos());
    let ((w, h), (u0, u1, v0, v1)) = ((f.width(), f.height()), project_rect(bb, ca, sa));
    let (spacing, step, mut rng, mut out) = (spacing.max(0.2), (0.5 / f.scale).max(0.2), Rng::new(seed), Vec::new());
    let length = length.max(spacing);
    let inside = |u: f32, v: f32| {
        let (x, y) = (u * ca - v * sa, u * sa + v * ca);
        x >= 0.0 && y >= 0.0 && x < w && y < h && m.sample(x, y) > level
    };
    let mut v = v0 + rng.range(0.0, spacing);
    while v <= v1 {
        let vv = v + rng.range(-0.18, 0.18) * spacing;
        let (mut u, mut run, mut runs) = (u0, None, Vec::new());
        while u <= u1 + step {
            match (run, u <= u1 && inside(u, vv)) {
                (None, true) => run = Some(u),
                (Some(a), false) => { runs.push((a, u - step)); run = None; }
                _ => {}
            }
            u += step;
        }
        for (a, b) in runs {
            let n = ((b - a) / length).ceil().max(1.0) as usize;
            for j in 0..n {
                let sa_ = (a + (b - a) * j as f32 / n as f32 + rng.range(-0.08, 0.1) * length).max(a - 0.3 * spacing);
                let sb = (a + (b - a) * (j + 1) as f32 / n as f32 + rng.range(-0.1, 0.06) * length).min(b + 0.3 * spacing);
                if sb - sa_ < 0.4 * spacing { continue; }
                let (bow, k) = (rng.range(-0.06, 0.06) * (sb - sa_), ((sb - sa_) / 0.25).ceil() as usize + 1);
                let pts: Vec<(f32, f32)> = (0..k).map(|i| {
                    let t = i as f32 / (k - 1) as f32;
                    let (uu, off) = (sa_ + (sb - sa_) * t, vv + bow * 4.0 * t * (1.0 - t));
                    (uu * ca - off * sa, uu * sa + off * ca)
                }).collect();
                let (p, s) = (pressure * rng.range(0.85, 1.12), arclen(&pts));
                let mut pr = pressure_along(&[p * 0.8, p, p * 0.8, p * 0.25], &s);
                if graded {
                    for (q, pt) in pr.iter_mut().zip(&pts) {
                        *q *= m.sample(pt.0.clamp(0.0, w - 1e-3), pt.1.clamp(0.0, h - 1e-3)).clamp(0.0, 1.0);
                    }
                    if pr.iter().copied().fold(0.0, f32::max) < 0.03 { continue; }
                }
                out.push(Mark { pressure: pr, pts });
            }
        }
        v += spacing;
    }
    out
}

impl Drawing {
    fn new(n: usize, whole: usize, optics: bool) -> Self {
        Drawing { cells: vec![Cell { film: -1.0, optics: optics.then_some(Optics::default()), ..Cell::default() }; n], guide: vec![0.0; whole], guide_floor: None, sticks: false, optics }
    }
    pub(crate) fn layout(&self) -> u64 { if self.optics { 4 } else if self.sticks { 3 } else { 1 } }

    pub(crate) fn to_f32s(&self) -> impl Iterator<Item = f32> + '_ {
        let (sticks, optics) = (self.sticks || self.optics, self.optics);
        let cells = self.cells.iter().flat_map(move |c| {
            let q = if sticks { [c.a, c.r[0], c.r[1], c.r[2], c.lift, c.floor, c.film, c.loose, c.bound, c.non_pastel, c.non_pastel_floor] }
                else { [c.a, c.r[0], c.lift, c.floor, c.film, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] };
            let o = c.optics.unwrap_or_default();
            q.into_iter().take(if sticks { 11 } else { 5 }).chain([o.fixed, o.graphite, o.bound[0], o.bound[1], o.bound[2], o.under[0], o.under[1], o.under[2]].into_iter().take(if optics { 8 } else { 0 }))
        });
        let floor = std::iter::once(if self.guide_floor.is_some() { 1.0 } else { 0.0 }).chain(self.guide_floor.iter().flatten().copied());
        cells.chain(self.guide.iter().copied()).chain(floor)
    }

    pub(crate) fn from_f32s<E>(n: usize, whole: usize, layout: u64, mut get: impl FnMut(usize) -> Result<Vec<f32>, E>) -> Result<Option<Self>, E> {
        let sticks = layout >= 2;
        let cells: Vec<Cell> = match layout {
            4 => get(n * 19)?.as_chunks::<19>().0.iter().map(|q| Cell { a: q[0], r: [q[1], q[2], q[3]], lift: q[4], floor: q[5], film: q[6], loose: q[7], bound: q[8], non_pastel: q[9], non_pastel_floor: q[10], optics: Some(Optics { fixed: q[11], graphite: q[12], bound: [q[13], q[14], q[15]], under: [q[16], q[17], q[18]] }) }).collect(),
            3 => get(n * 11)?.as_chunks::<11>().0.iter().map(|q| Cell { a: q[0], r: [q[1], q[2], q[3]], lift: q[4], floor: q[5], film: q[6], loose: q[7], bound: q[8], non_pastel: q[9], non_pastel_floor: q[10], ..Cell::default() }).collect(),
            2 => get(n * 9)?.as_chunks::<9>().0.iter().map(|q| Cell { a: q[0], r: [q[1], q[2], q[3]], lift: q[4], floor: q[5], film: q[6], loose: q[7], bound: q[8], non_pastel: if q[7] == 0.0 && q[8] == 0.0 { q[0] } else if q[8] == 0.0 { q[5] } else { 0.0 }, non_pastel_floor: if q[8] == 0.0 { q[5] } else { 0.0 }, ..Cell::default() }).collect(),
            _ => get(n * 5)?.as_chunks::<5>().0.iter().map(|q| Cell { a: q[0], r: [q[1]; 3], lift: q[2], floor: q[3], film: q[4], non_pastel: q[0], non_pastel_floor: q[3], ..Cell::default() }).collect(),
        };
        let guide = get(whole)?;
        let has_floor = get(1)?[0];
        let guide_floor = if has_floor == 1.0 { Some(get(whole)?) } else { None };
        let ok = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        let valid = (has_floor == 0.0 || has_floor == 1.0)
            && cells.iter().all(|c| ok(c.a) && c.r.iter().all(|&v| ok(v)) && ok(c.lift) && ok(c.floor) && ok(c.non_pastel) && ok(c.non_pastel_floor) && c.film.is_finite() && c.loose.is_finite() && c.loose > -LOOSE_RESIDUE_UM && c.bound.is_finite() && c.bound >= 0.0
                && c.optics.is_none_or(|o| ok(o.fixed) && ok(o.graphite) && o.bound.into_iter().all(ok) && o.under.into_iter().all(f32::is_finite) && c.non_pastel_floor <= c.non_pastel && c.non_pastel_floor <= c.floor && c.floor + c.non_pastel - c.non_pastel_floor <= c.a + 1e-5))
            && guide.iter().chain(guide_floor.iter().flatten()).all(|&v| ok(v));
        Ok(valid.then_some(Drawing { cells, guide, guide_floor, sticks, optics: layout == 4 }))
    }
}

fn raster_segments(f: Frame, pts: &[(f32, f32)], wid: &[f32], pressure: &[f32], guide: bool) -> Vec<(usize, f32, f32)> {
    let (pxu, mut hits) = (1.0 / f.scale, Vec::new());
    let to_px = |u: f32, o: usize, n: usize| ((u * f.scale).floor() as isize - o as isize).clamp(0, n as isize) as usize;
    for i in 0..pts.len() - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        if guide && touch(pressure[i]) <= 0.0 && touch(pressure[i + 1]) <= 0.0 { continue; }
        let hw = 0.5 * wid[i].max(wid[i + 1]).max(if guide { 2.0 * pxu } else { pxu }) + pxu;
        let (px0, px1) = (to_px(a.0.min(b.0) - hw, f.x0, f.w), (to_px(a.0.max(b.0) + hw, f.x0, f.w) + 1).min(f.w));
        let (py0, py1) = (to_px(a.1.min(b.1) - hw, f.y0, f.h), (to_px(a.1.max(b.1) + hw, f.y0, f.h) + 1).min(f.h));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-12);
        for y in py0..py1 {
            let yu = f.uy(y);
            for x in px0..px1 {
                let xu = f.ux(x);
                let t = (((xu - a.0) * dx + (yu - a.1) * dy) / l2).clamp(0.0, 1.0);
                let d = ((xu - a.0 - t * dx).powi(2) + (yu - a.1 - t * dy).powi(2)).sqrt();
                let w = wid[i] + (wid[i + 1] - wid[i]) * t;
                let cov = if guide {
                    (0.5 - (d - 0.5 * w.max(2.0 * pxu)) / pxu).clamp(0.0, 1.0)
                } else {
                    (0.5 - (d - (0.5 * w).max(0.5 * pxu)) / pxu).clamp(0.0, 1.0) * (w / pxu).min(1.0)
                };
                if cov > 0.0 { hits.push((y * f.w + x, cov, pressure[i] + (pressure[i + 1] - pressure[i]) * t)); }
            }
        }
    }
    hits.sort_unstable_by(|p, q| p.0.cmp(&q.0).then(q.1.total_cmp(&p.1)));
    hits.dedup_by_key(|h| h.0);
    hits
}

fn local_top(height: &[f32], w: usize, h: usize, i: usize, rt: isize) -> f32 {
    let ((x, y), mut m) = (((i % w) as isize, (i / w) as isize), f32::MIN);
    for j in (y - rt).max(0)..=(y + rt).min(h as isize - 1) {
        let row = &height[j as usize * w..];
        for k in (x - rt).max(0)..=(x + rt).min(w as isize - 1) { m = m.max(row[k as usize]); }
    }
    m
}

impl Canvas {
    pub fn has_drawing(&self) -> bool { self.drawing.is_some() }

    pub(crate) fn drawing_mut(&mut self) -> &mut Drawing {
        let (n, whole) = (self.px.len(), self.f.full_w * self.f.full_h);
        self.drawing.get_or_insert_with(|| Box::new(Drawing::new(n, whole, self.drawing_optics)))
    }

    pub fn draw(&mut self, lead: &Lead, mark: &Mark, worn_mm: f32, seed: u64) -> f32 {
        let pts = &mark.pts;
        if pts.len() < 2 { return 0.0; }
        let (f, mmu, s) = (self.f, self.mm_per_unit, arclen(pts));
        let wid: Vec<f32> = (0..pts.len()).map(|i| lead.width_mm(worn_mm + s[i] * mmu) * (0.8 + 0.4 * mark.pressure[i]) / mmu).collect();
        let hits = raster_segments(f, pts, &wid, &mark.pressure, false);
        let guide_hits = raster_segments(f.whole(), pts, &wid, &mark.pressure, true);
        let rt = (0.35 / self.px_mm()).round().max(1.0) as isize;
        let sub = (0.15 / self.px_mm()).min(1.0);
        let (depth_k, crumble, lift) = (sub.powf(0.6), lead.crumble * sub.sqrt(), lead.lift());
        self.drawing_mut();
        let (d, film, wet, height, px) = (self.drawing.as_deref_mut().unwrap(), &self.film, &self.wet.vol, &self.height, &mut self.px);
        for (k, cov, p) in guide_hits {
            let dep = (lead.rate * cov * touch(p)).clamp(0.0, 1.0);
            d.guide[k] += (lead.cap * (0.55 + 0.45 * p) - d.guide[k]).max(0.0) * dep;
        }
        for (i, cov, p) in hits {
            if wet[i] > 1e-5 { continue; }
            let c = &mut d.cells[i];
            c.ensure_open(film[i], px[i]);
            let depth = (local_top(height, f.w, f.h, i, rt) - height[i]) * depth_k;
            let contact = (-depth.max(0.0) / (lead.bite_um * p.powf(1.2) + 3.0)).exp();
            let grain = 1.0 - crumble * hash2((i % f.w + f.x0) as i64, (i / f.w + f.y0) as i64, seed);
            let da = (lead.cap * (0.55 + 0.45 * p) - c.a).max(0.0) * (lead.rate * contact * cov * grain * touch(p)).clamp(0.0, 1.0);
            if da <= 0.0 { continue; }
            let (a1, before) = (c.a + da, (c.a, c.reflectance()));
            if let Some(o) = c.optics.as_mut() {
                let g = c.non_pastel - c.non_pastel_floor;
                o.graphite = (g * o.graphite + da * lead.flake) / (g + da);
            } else {
                c.r = c.r.map(|r| (c.a * r + da * lead.flake) / a1);
            }
            c.lift = (c.a * c.lift + da * lift) / a1;
            c.a = a1;
            c.non_pastel = (c.non_pastel + da).min(a1);
            px[i] = c.repaint(px[i], before);
        }
        s.last().copied().unwrap_or(0.0) * mmu
    }

    pub fn erase(&mut self, m: &Mask, strength: f32) {
        self.check_mask(m);
        let (f, st, rt) = (self.f, strength.clamp(0.0, 1.0), (0.35 / self.px_mm()).round().max(1.0) as isize);
        let Some(d) = self.drawing.as_deref_mut() else { return };
        let (sheet, film, wet, height, px) = (self.sheet.as_ref(), &self.film, &self.wet.vol, &self.height, &mut self.px);
        for (k, g) in d.guide.iter_mut().enumerate() {
            let mv = m.data[k].min(1.0);
            if mv <= 0.0 || *g <= 0.0 || sheet.is_some_and(|s| s.covers_whole_pixel(f, k)) { continue; }
            if self.sealed_drawing_guide {
                let (x, y) = (k % f.full_w, k / f.full_w);
                if x >= f.x0 && x < f.x0 + f.w && y >= f.y0 && y < f.y0 + f.h {
                    let i = (y - f.y0) * f.w + x - f.x0;
                    if film[i] > d.cells[i].film.max(0.0) + 1e-4 || wet[i] > 1e-5 { continue; }
                }
            }
            let floor = d.guide_floor.as_ref().map_or(0.0, |fl| fl[k]);
            *g = (*g * (1.0 - (st * mv * GUIDE_LIFT).min(0.97))).max(floor.min(*g));
        }
        let tops = (rt > 1 && px.len() > 256).then(|| crate::rag::local_max(height, f.w, f.h, rt as usize));
        for i in 0..px.len() {
            let (mv, c) = (m.data[f.whole_index(i)], &mut d.cells[i]);
            if mv <= 0.0 || c.a <= 0.0 || film[i] > c.film + 1e-4 || wet[i] > 1e-5 || sheet.is_some_and(|s| s.over[i]) { continue; }
            let top = tops.as_ref().map_or_else(|| local_top(height, f.w, f.h, i, rt), |t| t[i]);
            let reach = 1.0 - ((top - height[i]) / 10.0).clamp(0.0, 1.0);
            let take = (st * mv.min(1.0) * c.lift * (0.55 + 0.4 * reach)).min(0.97);
            let (a1, before) = ((c.a * (1.0 - take)).max(c.floor.min(c.a)), (c.a, c.reflectance()));
            if c.loose > 0.0 && take > 0.0 {
                let rem = c.a - c.floor;
                c.loose *= if rem > 0.0 { (a1 - c.floor).max(0.0) / rem } else { 0.0 };
            }
            if c.optics.is_some() {
                let keep = if c.a > c.floor { (a1 - c.floor) / (c.a - c.floor) } else { 0.0 };
                c.non_pastel = c.non_pastel_floor + (c.non_pastel - c.non_pastel_floor) * keep;
            } else {
                c.non_pastel = (c.non_pastel * (1.0 - take)).max(c.non_pastel_floor.min(c.non_pastel));
            }
            c.a = a1;
            px[i] = c.repaint(px[i], before);
        }
    }

    pub fn fix_drawing(&mut self, m: Option<&Mask>) {
        if let Some(m) = m { self.check_mask(m); }
        let f = self.f;
        let Some(d) = self.drawing.as_deref_mut() else { return };
        let sheet = self.sheet.as_ref();
        for (i, c) in d.cells.iter_mut().enumerate() {
            if m.is_none_or(|m| m.data[f.whole_index(i)] > 0.5) && !sheet.is_some_and(|s| s.over[i]) {
                if c.optics.is_some() {
                    let before = (c.a, c.reflectance());
                    c.bind(0.0);
                    if self.film[i] <= c.film + 1e-4 && self.wet.vol[i] <= 1e-5 { self.px[i] = c.repaint(self.px[i], before); }
                }
                c.floor = c.a;
                c.non_pastel_floor = c.non_pastel;
            }
        }
        let fl = d.guide_floor.get_or_insert_with(|| vec![0.0; d.guide.len()]);
        for (k, (v, g)) in fl.iter_mut().zip(&d.guide).enumerate() {
            if m.is_none_or(|m| m.data[k] > 0.5) && !sheet.is_some_and(|s| s.covers_whole_pixel(f, k)) { *v = *g; }
        }
    }

    pub fn drawing_mask(&self) -> Mask {
        let mut m = Mask::empty(self.f.whole());
        if let Some(d) = &self.drawing {
            for (i, c) in d.cells.iter().enumerate() { m.data[self.f.whole_index(i)] = (c.a / 0.5).min(1.0); }
        }
        m
    }

    pub fn drawing_guide(&self) -> Mask {
        let whole = self.f.whole();
        match &self.drawing {
            Some(d) => Mask { f: whole, data: d.guide.iter().map(|a| (a / 0.5).min(1.0)).collect() },
            None => Mask::empty(whole),
        }
    }

    pub fn drawing_view(&self) -> Vec<Rgb> {
        const PAPER: f32 = 0.82;
        match &self.drawing {
            None => vec![[PAPER; 3]; self.px.len()],
            Some(d) => d.cells.iter().map(|c| cover([PAPER; 3], c.a, c.reflectance())).collect(),
        }
    }
}

pub(crate) fn uncover(p: Rgb, a: f32, r: Rgb) -> Rgb {
    if a <= 0.0 { return p; }
    let k = 1.0 / (1.0 - a).max(1e-3);
    [((p[0] - a * r[0]) * k).max(0.0), ((p[1] - a * r[1]) * k).max(0.0), ((p[2] - a * r[2]) * k).max(0.0)]
}

pub(crate) fn cover(under: Rgb, a: f32, r: Rgb) -> Rgb {
    [under[0] * (1.0 - a) + a * r[0], under[1] * (1.0 - a) + a * r[1], under[2] * (1.0 - a) + a * r[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Canvas { Canvas::new_window(400, 1.5, [0.8; 3], None).with_size_mm(440.0) }

    #[test]
    fn sealed_guides_survive_erasing_in_whole_and_windowed_canvases() {
        for crop in [None, Some(crate::Crop { units: [350.0, 50.0, 850.0, 150.0], margin: 0.0 })] {
            for enabled in [false, true] {
                let mut c = Canvas::new_window(400, 1.5, [0.8; 3], crop).with_size_mm(440.0).with_sealed_drawing_guide(enabled);
                c.draw(&Lead::pencil("2B").unwrap(), &hand_line(&[(100.0, 100.0), (900.0, 100.0)], &[0.6], false, true, 0.0, 5), 0.0, 9);
                let f = c.window();
                for i in 0..c.px.len() {
                    let x = f.ux(i % f.w);
                    if x < 500.0 { c.film[i] += 1.0; } else if x > 650.0 { c.wet.vol[i] = 1.0; }
                }
                let before = c.drawing.as_ref().unwrap().guide.clone();
                c.erase(&Mask::full(c.frame()), 1.0);
                for (i, &g) in before.iter().enumerate() {
                    let (x, y) = (c.frame().ux(i % f.full_w), c.frame().uy(i / f.full_w));
                    let sealed = enabled && f.holds(x, y) && (x < 500.0 || x > 650.0);
                    assert_eq!(c.drawing.as_ref().unwrap().guide[i], if sealed { g } else { g * (1.0 - GUIDE_LIFT) });
                }
            }
        }
    }

    #[test]
    fn graded_hatching_follows_the_weight() {
        let mut c = flat();
        let ramp = Mask::from_fn(c.frame(), |x, _| ((x - 200.0) / 600.0).clamp(0.0, 1.0));
        let lead = Lead::pencil("4B").unwrap();
        for m in hatch_marks_graded(&ramp, 1.2, 4.0, 30.0, 0.8, true, 3) { c.draw(&lead, &m, 0.0, 7); }
        let f = c.window();
        let dark = |x0: f32, x1: f32| {
            let (mut s, mut n) = (0.0, 0.0);
            for (i, q) in c.pixels().iter().enumerate() {
                let (x, y) = (f.ux(i % f.w), f.uy(i / f.w));
                if x >= x0 && x < x1 && (60.0..600.0).contains(&y) { s += 0.8 - q[0]; n += 1.0; }
            }
            s / n
        };
        assert!(dark(100.0, 190.0) < 1e-4 && dark(300.0, 400.0) < dark(500.0, 600.0) && dark(500.0, 600.0) < dark(700.0, 800.0));
        let (a, b) = (hatch_marks(&ramp, 1.2, 4.0, 30.0, 0.8, 3), hatch_marks_graded(&ramp, 1.2, 4.0, 30.0, 0.8, false, 3));
        assert!(a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.pts == b.pts && a.pressure == b.pressure));
    }

    #[test]
    fn drawing_layouts_and_optics_roundtrip() {
        let mut c = flat();
        c.draw(&Lead::pencil("2B").unwrap(), &hand_line(&[(100.0, 100.0), (900.0, 100.0)], &[0.6], false, true, 0.0, 5), 0.0, 9);
        let d = c.drawing.as_ref().unwrap();
        assert!(!d.sticks && d.layout() == 1 && d.to_f32s().count() == c.pixels().len() * 5 + c.frame().w * c.frame().h + 1);
        for (layout, data) in [
            (1, vec![0.8, 0.1, 0.55, 0.4, 0.0, 0.0]),
            (2, vec![0.8, 0.1, 0.2, 0.3, 0.55, 0.4, 0.0, 8.0, 4.0, 0.0]),
            (3, vec![0.8, 0.1, 0.2, 0.3, 0.55, 0.4, 0.0, 8.0, 4.0, 0.2, 0.1, 0.0]),
        ] {
            let mut it = data.into_iter();
            let d = Drawing::from_f32s::<()>(1, 0, layout, |n| Ok(it.by_ref().take(n).collect())).unwrap().unwrap();
            assert!(it.next().is_none() && d.cells[0].optics.is_none());
            assert_eq!(d.cells[0].reflectance(), if layout == 1 { [0.1; 3] } else { [0.1, 0.2, 0.3] });
        }
        let mut cell = Cell { optics: Some(Optics::default()), ..Cell::default() };
        cell.add_pastel(1.0, [0.1; 3], 20.0); cell.loose = 20.0; cell.bind(0.0);
        let orig = cell.reflectance();
        cell.add_pastel(0.9, [0.7, 0.06, 0.02], 8.0); cell.loose += 8.0;
        assert!(cell.a == cell.floor && (cell.reflectance()[0] - orig[0]).abs() > 0.1);
        cell.loose = 0.0;
        assert_eq!(cell.reflectance(), orig);
        cell.add_pastel(0.9, [0.7, 0.06, 0.02], 8.0); cell.loose = 8.0; cell.bind(0.15);
        cell.free_bound(cell.non_pastel_floor, cell.bound); cell.loose += cell.bound; cell.bound = 0.0;
        assert!(cell.r[0] > cell.r[1]);
    }
}
