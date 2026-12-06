//! Pastel sticks, crumbs, fixative, and finger/stump blending.

use crate::canvas::Canvas;
use crate::color::Rgb;
use crate::graphite::{Drawing, cover, mask_bounds, project_rect, resin_darken, uncover};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_6, PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section { Round { d_mm: f32 }, Square { side_mm: f32 } }

#[derive(Clone, Debug, PartialEq)]
pub struct Stick {
    pub section: Section,
    pub length_mm: f32,
    pub facets: Vec<[f32; 4]>,
    pub hardness: f32,
    pub wear: f32,
    pub color: Rgb,
}

pub const PARTICLE_UM: f32 = 6.0;
const CRUST_UM: f32 = 3.0;
const CRUST_WEAR: f32 = 0.5;
const FACE_MM: f32 = 0.02;
const MAX_FACETS: usize = 48;
pub const LAND_S: f32 = 0.05;
pub const LIFT_S: f32 = 0.04;
pub const SHED: f32 = 1.0 - 1.0 / 6.6;
pub const CRUMB_UM: f32 = 150.0;
pub(crate) const CRUMB_MIN_UM: f32 = 5.0;
const SETTLE_MM: f32 = 3.0;

impl Stick {
    fn mechanics(soft: f32) -> (f32, f32) {
        let s = soft.clamp(0.0, 1.0);
        (10f32.powf(crate::lerp(30f32.log10(), 2f32.log10(), s)), crate::lerp(0.01, 0.06, s))
    }

    pub fn round(color: Rgb, soft: f32, d_mm: f32) -> Stick {
        let (r, mut facets) = (0.5 * d_mm, vec![[0.0, 0.0, -1.0, 0.0]]);
        for k in 0..12 {
            let (sa, ca) = (k as f32 * TAU / 12.0).sin_cos();
            facets.push([FRAC_1_SQRT_2 * ca, FRAC_1_SQRT_2 * sa, -FRAC_1_SQRT_2, FRAC_1_SQRT_2 * (r - 0.4)]);
        }
        let (hardness, wear) = Self::mechanics(soft);
        Stick { section: Section::Round { d_mm }, length_mm: 65.0, facets, hardness, wear, color }
    }

    pub fn square(color: Rgb, soft: f32, side_mm: f32) -> Stick {
        let (hardness, wear) = Self::mechanics(soft);
        Stick { section: Section::Square { side_mm }, length_mm: 75.0, facets: vec![[0.0, 0.0, -1.0, 0.0]], hardness, wear, color }
    }

    pub fn pencil(color: Rgb, soft: f32, d_mm: f32) -> Stick {
        let ((c, s), mut facets) = (0.22f32.sin_cos(), vec![[0.0, 0.0, -1.0, -0.15]]);
        for k in 0..8 {
            let (sa, ca) = (k as f32 * TAU / 8.0 + 0.2).sin_cos();
            facets.push([s * ca, s * sa, -c, 0.0]);
        }
        let (hardness, wear) = Self::mechanics(soft);
        Stick { section: Section::Round { d_mm }, length_mm: 120.0, facets, hardness, wear, color }
    }

    fn radius(&self) -> f32 {
        match self.section { Section::Round { d_mm } => 0.5 * d_mm, Section::Square { side_mm } => FRAC_1_SQRT_2 * side_mm }
    }

    #[inline]
    fn ray(&self, q0: [f32; 3], e: [f32; 3], facet_ne: &[f32]) -> Option<f32> {
        let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
        let half = |lo: &mut f32, hi: &mut f32, a: f32, b: f32| {
            if a.abs() < 1e-9 { if b < 0.0 { *lo = f32::INFINITY; } }
            else if a > 0.0 { *hi = hi.min(b / a); }
            else { *lo = lo.max(b / a); }
        };
        match self.section {
            Section::Square { side_mm } => {
                let s = 0.5 * side_mm;
                half(&mut lo, &mut hi, e[0], s - q0[0]); half(&mut lo, &mut hi, -e[0], s + q0[0]);
                half(&mut lo, &mut hi, e[1], s - q0[1]); half(&mut lo, &mut hi, -e[1], s + q0[1]);
            }
            Section::Round { d_mm } => {
                let (r, a) = (0.5 * d_mm, e[0] * e[0] + e[1] * e[1]);
                let (b, c) = (2.0 * (q0[0] * e[0] + q0[1] * e[1]), q0[0] * q0[0] + q0[1] * q0[1] - r * r);
                if a < 1e-9 { if c > 0.0 { return None; } }
                else {
                    let disc = b * b - 4.0 * a * c;
                    if disc < 0.0 { return None; }
                    let sq = disc.sqrt();
                    lo = lo.max((-b - sq) / (2.0 * a));
                    hi = hi.min((-b + sq) / (2.0 * a));
                }
            }
        }
        if lo > hi { return None; }
        half(&mut lo, &mut hi, e[2], self.length_mm - q0[2]);
        for (f, &ne) in self.facets.iter().zip(facet_ne) {
            half(&mut lo, &mut hi, ne, f[3] - (f[0] * q0[0] + f[1] * q0[1] + f[2] * q0[2]));
            if lo > hi { return None; }
        }
        (lo <= hi && lo.is_finite()).then_some(lo)
    }

    fn wear_face(&mut self, n: [f32; 3], d: f32, depth: f32) {
        let nd = d - depth;
        if let Some(f) = self.facets.iter_mut().find(|f| f[0] * n[0] + f[1] * n[1] + f[2] * n[2] > 0.9976) {
            f[3] = f[3].min(nd);
            return;
        }
        self.facets.push([n[0], n[1], n[2], nd]);
        if self.facets.len() > MAX_FACETS { self.facets.remove(1); }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pose { pub force: f32, pub alt: f32, pub az: f32, pub roll: f32 }

fn frame(p: &Pose) -> [[f32; 3]; 3] {
    let ((sa, ca), (sz, cz), (sr, cr)) = (p.alt.sin_cos(), p.az.sin_cos(), p.roll.sin_cos());
    let (a, r0) = ([ca * cz, ca * sz, sa], [-sa * cz, -sa * sz, ca]);
    let r1 = cross(a, r0);
    let bx = [cr * r0[0] + sr * r1[0], cr * r0[1] + sr * r1[1], cr * r0[2] + sr * r1[2]];
    [bx, cross(a, bx), a]
}
#[inline]
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }

#[derive(Clone, Copy, Debug)]
pub struct StrokePoint { pub x: f32, pub y: f32, pub pose: Pose, pub speed: f32 }

#[derive(Default)]
pub(crate) struct Seated { pub under: Vec<(usize, f32)>, pub surf: Vec<(f32, f32, f32)>, pub delta: f32, pub nb: [f32; 3] }

#[derive(Clone, Copy, Debug, Default)]
pub struct Laid { pub volume_mm3: f32, pub secs: f32, pub on_wet: f32 }

#[allow(clippy::too_many_arguments)]
pub(crate) fn lay_crumbs(d: &mut Drawing, film: &[f32], pxs: &mut [Rgb], bed: &[(usize, f32, bool)], vol: f32, color: Rgb, rng: &mut crate::rng::Rng, dmax: f32, px_um2: f32) -> f32 {
    let (mut cum, mut total) = (Vec::with_capacity(bed.len()), 0.0f32);
    for &(_, g, _) in bed { total += g; cum.push(total); }
    if vol <= 0.0 || total <= 0.0 { return 0.0; }
    let (amin, r) = (CRUMB_MIN_UM * CRUMB_MIN_UM, CRUMB_MIN_UM / dmax);
    let (mut left, mut lost) = (vol * px_um2, 0.0);
    while left > 0.0 {
        let dia = (amin / (1.0 - rng.f() * (1.0 - r)).powi(2)).sqrt();
        let v = (FRAC_PI_6 * dia * dia * dia).min(left);
        left -= v;
        let t = rng.f() * total;
        let (i, _, wet) = bed[cum.partition_point(|&c| c < t).min(bed.len() - 1)];
        let dv = v / px_um2;
        if wet { lost += dv; continue; }
        d.cells[i].deposit_pastel(&mut pxs[i], film[i], dv, 1.0 - (-dv / PARTICLE_UM).exp(), color);
    }
    lost
}

#[inline]
fn bearing(o: f32, mu: f32) -> f32 { if o <= 0.0 { 0.0 } else { 1.0 - (-o / mu.max(1e-3)).exp() } }

pub(crate) fn seat_overlap(o: f32, mu: f32, k: f32, hard: f32) -> f32 { seat(o, mu, k, hard).1 }

#[inline]
fn seat(o: f32, mu: f32, k: f32, hard: f32) -> (f32, f32) {
    if o <= 0.0 { return (0.0, 0.0); }
    let (mut lo, mut hi) = (0.0f32, o.min(hard / k));
    for _ in 0..18 {
        let u = 0.5 * (lo + hi);
        if k * u < hard * bearing(o - u, mu) { lo = u; } else { hi = u; }
    }
    let u = 0.5 * (lo + hi);
    (k * u, o - u)
}

impl Canvas {
    pub fn stick_stroke(&mut self, stick: &mut Stick, pts: &[StrokePoint]) -> Laid {
        let mut out = Laid::default();
        if pts.len() < 2 { return out; }
        let (mmu, px) = (self.mm_per_unit, self.px_mm());
        let (a_px_mm2, px_um2) = (px * px, (px * 1000.0).powi(2));
        let mut s = Vec::with_capacity(pts.len());
        s.push(0.0f32);
        for w in pts.windows(2) { s.push(*s.last().unwrap() + ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt() * mmu); }
        let total = *s.last().unwrap();
        if total <= 0.0 { return out; }
        let steps = ((total / px).ceil() as usize).max(1);
        let ds = total / steps as f32;
        let at = |t: f32| -> StrokePoint {
            let k = s.partition_point(|&v| v < t).clamp(1, s.len() - 1);
            let u = ((t - s[k - 1]) / (s[k] - s[k - 1]).max(1e-9)).clamp(0.0, 1.0);
            let (a, b) = (pts[k - 1], pts[k]);
            let l = |p: f32, q: f32| p + (q - p) * u;
            let la = |p: f32, q: f32| {
                let mut d = (q % TAU - p % TAU) % TAU;
                if d > PI { d -= TAU; }
                if d < -PI { d += TAU; }
                p + d * u
            };
            StrokePoint {
                x: l(a.x, b.x), y: l(a.y, b.y),
                pose: Pose { force: l(a.pose.force, b.pose.force), alt: l(a.pose.alt, b.pose.alt), az: la(a.pose.az, b.pose.az), roll: la(a.pose.roll, b.pose.roll) },
                speed: l(a.speed, b.speed).max(1.0),
            }
        };
        let (mut carried, mut last_bed, mut last_sheet_bed) = (0.0f32, Vec::<(usize, f32, bool)>::new(), Vec::<(usize, f32)>::new());
        let (mut seated, mut facet_ne, mut caught) = (Seated::default(), Vec::new(), Vec::new());
        let settle = 1.0 - (-ds / SETTLE_MM).exp();
        let soft = ((30.0 / stick.hardness).ln() / 15f32.ln()).clamp(0.0, 1.0);
        let fmean = pts.iter().map(|p| p.pose.force).sum::<f32>() / pts.len() as f32;
        let crumb_max = (80.0 + 220.0 * soft) * (fmean / 2.0).clamp(0.25, 2.0).powf(0.25);
        let mut rng = crate::rng::Rng::new((pts[0].x.to_bits() as u64) << 32 ^ pts[0].y.to_bits() as u64 ^ (steps as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let ds_um = ds * 1000.0;
        for k in 0..=steps {
            let t = k as f32 * ds;
            let mut sp = at(t);
            if k > 0 { out.secs += ds / sp.speed; }
            sp.pose.force *= crate::smoothstep(0.0, (LAND_S * sp.speed).max(1e-3), t) * crate::smoothstep(0.0, (LIFT_S * sp.speed).max(1e-3), total - t);
            if sp.pose.force <= 1e-4 || !self.seat_stick_into(stick, &sp, &mut seated, &mut facet_ne) { continue; }
            self.drawing_mut();
            let (d, film, wet, pxs, sheet) = (self.drawing.as_deref_mut().unwrap(), &self.film, &self.wet.vol, &mut self.px, self.sheet.as_ref());
            caught.clear();
            let (mut worn_um3, mut wet_um3, mut laid) = (0.0f32, 0.0f32, false);
            for (j, &(i, b)) in seated.under.iter().enumerate() {
                let (hs, mu, sk) = seated.surf[j];
                let o = seat(hs - b * 1000.0 + seated.delta, mu, sk, stick.hardness).1;
                if o <= 0.0 { continue; }
                if sheet.is_some_and(|s| s.over[i]) {
                    let dv = ds_um * stick.wear * bearing(o, mu);
                    if dv > 0.0 { worn_um3 += dv; carried += dv * SHED; caught.push((i, dv * (1.0 - SHED))); }
                    continue;
                }
                let c = &mut d.cells[i];
                c.ensure_open(film[i], pxs[i]);
                let v = c.loose + c.bound;
                let fill_at = if v <= 0.0 { f32::INFINITY } else { mu * (mu / v).max(1.0).ln() };
                let a_fill = if o > fill_at { (-fill_at / mu).exp() * bearing(o - fill_at, CRUST_UM) } else { 0.0 };
                let dv = ds_um * stick.wear * (bearing(o.min(fill_at), mu) + CRUST_WEAR * if v > 0.0 { c.bound / v } else { 0.0 } * a_fill);
                if dv <= 0.0 { continue; }
                worn_um3 += dv;
                carried += dv * SHED;
                let keep = dv * (1.0 - SHED);
                if wet[i] > 1e-5 { wet_um3 += keep; continue; }
                c.deposit_pastel(&mut pxs[i], film[i], keep, 1.0 - (-keep / PARTICLE_UM).exp(), stick.color);
                laid = true;
            }
            last_bed.clear();
            last_sheet_bed.clear();
            for (j, &(i, b)) in seated.under.iter().enumerate() {
                let gap = b * 1000.0 - seated.delta - seated.surf[j].0;
                if gap > 0.0 && gap < CRUMB_UM {
                    if sheet.is_some_and(|s| s.over[i]) { last_sheet_bed.push((i, gap)); }
                    else { last_bed.push((i, gap, wet[i] > 1e-5)); }
                }
            }
            let (gp, gs) = (last_bed.iter().map(|b| b.1).sum::<f32>(), last_sheet_bed.iter().map(|b| b.1).sum::<f32>());
            let give = if gp + gs > 0.0 { carried * settle } else { 0.0 };
            let to_sheet = if gp + gs > 0.0 { give * gs / (gp + gs) } else { 0.0 };
            laid |= give - to_sheet > 0.0 && last_bed.iter().any(|b| !b.2);
            wet_um3 += lay_crumbs(d, film, pxs, &last_bed, give - to_sheet, stick.color, &mut rng, crumb_max, px_um2);
            for &(i, g) in &last_sheet_bed { caught.push((i, to_sheet * g / gs)); }
            carried -= give;
            d.sticks |= laid;
            if !caught.is_empty() { self.sheet_catch(&caught, stick.color); }
            let worn_mm3 = worn_um3 * a_px_mm2 * 1e-3;
            out.volume_mm3 += worn_mm3 - wet_um3 * a_px_mm2 * 1e-3;
            out.on_wet += wet_um3 * a_px_mm2 * 1e-3;
            let bmin = seated.under.iter().map(|&(_, b)| b).fold(f32::MAX, f32::min);
            let face = seated.under.iter().filter(|&&(_, b)| b - bmin < FACE_MM).count().max(1) as f32 * a_px_mm2;
            stick.wear_face(seated.nb, -bmin, worn_mm3 / face);
        }
        if carried > 0.0 && !last_sheet_bed.is_empty() {
            let (gp, gs) = (last_bed.iter().map(|b| b.1).sum::<f32>(), last_sheet_bed.iter().map(|b| b.1).sum::<f32>());
            let to_sheet = carried * gs / (gp + gs).max(1e-9);
            let c: Vec<(usize, f32)> = last_sheet_bed.iter().map(|&(i, g)| (i, to_sheet * g / gs.max(1e-9))).collect();
            self.sheet_catch(&c, stick.color);
            carried -= to_sheet;
        }
        if carried > 0.0 && !last_bed.is_empty() {
            self.drawing_mut();
            let lost = lay_crumbs(self.drawing.as_deref_mut().unwrap(), &self.film, &mut self.px, &last_bed, carried, stick.color, &mut rng, crumb_max, px_um2);
            out.volume_mm3 -= lost * a_px_mm2 * 1e-3;
            out.on_wet += lost * a_px_mm2 * 1e-3;
            carried = 0.0;
        }
        if carried > 0.0 { out.volume_mm3 -= carried * a_px_mm2 * 1e-3; }
        if out.volume_mm3 + out.on_wet > 0.0 { out.on_wet /= out.volume_mm3 + out.on_wet; }
        out
    }

    pub(crate) fn seat_stick(&self, stick: &Stick, sp: &StrokePoint) -> Option<Seated> {
        let (mut seated, mut facet_ne) = (Seated::default(), Vec::new());
        self.seat_stick_into(stick, sp, &mut seated, &mut facet_ne).then_some(seated)
    }

    fn seat_stick_into(&self, stick: &Stick, sp: &StrokePoint, out: &mut Seated, facet_ne: &mut Vec<f32>) -> bool {
        let (f, mmu, px) = (self.f, self.mm_per_unit, self.px_mm());
        let (a_px_mm2, rmax, fr) = (px * px, stick.radius(), frame(&sp.pose));
        let (ox, oy) = (sp.x * mmu, sp.y * mmu);
        let reach_up = if sp.pose.alt.sin() < 1e-3 { stick.length_mm } else { (3.0 / sp.pose.alt.sin()).min(stick.length_mm) };
        let mut bb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for zb in [0.0, reach_up] {
            for (cx, cy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (xb, yb) = (cx * rmax, cy * rmax);
                let (wx, wy) = (ox + xb * fr[0][0] + yb * fr[1][0] + zb * fr[2][0], oy + xb * fr[0][1] + yb * fr[1][1] + zb * fr[2][1]);
                bb = [bb[0].min(wx), bb[1].min(wy), bb[2].max(wx), bb[3].max(wy)];
            }
        }
        let to_px = |v: f32, o: usize, n: usize| ((v / px).floor() as isize - o as isize).clamp(0, n as isize) as usize;
        let (px0, px1, py0, py1) = (to_px(bb[0], f.x0, f.w), (to_px(bb[2], f.x0, f.w) + 1).min(f.w), to_px(bb[1], f.y0, f.h), (to_px(bb[3], f.y0, f.h) + 1).min(f.h));
        if px0 >= px1 || py0 >= py1 { return false; }
        let e = [fr[0][2], fr[1][2], fr[2][2]];
        facet_ne.clear();
        facet_ne.extend(stick.facets.iter().map(|fc| fc[0] * e[0] + fc[1] * e[1] + fc[2] * e[2]));
        out.under.clear();
        out.surf.clear();
        for py in py0..py1 {
            let wy = (py + f.y0) as f32 * px + 0.5 * px - oy;
            for pxx in px0..px1 {
                let wx = (pxx + f.x0) as f32 * px + 0.5 * px - ox;
                let q0 = [wx * fr[0][0] + wy * fr[0][1], wx * fr[1][0] + wy * fr[1][1], wx * fr[2][0] + wy * fr[2][1]];
                if let Some(b) = stick.ray(q0, e, facet_ne) {
                    let idx = py * f.w + pxx;
                    out.under.push((idx, b));
                    out.surf.push(self.surface_point(idx));
                }
            }
        }
        if out.under.is_empty() { return false; }
        let load = |delta: f32| -> f32 {
            let mut p = 0.0;
            for (j, &(_, b)) in out.under.iter().enumerate() {
                let (hs, mu, k) = out.surf[j];
                let o = hs - b * 1000.0 + delta;
                if o > 0.0 { p += seat(o, mu, k, stick.hardness).0; }
            }
            p * a_px_mm2
        };
        let first = out.under.iter().zip(&out.surf).map(|(&(_, b), &(hs, _, _))| b * 1000.0 - hs).fold(f32::MAX, f32::min);
        let (mut lo, mut hi) = (first, first + 50.0);
        while load(hi) < sp.pose.force && hi - first < 5000.0 { hi = first + 2.0 * (hi - first); }
        for _ in 0..40 {
            let m = 0.5 * (lo + hi);
            if m == lo || m == hi { break; }
            if load(m) < sp.pose.force { lo = m; } else { hi = m; }
        }
        out.delta = 0.5 * (lo + hi);
        out.nb = [-e[0], -e[1], -e[2]];
        true
    }

    pub fn fix_pastel(&mut self, m: Option<&crate::Mask>, wet: f32) {
        let (f, w) = (self.f, wet.clamp(0.0, 1.0));
        let Some(d) = self.drawing.as_deref_mut() else { return };
        let sheet = self.sheet.as_ref();
        for (i, c) in d.cells.iter_mut().enumerate() {
            if m.is_some_and(|m| m.data[f.whole_index(i)] <= 0.5) || self.film[i] > c.film + 1e-4 || sheet.is_some_and(|s| s.over[i]) { continue; }
            if c.optics.is_some() {
                let before = (c.a, c.reflectance());
                c.bind(w);
                self.px[i] = c.repaint(self.px[i], before);
                continue;
            }
            c.floor = c.a;
            c.non_pastel_floor = c.non_pastel;
            if c.loose > 0.0 {
                c.bound += c.loose;
                c.loose = 0.0;
                let under = uncover(self.px[i], c.a, c.r);
                c.r = resin_darken(c.r, w);
                self.px[i] = cover(under, c.a, c.r);
            }
        }
    }

    pub fn rub(&mut self, path: &[(f32, f32)], force: f32, pad_mm2: Option<f32>, speed: f32) -> f32 {
        if path.len() < 2 { return 0.0; }
        let (mmu, area) = (self.mm_per_unit, pad_area(force, pad_mm2));
        let r_mm = (area / PI).sqrt();
        if self.drawing.is_none() {
            return path.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt() * mmu).sum::<f32>() / speed.max(1.0);
        }
        let (mut secs, mut last, mut pad) = (0.0, (path[0].0 * mmu, path[0].1 * mmu), Pad::new(area, pad_mm2.is_none()));
        self.rubbing(|r| {
            for w in path.windows(2) {
                let (a, b) = ((w[0].0 * mmu, w[0].1 * mmu), (w[1].0 * mmu, w[1].1 * mmu));
                let n = ((((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt() / (r_mm * 0.5)).ceil() as usize).max(1);
                for k in 1..=n {
                    let t = k as f32 / n as f32;
                    let c = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    secs += ((c.0 - last.0).powi(2) + (c.1 - last.1).powi(2)).sqrt() / speed.max(1.0);
                    last = c;
                    r.press(&mut pad, c, r_mm);
                }
            }
        });
        secs
    }

    pub fn rub_area(&mut self, m: &crate::Mask, o: AreaRub) -> Result<Rubbed, String> {
        let whole = self.f.whole();
        if m.f.w != whole.w || m.f.h != whole.h || m.data.len() != whole.w * whole.h { return Err("smudge: the mask is not this canvas's".into()); }
        if o.pad_mm2.is_some_and(|p| !(p.is_finite() && (0.5..=400.0).contains(&p))) { return Err("smudge: pad is the contact in mm² (0.5 to 400)".into()); }
        let stump = o.pad_mm2.is_some_and(|p| p <= STUMP_MAX_MM2);
        let force = o.force.unwrap_or(if stump { STUMP_FORCE } else { FINGER_FORCE });
        if !(force.is_finite() && (SMUDGE_MIN_FORCE..=10.0).contains(&force)) { return Err(format!("smudge: force is newtons ({SMUDGE_MIN_FORCE} to 10)")); }
        let pattern = o.pattern.unwrap_or(if stump { Pattern::Strokes } else { Pattern::Circles });
        let circle_mm = if stump { STUMP_CIRCLE_MM } else { FINGER_CIRCLE_MM };
        let speed = o.speed.unwrap_or(match pattern { Pattern::Circles => PI * circle_mm * SMUDGE_CIRCLE_HZ, Pattern::Strokes if stump => STUMP_SPEED, Pattern::Strokes => FINGER_SPEED });
        if !(speed.is_finite() && speed > 0.0) { return Err("smudge: speed is mm/s, a number above 0".into()); }
        let angle_deg = o.angle_deg.unwrap_or(SMUDGE_ANGLE_DEG);
        if !angle_deg.is_finite() || angle_deg.abs() > 360.0 { return Err("smudge: angle is degrees (-360 to 360)".into()); }
        let passes = o.passes.unwrap_or(SMUDGE_PASSES);
        if !(1..=SMUDGE_MAX_PASSES).contains(&passes) { return Err(format!("smudge: passes is a whole number, 1 to {SMUDGE_MAX_PASSES}")); }
        let (mmu, px, pad_mm2, speed) = (self.mm_per_unit, self.px_mm(), o.pad_mm2, speed.max(1.0));
        let full_area = pad_area(force, pad_mm2);
        let r_full = (full_area / PI).sqrt();
        let (radius, drift) = match pattern { Pattern::Strokes => (0.0, speed), Pattern::Circles => (0.5 * circle_mm, SMUDGE_DRIFT) };
        let plan = Plan { spacing: (2.0 * r_full + 2.0 * radius) * SMUDGE_LANE / mmu, angle_deg, passes, radius: radius / mmu, turns: if radius > 0.0 { speed / radius * mmu / drift } else { 0.0 } };
        let (lanes, pieces) = area_lanes(m, &plan, |v| v > SMUDGE_TRACE && force * v >= SMUDGE_MIN_FORCE)?;
        let r_lo = (pad_area(force * SMUDGE_TRACE.max(SMUDGE_MIN_FORCE / force), pad_mm2) / PI).sqrt();
        let len_mm: f32 = pieces.iter().map(|p| (p.s1 - p.s0) * lanes[p.lane].max_rate() * mmu).sum();
        let visits = (len_mm / (0.5 * r_lo) + pieces.len() as f32) * (PI * r_full * r_full / (px * px)).max(1.0);
        if pieces.len() > SMUDGE_MAX_STROKES || visits > SMUDGE_MAX_VISITS {
            return Err(format!("smudge: too much to rub in one go ({} strokes over {:.0} mm); smudge a smaller mask, with fewer passes or a larger pad", pieces.len(), len_mm));
        }
        let at = |p: (f32, f32)| (pad_area(force * m.sample(p.0, p.1), pad_mm2) / PI).sqrt();
        let walk = |press: &mut dyn FnMut((f32, f32), f32)| -> f32 {
            let (mut secs, mut prev) = (0.0f32, None::<&Piece>);
            for p in &pieces {
                let lane = &lanes[p.lane];
                if let Some(q) = prev {
                    secs += if q.lane == p.lane { (p.s0 - q.s1).abs() * mmu / drift } else {
                        let (a, b) = (lanes[q.lane].at(q.s1), lane.at(p.s0));
                        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() * mmu / speed
                    };
                }
                prev = Some(p);
                secs += LAND_S + LIFT_S;
                let mut s = p.s0;
                while s < p.s1 {
                    let ds = (0.5 * at(lane.at(s)) / mmu / lane.rate(s)).min(p.s1 - s);
                    s = if ds >= p.s1 - s { p.s1 } else { s + ds };
                    secs += ds * mmu / drift;
                    let c = lane.at(s);
                    press((c.0 * mmu, c.1 * mmu), at(c));
                }
            }
            secs
        };
        if self.drawing.is_none() { return Ok(Rubbed { secs: walk(&mut |_, _| {}), strokes: pieces.len(), carried_mm3: 0.0, pattern }); }
        let mut pad = Pad::new(full_area, pad_mm2.is_none());
        let secs = self.rubbing(|r| walk(&mut |c, r_mm| r.press(&mut pad, c, r_mm)));
        Ok(Rubbed { secs, strokes: pieces.len(), carried_mm3: pad.load * 1e-3, pattern })
    }

    fn rubbing<R>(&mut self, go: impl FnOnce(&mut Rubbing) -> R) -> R {
        let (f, px) = (self.f, self.px_mm());
        self.drawing_mut();
        let mut r = Rubbing {
            d: self.drawing.as_deref_mut().unwrap(), f, px, wet: &self.wet.vol,
            sheet: self.sheet.as_ref().map(|s| s.over.as_slice()), film: &self.film, pxs: &mut self.px,
            moved: false, under: Vec::new(),
        };
        let out = go(&mut r);
        r.d.sticks |= r.moved;
        out
    }

    pub fn feel(&self, x: f32, y: f32) -> String {
        let f = self.f;
        let (gx, gy) = ((x * f.scale).floor() as isize - f.x0 as isize, (y * f.scale).floor() as isize - f.y0 as isize);
        if gx < 0 || gy < 0 || gx >= f.w as isize || gy >= f.h as isize { return "off the canvas".into(); }
        let i = gy as usize * f.w + gx as usize;
        let mut out = if self.wet.vol[i] > 1e-5 {
            format!("wet paint, {}", match self.drying_at(x, y) { crate::Stage::Open => "open", crate::Stage::Setting => "setting", crate::Stage::Tacky => "tacky", crate::Stage::Dry => "dry" })
        } else if self.film[i] > 1e-3 {
            if self.gloss[i] > 0.5 { "dry paint, smooth" } else { "dry paint, lean and matte" }.to_string()
        } else if self.paper.is_some() { "paper".to_string() } else { "the ground".to_string() };
        if let Some(c) = self.drawing.as_ref().map(|d| &d.cells[i]) && c.loose + c.bound > 0.0 && self.film[i] <= c.film + 1e-4 {
            let full = (c.loose + c.bound) / self.micro_um(i).max(1e-3);
            let tooth = if full >= 0.95 { "the tooth full" } else if full > 0.5 { "the tooth half full and more" } else if full > 0.2 { "the tooth taking it" } else { "a little in the tooth" };
            let fixed = if c.loose <= 0.0 { "fixed" } else if c.bound > 0.0 { "loose over fixed" } else { "loose" };
            out += &format!(": pastel, {fixed}, {tooth}");
        } else {
            out += ": the tooth open";
        }
        out
    }
}

pub const FINGER_MM2: f32 = 135.0;
pub const FINGER_EXP: f32 = 0.4;
pub const FINGER_KNEE_N: f32 = 2.0;
pub const FINGER_EXP_HIGH: f32 = 0.14;
pub const SMUDGE_MIN_FORCE: f32 = 0.05;
const PICK: f32 = 0.22;
const PICK_LOADED: f32 = 1.0 / 3.0;
const SKIN_HOLDS_UM: f32 = 0.45e-2 / 1.25 * 1e3;
const LAY: f32 = 0.4;
pub const SMUDGE_PATH_FORCE: f32 = 1.0;
pub const SMUDGE_PATH_SPEED: f32 = 40.0;
pub const STUMP_MAX_MM2: f32 = 60.0;
pub const FINGER_FORCE: f32 = 0.6;
pub const STUMP_FORCE: f32 = 1.0;
pub const FINGER_SPEED: f32 = 80.0;
pub const STUMP_SPEED: f32 = 40.0;
pub const FINGER_CIRCLE_MM: f32 = 15.0;
pub const STUMP_CIRCLE_MM: f32 = 5.0;
pub const SMUDGE_CIRCLE_HZ: f32 = 2.0;
pub const SMUDGE_DRIFT: f32 = 10.0;
pub const SMUDGE_LANE: f32 = 0.5;
pub const SMUDGE_PASSES: u32 = 2;
pub const SMUDGE_CROSS_DEG: f32 = 90.0;
pub const SMUDGE_ANGLE_DEG: f32 = 30.0;
pub const SMUDGE_TRACE: f32 = 0.04;
pub const SMUDGE_MAX_PASSES: u32 = 8;
pub const SMUDGE_MAX_STROKES: usize = 20_000;
pub const SMUDGE_MAX_VISITS: f32 = 1.0e9;
pub const SMUDGE_MAX_SAMPLES: f64 = 5.0e7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern { Circles, Strokes }

#[derive(Clone, Copy, Debug, Default)]
pub struct AreaRub { pub force: Option<f32>, pub pad_mm2: Option<f32>, pub speed: Option<f32>, pub angle_deg: Option<f32>, pub passes: Option<u32>, pub pattern: Option<Pattern> }

#[derive(Clone, Copy, Debug)]
pub struct Rubbed { pub secs: f32, pub strokes: usize, pub carried_mm3: f32, pub pattern: Pattern }

pub fn pad_area(force: f32, pad: Option<f32>) -> f32 {
    pad.unwrap_or_else(|| {
        if force <= FINGER_KNEE_N { FINGER_MM2 * force.max(SMUDGE_MIN_FORCE).powf(FINGER_EXP) }
        else { FINGER_MM2 * FINGER_KNEE_N.powf(FINGER_EXP) * (force / FINGER_KNEE_N).powf(FINGER_EXP_HIGH) }
    })
}

#[derive(Clone, Copy, Default)]
struct Pad { load: f32, col: [f32; 3], holds: f32 }
impl Pad { fn new(area: f32, skin: bool) -> Pad { Pad { holds: if skin { SKIN_HOLDS_UM * area } else { 0.0 }, ..Pad::default() } } }

struct Rubbing<'a> { d: &'a mut Drawing, f: crate::Frame, px: f32, wet: &'a [f32], sheet: Option<&'a [bool]>, film: &'a [f32], pxs: &'a mut [Rgb], moved: bool, under: Vec<usize> }

impl Rubbing<'_> {
    fn press(&mut self, pad: &mut Pad, c: (f32, f32), r_mm: f32) {
        let (f, px, r2) = (self.f, self.px, r_mm * r_mm);
        let (x0, x1) = (((c.0 - r_mm) / px).floor().max(f.x0 as f32) as usize, (((c.0 + r_mm) / px).ceil() as usize).min(f.x0 + f.w));
        let (y0, y1) = (((c.1 - r_mm) / px).floor().max(f.y0 as f32) as usize, (((c.1 + r_mm) / px).ceil() as usize).min(f.y0 + f.h));
        self.under.clear();
        for y in y0..y1 {
            let dy = (y as f32 + 0.5) * px - c.1;
            let dy2 = dy * dy;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) * px - c.0;
                if dx * dx + dy2 <= r2 {
                    let i = (y - f.y0) * f.w + (x - f.x0);
                    if !self.sheet.is_some_and(|s| s[i]) { self.under.push(i); }
                }
            }
        }
        if self.under.is_empty() { return; }
        let (a_px, share) = (px * px, 0.25);
        let pick = if pad.holds > 0.0 { PICK * (1.0 - (1.0 - PICK_LOADED) * (pad.load / pad.holds).min(1.0)) } else { PICK };
        for &i in &self.under {
            let cell = &mut self.d.cells[i];
            if cell.loose <= 0.0 || self.wet[i] > 1e-5 || self.film[i] > cell.film + 1e-4 { continue; }
            let take = cell.loose * pick * share;
            crate::graphite::blend_into(&mut pad.load, &mut pad.col, take * a_px, cell.r);
            let before = (cell.a, cell.reflectance());
            let base = if cell.optics.is_some() { cell.floor + cell.non_pastel - cell.non_pastel_floor } else { cell.floor };
            cell.a = (base + (cell.a - base).max(0.0) * (1.0 - take / cell.loose)).max(cell.non_pastel);
            cell.loose -= take;
            self.pxs[i] = cell.repaint(self.pxs[i], before);
            self.moved |= take > 0.0;
        }
        let give = pad.load * LAY * share;
        if give <= 0.0 { return; }
        let per = give / (self.under.len() as f32 * a_px);
        let q = 1.0 - (-per / (PARTICLE_UM / 3.0)).exp();
        for &i in &self.under {
            if self.wet[i] > 1e-5 { continue; }
            self.d.cells[i].deposit_pastel(&mut self.pxs[i], self.film[i], per, q, pad.col);
        }
        pad.load -= give;
    }
}

struct Plan { spacing: f32, angle_deg: f32, passes: u32, radius: f32, turns: f32 }
struct Lane { o: (f32, f32), dir: (f32, f32), nrm: (f32, f32), radius: f32, turns: f32 }
impl Lane {
    fn at(&self, s: f32) -> (f32, f32) {
        let (c, n) = if self.radius > 0.0 { let (sa, ca) = (self.turns * s).sin_cos(); (s + self.radius * ca, self.radius * sa) } else { (s, 0.0) };
        (self.o.0 + self.dir.0 * c + self.nrm.0 * n, self.o.1 + self.dir.1 * c + self.nrm.1 * n)
    }
    fn rate(&self, s: f32) -> f32 {
        if self.radius > 0.0 { let (rk, (sa, ca)) = (self.radius * self.turns, (self.turns * s).sin_cos()); ((1.0 - rk * sa).powi(2) + (rk * ca).powi(2)).sqrt().max(1e-3) } else { 1.0 }
    }
    fn max_rate(&self) -> f32 { 1.0 + self.radius * self.turns }
}
struct Piece { lane: usize, s0: f32, s1: f32 }

fn area_lanes(m: &crate::Mask, p: &Plan, down: impl Fn(f32) -> bool) -> Result<(Vec<Lane>, Vec<Piece>), String> {
    let (f, half) = (m.f, 0.5 / m.f.scale);
    let Some(bb) = mask_bounds(m, SMUDGE_TRACE, half) else { return Ok((Vec::new(), Vec::new())) };
    let ((w, h), mut lanes, mut pieces, mut work) = ((f.width(), f.height()), Vec::new(), Vec::new(), 0.0f64);
    for k in 0..p.passes {
        let (sa, ca) = (p.angle_deg + SMUDGE_CROSS_DEG * k as f32).to_radians().sin_cos();
        let (u0, u1, v0, v1) = project_rect(bb, ca, sa);
        let (u0, u1) = (u0 - p.radius, u1 + p.radius);
        let (n, len, ds) = (((v1 - v0) / p.spacing.max(1e-3)).ceil().max(0.0) as usize + 1, u1 - u0, half / (1.0 + p.radius * p.turns));
        let samples = (len / ds).ceil() as usize + 1;
        work += n as f64 * samples as f64;
        if work > SMUDGE_MAX_SAMPLES {
            return Err(format!("smudge: too much to rub in one go ({} lanes across the mask); smudge a smaller mask, with fewer passes or a larger pad", n * (k as usize + 1)));
        }
        let dv = if n > 1 { (v1 - v0) / (n - 1) as f32 } else { 0.0 };
        let xy = |u: f32, v: f32| (u * ca - v * sa, u * sa + v * ca);
        let there_and_back = p.radius <= 0.0;
        for li in 0..n {
            let v = if n > 1 { v0 + dv * li as f32 } else { 0.5 * (v0 + v1) };
            let lane = if there_and_back || li % 2 == 0 {
                Lane { o: xy(u0, v), dir: (ca, sa), nrm: (-sa, ca), radius: p.radius, turns: p.turns }
            } else {
                Lane { o: xy(u1, v), dir: (-ca, -sa), nrm: (sa, -ca), radius: p.radius, turns: p.turns }
            };
            let (idx, mut run) = (lanes.len(), None);
            for j in 0..=samples {
                let s = (ds * j as f32).min(len);
                let ins = j < samples && { let (x, y) = lane.at(s); x >= 0.0 && y >= 0.0 && x < w && y < h && down(m.sample(x, y)) };
                match (run, ins) {
                    (None, true) => run = Some(s),
                    (Some(a), false) => { let b = (s - ds).max(a); if b > a { pieces.push(Piece { lane: idx, s0: a, s1: b }); } run = None; }
                    _ => {}
                }
            }
            if there_and_back {
                let back = Lane { o: lane.at(len), dir: (-lane.dir.0, -lane.dir.1), nrm: (-lane.nrm.0, -lane.nrm.1), radius: 0.0, turns: 0.0 };
                let there: Vec<(f32, f32)> = pieces.iter().filter(|q| q.lane == idx).map(|q| (q.s0, q.s1)).collect();
                lanes.push(lane);
                let bi = lanes.len();
                pieces.extend(there.iter().rev().map(|&(s0, s1)| Piece { lane: bi, s0: len - s1, s1: len - s0 }));
                lanes.push(back);
            } else {
                lanes.push(lane);
            }
        }
    }
    Ok((lanes, pieces))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphite::Cell;
    use crate::paper::Paper;
    use crate::tests::drawing_paper as sheet;

    fn pose(force: f32, alt_deg: f32) -> Pose { Pose { force, alt: alt_deg.to_radians(), az: 45f32.to_radians(), roll: 0.0 } }
    fn line(c: &mut Canvas, st: &mut Stick, y: f32, force: f32, alt: f32) -> Laid {
        c.stick_stroke(st, &[StrokePoint { x: 100.0, y, pose: pose(force, alt), speed: 50.0 }, StrokePoint { x: 900.0, y, pose: pose(force, alt), speed: 50.0 }])
    }
    fn rect_mask(c: &Canvas, x0: f32, y0: f32, x1: f32, y1: f32) -> crate::Mask {
        crate::Mask::from_fn(c.frame(), |x, y| if x >= x0 && x < x1 && y >= y0 && y < y1 { 1.0 } else { 0.0 })
    }
    fn bands() -> Canvas {
        static BANDS: std::sync::OnceLock<Canvas> = std::sync::OnceLock::new();
        BANDS.get_or_init(|| {
            let mut c = Canvas::new_window(300, 1.0, [0.55; 3], None).with_size_mm(75.0).with_paper(Paper::drawing(4));
            let (mut red, mut blue) = (Stick::round([0.6, 0.04, 0.03], 0.8, 12.0), Stick::round([0.03, 0.05, 0.6], 0.8, 12.0));
            for k in 0..5 {
                for (st, y) in [(&mut red, 305.0 + 20.0 * k as f32), (&mut blue, 405.0 + 20.0 * k as f32)] {
                    c.stick_stroke(st, &[StrokePoint { x: 150.0, y, pose: pose(3.0, 80.0), speed: 50.0 }, StrokePoint { x: 850.0, y, pose: pose(3.0, 80.0), speed: 50.0 }]);
                }
            }
            c
        }).clone()
    }
    fn tooth(c: &Canvas) -> (f64, f64) {
        let (a, d) = ((c.px_mm() * c.px_mm()) as f64, c.drawing.as_ref().unwrap());
        (d.cells.iter().map(|c| c.loose as f64).sum::<f64>() * a, d.cells.iter().map(|c| c.bound as f64).sum::<f64>() * a)
    }

    #[test]
    fn seated_sticks_match_the_original_forty_step_search() {
        let mut c = Canvas::new_window(24, 1.0, [0.55; 3], None).with_size_mm(40.0).with_paper(Paper::drawing(4));
        for height in [0.0, 1000.0] {
            c.height.fill(height);
            for stick in [Stick::round([0.02; 3], 0.8, 12.0), Stick::square([0.02; 3], 0.0, 6.35)] {
                for alt in [0.0, 60.0, 90.0] {
                    for force in [-0.0, f32::from_bits(1), 0.01, 3.0, f32::MAX, f32::NAN] {
                        let s = c.seat_stick(&stick, &StrokePoint { x: 500.0, y: 500.0, pose: pose(force, alt), speed: 50.0 }).unwrap();
                        let load = |delta: f32| s.under.iter().enumerate().map(|(j, &(_, b))| seat(s.surf[j].0 - b * 1000.0 + delta, s.surf[j].1, s.surf[j].2, stick.hardness).0).sum::<f32>() * c.px_mm().powi(2);
                        let first = s.under.iter().zip(&s.surf).map(|(&(_, b), &(hs, _, _))| b * 1000.0 - hs).fold(f32::MAX, f32::min);
                        let (mut lo, mut hi) = (first, first + 50.0);
                        while load(hi) < force && hi - first < 5000.0 { hi = first + 2.0 * (hi - first); }
                        for _ in 0..40 { let m = 0.5 * (lo + hi); if load(m) < force { lo = m; } else { hi = m; } }
                        assert_eq!(s.delta.to_bits(), (0.5 * (lo + hi)).to_bits());
                    }
                }
            }
        }
    }

    #[test]
    fn finite_extreme_angles_finish_a_stroke() {
        for (a, b) in [(0.0, 1e12_f32.to_radians()), (f32::MAX, -f32::MAX)] {
            let mut c = Canvas::new_window(40, 1.0, [0.55; 3], None).with_size_mm(40.0);
            let laid = c.stick_stroke(&mut Stick::round([0.02; 3], 0.8, 2.0), &[
                StrokePoint { x: 450.0, y: 500.0, pose: Pose { az: a, roll: -a, ..pose(1.0, 80.0) }, speed: 50.0 },
                StrokePoint { x: 550.0, y: 500.0, pose: Pose { az: b, roll: -b, ..pose(1.0, 80.0) }, speed: 50.0 },
            ]);
            assert!(laid.secs > 0.0 && laid.secs.is_finite() && laid.volume_mm3.is_finite() && c.pixels().iter().flatten().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn stick_physics_wear_fill_crumbs_and_erase() {
        let (mut c1, mut c2) = (sheet(160), sheet(160));
        let (mut s1, mut s2) = (Stick::round([0.02; 3], 0.7, 12.0), Stick::round([0.02; 3], 0.7, 12.0));
        let n0 = s1.facets.len();
        line(&mut c1, &mut s1, 900.0, 1.0, 60.0);
        assert_eq!(s1.facets.len(), n0 + 1);
        line(&mut c2, &mut s2, 900.0, 1.0, 60.0);
        let r = line(&mut c2, &mut s2, 400.0, 3.0, 60.0).volume_mm3 / line(&mut c1, &mut s1, 400.0, 1.0, 60.0).volume_mm3;
        assert!(r > 2.0 && r < 4.0);
        assert_eq!(s1.facets.len(), n0 + 1);
        c1.stick_stroke(&mut s1, &[StrokePoint { x: 100.0, y: 700.0, pose: Pose { roll: 1.2, ..pose(2.0, 50.0) }, speed: 50.0 }, StrokePoint { x: 900.0, y: 700.0, pose: Pose { roll: 1.2, ..pose(2.0, 50.0) }, speed: 50.0 }]);
        assert_eq!(s1.facets.len(), n0 + 2);

        let (mut c, mut st) = (sheet(160), Stick::round([0.1, 0.1, 0.5], 0.8, 12.0));
        let v: Vec<f32> = (0..8).map(|_| line(&mut c, &mut st, 500.0, 3.0, 55.0).volume_mm3).collect();
        assert!(v[7] < 0.6 * v[1]);
        let mut erased = c.clone();
        c.fix_pastel(None, 0.15);
        assert!(line(&mut c, &mut st, 500.0, 3.0, 55.0).volume_mm3 > 1.3 * v[7]);
        erased.erase(&crate::Mask::full(erased.frame()), 1.0);
        assert!(line(&mut erased, &mut st, 500.0, 3.0, 55.0).volume_mm3 > 1.2 * v[7]);
    }

    #[test]
    fn smudge_and_eraser_preserve_bound_and_fixed_pastel() {
        let mut c = Canvas::new_window(40, 1.0, [0.55; 3], None).with_size_mm(40.0);
        let i = 20 * 40 + 20;
        let src = Cell { a: 0.8, r: [0.02; 3], lift: 0.55, floor: 0.3, film: 0.0, loose: 12.0, bound: 8.0, ..Cell::default() };
        c.drawing_mut().cells[i] = src;
        c.px[i] = cover(c.px[i], src.a, src.r);
        c.rub(&[(475.0, 500.0), (500.0, 500.0)], 1.0, Some(PI * 4.0), 40.0);
        let cells = &c.drawing.as_ref().unwrap().cells;
        assert!(cells[i].a < src.a && cells[i].a >= src.floor && cells[i].loose < src.loose && cells[i].bound == src.bound);
        assert!(cells.iter().enumerate().any(|(j, cell)| j != i && cell.a > 0.0));
        c.erase(&crate::Mask::full(c.frame()), 1.0);
        let cell = c.drawing.as_ref().unwrap().cells[i];
        assert_eq!(cell.bound, src.bound);
        assert!(cell.a >= src.floor);
    }

    #[test]
    fn crumbs_spread_and_are_lost_on_wet_paint() {
        let pts = [StrokePoint { x: 300.0, y: 500.0, pose: pose(2.0, 60.0), speed: 50.0 }, StrokePoint { x: 700.0, y: 500.0, pose: pose(2.0, 60.0), speed: 50.0 }];
        let (mut dry, mut wet) = (sheet(600), sheet(600));
        let (mut s1, mut s2) = (Stick::round([0.05; 3], 0.8, 12.0), Stick::round([0.05; 3], 0.8, 12.0));
        let a = dry.stick_stroke(&mut s1, &pts);
        let laid = dry.drawing.as_ref().unwrap().cells.iter().map(|c| c.loose).sum::<f32>() * dry.px_mm().powi(2) * 1e-3;
        assert!((laid - a.volume_mm3).abs() < 1e-4 * a.volume_mm3);
        let f = wet.window();
        let (mut r0, mut r1) = (usize::MAX, 0usize);
        for k in 0..=40 {
            let s = dry.seat_stick(&s1, &StrokePoint { x: 300.0 + k as f32 * 10.0, y: 500.0, pose: pose(2.0, 60.0), speed: 50.0 }).unwrap();
            for (j, &(i, b)) in s.under.iter().enumerate() {
                let (hs, mu, sk) = s.surf[j];
                if seat(hs - b * 1000.0 + s.delta, mu, sk, s1.hardness).1 > 0.0 { r0 = r0.min(i / f.w); r1 = r1.max(i / f.w); }
            }
        }
        let is_wet = |i: usize| i / f.w + 1 < r0 || i / f.w > r1 + 1;
        for i in 0..wet.wet.vol.len() { if is_wet(i) { wet.wet.vol[i] = 1.0; } }
        let b = wet.stick_stroke(&mut s2, &pts);
        assert_eq!(s1, s2);
        assert!(b.on_wet > 0.0 && b.volume_mm3 < a.volume_mm3);
        let (dd, dw) = (dry.drawing.as_ref().unwrap(), wet.drawing.as_ref().unwrap());
        for i in 0..dd.cells.len() {
            if is_wet(i) { assert!(dw.cells[i].loose == 0.0 && dw.cells[i].a == 0.0); }
            else { assert!(dd.cells[i].loose == dw.cells[i].loose && dd.cells[i].a == dw.cells[i].a); }
        }
    }

    #[test]
    fn area_smudge_blends_conserves_and_validates() {
        let mut c = bands();
        let (l0, b0) = tooth(&c);
        let m = rect_mask(&c, 300.0, 250.0, 700.0, 550.0);
        let out = c.rub_area(&m, AreaRub { force: Some(2.0), ..AreaRub::default() }).unwrap();
        let (l1, b1) = tooth(&c);
        assert_eq!(out.pattern, Pattern::Circles);
        assert_eq!(b0, b1);
        assert!((l1 + out.carried_mm3 as f64 * 1e3 - l0).abs() < 1e-4 * l0);
        let o = AreaRub::default();
        assert!(c.clone().rub_area(&m, AreaRub { force: Some(f32::NAN), ..o }).unwrap_err().contains("force"));
        assert!(c.clone().rub_area(&m, AreaRub { pad_mm2: Some(0.0), ..o }).unwrap_err().contains("pad"));
        assert!(c.clone().rub_area(&m, AreaRub { passes: Some(0), ..o }).unwrap_err().contains("passes"));
        assert!((pad_area(1.0, None) - 135.0).abs() < 1e-3 && (pad_area(2.0, None) - 178.1).abs() < 0.1 && pad_area(10.0, Some(4.0)) == 4.0);
    }
}
