//! Top-down oil curing and skin wrinkling (engine 9 material revision 1).

use crate::canvas::Canvas;
use crate::drying::{GEL, Pace, lean_of, rate};
use crate::surface::{COAT_UM, SIGMA, box_blur_into, rheology_at, vnoise};
use rayon::prelude::*;
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, SQRT_2, TAU};

pub const MATERIAL: u32 = 1;
pub const OXYGEN_UM: f32 = 80.0;
pub const THROUGH: f32 = 0.6;
pub const SKIN_PA: f32 = 5.0e6;
pub const EXPAND: f32 = 0.025;
pub const MODULUS_PER_YIELD: f32 = 20.0;
pub const TICK_MIN: f64 = 360.0;
pub const OIL_SPREAD: f32 = 0.3;
pub const DRIER_SPREAD: f32 = 0.5;

const NU: f32 = 0.4; const EXPAND_MIN: f32 = 2.0 * 24.0 * 60.0; const FILM_MIN: f32 = 24.0 * 60.0;
const DRY_UM: f32 = 0.05; const DEEP: f32 = 1.817; const BAND_LAMBDA: f32 = 5.3; const BAND_MAX: usize = 16;
const BANDS: [u8; 8] = [1, 2, 3, 4, 6, 8, 12, 16]; const GROW: f32 = 0.1; const DRAW_ALL: u64 = 2;
const SEED_UM: f32 = 1.0; const DOMAIN_UM: f32 = 40.0; const DOMAIN_MM: f32 = 12.0;
const WARP_MM: f32 = 1.2; const WARP_SCALE_MM: f32 = 5.0; const RIDGE_SPREAD: f32 = 0.5;
const JITTER: f32 = 0.4; const JITTER_MM: [f32; 3] = [8.0, 4.0, 2.0]; const FINEST: f32 = 4.0;
const FOLD_SPREAD: f32 = 1.2; const FOLD_LAMBDAS: f32 = 12.0; const FOLD_REACH: f32 = 2.5;
const FOLD_RUN: f32 = 0.5; const FOLD_STEER: f32 = 0.5; const FOLD_UNLOAD: f32 = 0.25;
const FOLD_SETTLE: usize = 8; const FOLD_WIDTH: f32 = 0.6; const TALL: f32 = 3.5;
const SETTLE: usize = 24; const SETTLE_GAIN: f32 = 4.0; const FLOW_INDEX: f32 = 0.5;
const FOLD: usize = 4; const BEND: usize = 3; const TILE: usize = 32; const FLAT: f32 = -1.0;
const PATCH_MM: [f32; 6] = [16.0, 8.0, 4.0, 2.0, 1.0, 0.5];
const JITTER_SEED: u64 = 0x7a11_5eed; const FOLD_SEED: u64 = 0xf01d_5eed;
const OIL_SEED: u64 = 0x0011_5eed; const DRIER_SEED: u64 = 0xd41e_5eed;
const NONE: u32 = u32::MAX; const PAR_MIN: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Packet {
    pub h: f32, pub s: f32, pub x: f32, pub n: f32, pub w: f32,
    pub born: f32, pub v0: f32, pub stiff: f32, pub binder: f32, pub slope: f32, pub below: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Film { pub top: Vec<u32>, pub pool: Vec<Packet>, free: Vec<u32>, pub live: usize, pub ticked: f64 }

impl Film {
    fn push(&mut self, p: Packet) -> u32 {
        self.live += 1;
        match self.free.pop() { Some(i) => { self.pool[i as usize] = p; i } None => { self.pool.push(p); (self.pool.len() - 1) as u32 } }
    }
    pub(crate) fn column(&self, i: usize) -> impl Iterator<Item = &Packet> {
        let mut at = self.top.get(i).copied().unwrap_or(NONE);
        std::iter::from_fn(move || { if at == NONE { return None; } let p = &self.pool[at as usize]; at = p.below; Some(p) })
    }
    pub(crate) fn from_columns(columns: Vec<Vec<Packet>>, ticked: f64) -> Film {
        let mut f = Film { top: vec![NONE; columns.len()], pool: Vec::new(), free: Vec::new(), live: 0, ticked };
        for (i, column) in columns.into_iter().enumerate() {
            let mut below = NONE;
            for p in column.into_iter().rev() { below = f.push(Packet { below, ..p }); }
            f.top[i] = below;
        }
        f
    }
}

#[derive(Clone, Copy)]
struct Site {
    at: u32, delta: f32, band: u8, next: u8, mix: f32, lam: f32, plate: f32, floor: f32,
    measure: bool, runs: bool, nf: f32, bend: f32, hold: f32, c: f32, cap: f32, yielded: f32, gives: f32,
}
impl Default for Site {
    fn default() -> Self {
        Site { at: NONE, delta: 0.0, band: 0, next: 0, mix: 0.0, lam: 0.0, plate: 0.0, floor: 0.0, measure: false, runs: false, nf: 0.0, bend: 0.0, hold: 0.0, c: 0.0, cap: 0.0, yielded: 0.0, gives: 0.0 }
    }
}
impl Site {
    fn share(&self, band: u8) -> f32 { if band == self.band { 1.0 - self.mix } else if band == self.next { self.mix } else { 0.0 } }
    fn ask(&self, slope: f32) -> f32 {
        let hold = if slope > 0.0 { self.hold.min(self.yielded / slope) } else { self.hold };
        (2.0 * (self.nf - self.bend - hold) / self.c).min(self.cap)
    }
}

#[derive(Default)]
struct Scratch {
    z: Vec<f32>, wf: Vec<f32>, need: Vec<f32>, press: Vec<f32>, held: Vec<f32>, skin: Vec<f32>,
    msq: Vec<f32>, born: Vec<f32>, inner: Vec<f32>, wx: Vec<f32>, wy: Vec<f32>, dw: Vec<f32>,
    tmp: Vec<f32>, mr: Vec<f32>, m2r: Vec<f32>, mi: Vec<f32>, near: Vec<f32>, far: Vec<f32>,
    rho: Vec<f32>, wrinkled: Vec<f32>, zr: Vec<f32>, px: Vec<f32>, py: Vec<f32>, dot: Vec<f32>,
    shape: Vec<f32>, rms: Vec<f32>,
}
impl Scratch {
    fn reset(&mut self, pn: usize) {
        for b in [&mut self.z, &mut self.wf, &mut self.need, &mut self.press, &mut self.held, &mut self.skin,
            &mut self.msq, &mut self.born, &mut self.inner, &mut self.wx, &mut self.wy, &mut self.dw,
            &mut self.zr, &mut self.px, &mut self.py, &mut self.dot] { b.clear(); b.resize(pn, 0.0); }
        for b in [&mut self.tmp, &mut self.mr, &mut self.m2r, &mut self.mi, &mut self.near, &mut self.far,
            &mut self.rho, &mut self.wrinkled, &mut self.shape, &mut self.rms] { b.clear(); }
    }
}
thread_local! { static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default()); }

#[inline] fn mul_into(dst: &mut [f32], a: &[f32], b: &[f32]) { dst.par_iter_mut().zip(a).zip(b).for_each(|((d, x), y)| *d = x * y); }
#[inline] fn mul3_into(dst: &mut [f32], a: &[f32], b: &[f32], c: &[f32]) { dst.par_iter_mut().zip(a).zip(b).zip(c).for_each(|(((d, x), y), z)| *d = x * y * z); }
#[inline] fn diff_norm(a: f32, da: f32, b: f32, db: f32) -> f32 { if da > 1e-6 && db > 1e-6 { a / da - b / db } else { 0.0 } }
#[inline] fn norm2_masked(dst: &mut [f32], x: &[f32], y: &[f32], m: &[f32]) { dst.par_iter_mut().zip(x).zip(y).zip(m).for_each(|(((d, x), y), m)| *d = m * (x * x + y * y)); }
#[inline] fn is_interior(x: usize, y: usize, w: usize, h: usize, at: impl Fn(usize, usize) -> bool) -> bool {
    at(x, y) && x > 0 && x + 1 < w && y > 0 && y + 1 < h && at(x - 1, y) && at(x + 1, y) && at(x, y - 1) && at(x, y + 1)
}
#[inline] fn div_safe(num: &mut [f32], den: &[f32]) {
    if num.len() >= PAR_MIN { num.par_iter_mut().zip(den).for_each(|(n, &d)| *n = if d > 1e-6 { *n / d } else { 0.0 }); }
    else { for (n, &d) in num.iter_mut().zip(den) { *n = if d > 1e-6 { *n / d } else { 0.0 }; } }
}

#[derive(Clone, Copy)] struct Grid { w: usize, h: usize }
impl Grid {
    #[inline]
    fn bilinear(self, grid: &[f32], fx: f32, fy: f32) -> f32 {
        let (fx, fy) = (fx.clamp(0.0, (self.w - 1) as f32), fy.clamp(0.0, (self.h - 1) as f32));
        let (i, j, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        crate::lerp(crate::lerp(grid[j * self.w + i], grid[j * self.w + i1], tx), crate::lerp(grid[j1 * self.w + i], grid[j1 * self.w + i1], tx), ty)
    }
    #[inline] fn blur2(self, v: &[f32], r: usize, tmp: &mut Vec<f32>, out: &mut Vec<f32>) { box_blur_into(v, self.w, self.h, r, tmp); box_blur_into(tmp, self.w, self.h, r, out); }
    #[inline] fn blur_norm(self, v: &[f32], den: &[f32], r: usize, tmp: &mut Vec<f32>, out: &mut Vec<f32>) { self.blur2(v, r, tmp, out); div_safe(out, den); }
    #[inline]
    fn bandpass(self, v: &[f32], mr: &[f32], m2r: &[f32], r: usize, tmp: &mut Vec<f32>, near: &mut Vec<f32>, far: &mut Vec<f32>) {
        self.blur_norm(v, mr, r, tmp, near);
        self.blur_norm(v, m2r, 2 * r, tmp, far);
        near.par_iter_mut().zip(&*far).for_each(|(n, f)| *n -= f);
    }
    fn gradient(self, v: &[f32], inv: f32, gx: &mut [f32], gy: &mut [f32]) {
        let (w, h) = (self.w, self.h);
        gx.par_chunks_mut(w).zip(gy.par_chunks_mut(w)).enumerate().for_each(|(y, (gx, gy))| {
            let (ym, yp, row) = (y.saturating_sub(1) * w, (y + 1).min(h - 1) * w, y * w);
            for x in 0..w { gx[x] = (v[row + (x + 1).min(w - 1)] - v[row + x.saturating_sub(1)]) * inv; gy[x] = (v[yp + x] - v[ym + x]) * inv; }
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn rms_slope(self, v: &[f32], inv: f32, inner: &[f32], r: usize, px: &mut Vec<f32>, py: &mut Vec<f32>, dot: &mut Vec<f32>, tmp: &mut Vec<f32>, out: &mut Vec<f32>, within: &mut Vec<f32>) {
        self.gradient(v, inv, px, py);
        norm2_masked(dot, px, py, inner);
        self.blur2(inner, r, tmp, within);
        self.blur_norm(dot, within, r, tmp, out);
        out.par_iter_mut().for_each(|f| *f = if *f > 1e-12 { f.sqrt() } else { 0.0 });
    }
}

fn band_gain(r: usize) -> f32 {
    let lambda = BAND_LAMBDA * r as f32;
    let twice = |w: usize| ((PI * w as f32 / lambda).sin() / (w as f32 * (PI / lambda).sin())).powi(2);
    (twice(2 * r + 1) - twice(4 * r + 1)).max(0.05)
}

fn patches(marks: &[bool], tw: usize, th: usize, m: usize) -> Vec<(usize, usize, usize, usize)> {
    let (mut boxes, mut seen) = (Vec::<(usize, usize, usize, usize)>::new(), vec![false; tw * th]);
    for i in 0..tw * th {
        if !marks[i] || seen[i] { continue; }
        let (mut b, mut todo) = ((tw, th, 0, 0), vec![i]);
        seen[i] = true;
        while let Some(j) = todo.pop() {
            let (x, y) = (j % tw, j / tw);
            b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
            for v in y.saturating_sub(2 * m)..(y + 2 * m + 1).min(th) {
                for u in x.saturating_sub(2 * m)..(x + 2 * m + 1).min(tw) {
                    if marks[v * tw + u] && !seen[v * tw + u] { seen[v * tw + u] = true; todo.push(v * tw + u); }
                }
            }
        }
        boxes.push((b.0.saturating_sub(m), b.1.saturating_sub(m), (b.2 + m).min(tw), (b.3 + m).min(th)));
    }
    while let Some((a, b)) = (0..boxes.len()).flat_map(|a| (a + 1..boxes.len()).map(move |b| (a, b)))
        .find(|&(a, b)| { let (p, q) = (boxes[a], boxes[b]); p.0 < q.2 && q.0 < p.2 && p.1 < q.3 && q.1 < p.3 })
    {
        let (q, p) = (boxes.swap_remove(b), &mut boxes[a]);
        *p = (p.0.min(q.0), p.1.min(q.1), p.2.max(q.2), p.3.max(q.3));
    }
    boxes.sort_unstable_by_key(|b| (b.1, b.0));
    boxes
}

fn run_rows<S>(rows: &mut [f32], w: usize, par: bool, init: impl Fn() -> S + Sync + Send, f: impl Fn(&mut S, usize, &mut [f32]) + Sync) {
    if par { rows.par_chunks_mut(w).enumerate().for_each_init(init, |s, (j, row)| f(s, j, row)); }
    else { let mut s = init(); for (j, row) in rows.chunks_mut(w).enumerate() { f(&mut s, j, row); } }
}

/// Precomputed per-pixel Gaussian step ratios so multi-pass `settle` skips `exp()` and per-row heap allocs.
struct GaussPlan { k: isize, taps: isize, reach: usize, step: Vec<f32>, aa: Vec<f32> }

impl GaussPlan {
    fn new(sigma: &[f32], scale: f32) -> Self {
        let (least, most) = sigma.iter().fold((f32::MAX, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
        let k = ((scale * least / 1.5).floor() as isize).max(1);
        let taps = (3.0 * scale * most / k as f32).ceil() as isize;
        let (reach, mut step, mut aa) = ((taps * k) as usize, vec![0.0f32; sigma.len()], vec![0.0f32; sigma.len()]);
        let fill = |s: f32| { let sig = scale * s / k as f32; let st = (-0.5 / (sig * sig)).exp(); (st, st * st) };
        if sigma.len() >= PAR_MIN { step.par_iter_mut().zip(&mut aa).zip(sigma).for_each(|((st, a), &s)| (*st, *a) = fill(s)); }
        else { for ((st, a), &s) in step.iter_mut().zip(&mut aa).zip(sigma) { (*st, *a) = fill(s); } }
        Self { k, taps, reach, step, aa }
    }

    fn row_pass<'a>(&self, o: &mut [f32], off: usize, (norm, wt, st): &mut (Vec<f32>, Vec<f32>, Vec<f32>), tap: impl Fn(isize) -> &'a [f32]) {
        let nx = o.len();
        let (st0, aa) = (&self.step[off..off + nx], &self.aa[off..off + nx]);
        norm.clear(); norm.resize(nx, 1.0); wt.clear(); wt.resize(nx, 1.0); st.clear(); st.extend_from_slice(st0);
        o.copy_from_slice(&tap(0)[..nx]);
        for j in 1..=self.taps {
            let (p, m) = (&tap(j * self.k)[..nx], &tap(-j * self.k)[..nx]);
            for i in 0..nx { wt[i] *= st[i]; st[i] *= aa[i]; o[i] += wt[i] * (p[i] + m[i]); norm[i] += 2.0 * wt[i]; }
        }
        for i in 0..nx { o[i] /= norm[i]; }
    }

    fn apply(&self, src: &[f32], g: Grid, (x0, y0, x1, y1): (usize, usize, usize, usize), tmp: &mut Vec<f32>, out: &mut Vec<f32>) {
        let (w, h, nx, reach) = (g.w, g.h, x1 - x0, self.reach);
        tmp.resize(w * h, 0.0);
        out.resize(w * h, 0.0);
        let (t0, t1, par) = (y0.saturating_sub(reach), (y1 + reach).min(h), nx * (y1 - y0) >= PAR_MIN);
        let bufs = || (Vec::with_capacity(nx), Vec::with_capacity(nx), Vec::with_capacity(nx));
        run_rows(&mut tmp[t0 * w..t1 * w], w, par, || (Vec::with_capacity(nx + 2 * reach), bufs()), |(held, b), j, row| {
            let (y, s) = (t0 + j, &src[(t0 + j) * w..(t0 + j + 1) * w]);
            held.clear();
            held.extend((x0 as isize - reach as isize..(x1 + reach) as isize).map(|x| s[x.clamp(0, w as isize - 1) as usize]));
            self.row_pass(&mut row[x0..x1], y * w + x0, b, |i| &held[(reach as isize + i) as usize..]);
        });
        let tmp_ref = &*tmp;
        run_rows(&mut out[y0 * w..y1 * w], w, par, bufs, |b, j, row| {
            let y = y0 + j;
            self.row_pass(&mut row[x0..x1], y * w + x0, b, |i| &tmp_ref[(y as isize + i).clamp(0, h as isize - 1) as usize * w + x0..]);
        });
    }
}

fn grain(xm: f32, ym: f32, born: f32, mm: &[f32], seed: u64) -> f32 {
    let (cell, step) = ((born / FILM_MIN).floor(), 0x9e37_79b9_u64);
    let f = born / FILM_MIN - cell;
    let (f, at) = (f * f * (3.0 - 2.0 * f), seed.wrapping_add((cell as i64 as u64).wrapping_mul(step)));
    let sum: f32 = mm.iter().enumerate().map(|(o, &mm)| {
        let s = at.wrapping_add(o as u64 * 0x1_0000);
        crate::lerp(vnoise(xm / mm, ym / mm, s) - 0.5, vnoise(xm / mm, ym / mm, s.wrapping_add(step)) - 0.5, f)
    }).sum();
    sum / (0.214 * (mm.len() as f32 * ((1.0 - f) * (1.0 - f) + f * f)).sqrt())
}

fn domains(xm: f32, ym: f32, lam: f32, seed: u64) -> f32 {
    let field = |s: u64| (vnoise(xm / WARP_SCALE_MM, ym / WARP_SCALE_MM, seed ^ s) - 0.5) / 0.214;
    let (height, xm, ym) = ((1.0 + RIDGE_SPREAD * field(0x4e1d)).max(0.0), xm + WARP_MM * field(0x7a2b), ym + WARP_MM * field(0x7a2c));
    let (fx, fy, ease) = (xm / DOMAIN_MM - 0.5, ym / DOMAIN_MM - 0.5, |t: f32| t * t * (3.0 - 2.0 * t));
    let (i0, j0) = (fx.floor(), fy.floor());
    let (tx, ty) = (ease(ease(fx - i0)), ease(ease(fy - j0)));
    [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)].into_iter().map(|(di, dj, wt)| {
        let (i, j) = (i0 as i64 + di, j0 as i64 + dj);
        let ((sh, ch), phase) = ((PI * crate::rng::hash2(i, j, seed)).sin_cos(), TAU * crate::rng::hash2(i, j, seed ^ 0x9e37_79b9));
        wt * (TAU / lam * ((xm - (i as f32 + 0.5) * DOMAIN_MM) * ch + (ym - (j as f32 + 0.5) * DOMAIN_MM) * sh) + phase).cos()
    }).sum::<f32>() * height
}

fn uneven(hd: &crate::wet::Prop, xm: f32, ym: f32, born: f32) -> crate::wet::Prop {
    let mut p = *hd;
    let medium = if hd[4] >= 1.0 { (hd[4] - 1.0) / 1.5 } else { hd[4] - 1.0 };
    let here = medium + OIL_SPREAD * medium.abs() * grain(xm, ym, born, &PATCH_MM, OIL_SEED);
    let (k, kh) = (1.0 - medium, (1.0 - here).max(0.0));
    if k > 0.0 { p[1] = (hd[1] * (kh / k) * (kh / k)).min(1.0); }
    p[4] = if here >= 0.0 { 1.0 + 1.5 * here } else { (1.0 + here).max(0.1) };
    p[2] = hd[2] * (DRIER_SPREAD * grain(xm, ym, born, &PATCH_MM, DRIER_SEED)).exp();
    p
}

fn binder_share(hd: &crate::wet::Prop) -> f32 {
    let (ov, oil) = (hd[8].clamp(0.05, 0.95), hd[4].max(0.0));
    (ov * oil / (1.0 - ov + ov * oil)).clamp(0.0, 1.0)
}

fn conserve(dw: &mut [f32], moved: &[usize], bound: impl Fn(usize) -> (usize, f32)) {
    let (mut share, mut first) = ((moved.iter().map(|&k| dw[bound(k).0] as f64).sum::<f64>() / moved.len() as f64) as f32, true);
    loop {
        let (mut surplus, mut free) = (0.0f64, 0usize);
        for &k in moved {
            let (p, least) = bound(k);
            if !first && dw[p] <= least { continue; }
            let next = dw[p] - share;
            if next < least { surplus += (least - next) as f64; dw[p] = least; } else { dw[p] = next; }
            if dw[p] > least { free += 1; }
        }
        if surplus <= 0.0 || free == 0 { break; }
        (share, first) = ((surplus / free as f64) as f32, false);
    }
}

/// Trace localized fold trains on the band's coarse grid, returning `(left, dep, near_fold, way)`.
#[allow(clippy::too_many_arguments)]
fn trace_folds(
    cg: Grid, cv: &[f32], cm: &[f32], n0: &[f32], ig: &[f32], sh: &[f32], press_coarse: &[f32], mut slack: Vec<f32>,
) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let (cw, ch, n) = (cg.w, cg.h, cg.w * cg.h);
    let (mut pressed, mut spare, mut tmp, mut gx, mut gy) = (Vec::new(), Vec::new(), Vec::new(), vec![0.0f32; n], vec![0.0f32; n]);
    cg.blur2(press_coarse, 2, &mut spare, &mut pressed);
    cg.gradient(cv, 0.5, &mut gx, &mut gy);
    let mut tensor = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
    for c in 0..n { (tensor[0][c], tensor[1][c], tensor[2][c]) = (gx[c] * gx[c], gy[c] * gy[c], gx[c] * gy[c]); }
    for t in &mut tensor { for _ in 0..2 { cg.blur2(t, 2, &mut spare, &mut tmp); std::mem::swap(t, &mut tmp); } }
    let [txx, tyy, txy] = tensor;
    let tangent = |i: usize| { let (s, c) = (0.5 * (2.0 * txy[i]).atan2(txx[i] - tyy[i])).sin_cos(); (-s, c) };
    let (mut left, mut dep, mut owner, mut near_fold, mut way) = (n0.to_vec(), vec![0.0f32; n], vec![0u32; n], vec![f32::INFINITY; n], vec![0.0f32; n]);
    let (l, half, reach) = (FOLD_REACH * BAND_LAMBDA, 0.5 * FOLD_WIDTH * BAND_LAMBDA, 3.0 * FOLD_REACH * BAND_LAMBDA);
    let cell = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && (x as usize) < cw && (y as usize) < ch).then(|| y as usize * cw + x as usize);
    let crest = |x: f32, y: f32, hx: f32, hy: f32, up: f32| {
        let f = |k: f32| up * cg.bilinear(sh, x - k * hy - 0.5, y + k * hx - 0.5);
        let (a, b, c) = (f(-1.0), f(0.0), f(1.0));
        let d = if a - 2.0 * b + c < 0.0 { (0.5 * (a - c) / (a - 2.0 * b + c)).clamp(-0.5, 0.5) } else { 0.0 };
        (x - d * hy, y + d * hx)
    };
    let open = |j: usize, thresh: f32, owner: &[u32], nf: &[f32], pr: &[f32]| cm[j] != 0.0 && owner[j] == 0 && nf[j] >= 0.5 * BAND_LAMBDA && pr[j] >= thresh;
    let walk = |seen: &mut [u32], owner: &[u32], nf: &[f32], pr: &[f32], id: u32, from: (f32, f32), (t0, t1): (f32, f32), up: f32| {
        let mut path = vec![from];
        if let Some(c) = cell(from.0, from.1) { seen[c] = id; }
        for side in [1.0f32, -1.0] {
            let (mut x, mut y, mut hx, mut hy, mut run) = (from.0, from.1, side * t0, side * t1, Vec::new());
            loop {
                let (x1, y1) = crest(x + hx, y + hy, hx, hy, up);
                let Some(j) = cell(x1, y1) else { break };
                if !open(j, FOLD_RUN, owner, nf, pr) || (seen[j] == id && cell(x, y) != Some(j)) || run.len() > cw + ch { break; }
                (seen[j], x, y) = (id, x1, y1);
                run.push((x, y));
                let (mut t0, mut t1) = tangent(j);
                if t0 * hx + t1 * hy < 0.0 { (t0, t1) = (-t0, -t1); }
                let (nx, ny) = (crate::lerp(hx, t0, FOLD_STEER), crate::lerp(hy, t1, FOLD_STEER));
                let len = nx.hypot(ny);
                if len < 1e-6 { break; }
                (hx, hy) = (nx / len, ny / len);
            }
            if side > 0.0 { path.extend(run); } else { run.reverse(); path.splice(0..0, run); }
        }
        path
    };
    let flank = |path: &[(f32, f32)], side: f32, up: f32, owner: &[u32], nf: &[f32], pr: &[f32]| {
        let (mut found, mut most) = (None, 0.0f32);
        for i in (0..path.len()).step_by(((0.5 * BAND_LAMBDA) as usize).max(1)) {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(path.len() - 1)]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            let Some((tx, ty)) = (if len > 1e-6 { Some((dx / len, dy / len)) } else { cell(path[i].0, path[i].1).map(tangent) }) else { continue };
            let (qx, qy) = crest(path[i].0 - side * BAND_LAMBDA * ty, path[i].1 + side * BAND_LAMBDA * tx, tx, ty, up);
            if let Some(j) = cell(qx, qy) && open(j, 1.0, owner, nf, pr) && (found.is_none() || pr[j] > most) {
                (found, most) = (Some(((qx, qy), (tx, ty))), pr[j]);
            }
        }
        found
    };
    let near_path = |pts: &[(f32, f32)], within: f32, id: u32, mark: &mut [u32], best: &mut [f32], touched: &mut Vec<usize>| {
        if pts.is_empty() { return; }
        let w2 = within * within;
        for seg in 0..pts.len().saturating_sub(1).max(1) {
            let ((ax, ay), (bx, by)) = (pts[seg], pts[(seg + 1).min(pts.len() - 1)]);
            let (dx, dy) = (bx - ax, by - ay);
            let l2 = dx * dx + dy * dy;
            for yy in (ay.min(by) - within).max(0.0) as usize..=((ay.max(by) + within) as usize).min(ch - 1) {
                for xx in (ax.min(bx) - within).max(0.0) as usize..=((ax.max(bx) + within) as usize).min(cw - 1) {
                    let (cx, cy) = (xx as f32 + 0.5, yy as f32 + 0.5);
                    let t = if l2 > 0.0 { (((cx - ax) * dx + (cy - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let (ex, ey) = (cx - ax - t * dx, cy - ay - t * dy);
                    let d2 = ex * ex + ey * ey;
                    if d2 >= w2 { continue; }
                    let i = yy * cw + xx;
                    if mark[i] != id { mark[i] = id; best[i] = d2; touched.push(i); } else if d2 < best[i] { best[i] = d2; }
                }
            }
        }
    };
    let mut heap: std::collections::BinaryHeap<(u32, std::cmp::Reverse<u32>)> = (0..n)
        .filter(|&c| cm[c] > 0.0 && pressed[c] >= 1.0).map(|c| ((pressed[c] * ig[c]).to_bits(), std::cmp::Reverse(c as u32))).collect();
    let (mut mark, mut best, mut mark2, mut best2, mut seen) = (vec![0u32; n], vec![0.0f32; n], vec![0u32; n], vec![0.0f32; n], vec![0u32; n]);
    let (mut touched, mut foot, mut knots, mut fold) = (Vec::new(), Vec::new(), Vec::new(), 0u32);
    while let Some((rank, std::cmp::Reverse(c))) = heap.pop() {
        let c = c as usize;
        if owner[c] != 0 || pressed[c] < 1.0 { continue; }
        let q = pressed[c] * ig[c];
        if q.to_bits() < rank { heap.push((q.to_bits(), std::cmp::Reverse(c as u32))); continue; }
        let (train, up, t, mut members) = (fold + 1, if sh[c] >= 0.0 { 1.0 } else { -1.0 }, tangent(c), Vec::<Vec<(f32, f32)>>::new());
        foot.clear();
        for side in [1.0f32, -1.0] {
            let mut next = if side > 0.0 { Some((crest((c % cw) as f32 + 0.5, (c / cw) as f32 + 0.5, t.0, t.1, up), t)) } else { flank(&members[0], side, up, &owner, &near_fold, &pressed) };
            while let Some((from, heading)) = next {
                fold += 1;
                let path = walk(&mut seen, &owner, &near_fold, &pressed, fold, from, heading, up);
                if !members.is_empty() && (path.len() as f32) < BAND_LAMBDA { break; }
                touched.clear();
                near_path(&path, BAND_LAMBDA, fold, &mut mark2, &mut best2, &mut touched);
                for &i in &touched {
                    let d = best2[i].sqrt();
                    if d < near_fold[i] { (near_fold[i], way[i]) = (d, up); }
                    if d <= half && owner[i] == 0 && cm[i] > 0.0 { owner[i] = fold; foot.push(i); }
                }
                next = flank(&path, side, up, &owner, &near_fold, &pressed);
                members.push(path);
            }
        }
        let stride = ((0.5 * reach) as usize).max(1);
        touched.clear();
        for path in &members {
            knots.clear(); knots.extend(path.iter().step_by(stride).copied());
            if (path.len() - 1) % stride != 0 { knots.push(*path.last().unwrap()); }
            near_path(&knots, reach, train, &mut mark, &mut best, &mut touched);
        }
        let mut released = 0.0f32;
        for &i in &touched {
            let x = best[i].sqrt() / l;
            let off = ((1.0 / (1.0 + x * x) - 0.1) / 0.9).max(0.0);
            let (take, give) = (left[i] * off, slack[i] * off * FOLD_UNLOAD);
            left[i] -= take; slack[i] -= give; released += take + give; pressed[i] *= 1.0 - off;
        }
        if !foot.is_empty() { let each = released / foot.len() as f32; for &i in &foot { dep[i] += each; } }
    }
    (left, dep, near_fold, way)
}

impl Canvas {
    pub fn with_material(mut self, rev: u32) -> Self { self.material = if self.engine >= crate::PIGMENT_MIXER { rev.min(MATERIAL) } else { 0 }; self }
    pub fn material(&self) -> u32 { self.material }
    #[inline] pub(crate) fn skins(&self) -> bool { self.material >= 1 && self.engine >= crate::PIGMENT_MIXER }

    pub(crate) fn skin_bake(&mut self, i: usize, add_um: f32, cure: f32, end: f64) {
        if !self.skins() || add_um <= 0.0 { return; }
        let n = self.f.w * self.f.h;
        if self.skin.top.len() != n { self.skin.top = vec![NONE; n]; self.skin.ticked = (end / TICK_MIN).floor() * TICK_MIN - TICK_MIN; }
        let (hd, pace, drain, mm) = (self.wet.hide[i], Pace::of(self.engine), self.drain, self.px_mm());
        let r = rate(self.wet.clock.px.get(i).map_or(0.0, |p| p.th), lean_of(drain, &hd), hd[2]);
        let born = if cure >= GEL { end - ((cure - GEL) / pace.set_rate(r)) as f64 } else { end + ((GEL - cure) / pace.open_rate(r)) as f64 };
        let here = uneven(&hd, (i % self.f.w + self.f.x0) as f32 * mm, (i / self.f.w + self.f.y0) as f32 * mm, born as f32);
        let one_coat = pace.to_dry(0.0, rate(1.0, lean_of(drain, &here), here[2])).max(1.0);
        let below = self.skin.top[i];
        self.skin.top[i] = self.skin.push(Packet {
            h: add_um, s: 0.0, x: 0.0, n: 0.0, w: 0.0, born: born as f32,
            v0: THROUGH * COAT_UM / one_coat, stiff: here[1], binder: binder_share(&here), slope: 0.0, below,
        });
    }

    pub(crate) fn skin_advance(&mut self, start: f64, end: f64) {
        if !self.skins() || end <= start { return; }
        if self.skin.live == 0 { self.skin.ticked = (end / TICK_MIN).floor() * TICK_MIN; return; }
        self.skin.ticked = (start / TICK_MIN).floor() * TICK_MIN;
        let (mut k, last) = ((start / TICK_MIN).floor() + 1.0, (end / TICK_MIN).floor());
        while k <= last { self.skin_tick(k * TICK_MIN); k += 1.0; }
    }

    fn wrinkle(&mut self, site: &[Site], bx: (usize, usize, usize, usize), pb: (usize, usize, usize, usize), bands: Vec<u8>, draw: bool) {
        let (w, g, bw, bh, fx0, fy0) = (self.f.w, Grid { w: pb.2 - pb.0, h: pb.3 - pb.1 }, bx.2 - bx.0, bx.3 - bx.1, self.f.x0, self.f.y0);
        let (pw, ph, pn, seed, mm, dx_um) = (g.w, g.h, g.w * g.h, 0x5a1d_c0de ^ self.f.full_w as u64, self.px_mm(), self.px_mm() * 1e3);
        let (inv_2dx, sx, padded) = (1.0 / (2.0 * dx_um), bx.0 - pb.0, |k: usize| (bx.1 + k / bw - pb.1) * pw + bx.0 + k % bw - pb.0);
        let soft: Vec<usize> = (0..bw * bh).filter(|&k| site[k].at != NONE).collect();
        let row_of = |y: usize| (y + pb.1).checked_sub(bx.1).filter(|j| *j < bh).map(|j| &site[j * bw..(j + 1) * bw]);
        let place = |k: usize| ((pb.0 + k % pw + fx0) as f32 * mm, (pb.1 + k / pw + fy0) as f32 * mm);

        SCRATCH.with(|cell| {
            let s = &mut *cell.borrow_mut();
            s.reset(pn);
            for y in 0..ph { s.z[y * pw..(y + 1) * pw].copy_from_slice(&self.height[(pb.1 + y) * w + pb.0..(pb.1 + y) * w + pb.2]); }
            for &k in &soft {
                let (p, pk) = (padded(k), self.skin.pool[site[k].at as usize]);
                (s.born[p], s.wf[p], s.skin[p]) = (pk.born, pk.w, 1.0);
                s.z[p] -= pk.w + 0.5 * site[k].plate;
            }
            s.inner.par_chunks_mut(pw).enumerate().for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() { *v = f32::from(u8::from(is_interior(x, y, pw, ph, |u, v| s.skin[v * pw + u] > 0.0))); }
            });
            g.gradient(&s.wf, inv_2dx, &mut s.wx, &mut s.wy);
            let mut took: Vec<(usize, f32, bool, f32)> = Vec::new();

            for &band in &bands {
                let (r, gain) = (band as usize, band_gain(band as usize));
                g.blur2(&s.skin, r, &mut s.tmp, &mut s.mr);
                g.blur2(&s.skin, 2 * r, &mut s.tmp, &mut s.m2r);
                g.blur2(&s.inner, 2 * r, &mut s.tmp, &mut s.mi);
                mul_into(&mut s.zr, &s.skin, &s.z);
                g.bandpass(&s.zr, &s.mr, &s.m2r, r, &mut s.tmp, &mut s.near, &mut s.far);
                g.rms_slope(&s.near, inv_2dx, &s.inner, 2 * r, &mut s.px, &mut s.py, &mut s.dot, &mut s.tmp, &mut s.far, &mut s.rms);
                norm2_masked(&mut s.dot, &s.wx, &s.wy, &s.inner);
                g.blur_norm(&s.dot, &s.mi, 2 * r, &mut s.tmp, &mut s.wrinkled);

                s.need.par_chunks_mut(pw).zip(s.press.par_chunks_mut(pw)).zip(s.held.par_chunks_mut(pw)).zip(s.msq.par_chunks_mut(pw))
                    .enumerate().for_each(|(y, (((need, press), held), msq))| {
                        let Some(row) = row_of(y) else { return };
                        for (i, st) in row.iter().enumerate().filter(|(_, st)| st.at != NONE) {
                            let (x, p, share) = (sx + i, y * pw + sx + i, st.share(band));
                            let ask = if share > 0.0 {
                                let slope = (s.far[p] / gain).powi(2) + s.wrinkled[p].max(0.0);
                                msq[x] += share * slope;
                                let hold = if slope > 0.0 { st.hold.min(st.yielded / slope.sqrt()) } else { st.hold };
                                press[x] = if st.cap > 0.0 && st.bend + hold > 0.0 { st.nf / (st.bend + hold) } else { 0.0 };
                                held[x] = if st.cap > 0.0 { share * 2.0 * st.nf.min(st.bend + hold).max(0.0) / st.c } else { 0.0 };
                                if st.cap > 0.0 { st.ask(slope.sqrt()) } else { 0.0 }
                            } else { (press[x], held[x]) = (0.0, 0.0); st.delta };
                            need[x] = if ask > 0.0 { share * ask } else { ask };
                        }
                    });
                if !draw { continue; }

                let lam_mm = BAND_LAMBDA * r as f32 * mm;
                s.zr.par_iter_mut().enumerate().for_each(|(k, v)| {
                    if s.skin[k] == 0.0 { *v = 0.0; return; }
                    let ((xm, ym), film) = (place(k), seed ^ ((s.born[k] / FILM_MIN).floor() as i64 as u64).wrapping_mul(0x9e37_79b9));
                    *v = s.z[k] + SEED_UM * grain(xm, ym, s.born[k], &[0.5 * lam_mm, lam_mm, 2.0 * lam_mm], seed) + DOMAIN_UM * domains(xm, ym, lam_mm, film);
                });
                g.bandpass(&s.zr, &s.mr, &s.m2r, r, &mut s.tmp, &mut s.near, &mut s.far);

                mul_into(&mut s.zr, &s.inner, &s.wf);
                g.blur2(&s.inner, r, &mut s.tmp, &mut s.rms);
                g.blur_norm(&s.zr, &s.rms, r, &mut s.tmp, &mut s.shape);
                g.blur_norm(&s.zr, &s.mi, 2 * r, &mut s.tmp, &mut s.rms);
                s.shape.par_iter_mut().zip(&s.rms).zip(&s.near).zip(&s.skin).for_each(|(((v, f), n), m)| *v = m * (*v + n - f));

                let reach = 4 * r + 2 + (6.0 * (BAND_LAMBDA * r as f32 * 0.961 / TAU) * (1.0 + 1.0 / r as f32)).ceil() as usize;
                let sb = soft.par_iter().filter(|&&k| site[k].share(band) > 0.0).map(|&k| {
                    let (x, y) = (padded(k) % pw, padded(k) / pw);
                    (x.saturating_sub(reach), y.saturating_sub(reach), (x + reach + 1).min(pw), (y + reach + 1).min(ph))
                }).reduce(|| (pw, ph, 0, 0), |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
                let within = |k: usize| (sb.0..sb.2).contains(&(k % pw)) && (sb.1..sb.3).contains(&(k / pw));

                let (mut lam, mut has, mut sig, mut weight) = (vec![0.0f32; pn], vec![0.0f32; pn], Vec::new(), Vec::new());
                lam.par_chunks_mut(pw).zip(has.par_chunks_mut(pw)).enumerate().for_each(|(y, (lam, has))| {
                    let Some(row) = row_of(y) else { return };
                    for (i, st) in row.iter().enumerate().filter(|(_, st)| st.at != NONE && st.share(band) > 0.0) { (lam[sx + i], has[sx + i]) = (st.lam, 1.0); }
                });
                g.blur2(&lam, 2 * r, &mut s.tmp, &mut sig);
                g.blur2(&has, 2 * r, &mut s.tmp, &mut weight);
                sig.par_iter_mut().zip(&weight).for_each(|(l, n)| *l = BAND_LAMBDA * 0.961 / TAU * if *n > 1e-6 { *l / n } else { r as f32 });
                let (gp1, gp2) = (GaussPlan::new(&sig, 1.0), GaussPlan::new(&sig, 2.0));
                gp1.apply(&s.skin, g, sb, &mut s.px, &mut s.zr);
                gp2.apply(&s.skin, g, sb, &mut s.px, &mut s.wrinkled);

                let (cg, fold) = (Grid { w: (sb.2 - sb.0).div_ceil(r), h: (sb.3 - sb.1).div_ceil(r) }, 2 * r * FOLD);
                let down = |v: &[f32]| -> Vec<f32> {
                    (0..cg.w * cg.h).into_par_iter().map(|c| {
                        let (x0, y0) = (sb.0 + c % cg.w * r, sb.1 + c / cg.w * r);
                        let (x1, y1) = ((x0 + r).min(sb.2), (y0 + r).min(sb.3));
                        (y0..y1).map(|y| v[y * pw + x0..y * pw + x1].iter().sum::<f32>()).sum::<f32>() / ((x1 - x0) * (y1 - y0)) as f32
                    }).collect()
                };

                mul3_into(&mut s.dot, &s.inner, &s.shape, &s.shape);
                g.blur2(&s.inner, r, &mut s.tmp, &mut s.far);
                g.blur_norm(&s.dot, &s.far, r, &mut s.tmp, &mut s.near);
                g.blur2(&s.inner, fold, &mut s.tmp, &mut s.far);
                g.blur_norm(&s.dot, &s.far, fold, &mut s.tmp, &mut s.rho);
                let grows: Vec<f32> = s.near.par_iter().zip(&s.rho).enumerate().map(|(k, (h, around))| {
                    let gv = if *around > 1e-12 { (h / around).powf(0.5 / FLOW_INDEX) } else { 1.0 };
                    if s.skin[k] == 0.0 { return gv; }
                    let (xm, ym) = place(k);
                    gv * (FOLD_SPREAD * grain(xm, ym, s.born[k], &[1.5 * FOLD_LAMBDAS * lam_mm, 0.75 * FOLD_LAMBDAS * lam_mm], FOLD_SEED)).exp()
                }).collect();

                let (cm, mut cv, cb) = (down(&s.skin), down(&s.shape), (0, 0, cg.w, cg.h));
                let cs: Vec<f32> = down(&sig).into_iter().map(|v| v / r as f32).collect();
                let (cg1, cg2) = (GaussPlan::new(&cs, 1.0), GaussPlan::new(&cs, 2.0));
                let (mut ct, mut c1, mut c2, mut cn, mut cf, mut cr, mut cmr) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
                cg1.apply(&cm, cg, cb, &mut ct, &mut c1);
                cg2.apply(&cm, cg, cb, &mut ct, &mut c2);
                cg.blur2(&cm, 2, &mut ct, &mut cmr);
                let mut settle = |cv: &mut Vec<f32>| {
                    cg1.apply(cv, cg, cb, &mut ct, &mut cn);
                    cg2.apply(cv, cg, cb, &mut ct, &mut cf);
                    for (((n, &f), &a), &b) in cn.iter_mut().zip(&cf).zip(&c1).zip(&c2) { *n = diff_norm(*n, a, f, b); }
                    for ((d, &n), &m) in cf.iter_mut().zip(&cn).zip(&cm) { *d = m * n * n; }
                    cg.blur2(&cf, 2, &mut ct, &mut cr);
                    for ((((v, &n), &f), &d), &m) in cv.iter_mut().zip(&cn).zip(&cr).zip(&cmr).zip(&cm) {
                        let f = if d > 1e-6 { f / d } else { 0.0 };
                        *v = if f > 1e-12 { m * (SETTLE_GAIN * n / f.sqrt()).tanh() } else { 0.0 };
                    }
                };
                for _ in 0..SETTLE - FOLD_SETTLE { settle(&mut cv); }

                let mut fold_need = s.need.clone();
                let n0 = down(&s.need.iter().map(|v| v.max(0.0)).collect::<Vec<f32>>());
                let (left, dep, near_fold, way) = trace_folds(cg, &cv, &cm, &n0, &down(&grows), &down(&s.shape), &down(&s.press), down(&s.held));
                let pin = |cv: &mut Vec<f32>| {
                    let h = 0.5 * BAND_LAMBDA;
                    for (((v, &d), &sy), &m) in cv.iter_mut().zip(&near_fold).zip(&way).zip(&cm) {
                        if d >= BAND_LAMBDA { continue; }
                        let (w, c) = (if d <= h { 1.0 } else { 0.5 * (1.0 + (PI * (d - h) / h).cos()) }, (TAU * d / BAND_LAMBDA).cos());
                        *v += w * (m * sy * c.signum() * c.abs().sqrt() - *v);
                    }
                };
                pin(&mut cv);
                for _ in 0..FOLD_SETTLE { settle(&mut cv); pin(&mut cv); }
                fold_need.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                    let j = (y - sb.1) / r;
                    for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                        if s.skin[y * pw + x] == 0.0 { continue; }
                        let c = j * cg.w + (x - sb.0) / r;
                        let (keep, v0) = (if n0[c] > 0.0 { left[c] / n0[c] } else { 1.0 }, if near_fold[c] < BAND_LAMBDA { v.max(0.0) } else { *v });
                        *v = if v0 > 0.0 { v0 * keep } else { v0 } + dep[c];
                    }
                });
                s.shape.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                    let fy = (((y - sb.1) as f32 + 0.5) / r as f32 - 0.5).max(0.0);
                    for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                        *v = s.skin[y * pw + x] * cg.bilinear(&cv, (((x - sb.0) as f32 + 0.5) / r as f32 - 0.5).max(0.0), fy);
                    }
                });

                g.gradient(&s.shape, inv_2dx, &mut s.px, &mut s.py);
                for (a, b, out) in [(&s.px, &s.px, &mut s.near), (&s.py, &s.py, &mut s.far), (&s.px, &s.py, &mut s.rho)] {
                    mul3_into(&mut s.dot, &s.inner, a, b);
                    g.blur2(&s.dot, 4 * r, &mut s.tmp, out);
                }

                let (rb, mut a1, mut a2, mut s1, mut s2) = (BEND * r, Vec::new(), Vec::new(), Vec::new(), Vec::new());
                mul_into(&mut s.dot, &s.skin, &s.z);
                for (src, rad, out) in [(&s.dot, rb, &mut a1), (&s.dot, 2 * rb, &mut a2), (&s.skin, rb, &mut s1), (&s.skin, 2 * rb, &mut s2)] { g.blur2(src, rad, &mut s.tmp, out); }
                let lift: Vec<f32> = (0..pn).into_par_iter().map(|k| diff_norm(a1[k], s1[k], a2[k], s2[k])).collect();
                let (sum, count, wa, wb, wc) = (sb.1..sb.3).into_par_iter().map(|y| {
                    (sb.0..sb.2).map(|x| y * pw + x).filter(|&k| s.skin[k] > 0.0).fold((0.0f64, 0usize, 0.0f64, 0.0f64, 0.0f64), |(su, c, a, b, d), k| {
                        (su + (lift[k] as f64).powi(2), c + 1, a + s.near[k] as f64, b + s.far[k] as f64, d + s.rho[k] as f64)
                    })
                }).reduce(|| (0.0, 0, 0.0, 0.0, 0.0), |x, y| (x.0 + y.0, x.1 + y.1, x.2 + y.2, x.3 + y.3, x.4 + y.4));
                let (spread, th0, settled) = (if count > 0 { (sum / count as f64).sqrt() as f32 } else { 0.0 }, (0.5 * (2.0 * wc).atan2(wa - wb)) as f32, s.shape.clone());
                s.shape.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                    for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                        let k = y * pw + x;
                        let (a, b, c) = (s.near[k], s.far[k], s.rho[k]);
                        let half = (0.25 * (a - b) * (a - b) + c * c).sqrt();
                        let (big, small) = (0.5 * (a + b) + half, 0.5 * (a + b) - half);
                        if s.skin[k] == 0.0 || big <= 0.0 || spread <= 0.0 { continue; }
                        let sin2 = ((big - small.max(0.0)) / (2.0 * big)).clamp(0.0, 0.49);
                        let mut th = 0.5 * (2.0 * c).atan2(a - b);
                        if (th - th0).cos() < 0.0 { th += PI; }
                        let (u, (st, ct)) = ((sin2 / (1.0 - sin2)).sqrt() * rb as f32 * BAND_LAMBDA / TAU * lift[k] / spread, th.sin_cos());
                        *v = s.skin[k] * g.bilinear(&settled, x as f32 + u * ct, y as f32 + u * st);
                    }
                });

                gp1.apply(&s.shape, g, sb, &mut s.px, &mut s.near);
                gp2.apply(&s.shape, g, sb, &mut s.px, &mut s.far);
                s.shape.par_iter_mut().zip(&s.near).zip(&s.far).zip(&s.zr).zip(&s.wrinkled).zip(&s.skin).enumerate()
                    .for_each(|(k, (((((v, &n), &f), &m1), &m2), &sk))| if within(k) { *v = sk * diff_norm(n, m1, f, m2); });
                g.rms_slope(&s.shape, inv_2dx, &s.inner, fold, &mut s.px, &mut s.py, &mut s.dot, &mut s.tmp, &mut s.far, &mut s.wrinkled);
                s.dot.par_iter_mut().zip(&s.px).zip(&s.py).zip(&s.wx).zip(&s.wy).zip(&s.far).zip(&s.inner)
                    .for_each(|((((((d, px), py), wx), wy), f), m)| *d = if *f > 0.0 { m * (px * wx + py * wy) / f } else { 0.0 });
                g.blur_norm(&s.dot, &s.mi, 2 * r, &mut s.tmp, &mut s.rho);

                mul3_into(&mut s.dot, &s.inner, &s.shape, &s.shape);
                g.blur_norm(&s.dot, &s.mi, 2 * r, &mut s.tmp, &mut s.rms);
                s.shape.par_chunks_mut(pw).enumerate().for_each(|(y, shape)| {
                    let Some(row) = row_of(y) else { return };
                    for (i, st) in row.iter().enumerate().filter(|(_, st)| st.at != NONE) {
                        let x = sx + i;
                        shape[x] = shape[x].signum() * (shape[x].abs() - st.gives * s.rms[y * pw + x].max(0.0).sqrt()).max(0.0);
                    }
                });
                g.rms_slope(&s.shape, inv_2dx, &s.inner, fold, &mut s.px, &mut s.py, &mut s.dot, &mut s.tmp, &mut s.rms, &mut s.wrinkled);

                g.blur2(&s.need, 2 * r, &mut s.tmp, &mut s.dot);
                s.m2r.par_iter_mut().zip(&s.dot).zip(&s.skin).for_each(|((m, d), sk)| *m = f32::from(u8::from(*d > 0.0 && *sk > 0.0)));
                g.blur2(&s.m2r, 2 * r, &mut s.tmp, &mut s.mr);
                g.blur2(&fold_need, 2 * r, &mut s.tmp, &mut s.dot);

                let cap = TALL * BAND_LAMBDA * r as f32 * dx_um * FRAC_1_SQRT_2 / PI;
                let drawn: Vec<_> = soft.par_iter().filter_map(|&k| {
                    let (st, p) = (site[k], padded(k));
                    if st.share(band) == 0.0 { return None; }
                    let (delta, asked, relieved) = (s.dot[p], s.need[p], s.need[p] > 0.0 && s.mr[p] > 0.0);
                    if delta <= 0.0 && !relieved { return None; }
                    let r_proj = s.rho[p].max(0.0);
                    let a = if delta > 0.0 && s.far[p] > 0.0 { (r_proj * r_proj + delta).sqrt() - r_proj } else { 0.0 };
                    let gave = if s.far[p] > 0.0 { (s.rms[p] / s.far[p]).min(1.0).powi(2) } else { 0.0 };
                    let (rise, more) = if a != 0.0 { (a * (s.shape[p] / s.far[p]).clamp(-cap, cap), gave * delta) } else { (0.0, 0.0) };
                    Some((k, a, relieved, gave * asked, rise, more))
                }).collect();
                for (k, a, relieved, asked, rise, more) in drawn {
                    let p = padded(k);
                    if a != 0.0 { s.dw[p] += rise; s.msq[p] += more; }
                    took.push((k, a, relieved, asked));
                }
            }
            for &k in &soft { let m = s.msq[padded(k)].sqrt(); self.skin.pool[site[k].at as usize].slope = if m > 0.0 { m } else { FLAT }; }
            if !took.is_empty() {
                let mut moved: Vec<usize> = took.iter().map(|&(k, ..)| k).collect();
                moved.sort_unstable(); moved.dedup();
                conserve(&mut s.dw, &moved, |k| (padded(k), site[k].floor - s.wf[padded(k)]));
                for &(k, _, relieved, asked) in &took {
                    let (st, i, relief) = (site[k], (bx.1 + k / bw) * w + bx.0 + k % bw, if relieved { 0.5 * SKIN_PA / (1.0 - NU * NU) * asked * 1e-6 } else { 0.0 });
                    let mut at = self.skin.top[i];
                    while at != NONE {
                        let p = &mut self.skin.pool[at as usize];
                        p.n = (p.n - relief * if at == st.at { p.s } else { p.h + p.w }).max(0.0);
                        if at == st.at { break; }
                        at = p.below;
                    }
                }
                for &k in &moved {
                    let d = s.dw[padded(k)];
                    if d != 0.0 { self.skin.pool[site[k].at as usize].w += d; self.height[(bx.1 + k / bw) * w + bx.0 + k % bw] += d; }
                }
                self.surf_gen += 1; self.base = None;
            }
        });
    }

    fn skin_box(&self) -> Option<(usize, usize, usize, usize)> {
        self.skin.top.par_chunks(self.f.w).enumerate().filter_map(|(y, row)| {
            Some((row.iter().position(|&t| t != NONE)?, y, row.iter().rposition(|&t| t != NONE)? + 1, y + 1))
        }).reduce_with(|r, s| (r.0.min(s.0), r.1.min(s.1), r.2.max(s.2), r.3.max(s.3)))
    }

    fn skin_tick(&mut self, now: f64) {
        let (w, since) = (self.f.w, self.skin.ticked);
        self.skin.ticked = now;
        let Some(bx) = self.skin_box() else { return };
        let (dx, nyq) = (self.px_mm() * 1e-3, PI / (self.px_mm() * 1e-3));

        let mut above = vec![0.0f32; self.skin.pool.len()];
        for y in bx.1..bx.3 {
            for x in bx.0..bx.2 {
                let (mut at, mut over) = (self.skin.top[y * w + x], 0.0);
                while at != NONE { let p = &self.skin.pool[at as usize]; above[at as usize] = over; over += p.h + p.w; at = p.below; }
            }
        }
        let (dtm, e) = ((now - since).max(0.0) as f32, (-((now - since).max(0.0) as f32) / EXPAND_MIN).exp());
        self.skin.pool.par_iter_mut().zip(&above).for_each(|(p, &above)| {
            let thick = p.h + p.w;
            if p.h <= 0.0 || dtm <= 0.0 { return; }
            let (dt, u0) = ((now as f32 - (since as f32).max(p.born)).max(0.0), above + p.s);
            let u1 = -OXYGEN_UM + (OXYGEN_UM * OXYGEN_UM + 2.0 * OXYGEN_UM * (u0 + u0 * u0 / (2.0 * OXYGEN_UM) + p.v0 * dt)).sqrt();
            let s1 = if p.s < thick { (u1 - above).clamp(p.s, thick) } else { p.s };
            let rate = (s1 - p.s) / dtm;
            p.s = s1;
            let x_int = p.x * EXPAND_MIN * (1.0 - e) + rate * EXPAND_MIN * (dtm - EXPAND_MIN * (1.0 - e));
            p.x = p.x * e + rate * EXPAND_MIN * (1.0 - e);
            p.n += SKIN_PA / (1.0 - NU * NU) * EXPAND * p.binder * (x_int * 1e-6 / EXPAND_MIN);
        });

        let (bw, bh) = (bx.2 - bx.0, bx.3 - bx.1);
        let mut site = vec![Site::default(); bw * bh];
        let (top, pool, engine, mm, x0, y0) = (&self.skin.top, &self.skin.pool, self.engine, self.px_mm(), self.f.x0, self.f.y0);
        site.par_chunks_mut(bw).enumerate().for_each(|(y, row)| {
            for (x, site) in row.iter_mut().enumerate() {
                let (mut at, mut plate, mut force, mut over, mut soft) = (top[(bx.1 + y) * w + bx.0 + x], 0.0f32, 0.0f32, 0.0f32, NONE);
                while at != NONE {
                    let (p, thick) = (&pool[at as usize], pool[at as usize].h + pool[at as usize].w);
                    force += p.n;
                    if p.s >= thick - DRY_UM { plate += thick; over = p.slope; at = p.below; continue; }
                    plate += p.s; soft = at; break;
                }
                if soft == NONE || plate <= 0.0 { continue; }
                let p = &pool[soft as usize];
                let (slope, t, yield_pa) = (if p.slope != 0.0 { p.slope } else { over }, plate * 1e-6, rheology_at(engine, p.stiff).1);
                let (b, c, g, hb, nf) = (SKIN_PA * t * t * t / (12.0 * (1.0 - NU * NU)), SKIN_PA * t / (1.0 - NU * NU), MODULUS_PER_YIELD * yield_pa, (p.h - p.s) * 1e-6, force - SIGMA);
                if nf <= 0.0 || hb <= DRY_UM * 1e-6 || p.h + p.w - p.s <= DRY_UM { continue; }
                let elastic = |q: f32| if q * hb >= DEEP { 2.0 * g / q } else { 12.0 * g / (hb * hb * hb * q * q * q * q) };
                let yielded = |q: f32| FRAC_PI_2 * SQRT_2 * yield_pa / (q * (q * hb).min(1.0));
                let need = |q: f32| b * q * q + if slope > 0.0 { elastic(q).min(yielded(q) / slope) } else { elastic(q) };
                let qh = (g / b).cbrt();
                let mut qc = if qh * hb >= DEEP { qh } else { (24.0 * g / (b * hb * hb * hb)).powf(1.0 / 6.0).min(DEEP / hb) };
                if slope > 0.0 {
                    for q in [(FRAC_PI_4 * FRAC_1_SQRT_2 * yield_pa / (b * slope)).cbrt(), (FRAC_PI_2 * SQRT_2 * yield_pa / (b * hb * slope)).powf(0.25)] {
                        if q > 0.0 && q.is_finite() && need(q) < need(qc) { qc = q; }
                    }
                }
                let stray = (JITTER * grain((bx.0 + x + x0) as f32 * mm, (bx.1 + y + y0) as f32 * mm, p.born, &JITTER_MM, JITTER_SEED)).exp();
                let at = (TAU / (qc.min(nyq) * dx) / BAND_LAMBDA * stray).clamp(FINEST / BAND_LAMBDA, BAND_MAX as f32);
                let i = BANDS.iter().rposition(|&b| b as f32 <= at).unwrap_or(0);
                let (band, next) = (BANDS[i], BANDS[(i + 1).min(BANDS.len() - 1)]);
                let mix = if next > band && at > band as f32 { (at / band as f32).ln() / (next as f32 / band as f32).ln() } else { 0.0 };
                let (q, room) = (TAU / (at * BAND_LAMBDA * dx), (p.h + p.w - p.s) * 1e-6);
                let mut s = Site {
                    at: soft, band, next, mix, lam: at, plate, floor: p.s - p.h + DRY_UM,
                    nf, bend: b * q * q, hold: elastic(q), c, cap: 0.5 * (q * room) * (q * room), yielded: yielded(q), ..Site::default()
                };
                if slope > 0.0 {
                    s.delta = s.ask(slope);
                    let plateau = s.yielded / slope;
                    s.runs = s.delta > 0.0 && plateau < s.hold && 2.0 * plateau * (1.0 - slope / (slope * slope + s.delta).sqrt()) / c >= GROW * GROW;
                    if plateau < s.hold && nf > s.bend { s.gives = (plateau / (nf - s.bend)).min(1.0) * (q * hb).min(1.0) / (q * room).min(1.0); }
                } else if slope == 0.0 { s.measure = (2.0 * (nf - s.bend) / c).min(s.cap) >= GROW * GROW; }
                *site = s;
            }
        });
        let lone: Vec<usize> = (0..bw * bh).into_par_iter()
            .filter(|&k| site[k].at != NONE && !is_interior(k % bw, k / bw, bw, bh, |u, v| site[v * bw + u].at != NONE)).collect();
        for k in lone { site[k] = Site { delta: 0.0, measure: false, runs: false, cap: 0.0, ..site[k] }; }

        let least = if (now / TICK_MIN).round() as u64 % DRAW_ALL == 0 { f32::MIN_POSITIVE } else { GROW * GROW };
        if site.iter().any(|s| s.at != NONE && (s.delta >= least || s.measure || s.runs)) {
            let (pad, h) = (2 * BAND_MAX, self.f.h);
            let pad_box = |b: (usize, usize, usize, usize)| (b.0.saturating_sub(pad), b.1.saturating_sub(pad), (b.2 + pad).min(w), (b.3 + pad).min(h));
            let tile_box = |tx0: usize, ty0: usize, tx1: usize, ty1: usize| (tx0 * TILE, ty0 * TILE, (tx1 * TILE).min(bw), (ty1 * TILE).min(bh));
            let pb = pad_box(bx);
            let (pw, ph, tw, th) = (pb.2 - pb.0, pb.3 - pb.1, bw.div_ceil(TILE), bh.div_ceil(TILE));
            let mut bands: Vec<u8> = site.iter().filter(|s| s.at != NONE).flat_map(|s| [s.band, if s.mix > 0.0 { s.next } else { s.band }]).collect();
            bands.sort_unstable(); bands.dedup();
            let (mut asks, mut hot) = (vec![0u8; tw * th], vec![false; tw * th]);
            for (k, s) in site.iter().enumerate().filter(|(_, s)| s.at != NONE) {
                let ti = k / bw / TILE * tw + k % bw / TILE;
                if s.measure { asks[ti] = 1; }
                if s.delta >= least || s.runs { hot[ti] = true; }
            }
            SCRATCH.with(|cell| {
                let sc = &mut *cell.borrow_mut();
                sc.need.clear(); sc.need.resize(pw * ph, 0.0);
                for (k, s) in site.iter().enumerate().filter(|(_, s)| s.at != NONE) { sc.need[(bx.1 + k / bw - pb.1) * pw + bx.0 + k % bw - pb.0] = s.delta; }
                for (tx0, ty0, tx1, ty1) in patches(&hot, tw, th, (8 * BAND_MAX).div_ceil(TILE)) {
                    let (sx0, sy0, sx1, sy1) = tile_box(tx0, ty0, tx1, ty1);
                    let (x0, y0, sw, sh) = (bx.0 + sx0 - pb.0, bx.1 + sy0 - pb.1, sx1 - sx0, sy1 - sy0);
                    let part: Vec<f32> = (y0..y0 + sh).flat_map(|y| sc.need[y * pw + x0..y * pw + x0 + sw].iter().copied()).collect();
                    for &band in &bands {
                        Grid { w: sw, h: sh }.blur2(&part, 2 * band as usize, &mut sc.tmp, &mut sc.near);
                        for y in 0..sh {
                            for x in 0..sw {
                                let s = &site[(sy0 + y) * bw + sx0 + x];
                                if s.at != NONE && s.share(band) > 0.0 && (sc.near[y * sw + x] >= least || (s.runs && sc.near[y * sw + x] > 0.0)) {
                                    asks[(sy0 + y) / TILE * tw + (sx0 + x) / TILE] = 2;
                                }
                            }
                        }
                    }
                }
            });
            let marks: Vec<bool> = asks.iter().map(|&a| a > 0).collect();
            for (tx0, ty0, tx1, ty1) in patches(&marks, tw, th, (4 * BAND_MAX).div_ceil(TILE)) {
                let (draw, (sx0, sy0, sx1, sy1)) = ((ty0..ty1).any(|ty| asks[ty * tw + tx0..ty * tw + tx1].contains(&2)), tile_box(tx0, ty0, tx1, ty1));
                let sub: Vec<Site> = (sy0..sy1).flat_map(|y| site[y * bw + sx0..y * bw + sx1].iter().copied()).collect();
                let sbx = (bx.0 + sx0, bx.1 + sy0, bx.0 + sx1, bx.1 + sy1);
                let sbands: Vec<u8> = bands.iter().copied().filter(|&band| sub.iter().any(|s| s.at != NONE && s.share(band) > 0.0)).collect();
                self.wrinkle(&sub, sbx, pad_box(sbx), sbands, draw);
            }
        }

        let (top, pool, free, mut chain) = (&mut self.skin.top, &mut self.skin.pool, &mut self.skin.free, Vec::new());
        for y in bx.1..bx.3 {
            for t in &mut top[y * w + bx.0..y * w + bx.2] {
                chain.clear();
                let mut at = *t;
                while at != NONE { chain.push(at); at = pool[at as usize].below; }
                while let Some(&bottom) = chain.last() {
                    if pool[bottom as usize].s < pool[bottom as usize].h + pool[bottom as usize].w - DRY_UM { break; }
                    chain.pop(); pool[bottom as usize].h = 0.0; free.push(bottom); self.skin.live -= 1;
                    match chain.last() { Some(&upper) => pool[upper as usize].below = NONE, None => *t = NONE }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wet::Paint;

    #[test]
    fn skin_wrinkles_conserve_split_and_checkpoint() {
        let mut c = Canvas::new(48, 1.0, [0.8; 3]).with_engine(9).with_size_mm(12.0).with_material(1);
        for (i, h) in c.height.iter_mut().enumerate() { *h += 3.0 * ((i % 48 % 6) as f32 / 6.0 * TAU).sin(); }
        let p = Paint::new([0.9; 3], 0.9, 0.1).with_drying(2.0);
        for y in 6..42 { for x in 6..42 { let i = y * 48 + x; (c.wet.vol[i], c.wet.lat[i], c.wet.hide[i], c.wet.cover[i]) = (40.0, p.latent(), p.prop(), 1.0); } }
        c.wet.dirty = Some((6, 6, 42, 42));
        c.dry();
        let (mut one, mut odd) = (c.clone(), c.clone());
        one.wait(4.0 * 24.0 * 60.0);
        for _ in 0..(4 * 24 * 60 / 37) { odd.wait(37.0); }
        odd.wait((4 * 24 * 60 % 37) as f32);
        assert_eq!(one.height, odd.height);
        let mut bytes = Vec::new();
        one.write_state(&mut bytes, "").unwrap();
        assert_eq!(&bytes[..8], b"PAINTC22");
        let (mut restored, _) = Canvas::read_state(&mut &bytes[..]).unwrap();
        assert_eq!(restored.height, one.height);
        one.wait(2.0 * 24.0 * 60.0);
        restored.wait(2.0 * 24.0 * 60.0);
        assert_eq!(restored.height, one.height);
    }
}
