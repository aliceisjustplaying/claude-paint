//! Paper support (`Canvas::with_paper`): procedural fiber network, felt grain, and pore depth.

use crate::rng::{Rng, hash2};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Felt {
    pub cell_mm: f32,
    pub depth_um: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    pub per_cm: f32,
    pub chain_mm: f32,
    pub deficit: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub grammage: f32,
    pub fiber_mm: f32,
    pub fiber_um: f32,
    pub thick_um: f32,
    pub coarseness: f32,
    pub porosity: f32,
    pub floc: f32,
    pub floc_mm: f32,
    pub press: f32,
    pub calender: f32,
    pub felt: Option<Felt>,
    pub laid: Option<Laid>,
    pub absorbent: f32,
    pub z_mpa: f32,
    pub seed: u64,
}

impl Paper {
    pub fn drawing(seed: u64) -> Paper {
        Paper {
            grammage: 160.0, fiber_mm: 2.0, fiber_um: 25.0, thick_um: 6.0, coarseness: 0.16,
            porosity: 0.5, floc: 0.5, floc_mm: 1.5, press: 0.65, calender: 0.2,
            felt: Some(Felt { cell_mm: 0.8, depth_um: 20.0 }), laid: None, absorbent: 0.8, z_mpa: 39.0, seed,
        }
    }

    pub fn coverage(&self) -> f32 {
        (self.grammage * 1e-3) * (self.fiber_um * 1e-3) / (self.coarseness * 1e-3)
    }

    pub fn caliper_um(&self) -> f32 {
        self.coverage() * self.thick_um / (1.0 - self.porosity).max(0.05)
    }

    fn fibers_per_mm2(&self) -> f32 {
        (self.grammage * 1e-3) / (self.coarseness * 1e-3 * self.fiber_mm)
    }

    fn wire(&self, xm: f32, ym: f32) -> f32 {
        let Some(l) = self.laid else { return 0.0 };
        let pitch = 10.0 / l.per_cm.max(1.0);
        let fy = (ym / pitch).rem_euclid(1.0);
        let laid = (1.0 - fy.min(1.0 - fy) * pitch / 0.2).max(0.0);
        let k = (xm / l.chain_mm).floor();
        let xc = (k + 0.5) * l.chain_mm + 0.12 * l.chain_mm * (hash2(k as i64, 7, self.seed ^ 0xC4A1) - 0.5);
        laid.max((1.0 - (xm - xc).abs() / 0.25).max(0.0))
    }
}

const CELL_MM: f32 = 4.0;

pub struct Sheet {
    pub height: Vec<f32>,
    pub micro: Vec<f32>,
    pub grammage: Vec<f32>,
}

fn poisson(rng: &mut Rng, m: f32) -> u32 {
    if m <= 0.0 { return 0; }
    if m > 40.0 { return (m + m.sqrt() * rng.normal()).round().max(0.0) as u32; }
    let (l, mut k, mut p) = ((-m).exp(), 0u32, 1.0f32);
    loop {
        p *= rng.f();
        if p <= l { return k; }
        k += 1;
    }
}

#[inline]
fn fiber_misses_window(cx: f32, cy: f32, len: f32, (x0, y0, w, h): (usize, usize, usize, usize), px_mm: f32) -> bool {
    if !px_mm.is_finite() || px_mm <= 0.0 { return false; }
    let r = 0.5 * len.abs();
    let (fy0, fy1) = ((cy - r) / px_mm - 0.5 - y0 as f32, (cy + r) / px_mm - 0.5 - y0 as f32);
    if fy1 < -1.0 || fy0 >= h as f32 { return true; }
    let (fx0, fx1) = ((cx - r) / px_mm - 0.5 - x0 as f32, (cx + r) / px_mm - 0.5 - x0 as f32);
    fx1 < -1.0 || fx0.floor() as i64 >= w as i64
}

pub fn lay(p: &Paper, x0: usize, y0: usize, w: usize, h: usize, px_mm: f32) -> Sheet {
    let n = w * h;
    let mut gram = vec![0.0f32; n];
    let (per_mm2, reach_mm, mass_per_mm, px_area) = (p.fibers_per_mm2(), 2.0 * p.fiber_mm + 3.5 * p.floc_mm, p.coarseness * 1e-3, px_mm * px_mm);
    let band = 48usize;
    let (bx0, bx1) = (x0 as f32 * px_mm - reach_mm, (x0 + w) as f32 * px_mm + reach_mm);
    let (cx0, cx1) = ((bx0 / CELL_MM).floor() as i64, (bx1 / CELL_MM).floor() as i64);
    let area = CELL_MM * CELL_MM;

    // Lay fiber mass directly into in-place row bands (no extra Vec copy per band).
    gram.par_chunks_mut(band * w).enumerate().for_each(|(bi, g)| {
        let b0 = bi * band;
        let rows = g.len() / w;
        let (by0, by1) = ((y0 + b0) as f32 * px_mm - reach_mm, (y0 + b0 + rows) as f32 * px_mm + reach_mm);
        let (cy0, cy1) = ((by0 / CELL_MM).floor() as i64, (by1 / CELL_MM).floor() as i64);
        let mut lay_fiber = |cx: f32, cy: f32, ang: f32, len: f32| {
            if fiber_misses_window(cx, cy, len, (x0, y0 + b0, w, rows), px_mm) { return; }
            let steps = ((len / (0.5 * px_mm)).ceil() as usize).max(1);
            let (sa, ca) = ang.sin_cos();
            let (dx, dy) = (ca * len, sa * len);
            let m = mass_per_mm * len / steps as f32 / px_area;
            for s in 0..steps {
                let t = (s as f32 + 0.5) / steps as f32 - 0.5;
                let (fx, fy) = ((cx + dx * t) / px_mm - 0.5 - x0 as f32, (cy + dy * t) / px_mm - 0.5 - (y0 + b0) as f32);
                let (ix, iy) = (fx.floor(), fy.floor());
                let (ax, ay) = (fx - ix, fy - iy);
                for (oy, wy) in [(0i64, 1.0 - ay), (1, ay)] {
                    let yy = iy as i64 + oy;
                    if yy < 0 || yy >= rows as i64 { continue; }
                    for (ox, wx) in [(0i64, 1.0 - ax), (1, ax)] {
                        let xx = ix as i64 + ox;
                        if xx >= 0 && xx < w as i64 { g[yy as usize * w + xx as usize] += m * wx * wy; }
                    }
                }
            }
        };
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let mut rng = Rng::new(p.seed ^ (cx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
                let (ox, oy) = (cx as f32 * CELL_MM, cy as f32 * CELL_MM);
                let len = |rng: &mut Rng| (p.fiber_mm * (0.4 * rng.normal() - 0.08).exp()).clamp(0.1 * p.fiber_mm, 4.0 * p.fiber_mm);
                let keep = |rng: &mut Rng, x: f32, y: f32| p.laid.is_none_or(|l| rng.f() >= l.deficit * p.wire(x, y));
                for _ in 0..poisson(&mut rng, per_mm2 * area * (1.0 - p.floc)) {
                    let (x, y) = (ox + rng.f() * CELL_MM, oy + rng.f() * CELL_MM);
                    let (a, l) = (rng.f() * std::f32::consts::PI, len(&mut rng));
                    if keep(&mut rng, x, y) { lay_fiber(x, y, a, l); }
                }
                if p.floc > 0.0 {
                    for _ in 0..poisson(&mut rng, per_mm2 * area * p.floc / 200.0) {
                        let (fx, fy) = (ox + rng.f() * CELL_MM, oy + rng.f() * CELL_MM);
                        for _ in 0..poisson(&mut rng, 200.0) {
                            let (x, y) = (fx + p.floc_mm * rng.normal(), fy + p.floc_mm * rng.normal());
                            let (a, l) = (rng.f() * std::f32::consts::PI, len(&mut rng));
                            if keep(&mut rng, x, y) { lay_fiber(x, y, a, l); }
                        }
                    }
                }
            }
        }
        for v in g.iter_mut() { *v *= 1000.0; }
    });

    // Compute height (pressing + felt + calendering) and pore micro-roughness in one parallel row pass.
    let (beta, cal) = (p.grammage, p.caliper_um());
    let (mut height, mut micro) = (vec![0.0f32; n], vec![0.0f32; n]);
    height.par_chunks_mut(w).zip(micro.par_chunks_mut(w)).zip(gram.par_chunks(w)).enumerate().for_each(|(y, ((hrow, mrow), grow))| {
        let ym = (y0 + y) as f32 * px_mm + 0.5 * px_mm;
        let gy = ((y0 + y) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        for x in 0..w {
            let g = grow[x];
            let mut hv = cal * ((g / beta).max(0.0).powf(p.press) - 1.0);
            if let Some(f) = p.felt { hv += felt_um((x0 + x) as f32 * px_mm + 0.5 * px_mm, ym, &f, p.seed); }
            if p.calender > 0.0 && hv > 0.0 { hv -= p.calender * hv; }
            hrow[x] = hv;

            let solid = ((1.0 - p.porosity) * (g / beta).max(0.05).powf(1.0 - p.press)).clamp(0.05, 0.95);
            let mean = p.thick_um * (1.0 - solid) / solid;
            let mut r = Rng::new(p.seed ^ 0x5EED_9031 ^ ((x0 + x) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ gy);
            let tau = (1.0 / (1.0 - solid)).ln() / (p.fiber_um * 1e-3);
            let k = (px_mm * px_mm * tau * tau / std::f32::consts::PI / 4.93).max(1.0);
            mrow[x] = mean * (gamma(&mut r, k) / k);
        }
    });
    Sheet { height, micro, grammage: gram }
}

fn gamma(r: &mut Rng, k: f32) -> f32 {
    let d = k - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let (u1, u2) = (r.f().max(1e-7), r.f());
        let x = (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos();
        let v = 1.0 + c * x;
        if v <= 0.0 { continue; }
        let v = v * v * v;
        let u = r.f().max(1e-7);
        if u < 1.0 - 0.0331 * x * x * x * x || u.ln() < 0.5 * x * x + d * (1.0 - v + v.ln()) { return d * v; }
    }
}

/// Felt grain imprint using squared-distance Worley search (2 `sqrt`s instead of 25).
fn felt_um(xm: f32, ym: f32, f: &Felt, seed: u64) -> f32 {
    let (u, v) = (xm / f.cell_mm, ym / f.cell_mm);
    let (iu, iv) = (u.floor() as i64, v.floor() as i64);
    let (mut d1, mut d2) = (f32::MAX, f32::MAX);
    for j in -2..=2 {
        for i in -2..=2 {
            let (cu, cv) = (iu + i, iv + j);
            let (dx, dy) = (u - (cu as f32 + hash2(cu, cv, seed ^ 0xFE17)), v - (cv as f32 + hash2(cu, cv, seed ^ 0x0F31)));
            let d = dx * dx + dy * dy;
            if d < d1 { d2 = d1; d1 = d; } else if d < d2 { d2 = d; }
        }
    }
    let rim = (1.0 - 0.5 * (d2.sqrt() - d1.sqrt()) / 0.2).max(0.0);
    f.depth_um * (rim * rim - 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(v: &[f32]) -> (f64, f64) {
        let n = v.len() as f64;
        let m = v.iter().map(|&x| x as f64).sum::<f64>() / n;
        (m, (v.iter().map(|&x| (x as f64 - m).powi(2)).sum::<f64>() / n).sqrt())
    }

    #[test]
    fn paper_grammage_millimeter_invariance_and_gamma() {
        let mut r = Rng::new(7);
        for k in [1.0f32, 3.0, 50.0] {
            let xs: Vec<f32> = (0..20_000).map(|_| gamma(&mut r, k)).collect();
            let (m, sd) = stats(&xs);
            assert!((m / k as f64 - 1.0).abs() < 0.04 && (sd * sd / k as f64 - 1.0).abs() < 0.08);
        }
        let p = Paper { floc: 0.0, felt: None, calender: 0.0, ..Paper::drawing(3) };
        let (m, sd) = stats(&lay(&p, 40, 40, 200, 200, 0.1).grammage);
        assert!((m - 160.0).abs() < 8.0 && sd / m > 0.05 && sd / m < 0.6);

        let p = Paper::drawing(5);
        let (whole, part) = (lay(&p, 0, 0, 60, 60, 0.25), lay(&p, 20, 10, 20, 30, 0.25));
        for y in 0..30 {
            for x in 0..20 {
                assert!((whole.height[(y + 10) * 60 + x + 20] - part.height[y * 20 + x]).abs() < 1e-3);
                assert!((whole.micro[(y + 10) * 60 + x + 20] - part.micro[y * 20 + x]).abs() < 1e-5);
            }
        }
        let smooth = Paper { floc: 0.0, felt: None, calender: 0.8, ..Paper::drawing(9) };
        let rough = Paper { floc: 0.7, calender: 0.0, ..Paper::drawing(9) };
        assert!(stats(&lay(&rough, 0, 0, 120, 120, 0.25).height).1 > 1.5 * stats(&lay(&smooth, 0, 0, 120, 120, 0.25).height).1);
    }

    #[test]
    fn fiber_bounds_reject_only_empty_cropped_bands() {
        let mut rejected = 0;
        for (x0, y0, w, h) in [(0, 0, 17, 48), (7, 47, 11, 48), (20, 48, 13, 1)] {
            for px_mm in [0.1, 0.25, 1.0] {
                assert!(!fiber_misses_window((x0 as f32 + 0.5) * px_mm, (y0 as f32 + 0.5) * px_mm, 2.0, (x0, y0, w, h), px_mm));
                for x in [-10.0, (-1.0f32).next_down(), -1.0, 0.0, w as f32, (w as f32).next_up(), w as f32 + 10.0] {
                    for y in [-10.0, (-1.0f32).next_down(), -1.0, 0.0, h as f32, (h as f32).next_up(), h as f32 + 10.0] {
                        let (cx, cy) = ((x0 as f32 + x + 0.5) * px_mm, (y0 as f32 + y + 0.5) * px_mm);
                        if fiber_misses_window(cx, cy, 0.5 * px_mm, (x0, y0, w, h), px_mm) { rejected += 1; }
                    }
                }
            }
        }
        assert!(rejected > 0);
        for px_mm in [0.0, -0.25, f32::INFINITY, f32::NAN] { assert!(!fiber_misses_window(-10.0, -10.0, 2.0, (0, 0, 17, 48), px_mm)); }
    }
}
