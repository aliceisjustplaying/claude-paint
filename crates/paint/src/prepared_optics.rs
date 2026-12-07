use crate::{Canvas, Frame, Rgb};
use rayon::prelude::*;

pub struct PreparedOptics {
    frame: Frame,
    color: Vec<Rgb>,
    wet: Vec<f32>,
    lighting: PreparedLighting,
}

impl PreparedOptics {
    pub(crate) fn capture(canvas: &Canvas) -> Self {
        Self::new(canvas.window(), canvas.px_mm() * 1000.0, canvas.seen(), &canvas.wet_surface(), canvas.wet.vol.clone())
    }
    pub(crate) fn new(frame: Frame, um_px: f32, color: Vec<Rgb>, surface: &[f32], wet: Vec<f32>) -> Self {
        Self { frame, color, wet, lighting: PreparedLighting::new(surface, frame.w, frame.h, um_px) }
    }
    pub fn frame(&self) -> Frame { self.frame }
    pub fn dimensions(&self) -> (usize, usize) { (self.frame.w, self.frame.h) }
    pub fn color(&self) -> &[Rgb] { &self.color }
    pub fn seen_lit(&self, azimuth: f32, elevation: f32, strength: f32) -> Vec<Rgb> {
        self.lighting.lit(&self.color, &self.wet, azimuth, elevation, strength)
    }
}

pub(crate) struct PreparedLighting {
    w: usize,
    h: usize,
    um_px: f32,
    hi: f32,
    lo: f32,
    shade_hi: f32,
    shade_surface: Vec<f32>,
    normals: Vec<[f32; 3]>,
}

#[inline]
fn round_nonnegative(value: f32) -> isize {
    let whole = value as isize;
    whole.saturating_add(isize::from(value - whole as f32 >= 0.5))
}

impl PreparedLighting {
    pub(crate) fn new(surface: &[f32], w: usize, h: usize, um_px: f32) -> Self {
        let (hi, lo) = surface.par_iter()
            .fold(|| (f32::MIN, f32::MAX), |(a, b), &v| (a.max(v), b.min(v)))
            .reduce(|| (f32::MIN, f32::MAX), |(a, b), (c, d)| (a.max(c), b.min(d)));
        let shade_surface = crate::surface::box_blur(surface, w, h, 1);
        let shade_hi = shade_surface.par_iter().copied().reduce(|| f32::MIN, f32::max);
        let k = 0.5 / um_px;
        let mut normals = vec![[0.0; 3]; w * h];
        normals.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let center = &surface[y * w..(y + 1) * w];
            let above = &surface[y.saturating_sub(1) * w..(y.saturating_sub(1) + 1) * w];
            let below = &surface[(y + 1).min(h - 1) * w..((y + 1).min(h - 1) + 1) * w];
            for (x, normal) in row.iter_mut().enumerate() {
                let (dx, dy) = ((center[(x + 1).min(w - 1)] - center[x.saturating_sub(1)]) * k, (below[x] - above[x]) * k);
                let soft = 1.0 / (1.0 + (dx * dx + dy * dy).sqrt() / 1.2);
                let (dx, dy) = (dx * soft, dy * soft);
                let m = (dx * dx + dy * dy + 1.0).sqrt();
                *normal = [-dx / m, -dy / m, 1.0 / m];
            }
        });
        Self { w, h, um_px, hi, lo, shade_hi, shade_surface, normals }
    }

    pub(crate) fn lit(&self, color: &[Rgb], wet: &[f32], azimuth: f32, elevation: f32, strength: f32) -> Vec<Rgb> {
        let lp = LightParams::new(azimuth, elevation, self.um_px);
        let (w, h) = (self.w, self.h);
        let steps = if !lp.march { 0 } else if lp.grazing { w.saturating_add(h) } else { (((self.hi - self.lo) / lp.rise).ceil() as usize).max(1).min(w.saturating_add(h)) };
        let rays: Vec<_> = (1..=steps).map(|s| { let s = s as f32; (lp.rise * s, lp.sx * s, lp.sy * s) }).collect();
        let sat = |x: isize, y: isize| self.shade_surface[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize];
        (0..w * h).into_par_iter().map(|i| {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            let h0 = self.shade_surface[i];
            let mut lit = 1.0f32;
            for &(height, dx, dy) in &rays {
                let ray_h = h0 + height;
                if ray_h >= self.shade_hi || lit == 0.0 { break; }
                let (px, py) = (x as f32 + dx, y as f32 + dy);
                if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 { break; }
                let over = sat(round_nonnegative(px), round_nonnegative(py)) - ray_h;
                if over > 0.0 { lit = if lp.grazing { 0.0 } else { lit.min(1.0 - (over / (0.5 * lp.rise)).min(1.0)) }; }
            }
            lp.shade(color[i], self.normals[i], wet[i], lit, strength)
        }).collect()
    }
}

struct LightParams {
    ambient: f32,
    grazing: bool,
    lx: f32,
    ly: f32,
    lz: f32,
    rise: f32,
    march: bool,
    sx: f32,
    sy: f32,
    hv: [f32; 3],
}

impl LightParams {
    fn new(azimuth: f32, elevation: f32, um_px: f32) -> Self {
        let ambient = crate::lerp(0.3, 0.55, crate::smoothstep(10.0, 55.0, elevation));
        let elevation = elevation.clamp(0.0, 90.0);
        let (overhead, grazing) = (elevation >= 90.0, elevation <= 1e-3);
        let (az, el) = (azimuth.to_radians(), elevation.to_radians());
        let (lx, ly, lz) = if overhead { (0.0, 0.0, 1.0) }
            else if grazing { (az.cos(), -az.sin(), 0.0) }
            else { (el.cos() * az.cos(), -el.cos() * az.sin(), el.sin()) };
        let rise = if overhead || grazing { 0.0 } else { el.tan() * um_px };
        let m = (lx * lx + ly * ly).sqrt();
        let march = m > 1e-6 && (rise > 0.0 || grazing);
        let (sx, sy) = if march { (lx / m, ly / m) } else { (0.0, 0.0) };
        let hm = (lx * lx + ly * ly + (lz + 1.0) * (lz + 1.0)).sqrt();
        Self { ambient, grazing, lx, ly, lz, rise, march, sx, sy, hv: [lx / hm, ly / hm, (lz + 1.0) / hm] }
    }

    #[inline]
    fn shade(&self, p: Rgb, n: [f32; 3], wet: f32, lit: f32, strength: f32) -> Rgb {
        let ndl = (n[0] * self.lx + n[1] * self.ly + n[2] * self.lz).max(0.0);
        let direct = if self.grazing { ndl * lit } else { ndl * lit / self.lz };
        let diffuse = (self.ambient + (1.0 - self.ambient) * direct).min(1.6);
        let shade = (1.0 + strength * (diffuse - 1.0)).max(0.0);
        let ndh = (n[0] * self.hv[0] + n[1] * self.hv[1] + n[2] * self.hv[2]).max(0.0);
        let spec = (0.02 + 0.10 * (wet * 4.0).min(1.0)) * ndh.powi(40) * lit;
        [(p[0] * shade + spec).max(0.0), (p[1] * shade + spec).max(0.0), (p[2] * shade + spec).max(0.0)]
    }
}

impl Canvas {
    /// Sum of unlit color, lit color, and drying-stage counts over pixel rect `[px0, py0, px1, py1]`.
    pub fn probe_region(&self, [px0, py0, px1, py1]: [usize; 4], azimuth: f32, elevation: f32, strength: f32) -> ([[f64; 3]; 2], [usize; 4]) {
        let (w, h) = (self.f.w, self.f.h);
        let n = (px1 - px0) * (py1 - py0);
        let (mut sums, mut counts) = ([[0.0f64; 3]; 2], [0usize; 4]);
        if (self.engine < 4 || self.engine >= 9) && n <= 65536 {
            let um_px = self.px_mm() * 1000.0;
            let lp = LightParams::new(azimuth, elevation, um_px);
            let k = 0.5 / um_px;
            let surf_i = |i: usize| self.height[i] + self.wet.vol[i] * crate::surface::COAT_UM + self.wet.solv.get(i).copied().unwrap_or(0.0);
            let surf = |x: usize, y: usize| surf_i(y * w + x);
            let hrow = |yy: usize, xx: usize| {
                let row = yy * w;
                (surf_i(row + xx.saturating_sub(1)) + surf_i(row + xx) + surf_i(row + (xx + 1).min(w - 1))) / 3.0
            };
            let shade_surf = |x: usize, y: usize| (hrow(y.saturating_sub(1), x) + hrow(y, x) + hrow((y + 1).min(h - 1), x)) / 3.0;
            let hi = if !lp.march || lp.grazing || n <= 16 {
                f32::INFINITY
            } else {
                (0..w * h).into_par_iter().map(surf_i).reduce(|| f32::MIN, f32::max)
            };
            let max_steps = if lp.march { w.saturating_add(h) } else { 0 };
            for y in py0..py1 {
                for x in px0..px1 {
                    let i = y * w + x;
                    let plain = self.seen_at(i);
                    let dx = (surf((x + 1).min(w - 1), y) - surf(x.saturating_sub(1), y)) * k;
                    let dy = (surf(x, (y + 1).min(h - 1)) - surf(x, y.saturating_sub(1))) * k;
                    let soft = 1.0 / (1.0 + (dx * dx + dy * dy).sqrt() / 1.2);
                    let (dx, dy) = (dx * soft, dy * soft);
                    let m = (dx * dx + dy * dy + 1.0).sqrt();
                    let normal = [-dx / m, -dy / m, 1.0 / m];
                    let h0 = shade_surf(x, y);
                    let mut lit = 1.0f32;
                    for s in 1..=max_steps {
                        let s = s as f32;
                        let ray_h = h0 + lp.rise * s;
                        if ray_h >= hi || lit == 0.0 { break; }
                        let (rx, ry) = (x as f32 + lp.sx * s, y as f32 + lp.sy * s);
                        if rx < 0.0 || ry < 0.0 || rx >= w as f32 || ry >= h as f32 { break; }
                        let sx = round_nonnegative(rx).clamp(0, w as isize - 1) as usize;
                        let sy = round_nonnegative(ry).clamp(0, h as isize - 1) as usize;
                        let over = shade_surf(sx, sy) - ray_h;
                        if over > 0.0 { lit = if lp.grazing { 0.0 } else { lit.min(1.0 - (over / (0.5 * lp.rise)).min(1.0)) }; }
                    }
                    let lit_px = lp.shade(plain, normal, self.wet.vol[i], lit, strength);
                    for q in 0..3 {
                        sums[0][q] += plain[q] as f64;
                        sums[1][q] += lit_px[q] as f64;
                    }
                    counts[self.stage_at_index(i) as usize] += 1;
                }
            }
            return (sums, counts);
        }
        let optics = self.prepare_optics();
        let plain = optics.color();
        let lit = optics.seen_lit(azimuth, elevation, strength);
        for y in py0..py1 {
            for x in px0..px1 {
                let i = y * w + x;
                for q in 0..3 {
                    sums[0][q] += plain[i][q] as f64;
                    sums[1][q] += lit[i][q] as f64;
                }
                counts[self.stage_at_index(i) as usize] += 1;
            }
        }
        (sums, counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normals_and_rounding_edge_cases() {
        for v in [0.0, -0.0, f32::from_bits(1), 0.5, 1.5, 4095.5, f32::MAX] {
            assert_eq!(round_nonnegative(v), v.round() as isize);
        }
        let surface: Vec<f32> = (0..37 * 64).map(|i| (i % 17) as f32 * 0.125).collect();
        let p = PreparedLighting::new(&surface, 64, 37, 1.0);
        for n in &p.normals {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-5 && n[2] > 0.0);
        }
        let color = vec![[0.5; 3]; 64 * 37];
        let wet = vec![0.2; 64 * 37];
        for (az, el, s) in [(115.0, 55.0, 1.0), (0.0, 0.0, 1.0), (-30.0, 90.0, 1.5)] {
            let out = p.lit(&color, &wet, az, el, s);
            assert!(out.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
        }
    }
}
