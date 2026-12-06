//! Top-down oil curing and skin wrinkling (engine 9 material revision 1).

use crate::canvas::Canvas;
use crate::drying::{GEL, Pace, lean_of, rate};
use crate::surface::{COAT_UM, SIGMA, box_blur_into, rheology_at, vnoise};
use rayon::prelude::*;

pub const MATERIAL: u32 = 1;
pub const OXYGEN_UM: f32 = 80.0;
pub const THROUGH: f32 = 0.6;
pub const SKIN_PA: f32 = 5.0e6;
const NU: f32 = 0.4;
pub const EXPAND: f32 = 0.025;
const EXPAND_MIN: f32 = 2.0 * 24.0 * 60.0;
pub const MODULUS_PER_YIELD: f32 = 20.0;
pub const TICK_MIN: f64 = 360.0;
const DRY_UM: f32 = 0.05;
const DEEP: f32 = 1.817;
const BAND_LAMBDA: f32 = 5.3;
const BAND_MAX: usize = 16;
const BANDS: [u8; 8] = [1, 2, 3, 4, 6, 8, 12, 16];
const GROW: f32 = 0.1;
const DRAW_ALL: u64 = 2;
const SEED_UM: f32 = 1.0;
const DOMAIN_UM: f32 = 40.0;
const DOMAIN_MM: f32 = 12.0;
const WARP_MM: f32 = 1.2;
const WARP_SCALE_MM: f32 = 5.0;
const RIDGE_SPREAD: f32 = 0.5;
const JITTER: f32 = 0.4;
const JITTER_MM: [f32; 3] = [8.0, 4.0, 2.0];
const FINEST: f32 = 4.0;
const FOLD_SPREAD: f32 = 1.2;
const FOLD_LAMBDAS: f32 = 12.0;
const FOLD_REACH: f32 = 2.5;
const FOLD_RUN: f32 = 0.5;
const FOLD_STEER: f32 = 0.5;
const FOLD_UNLOAD: f32 = 0.25;
const FOLD_SETTLE: usize = 8;
const FOLD_WIDTH: f32 = 0.6;
const TALL: f32 = 3.5;
const JITTER_SEED: u64 = 0x7a11_5eed;
const FOLD_SEED: u64 = 0xf01d_5eed;
const SETTLE: usize = 24;
const SETTLE_GAIN: f32 = 4.0;
const FLOW_INDEX: f32 = 0.5;
const FOLD: usize = 4;
const BEND: usize = 3;
pub const OIL_SPREAD: f32 = 0.3;
pub const DRIER_SPREAD: f32 = 0.5;
const PATCH_MM: [f32; 6] = [16.0, 8.0, 4.0, 2.0, 1.0, 0.5];
const FILM_MIN: f32 = 24.0 * 60.0;
const OIL_SEED: u64 = 0x0011_5eed;
const DRIER_SEED: u64 = 0xd41e_5eed;
const NONE: u32 = u32::MAX;
const TILE: usize = 32;
const FLAT: f32 = -1.0;
const PAR_MIN: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Packet {
    pub h: f32,
    pub s: f32,
    pub x: f32,
    pub n: f32,
    pub w: f32,
    pub born: f32,
    pub v0: f32,
    pub stiff: f32,
    pub binder: f32,
    pub slope: f32,
    pub below: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Film {
    pub top: Vec<u32>,
    pub pool: Vec<Packet>,
    free: Vec<u32>,
    pub live: usize,
    pub ticked: f64,
}

impl Film {
    fn push(&mut self, p: Packet) -> u32 {
        self.live += 1;
        match self.free.pop() {
            Some(i) => { self.pool[i as usize] = p; i }
            None => { self.pool.push(p); (self.pool.len() - 1) as u32 }
        }
    }

    pub(crate) fn column(&self, i: usize) -> impl Iterator<Item = &Packet> {
        let mut at = self.top.get(i).copied().unwrap_or(NONE);
        std::iter::from_fn(move || {
            if at == NONE { return None; }
            let p = &self.pool[at as usize];
            at = p.below;
            Some(p)
        })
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
    at: u32,
    delta: f32,
    band: u8,
    next: u8,
    mix: f32,
    lam: f32,
    plate: f32,
    floor: f32,
    measure: bool,
    runs: bool,
    nf: f32,
    bend: f32,
    hold: f32,
    c: f32,
    cap: f32,
    yielded: f32,
    gives: f32,
}

impl Site {
    fn share(&self, band: u8) -> f32 {
        if band == self.band { 1.0 - self.mix } else if band == self.next { self.mix } else { 0.0 }
    }

    fn ask(&self, slope: f32) -> f32 {
        let hold = if slope > 0.0 { self.hold.min(self.yielded / slope) } else { self.hold };
        (2.0 * (self.nf - self.bend - hold) / self.c).min(self.cap)
    }
}

fn one_coat_minutes(engine: u32, drain: bool, hd: &crate::wet::Prop) -> f32 {
    Pace::of(engine).to_dry(0.0, rate(1.0, lean_of(drain, hd), hd[2])).max(1.0)
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<Vec<f32>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Borrow `n` cleared buffers from the thread-local pool without dropping extras.
fn take(n: usize) -> Vec<Vec<f32>> {
    SCRATCH.with(|cell| {
        let mut pool = cell.borrow_mut();
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let mut v = pool.pop().unwrap_or_default();
            v.clear();
            out.push(v);
        }
        out
    })
}

fn give(bufs: Vec<Vec<f32>>) {
    SCRATCH.with(|cell| cell.borrow_mut().extend(bufs));
}

#[inline]
fn bilinear(grid: &[f32], w: usize, h: usize, fx: f32, fy: f32) -> f32 {
    let (fx, fy) = (fx.clamp(0.0, (w - 1) as f32), fy.clamp(0.0, (h - 1) as f32));
    let (i, j, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
    let (i1, j1) = ((i + 1).min(w - 1), (j + 1).min(h - 1));
    let top = grid[j * w + i] + (grid[j * w + i1] - grid[j * w + i]) * tx;
    let bot = grid[j1 * w + i] + (grid[j1 * w + i1] - grid[j1 * w + i]) * tx;
    top + (bot - top) * ty
}

#[inline]
fn blur2_into(v: &[f32], w: usize, h: usize, r: usize, tmp: &mut Vec<f32>, out: &mut Vec<f32>) {
    box_blur_into(v, w, h, r, tmp);
    box_blur_into(tmp, w, h, r, out);
}

#[inline]
fn div_safe(num: &mut [f32], den: &[f32]) {
    if num.len() >= PAR_MIN {
        num.par_iter_mut().zip(den).for_each(|(n, &d)| *n = if d > 1e-6 { *n / d } else { 0.0 });
    } else {
        for (n, &d) in num.iter_mut().zip(den) { *n = if d > 1e-6 { *n / d } else { 0.0 }; }
    }
}

fn band_gain(r: usize) -> f32 {
    let lambda = BAND_LAMBDA * r as f32;
    let twice = |width: usize| {
        let g = (std::f32::consts::PI * width as f32 / lambda).sin() / (width as f32 * (std::f32::consts::PI / lambda).sin());
        g * g
    };
    (twice(2 * r + 1) - twice(4 * r + 1)).max(0.05)
}

fn patches(marks: &[bool], tw: usize, th: usize, m: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut boxes: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut seen = vec![false; tw * th];
    for i in 0..tw * th {
        if !marks[i] || seen[i] { continue; }
        let (mut b, mut todo) = ((tw, th, 0, 0), vec![i]);
        seen[i] = true;
        while let Some(j) = todo.pop() {
            let (x, y) = (j % tw, j / tw);
            b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
            for v in y.saturating_sub(2 * m)..(y + 2 * m + 1).min(th) {
                for u in x.saturating_sub(2 * m)..(x + 2 * m + 1).min(tw) {
                    if marks[v * tw + u] && !seen[v * tw + u] {
                        seen[v * tw + u] = true;
                        todo.push(v * tw + u);
                    }
                }
            }
        }
        boxes.push((b.0.saturating_sub(m), b.1.saturating_sub(m), (b.2 + m).min(tw), (b.3 + m).min(th)));
    }
    while let Some((a, b)) = (0..boxes.len()).flat_map(|a| (a + 1..boxes.len()).map(move |b| (a, b))).find(|&(a, b)| {
        let (p, q) = (boxes[a], boxes[b]);
        p.0 < q.2 && q.0 < p.2 && p.1 < q.3 && q.1 < p.3
    }) {
        let q = boxes.swap_remove(b);
        let p = &mut boxes[a];
        *p = (p.0.min(q.0), p.1.min(q.1), p.2.max(q.2), p.3.max(q.3));
    }
    boxes.sort_unstable_by_key(|b| (b.1, b.0));
    boxes
}

/// Precomputed per-pixel Gaussian step ratios so multi-pass `settle` skips `exp()` and per-row heap allocs.
struct GaussPlan {
    k: isize,
    taps: isize,
    reach: usize,
    step: Vec<f32>,
    aa: Vec<f32>,
}

impl GaussPlan {
    fn new(sigma: &[f32], scale: f32) -> Self {
        let (least, most) = sigma.iter().fold((f32::MAX, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
        let k = ((scale * least / 1.5).floor() as isize).max(1);
        let taps = (3.0 * scale * most / k as f32).ceil() as isize;
        let reach = (taps * k) as usize;
        let mut step = vec![0.0f32; sigma.len()];
        let mut aa = vec![0.0f32; sigma.len()];
        let fill = |s: f32| {
            let sig = scale * s / k as f32;
            let st = (-0.5 / (sig * sig)).exp();
            (st, st * st)
        };
        if sigma.len() >= PAR_MIN {
            step.par_iter_mut().zip(&mut aa).zip(sigma).for_each(|((st, a), &s)| (*st, *a) = fill(s));
        } else {
            for ((st, a), &s) in step.iter_mut().zip(&mut aa).zip(sigma) { (*st, *a) = fill(s); }
        }
        Self { k, taps, reach, step, aa }
    }

    fn apply(&self, src: &[f32], w: usize, h: usize, bx: (usize, usize, usize, usize), tmp: &mut Vec<f32>, out: &mut Vec<f32>) {
        let (x0, y0, x1, y1) = bx;
        let nx = x1 - x0;
        let (k, taps, reach) = (self.k, self.taps, self.reach);
        tmp.resize(w * h, 0.0);
        out.resize(w * h, 0.0);
        let (t0, t1) = (y0.saturating_sub(reach), (y1 + reach).min(h));
        #[allow(clippy::too_many_arguments)]
        fn run_row<'a>(o: &mut [f32], st0: &[f32], aa: &[f32], k: isize, taps: isize, norm: &mut Vec<f32>, wt: &mut Vec<f32>, st: &mut Vec<f32>, tap: impl Fn(isize) -> &'a [f32]) {
            let nx = o.len();
            norm.clear(); norm.resize(nx, 1.0);
            wt.clear(); wt.resize(nx, 1.0);
            st.clear(); st.extend_from_slice(st0);
            o.copy_from_slice(&tap(0)[..nx]);
            for j in 1..=taps {
                let (p, m) = (&tap(j * k)[..nx], &tap(-j * k)[..nx]);
                for i in 0..nx {
                    wt[i] *= st[i];
                    st[i] *= aa[i];
                    o[i] += wt[i] * (p[i] + m[i]);
                    norm[i] += 2.0 * wt[i];
                }
            }
            for i in 0..nx { o[i] /= norm[i]; }
        }
        let horiz_row = |y: usize, row: &mut [f32], held: &mut Vec<f32>, norm: &mut Vec<f32>, wt: &mut Vec<f32>, st: &mut Vec<f32>| {
            let s = &src[y * w..(y + 1) * w];
            held.clear();
            held.extend((x0 as isize - reach as isize..(x1 + reach) as isize).map(|x| s[x.clamp(0, w as isize - 1) as usize]));
            let off = y * w + x0;
            run_row(&mut row[x0..x1], &self.step[off..off + nx], &self.aa[off..off + nx], k, taps, norm, wt, st, |i| &held[(reach as isize + i) as usize..]);
        };
        let par = nx * (y1 - y0) >= PAR_MIN;
        if par {
            tmp[t0 * w..t1 * w].par_chunks_mut(w).enumerate().for_each_init(
                || (Vec::with_capacity(nx + 2 * reach), Vec::with_capacity(nx), Vec::with_capacity(nx), Vec::with_capacity(nx)),
                |(held, norm, wt, st), (j, row)| horiz_row(t0 + j, row, held, norm, wt, st),
            );
        } else {
            let (mut held, mut norm, mut wt, mut st) = (Vec::with_capacity(nx + 2 * reach), Vec::with_capacity(nx), Vec::with_capacity(nx), Vec::with_capacity(nx));
            for (j, row) in tmp[t0 * w..t1 * w].chunks_mut(w).enumerate() {
                horiz_row(t0 + j, row, &mut held, &mut norm, &mut wt, &mut st);
            }
        }
        let tmp_ref = &*tmp;
        let vert_row = |y: usize, row: &mut [f32], norm: &mut Vec<f32>, wt: &mut Vec<f32>, st: &mut Vec<f32>| {
            let off = y * w + x0;
            run_row(&mut row[x0..x1], &self.step[off..off + nx], &self.aa[off..off + nx], k, taps, norm, wt, st, |i| &tmp_ref[(y as isize + i).clamp(0, h as isize - 1) as usize * w + x0..]);
        };
        if par {
            out[y0 * w..y1 * w].par_chunks_mut(w).enumerate().for_each_init(
                || (Vec::with_capacity(nx), Vec::with_capacity(nx), Vec::with_capacity(nx)),
                |(norm, wt, st), (j, row)| vert_row(y0 + j, row, norm, wt, st),
            );
        } else {
            let (mut norm, mut wt, mut st) = (Vec::with_capacity(nx), Vec::with_capacity(nx), Vec::with_capacity(nx));
            for (j, row) in out[y0 * w..y1 * w].chunks_mut(w).enumerate() {
                vert_row(y0 + j, row, &mut norm, &mut wt, &mut st);
            }
        }
    }
}

fn grain(xm: f32, ym: f32, born: f32, mm: &[f32], seed: u64) -> f32 {
    let t = born / FILM_MIN;
    let cell = t.floor();
    let f = t - cell;
    let f = f * f * (3.0 - 2.0 * f);
    let step = 0x9e37_79b9_u64;
    let at = seed.wrapping_add((cell as i64 as u64).wrapping_mul(step));
    let mut sum = 0.0f32;
    for (o, &mm) in mm.iter().enumerate() {
        let s = at.wrapping_add(o as u64 * 0x1_0000);
        let now = vnoise(xm / mm, ym / mm, s) - 0.5;
        let next = vnoise(xm / mm, ym / mm, s.wrapping_add(step)) - 0.5;
        sum += now + (next - now) * f;
    }
    sum / (0.214 * (mm.len() as f32 * ((1.0 - f) * (1.0 - f) + f * f)).sqrt())
}

fn domains(xm: f32, ym: f32, lam: f32, seed: u64) -> f32 {
    let field = |s: u64| (vnoise(xm / WARP_SCALE_MM, ym / WARP_SCALE_MM, seed ^ s) - 0.5) / 0.214;
    let height = (1.0 + RIDGE_SPREAD * field(0x4e1d)).max(0.0);
    let (xm, ym) = (xm + WARP_MM * field(0x7a2b), ym + WARP_MM * field(0x7a2c));
    let (fx, fy) = (xm / DOMAIN_MM - 0.5, ym / DOMAIN_MM - 0.5);
    let (i0, j0) = (fx.floor(), fy.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(ease(fx - i0)), ease(ease(fy - j0)));
    let mut sum = 0.0f32;
    for (di, dj, wt) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
        let (i, j) = (i0 as i64 + di, j0 as i64 + dj);
        let (sh, ch) = (std::f32::consts::PI * crate::rng::hash2(i, j, seed)).sin_cos();
        let phase = std::f32::consts::TAU * crate::rng::hash2(i, j, seed ^ 0x9e37_79b9);
        let (cx, cy) = ((i as f32 + 0.5) * DOMAIN_MM, (j as f32 + 0.5) * DOMAIN_MM);
        sum += wt * (std::f32::consts::TAU / lam * ((xm - cx) * ch + (ym - cy) * sh) + phase).cos();
    }
    sum * height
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
    let mean = (moved.iter().map(|&k| dw[bound(k).0] as f64).sum::<f64>() / moved.len() as f64) as f32;
    let (mut surplus, mut free) = (0.0f64, 0usize);
    for &k in moved {
        let (p, least) = bound(k);
        dw[p] -= mean;
        if dw[p] < least { surplus += (least - dw[p]) as f64; dw[p] = least; }
        if dw[p] > least { free += 1; }
    }
    while surplus > 0.0 && free > 0 {
        let share = (surplus / free as f64) as f32;
        (surplus, free) = (0.0, 0);
        for &k in moved {
            let (p, least) = bound(k);
            if dw[p] > least {
                let next = dw[p] - share;
                if next < least { surplus += (least - next) as f64; dw[p] = least; } else { dw[p] = next; }
                if dw[p] > least { free += 1; }
            }
        }
    }
}

/// Trace localized fold trains on the band's coarse grid, returning `(left, dep, near_fold, way)`.
#[allow(clippy::too_many_arguments)]
fn trace_folds(
    cw: usize, ch: usize, cv: &[f32], cm: &[f32], n0: &[f32],
    ig: &[f32], sh: &[f32], press_coarse: &[f32], slack_in: Vec<f32>,
) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = cw * ch;
    let (mut pressed, mut spare) = (Vec::new(), Vec::new());
    blur2_into(press_coarse, cw, ch, 2, &mut spare, &mut pressed);
    let grad = |c: usize| {
        let (x, y) = (c % cw, c / cw);
        (0.5 * (cv[y * cw + (x + 1).min(cw - 1)] - cv[y * cw + x.saturating_sub(1)]),
         0.5 * (cv[(y + 1).min(ch - 1) * cw + x] - cv[y.saturating_sub(1) * cw + x]))
    };
    let mut tensor = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
    for c in 0..n {
        let (gx, gy) = grad(c);
        (tensor[0][c], tensor[1][c], tensor[2][c]) = (gx * gx, gy * gy, gx * gy);
    }
    let mut tmp = Vec::new();
    for t in &mut tensor {
        for _ in 0..2 {
            blur2_into(t, cw, ch, 2, &mut spare, &mut tmp);
            std::mem::swap(t, &mut tmp);
        }
    }
    let [txx, tyy, txy] = tensor;
    let tangent = |i: usize| {
        let (s, c) = (0.5 * (2.0 * txy[i]).atan2(txx[i] - tyy[i])).sin_cos();
        (-s, c)
    };
    let (mut left, mut slack) = (n0.to_vec(), slack_in);
    let (mut dep, mut owner) = (vec![0.0f32; n], vec![0u32; n]);
    let (mut near_fold, mut way) = (vec![f32::INFINITY; n], vec![0.0f32; n]);
    let l = FOLD_REACH * BAND_LAMBDA;
    let (reach, half) = (3.0 * l, 0.5 * FOLD_WIDTH * BAND_LAMBDA);
    let relief = |d: f32| { let x = d / l; ((1.0 / (1.0 + x * x) - 0.1) / 0.9).max(0.0) };
    let cell = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && (x as usize) < cw && (y as usize) < ch).then(|| y as usize * cw + x as usize);
    let crest = |x: f32, y: f32, hx: f32, hy: f32, up: f32| {
        let f = |k: f32| up * bilinear(sh, cw, ch, x - k * hy - 0.5, y + k * hx - 0.5);
        let (a, b, c) = (f(-1.0), f(0.0), f(1.0));
        let den = a - 2.0 * b + c;
        let d = if den < 0.0 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        (x - d * hy, y + d * hx)
    };
    let walk = |seen: &mut [u32], owner: &[u32], near_fold: &[f32], pressed: &[f32], id: u32, from: (f32, f32), (t0, t1): (f32, f32), up: f32| {
        let mut path = vec![from];
        if let Some(c) = cell(from.0, from.1) { seen[c] = id; }
        for side in [1.0f32, -1.0] {
            let (mut x, mut y, mut hx, mut hy) = (from.0, from.1, side * t0, side * t1);
            let mut run = Vec::new();
            loop {
                let (x1, y1) = crest(x + hx, y + hy, hx, hy, up);
                let Some(j) = cell(x1, y1) else { break };
                if cm[j] == 0.0 || pressed[j] < FOLD_RUN || owner[j] != 0 || near_fold[j] < 0.5 * BAND_LAMBDA || (seen[j] == id && cell(x, y) != Some(j)) || run.len() > cw + ch { break; }
                seen[j] = id;
                (x, y) = (x1, y1);
                run.push((x, y));
                let (mut t0, mut t1) = tangent(j);
                if t0 * hx + t1 * hy < 0.0 { (t0, t1) = (-t0, -t1); }
                let (nx, ny) = (hx + FOLD_STEER * (t0 - hx), hy + FOLD_STEER * (t1 - hy));
                let len = nx.hypot(ny);
                if len < 1e-6 { break; }
                (hx, hy) = (nx / len, ny / len);
            }
            if side > 0.0 { path.extend(run); } else { run.reverse(); path.splice(0..0, run); }
        }
        path
    };
    let flank = |path: &[(f32, f32)], side: f32, up: f32, owner: &[u32], near_fold: &[f32], pressed: &[f32]| {
        let (mut found, mut most) = (None, 0.0f32);
        for i in (0..path.len()).step_by(((0.5 * BAND_LAMBDA) as usize).max(1)) {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(path.len() - 1)]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            let Some((tx, ty)) = (if len > 1e-6 { Some((dx / len, dy / len)) } else { cell(path[i].0, path[i].1).map(tangent) }) else { continue };
            let (qx, qy) = crest(path[i].0 - side * BAND_LAMBDA * ty, path[i].1 + side * BAND_LAMBDA * tx, tx, ty, up);
            let Some(j) = cell(qx, qy) else { continue };
            if cm[j] == 0.0 || owner[j] != 0 || near_fold[j] < 0.5 * BAND_LAMBDA || pressed[j] < 1.0 { continue; }
            if found.is_none() || pressed[j] > most { (found, most) = (Some(((qx, qy), (tx, ty))), pressed[j]); }
        }
        found
    };
    let near_path = |pts: &[(f32, f32)], within: f32, id: u32, mark: &mut [u32], best: &mut [f32], touched: &mut Vec<usize>| {
        let w2 = within * within;
        let visit = |(ax, ay): (f32, f32), (bx, by): (f32, f32), mark: &mut [u32], best: &mut [f32], touched: &mut Vec<usize>| {
            let (dx, dy) = (bx - ax, by - ay);
            let l2 = dx * dx + dy * dy;
            let (x0, x1) = ((ax.min(bx) - within).max(0.0) as usize, ((ax.max(bx) + within) as usize).min(cw - 1));
            let (y0, y1) = ((ay.min(by) - within).max(0.0) as usize, ((ay.max(by) + within) as usize).min(ch - 1));
            for yy in y0..=y1 {
                for xx in x0..=x1 {
                    let (cx, cy) = (xx as f32 + 0.5, yy as f32 + 0.5);
                    let t = if l2 > 0.0 { (((cx - ax) * dx + (cy - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let (ex, ey) = (cx - ax - t * dx, cy - ay - t * dy);
                    let d2 = ex * ex + ey * ey;
                    if d2 >= w2 { continue; }
                    let i = yy * cw + xx;
                    if mark[i] != id { mark[i] = id; best[i] = d2; touched.push(i); }
                    else if d2 < best[i] { best[i] = d2; }
                }
            }
        };
        if pts.len() == 1 { visit(pts[0], pts[0], mark, best, touched); }
        else { for seg in pts.windows(2) { visit(seg[0], seg[1], mark, best, touched); } }
    };
    let mut heap: std::collections::BinaryHeap<(u32, std::cmp::Reverse<u32>)> = (0..n)
        .filter(|&c| cm[c] > 0.0 && pressed[c] >= 1.0)
        .map(|c| ((pressed[c] * ig[c]).to_bits(), std::cmp::Reverse(c as u32)))
        .collect();
    let (mut mark, mut best, mut mark2, mut best2, mut seen) = (vec![0u32; n], vec![0.0f32; n], vec![0u32; n], vec![0.0f32; n], vec![0u32; n]);
    let (mut touched, mut foot, mut knots) = (Vec::new(), Vec::new(), Vec::new());
    let mut fold = 0u32;
    while let Some((rank, std::cmp::Reverse(c))) = heap.pop() {
        let c = c as usize;
        if owner[c] != 0 || pressed[c] < 1.0 { continue; }
        let q = pressed[c] * ig[c];
        if q.to_bits() < rank { heap.push((q.to_bits(), std::cmp::Reverse(c as u32))); continue; }
        let (train, up, t) = (fold + 1, if sh[c] >= 0.0 { 1.0 } else { -1.0 }, tangent(c));
        let mut members: Vec<Vec<(f32, f32)>> = Vec::new();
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
                    if d < near_fold[i] { near_fold[i] = d; way[i] = up; }
                    if d <= half && owner[i] == 0 && cm[i] > 0.0 { owner[i] = fold; foot.push(i); }
                }
                next = flank(&path, side, up, &owner, &near_fold, &pressed);
                members.push(path);
            }
        }
        let stride = ((0.5 * reach) as usize).max(1);
        touched.clear();
        for path in &members {
            knots.clear();
            knots.extend(path.iter().step_by(stride).copied());
            if (path.len() - 1) % stride != 0 { knots.push(*path.last().unwrap()); }
            near_path(&knots, reach, train, &mut mark, &mut best, &mut touched);
        }
        let mut released = 0.0f32;
        for &i in &touched {
            let off = relief(best[i].sqrt());
            let (take, give) = (left[i] * off, slack[i] * off * FOLD_UNLOAD);
            left[i] -= take;
            slack[i] -= give;
            released += take + give;
            pressed[i] *= 1.0 - off;
        }
        if !foot.is_empty() {
            let each = released / foot.len() as f32;
            for &i in &foot { dep[i] += each; }
        }
    }
    (left, dep, near_fold, way)
}

impl Canvas {
    pub fn with_material(mut self, rev: u32) -> Self {
        self.material = if self.engine >= crate::PIGMENT_MIXER { rev.min(MATERIAL) } else { 0 };
        self
    }

    pub fn material(&self) -> u32 {
        self.material
    }

    #[inline]
    pub(crate) fn skins(&self) -> bool {
        self.material >= 1 && self.engine >= crate::PIGMENT_MIXER
    }

    pub(crate) fn skin_bake(&mut self, i: usize, add_um: f32, cure: f32, end: f64) {
        if !self.skins() || add_um <= 0.0 { return; }
        let n = self.f.w * self.f.h;
        if self.skin.top.len() != n {
            self.skin.top = vec![NONE; n];
            self.skin.ticked = (end / TICK_MIN).floor() * TICK_MIN - TICK_MIN;
        }
        let hd = self.wet.hide[i];
        let (pace, drain) = (Pace::of(self.engine), self.drain);
        let r = rate(self.wet.clock.px.get(i).map_or(0.0, |p| p.th), lean_of(drain, &hd), hd[2]);
        let born = if cure >= GEL { end - ((cure - GEL) / pace.set_rate(r)) as f64 } else { end + ((GEL - cure) / pace.open_rate(r)) as f64 };
        let mm = self.px_mm();
        let here = uneven(&hd, (i % self.f.w + self.f.x0) as f32 * mm, (i / self.f.w + self.f.y0) as f32 * mm, born as f32);
        let v0 = THROUGH * COAT_UM / one_coat_minutes(self.engine, drain, &here);
        let below = self.skin.top[i];
        let at = self.skin.push(Packet { h: add_um, s: 0.0, x: 0.0, n: 0.0, w: 0.0, born: born as f32, v0, stiff: here[1], binder: binder_share(&here), slope: 0.0, below });
        self.skin.top[i] = at;
    }

    pub(crate) fn skin_advance(&mut self, start: f64, end: f64) {
        if !self.skins() || end <= start { return; }
        if self.skin.live == 0 {
            self.skin.ticked = (end / TICK_MIN).floor() * TICK_MIN;
            return;
        }
        self.skin.ticked = (start / TICK_MIN).floor() * TICK_MIN;
        let (mut k, last) = ((start / TICK_MIN).floor() + 1.0, (end / TICK_MIN).floor());
        while k <= last {
            self.skin_tick(k * TICK_MIN);
            k += 1.0;
        }
    }

    fn wrinkle(&mut self, site: &[Site], bx: (usize, usize, usize, usize), pb: (usize, usize, usize, usize), bands: Vec<u8>, draw: bool) {
        let (w, pw, ph, bw, bh) = (self.f.w, pb.2 - pb.0, pb.3 - pb.1, bx.2 - bx.0, bx.3 - bx.1);
        let (seed, mm, dx_um) = (0x5a1d_c0de ^ self.f.full_w as u64, self.px_mm(), self.px_mm() * 1e3);
        let soft: Vec<usize> = (0..bw * bh).filter(|&k| site[k].at != NONE).collect();
        let padded = |k: usize| (bx.1 + k / bw - pb.1) * pw + bx.0 + k % bw - pb.0;
        let sx = bx.0 - pb.0;
        let row_of = |y: usize| (y + pb.1).checked_sub(bx.1).filter(|j| *j < bh).map(|j| &site[j * bw..(j + 1) * bw]);

        let mut scratch = take(26);
        let mut bufs = scratch.drain(..);
        let mut buf = |n: usize| { let mut b = bufs.next().unwrap(); b.resize(n, 0.0); b };
        let pn = pw * ph;
        let (mut z, mut wf, mut need, mut press, mut held, mut skin, mut msq, mut born) =
            (buf(pn), buf(pn), buf(pn), buf(pn), buf(pn), buf(pn), buf(pn), buf(pn));
        for y in 0..ph {
            z[y * pw..(y + 1) * pw].copy_from_slice(&self.height[(pb.1 + y) * w + pb.0..(pb.1 + y) * w + pb.2]);
        }
        for &k in &soft {
            let p = padded(k);
            let pk = self.skin.pool[site[k].at as usize];
            (born[p], wf[p], skin[p]) = (pk.born, pk.w, 1.0);
            z[p] -= pk.w + 0.5 * site[k].plate;
        }
        let gradient = |v: &[f32], gx: &mut [f32], gy: &mut [f32]| {
            let inv = 1.0 / (2.0 * dx_um);
            gx.par_chunks_mut(pw).zip(gy.par_chunks_mut(pw)).enumerate().for_each(|(y, (gx, gy))| {
                let (ym, yp) = (y.saturating_sub(1) * pw, (y + 1).min(ph - 1) * pw);
                let row = y * pw;
                for x in 0..pw {
                    gx[x] = (v[row + (x + 1).min(pw - 1)] - v[row + x.saturating_sub(1)]) * inv;
                    gy[x] = (v[yp + x] - v[ym + x]) * inv;
                }
            });
        };
        let mut inner = buf(pn);
        inner.par_chunks_mut(pw).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let at = |x: usize, y: usize| x < pw && y < ph && skin[y * pw + x] > 0.0;
                *v = (at(x, y) && at(x.wrapping_sub(1), y) && at(x + 1, y) && at(x, y.wrapping_sub(1)) && at(x, y + 1)) as u8 as f32;
            }
        });
        let (mut wx, mut wy, mut dw) = (buf(pn), buf(pn), buf(pn));
        gradient(&wf, &mut wx, &mut wy);
        let mut took: Vec<(usize, f32, bool, f32)> = Vec::new();
        let (mut tmp, mut mr, mut m2r, mut mi, mut near, mut far, mut rho, mut wrinkled) =
            (buf(0), buf(0), buf(0), buf(0), buf(0), buf(0), buf(0), buf(0));
        let (mut zr, mut px, mut py, mut dot, mut shape, mut rms) = (buf(pn), buf(pn), buf(pn), buf(pn), buf(0), buf(0));
        drop(bufs);

        for &band in &bands {
            let r = band as usize;
            let rms_slope = |v: &[f32], px: &mut Vec<f32>, py: &mut Vec<f32>, dot: &mut Vec<f32>, out: &mut Vec<f32>, tmp: &mut Vec<f32>, radius: usize, within: &mut Vec<f32>| {
                gradient(v, px, py);
                dot.par_iter_mut().zip(&*px).zip(&*py).zip(&inner).for_each(|(((d, x), y), m)| *d = m * (x * x + y * y));
                blur2_into(dot, pw, ph, radius, tmp, out);
                blur2_into(&inner, pw, ph, radius, tmp, within);
                div_safe(out, within);
                out.par_iter_mut().for_each(|f| *f = if *f > 1e-12 { f.sqrt() } else { 0.0 });
            };
            blur2_into(&skin, pw, ph, r, &mut tmp, &mut mr);
            blur2_into(&skin, pw, ph, 2 * r, &mut tmp, &mut m2r);
            blur2_into(&inner, pw, ph, 2 * r, &mut tmp, &mut mi);
            zr.par_iter_mut().zip(&z).zip(&skin).for_each(|((v, z), s)| *v = s * z);
            blur2_into(&zr, pw, ph, r, &mut tmp, &mut near);
            div_safe(&mut near, &mr);
            blur2_into(&zr, pw, ph, 2 * r, &mut tmp, &mut far);
            div_safe(&mut far, &m2r);
            near.par_iter_mut().zip(&far).for_each(|(n, f)| *n -= f);
            rms_slope(&near, &mut px, &mut py, &mut dot, &mut far, &mut tmp, 2 * r, &mut rms);
            dot.par_iter_mut().zip(&wx).zip(&wy).zip(&inner).for_each(|(((d, x), y), m)| *d = m * (x * x + y * y));
            blur2_into(&dot, pw, ph, 2 * r, &mut tmp, &mut wrinkled);
            div_safe(&mut wrinkled, &mi);

            let gain = band_gain(r);
            need.par_chunks_mut(pw).zip(press.par_chunks_mut(pw)).zip(held.par_chunks_mut(pw)).zip(msq.par_chunks_mut(pw)).enumerate().for_each(|(y, (((need, press), held), msq))| {
                let Some(row) = row_of(y) else { return };
                for (i, s) in row.iter().enumerate().filter(|(_, s)| s.at != NONE) {
                    let (x, p, share) = (sx + i, y * pw + sx + i, s.share(band));
                    let ask = if share > 0.0 {
                        let slope = (far[p] / gain).powi(2) + wrinkled[p].max(0.0);
                        msq[x] += share * slope;
                        let hold = if slope > 0.0 { s.hold.min(s.yielded / slope.sqrt()) } else { s.hold };
                        press[x] = if s.cap > 0.0 && s.bend + hold > 0.0 { s.nf / (s.bend + hold) } else { 0.0 };
                        held[x] = if s.cap > 0.0 { share * 2.0 * s.nf.min(s.bend + hold).max(0.0) / s.c } else { 0.0 };
                        if s.cap > 0.0 { s.ask(slope.sqrt()) } else { 0.0 }
                    } else {
                        (press[x], held[x]) = (0.0, 0.0);
                        s.delta
                    };
                    need[x] = if ask > 0.0 { share * ask } else { ask };
                }
            });
            if !draw { continue; }

            let lam_mm = BAND_LAMBDA * r as f32 * mm;
            let place = |k: usize| ((pb.0 + k % pw + self.f.x0) as f32 * mm, (pb.1 + k / pw + self.f.y0) as f32 * mm);
            zr.par_iter_mut().enumerate().for_each(|(k, v)| {
                if skin[k] == 0.0 { *v = 0.0; return; }
                let (xm, ym) = place(k);
                let film = seed ^ ((born[k] / FILM_MIN).floor() as i64 as u64).wrapping_mul(0x9e37_79b9);
                *v = z[k] + SEED_UM * grain(xm, ym, born[k], &[0.5 * lam_mm, lam_mm, 2.0 * lam_mm], seed) + DOMAIN_UM * domains(xm, ym, lam_mm, film);
            });
            blur2_into(&zr, pw, ph, r, &mut tmp, &mut near);
            div_safe(&mut near, &mr);
            blur2_into(&zr, pw, ph, 2 * r, &mut tmp, &mut far);
            div_safe(&mut far, &m2r);
            near.par_iter_mut().zip(&far).for_each(|(n, f)| *n -= f);

            zr.par_iter_mut().zip(&inner).zip(&wf).for_each(|((v, m), w)| *v = m * w);
            blur2_into(&inner, pw, ph, r, &mut tmp, &mut rms);
            blur2_into(&zr, pw, ph, r, &mut tmp, &mut shape);
            div_safe(&mut shape, &rms);
            blur2_into(&zr, pw, ph, 2 * r, &mut tmp, &mut rms);
            div_safe(&mut rms, &mi);
            shape.par_iter_mut().zip(&rms).zip(&near).zip(&skin).for_each(|(((v, f), n), s)| *v = s * (*v + n - f));

            let sigma = BAND_LAMBDA * r as f32 * 0.961 / std::f32::consts::TAU;
            let reach = 4 * r + 2 + (6.0 * sigma * (1.0 + 1.0 / r as f32)).ceil() as usize;
            let sb = soft.par_iter().filter(|&&k| site[k].share(band) > 0.0).map(|&k| {
                let (x, y) = (padded(k) % pw, padded(k) / pw);
                (x.saturating_sub(reach), y.saturating_sub(reach), (x + reach + 1).min(pw), (y + reach + 1).min(ph))
            }).reduce(|| (pw, ph, 0, 0), |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
            let within = |k: usize| (sb.0..sb.2).contains(&(k % pw)) && (sb.1..sb.3).contains(&(k / pw));

            let (mut lam, mut has) = (vec![0.0f32; pn], vec![0.0f32; pn]);
            lam.par_chunks_mut(pw).zip(has.par_chunks_mut(pw)).enumerate().for_each(|(y, (lam, has))| {
                let Some(row) = row_of(y) else { return };
                for (i, s) in row.iter().enumerate().filter(|(_, s)| s.at != NONE && s.share(band) > 0.0) {
                    (lam[sx + i], has[sx + i]) = (s.lam, 1.0);
                }
            });
            let (mut sig, mut weight) = (Vec::new(), Vec::new());
            blur2_into(&lam, pw, ph, 2 * r, &mut tmp, &mut sig);
            blur2_into(&has, pw, ph, 2 * r, &mut tmp, &mut weight);
            sig.par_iter_mut().zip(&weight).for_each(|(l, n)| *l = BAND_LAMBDA * 0.961 / std::f32::consts::TAU * if *n > 1e-6 { *l / n } else { r as f32 });
            let (gp1, gp2) = (GaussPlan::new(&sig, 1.0), GaussPlan::new(&sig, 2.0));
            gp1.apply(&skin, pw, ph, sb, &mut px, &mut zr);
            gp2.apply(&skin, pw, ph, sb, &mut px, &mut wrinkled);

            let (cw, ch) = ((sb.2 - sb.0).div_ceil(r), (sb.3 - sb.1).div_ceil(r));
            let down = |v: &[f32]| -> Vec<f32> {
                (0..cw * ch).into_par_iter().map(|c| {
                    let (x0, y0) = (sb.0 + c % cw * r, sb.1 + c / cw * r);
                    let (x1, y1) = ((x0 + r).min(sb.2), (y0 + r).min(sb.3));
                    let sum: f32 = (y0..y1).map(|y| v[y * pw + x0..y * pw + x1].iter().sum::<f32>()).sum();
                    sum / ((x1 - x0) * (y1 - y0)) as f32
                }).collect()
            };

            let fold = 2 * r * FOLD;
            dot.par_iter_mut().zip(&shape).zip(&inner).for_each(|((d, v), m)| *d = m * v * v);
            blur2_into(&dot, pw, ph, r, &mut tmp, &mut near);
            blur2_into(&inner, pw, ph, r, &mut tmp, &mut far);
            div_safe(&mut near, &far);
            blur2_into(&dot, pw, ph, fold, &mut tmp, &mut rho);
            blur2_into(&inner, pw, ph, fold, &mut tmp, &mut far);
            div_safe(&mut rho, &far);
            let grows: Vec<f32> = near.par_iter().zip(&rho).enumerate().map(|(k, (h, around))| {
                let g = if *around > 1e-12 { (h / around).powf(0.5 / FLOW_INDEX) } else { 1.0 };
                if skin[k] == 0.0 { return g; }
                let (xm, ym) = place(k);
                g * (FOLD_SPREAD * grain(xm, ym, born[k], &[1.5 * FOLD_LAMBDAS * lam_mm, 0.75 * FOLD_LAMBDAS * lam_mm], FOLD_SEED)).exp()
            }).collect();

            let (cm, mut cv) = (down(&skin), down(&shape));
            let (cs, cb): (Vec<f32>, _) = (down(&sig).into_iter().map(|s| s / r as f32).collect(), (0, 0, cw, ch));
            let (cg1, cg2) = (GaussPlan::new(&cs, 1.0), GaussPlan::new(&cs, 2.0));
            let (mut ct, mut c1, mut c2, mut cn, mut cf, mut cr, mut cmr) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            cg1.apply(&cm, cw, ch, cb, &mut ct, &mut c1);
            cg2.apply(&cm, cw, ch, cb, &mut ct, &mut c2);
            blur2_into(&cm, cw, ch, 2, &mut ct, &mut cmr);
            let mut settle = |cv: &mut Vec<f32>| {
                cg1.apply(cv, cw, ch, cb, &mut ct, &mut cn);
                cg2.apply(cv, cw, ch, cb, &mut ct, &mut cf);
                for (((n, &f), &a), &b) in cn.iter_mut().zip(&cf).zip(&c1).zip(&c2) {
                    *n = if a > 1e-6 && b > 1e-6 { *n / a - f / b } else { 0.0 };
                }
                for ((d, &n), &m) in cf.iter_mut().zip(&cn).zip(&cm) { *d = m * n * n; }
                blur2_into(&cf, cw, ch, 2, &mut ct, &mut cr);
                for ((((v, &n), &f), &d), &m) in cv.iter_mut().zip(&cn).zip(&cr).zip(&cmr).zip(&cm) {
                    let f = if d > 1e-6 { f / d } else { 0.0 };
                    *v = if f > 1e-12 { m * (SETTLE_GAIN * n / f.sqrt()).tanh() } else { 0.0 };
                }
            };
            for _ in 0..SETTLE - FOLD_SETTLE { settle(&mut cv); }

            let mut fold_need = need.clone();
            {
                let n0 = down(&need.iter().map(|v| v.max(0.0)).collect::<Vec<f32>>());
                let (left, dep, near_fold, way) = trace_folds(cw, ch, &cv, &cm, &n0, &down(&grows), &down(&shape), &down(&press), down(&held));
                let pin = |cv: &mut Vec<f32>| {
                    let h = 0.5 * BAND_LAMBDA;
                    for (((v, &d), &s), &m) in cv.iter_mut().zip(&near_fold).zip(&way).zip(&cm) {
                        if d >= BAND_LAMBDA { continue; }
                        let w = if d <= h { 1.0 } else { 0.5 * (1.0 + (std::f32::consts::PI * (d - h) / h).cos()) };
                        let c = (std::f32::consts::TAU * d / BAND_LAMBDA).cos();
                        *v += w * (m * s * c.signum() * c.abs().sqrt() - *v);
                    }
                };
                pin(&mut cv);
                for _ in 0..FOLD_SETTLE { settle(&mut cv); pin(&mut cv); }
                fold_need.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                    let j = (y - sb.1) / r;
                    for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                        if skin[y * pw + x] == 0.0 { continue; }
                        let c = j * cw + (x - sb.0) / r;
                        let keep = if n0[c] > 0.0 { left[c] / n0[c] } else { 1.0 };
                        let v0 = if near_fold[c] < BAND_LAMBDA { v.max(0.0) } else { *v };
                        *v = if v0 > 0.0 { v0 * keep } else { v0 } + dep[c];
                    }
                });
            }
            shape.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                let fy = (((y - sb.1) as f32 + 0.5) / r as f32 - 0.5).max(0.0);
                for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                    let fx = (((x - sb.0) as f32 + 0.5) / r as f32 - 0.5).max(0.0);
                    *v = skin[y * pw + x] * bilinear(&cv, cw, ch, fx, fy);
                }
            });

            gradient(&shape, &mut px, &mut py);
            dot.par_iter_mut().zip(&px).zip(&inner).for_each(|((d, x), m)| *d = m * x * x);
            blur2_into(&dot, pw, ph, 4 * r, &mut tmp, &mut near);
            dot.par_iter_mut().zip(&py).zip(&inner).for_each(|((d, y), m)| *d = m * y * y);
            blur2_into(&dot, pw, ph, 4 * r, &mut tmp, &mut far);
            dot.par_iter_mut().zip(&px).zip(&py).zip(&inner).for_each(|(((d, x), y), m)| *d = m * x * y);
            blur2_into(&dot, pw, ph, 4 * r, &mut tmp, &mut rho);

            let rb = BEND * r;
            let (mut a1, mut a2, mut s1, mut s2) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            dot.par_iter_mut().zip(&z).zip(&skin).for_each(|((d, z), s)| *d = s * z);
            blur2_into(&dot, pw, ph, rb, &mut tmp, &mut a1);
            blur2_into(&dot, pw, ph, 2 * rb, &mut tmp, &mut a2);
            blur2_into(&skin, pw, ph, rb, &mut tmp, &mut s1);
            blur2_into(&skin, pw, ph, 2 * rb, &mut tmp, &mut s2);
            let lift: Vec<f32> = (0..pn).into_par_iter().map(|k| if s1[k] > 1e-6 && s2[k] > 1e-6 { a1[k] / s1[k] - a2[k] / s2[k] } else { 0.0 }).collect();
            let (sum, count, wa, wb, wc) = (sb.1..sb.3).into_par_iter().map(|y| {
                (sb.0..sb.2).map(|x| y * pw + x).filter(|&k| skin[k] > 0.0).fold((0.0f64, 0usize, 0.0f64, 0.0f64, 0.0f64), |(s, c, a, b, d), k| {
                    (s + (lift[k] as f64).powi(2), c + 1, a + near[k] as f64, b + far[k] as f64, d + rho[k] as f64)
                })
            }).reduce(|| (0.0, 0, 0.0, 0.0, 0.0), |x, y| (x.0 + y.0, x.1 + y.1, x.2 + y.2, x.3 + y.3, x.4 + y.4));
            let spread = if count > 0 { (sum / count as f64).sqrt() as f32 } else { 0.0 };
            let th0 = (0.5 * (2.0 * wc).atan2(wa - wb)) as f32;
            let settled = shape.clone();
            shape.par_chunks_mut(pw).enumerate().take(sb.3).skip(sb.1).for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate().take(sb.2).skip(sb.0) {
                    let k = y * pw + x;
                    let (a, b, c) = (near[k], far[k], rho[k]);
                    let half = (0.25 * (a - b) * (a - b) + c * c).sqrt();
                    let (big, small) = (0.5 * (a + b) + half, 0.5 * (a + b) - half);
                    if skin[k] == 0.0 || big <= 0.0 || spread <= 0.0 { continue; }
                    let sin2 = ((big - small.max(0.0)) / (2.0 * big)).clamp(0.0, 0.49);
                    let mut th = 0.5 * (2.0 * c).atan2(a - b);
                    if (th - th0).cos() < 0.0 { th += std::f32::consts::PI; }
                    let u = (sin2 / (1.0 - sin2)).sqrt() * rb as f32 * BAND_LAMBDA / std::f32::consts::TAU * lift[k] / spread;
                    let (st, ct) = th.sin_cos();
                    *v = skin[k] * bilinear(&settled, pw, ph, x as f32 + u * ct, y as f32 + u * st);
                }
            });

            gp1.apply(&shape, pw, ph, sb, &mut px, &mut near);
            gp2.apply(&shape, pw, ph, sb, &mut px, &mut far);
            shape.par_iter_mut().zip(&near).zip(&far).zip(&zr).zip(&wrinkled).zip(&skin).enumerate().for_each(|(k, (((((v, n), f), m1), m2), s))| {
                if within(k) { *v = if *m1 > 1e-6 && *m2 > 1e-6 { s * (n / m1 - f / m2) } else { 0.0 }; }
            });
            rms_slope(&shape, &mut px, &mut py, &mut dot, &mut far, &mut tmp, fold, &mut wrinkled);
            dot.par_iter_mut().zip(&px).zip(&py).zip(&wx).zip(&wy).zip(&far).zip(&inner)
                .for_each(|((((((d, px), py), wx), wy), f), m)| *d = if *f > 0.0 { m * (px * wx + py * wy) / f } else { 0.0 });
            blur2_into(&dot, pw, ph, 2 * r, &mut tmp, &mut rho);
            div_safe(&mut rho, &mi);

            dot.par_iter_mut().zip(&shape).zip(&inner).for_each(|((d, v), m)| *d = m * v * v);
            blur2_into(&dot, pw, ph, 2 * r, &mut tmp, &mut rms);
            div_safe(&mut rms, &mi);
            shape.par_chunks_mut(pw).enumerate().for_each(|(y, shape)| {
                let Some(row) = row_of(y) else { return };
                for (i, s) in row.iter().enumerate().filter(|(_, s)| s.at != NONE) {
                    let x = sx + i;
                    let at = s.gives * rms[y * pw + x].max(0.0).sqrt();
                    shape[x] = shape[x].signum() * (shape[x].abs() - at).max(0.0);
                }
            });
            rms_slope(&shape, &mut px, &mut py, &mut dot, &mut rms, &mut tmp, fold, &mut wrinkled);

            blur2_into(&need, pw, ph, 2 * r, &mut tmp, &mut dot);
            m2r.par_iter_mut().zip(&dot).zip(&skin).for_each(|((m, d), s)| *m = (*d > 0.0 && *s > 0.0) as u8 as f32);
            blur2_into(&m2r, pw, ph, 2 * r, &mut tmp, &mut mr);
            blur2_into(&fold_need, pw, ph, 2 * r, &mut tmp, &mut dot);

            let cap = TALL * BAND_LAMBDA * r as f32 * dx_um * std::f32::consts::FRAC_1_SQRT_2 / std::f32::consts::PI;
            let drawn: Vec<(usize, f32, bool, f32, f32, f32)> = soft.par_iter().filter_map(|&k| {
                let s = site[k];
                if s.share(band) == 0.0 { return None; }
                let p = padded(k);
                let (delta, asked) = (dot[p], need[p]);
                let relieved = asked > 0.0 && mr[p] > 0.0;
                if delta <= 0.0 && !relieved { return None; }
                let r_proj = rho[p].max(0.0);
                let a = if delta > 0.0 && far[p] > 0.0 { (r_proj * r_proj + delta).sqrt() - r_proj } else { 0.0 };
                let gave = if far[p] > 0.0 { (rms[p] / far[p]).min(1.0).powi(2) } else { 0.0 };
                let (rise, more) = if a != 0.0 { (a * (shape[p] / far[p]).clamp(-cap, cap), gave * delta) } else { (0.0, 0.0) };
                Some((k, a, relieved, gave * asked, rise, more))
            }).collect();
            for (k, a, relieved, asked, rise, more) in drawn {
                let p = padded(k);
                if a != 0.0 { dw[p] += rise; msq[p] += more; }
                took.push((k, a, relieved, asked));
            }
        }
        for &k in &soft {
            let m = msq[padded(k)].sqrt();
            self.skin.pool[site[k].at as usize].slope = if m > 0.0 { m } else { FLAT };
        }
        if !took.is_empty() {
            let mut moved: Vec<usize> = took.iter().map(|&(k, ..)| k).collect();
            moved.sort_unstable();
            moved.dedup();
            conserve(&mut dw, &moved, |k| (padded(k), site[k].floor - wf[padded(k)]));
            for &(k, _, relieved, asked) in &took {
                let s = site[k];
                let i = (bx.1 + k / bw) * w + bx.0 + k % bw;
                let relief = if relieved { 0.5 * SKIN_PA / (1.0 - NU * NU) * asked * 1e-6 } else { 0.0 };
                let mut at = self.skin.top[i];
                while at != NONE {
                    let p = &mut self.skin.pool[at as usize];
                    let skin = if at == s.at { p.s } else { p.h + p.w };
                    p.n = (p.n - relief * skin).max(0.0);
                    if at == s.at { break; }
                    at = p.below;
                }
            }
            for &k in &moved {
                let d = dw[padded(k)];
                if d != 0.0 {
                    self.skin.pool[site[k].at as usize].w += d;
                    self.height[(bx.1 + k / bw) * w + bx.0 + k % bw] += d;
                }
            }
            self.surf_gen += 1;
            self.base = None;
        }
        give(vec![z, wf, need, press, held, skin, msq, born, inner, wx, wy, dw, tmp, mr, m2r, mi, near, far, rho, wrinkled, zr, px, py, dot, shape, rms]);
    }

    fn skin_box(&self) -> Option<(usize, usize, usize, usize)> {
        let w = self.f.w;
        let rows: Vec<Option<(usize, usize)>> = self.skin.top.par_chunks(w).map(|row| {
            let mut span: Option<(usize, usize)> = None;
            for (x, &t) in row.iter().enumerate() {
                if t != NONE { span = Some(span.map_or((x, x + 1), |(a, _)| (a, x + 1))); }
            }
            span
        }).collect();
        rows.into_iter().enumerate().fold(None, |bx, (y, s)| match (bx, s) {
            (r, None) => r,
            (None, Some((a, b))) => Some((a, y, b, y + 1)),
            (Some(r), Some((a, b))) => Some((r.0.min(a), r.1, r.2.max(b), y + 1)),
        })
    }

    fn skin_tick(&mut self, now: f64) {
        let w = self.f.w;
        let since = self.skin.ticked;
        self.skin.ticked = now;
        let Some(bx) = self.skin_box() else { return };
        let (dx, nyq) = (self.px_mm() * 1e-3, std::f32::consts::PI / (self.px_mm() * 1e-3));

        let mut above = vec![0.0f32; self.skin.pool.len()];
        for y in bx.1..bx.3 {
            for x in bx.0..bx.2 {
                let (mut at, mut over) = (self.skin.top[y * w + x], 0.0);
                while at != NONE {
                    let p = &self.skin.pool[at as usize];
                    above[at as usize] = over;
                    over += p.h + p.w;
                    at = p.below;
                }
            }
        }
        let dtm = (now - since).max(0.0) as f32;
        let e = (-dtm / EXPAND_MIN).exp();
        self.skin.pool.par_iter_mut().zip(&above).for_each(|(p, &above)| {
            let thick = p.h + p.w;
            if p.h <= 0.0 || dtm <= 0.0 { return; }
            let dt = (now as f32 - (since as f32).max(p.born)).max(0.0);
            let u0 = above + p.s;
            let g = u0 + u0 * u0 / (2.0 * OXYGEN_UM) + p.v0 * dt;
            let u1 = -OXYGEN_UM + (OXYGEN_UM * OXYGEN_UM + 2.0 * OXYGEN_UM * g).sqrt();
            let s1 = if p.s < thick { (u1 - above).clamp(p.s, thick) } else { p.s };
            let rate = (s1 - p.s) / dtm;
            p.s = s1;
            let x_int = p.x * EXPAND_MIN * (1.0 - e) + rate * EXPAND_MIN * (dtm - EXPAND_MIN * (1.0 - e));
            p.x = p.x * e + rate * EXPAND_MIN * (1.0 - e);
            p.n += SKIN_PA / (1.0 - NU * NU) * EXPAND * p.binder * (x_int * 1e-6 / EXPAND_MIN);
        });

        let (bw, bh) = (bx.2 - bx.0, bx.3 - bx.1);
        let mut site = vec![Site { at: NONE, delta: 0.0, band: 0, next: 0, mix: 0.0, lam: 0.0, plate: 0.0, floor: 0.0, measure: false, runs: false, nf: 0.0, bend: 0.0, hold: 0.0, c: 0.0, cap: 0.0, yielded: 0.0, gives: 0.0 }; bw * bh];
        let (top, pool, engine, mm, x0, y0) = (&self.skin.top, &self.skin.pool, self.engine, self.px_mm(), self.f.x0, self.f.y0);
        site.par_chunks_mut(bw).enumerate().for_each(|(y, row)| {
            for (x, site) in row.iter_mut().enumerate() {
                let (mut at, mut plate, mut force, mut over, mut soft) = (top[(bx.1 + y) * w + bx.0 + x], 0.0f32, 0.0f32, 0.0f32, NONE);
                while at != NONE {
                    let p = &pool[at as usize];
                    let thick = p.h + p.w;
                    force += p.n;
                    if p.s >= thick - DRY_UM { plate += thick; over = p.slope; at = p.below; continue; }
                    plate += p.s;
                    soft = at;
                    break;
                }
                if soft == NONE || plate <= 0.0 { continue; }
                let p = &pool[soft as usize];
                let slope = if p.slope != 0.0 { p.slope } else { over };
                let t = plate * 1e-6;
                let (b, c) = (SKIN_PA * t * t * t / (12.0 * (1.0 - NU * NU)), SKIN_PA * t / (1.0 - NU * NU));
                let yield_pa = rheology_at(engine, p.stiff).1;
                let (g, hb, nf) = (MODULUS_PER_YIELD * yield_pa, (p.h - p.s) * 1e-6, force - SIGMA);
                if nf <= 0.0 || hb <= DRY_UM * 1e-6 || p.h + p.w - p.s <= DRY_UM { continue; }
                let elastic = |q: f32| if q * hb >= DEEP { 2.0 * g / q } else { 12.0 * g / (hb * hb * hb * q * q * q * q) };
                let yielded = |q: f32| std::f32::consts::FRAC_PI_2 * std::f32::consts::SQRT_2 * yield_pa / (q * (q * hb).min(1.0));
                let need = |q: f32| b * q * q + if slope > 0.0 { elastic(q).min(yielded(q) / slope) } else { elastic(q) };
                let qh = (g / b).cbrt();
                let mut qc = if qh * hb >= DEEP { qh } else { (24.0 * g / (b * hb * hb * hb)).powf(1.0 / 6.0).min(DEEP / hb) };
                if slope > 0.0 {
                    for q in [
                        (std::f32::consts::FRAC_PI_4 * std::f32::consts::FRAC_1_SQRT_2 * yield_pa / (b * slope)).cbrt(),
                        (std::f32::consts::FRAC_PI_2 * std::f32::consts::SQRT_2 * yield_pa / (b * hb * slope)).powf(0.25),
                    ] {
                        if q > 0.0 && q.is_finite() && need(q) < need(qc) { qc = q; }
                    }
                }
                let stray = (JITTER * grain((bx.0 + x + x0) as f32 * mm, (bx.1 + y + y0) as f32 * mm, p.born, &JITTER_MM, JITTER_SEED)).exp();
                let at = (2.0 * std::f32::consts::PI / (qc.min(nyq) * dx) / BAND_LAMBDA * stray).clamp(FINEST / BAND_LAMBDA, BAND_MAX as f32);
                let i = BANDS.iter().rposition(|&b| b as f32 <= at).unwrap_or(0);
                let (band, next) = (BANDS[i], BANDS[(i + 1).min(BANDS.len() - 1)]);
                let mix = if next > band && at > band as f32 { (at / band as f32).ln() / (next as f32 / band as f32).ln() } else { 0.0 };
                let q = 2.0 * std::f32::consts::PI / (at * BAND_LAMBDA * dx);
                let room = (p.h + p.w - p.s) * 1e-6;
                let mut s = Site { at: soft, delta: 0.0, band, next, mix, lam: at, plate, floor: p.s - p.h + DRY_UM, measure: false, runs: false, nf, bend: b * q * q, hold: elastic(q), c, cap: 0.5 * (q * room) * (q * room), yielded: yielded(q), gives: 0.0 };
                if slope > 0.0 {
                    s.delta = s.ask(slope);
                    let plateau = s.yielded / slope;
                    s.runs = s.delta > 0.0 && plateau < s.hold && 2.0 * plateau * (1.0 - slope / (slope * slope + s.delta).sqrt()) / c >= GROW * GROW;
                    if plateau < s.hold && nf > s.bend {
                        s.gives = (plateau / (nf - s.bend)).min(1.0) * (q * hb).min(1.0) / (q * room).min(1.0);
                    }
                } else if slope == 0.0 {
                    s.measure = (2.0 * (nf - s.bend) / c).min(s.cap) >= GROW * GROW;
                }
                *site = s;
            }
        });
        let lone: Vec<usize> = (0..bw * bh).into_par_iter().filter(|&k| {
            let (x, y) = (k % bw, k / bw);
            let soft = |x: usize, y: usize| x < bw && y < bh && site[y * bw + x].at != NONE;
            site[k].at != NONE && !(soft(x.wrapping_sub(1), y) && soft(x + 1, y) && soft(x, y.wrapping_sub(1)) && soft(x, y + 1))
        }).collect();
        for k in lone { site[k] = Site { delta: 0.0, measure: false, runs: false, cap: 0.0, ..site[k] }; }

        let least = if (now / TICK_MIN).round() as u64 % DRAW_ALL == 0 { f32::MIN_POSITIVE } else { GROW * GROW };
        if site.iter().any(|s| s.at != NONE && (s.delta >= least || s.measure || s.runs)) {
            let pad = 2 * BAND_MAX;
            let pb = (bx.0.saturating_sub(pad), bx.1.saturating_sub(pad), (bx.2 + pad).min(w), (bx.3 + pad).min(self.f.h));
            let (pw, ph) = (pb.2 - pb.0, pb.3 - pb.1);
            let padded = |k: usize| (bx.1 + k / bw - pb.1) * pw + bx.0 + k % bw - pb.0;
            let mut scratch = take(3);
            let [need, tmp, avg] = &mut scratch[..] else { unreachable!() };
            need.resize(pw * ph, 0.0);
            for (k, s) in site.iter().enumerate() { if s.at != NONE { need[padded(k)] = s.delta; } }
            let mut bands: Vec<u8> = site.iter().filter(|s| s.at != NONE).flat_map(|s| [s.band, if s.mix > 0.0 { s.next } else { s.band }]).collect();
            bands.sort_unstable();
            bands.dedup();
            let (tw, th) = (bw.div_ceil(TILE), bh.div_ceil(TILE));
            let (mut asks, mut hot) = (vec![0u8; tw * th], vec![false; tw * th]);
            for (k, s) in site.iter().enumerate() {
                if s.at == NONE { continue; }
                let ti = k / bw / TILE * tw + k % bw / TILE;
                if s.measure { asks[ti] = 1; }
                if s.delta >= least || s.runs { hot[ti] = true; }
            }
            for (tx0, ty0, tx1, ty1) in patches(&hot, tw, th, (8 * BAND_MAX).div_ceil(TILE)) {
                let (sx0, sy0, sx1, sy1) = (tx0 * TILE, ty0 * TILE, (tx1 * TILE).min(bw), (ty1 * TILE).min(bh));
                let (x0, y0, sw, sh) = (bx.0 + sx0 - pb.0, bx.1 + sy0 - pb.1, sx1 - sx0, sy1 - sy0);
                let part: Vec<f32> = (y0..y0 + sh).flat_map(|y| need[y * pw + x0..y * pw + x0 + sw].iter().copied()).collect();
                for &band in &bands {
                    blur2_into(&part, sw, sh, 2 * band as usize, tmp, avg);
                    for y in 0..sh {
                        for x in 0..sw {
                            let s = &site[(sy0 + y) * bw + sx0 + x];
                            if s.at != NONE && s.share(band) > 0.0 {
                                let a = avg[y * sw + x];
                                if a >= least || (s.runs && a > 0.0) { asks[(sy0 + y) / TILE * tw + (sx0 + x) / TILE] = 2; }
                            }
                        }
                    }
                }
            }
            give(scratch);
            let marks: Vec<bool> = asks.iter().map(|&a| a > 0).collect();
            for (tx0, ty0, tx1, ty1) in patches(&marks, tw, th, (4 * BAND_MAX).div_ceil(TILE)) {
                let draw = (ty0..ty1).any(|ty| asks[ty * tw + tx0..ty * tw + tx1].contains(&2));
                let (sx0, sy0, sx1, sy1) = (tx0 * TILE, ty0 * TILE, (tx1 * TILE).min(bw), (ty1 * TILE).min(bh));
                let sub: Vec<Site> = (sy0..sy1).flat_map(|y| site[y * bw + sx0..y * bw + sx1].iter().copied()).collect();
                let sbx = (bx.0 + sx0, bx.1 + sy0, bx.0 + sx1, bx.1 + sy1);
                let spb = (sbx.0.saturating_sub(pad), sbx.1.saturating_sub(pad), (sbx.2 + pad).min(w), (sbx.3 + pad).min(self.f.h));
                let sbands: Vec<u8> = bands.iter().copied().filter(|&band| sub.iter().any(|s| s.at != NONE && s.share(band) > 0.0)).collect();
                self.wrinkle(&sub, sbx, spb, sbands, draw);
            }
        }

        let (top, pool, free) = (&mut self.skin.top, &mut self.skin.pool, &mut self.skin.free);
        let mut chain = Vec::new();
        for y in bx.1..bx.3 {
            for t in &mut top[y * w + bx.0..y * w + bx.2] {
                chain.clear();
                let mut at = *t;
                while at != NONE { chain.push(at); at = pool[at as usize].below; }
                while let Some(&bottom) = chain.last() {
                    let p = pool[bottom as usize];
                    if p.s < p.h + p.w - DRY_UM { break; }
                    chain.pop();
                    pool[bottom as usize].h = 0.0;
                    free.push(bottom);
                    self.skin.live -= 1;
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

    fn canvas(w: usize, h: usize) -> Canvas {
        Canvas::new(w, w as f32 / h as f32, [0.8; 3]).with_engine(9).with_size_mm(0.25 * w as f32).with_material(1)
    }

    fn lay(c: &mut Canvas, paint: &Paint, coats: f32, bx: (usize, usize, usize, usize)) {
        let w = c.f.w;
        for y in bx.1..bx.3 {
            for x in bx.0..bx.2 {
                let i = y * w + x;
                (c.wet.vol[i], c.wet.lat[i], c.wet.hide[i], c.wet.cover[i]) = (coats, paint.latent(), paint.prop(), 1.0);
            }
        }
        c.wet.dirty = Some(match c.wet.dirty { None => bx, Some(d) => (d.0.min(bx.0), d.1.min(bx.1), d.2.max(bx.2), d.3.max(bx.3)) });
    }

    fn furrow(c: &mut Canvas, um: f32, period: usize) {
        let w = c.f.w;
        for (i, h) in c.height.iter_mut().enumerate() {
            *h += um * ((i % w % period) as f32 / period as f32 * std::f32::consts::TAU).sin();
        }
    }

    fn paint(stiff: f32) -> Paint { Paint::new([0.9; 3], 0.9, stiff).with_drying(2.0) }

    fn relief_rms(c: &Canvas, bx: (usize, usize, usize, usize)) -> f32 {
        let w = c.f.w;
        let px: Vec<f64> = (bx.1..bx.3).flat_map(|y| (bx.0..bx.2).map(move |x| c.height[y * w + x] as f64)).collect();
        let mean = px.iter().sum::<f64>() / px.len() as f64;
        (px.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / px.len() as f64).sqrt() as f32
    }

    const INNER: (usize, usize, usize, usize) = (14, 14, 50, 50);

    fn paired(build: impl Fn(&mut Canvas), days: f32) -> (f32, f32, Canvas) {
        let (mut legacy, mut c) = (canvas(64, 64).with_material(0), canvas(64, 64));
        build(&mut legacy);
        build(&mut c);
        let before: f64 = c.height.iter().map(|&h| h as f64).sum();
        legacy.wait(days * 24.0 * 60.0);
        c.wait(days * 24.0 * 60.0);
        assert_eq!(legacy.clock(), c.clock());
        let after: f64 = c.height.iter().map(|&h| h as f64).sum();
        assert!((after - before).abs() < 1e-2 * before.abs().sqrt());
        (relief_rms(&legacy, INNER), relief_rms(&c, INNER), c)
    }

    #[test]
    fn front_expansion_and_conservation_invariants() {
        // Idle gap is not expansion time; cured cover keeps expanding; thin cures through while thick stalls
        let mut c = canvas(1, 1);
        lay(&mut c, &paint(0.9), 1.0, (0, 0, 1, 1));
        c.dry();
        c.wait(7.0 * 24.0 * 60.0);
        assert_eq!(c.skin.live, 0);
        c.wait(30.0 * 24.0 * 60.0 + 137.0);
        assert_eq!(c.skin.ticked, (c.clock() / TICK_MIN).floor() * TICK_MIN);
        lay(&mut c, &paint(0.1), 40.0, (0, 0, 1, 1));
        c.dry();
        let before = *c.skin.column(0).next().unwrap();
        let next = c.skin.ticked + TICK_MIN;
        c.wait((next - c.clock()) as f32);
        let after = *c.skin.column(0).next().unwrap();
        let (dt, e) = (TICK_MIN as f32, (-TICK_MIN as f32 / EXPAND_MIN).exp());
        assert!((after.x - (before.x * e + (after.s - before.s) / dt * EXPAND_MIN * (1.0 - e))).abs() < 1e-5);

        for (mut dw, floor) in [
            (vec![-6.0, -1.0, 7.0], vec![-2.0; 3]),
            (vec![-10.0, -2.0, -1.0, 0.0, 13.0], vec![-2.0; 5]),
            (vec![-6.0, -1.0, 7.0], vec![-2.0, -1.0, 0.0]),
        ] {
            let moved: Vec<_> = (0..dw.len()).collect();
            conserve(&mut dw, &moved, |k| (k, floor[k]));
            assert!(dw.iter().zip(&floor).all(|(d, f)| d >= f));
            assert!(dw.iter().map(|&d| d as f64).sum::<f64>().abs() < 1e-5);
        }
    }

    #[test]
    fn a_thick_fat_film_and_slab_and_cover_wrinkle_while_stiff_or_thin_hold() {
        let bx = (6, 6, 58, 58);
        let film = |p: Paint, coats: f32| move |c: &mut Canvas| { furrow(c, 3.0, 6); lay(c, &p, coats, bx); c.dry(); };
        let (b, a, c) = paired(film(paint(0.1), 40.0), 6.0);
        assert!(a > 4.0 * b && a > 8.0);
        let tops: Vec<_> = (24..41).flat_map(|y| (24..41).map(move |x| y * 64 + x)).filter_map(|k| c.skin.column(k).next()).collect();
        assert!(2 * tops.iter().filter(|t| t.w.abs() > 1.0 && t.s < t.h + t.w).count() > tops.len());
        assert!(paired(film(paint(1.0), 40.0), 6.0).1 < 1.5 * b);
        let (b2, a2, _) = paired(film(paint(0.1), 2.0), 6.0);
        assert!((a2 - b2).abs() < 0.5);

        let slab = |stiff: f32| Paint::new([0.9; 3], 0.9, stiff).with_drying(0.8);
        let (b, a, c) = paired(film(slab(0.1), 8.0), 30.0);
        assert!(a > 3.0 * b && a > 5.0);
        let top = c.skin.column(32 * 64 + 32).next().unwrap();
        assert!(top.slope > 0.05 && top.w.abs() > 1.0);
        let (b, a, _) = paired(film(slab(0.46), 8.0), 30.0);
        assert!(a < 1.5 * b);

        let lean = Paint::new([0.9; 3], 0.9, 0.9).with_drying(2.4);
        let slow = Paint::new([0.2; 3], 0.9, 0.1).with_drying(0.3);
        let (flat, covered, c) = paired(|c| { furrow(c, 3.0, 6); lay(c, &slow, 24.0, bx); c.dry(); lay(c, &lean, 3.0, bx); c.dry(); }, 30.0);
        assert!(covered > 4.0 * flat && covered > 8.0);
        let col: Vec<_> = c.skin.column(32 * 64 + 32).copied().collect();
        assert!(col.len() == 2 && col[0].s >= col[0].h && col[1].w.abs() > 1.0);
    }

    #[test]
    fn wrinkles_are_wait_split_invariant_and_survive_checkpoints() {
        let mut c = canvas(48, 48);
        furrow(&mut c, 3.0, 6);
        lay(&mut c, &paint(0.1), 40.0, (6, 6, 42, 42));
        c.dry();
        let (mut one, mut odd) = (c.clone(), c.clone());
        one.wait(4.0 * 24.0 * 60.0);
        for _ in 0..(4 * 24 * 60 / 37) { odd.wait(37.0); }
        odd.wait((4 * 24 * 60 % 37) as f32);
        assert_eq!(one.height, odd.height);
        assert!(relief_rms(&one, (14, 14, 34, 34)) > 8.0);

        let mut c = canvas(16, 16);
        furrow(&mut c, 3.0, 6);
        lay(&mut c, &paint(0.1), 40.0, (2, 2, 14, 14));
        c.dry();
        c.wait(3.0 * 24.0 * 60.0);
        lay(&mut c, &paint(0.9), 2.0, (2, 2, 14, 8));
        c.dry();
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "").unwrap();
        assert_eq!(&bytes[..8], b"PAINTC22");
        let (mut d, _) = Canvas::read_state(&mut &bytes[..]).unwrap();
        assert_eq!(d.height, c.height);
        c.wait(5.0 * 24.0 * 60.0);
        d.wait(5.0 * 24.0 * 60.0);
        assert_eq!(d.height, c.height);
    }
}
