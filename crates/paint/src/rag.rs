//! A rag: soft cotton pad wiped or blotted over open wet paint to lift it.

use crate::canvas::Canvas;
use crate::mask::Mask;
use crate::rng::{Rng, hash2};
use crate::smoothstep;
use crate::surface::{COAT_UM, vnoise as vn};
use crate::tally::{Tally, pace as hand};
use crate::wet::{LAT, Latent, Prop};
use std::collections::VecDeque;

pub mod pace {
    pub const RAG_MM_S: f64 = 150.0;
    pub const BLOT_PRESS: f64 = 0.6;
    pub const REFOLD: f64 = 3.0;
    pub const FRESH: f64 = 5.0;
    pub const DIP: f64 = 2.5;
}

pub const PAD_MM: f32 = 40.0;
pub const DAMP_HALF_MIN: f64 = 3.0;
pub const FULL: f32 = 0.95;

const LIFT: f32 = 4.0;
const BLOT: f32 = 0.8;
const STAIN_COATS: f32 = 0.04;
const BRIDGE_MM: f32 = 0.7;
const SAG_UM: f32 = 60.0;
const WICK: f32 = 0.25;
const CAP_UM: f32 = 400.0;
const DAMP_LIFT: f32 = 8.0;
const DRY_DAMP: f32 = 0.01;
const FACES: f32 = 12.0;
const CREASE_MM: f32 = 3.0;
const SHIFT_MM: f32 = 25.0;
const FOLD_MISS: (f32, f32) = (0.25, 0.5);
const FOLD_PRESS: f32 = 0.2;
const DAMP_LIFT3: f32 = 1.0;
const DAMP_REACH: f32 = 0.3;
const DAMP_WICK: f32 = 0.3;
const SLOW_COATS: f32 = 0.04;
const SLOW_DAMP: f32 = 1.0;
const RIM_PRESS: f32 = 0.3;
const RIM_EDGE: f32 = 0.85;
const WANDER_W: f32 = 0.25;
const WANDER_OFF: f32 = 0.15;
const FRAY: f32 = 0.35;
const FRAY_MM: f32 = 6.0;
const END_MM: f32 = 8.0;
const SOAK: f32 = 0.35;
const SMEAR: f32 = 0.2;

#[derive(Clone, Default)]
struct Pool {
    vol: f32,
    lat: Latent,
    hide: Prop,
    cure: f32,
    solv: f32,
}

#[derive(Clone, Default, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Mobile {
    pub mm3: f32,
    pub lat: Latent,
    pub hide: Prop,
    pub cure: f32,
    pub solv_mm3: f32,
    pub at_min: f64,
    pub at_secs: f64,
}

impl std::fmt::Debug for Mobile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = if self.hide[5..].iter().all(|&v| v == 0.0) { 5 } else { self.hide.len() };
        f.debug_struct("Mobile")
            .field("mm3", &self.mm3)
            .field("lat", &self.lat)
            .field("hide", &&self.hide[..n])
            .field("cure", &self.cure)
            .field("solv_mm3", &self.solv_mm3)
            .field("at_min", &self.at_min)
            .field("at_secs", &self.at_secs)
            .finish()
    }
}

#[derive(Clone, Copy, Debug)]
struct Touch {
    secs: f32,
    slip_mm: f32,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: (f32, f32),
    t: (f32, f32),
    l: f32,
    s: f32,
    side: (f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Rag {
    pub width: f32,
    pub load: f32,
    pub soaked: f32,
    pub damp: f32,
    pub wet_at: f64,
    pub fold: u32,
    pub seed: u64,
    pub solvent_mm3: f64,
    pub mobile: Mobile,
}

impl Rag {
    pub fn new(width: f32, seed: u64) -> Self {
        Rag { width: width.max(0.1), load: 0.0, soaked: 0.0, damp: 0.0, wet_at: 0.0, fold: 0, seed, solvent_mm3: 0.0, mobile: Mobile::default() }
    }

    pub fn refold(&mut self, t: &mut Tally) {
        self.fold = self.fold.wrapping_add(1);
        self.load = self.soaked.clamp(0.0, 1.0);
        self.mobile = Mobile::default();
        t.secs += pace::REFOLD;
    }

    pub fn dip(&mut self, amount: f32, now_min: f64, t: &mut Tally) {
        self.evaporate(now_min + pace::DIP / 60.0);
        self.damp = self.damp.max(amount.clamp(0.0, 1.0));
        t.secs += pace::DIP;
    }

    pub fn evaporate(&mut self, now_min: f64) {
        let dt = now_min - self.wet_at;
        if dt > 0.0 && self.damp > 0.0 {
            self.damp = (self.damp as f64 * (-dt * std::f64::consts::LN_2 / DAMP_HALF_MIN).exp()) as f32;
            if self.damp < DRY_DAMP { self.damp = 0.0; }
        }
        self.wet_at = self.wet_at.max(now_min);
    }

    pub fn damp_at(&self, now_min: f64) -> f32 {
        let mut r = self.clone();
        r.evaporate(now_min);
        r.damp
    }

    fn thirst(&self) -> f32 {
        1.0 - self.load.clamp(0.0, 1.0).powi(2)
    }

    fn cloth_seed(&self, s: u64) -> u64 {
        self.seed ^ (self.fold as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ s.wrapping_mul(0xD6E8_FEB8_6659_FD93)
    }
}

impl Tally {
    pub fn rag_stroke(&mut self, len_mm: f64, w_mm: f64) {
        let hop = len_mm.max(hand::HOP_MIN_W * w_mm);
        let aim = hand::FITTS_A + hand::FITTS_B * (1.0 + hop / (2.0 * w_mm.max(0.05))).log2();
        self.strokes += 1;
        self.length_mm += len_mm;
        self.secs += aim + len_mm / pace::RAG_MM_S;
    }

    pub fn rag_blot(&mut self) {
        self.touches += 1;
        self.secs += crate::tally::touch_secs() + pace::BLOT_PRESS;
    }
}

#[inline]
fn reach_fluid(c: f32) -> f32 {
    crate::drying::fluid(c).max(0.0).sqrt()
}

/// O(w·h) separable sliding-window maximum over radius `r`.
pub(crate) fn local_max(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if w == 0 || h == 0 { return Vec::new(); }
    if r == 0 { return v.to_vec(); }
    let mut a = vec![0.0f32; v.len()];
    let mut b = vec![0.0f32; v.len()];
    let mut dq: VecDeque<usize> = VecDeque::with_capacity((2 * r + 2).min(w.max(h)));
    for y in 0..h {
        let row = &v[y * w..(y + 1) * w];
        let out = &mut a[y * w..(y + 1) * w];
        dq.clear();
        for j in 0..r.min(w) {
            while dq.back().is_some_and(|&k| row[k] <= row[j]) { dq.pop_back(); }
            dq.push_back(j);
        }
        for x in 0..w {
            if x + r < w {
                let j = x + r;
                while dq.back().is_some_and(|&k| row[k] <= row[j]) { dq.pop_back(); }
                dq.push_back(j);
            }
            let lo = x.saturating_sub(r);
            while dq.front().is_some_and(|&k| k < lo) { dq.pop_front(); }
            out[x] = row[dq[0]];
        }
    }
    for x in 0..w {
        dq.clear();
        for j in 0..r.min(h) {
            let val = a[j * w + x];
            while dq.back().is_some_and(|&k| a[k * w + x] <= val) { dq.pop_back(); }
            dq.push_back(j);
        }
        for y in 0..h {
            if y + r < h {
                let j = y + r;
                let val = a[j * w + x];
                while dq.back().is_some_and(|&k| a[k * w + x] <= val) { dq.pop_back(); }
                dq.push_back(j);
            }
            let lo = y.saturating_sub(r);
            while dq.front().is_some_and(|&k| k < lo) { dq.pop_front(); }
            b[y * w + x] = a[dq[0] * w + x];
        }
    }
    b
}

#[inline]
fn cloth(u: f32, v: f32, seed: u64, e3_p: Option<f32>) -> f32 {
    let t = 0.55 * vn(u / CREASE_MM, v / SHIFT_MM, seed) + 0.45 * vn(u / (3.0 * CREASE_MM), v / (2.0 * SHIFT_MM), seed ^ 0x51ED);
    match e3_p {
        None => 0.4 + 0.6 * smoothstep(0.2, 0.7, t),
        Some(p) => {
            let sh = FOLD_PRESS * (p.clamp(0.0, 1.0) - 0.5);
            smoothstep(FOLD_MISS.0 - sh, FOLD_MISS.1 - sh, t)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pad3(pieces: &[Seg], x: f32, y: f32, r: f32, len: f32, p: f32, mmu: f32, cs: u64) -> (f32, f32, f32, f32) {
    let (mut pad, mut cl, mut rim, mut press) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for q in pieces {
        let (qx, qy) = (x - q.a.0, y - q.a.1);
        let sp = qx * q.t.0 + qy * q.t.1;
        let d = qx * q.side.0 + qy * q.side.1;
        let ad = d.abs();
        if ad >= r { continue; }
        let c = (r * r - d * d).sqrt();
        let over = ((sp + c).min(q.l) - (sp - c).max(0.0)).max(0.0);
        if over <= 0.0 { continue; }
        let sg = q.s + sp;
        let fray = 0.6 * vn(sg * mmu / FRAY_MM, if d > 0.0 { 3.1 } else { 7.3 }, cs ^ 0xD4)
            + 0.4 * vn(sg * mmu * 3.0 / FRAY_MM, if d > 0.0 { 5.2 } else { 9.4 }, cs ^ 0xD5);
        let re = r * (1.0 - FRAY * fray);
        let start = ((sg + r * (1.2 * vn(d * mmu / END_MM, 13.7, cs ^ 0xE6) - 0.4)) / (0.25 * r)).clamp(0.0, 1.0);
        let end = ((len + r * (1.2 * vn(d * mmu / END_MM, 11.3, cs ^ 0xE5) - 0.4) - sg) / (0.25 * r)).clamp(0.0, 1.0);
        let rm = smoothstep(0.4 * re, re, ad).max(smoothstep(len - r, len + 0.5 * r, sg));
        let edge = 1.0 - smoothstep(RIM_EDGE * re, re, ad);
        let pr = 1.0 - smoothstep(RIM_PRESS * re, re, ad);
        let e = over / (2.0 * r) * edge * start * end;
        if e <= 0.0 { continue; }
        pad += e;
        cl += e * cloth(d * mmu, sg * mmu, cs, Some(p));
        rim += e * rm;
        press += e * pr;
    }
    if pad <= 0.0 { (0.0, 0.0, 0.0, 0.0) } else { (pad, cl / pad, rim / pad, press / pad) }
}

#[derive(Clone, Debug)]
pub struct RagPass {
    pub pressure: f32,
    pub angle: f32,
    pub passes: u32,
    pub refold: Option<f32>,
    pub seed: u64,
    pub graded: bool,
}

impl Canvas {
    #[inline]
    fn rag_take(&mut self, i: usize, take: f32) -> f32 {
        let v0 = self.wet.vol[i];
        let mut ts = 0.0;
        if let Some(s) = self.wet.solv.get_mut(i) && *s > 0.0 && v0 > 0.0 {
            let tu = (*s * take / v0).min(*s);
            *s -= tu;
            ts = tu / COAT_UM;
        }
        let v = &mut self.wet.vol[i];
        *v -= take;
        if self.engine >= 2 && *v < 1e-5 && self.wet.clock.px.len() == self.wet.vol.len() {
            self.wet.clock.px[i].cure = 0.0;
        }
        ts
    }

    fn rag_contact(&mut self, rag: &mut Rag, bbox: (f32, f32, f32, f32), pressure: f32, touch: Touch, mut pool: Option<&mut Pool>, expo: impl Fn(f32, f32) -> (f32, f32, f32, f32)) -> f64 {
        let f = self.f;
        let s = f.scale;
        let r = ((bbox.0 * s).floor().max(0.0) as usize, (bbox.1 * s).floor().max(0.0) as usize, ((bbox.2 * s).ceil().max(0.0) as usize + 1).min(f.full_w), ((bbox.3 * s).ceil().max(0.0) as usize + 1).min(f.full_h));
        if r.2 <= r.0 || r.3 <= r.1 { return 0.0; }
        let Some((x0, y0, x1, y1)) = f.clip(r) else { return 0.0 };
        let p = pressure.clamp(0.0, 1.0);
        let px_mm = self.px_mm();
        let rb = ((BRIDGE_MM / px_mm).round() as usize).max(1);
        let (bx0, by0, bx1, by1) = (x0.saturating_sub(rb), y0.saturating_sub(rb), (x1 + rb).min(f.w), (y1 + rb).min(f.h));
        let bw = bx1 - bx0;
        let mut surf = Vec::with_capacity(bw * (by1 - by0));
        for y in by0..by1 {
            let row = y * f.w;
            for x in bx0..bx1 {
                let i = row + x;
                surf.push(self.height[i] + self.wet.vol[i].max(0.0) * COAT_UM);
            }
        }
        let peaks = local_max(&surf, bw, by1 - by0, rb);
        rag.evaporate(self.now_min());
        let d = rag.damp.clamp(0.0, 1.0);
        let e3 = self.engine >= 3;
        let lat_len = if self.engine >= crate::PIGMENT_MIXER { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        let (reach, wick) = if e3 {
            (SAG_UM * (0.25 + 1.5 * p) * (1.0 + DAMP_REACH * d), WICK + (1.0 - WICK) * (DAMP_WICK * d).min(1.0))
        } else {
            (SAG_UM * (0.25 + 1.5 * p), WICK)
        };
        let k = LIFT * (0.7 + 0.6 * p) * rag.thirst() * (1.0 + if e3 { DAMP_LIFT3 } else { DAMP_LIFT } * d);
        let timed = self.wet.clock.px.len() == self.wet.vol.len();
        let (mut lifted, mut lifted_s) = (0.0f64, 0.0f64);
        let mut got = Pool::default();
        let pooled = pool.is_some();
        let mut asks: Vec<(usize, f32)> = Vec::new();
        let mut rows: Vec<usize> = Vec::with_capacity(y1 - y0);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * f.w + x;
                let v = self.wet.vol[i];
                if v <= 1e-6 { continue; }
                let (pad, c, _, press) = expo(f.ux(x), f.uy(y));
                let e = pad * c;
                if e <= 0.0 { continue; }
                let fl = if timed { reach_fluid(self.wet.clock.px[i].cure) } else { 1.0 };
                if fl <= 0.0 { continue; }
                let j = (y - by0) * bw + (x - bx0);
                let (reach, wick) = if e3 && press < 1.0 {
                    (SAG_UM * (0.25 + 1.5 * p * press) * (1.0 + DAMP_REACH * d), wick * press)
                } else { (reach, wick) };
                let near = ((surf[j] - (peaks[j] - reach)) / COAT_UM).clamp(0.0, v);
                let avail = near + wick * (v - near);
                let frac = if e3 { (1.0 - (-k * fl * pad).exp()) * c } else { 1.0 - (-k * fl * e).exp() };
                let hollow = 2.0 - near / v;
                let take = if e3 {
                    let h = SLOW_COATS * hollow / (1.0 + SLOW_DAMP * d);
                    (avail * frac * v / (v + h)).min(v)
                } else {
                    (avail * frac).min(v - STAIN_COATS * hollow)
                };
                if take > 0.0 { asks.push((i, take)); }
            }
            rows.push(asks.len());
        }
        let unit = (px_mm as f64).powi(2) * (COAT_UM as f64 / 1000.0);
        let w_mm = (rag.width * self.mm_per_unit) as f64;
        let cap = w_mm * w_mm * (CAP_UM as f64 / 1000.0);
        let scale = if e3 {
            let want = asks.iter().map(|a| a.1 as f64).sum::<f64>() * unit;
            let room = (1.0 - rag.load as f64).max(0.0) * cap;
            if want > room { (room / want) as f32 } else { 1.0 }
        } else { 1.0 };
        let mut k0 = 0;
        for &k1 in &rows {
            let (mut row, mut row_s) = (0.0f32, 0.0f32);
            for &(i, take) in &asks[k0..k1] {
                let take = take * scale;
                if take <= 0.0 { continue; }
                let layers = if self.engine >= crate::PIGMENT_MIXER && !self.wet.lat[i].layers.is_empty() {
                    let (below, top) = self.wet.lat[i].split_top(self.wet.vol[i], self.wet.hide[i], take, self.drain);
                    Some((Latent::from_layers(below), Latent::from_layers(top)))
                } else { None };
                let h = if let Some((_, (_, _, h))) = &layers {
                    if self.drain { crate::bristle::fluid_of(*h) } else { *h }
                } else if self.drain {
                    crate::bristle::take_from(&mut self.wet.hide[i], self.wet.vol[i], take)
                } else { self.wet.hide[i] };
                if pooled {
                    let l = layers.as_ref().map_or(&self.wet.lat[i], |(_, (_, lat, _))| lat);
                    if !l.parts.is_empty() { got.lat.add_parts(l, take); }
                    for q in 0..lat_len { got.lat[q] += l[q] * take; }
                    for q in 0..if self.drain { h.len() } else { 5 } { got.hide[q] += h[q] * take; }
                    if timed { got.cure += self.wet.clock.px[i].cure * take; }
                    got.vol += take;
                }
                let ts = self.rag_take(i, take);
                if let Some(((volume, lat, hide), _)) = layers {
                    (self.wet.vol[i], self.wet.lat[i], self.wet.hide[i]) = (volume, lat, hide);
                }
                got.solv += ts * COAT_UM;
                row_s += ts;
                row += take;
            }
            lifted += row as f64;
            lifted_s += row_s as f64;
            k0 = k1;
        }
        if let Some(pl) = pool.as_deref_mut() {
            let (laid, laid_s) = self.rag_smear(pl, &got, (x0, y0, x1, y1), touch, 0.25 * w_mm as f32, lat_len, &expo);
            lifted -= laid;
            lifted_s -= laid_s;
        }
        let mm3 = lifted * unit;
        rag.solvent_mm3 += lifted_s * unit;
        let (dl, ds) = ((mm3 / cap) as f32, (mm3 / (cap * FACES as f64)) as f32);
        rag.load = if pooled { (rag.load + dl).clamp(0.0, 1.0) } else { (rag.load + dl).min(1.0) };
        rag.soaked = if pooled { (rag.soaked + ds).clamp(0.0, 1.0) } else { (rag.soaked + ds).min(1.0) };
        mm3
    }

    #[allow(clippy::too_many_arguments)]
    fn rag_smear(&mut self, pl: &mut Pool, got: &Pool, px: (usize, usize, usize, usize), touch: Touch, quarter_mm: f32, lat_len: usize, expo: &impl Fn(f32, f32) -> (f32, f32, f32, f32)) -> (f64, f64) {
        let f = self.f;
        let (x0, y0, x1, y1) = px;
        let quarter = quarter_mm.max(1e-6);
        let smear = 1.0 - (1.0 - SMEAR).powf(touch.slip_mm / quarter);
        let left = (1.0 - SOAK).powf(touch.secs * pace::RAG_MM_S as f32 / quarter);
        let mut out = 0.0f32;
        if pl.vol > 1e-9 {
            let rate = smear * pl.vol / (((x1 - x0) * (y1 - y0)) as f32).max(1.0);
            let per_s = pl.solv / pl.vol;
            let mut bounds: Option<(usize, usize, usize, usize)> = None;
            for y in y0..y1 {
                for x in x0..x1 {
                    let (pad, _, rim, _) = expo(f.ux(x), f.uy(y));
                    let a = (rate * rim).min(pl.vol - out);
                    if pad <= 0.0 || rim <= 0.0 || a <= 0.0 { continue; }
                    self.rag_lay(y * f.w + x, a, pl, a * per_s);
                    out += a;
                    bounds = Some(match bounds {
                        None => (x, y, x + 1, y + 1),
                        Some((a0, b0, c0, d0)) => (a0.min(x), b0.min(y), c0.max(x + 1), d0.max(y + 1)),
                    });
                }
            }
            if let Some((a0, b0, c0, d0)) = bounds { self.wet.touch(a0, b0, c0, d0); }
        }
        let laid_s = if pl.vol > 1e-9 { out * pl.solv / pl.vol } else { 0.0 };
        pl.solv -= laid_s;
        pl.vol -= out;
        let v0 = pl.vol.max(0.0) * left;
        let t = v0 + got.vol;
        if t > 0.0 {
            pl.lat.scale_parts(v0);
            pl.lat.add_parts(&got.lat, 1.0);
            pl.lat.scale_parts(1.0 / t);
            for q in 0..lat_len { pl.lat[q] = (pl.lat[q] * v0 + got.lat[q]) / t; }
            for q in 0..pl.hide.len() { pl.hide[q] = (pl.hide[q] * v0 + got.hide[q]) / t; }
            pl.cure = (pl.cure * v0 + got.cure) / t;
        }
        pl.vol = t;
        pl.solv = pl.solv.max(0.0) * left + got.solv;
        (out as f64, (laid_s / COAT_UM) as f64)
    }

    fn rag_lay(&mut self, i: usize, v: f32, pl: &Pool, solv_um: f32) {
        let t = self.wet.vol[i] + v;
        let a = v / t;
        let lat_len = if self.engine >= crate::PIGMENT_MIXER { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        let l = &mut self.wet.lat[i];
        for k in 0..lat_len { l[k] += (pl.lat[k] - l[k]) * a; }
        l.blend_parts(&pl.lat, a);
        let hd = &mut self.wet.hide[i];
        let ph = if self.drain { crate::bristle::fluid_of(pl.hide) } else { pl.hide };
        for k in 0..hd.len() { hd[k] += (ph[k] - hd[k]) * a; }
        if self.wet.clock.px.len() == self.wet.vol.len() {
            let p = &mut self.wet.clock.px[i];
            p.cure = if t < 1e-5 { 0.0 } else { p.cure + (pl.cure - p.cure) * a };
        }
        self.wet.cover[i] = 1.0;
        self.wet.vol[i] = t;
        if self.drain && self.absorb_any {
            let hd = &mut self.wet.hide[i];
            let scatter = hd[0];
            self.wet.vol[i] = crate::bristle::ground_drain(&mut self.absorb[i], t, hd);
            if self.engine >= crate::PIGMENT_MIXER && scatter > 0.0 { self.wet.lat[i].concentrate(hd[0] / scatter); }
        }
        if solv_um > 0.0 && let Some(sv) = self.wet.solv.get_mut(i) { *sv += solv_um; }
    }

    pub fn rag_wipe(&mut self, rag: &mut Rag, pts: &[(f32, f32)], pressure: &[f32], seed: u64) -> f64 {
        self.rag_wipe_in(rag, pts, pressure, seed, None)
    }

    fn rag_wipe_in(&mut self, rag: &mut Rag, pts: &[(f32, f32)], pressure: &[f32], seed: u64, clip: Option<&Mask>) -> f64 {
        if pts.is_empty() { return 0.0; }
        let pr = |t: f32| match pressure.len() {
            0 => 0.5,
            1 => pressure[0],
            n => {
                let x = t.clamp(0.0, 1.0) * (n - 1) as f32;
                let i = (x as usize).min(n - 2);
                pressure[i] + (pressure[i + 1] - pressure[i]) * (x - i as f32)
            }
        };
        let len: f32 = pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
        if pts.len() == 1 || len < 1e-3 { return self.rag_blot(rag, pts[0].0, pts[0].1, pr(0.0), seed); }
        let mmu = self.mm_per_unit;
        self.tally.rag_stroke((len * mmu) as f64, (rag.width * mmu) as f64);
        let cs = rag.cloth_seed(seed);
        if self.engine >= 3 { return self.rag_wipe3(rag, pts, &pr, cs, clip); }
        let (w, r0) = (rag.width, 0.5 * rag.width);
        let step = 0.5 * r0;
        let (mut total, mut s_at) = (0.0, 0.0f32);
        for seg in pts.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy);
            if l < 1e-6 { continue; }
            let (tx, ty) = (dx / l, dy / l);
            let n = (l / step).ceil().max(1.0) as usize;
            for k in 0..n {
                let (l0, l1) = (l * k as f32 / n as f32, l * (k + 1) as f32 / n as f32);
                let sm = s_at + 0.5 * (l0 + l1);
                let wob = 2.0 * vn(sm / (2.5 * w), 0.5, cs ^ 0xA1) - 1.0;
                let side = 2.0 * vn(sm / (3.0 * w), 1.5, cs ^ 0xB2) - 1.0;
                let (r, off) = (r0 * (1.0 + 0.12 * wob), 0.06 * w * side);
                let (ax, ay, sl) = (a.0 + tx * l0, a.1 + ty * l0, l1 - l0);
                let bbox = (ax.min(ax + tx * sl) - r - 1.0, ay.min(ay + ty * sl) - r - 1.0, ax.max(ax + tx * sl) + r + 1.0, ay.max(ay + ty * sl) + r + 1.0);
                let s0 = s_at + l0;
                let touch = Touch { secs: sl * mmu / pace::RAG_MM_S as f32, slip_mm: sl * mmu };
                total += self.rag_contact(rag, bbox, pr(sm / len), touch, None, |x, y| {
                    let (qx, qy) = (x - ax, y - ay);
                    let (sp, d) = (qx * tx + qy * ty, qx * -ty + qy * tx - off);
                    let ad = d.abs();
                    if ad >= r { return (0.0, 0.0, 0.0, 0.0); }
                    let c = (r * r - d * d).sqrt();
                    let over = ((sp + c).min(sl) - (sp - c).max(0.0)).max(0.0);
                    if over <= 0.0 { return (0.0, 0.0, 0.0, 0.0); }
                    (over / (2.0 * r) * (1.0 - smoothstep(0.55 * r, r, ad)), cloth(d * mmu, (s0 + sp) * mmu, cs, None), 0.0, 1.0)
                });
            }
            s_at += l;
        }
        total
    }

    fn rag_pool(&self, rag: &Rag, busy_s: f64) -> Pool {
        let m = &rag.mobile;
        if m.mm3 <= 0.0 { return Pool::default(); }
        let mut dt = (self.now_min() - m.at_min) * 60.0;
        if self.hand_slice_secs().is_none() { dt += self.tally.secs - m.at_secs; }
        let dt = (dt - busy_s).max(0.0) as f32;
        let left = (1.0 - SOAK).powf(dt * pace::RAG_MM_S as f32 / (0.25 * rag.width * self.mm_per_unit).max(1e-6));
        let sunit = self.px_mm().powi(2) / 1000.0;
        Pool { vol: m.mm3 * left / (sunit * COAT_UM), lat: m.lat.clone(), hide: m.hide, cure: m.cure, solv: m.solv_mm3 * left / sunit }
    }

    fn rag_keep(&self, rag: &mut Rag, pl: &Pool) {
        let sunit = self.px_mm().powi(2) / 1000.0;
        let v = pl.vol.max(0.0);
        rag.mobile = if v > 0.0 {
            Mobile { mm3: v * sunit * COAT_UM, lat: pl.lat.clone(), hide: pl.hide, cure: pl.cure, solv_mm3: pl.solv.max(0.0) * sunit, at_min: self.now_min(), at_secs: self.tally.secs }
        } else { Mobile::default() };
    }

    fn rag_wipe3(&mut self, rag: &mut Rag, pts: &[(f32, f32)], pr: &dyn Fn(f32) -> f32, cs: u64, clip: Option<&Mask>) -> f64 {
        let (mmu, w, r0) = (self.mm_per_unit, rag.width, 0.5 * rag.width);
        let mut segs: Vec<Seg> = Vec::with_capacity(pts.len());
        let mut s = 0.0f32;
        for p in pts.windows(2) {
            let (dx, dy) = (p[1].0 - p[0].0, p[1].1 - p[0].1);
            let l = dx.hypot(dy);
            if l < 1e-6 { continue; }
            let t = (dx / l, dy / l);
            let mut side = (-t.1, t.0);
            if segs.last().is_some_and(|q| side.0 * q.side.0 + side.1 * q.side.1 < 0.0) { side = (-side.0, -side.1); }
            segs.push(Seg { a: p[0], t, l, s, side });
            s += l;
        }
        let len = s;
        if segs.is_empty() { return 0.0; }
        let n = (len / (0.5 * r0)).ceil().max(1.0) as usize;
        let sl = len / n as f32;
        let touch = Touch { secs: sl * mmu / pace::RAG_MM_S as f32, slip_mm: sl * mmu };
        let keep = self.rag_lift;
        let mut pool = if keep { Pool::default() } else { self.rag_pool(rag, (len * mmu) as f64 / pace::RAG_MM_S) };
        let (mut total, mut first) = (0.0, 0usize);
        let mut pieces: Vec<Seg> = Vec::with_capacity(4);
        for k in 0..n {
            let s0 = len * k as f32 / n as f32;
            let s1 = if k + 1 == n { len } else { len * (k + 1) as f32 / n as f32 };
            let sm = 0.5 * (s0 + s1);
            let wob = 0.65 * (2.0 * vn(sm / (2.5 * w), 0.5, cs ^ 0xA1) - 1.0) + 0.35 * (2.0 * vn(sm / (0.7 * w), 2.5, cs ^ 0xA7) - 1.0);
            let side = 0.65 * (2.0 * vn(sm / (3.0 * w), 1.5, cs ^ 0xB2) - 1.0) + 0.35 * (2.0 * vn(sm / (0.7 * w), 3.5, cs ^ 0xB8) - 1.0);
            let (r, off, p) = (r0 * (1.0 + WANDER_W * wob), WANDER_OFF * w * side, pr(sm / len));
            while first + 1 < segs.len() && segs[first].s + segs[first].l <= s0 { first += 1; }
            pieces.clear();
            for g in &segs[first..] {
                if g.s >= s1 { break; }
                let (u0, u1) = ((s0 - g.s).max(0.0), (s1 - g.s).min(g.l));
                if u1 > u0 {
                    pieces.push(Seg { a: (g.a.0 + g.t.0 * u0, g.a.1 + g.t.1 * u0), l: u1 - u0, s: g.s + u0, ..*g });
                }
            }
            if pieces.is_empty() { continue; }
            let (nx, ny) = pieces.iter().fold((0.0f32, 0.0f32), |(ax, ay), q| (ax + q.side.0 * q.l, ay + q.side.1 * q.l));
            let nl = nx.hypot(ny);
            let (nx, ny) = if nl > 1e-6 { (nx / nl, ny / nl) } else { pieces[0].side };
            let mut bbox = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in &mut pieces {
                q.a = (q.a.0 + off * nx, q.a.1 + off * ny);
                let (ex, ey) = (q.a.0 + q.t.0 * q.l, q.a.1 + q.t.1 * q.l);
                bbox = (bbox.0.min(q.a.0.min(ex) - r - 1.0), bbox.1.min(q.a.1.min(ey) - r - 1.0), bbox.2.max(q.a.0.max(ex) + r + 1.0), bbox.3.max(q.a.1.max(ey) + r + 1.0));
            }
            let pc = &pieces;
            total += self.rag_contact(rag, bbox, p, touch, (!keep).then_some(&mut pool), |x, y| {
                let e = pad3(pc, x, y, r, len, p, mmu, cs);
                match clip {
                    Some(m) => (e.0 * m.sample(x, y).clamp(0.0, 1.0), e.1, e.2, e.3),
                    None => e,
                }
            });
        }
        if !keep { self.rag_keep(rag, &pool); }
        total
    }

    pub fn rag_blot(&mut self, rag: &mut Rag, x: f32, y: f32, pressure: f32, seed: u64) -> f64 {
        self.tally.rag_blot();
        let cs = rag.cloth_seed(seed);
        let (mmu, r0) = (self.mm_per_unit, 0.5 * rag.width);
        let (st, ct) = (hash2(1, 2, cs) * std::f32::consts::TAU).sin_cos();
        let bbox = (x - 1.2 * r0 - 1.0, y - 1.2 * r0 - 1.0, x + 1.2 * r0 + 1.0, y + 1.2 * r0 + 1.0);
        let e3 = self.engine >= 3;
        let touch = Touch { secs: pace::BLOT_PRESS as f32, slip_mm: 0.0 };
        let mut pool = (e3 && !self.rag_lift).then(|| self.rag_pool(rag, pace::BLOT_PRESS));
        let got = self.rag_contact(rag, bbox, pressure, touch, pool.as_mut(), |px, py| {
            let (qx, qy) = (px - x, py - y);
            let d = qx.hypot(qy);
            let ang = qy.atan2(qx);
            let r = r0 * (1.0 + 0.18 * (2.0 * vn(3.0 * (ang.cos() + 1.0), 3.0 * (ang.sin() + 1.0), cs ^ 0xC3) - 1.0));
            if d >= r { return (0.0, 0.0, 0.0, 0.0); }
            let (u, v) = (qx * ct + qy * st, -qx * st + qy * ct);
            (BLOT * (1.0 - smoothstep(0.5 * r, r, d)), cloth(u * mmu, v * mmu * (SHIFT_MM / CREASE_MM), cs, e3.then_some(pressure)), 0.0, 1.0)
        });
        if let Some(pl) = &pool { self.rag_keep(rag, pl); }
        got
    }

    pub fn rag_region(&mut self, rag: &mut Rag, m: &Mask, o: &RagPass) -> (usize, usize) {
        self.check_mask(m);
        let mut rng = Rng::new(o.seed ^ 0x7A6E_0000);
        let (mut n, mut full) = (0, 0);
        for pass in 0..o.passes.max(1) {
            let ang = o.angle + if pass == 0 { 0.0 } else { rng.range(-0.18, 0.18) };
            let plan = plan_region(m, rag.width, ang, if pass % 2 == 1 { 0.5 } else { 0.0 }, o.graded, &mut rng);
            for (k, pts) in plan.iter().enumerate() {
                if o.refold.is_some_and(|lim| rag.load > lim) { rag.refold(&mut self.tally); }
                let p = (o.pressure * (1.0 + 0.1 * rng.normal())).clamp(0.0, 1.0);
                let prof = [p * rng.range(0.8, 0.95), p, p * rng.range(0.85, 1.0)];
                full += usize::from(rag.load >= FULL);
                self.rag_wipe_in(rag, pts, &prof, o.seed.wrapping_add(((pass as u64) << 32) | k as u64), self.rag_lift.then_some(m));
                n += 1;
                if let Some(slice) = self.hand_slice_secs() {
                    let owed = self.hand_owed_secs();
                    if owed >= slice { self.hand_pass(owed); }
                }
            }
        }
        (n, full)
    }
}

pub fn plan_region(m: &Mask, w: f32, ang: f32, shift: f32, graded: bool, rng: &mut Rng) -> Vec<Vec<(f32, f32)>> {
    let f = m.f;
    let cut = if graded { 0.5 * m.data.iter().fold(0.0f32, |a, &v| a.max(v)).min(1.0) } else { 0.5 };
    if cut <= 0.0 { return Vec::new(); }
    let (s, c) = ang.sin_cos();
    let (mut umin, mut umax, mut vmin, mut vmax) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    let stride = ((0.1 * w * f.scale) as usize).max(1);
    for py in (0..f.h).step_by(stride) {
        for px in (0..f.w).step_by(stride) {
            if m.data[py * f.w + px] >= cut {
                let (x, y) = (f.ux(px), f.uy(py));
                let (u, v) = (x * c + y * s, -x * s + y * c);
                (umin, umax, vmin, vmax) = (umin.min(u), umax.max(u), vmin.min(v), vmax.max(v));
            }
        }
    }
    let mut out = Vec::new();
    if umin > umax { return out; }
    let (gap, du, narrow) = (0.6 * w, 0.125 * w, vmax - vmin < 0.6 * w);
    let at = |u: f32, v: f32| (u * c - v * s, u * s + v * c);
    let mut v = if narrow { 0.5 * (vmin + vmax) } else { vmin + 0.3 * w + shift * gap };
    let mut row = 0usize;
    while (narrow && row == 0) || (!narrow && v <= vmax - 0.2 * w) {
        let (mut runs, mut start, mut u) = (Vec::new(), None::<f32>, umin - du);
        while u <= umax + du {
            let (x, y) = at(u, v);
            match (m.sample(x, y) >= cut, start) {
                (true, None) => start = Some(u),
                (false, Some(a)) => { runs.push((a, u - du)); start = None; }
                _ => {}
            }
            u += du;
        }
        if let Some(a) = start { runs.push((a, umax)); }
        let back = row % 2 == 1;
        if back { runs.reverse(); }
        for (a, b) in runs {
            let (mut ua, mut ub) = (a + w * rng.range(0.2, 0.4), b - w * rng.range(0.2, 0.4));
            if ub - ua < 0.2 * w {
                let mid = 0.5 * (a + b);
                (ua, ub) = (mid - 0.1 * w, mid + 0.1 * w);
            }
            let (tilt, bow, vv) = (rng.range(-0.06, 0.06), w * rng.range(-0.08, 0.08), v + w * 0.08 * rng.normal());
            let k = ((ub - ua) / w).ceil().clamp(2.0, 12.0) as usize;
            let mut pts: Vec<(f32, f32)> = (0..=k).map(|j| {
                let t = j as f32 / k as f32;
                at(ua + (ub - ua) * t, vv + (t - 0.5) * (ub - ua) * tilt + bow * 4.0 * t * (1.0 - t))
            }).collect();
            if back { pts.reverse(); }
            out.push(pts);
        }
        v += gap * (1.0 + 0.15 * rng.normal()).clamp(0.7, 1.3);
        row += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{hex, luminance};
    use crate::wet::OIL_VOLUME;
    use crate::{Knife, Paint};

    fn dark_wet(lift: bool, xs: &[f32]) -> Canvas {
        let mut c = Canvas::new(400, 1.0, hex("#e8e0d0")).with_engine(crate::engine7::ENGINE).with_rag_lift(lift);
        let mut k = Knife::new(120.0);
        for &x in xs {
            k.load(Paint::body(hex("#1c2430")), 1.0);
            c.knife(&mut k, &[(x, 200.0), (x, 800.0)], (0.45, 0.45), Some(0.0), true, 0.1);
        }
        c
    }

    fn film(c: &Canvas, b: (f32, f32, f32, f32)) -> (Vec<f32>, f32) {
        let (w, s) = (c.f.w, c.f.scale);
        let px = |u: f32| (u * s) as usize;
        let seen = c.seen();
        let ix: Vec<usize> = (px(b.1)..px(b.3)).flat_map(|y| (px(b.0)..px(b.2)).map(move |x| y * w + x)).collect();
        let lum = ix.iter().map(|&i| luminance(seen[i])).sum::<f32>() / ix.len() as f32;
        (ix.iter().map(|&i| c.wet.vol[i].max(0.0) * COAT_UM).collect(), lum)
    }

    #[test]
    fn a_wipe_lifts_a_wet_passage_and_lays_none_of_it_further_along() {
        for lift in [true, false] {
            let mut c = dark_wet(lift, &[330.0, 430.0]);
            let (f0, l0) = film(&c, (330.0, 480.0, 430.0, 520.0));
            let (_, ground) = film(&c, (560.0, 440.0, 860.0, 560.0));
            let mut r = Rag::new(80.0, 7);
            let now = c.now_min();
            r.dip(0.5, now, c.tally_mut());
            c.rag_wipe(&mut r, &[(250.0, 500.0), (900.0, 500.0)], &[0.6], 11);
            let (f1, l1) = film(&c, (330.0, 480.0, 430.0, 520.0));
            let (fb, _) = film(&c, (560.0, 440.0, 860.0, 560.0));
            let laid = fb.iter().sum::<f32>() / fb.len() as f32;
            if lift {
                assert!(f1.iter().sum::<f32>() < 0.3 * f0.iter().sum::<f32>());
                assert!(l1 - l0 > 0.5 * (ground - l0));
                assert_eq!(laid, 0.0);
            } else {
                assert!(laid > 0.0);
            }
        }
    }

    #[test]
    fn a_mask_wipe_lifts_nothing_outside_its_mask() {
        for lift in [true, false] {
            let mut c = dark_wet(lift, &[260.0, 360.0, 460.0, 560.0, 660.0, 740.0]);
            let m = Mask::from_fn(c.frame(), |x, y| if (400.0..600.0).contains(&x) && (400.0..600.0).contains(&y) { 1.0 } else { 0.0 });
            let (f0, _) = film(&c, (330.0, 330.0, 670.0, 670.0));
            let (i0, _) = film(&c, (420.0, 420.0, 580.0, 580.0));
            let mut r = Rag::new(60.0, 3);
            c.rag_region(&mut r, &m, &RagPass { pressure: 0.6, angle: 0.0, passes: 1, refold: Some(0.5), seed: 5, graded: false });
            let (f1, _) = film(&c, (330.0, 330.0, 670.0, 670.0));
            let (i1, _) = film(&c, (420.0, 420.0, 580.0, 580.0));
            let (w, s) = (((670.0 - 330.0) * c.f.scale) as usize, c.f.scale);
            let moved: f32 = (0..f0.len()).filter(|&k| {
                let (x, y) = (330.0 + ((k % w) as f32 + 0.5) / s, 330.0 + ((k / w) as f32 + 0.5) / s);
                !(400.0..600.0).contains(&x) || !(400.0..600.0).contains(&y)
            }).map(|k| (f1[k] - f0[k]).abs()).sum();
            assert!(i1.iter().sum::<f32>() < 0.5 * i0.iter().sum::<f32>());
            if lift { assert_eq!(moved, 0.0); } else { assert!(moved > 0.0); }
        }
    }

    #[test]
    fn a_rag_lifts_fluid_oil_first_from_a_retained_layer() {
        let mut c = Canvas::new(2, 1.0, [0.3; 3]).with_engine(9).with_drain(true);
        let (base, top) = (Paint::body([0.01; 3]), Paint::body([1.0; 3]));
        let (mut below, mut above) = (base.prop(), top.prop());
        (below[4], below[6], below[7]) = (0.4, 0.4, 1.0);
        (above[4], above[6], above[7]) = (0.7, 0.4, 0.5);
        let (vol, lat, hide) = Latent::from_layers(vec![
            crate::wet::Layer { share: 0.6, lat: base.latent(), hide: below },
            crate::wet::Layer { share: 0.4, lat: top.latent(), hide: above },
        ]);
        c.wet.vol.fill(vol);
        c.wet.lat.fill(lat);
        c.wet.hide.fill(hide);
        let mut rag = Rag::new(1000.0, 2);
        assert!(c.rag_contact(&mut rag, (0.0, 0.0, 1000.0, 1000.0), 0.5, Touch { secs: 1.0, slip_mm: 0.0 }, None, |_, _| (0.02, 1.0, 0.0, 0.0)) > 0.0);
        for i in 0..c.wet.vol.len() {
            let take = vol - c.wet.vol[i];
            assert!(take > 0.0 && take < 0.2);
            assert!((c.wet.vol[i] * c.wet.hide[i][4] - (0.52 - take)).abs() < 1e-6);
            assert!((c.wet.vol[i] * c.wet.hide[i][7] - 0.8).abs() < 1e-6);
        }
    }

    #[test]
    fn a_drained_rag_smear_conserves_integrated_scattering() {
        let mut c = Canvas::new(2, 1.0, [0.3; 3]).with_engine(5).with_drain(true);
        c.ground_finish(1.0);
        let pl = Pool { hide: [1.0, 0.6, 1.0, 0.0, 1.0, 0.7, 0.4, 0.0, 0.5, 0.0], ..Pool::default() };
        let mut mass = 0.0;
        for v in [1.0, 0.2, 0.4] {
            c.rag_lay(0, v, &pl, 0.0);
            mass += v * pl.hide[0];
            assert!((c.wet.vol[0] * c.wet.hide[0][0] - mass).abs() < 1e-6);
        }
        assert!(c.wet.vol[0] < 1.6);
    }

    #[test]
    fn an_absorbent_ground_drains_a_rag_smear_with_the_drain_switch() {
        for drain in [false, true] {
            let mut c = Canvas::new(240, 1.0, [0.3, 0.2, 0.1]).with_engine(5).with_drain(drain);
            c.ground_finish(1.0);
            for i in 0..c.wet.vol.len() {
                if i % 240 < 120 {
                    c.wet.vol[i] = 0.8;
                    c.wet.hide[i] = [0.8, 0.6, 1.0, 0.0, 1.0, 0.7, 0.4, 0.0, OIL_VOLUME, 0.0];
                    *c.wet.lat[i] = crate::mixer::encode(&[0.3, 0.2, 0.1]);
                    c.absorb[i] = 0.0;
                }
            }
            let mut rag = Rag::new(50.0, 2);
            assert!(c.rag_wipe(&mut rag, &[(100.0, 200.0), (900.0, 200.0)], &[0.8], 19) > 0.0);
            let mut laid = 0;
            for (i, (&v, h)) in c.wet.vol.iter().zip(&c.wet.hide).enumerate() {
                if i % 240 >= 130 && v > 1e-5 {
                    laid += 1;
                    if drain {
                        assert!(h[4] < 1.0 - 1e-3 && h[4] >= 0.4 - 1e-4 && h[7] > 1e-3 && (h[1] - 0.6).abs() < 1e-5);
                    } else {
                        assert!((h[4] - 1.0).abs() < 1e-5 && (h[1] - 0.6).abs() < 1e-5);
                    }
                }
            }
            assert!(laid > 0);
            for (i, h) in c.wet.hide.iter().enumerate() {
                if i % 240 < 96 && c.wet.vol[i] > 1e-5 {
                    assert!((h[4] - 1.0).abs() < 1e-5 && h[7] == 0.0);
                }
            }
        }
    }
}
