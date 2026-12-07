//! Physical surface height (µm), woven linen, and wet-film leveling.

use crate::canvas::Canvas;
use crate::rng::hash2;
use rayon::prelude::*;

pub const COAT_UM: f32 = 25.0;
pub(crate) const SIGMA: f32 = 0.035;
pub(crate) const SET_TIME: f32 = 900.0;
const ADD_EPS_UM: f32 = 1e-4;
const BRIDGE_UM: f32 = 40.0;
pub(crate) const PEAK_FILM_UM: f32 = 1.0;
const POOL_MAX: f32 = 2.0;
const PAR_MIN: usize = 32_768;

#[derive(Clone, Copy, Debug)]
pub struct Linen { pub warp_per_cm: f32, pub weft_per_cm: f32, pub crown_um: f32, pub slubs: f32, pub seed: u64 }
impl Linen {
    pub fn fine(seed: u64) -> Self { Linen { warp_per_cm: 14.0, weft_per_cm: 12.0, crown_um: 160.0, slubs: 0.7, seed } }
}

pub(crate) fn rheology_at(engine: u32, stiff: f32) -> (f32, f32) {
    let s = stiff.clamp(0.0, 1.0);
    (10f32.powf(0.3 + 3.0 * s), 5.0 * (if engine < 4 { 60f32 } else { 600f32 }).powf(s))
}

fn level_band(lambda: f32, h: f32, eta: f32, tau_y: f32, set_time: f32) -> (f32, f32) {
    if h < 5e-8 { return (1.0, f32::INFINITY); }
    let pi = std::f32::consts::PI;
    let (tau, a_c) = if h < lambda / 6.0 {
        (3.0 * eta * (lambda / (2.0 * pi)).powi(4) / (SIGMA * h * h * h), tau_y * lambda.powi(3) / (8.0 * pi.powi(3) * SIGMA * h))
    } else {
        (2.0 * eta * lambda / (2.0 * pi * SIGMA), tau_y * lambda * lambda / (4.0 * pi * pi * SIGMA))
    };
    ((-set_time / tau).exp(), a_c * 1e6)
}

#[inline]
fn shrink(d: f32, decay: f32, a_c: f32) -> f32 { let m = d.abs(); d.signum() * (m * decay).max(m.min(a_c)) }

struct Bands { r1: usize, r2: usize, lam1: f32, lam2: f32 }
impl Bands {
    fn at(px_mm: f32) -> Bands {
        let r1 = ((0.15 / px_mm).round() as usize).max(1);
        let r2 = ((0.9 / px_mm).round() as usize).max(r1 + 1);
        Bands { r1, r2, lam1: ((2 * r1 + 1) as f32 * px_mm * 1.5).max(0.25) * 1e-3, lam2: ((2 * r2 + 1) as f32 * px_mm * 1.5).max(1.5) * 1e-3 }
    }
}

fn conserve_total(add: &[f32], out: &mut [f32], lo: impl Fn(usize) -> f32 + Sync, hi: impl Fn(usize) -> f32 + Sync) {
    let (sa, so): (f64, f64) = (add.iter().map(|&v| v as f64).sum(), out.iter().map(|&v| v as f64).sum());
    debug_assert!(so.is_finite(), "settle: non-finite film");
    if !(so > 0.0 && so.is_finite()) { return; }
    let mut k = (sa / so) as f32;
    let down = k < 1.0;
    let stop = |i: usize, v: f32| if down { v.min(lo(i)) } else { v.max(hi(i)) };
    let past = |i: usize, v: f32, k: f32| if down { v * k < lo(i) } else { v * k > hi(i) };
    let mut pinned = vec![false; out.len()];
    loop {
        let mut more = false;
        for (i, p) in pinned.iter_mut().enumerate() {
            if !*p && past(i, out[i], k) { *p = true; more = true; }
        }
        if !more { break; }
        let (mut fixed, mut free) = (0.0f64, 0.0f64);
        for (i, &v) in out.iter().enumerate() {
            if pinned[i] { fixed += stop(i, v) as f64; } else { free += v as f64; }
        }
        if free <= 0.0 { break; }
        k = ((sa - fixed) / free) as f32;
    }
    if out.len() >= PAR_MIN {
        out.par_iter_mut().zip(&pinned).enumerate().for_each(|(i, (o, &p))| *o = if p { stop(i, *o) } else { *o * k });
    } else {
        for (i, (o, &p)) in out.iter_mut().zip(&pinned).enumerate() { *o = if p { stop(i, *o) } else { *o * k }; }
    }
}

#[derive(Default)]
struct BlurScratch { tmp: Vec<f32>, columns: Vec<Vec<f32>> }

thread_local! {
    static BLUR_SCRATCH: std::cell::RefCell<BlurScratch> = std::cell::RefCell::new(BlurScratch::default());
    static SETTLE_SCRATCH: std::cell::RefCell<[Vec<f32>; 8]> = std::cell::RefCell::new(Default::default());
}

pub(crate) fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut out = Vec::new();
    box_blur_into(src, w, h, r, &mut out);
    out
}

pub(crate) fn box_blur_into(src: &[f32], w: usize, h: usize, r: usize, out: &mut Vec<f32>) {
    out.resize(w * h, 0.0);
    if r == 0 { out.copy_from_slice(src); return; }
    let n = (2 * r + 1) as f32;
    let BlurScratch { mut tmp, mut columns } = BLUR_SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
    tmp.resize(w * h, 0.0);
    let hrow = |y: usize, row: &mut [f32]| {
        let s = &src[y * w..(y + 1) * w];
        let mut acc = 0.0f32;
        for k in 0..=2 * r { acc += s[k.saturating_sub(r).min(w - 1)]; }
        for (x, o) in row.iter_mut().enumerate() {
            *o = acc / n;
            acc += s[(x + r + 1).min(w - 1)] - s[x.saturating_sub(r)];
        }
    };
    if w * h >= PAR_MIN {
        tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| hrow(y, row));
        columns.resize_with(w.div_ceil(64), Vec::new);
        columns.par_iter_mut().enumerate().for_each(|(bi, res)| {
            let (x0, nc) = (bi * 64, (w - bi * 64).min(64));
            res.resize(nc * h, 0.0);
            let mut sums = [0.0f32; 64];
            for k in 0..=2 * r {
                let row = &tmp[k.saturating_sub(r).min(h - 1) * w + x0..][..nc];
                for ci in 0..nc { sums[ci] += row[ci]; }
            }
            for (y, row) in res.chunks_exact_mut(nc).enumerate() {
                let top = &tmp[y.saturating_sub(r) * w + x0..][..nc];
                let bot = &tmp[(y + r + 1).min(h - 1) * w + x0..][..nc];
                for ci in 0..nc { row[ci] = sums[ci] / n; sums[ci] += bot[ci] - top[ci]; }
            }
        });
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (bi, block) in columns.iter().enumerate() {
                let (x0, nc) = (bi * 64, block.len() / h);
                row[x0..x0 + nc].copy_from_slice(&block[y * nc..(y + 1) * nc]);
            }
        });
    } else {
        for (y, row) in tmp.chunks_exact_mut(w).enumerate() { hrow(y, row); }
        let mut x0 = 0;
        while x0 < w {
            let nc = (w - x0).min(64);
            let mut sums = [0.0f32; 64];
            for k in 0..=2 * r {
                let row = &tmp[k.saturating_sub(r).min(h - 1) * w + x0..][..nc];
                for ci in 0..nc { sums[ci] += row[ci]; }
            }
            for y in 0..h {
                let top = &tmp[y.saturating_sub(r) * w + x0..][..nc];
                let bot = &tmp[(y + r + 1).min(h - 1) * w + x0..][..nc];
                let dst = &mut out[y * w + x0..][..nc];
                for ci in 0..nc { dst[ci] = sums[ci] / n; sums[ci] += bot[ci] - top[ci]; }
            }
            x0 += nc;
        }
    }
    BLUR_SCRATCH.with(|s| *s.borrow_mut() = BlurScratch { tmp, columns });
}

impl Canvas {
    pub fn px_mm(&self) -> f32 { self.mm_per_unit / self.f.scale }

    pub(crate) fn build_support(&mut self) {
        if let Some(p) = self.paper {
            let f = self.f;
            let s = crate::paper::lay(&p, f.x0, f.y0, f.w, f.h, self.px_mm());
            self.height = s.height;
            self.micro = s.micro;
            self.surf_gen += 1;
            return;
        }
        let Some(l) = self.linen else { return };
        let (w, ox, oy, px) = (self.f.w, self.f.x0, self.f.y0, self.px_mm());
        let ss = ((3.0 * px / (10.0 / l.warp_per_cm).min(10.0 / l.weft_per_cm)).ceil() as usize).clamp(2, 6);
        self.height.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let mut acc = 0.0;
                for j in 0..ss {
                    let ym = ((y + oy) as f32 + (j as f32 + 0.5) / ss as f32) * px;
                    for i in 0..ss {
                        acc += linen_um(((x + ox) as f32 + (i as f32 + 0.5) / ss as f32) * px, ym, &l);
                    }
                }
                *v = acc / (ss * ss) as f32;
            }
        });
        self.surf_gen += 1;
    }

    pub(crate) fn settle(&mut self, rect: (usize, usize, usize, usize), add: &[f32], stiff: &[f32]) -> Vec<f32> {
        self.settle_for(rect, add, stiff, &vec![SET_TIME; add.len()], false, None)
    }

    pub(crate) fn wet_surface(&self) -> Vec<f32> {
        let (w, h) = (self.f.w, self.f.h);
        if self.engine < 4 || self.engine >= 9 {
            return (0..w * h).into_par_iter().map(|i| self.height[i] + self.wet.vol[i] * COAT_UM + self.wet.solv.get(i).copied().unwrap_or(0.0)).collect();
        }
        let wet: Vec<f32> = self.wet.vol.par_iter().enumerate().map(|(i, v)| v * COAT_UM + self.wet.solv.get(i).copied().unwrap_or(0.0)).collect();
        if wet.par_iter().all(|&a| a <= 0.0) { return self.height.clone(); }
        let Bands { r1, .. } = Bands::at(self.px_mm());
        let fine = box_blur(&box_blur(&self.height, w, h, r1), w, h, r1);
        (0..w * h).into_par_iter().map(|i| {
            let a = wet[i];
            if a <= 0.0 { return self.height[i]; }
            let paint = self.wet.vol[i] * COAT_UM;
            let liq = if self.drain { paint - paint * self.wet.hide[i][7].clamp(0.0, 1.0) } else { paint };
            let bridge = if self.liquid_film_levels { liq + self.wet.solv.get(i).copied().unwrap_or(0.0) } else { liq };
            fine[i] + (self.height[i] - fine[i]) * (-bridge / BRIDGE_UM).exp() + a
        }).collect()
    }

    pub(crate) fn settle_for(&mut self, rect: (usize, usize, usize, usize), add: &[f32], stiff: &[f32], sets: &[f32], bridge: bool, fluid: Option<&[f32]>) -> Vec<f32> {
        self.settle_with_transport(rect, add, stiff, sets, bridge, fluid, None, true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_with_transport(&mut self, rect: (usize, usize, usize, usize), add: &[f32], stiff: &[f32], sets: &[f32], bridge: bool, fluid: Option<&[f32]>, transport: Option<&mut Vec<(usize, usize, f32)>>, raise: bool) -> Vec<f32> {
        let clean: Vec<f32>;
        let add = if add.iter().any(|&a| a > 0.0 && a < ADD_EPS_UM) {
            clean = add.iter().map(|&a| if a < ADD_EPS_UM { 0.0 } else { a }).collect();
            &clean[..]
        } else { add };
        let split = fluid.map(|f| {
            let liquid: Vec<f32> = add.iter().zip(f).map(|(&a, &f)| if a * f < ADD_EPS_UM { 0.0 } else { a * f }).collect();
            let packed: Vec<f32> = add.iter().zip(&liquid).map(|(&a, &l)| a - l).collect();
            (packed, liquid)
        });
        let (liq, under): (&[f32], Option<&[f32]>) = match &split { Some((p, l)) => (&l[..], Some(&p[..])), None => (add, None) };
        let ((x0, y0, x1, y1), w) = (rect, self.f.w);
        let ((rw, rh), par) = ((x1 - x0, y1 - y0), (x1 - x0) * (y1 - y0) >= PAR_MIN);
        let Bands { r1, r2, lam1, lam2 } = Bands::at(self.px_mm());
        let engine = if bridge { self.engine } else { self.engine.min(3) };
        let mut scratch = SETTLE_SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
        let [old, s, mid, l1, l2, laid, kept, fine] = &mut scratch;
        old.resize(rw * rh, 0.0);
        s.resize(rw * rh, 0.0);
        for y in 0..rh {
            for x in 0..rw {
                let i = y * rw + x;
                old[i] = self.height[(y0 + y) * w + x0 + x];
                s[i] = old[i] + add[i];
            }
        }
        box_blur_into(s, rw, rh, r1, mid);
        box_blur_into(mid, rw, rh, r1, l1);
        box_blur_into(l1, rw, rh, r2, mid);
        box_blur_into(mid, rw, rh, r2, l2);
        let mut out = vec![0.0f32; rw * rh];
        let eval_row = |y: usize, row: &mut [f32]| {
            for x in 0..rw {
                let (i, a) = (y * rw + x, liq[y * rw + x]);
                if a <= 0.0 { row[x] = 0.0; continue; }
                let (eta, ty) = rheology_at(engine, stiff[i]);
                let ((k1, c1), (k2, c2)) = (level_band(lam1, a * 1e-6, eta, ty, sets[i]), level_band(lam2, a * 1e-6, eta, ty, sets[i]));
                let lev = l2[i] + shrink(s[i] - l1[i], k1, c1) + shrink(l1[i] - l2[i], k2, c2);
                let base = match under { Some(p) if p[i] > 0.0 => old[i] + p[i], _ => old[i] };
                row[x] = (lev - base).max(0.0);
            }
        };
        if par { out.par_chunks_mut(rw).enumerate().for_each(|(y, r)| eval_row(y, r)); }
        else { for (y, r) in out.chunks_exact_mut(rw).enumerate() { eval_row(y, r); } }
        box_blur_into(liq, rw, rh, r2, mid);
        box_blur_into(mid, rw, rh, r2, laid);
        box_blur_into(&out, rw, rh, r2, mid);
        box_blur_into(mid, rw, rh, r2, kept);
        let rescale = |(i, o): (usize, &mut f32)| {
            let r = laid[i] / kept[i];
            if liq[i] <= 0.0 { *o = 0.0; }
            else if kept[i] > laid[i] * 1e-3 && r.is_finite() && (*o * r).is_finite() { *o *= r; }
            else { *o = liq[i]; }
        };
        if par { out.par_iter_mut().enumerate().for_each(rescale); } else { out.iter_mut().enumerate().for_each(rescale); }
        let mut local_transport = Vec::new();
        let transport = if self.engine >= 9 && bridge { Some(transport.unwrap_or(&mut local_transport)) } else { transport };
        if self.engine >= 9 && bridge {
            let ceiling = s.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let clamp_fn = |(i, o): (usize, &mut f32)| { *o = o.clamp(0.0, (ceiling - (old[i] + under.map_or(0.0, |p| p[i]))).max(0.0)); };
            if par { out.par_iter_mut().enumerate().for_each(clamp_fn); } else { out.iter_mut().enumerate().for_each(clamp_fn); }
        } else {
            conserve_total(liq, &mut out, |_| f32::NEG_INFINITY, |_| f32::INFINITY);
        }
        if let Some(transport) = transport {
            let target = out;
            out = liq.to_vec();
            let (mut donors, mut receivers, mut zeros) = (Vec::new(), Vec::new(), Vec::new());
            for vertical in [false, true] {
                let (lines, len) = if vertical { (rw, rh) } else { (rh, rw) };
                zeros.resize(len + 1, 0u32);
                for line in 0..lines {
                    let index = |p| if vertical { p * rw + line } else { line * rw + p };
                    donors.clear(); receivers.clear(); zeros[0] = 0;
                    for p in 0..len {
                        let idx = index(p);
                        zeros[p + 1] = zeros[p] + u32::from(liq[idx] <= 0.0);
                        if out[idx] > target[idx] { donors.push(p); } else if out[idx] < target[idx] { receivers.push(p); }
                    }
                    let (mut d, mut r) = (0, 0);
                    while d < donors.len() && r < receivers.len() {
                        let (from, to) = (donors[d], receivers[r]);
                        if from.abs_diff(to) > 2 * r2 || zeros[from.max(to)] > zeros[from.min(to)] {
                            if from < to { d += 1; } else { r += 1; }
                            continue;
                        }
                        let (i, j) = (index(from), index(to));
                        let (give, need) = (out[i] - target[i], target[j] - out[j]);
                        let moved = give.min(need);
                        if moved > 0.0 { out[i] -= moved; out[j] += moved; transport.push((i, j, moved)); }
                        if give <= need { d += 1; }
                        if need <= give { r += 1; }
                    }
                }
            }
        }
        let liquid = under.map(|p| {
            let l = out.clone();
            for (o, &p) in out.iter_mut().zip(p) { if p > 0.0 { *o += p; } }
            l
        });
        if raise {
            self.raise(rect, old, add, &out);
            if bridge && self.engine < 9 {
                box_blur_into(old, rw, rh, r1, mid);
                box_blur_into(mid, rw, rh, r1, fine);
                for y in 0..rh {
                    for x in 0..rw {
                        let i = y * rw + x;
                        if add[i] > 0.0 {
                            let depth = liquid.as_ref().map_or(out[i], |l| l[i]);
                            self.height[(y0 + y) * w + x0 + x] -= (old[i] - fine[i]) * (1.0 - (-depth.max(0.0) / BRIDGE_UM).exp());
                        }
                    }
                }
            }
        }
        SETTLE_SCRATCH.with(|s| *s.borrow_mut() = scratch);
        out
    }

    fn raise(&mut self, rect: (usize, usize, usize, usize), old: &[f32], add: &[f32], out: &[f32]) {
        let ((x0, y0, x1, y1), w) = (rect, self.f.w);
        let rw = x1 - x0;
        for y in 0..y1 - y0 {
            for x in 0..rw {
                let i = y * rw + x;
                if add[i] > 0.0 { self.height[(y0 + y) * w + x0 + x] = old[i] + out[i]; }
            }
        }
        self.surf_gen += 1;
    }

    pub(crate) fn settle_film(&mut self, add: &[f32], stiff: f32) -> Vec<f32> {
        let ((w, h), n) = ((self.f.w, self.f.h), self.f.w * self.f.h);
        debug_assert_eq!(add.len(), n);
        let add: Vec<f32> = add.iter().map(|&a| if a.is_finite() && a >= ADD_EPS_UM { a } else { 0.0 }).collect();
        let Bands { r1, r2, lam1, lam2 } = Bands::at(self.px_mm());
        let old = self.height.clone();
        let l1 = box_blur(&box_blur(&old, w, h, r1), w, h, r1);
        let l2 = box_blur(&box_blur(&l1, w, h, r2), w, h, r2);
        let (eta, ty) = rheology_at(self.engine, stiff);
        let (rate, gather): (Vec<f32>, Vec<f32>) = (0..n).into_par_iter().map(|i| {
            let a = add[i];
            if a <= 0.0 { return (0.0, 0.0); }
            let (mut rate, mut gather) = (0.0, 0.0);
            for (lam, d) in [(lam1, old[i] - l1[i]), (lam2, l1[i] - l2[i])] {
                let (decay, a_c) = level_band(lam, a * 1e-6, eta, ty, SET_TIME);
                if !a_c.is_finite() { continue; }
                let (t_tau, over) = (-decay.max(1e-30).ln(), (d.abs() - a_c).max(0.0) / a);
                if d > 0.0 { rate += 2.0 * over * t_tau; } else { gather += over * t_tau; }
            }
            (rate, gather.min(1.0))
        }).unzip();
        let drain: Vec<f32> = (0..n).map(|i| if add[i] <= 0.0 { 0.0 } else { add[i] - (add[i] / (1.0 + rate[i]).sqrt()).max(add[i].min(PEAK_FILM_UM)) }).collect();
        let wgt: Vec<f32> = (0..n).map(|i| add[i] * gather[i]).collect();
        let rd = 2 * r1;
        let bd = box_blur(&box_blur(&drain, w, h, rd), w, h, rd);
        let bw = box_blur(&box_blur(&wgt, w, h, rd), w, h, rd);
        let gain: Vec<f32> = (0..n).map(|i| {
            if wgt[i] <= 0.0 || bw[i] <= 0.0 { return 0.0; }
            let g = wgt[i] * bd[i] / bw[i];
            if g.is_finite() { g.min((POOL_MAX - 1.0) * add[i]) } else { 0.0 }
        }).collect();
        let bg = box_blur(&box_blur(&gain, w, h, rd), w, h, rd);
        let mut out: Vec<f32> = (0..n).map(|i| {
            let a = add[i];
            if a <= 0.0 { return 0.0; }
            let used = if bd[i] > 0.0 { (bg[i] / bd[i]).clamp(0.0, 1.0) } else { 0.0 };
            let v = a - drain[i] * used + gain[i];
            if v.is_finite() { v.max(0.0) } else { a }
        }).collect();
        conserve_total(&add, &mut out, |i| add[i].min(PEAK_FILM_UM), |i| POOL_MAX * add[i]);
        self.raise((0, 0, w, h), &old, &add, &out);
        out
    }
}

pub(crate) fn vnoise(x: f32, y: f32, seed: u64) -> f32 {
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - ix as f32, y - iy as f32);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (a, b, c, d) = (hash2(ix, iy, seed), hash2(ix + 1, iy, seed), hash2(ix, iy + 1, seed), hash2(ix + 1, iy + 1, seed));
    let (top, bot) = (a + (b - a) * sx, c + (d - c) * sx);
    top + (bot - top) * sy
}

fn linen_um(xm: f32, ym: f32, l: &Linen) -> f32 {
    use std::f32::consts::PI;
    let (seed, x0, y0) = (l.seed, xm * l.warp_per_cm / 10.0, ym * l.weft_per_cm / 10.0);
    let u = x0 + 0.25 * (vnoise(x0 * 0.45, y0 * 0.06, seed) - 0.5);
    let v = y0 + 0.5 * l.slubs * (vnoise(x0 * 0.06, y0 * 0.45, seed + 3) - 0.5) + 0.25 * (vnoise(x0 * 0.2, y0 * 0.9, seed + 9) - 0.5);
    let (iu, iv) = (u.floor() as i64, v.floor() as i64);
    let (fu, fv) = (u - iu as f32, v - iv as f32);
    let tw = 0.85 + 0.3 * vnoise(iu as f32 * 0.93, v * 0.3, seed + 11);
    let slub = vnoise(u * 0.25, iv as f32 * 0.93, seed + 13);
    let th = 0.8 + 0.3 * vnoise(u * 0.4, iv as f32 * 0.93, seed + 17) + l.slubs * 1.2 * (slub - 0.6).max(0.0);
    let (warp, weft) = ((PI * fu).sin().max(0.0).powf(0.7) * tw, (PI * fv).sin().max(0.0).powf(0.7) * th);
    let (a, b) = if (iu + iv).rem_euclid(2) == 0 { (warp * (PI * fv).sin().max(0.0).sqrt(), weft * 0.55) } else { (warp * 0.55, weft * (PI * fu).sin().max(0.0).sqrt()) };
    l.crown_um * (a.max(b) + 0.06 * (vnoise(x0 * 3.1, y0 * 3.1, seed + 19) - 0.5))
}

#[cfg(test)]
mod box_blur_tests {
    use super::*;

    fn reference(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
        if r == 0 { return src.to_vec(); }
        let (n, mut tmp, mut out) = ((2 * r + 1) as f32, vec![0.0; w * h], vec![0.0; w * h]);
        for (y, row) in tmp.chunks_exact_mut(w).enumerate() {
            let (s, mut acc) = (&src[y * w..(y + 1) * w], 0.0f32);
            for k in 0..=2 * r { acc += s[k.saturating_sub(r).min(w - 1)]; }
            for (x, o) in row.iter_mut().enumerate() { *o = acc / n; acc += s[(x + r + 1).min(w - 1)] - s[x.saturating_sub(r)]; }
        }
        for x in 0..w {
            let mut acc = 0.0f32;
            for k in 0..=2 * r { acc += tmp[k.saturating_sub(r).min(h - 1) * w + x]; }
            for y in 0..h { out[y * w + x] = acc / n; acc += tmp[(y + r + 1).min(h - 1) * w + x] - tmp[y.saturating_sub(r) * w + x]; }
        }
        out
    }

    #[test]
    fn row_major_columns_preserve_reference_bits() {
        let vals = [0.0, -0.0, f32::from_bits(1), -f32::from_bits(1), f32::MIN_POSITIVE, -f32::MIN_POSITIVE, 1.0, -1.0, f32::from_bits(0x3f800001), 1e20, -1e20];
        for threads in [1, 4] {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| {
                let mut actual = vec![f32::NAN; 10000];
                let mut check = |src: &[f32], w, h, r| {
                    let expected = reference(src, w, h, r);
                    box_blur_into(src, w, h, r, &mut actual);
                    assert_eq!(actual.len(), expected.len());
                    for (i, (&a, &b)) in actual.iter().zip(&expected).enumerate() { assert_eq!(a.to_bits(), b.to_bits(), "{w}x{h} r={r} px {i}"); }
                };
                for w in [129, 1, 2, 63, 64, 65, 127] {
                    for h in [1, 2, 5, 65] {
                        for pat in 0..3 {
                            let src: Vec<f32> = (0..w * h).map(|i| match pat { 0 => -0.0, 1 => vals[i % vals.len()], _ => f32::from_bits(((i as u32).wrapping_mul(1664525).wrapping_add(1013904223) & 0x807fffff) | 0x3f000000) }).collect();
                            for r in [0, 1, 3, w.max(h) + 1] { check(&src, w, h, r); }
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod liquid_film_tests {
    use super::*;

    #[test]
    fn absent_switch_keeps_the_old_surface_and_lighting_through_checkpoints() {
        let prepared = crate::Style::oil().prepare(80, 1.0, 3);
        for engine in [4, 5, 7, 8] {
            let mut c = prepared.clone().with_engine(engine);
            c.wet.solv = vec![0.0; c.height.len()];
            for i in 0..c.height.len() { c.wet.vol[i] = (i % 7) as f32 * 0.3; c.wet.solv[i] = (i % 11) as f32 * 30.0; }
            assert!(!c.liquid_film_levels());
            let (w, h) = (c.f.w, c.f.h);
            let fine = box_blur(&box_blur(&c.height, w, h, Bands::at(c.px_mm()).r1), w, h, Bands::at(c.px_mm()).r1);
            let expected: Vec<f32> = (0..w * h).map(|i| {
                let a = c.wet.vol[i] * COAT_UM + c.wet.solv[i];
                if a <= 0.0 { c.height[i] } else { fine[i] + (c.height[i] - fine[i]) * (-c.wet.vol[i] * COAT_UM / BRIDGE_UM).exp() + a }
            }).collect();
            crate::tests::image_tolerance::assert_fields_close(c.wet_surface(), expected.iter().copied());
            let old_lit = c.seen_lit(315.0, 55.0, 1.0);
            for levels in [false, true] {
                let c = c.clone().with_liquid_film_levels(levels);
                let mut saved = Vec::new();
                c.write_state(&mut saved, "").unwrap();
                let restored = Canvas::read_state(&mut &saved[..]).unwrap().0;
                assert_eq!((restored.liquid_film_levels(), restored.wet_surface(), restored.seen_lit(315.0, 55.0, 1.0)), (levels, c.wet_surface(), c.seen_lit(315.0, 55.0, 1.0)));
                if levels { assert_ne!(restored.seen_lit(315.0, 55.0, 1.0), old_lit); }
                else { crate::tests::image_tolerance::assert_fields_close(restored.wet_surface(), expected.iter().copied()); }
            }
        }
    }
}
