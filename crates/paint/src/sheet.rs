//! Paper mask, blade scraping, dry-brush dusting, air puff, tap, and stick hold contact.

use crate::canvas::{Canvas, Frame};
use crate::color::Rgb;
use crate::graphite::{Cell, Drawing, blend_into, cover};
use crate::mask::Mask;
use crate::pastel::PARTICLE_UM;
use std::f32::consts::{PI, TAU};

fn coverage_after_pastel_removal(coverage: f32, non_pastel: f32, before: f32, after: f32) -> f32 {
    let cov = |v: f32| 1.0 - (-v / PARTICLE_UM).exp();
    (non_pastel + (coverage - non_pastel).max(0.0) * cov(after) / cov(before).max(1e-6)).clamp(0.0, coverage)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub(crate) over: Vec<bool>,
    pub(crate) caliper_um: f32,
    pub(crate) micro_um: f32,
    pub(crate) tone: Rgb,
    pub(crate) a: Vec<f32>,
    pub(crate) r: Vec<Rgb>,
}

impl Sheet {
    pub(crate) fn covers_whole_pixel(&self, f: Frame, i: usize) -> bool {
        let (x, y) = (i % f.full_w, i / f.full_w);
        x >= f.x0 && y >= f.y0 && x < f.x0 + f.w && y < f.y0 + f.h && self.over[(y - f.y0) * f.w + x - f.x0]
    }
}

pub const HOG_TIP_UM: f32 = 50.0;
const BRUSH_CRUMB_UM: f32 = 100.0;
pub const BRUSH_HOLDS_MG_MM3: f32 = 0.06;
const PASTEL_MG_MM3: f32 = 1.3;
const ADHESION_N: f32 = 5e-8;
const CRUMB_KG_M3: f32 = 1250.0;
const CRUMB_MAX_UM: f32 = 300.0;
const AIR_KG_M3: f32 = 1.2;
const AIR_NU: f32 = 1.5e-5;
const AIR_MFP_UM: f32 = 0.068;
const HEAP_CRUMB_UM: f32 = 100.0;
const HOP_SHARE: f32 = 0.2;
const JET_GROWTH: f32 = 0.09;
const LIFT_V0: (f32, f32) = (0.13, 0.95);
const LIFT_V_CV: f32 = 0.21;
const LIFT_ANGLE_DEG: f32 = 14.9;
const LIFT_ANGLE_LOG_SD: f32 = 0.63;
const KARMAN: f32 = 0.41;
const JET_U_OVER_USTAR: f32 = 15.0;
const FINES_PATH_MM: f32 = 100.0;
const FLEX_MM: f32 = 4.0;
const PAPER_GXZ_MPA: f32 = 30.0;
const STEEL_PAPER_MU: f32 = 0.3;
const FIBER_JOINT_N: f32 = 3.0e-3;
const FIBER_WALL_MPA: f32 = 350.0;
const SHAVE_UM: f32 = 12.0;
const NAP_TOOTH: f32 = 1.9;

#[inline]
fn cunningham(d_um: f32) -> f32 { 1.0 + AIR_MFP_UM / d_um * (2.514 + 0.8 * (-0.55 * d_um / AIR_MFP_UM).exp()) }

fn settling(d_um: f32, rho: f32) -> (f32, f32) {
    let d = d_um * 1e-6;
    let tau0 = rho * d * d * cunningham(d_um) / (18.0 * AIR_NU * AIR_KG_M3);
    let mut v = tau0 * 9.81;
    for _ in 0..30 { v = tau0 * 9.81 / (1.0 + 0.15 * (v * d / AIR_NU).powf(0.687)); }
    (v, v / 9.81)
}

fn brownian_m2_s(d_um: f32) -> f32 {
    1.380649e-23 * 293.0 * cunningham(d_um) / (3.0 * PI * AIR_NU * AIR_KG_M3 * d_um * 1e-6)
}

fn hop_flight(d_um: f32, rho: f32, v0: f32, angle: f32, wind: &dyn Fn(f32, f32) -> f32) -> f32 {
    let (d, dt) = (d_um * 1e-6, 5e-5f32);
    let (mut x, mut z, mut vx, mut vz) = (0.0f32, 0.5 * d, v0 * angle.cos(), v0 * angle.sin());
    for _ in 0..10_000 {
        let (rx, rz) = (vx - wind(x * 1e3, z), vz);
        let re = (rx * rx + rz * rz).sqrt() * d / AIR_NU;
        let k = 18.0 * AIR_NU * AIR_KG_M3 * (1.0 + 0.15 * re.powf(0.687)) / (rho * d * d);
        vx -= k * rx * dt;
        vz -= (k * rz + 9.81) * dt;
        x += vx * dt;
        z += vz * dt;
        if z <= 0.5 * d && vz < 0.0 { break; }
    }
    x.max(0.0) * 1e3
}

fn fines_reach_paper(diff: f32, tau_p: f32, vs: f32, us: f32) -> f32 {
    let tp = tau_p * us * us / AIR_NU;
    (diff + 4.5e-4 * tp * tp).min(0.13) * us + vs
}

fn shao_lu(d_um: f32, rho: f32) -> f32 {
    let d = d_um * 1e-6;
    (0.0123 * (rho / AIR_KG_M3 * 9.81 * d + 3e-4 / (AIR_KG_M3 * d))).sqrt()
}

#[inline]
fn chen(e: f32) -> f32 { 0.636 * ((13.54 * e).exp() - 1.0) }

pub fn edge_sink_um(q: f32, r_um: f32, t_um: f32) -> f32 {
    const N: usize = 401;
    let gp = PAPER_GXZ_MPA * t_um / 3.0;
    let ell = t_um * (PAPER_GXZ_MPA / (3.0 * 8.6)).sqrt();
    let half = (6.0 * ell).max(4.0 * (2.0 * r_um * t_um * 0.5).sqrt());
    let h = 2.0 * half / (N - 1) as f32;
    let gph2 = gp / (h * h);
    let xs = std::array::from_fn::<f32, N, _>(|i| -half + h * i as f32);
    let load = |d0: f32| -> f32 {
        let mut edge = [0.0f32; N];
        let mut w = [0.0f32; N];
        let mut contact = [false; N];
        for i in 0..N {
            let e = d0 - xs[i] * xs[i] / (2.0 * r_um);
            edge[i] = e;
            w[i] = e.max(0.0);
            contact[i] = e > 0.0;
        }
        let (mut a, mut b, mut c, mut rhs, mut dw) = ([0.0f32; N], [1.0f32; N], [0.0f32; N], [0.0f32; N], [0.0f32; N]);
        for _ in 0..12 {
            for _ in 0..8 {
                a.fill(0.0); b.fill(1.0); c.fill(0.0); rhs.fill(0.0);
                for i in 1..N - 1 {
                    if contact[i] { continue; }
                    let e = w[i] / t_um;
                    let ds = 0.636 * 13.54 * (13.54 * e).exp() / t_um;
                    a[i] = gph2; c[i] = gph2; b[i] = -2.0 * gph2 - ds;
                    rhs[i] = -(gph2 * (w[i - 1] - 2.0 * w[i] + w[i + 1]) - chen(e));
                }
                for i in 1..N {
                    if b[i - 1].abs() < 1e-12 { continue; }
                    let m = a[i] / b[i - 1];
                    b[i] -= m * c[i - 1];
                    rhs[i] -= m * rhs[i - 1];
                }
                dw[N - 1] = rhs[N - 1] / b[N - 1];
                for i in (0..N - 1).rev() { dw[i] = (rhs[i] - c[i] * dw[i + 1]) / b[i]; }
                for i in 1..N - 1 { if !contact[i] { w[i] = (w[i] + dw[i]).max(0.0); } }
            }
            let mut changed = false;
            for i in 1..N - 1 {
                let p = chen(w[i] / t_um) - gph2 * (w[i - 1] - 2.0 * w[i] + w[i + 1]);
                if !contact[i] && w[i] < edge[i] { contact[i] = true; w[i] = edge[i]; changed = true; }
                else if contact[i] && p < 0.0 { contact[i] = false; changed = true; }
            }
            if !changed { break; }
        }
        (1..N - 1).filter(|&i| contact[i]).map(|i| (chen(w[i] / t_um) - gph2 * (w[i - 1] - 2.0 * w[i] + w[i + 1])) * h).sum::<f32>() * 1e-3
    };
    let (mut lo, mut hi) = (0.0f32, t_um * 0.6);
    for _ in 0..30 { let m = 0.5 * (lo + hi); if load(m) < q { lo = m } else { hi = m } }
    0.5 * (lo + hi)
}

impl Canvas {
    pub fn lay_sheet(&mut self, m: &Mask, caliper_um: f32, micro_um: f32, tone: Rgb) -> Result<(), String> {
        if self.sheet.is_some() { return Err("a sheet already lies on the picture: lift it first (lift_sheet())".into()); }
        self.check_mask(m);
        let (f, n) = (self.f, self.px.len());
        self.sheet = Some(Sheet {
            over: (0..n).map(|i| m.data[f.whole_index(i)] > 0.5).collect(),
            caliper_um: caliper_um.max(1.0), micro_um: micro_um.max(0.1), tone, a: vec![0.0; n], r: vec![[0.0; 3]; n],
        });
        Ok(())
    }

    pub fn lift_sheet(&mut self) -> bool { self.sheet.take().is_some() }
    pub fn mean_micro_um(&self) -> Option<f32> { (!self.micro.is_empty()).then(|| self.micro.iter().sum::<f32>() / self.micro.len() as f32) }
    pub fn has_sheet(&self) -> bool { self.sheet.is_some() }
    #[inline] pub(crate) fn sheet_over(&self, i: usize) -> bool { self.sheet.as_ref().is_some_and(|s| s.over[i]) }

    #[inline]
    pub(crate) fn surface_point(&self, i: usize) -> (f32, f32, f32) {
        match &self.sheet {
            Some(s) if s.over[i] => (self.height[i] + s.caliper_um, s.micro_um, self.give_mpa_per_um(i)),
            _ => (self.height[i], self.micro_um(i), self.give_mpa_per_um(i)),
        }
    }

    pub(crate) fn sheet_catch(&mut self, caught: &[(usize, f32)], color: Rgb) {
        let Some(s) = self.sheet.as_mut() else { return };
        for &(i, dv) in caught {
            let q = 1.0 - (-dv / PARTICLE_UM).exp();
            let old = s.a[i] * (1.0 - q);
            let w = (old + q).max(1e-6);
            s.r[i] = [0, 1, 2].map(|k| ((old * s.r[i][k] + q * color[k]) / w).clamp(0.0, 1.0));
            s.a[i] = (s.a[i] + (1.0 - s.a[i]) * q).min(0.995);
        }
    }

    #[inline]
    pub(crate) fn sheet_seen(&self, i: usize) -> Option<Rgb> {
        let s = self.sheet.as_ref()?;
        s.over[i].then(|| crate::canvas::haze(cover(s.tone, s.a[i], s.r[i]), 0.0))
    }

    fn walk(&self, pts: &[(f32, f32)]) -> Vec<((f32, f32), (f32, f32))> {
        let p: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * self.f.scale, y * self.f.scale)).collect();
        let path = if p.len() >= 2 { crate::path::densify(&p) } else { vec![p[0], p[0]] };
        let arc = crate::path::arclen(&path);
        let total = arc[arc.len() - 1].max(1e-6);
        let n = ((total / 0.7).ceil() as usize).max(1);
        let (mut j, mut last, mut out) = (0usize, (1.0f32, 0.0f32), Vec::with_capacity(n + 1));
        for t in 0..=n {
            let dd = total * t as f32 / n as f32;
            while j + 1 < path.len() - 1 && arc[j + 1] < dd { j += 1; }
            let (a, b) = (path[j], path[(j + 1).min(path.len() - 1)]);
            let fr = ((dd - arc[j]) / (arc[(j + 1).min(path.len() - 1)] - arc[j]).max(1e-6)).clamp(0.0, 1.0);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let m = (dx * dx + dy * dy).sqrt();
            if m > 1e-6 { last = (dx / m, dy / m); }
            out.push(((a.0 + dx * fr, a.1 + dy * fr), last));
        }
        out
    }

    fn win_px(&self, x: f32, y: f32) -> Option<usize> {
        let f = self.f;
        let (xi, yi) = (x.floor() as isize - f.x0 as isize, y.floor() as isize - f.y0 as isize);
        (xi >= 0 && yi >= 0 && xi < f.w as isize && yi < f.h as isize).then(|| yi as usize * f.w + xi as usize)
    }

    fn open_pastel(&self, d: &Drawing, i: usize) -> bool {
        let c = &d.cells[i];
        c.film >= 0.0 && self.film[i] <= c.film + 1e-4 && self.wet.vol[i] <= 1e-5 && !self.sheet_over(i)
    }

    fn take_loose(c: &mut Cell, px: &mut Rgb, keep: f32) -> f32 {
        let v = c.loose + c.bound;
        let keep = keep.max(c.bound).min(v);
        let ex = if c.optics.is_some() { c.loose - (keep - c.bound).max(0.0) } else { v - keep };
        if ex <= if c.optics.is_some() { 0.0 } else { 1e-6 } { return 0.0; }
        let (loose, before) = (c.loose, (c.a, c.reflectance()));
        c.loose = if c.optics.is_some() { (c.loose - ex).max(0.0) } else { c.loose - ex };
        c.a = if c.optics.is_some() {
            coverage_after_pastel_removal(c.a, c.floor + c.non_pastel - c.non_pastel_floor, loose, c.loose)
        } else {
            coverage_after_pastel_removal(c.a, c.non_pastel, v, keep).max(c.floor.min(c.a))
        };
        *px = c.repaint(*px, before);
        ex
    }

    fn below(v: f32, mu: f32, z_um: f32) -> f32 { v.min(mu).min(mu * (-z_um.max(0.0) / mu).exp()) }

    pub fn scrape_pastel(&mut self, width: f32, edge_um: f32, pts: &[(f32, f32)], pressure: (f32, f32), angle: Option<f32>) -> f32 {
        let Some(paper) = self.paper else { return 0.0 };
        if pts.is_empty() || self.drawing.is_none() || !(width.is_finite() && width >= 1.0) { return 0.0; }
        let (s_mm, t_um, half) = (self.px_mm(), paper.caliper_um(), width * self.f.scale * 0.5);
        let (px_um2, reach, steps) = ((s_mm * 1000.0).powi(2), ((FLEX_MM / (s_mm * 0.7)).ceil() as usize).max(1), self.walk(pts));
        let n = steps.len().max(2) - 1;
        let (mut dr, mut pxs, mut heights) = (self.drawing.take().unwrap(), std::mem::take(&mut self.px), std::mem::take(&mut self.height));
        let (mut taken, mut pushed, mut col, mut last_band, mut dent, mut napped, mut sinks) = (0.0f32, 0.0f32, [0.0f32; 3], Vec::new(), Vec::new(), Vec::new(), Vec::<(i32, f32)>::new());
        for (t, &(c, dir)) in steps.iter().enumerate() {
            let e = angle.map_or((-dir.1, dir.0), |a| (a.cos(), a.sin()));
            let q = (1.0 + 4.0 * (pressure.0 + (pressure.1 - pressure.0) * t as f32 / n as f32).clamp(0.0, 1.0)) / (width * self.mm_per_unit).max(0.5);
            let qk = (q * 50.0).round() as i32;
            let sink = sinks.iter().find(|s| s.0 == qk).map(|s| s.1).unwrap_or_else(|| { let v = edge_sink_um(qk as f32 / 50.0, edge_um.max(1.0), t_um); sinks.push((qk, v)); v });
            let shave = if q * 1000.0 > FIBER_WALL_MPA * 2.0 * edge_um { SHAVE_UM } else { 0.0 };
            let nap = ((STEEL_PAPER_MU * q * paper.fiber_um * 1e-3 - FIBER_JOINT_N) / FIBER_JOINT_N).clamp(0.0, 1.0);
            let nb = ((2.0 * half / 0.7).ceil() as usize).max(2);
            let mut blade = Vec::with_capacity(nb + 1);
            for k in 0..=nb {
                let u = -half + 2.0 * half * k as f32 / nb as f32;
                if let Some(i) = self.win_px(c.0 + e.0 * u, c.1 + e.1 * u) && blade.last() != Some(&i) { blade.push(i); }
            }
            if blade.is_empty() { continue; }
            let hs: Vec<f32> = blade.iter().map(|&i| heights[i]).collect();
            for (k, &i) in blade.iter().enumerate() {
                if self.sheet_over(i) || self.wet.vol[i] > 1e-5 { continue; }
                let rest = hs[k.saturating_sub(reach)..(k + reach + 1).min(hs.len())].iter().copied().fold(f32::MIN, f32::max);
                let z = heights[i] - (rest - sink);
                if z <= 0.0 { continue; }
                let cl = &mut dr.cells[i];
                if !cl.is_sealed(self.film[i]) {
                    let keep = Self::below(cl.loose + cl.bound, self.micro_um(i), z + shave);
                    if shave > 0.0 {
                        let (cut, before) = ((cl.bound - keep).max(0.0), (cl.a, cl.reflectance()));
                        if cut > 0.0 { cl.free_bound(coverage_after_pastel_removal(cl.floor, cl.non_pastel_floor, cl.bound, cl.bound - cut), cut); }
                        cl.bound -= cut;
                        cl.loose += cut;
                        if cl.optics.is_some() { pxs[i] = cl.repaint(pxs[i], before); }
                    }
                    let r = cl.r;
                    let ex = Self::take_loose(cl, &mut pxs[i], keep);
                    if ex > 0.0 { blend_into(&mut pushed, &mut col, ex * 0.35, r); taken += ex; }
                }
                let resid = ((0.49 * z / t_um - 0.027).max(0.0) * t_um).min(z) + shave;
                if resid > 0.0 { dent.push((i, resid)); }
                if nap > 0.0 { napped.push((i, nap)); }
            }
            last_band = blade;
        }
        dent.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        dent.dedup_by_key(|d| d.0);
        for &(i, r) in &dent {
            heights[i] -= r;
            if let Some(m) = self.micro.get_mut(i) { *m = (*m - r).max(0.5); }
        }
        napped.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        napped.dedup_by_key(|d| d.0);
        for &(i, f) in &napped { if let Some(m) = self.micro.get_mut(i) { *m *= 1.0 + (NAP_TOOTH - 1.0) * f; } }
        self.height = heights;
        if !dent.is_empty() { self.surf_gen += 1; }
        let bed: Vec<(usize, f32, bool)> = last_band.iter().filter(|&&i| !self.sheet_over(i)).map(|&i| (i, 1.0, self.wet.vol[i] > 1e-5)).collect();
        if pushed > 0.0 && !bed.is_empty() {
            let mut rng = crate::rng::Rng::new((pts[0].0.to_bits() as u64) << 32 ^ pts[0].1.to_bits() as u64 ^ 0x5C2A);
            crate::pastel::lay_crumbs(&mut dr, &self.film, &mut pxs, &bed, pushed, col, &mut rng, CRUMB_MAX_UM, px_um2);
        }
        self.drawing = Some(dr);
        self.px = pxs;
        taken * px_um2 * 1e-9
    }

    pub fn dust_pastel(&mut self, width: f32, tip_um: f32, pts: &[(f32, f32)], held_mg: &mut f32, cap_mg: f32) -> (f32, f32) {
        if pts.is_empty() || self.drawing.is_none() || !(width.is_finite() && width > 0.0) { return (0.0, 0.0); }
        let (s, s_mm, w_um, r) = (self.f.scale, self.px_mm(), self.paper.as_ref().map_or(30.0, |p| p.fiber_um), tip_um.max(1.0));
        let (px_um2, reach_um, half, depth_px) = ((s_mm * 1000.0).powi(2), if w_um * 0.5 >= r { f32::INFINITY } else { r - (r * r - w_um * w_um * 0.25).sqrt() }, width * s * 0.5, (2.0 / s_mm).max(1.0));
        let (steps, mut kept_um, mut ahead, mut col, mut last_band) = (self.walk(pts), 0.0f32, 0.0f32, [0.0f32; 3], Vec::new());
        let (total_px, um_to_mg) = ((steps.len().max(1) - 1) as f32 * 0.7, px_um2 * 1e-9 * PASTEL_MG_MM3);
        let (mut dr, mut pxs) = (self.drawing.take().unwrap(), std::mem::take(&mut self.px));
        let mut rng = crate::rng::Rng::new((pts[0].0.to_bits() as u64) << 32 ^ pts[0].1.to_bits() as u64 ^ 0xD057);
        for &(c, dir) in &steps {
            let (e, nb, mut band, mut front) = ((-dir.1, dir.0), ((2.0 * half / 0.7).ceil() as usize).max(1), Vec::new(), Vec::new());
            for k in 0..=nb {
                let u = -half + 2.0 * half * k as f32 / nb as f32;
                for back in 0..(depth_px.ceil() as usize) {
                    if let Some(i) = self.win_px(c.0 + e.0 * u - dir.0 * back as f32, c.1 + e.1 * u - dir.1 * back as f32) { band.push(i); }
                }
                if let Some(i) = self.win_px(c.0 + e.0 * u + dir.0 * 0.5 / s_mm, c.1 + e.1 * u + dir.1 * 0.5 / s_mm) { front.push(i); }
            }
            band.sort_unstable(); band.dedup(); front.sort_unstable(); front.dedup();
            band.retain(|&i| self.open_pastel(&dr, i) || (dr.cells[i].film < 0.0 && !self.sheet_over(i) && self.wet.vol[i] <= 1e-5));
            front.retain(|&i| !self.sheet_over(i) && self.wet.vol[i] <= 1e-5);
            for &i in &band {
                if !self.open_pastel(&dr, i) { continue; }
                let cl = &mut dr.cells[i];
                let r = cl.r;
                let ex = Self::take_loose(cl, &mut pxs[i], Self::below(cl.loose + cl.bound, self.micro_um(i), reach_um));
                if ex <= 0.0 { continue; }
                let kept = ex * (1.0 - *held_mg / cap_mg.max(1e-9)).clamp(0.0, 1.0);
                *held_mg += kept * um_to_mg;
                kept_um += kept;
                blend_into(&mut ahead, &mut col, ex - kept, r);
            }
            if !front.is_empty() && ahead > 0.0 {
                let hmax = front.iter().map(|&i| self.height[i]).fold(f32::MIN, f32::max);
                let bed: Vec<(usize, f32, bool)> = front.iter().map(|&i| (i, 1.0 + (hmax - self.height[i]), false)).collect();
                crate::pastel::lay_crumbs(&mut dr, &self.film, &mut pxs, &bed, ahead, col, &mut rng, BRUSH_CRUMB_UM, px_um2);
                ahead = 0.0;
            }
            if !band.is_empty() { last_band = band; }
        }
        let bed: Vec<(usize, f32, bool)> = last_band.iter().filter(|&&i| !self.sheet_over(i)).map(|&i| (i, 1.0, self.wet.vol[i] > 1e-5)).collect();
        if ahead > 0.0 && !bed.is_empty() { crate::pastel::lay_crumbs(&mut dr, &self.film, &mut pxs, &bed, ahead, col, &mut rng, BRUSH_CRUMB_UM, px_um2); }
        self.drawing = Some(dr);
        self.px = pxs;
        (kept_um * px_um2 * 1e-9, total_px / s * self.mm_per_unit / 100.0 + 0.3)
    }

    pub fn blow_pastel(&mut self, x: f32, y: f32, h_mm: f32, u: f32, d_mm: f32) -> f32 {
        if self.drawing.is_none() || !(h_mm > 0.0 && u > 0.0 && d_mm > 0.0) { return 0.0; }
        let (f, s_mm, w_um) = (self.f, self.px_mm(), self.paper.as_ref().map_or(30.0, |p| p.fiber_um));
        let (px_um2, hd, r_peak) = ((s_mm * 1000.0).powi(2), (h_mm / d_mm).max(6.0), 0.09 * h_mm);
        let tau_max = 44.6 * AIR_KG_M3 * u * u / (u * d_mm * 1e-3 / AIR_NU).sqrt() / (hd * hd);
        let (ut_heap, ut_fine) = (shao_lu(HEAP_CRUMB_UM, CRUMB_KG_M3), shao_lu(5.0, 2500.0));
        let ustar = |r: f32| (if r <= r_peak { tau_max * r / r_peak.max(1e-6) } else { tau_max * (r_peak / r).powf(2.3) } / AIR_KG_M3).sqrt();
        let ustar_max = (tau_max / AIR_KG_M3).sqrt();
        let r_out = r_peak * (tau_max / (AIR_KG_M3 * ut_heap * ut_heap)).max(1.0).powf(1.0 / 2.3);
        const NQ: usize = 9;
        const HOP_GRID_MM: f32 = 0.5;
        let ramp = |q: f32| crate::smoothstep(0.8, 1.25, q);
        let band = |j: usize| (0.8 + j as f32 * 0.45 / NQ as f32, 0.8 + (j + 1) as f32 * 0.45 / NQ as f32);
        let r_th = |q: f32| r_peak * (ustar_max / (q * ut_heap)).max(1.0).powf(1.0 / 1.15);
        let (gh, sl_v) = ([(-3f32.sqrt(), 1.0 / 6.0), (0.0, 2.0 / 3.0), (3f32.sqrt(), 1.0 / 6.0)], (1.0 + LIFT_V_CV * LIFT_V_CV).ln().sqrt());
        let hops: Vec<[(f32, f32); 9]> = (0..(r_out / HOP_GRID_MM) as usize + 2).map(|o| {
            let r0 = (o as f32 + 0.5) * HOP_GRID_MM;
            let med = (LIFT_V0.0 + LIFT_V0.1 * ustar(r0)) / (1.0 + LIFT_V_CV * LIFT_V_CV).sqrt();
            let wind = |x_mm: f32, z: f32| {
                let (r, z0) = (r0 + x_mm, HEAP_CRUMB_UM * 1e-6 / 30.0);
                if z <= z0 { return 0.0; }
                let (us, delta) = (ustar(r), JET_GROWTH * r.max(r_peak) * 1e-3);
                (us / KARMAN * (z / z0).ln()).min(JET_U_OVER_USTAR * us) * ((delta - z) / (0.5 * delta)).clamp(0.0, 1.0)
            };
            let mut out = [(0.0f32, 0.0f32); 9];
            for (a, &(kv, wv)) in gh.iter().enumerate() {
                for (b, &(ka, wa)) in gh.iter().enumerate() {
                    out[a * 3 + b] = (hop_flight(HEAP_CRUMB_UM, CRUMB_KG_M3, med * (kv * sl_v).exp(), (LIFT_ANGLE_DEG * (ka * LIFT_ANGLE_LOG_SD).exp()).min(89.0).to_radians(), &wind), wv * wa);
                }
            }
            out
        }).collect();
        let longest = hops.iter().flat_map(|h| h.iter().map(|e| e.0)).fold(0.0f32, f32::max);
        let nb = ((1.56 * r_th(0.8)).max(r_out + longest).max(r_out + FINES_PATH_MM) / s_mm) as usize + 2;
        let ((cx, cy), nsec, bin, to) = ((x * self.mm_per_unit, y * self.mm_per_unit), 48usize, |r: f32| (r / s_mm) as usize, |v: f32| ((v / s_mm).floor() as isize).max(0) as usize);
        let sector = |wx: f32, wy: f32| (((wy.atan2(wx) + PI) / TAU * nsec as f32) as usize).min(nsec - 1);
        let (mut dr, mut pxs, mut gone) = (self.drawing.take().unwrap(), std::mem::take(&mut self.px), 0.0f32);
        let (mut rolled, mut dep, mut fines_from, mut ccol, mut fcol) = (vec![[0.0f32; NQ]; nsec], vec![vec![0.0f32; nb]; nsec], vec![vec![0.0f32; nb]; nsec], vec![(0.0f32, [0.0f32; 3]); nsec], vec![(0.0f32, [0.0f32; 3]); nsec]);
        for py in to(cy - r_out).max(f.y0)..(to(cy + r_out) + 1).min(f.y0 + f.h) {
            for pxx in to(cx - r_out).max(f.x0)..(to(cx + r_out) + 1).min(f.x0 + f.w) {
                let i = (py - f.y0) * f.w + (pxx - f.x0);
                if !self.open_pastel(&dr, i) { continue; }
                let (wx, wy) = ((pxx as f32 + 0.5) * s_mm - cx, (py as f32 + 0.5) * s_mm - cy);
                let rr = (wx * wx + wy * wy).sqrt();
                let (us, mu, cl) = (ustar(rr), self.micro_um(i), &mut dr.cells[i]);
                let (v, heap_goes) = (cl.loose + cl.bound, ramp(us / ut_heap));
                let heap = (v - mu).max(0.0).min(cl.loose);
                let in_pores = v.min(mu);
                let z = if us > ut_fine { w_um / 2.105 * (us / ut_fine).ln() } else { 0.0 };
                let keep = if z > 0.0 { Self::below(in_pores, mu, z) } else { in_pores } + (v - in_pores) - heap * heap_goes;
                let r = cl.r;
                let ex = Self::take_loose(cl, &mut pxs[i], keep);
                if ex > 0.0 {
                    let (k, crumbs) = (sector(wx, wy), (heap * heap_goes).min(ex));
                    if crumbs > 0.0 {
                        let cc = &mut ccol[k];
                        blend_into(&mut cc.0, &mut cc.1, crumbs, r);
                        let flights = &hops[((rr / HOP_GRID_MM) as usize).min(hops.len() - 1)];
                        for (j, roll) in rolled[k].iter_mut().enumerate() {
                            let (lo, hi) = band(j);
                            let sh = (ramp((us / ut_heap).min(hi)) - ramp(lo)).max(0.0) / heap_goes.max(1e-9);
                            if sh <= 0.0 { continue; }
                            let v = crumbs * sh;
                            *roll += v * (1.0 - HOP_SHARE);
                            let stop = 1.15 * r_th(0.5 * (lo + hi));
                            for &(l, w) in flights {
                                if rr + l < stop { *roll += v * HOP_SHARE * w; }
                                else if bin(rr + l) < nb { dep[k][bin(rr + l)] += v * HOP_SHARE * w; }
                            }
                        }
                    }
                    if ex > crumbs { let fc = &mut fcol[k]; blend_into(&mut fc.0, &mut fc.1, ex - crumbs, r); fines_from[k][bin(rr).min(nb - 1)] += ex - crumbs; }
                }
                gone += ex;
            }
        }
        for k in 0..nsec {
            for (j, &v) in rolled[k].iter().enumerate() {
                if v <= 0.0 { continue; }
                let (lo, hi) = band(j);
                let rt = r_th(0.5 * (lo + hi));
                for m in 0..8 {
                    let b = bin(rt * (0.6 + (m as f32 + 0.5) / 8.0 * 0.25).powf(-1.0 / 1.15));
                    if b < nb { dep[k][b] += v / 8.0; }
                }
            }
        }
        const FINE_SIZES: [(f32, f32); 5] = [(1.0, 2.0), (2.0, 5.0), (5.0, 10.0), (10.0, 15.0), (15.0, 20.0)];
        let (mut depf, path) = (vec![vec![vec![0.0f32; nb]; FINE_SIZES.len()]; nsec], (FINES_PATH_MM / s_mm).ceil() as usize);
        let any_fines: Vec<bool> = (0..nb).map(|o| (0..nsec).any(|k| fines_from[k][o] > 0.0)).collect();
        for (sz, &(lo, hi)) in FINE_SIZES.iter().enumerate() {
            let (share, d) = ((hi * hi - lo * lo) / 399.0, (0.5 * (lo * lo + hi * hi)).sqrt());
            let ((vs, tau_p), diff) = (settling(d, 2500.0), 0.057 * (AIR_NU / brownian_m2_s(d)).powf(-2.0 / 3.0));
            for o in (0..nb).filter(|&o| any_fines[o]) {
                let mut q = 1.0f32;
                for b in o..(o + path).min(nb) {
                    let rb = (b as f32 + 0.5) * s_mm;
                    let us = ustar(rb);
                    let carry = JET_GROWTH * rb.max(r_peak) * 1e-3 * JET_U_OVER_USTAR * us;
                    let down = q * (1.0 - (-fines_reach_paper(diff, tau_p, vs, us) / carry.max(1e-9) * s_mm * 1e-3).exp());
                    q -= down;
                    for k in 0..nsec { if fines_from[k][o] > 0.0 { depf[k][sz][b] += fines_from[k][o] * share * down; } }
                }
            }
        }
        let mut rng = crate::rng::Rng::new((x.to_bits() as u64) << 32 ^ y.to_bits() as u64 ^ 0xB10E);
        let (reach, mut beds, mut on_mask, mut count) = (nb as f32 * s_mm, vec![Vec::new(); nsec], vec![Vec::new(); nsec], vec![vec![0u32; nb]; nsec]);
        for py in to(cy - reach).max(f.y0)..(to(cy + reach) + 1).min(f.y0 + f.h) {
            for pxx in to(cx - reach).max(f.x0)..(to(cx + reach) + 1).min(f.x0 + f.w) {
                let (wx, wy) = ((pxx as f32 + 0.5) * s_mm - cx, (py as f32 + 0.5) * s_mm - cy);
                let b = bin((wx * wx + wy * wy).sqrt());
                if b >= nb { continue; }
                let (i, k) = ((py - f.y0) * f.w + (pxx - f.x0), sector(wx, wy));
                if self.sheet_over(i) { on_mask[k].push((i, b)); } else { beds[k].push((i, b, self.wet.vol[i] > 1e-5)); }
                count[k][b] += 1;
            }
        }
        let (fx0, fy0, fx1, fy1) = (f.x0 as f32 * s_mm, f.y0 as f32 * s_mm, (f.x0 + f.w) as f32 * s_mm, (f.y0 + f.h) as f32 * s_mm);
        let on_picture = |r: f32, a: f32| { let (px, py) = (cx + r * a.cos(), cy + r * a.sin()); px >= fx0 && px < fx1 && py >= fy0 && py < fy1 };
        let angle = |k: usize, t: f32| (k as f32 + t) / nsec as f32 * TAU - PI;
        for k in 0..nsec {
            for b in 0..nb {
                if count[k][b] > 0 { continue; }
                let (r, a) = ((b as f32 + 0.5) * s_mm, angle(k, 0.5));
                if !on_picture(r, a) { continue; }
                let i = (((cy + r * a.sin()) / s_mm) as usize - f.y0) * f.w + (((cx + r * a.cos()) / s_mm) as usize - f.x0);
                if self.sheet_over(i) { on_mask[k].push((i, b)); } else { beds[k].push((i, b, self.wet.vol[i] > 1e-5)); }
                count[k][b] = 1;
            }
        }
        let (mut laid, mut caught) = (0.0f32, Vec::new());
        for k in 0..nsec {
            let per_px: Vec<f32> = (0..nb).map(|b| {
                let n = count[k][b] as f32;
                if n == 0.0 { return 0.0; }
                let (r0, r1) = (b as f32 * s_mm, (b + 1) as f32 * s_mm);
                let inside = [(r0, 0.0), (r0, 1.0), (r1, 0.0), (r1, 1.0)].iter().all(|&(r, t)| on_picture(r, angle(k, t)));
                if inside { 1.0 / n } else { 1.0 / n.max(PI * (2 * b + 1) as f32 / nsec as f32) }
            }).collect();
            let mut lay = |amount: &[f32], col: Rgb, dmax: f32, laid: &mut f32, caught: &mut Vec<(usize, f32, Rgb)>| {
                let bed: Vec<(usize, f32, bool)> = beds[k].iter().map(|&(i, b, wet)| (i, amount[b] * per_px[b], wet)).filter(|e| e.1 > 0.0).collect();
                let v: f32 = bed.iter().map(|e| e.1).sum();
                if v > 0.0 { crate::pastel::lay_crumbs(&mut dr, &self.film, &mut pxs, &bed, v, col, &mut rng, dmax, px_um2); *laid += v; }
                caught.extend(on_mask[k].iter().map(|&(i, b)| (i, amount[b] * per_px[b], col)).filter(|e| e.1 > 0.0));
            };
            if ccol[k].0 > 0.0 { lay(&dep[k], ccol[k].1, CRUMB_MAX_UM, &mut laid, &mut caught); }
            if fcol[k].0 > 0.0 {
                for (sz, &(_, hi)) in FINE_SIZES.iter().enumerate() { lay(&depf[k][sz], fcol[k].1, hi.max(crate::pastel::CRUMB_MIN_UM), &mut laid, &mut caught); }
            }
        }
        self.drawing = Some(dr);
        self.px = pxs;
        let caught_v: f32 = caught.iter().map(|e| e.1).sum();
        for (i, v, col) in caught { self.sheet_catch(&[(i, v)], col); }
        debug_assert!(laid + caught_v <= gone * 1.0001 + 1e-6, "blow laid {laid} + caught {caught_v} of {gone} lifted");
        (gone - laid).max(0.0) * px_um2 * 1e-9
    }

    pub fn tap_pastel(&mut self, g: f32) -> f32 {
        if self.drawing.is_none() || !(g > 0.0) { return 0.0; }
        let px_um2 = (self.px_mm() * 1000.0).powi(2);
        let d_c = (6.0 * ADHESION_N / (PI * CRUMB_KG_M3 * 9.81 * g)).cbrt() * 1e6;
        let share = ((CRUMB_MAX_UM * CRUMB_MAX_UM - (d_c * d_c).max(25.0)) / (CRUMB_MAX_UM * CRUMB_MAX_UM - 25.0)).clamp(0.0, 1.0);
        if share <= 0.0 { return 0.0; }
        let (mut dr, mut pxs, mut gone) = (self.drawing.take().unwrap(), std::mem::take(&mut self.px), 0.0f32);
        for i in 0..pxs.len() {
            if !self.open_pastel(&dr, i) { continue; }
            let (mu, cl) = (self.micro_um(i), &mut dr.cells[i]);
            let v = cl.loose + cl.bound;
            let heap = (v - mu).max(0.0).min(cl.loose);
            if heap > 0.0 { gone += Self::take_loose(cl, &mut pxs[i], v - heap * share); }
        }
        self.drawing = Some(dr);
        self.px = pxs;
        gone * px_um2 * 1e-9
    }

    pub fn stick_contact(&self, stick: &crate::pastel::Stick, x: f32, y: f32, pose: crate::pastel::Pose) -> Vec<(usize, u8)> {
        let Some(st) = self.seat_stick(stick, &crate::pastel::StrokePoint { x, y, pose, speed: 50.0 }) else { return Vec::new() };
        st.under.iter().enumerate().map(|(j, &(i, b))| {
            let (hs, mu, k) = st.surf[j];
            if crate::pastel::seat_overlap(hs - b * 1000.0 + st.delta, mu, k, stick.hardness) > 0.0 { (i, 2) }
            else if b * 1000.0 - st.delta - hs < crate::pastel::CRUMB_UM { (i, 1) } else { (i, 0) }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::BRUSH_HOLDS_MG_MM3;
    use crate::canvas::{Canvas, Crop};
    use crate::graphite::{Cell, Lead, cover, hand_line};
    use crate::mask::Mask;
    use crate::paper::Paper;
    use crate::pastel::{PARTICLE_UM, Pose, Stick, StrokePoint};
    use crate::tests::drawing_paper;

    fn pose(force: f32, alt_deg: f32) -> Pose { Pose { force, alt: alt_deg.to_radians(), az: 45f32.to_radians(), roll: 0.0 } }

    fn graphite_under_colored_pastel(optics: bool) -> (Canvas, Canvas) {
        let mut c = Canvas::new_window(64, 1.0, [0.55; 3], None).with_size_mm(64.0).with_paper(Paper::drawing(4)).with_drawing_optics(optics);
        c.draw(&Lead::pencil("6B").unwrap(), &hand_line(&[(100.0, 500.0), (900.0, 500.0)], &[0.8], false, true, 0.0, 5), 0.0, 9);
        c.fix_drawing(None);
        let original = c.clone();
        c.stick_stroke(&mut Stick::round([0.7, 0.06, 0.02], 0.8, 12.0), &[
            StrokePoint { x: 100.0, y: 500.0, pose: pose(3.0, 60.0), speed: 50.0 },
            StrokePoint { x: 900.0, y: 500.0, pose: pose(3.0, 60.0), speed: 50.0 },
        ]);
        (original, c)
    }

    fn assert_original_graphite(original: &Canvas, c: &Canvas) {
        for (i, (before, after)) in original.drawing.as_ref().unwrap().cells.iter().zip(&c.drawing.as_ref().unwrap().cells).enumerate() {
            assert!((before.a - after.a).abs() < 1e-6 && after.bound == 0.0, "at {i}");
            if before.a > 0.0 {
                assert_eq!(after.loose, 0.0);
                for (a, b) in before.reflectance().into_iter().zip(after.reflectance()) { assert!((a - b).abs() < 2e-6); }
            }
            for (a, b) in original.pixels()[i].into_iter().zip(c.pixels()[i]) { assert!((a - b).abs() < 2e-5); }
        }
    }

    #[test]
    fn optics_preserve_graphite_and_bound_pastel_through_tools_and_checkpoints() {
        for optics in [false, true] {
            let (original, mut c) = graphite_under_colored_pastel(optics);
            let mut bytes = Vec::new();
            c.write_state(&mut bytes, "").unwrap();
            let (mut restored, _) = Canvas::read_state(&mut std::io::Cursor::new(&bytes)).unwrap();
            assert_eq!(restored.drawing_optics(), optics);
            let mask = Mask::full(c.frame());
            for _ in 0..50 { c.erase(&mask, 1.0); restored.erase(&mask, 1.0); }
            assert_eq!(c.pixels(), restored.pixels());
            if optics { assert_original_graphite(&original, &restored); }
            else { assert!(original.pixels().iter().zip(restored.pixels()).any(|(a, b)| (a[0] - b[0]).abs() > 0.01)); }
        }
        let (original, painted) = graphite_under_colored_pastel(true);
        for tool in ["remove", "finger", "brush", "blade", "puff", "tap"] {
            let mut c = painted.clone();
            let path = [(0.0, 500.0), (1000.0, 500.0)];
            match tool {
                "finger" => { c.rub(&path, 1.0, None, 40.0); }
                "brush" => { c.dust_pastel(30.0, 2.0, &path, &mut 0.0, 1e9); }
                "blade" => { c.scrape_pastel(30.0, 100.0, &path, (2.0, 2.0), None); }
                "puff" => { c.blow_pastel(500.0, 500.0, 10.0, 100.0, 5.0); }
                "tap" => { c.tap_pastel(20.0); }
                _ => {}
            }
            let d = c.drawing.as_mut().unwrap();
            for (cell, px) in d.cells.iter_mut().zip(&mut c.px) { Canvas::take_loose(cell, px, 0.0); }
            assert_original_graphite(&original, &c);
        }
        let mut c = painted;
        c.fix_pastel(None, 0.15);
        let bound_orig = c.clone();
        c.stick_stroke(&mut Stick::round([0.03, 0.05, 0.6], 0.8, 12.0), &[
            StrokePoint { x: 100.0, y: 500.0, pose: pose(3.0, 60.0), speed: 50.0 },
            StrokePoint { x: 900.0, y: 500.0, pose: pose(3.0, 60.0), speed: 50.0 },
        ]);
        for (cell, px) in c.drawing.as_mut().unwrap().cells.iter_mut().zip(&mut c.px) { Canvas::take_loose(cell, px, cell.bound); }
        for (b, a) in bound_orig.pixels().iter().zip(c.pixels()) { for (x, y) in b.iter().zip(a) { assert!((x - y).abs() < 2e-5); } }
    }

    #[test]
    fn sheet_protects_picture_and_guide_from_erasing_fixing_and_pastel() {
        for crop in [None, Some(Crop { units: [200.0, 200.0, 800.0, 800.0], margin: 0.0 })] {
            let mut c = Canvas::new_window(160, 1.0, [0.8; 3], crop).with_size_mm(150.0);
            c.draw(&Lead::pencil("2B").unwrap(), &hand_line(&[(100.0, 500.0), (900.0, 500.0)], &[0.6], false, true, 0.0, 5), 0.0, 9);
            let w = c.window();
            let covered = Mask::from_fn(c.frame(), |x, y| if x < 500.0 && w.holds(x, y) { 1.0 } else { 0.0 });
            let all = Mask::full(c.frame());
            let mut expected = c.clone();
            expected.erase(&covered.clone().invert(), 1.0);
            c.lay_sheet(&covered, 150.0, 8.0, [0.85; 3]).unwrap();
            c.erase(&all, 1.0);
            assert_eq!(c.drawing_guide().data, expected.drawing_guide().data);
            assert_eq!(c.pixels(), expected.pixels());
            assert!(c.lift_sheet());
        }
        let mut c = drawing_paper(160);
        let before = c.pixels().to_vec();
        let m = Mask::from_fn(c.frame(), |x, _| if x < 500.0 { 1.0 } else { 0.0 });
        c.lay_sheet(&m, 150.0, 8.0, [0.85; 3]).unwrap();
        let mut st = Stick::round([0.02; 3], 0.8, 12.0);
        for y in (300..700).step_by(30) {
            c.stick_stroke(&mut st, &[StrokePoint { x: 100.0, y: y as f32, pose: pose(2.0, 50.0), speed: 50.0 }, StrokePoint { x: 900.0, y: y as f32, pose: pose(2.0, 50.0), speed: 50.0 }]);
        }
        let f = c.window();
        assert!(c.pixels().iter().enumerate().filter(|(i, _)| f.ux(i % f.w) < 450.0).all(|(i, p)| *p == before[i]));
        assert!(c.sheet.as_ref().unwrap().a.iter().copied().fold(0.0, f32::max) > 0.3);
        assert!(c.lift_sheet() && !c.has_sheet());
    }

    #[test]
    fn edge_sink_aerodynamics_loose_removal_and_hold_contact() {
        let d = super::edge_sink_um(0.2, 100.0, 250.0);
        assert!(d > 9.0 && d < 18.0 && super::edge_sink_um(0.5, 100.0, 250.0) > d);

        let settled = |d: f32, us: f32| {
            let ((vs, tau_p), diff) = (super::settling(d, 2500.0), 0.057 * (super::AIR_NU / super::brownian_m2_s(d)).powf(-2.0 / 3.0));
            100.0 * (1.0 - (-super::fines_reach_paper(diff, tau_p, vs, us) * (0.1 / (15.0 * us)) / 0.005).exp())
        };
        for (d, us, pct) in [(5.0, 0.3, 1.0), (5.0, 1.0, 9.0), (10.0, 0.3, 4.5), (10.0, 1.0, 17.0), (20.0, 0.3, 26.0), (20.0, 1.0, 19.0)] {
            assert!((settled(d, us) - pct).abs() < 0.2 * pct + 0.3);
        }
        let mut cell = Cell { a: 1.0 - (-8.0f32 / (PARTICLE_UM / 3.0)).exp(), r: [0.1; 3], lift: 0.55, loose: 8.0, ..Cell::default() };
        let mut px = cover([0.55; 3], cell.a, cell.r);
        Canvas::take_loose(&mut cell, &mut px, 0.0);
        assert!(cell.a == 0.0 && cell.loose == 0.0 && px.iter().all(|v| (v - 0.55).abs() < 1e-6));

        let c = drawing_paper(160);
        let st = Stick::round([0.02; 3], 0.8, 12.0);
        let touch: Vec<usize> = c.stick_contact(&st, 500.0, 500.0, pose(2.0, 60.0)).into_iter().filter(|c| c.1 == 2).map(|c| c.0).collect();
        assert!(!touch.is_empty());
        let (mut d_c, mut s2, p) = (c.clone(), st.clone(), pose(2.0, 60.0));
        d_c.stick_stroke(&mut s2, &[StrokePoint { x: 460.0, y: 500.0, pose: p, speed: 20.0 }, StrokePoint { x: 540.0, y: 500.0, pose: p, speed: 20.0 }]);
        assert!(touch.iter().filter(|&&i| d_c.pixels()[i] != c.pixels()[i]).count() * 2 >= touch.len());
        let mut held = 0.0;
        d_c.dust_pastel(40.0, 50.0, &[(120.0, 500.0), (880.0, 500.0)], &mut held, BRUSH_HOLDS_MG_MM3 * 21.6);
        assert!(held > 0.0);
    }
}
