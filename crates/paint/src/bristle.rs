//! Simulated bristle brushes, touches, spatter, and painting knives.

use crate::canvas::Canvas;
use crate::mask::Mask;
use crate::path::densify;
use crate::rng::Rng;
use crate::smoothstep;
use crate::surface::COAT_UM;
use crate::wet::{LAT, Latent, Paint, Prop, mix_into};

pub(crate) const TOOTH_UM: f32 = 60.0;
pub(crate) const WET_REACH: f32 = 0.5;
pub(crate) const BRUSH_SKIM_COATS: f32 = 0.25;
pub(crate) const P_FULL: f32 = 0.85;
pub(crate) const FEED_WIDTHS: f32 = 2.0;
pub(crate) const ROOT_MAX: f32 = 1.2;
pub(crate) const LEN_MAX: f32 = 1.6;
pub(crate) const GHOST_TOUCH: f32 = 0.8;
pub(crate) const FINE_RB: f32 = 0.02;
pub(crate) const OIL_SHARE: f32 = 0.4;
const TOUCH_FILM: f32 = 1.0;
const TOUCH_STEPS: usize = 4;
const PRESS_IN_UM: f32 = 60.0;
const FLEX_MM: f32 = 4.0;
const SKIM_COATS: f32 = 0.25;

pub(crate) type Rect = (usize, usize, usize, usize);
pub(crate) type Bounds = Option<(usize, usize, usize, usize)>;

pub(crate) fn grow(b: &mut Bounds, x0: usize, y0: usize, x1: usize, y1: usize) {
    *b = Some(match *b { None => (x0, y0, x1, y1), Some((a, c, d, e)) => (a.min(x0), c.min(y0), d.max(x1), e.max(y1)) });
}

pub(crate) fn contact_level(height: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    use rayon::prelude::*;
    let rm = (3 * r).div_ceil(2).max(1);
    let rows = |src: &[f32], w: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; src.len()];
        out.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(o, s)| running_median(s, rm, o));
        out
    };
    let t = transpose(&rows(height, w), w, h);
    let m = transpose(&rows(&t, h), h, w);
    crate::surface::box_blur(&m, w, h, (r / 3).max(1))
}

pub(crate) fn running_median(s: &[f32], r: usize, out: &mut [f32]) {
    let n = s.len();
    let at = |i: isize| s[i.clamp(0, n as isize - 1) as usize];
    let mut win: Vec<f32> = (-(r as isize)..=r as isize).map(at).collect();
    win.sort_by(f32::total_cmp);
    for (i, o) in out.iter_mut().enumerate() {
        *o = win[r];
        let (gone, come) = (at(i as isize - r as isize), at(i as isize + r as isize + 1));
        if gone.to_bits() == come.to_bits() { continue; }
        let from = win.partition_point(|v| v.total_cmp(&gone).is_lt());
        let to = win.partition_point(|v| v.total_cmp(&come).is_lt());
        let to = if to > from { to - 1 } else { to };
        if from < to { win.copy_within(from + 1..=to, from); } else if to < from { win.copy_within(to..from, to + 1); }
        win[to] = come;
    }
}

fn transpose(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    use rayon::prelude::*;
    let mut dst = vec![0.0; w * h];
    dst.par_chunks_mut(h).enumerate().for_each(|(x, col)| { for (y, c) in col.iter_mut().enumerate() { *c = src[y * w + x]; } });
    dst
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub enum Kind { Round, Flat, Filbert, Fan, Rigger, Blender }

#[derive(Clone, Debug)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Tool {
    pub kind: Kind, pub width: f32, pub bristles: usize, pub length: f32, pub stiffness: f32,
    pub hair: f32, pub run: f32, pub lay: f32, pub pickup: f32, pub push: f32,
    pub splay: f32, pub ragged: f32, pub point: f32,
}

impl Tool {
    fn base(kind: Kind, width: f32) -> Self {
        Tool { kind, width, bristles: 80, length: width * 0.7, stiffness: 0.4, hair: 1.3, run: 40.0 + 6.0 * width, lay: 1.0, pickup: 0.12, push: 0.1, splay: 0.3, ragged: 0.25, point: 0.0 }
    }
    pub fn round_sable(width: f32) -> Self { Tool { stiffness: 0.2, pickup: 0.1, push: 0.05, splay: 0.45, ragged: 0.15, ..Self::base(Kind::Round, width) } }
    pub fn hog_flat(width: f32) -> Self { Tool { bristles: 140, length: width * 0.5, stiffness: 0.85, hair: 1.1, run: 25.0 + 4.0 * width, lay: 1.4, pickup: 0.2, push: 0.3, splay: 0.12, ragged: 0.45, ..Self::base(Kind::Flat, width) } }
    pub fn filbert(width: f32) -> Self { Tool { bristles: 120, stiffness: 0.6, lay: 1.2, pickup: 0.18, push: 0.18, ragged: 0.3, ..Self::base(Kind::Filbert, width) } }
    pub fn fan(width: f32) -> Self { Tool { bristles: 36, hair: 0.6, stiffness: 0.5, lay: 0.7, pickup: 0.1, push: 0.08, splay: 0.2, ragged: 0.5, ..Self::base(Kind::Fan, width) } }
    pub fn rigger(width: f32) -> Self { Tool { bristles: 14, length: width * 5.0, stiffness: 0.08, hair: 1.4, run: 250.0, lay: 1.0, pickup: 0.04, push: 0.02, splay: 0.6, ragged: 0.1, ..Self::base(Kind::Rigger, width) } }
    pub fn badger(width: f32) -> Self { Tool { bristles: 160, length: width * 0.6, stiffness: 0.15, lay: 0.0, run: 30.0, pickup: 0.3, push: 0.04, splay: 0.5, ragged: 0.2, ..Self::base(Kind::Blender, width) } }
    pub fn stippler(width: f32) -> Self { Tool { bristles: 36, length: width * 0.8, stiffness: 0.3, hair: 1.2, lay: 0.9, pickup: 0.12, push: 0.02, splay: 0.4, ragged: 0.2, ..Self::base(Kind::Round, width) } }

    pub fn validate(&self) -> Result<(), String> {
        let finite = [("width", self.width), ("length", self.length), ("stiffness", self.stiffness), ("hair", self.hair), ("run", self.run), ("lay", self.lay), ("pickup", self.pickup), ("push", self.push), ("splay", self.splay), ("ragged", self.ragged), ("point", self.point)];
        if let Some((k, v)) = finite.iter().find(|(_, v)| !v.is_finite()) { return Err(format!("tool {k} = {v} is not finite")); }
        let checks = [
            ("width > 0", self.width > 0.0), ("bristles >= 1", self.bristles >= 1), ("length >= 0", self.length >= 0.0),
            ("stiffness in 0..=1", (0.0..=1.0).contains(&self.stiffness)), ("hair > 0", self.hair > 0.0), ("run > 0", self.run > 0.0),
            ("lay >= 0", self.lay >= 0.0), ("pickup in 0..=1", (0.0..=1.0).contains(&self.pickup)), ("push in 0..=1", (0.0..=1.0).contains(&self.push)),
            ("splay >= 0", self.splay >= 0.0), ("ragged >= 0", self.ragged >= 0.0), ("point in 0..=1", (0.0..=1.0).contains(&self.point)),
        ];
        match checks.iter().find(|(_, ok)| !ok) { Some((rule, _)) => Err(format!("invalid tool: want {rule} ({self:?})")), None => Ok(()) }
    }
    #[track_caller] pub(crate) fn assert_valid(&self) { if let Err(e) = self.validate() { panic!("{e}"); } }

    pub fn mark_width(&self, p: f32) -> f32 {
        let p = p.clamp(0.0, 1.0);
        let half = self.width * 0.5 * (0.45 + 0.55 * p) * (1.0 + self.splay * (p - 0.5)) * cone(self, p, 1.0);
        let rho = if self.point > 0.0 { lerp_f(1.0, (p / P_FULL).min(1.0).sqrt(), self.point) } else { 1.0 };
        (2.0 * half * rho).max(2.0 * self.hair_radius())
    }
    pub fn pressure_for(&self, width: f32) -> f32 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..30 { let m = 0.5 * (lo + hi); if self.mark_width(m) < width { lo = m; } else { hi = m; } }
        0.5 * (lo + hi)
    }
    pub(crate) fn hair_radius(&self) -> f32 {
        let across = match self.kind { Kind::Flat => 0.36, Kind::Filbert => 0.6, Kind::Fan => 0.12, _ => 1.0 };
        let area = self.width * 0.5 * self.width * 0.5 * across * std::f32::consts::PI;
        (area / (self.bristles as f32 * std::f32::consts::PI)).sqrt() * self.hair
    }
}

#[derive(Clone)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub(crate) struct Bristle {
    pub(crate) rx: f32, pub(crate) ry: f32, pub(crate) len: f32, pub(crate) thresh: f32,
    pub(crate) bend: (f32, f32), pub(crate) seed: u64, pub(crate) prev: [Option<(f32, f32)>; 2],
    pub(crate) vol: f32, pub(crate) lat: Latent, pub(crate) hide: Prop, pub(crate) cure: f32, pub(crate) solvent: f32,
}

#[derive(Clone)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Held {
    pub tool: Tool,
    pub(crate) bristles: Vec<Bristle>,
    shows_solvent: bool,
    shows_oil: bool,
    shows_packing: bool,
    #[cfg_attr(feature = "replay-effects", serde(skip))]
    volume_latent: bool,
    pub pastel_mg: f32,
}

struct BristleText<'a>(&'a Bristle, bool, bool, bool);
impl std::fmt::Debug for BristleText<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let b = self.0;
        let hide: &[f32] = if self.3 { &b.hide } else if self.2 { &b.hide[..5] } else { &b.hide[..3] };
        let mut d = f.debug_struct("Bristle");
        d.field("rx", &b.rx).field("ry", &b.ry).field("len", &b.len).field("thresh", &b.thresh)
            .field("bend", &b.bend).field("seed", &b.seed).field("prev", &b.prev).field("vol", &b.vol)
            .field("lat", &b.lat).field("hide", &hide).field("cure", &b.cure);
        if self.1 { d.field("solvent", &b.solvent); }
        d.finish()
    }
}
impl std::fmt::Debug for Bristle { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { BristleText(self, true, true, true).fmt(f) } }
impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct List<'a>(&'a [Bristle], bool, bool, bool);
        impl std::fmt::Debug for List<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_list().entries(self.0.iter().map(|b| BristleText(b, self.1, self.2, self.3))).finish()
            }
        }
        let mut d = f.debug_struct("Held");
        d.field("tool", &self.tool).field("bristles", &List(&self.bristles, self.shows_solvent, self.shows_oil, self.shows_packing));
        if self.pastel_mg > 0.0 { d.field("pastel_mg", &self.pastel_mg); }
        d.finish()
    }
}

impl Held {
    pub fn new(tool: Tool, seed: u64) -> Self {
        let (mut rng, n, golden) = (Rng::new(seed), tool.bristles.max(1), std::f32::consts::PI * (3.0 - 5f32.sqrt()));
        let bristles = (0..n).map(|i| {
            let t = (i as f32 + 0.5) / n as f32;
            let (rx, ry) = match tool.kind {
                Kind::Round | Kind::Rigger | Kind::Blender => { let (r, a) = (t.sqrt(), i as f32 * golden); (r * a.cos(), r * a.sin()) }
                Kind::Filbert => { let (r, a) = (t.sqrt(), i as f32 * golden); (r * a.cos(), r * a.sin() * 0.3) }
                Kind::Flat => (rng.range(-1.0, 1.0), rng.range(-0.18, 0.18)),
                Kind::Fan => { let a = rng.range(-0.95, 0.95); (a.sin(), (a.cos() - 1.0) * 0.35 + rng.range(-0.04, 0.04)) }
            };
            let (rx, ry) = ((rx + rng.normal() * 0.02).clamp(-ROOT_MAX, ROOT_MAX), (ry + rng.normal() * 0.02).clamp(-ROOT_MAX, ROOT_MAX));
            let len = (1.0 + rng.normal() * 0.15 * tool.ragged).clamp(0.4, LEN_MAX);
            let noise = tool.ragged * rng.f().powf(1.5) * 0.55;
            let blunt = noise + match tool.kind { Kind::Round | Kind::Rigger => 0.6 * (rx * rx + ry * ry), Kind::Filbert => 0.3 * (rx * rx + ry * ry / 0.09), _ => 0.0 };
            let thresh = if tool.point > 0.0 { let r2 = rx * rx + ry * ry; lerp_f(blunt, P_FULL * r2 + noise * r2.sqrt() * 0.5, tool.point) } else { blunt };
            Bristle {
                rx, ry, len, thresh, bend: (0.0, 0.0), seed: i as u64 * 7919 + seed, prev: [None, None], vol: 0.0,
                lat: Latent::default(), hide: [0.5, 0.5, 1.0, 0.0, 1.0, crate::wet::PACKED_OIL, crate::wet::DRAINED_FLOOR, 0.0, crate::wet::OIL_VOLUME, 0.0],
                cure: 0.0, solvent: 0.0,
            }
        }).collect();
        Held { tool, bristles, shows_solvent: false, shows_oil: false, shows_packing: false, volume_latent: false, pastel_mg: 0.0 }
    }

    pub fn with_engine(mut self, v: u32) -> Self { self.shows_solvent = v >= 3; self.shows_oil = v >= 4; self.volume_latent = v >= crate::PIGMENT_MIXER; self }
    pub fn with_packing(mut self, on: bool) -> Self { self.shows_packing = on; self }
    pub(crate) fn full(&self) -> f32 { self.tool.lay.max(0.3) * 2.0 * self.tool.hair_radius() * self.tool.run / (self.tool.hair * self.tool.hair) }
    pub(crate) fn holds_solvent(&self) -> bool { self.bristles.iter().any(|b| b.solvent > 0.0) }

    pub fn load(&mut self, paint: Paint, amount: f32) { self.load_part(paint, amount, &Part::ALL); }

    pub fn load_part(&mut self, paint: Paint, amount: f32, part: &Part) {
        let paint = if self.volume_latent { paint.with_engine(crate::PIGMENT_MIXER) } else { paint };
        let (lat, full, prop, t) = (paint.latent(), self.full(), paint.prop(), paint.thinner);
        for (i, b) in self.bristles.iter_mut().enumerate() {
            let w = part.weight(b.rx, i);
            if w <= 0.0 { continue; }
            let k = (0.75 + 0.5 * crate::rng::hash2(i as i64, 17, 3)) * w;
            let v = amount * full * k;
            if t > 0.0 {
                let vp = v * (1.0 - t);
                b.cure = mix_cure(b.cure, b.vol, 0.0, vp);
                mix_into(&mut b.vol, &mut b.lat, &mut b.hide, vp, &lat, prop);
                b.solvent += v * t;
            } else {
                b.cure = mix_cure(b.cure, b.vol, 0.0, v);
                mix_into(&mut b.vol, &mut b.lat, &mut b.hide, v, &lat, prop);
            }
        }
    }

    pub fn wipe(&mut self, frac: f32) {
        let keep = 1.0 - frac.clamp(0.0, 1.0);
        self.pastel_mg *= keep;
        for b in &mut self.bristles { b.vol *= keep; b.solvent *= keep; }
    }
    pub fn reload(&mut self, paint: Paint, amount: f32) { self.wipe(0.85); self.load(paint, amount); }
    pub fn fullness(&self) -> f32 { self.bristles.iter().map(|b| b.vol + b.solvent).sum::<f32>() / (self.full() * self.bristles.len() as f32) }
    pub fn carried(&self) -> (f64, f64) { self.bristles.iter().fold((0.0, 0.0), |(p, s), b| (p + b.vol as f64, s + b.solvent as f64)) }
    pub fn carried_parts(&self) -> Vec<(usize, f32)> {
        let (mut paint, mut vol) = (Latent::default(), 0.0);
        for b in &self.bristles { if b.vol > 0.0 { paint.add_parts(&b.lat, b.vol); vol += b.vol; } }
        paint.scale_parts(1.0 / vol.max(1e-9));
        paint.parts
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part { pub side: f32, pub share: f32, pub streak: f32, pub seed: u64 }
impl Part {
    pub const ALL: Part = Part { side: 0.0, share: 1.0, streak: 0.0, seed: 0 };
    pub fn weight(&self, rx: f32, i: usize) -> f32 {
        let mut w = 1.0;
        if self.side != 0.0 && self.share < 1.0 {
            let lo = 1.0 - self.share.clamp(0.0, 1.0);
            w *= smoothstep(lo - 0.08, lo + 0.08, (rx * self.side.signum() + 1.0) * 0.5);
        }
        if self.streak > 0.0 {
            let u = (rx + 1.0) * 3.5;
            let (b0, f, s) = (u.floor(), u - u.floor(), self.seed);
            let a = crate::rng::hash2(b0 as i64, 91, s);
            let band = a + (crate::rng::hash2(b0 as i64 + 1, 91, s) - a) * smoothstep(0.0, 1.0, f);
            let n = 0.75 * band + 0.25 * crate::rng::hash2(i as i64, 92, s);
            let st = self.streak.clamp(0.0, 1.0);
            w *= (1.0 - st) + st * (3.3 * n * n);
        }
        w.max(0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Orient { Across, Along, Fixed(f32) }

#[derive(Clone, Debug)]
pub struct Gesture {
    pub pts: Vec<(f32, f32)>, pub pressure: (f32, f32), pub orient: Orient,
    pub attack: f32, pub release: f32, pub shake: f32, pub swell: Vec<f32>,
}

impl Gesture {
    pub fn new(pts: Vec<(f32, f32)>) -> Self { Gesture { pts, pressure: (0.8, 0.8), orient: Orient::Across, attack: 0.08, release: 0.15, shake: 1.0, swell: Vec::new() } }
    pub fn line(a: (f32, f32), b: (f32, f32)) -> Self { Self::new(vec![a, b]) }
    pub fn shake(mut self, k: f32) -> Self { self.shake = k; self }
    pub fn pressure(mut self, a: f32, b: f32) -> Self { self.pressure = (a, b); self }
    pub fn orient(mut self, o: Orient) -> Self { self.orient = o; self }
    pub fn ramps(mut self, attack: f32, release: f32) -> Self { self.attack = attack; self.release = release; self }
    pub fn swell(mut self, knots: Vec<f32>) -> Self { self.swell = knots; self }
    pub(crate) fn pressure_at(&self, u: f32) -> f32 {
        let swell = match self.swell.len() {
            0 => 1.0, 1 => self.swell[0],
            n => { let t = u.clamp(0.0, 1.0) * (n - 1) as f32; let i = (t as usize).min(n - 2); self.swell[i] + (self.swell[i + 1] - self.swell[i]) * smoothstep(0.0, 1.0, t - i as f32) }
        };
        let base = (self.pressure.0 + (self.pressure.1 - self.pressure.0) * u) * swell;
        let a = if self.attack > 0.0 { 0.08 + 0.92 * smoothstep(0.0, self.attack, u) } else { 1.0 };
        let r = if self.release > 0.0 { 0.05 + 0.95 * smoothstep(0.0, self.release, 1.0 - u) } else { 1.0 };
        base * a * r
    }
    pub fn validate(&self) -> Result<(), String> {
        if let Some((i, p)) = self.pts.iter().enumerate().find(|(_, p)| !(p.0.is_finite() && p.1.is_finite())) { return Err(format!("Gesture point {i} is not finite: ({}, {})", p.0, p.1)); }
        for (name, v) in [("pressure.0", self.pressure.0), ("pressure.1", self.pressure.1), ("attack", self.attack), ("release", self.release), ("shake", self.shake)] {
            if !v.is_finite() { return Err(format!("Gesture {name} is not finite: {v}")); }
        }
        if let Some((i, v)) = self.swell.iter().enumerate().find(|(_, v)| !v.is_finite()) { return Err(format!("Gesture swell knot {i} is not finite: {v}")); }
        Ok(())
    }
    #[track_caller] pub(crate) fn assert_valid(&self) { if let Err(e) = self.validate() { panic!("{e}"); } }
}

#[derive(Clone, Copy)]
pub(crate) struct Surf {
    pub(crate) w: usize, pub(crate) h: usize, pub(crate) ox: usize, pub(crate) oy: usize,
    pub(crate) fw: usize, pub(crate) fh: usize, pub(crate) scale: f32,
    pub(crate) vol: *mut f32, pub(crate) lat: *mut Latent, pub(crate) hide: *mut Prop,
    pub(crate) stroke: *mut u32, pub(crate) touched: *mut u32, pub(crate) floor: *mut f32,
    pub(crate) cover: *mut f32, pub(crate) base: *const f32, pub(crate) dry: *mut crate::drying::Px,
    pub(crate) cure_now: bool, pub(crate) clump: bool, pub(crate) lean: bool,
    pub(crate) absorb: *mut f32, pub(crate) drain: bool,
    pub(crate) solv: *mut f32, pub(crate) laid: *mut f32, pub(crate) laid_id: *mut u32,
    pub(crate) sweep_spacing: Option<f32>, pub(crate) adaptive_sweep: bool,
    pub(crate) film: Option<(f32, u32)>, pub(crate) receptive: *const f32,
    pub(crate) skim: f32, pub(crate) e7: bool, pub(crate) volume_latent: bool,
    pub(crate) reach_end: bool, pub(crate) layers: bool,
}
unsafe impl Send for Surf {}
unsafe impl Sync for Surf {}

impl Surf {
    #[inline]
    pub(crate) unsafe fn add(&self, i: usize, v: f32, lat: &Latent, hide: Prop, cure: f32) {
        if v <= 0.0 { return; }
        let (v, hide) = if self.lean && hide[3] > 0.0 { let mut h = hide; h[3] = 0.0; (v * (1.0 - hide[3].clamp(0.0, 0.95)), h) } else { (v, hide) };
        unsafe { self.add_prepared(i, v, lat, if self.drain { fluid_of(hide) } else { hide }, cure) }
    }

    #[inline(always)]
    pub(crate) unsafe fn add_prepared(&self, i: usize, v: f32, lat: &Latent, hide: Prop, cure: f32) {
        if v <= 0.0 { return; }
        unsafe {
            let (vol, l, hd) = (&mut *self.vol.add(i), &mut *self.lat.add(i), &mut *self.hide.add(i));
            let (t, lat_len) = (*vol + v, if self.volume_latent { LAT } else { crate::mixer::LEGACY_LATENT_SIZE });
            let a = v / t;
            for k in 0..lat_len { l[k] += (lat[k] - l[k]) * a; }
            l.blend_parts(lat, a);
            for k in 0..hd.len() { hd[k] += (hide[k] - hd[k]) * a; }
            if self.cure_now && !self.dry.is_null() { let p = &mut *self.dry.add(i); p.cure = if t < 1e-5 { 0.0 } else { p.cure + (cure - p.cure) * a }; }
            *vol = t;
            if !self.absorb.is_null() {
                let scatter = hd[0];
                *vol = if self.drain { ground_drain(&mut *self.absorb.add(i), t, hd) } else { ground_draw(&mut *self.absorb.add(i), v, t, hd) };
                if self.volume_latent && scatter > 0.0 { l.concentrate(hd[0] / scatter); }
            }
        }
    }

    #[inline]
    pub(crate) unsafe fn lay(&self, i: usize, v: f32, lat: &Latent, hide: Prop, cure: f32) {
        if self.drain && v <= 0.0 { return; }
        let (keep, hide) = if self.lean && hide[3] > 0.0 { let mut h = hide; h[3] = 0.0; (1.0 - hide[3].clamp(0.0, 0.95), h) } else { (1.0, hide) };
        unsafe { self.lay_prepared(i, v, keep, lat, if self.drain { fluid_of(hide) } else { hide }, cure, self.skim) }
    }

    #[inline(always)]
    pub(crate) unsafe fn lay_prepared(&self, i: usize, v: f32, keep: f32, lat: &Latent, hide: Prop, cure: f32, skim: f32) {
        if self.drain && v <= 0.0 { return; }
        if skim <= 0.0 { return unsafe { self.add_prepared(i, v * keep, lat, hide, cure) }; }
        unsafe {
            if self.layers && *self.vol.add(i) > skim { return self.lay_layers(i, v * keep, lat, hide, cure, skim); }
            let buried = (*self.vol.add(i) - skim).max(0.0);
            let below = (self.drain && buried > 0.0).then(|| skim_top(&mut *self.hide.add(i), *self.vol.add(i), buried));
            *self.vol.add(i) -= buried;
            self.add_prepared(i, v * keep, lat, hide, cure);
            *self.vol.add(i) += buried;
            if let Some(below) = below { restore_buried(&mut *self.hide.add(i), &below, buried / *self.vol.add(i)); }
        }
    }

    pub(crate) unsafe fn lay_layers(&self, i: usize, v: f32, lat: &Latent, hide: Prop, cure: f32, skim: f32) {
        if v <= 0.0 { return; }
        unsafe {
            let (mut below, top) = (*self.lat.add(i)).split_top(*self.vol.add(i), *self.hide.add(i), skim, self.drain);
            let (volume, pigment, properties) = Latent::from_layers(top);
            (*self.vol.add(i), *self.lat.add(i), *self.hide.add(i)) = (volume, pigment, properties);
            self.add(i, v, lat, hide, cure);
            let mut pigment = (*self.lat.add(i)).clone();
            pigment.layers.clear();
            below.push(crate::wet::Layer { share: *self.vol.add(i), lat: pigment, hide: *self.hide.add(i) });
            let (volume, pigment, properties) = Latent::from_layers(below);
            (*self.vol.add(i), *self.lat.add(i), *self.hide.add(i)) = (volume, pigment, properties);
        }
    }

    pub(crate) unsafe fn pickup_lat(&self, i: usize, v: f32) -> Option<Latent> {
        unsafe {
            if !self.layers || (*self.lat.add(i)).layers.is_empty() { return None; }
            let (_, top) = (*self.lat.add(i)).split_top(*self.vol.add(i), *self.hide.add(i), v, self.drain);
            let (_, mut lat, _) = Latent::from_layers(top);
            lat.layers = Vec::new();
            Some(lat)
        }
    }

    #[inline(always)] pub(crate) unsafe fn takes(&self, i: usize) -> f32 { if self.receptive.is_null() { 1.0 } else { unsafe { *self.receptive.add(i) } } }
    #[inline] pub(crate) unsafe fn take(&self, i: usize, v: f32) -> Prop { unsafe { self.take_with_lat(i, v).0 } }

    #[inline]
    pub(crate) unsafe fn take_with_lat(&self, i: usize, v: f32) -> (Prop, Option<Latent>) {
        unsafe {
            self.film_give(i, v);
            let vol = &mut *self.vol.add(i);
            if self.layers && !(*self.lat.add(i)).layers.is_empty() {
                let (below, top) = (*self.lat.add(i)).split_top(*vol, *self.hide.add(i), v, self.drain);
                let (_, mut picked, got) = Latent::from_layers(top);
                picked.layers = Vec::new();
                let (left, lat, hide) = Latent::from_layers(below);
                (*vol, *self.lat.add(i), *self.hide.add(i)) = (left, lat, hide);
                if self.cure_now && *vol < 1e-5 && !self.dry.is_null() { (*self.dry.add(i)).cure = 0.0; }
                return (if self.drain { fluid_of(got) } else { got }, Some(picked));
            }
            let got = if self.drain { take_from(&mut *self.hide.add(i), *vol, v) } else { *self.hide.add(i) };
            *vol -= v;
            if self.cure_now && *vol < 1e-5 && !self.dry.is_null() { (*self.dry.add(i)).cure = 0.0; }
            (got, None)
        }
    }

    #[inline]
    pub(crate) unsafe fn film_give(&self, i: usize, coats: f32) {
        unsafe {
            if let Some((_, from)) = self.film.filter(|_| !self.laid.is_null()) && *self.laid_id.add(i) >= from {
                let laid = &mut *self.laid.add(i);
                *laid = (*laid - coats).max(0.0);
            }
        }
    }
}

pub(crate) unsafe fn film_lay(sf: &Surf, k: usize, from: u32, cap: f32, id: u32, liquid: f32) -> f32 {
    unsafe {
        let laid = &mut *sf.laid.add(k);
        if *sf.laid_id.add(k) < from { *laid = 0.0; }
        *sf.laid_id.add(k) = id;
        let room = (cap - *laid).max(0.0);
        let f = if liquid > room { room / liquid } else { 1.0 };
        *laid += liquid * f;
        f
    }
}

impl Canvas {
    pub(crate) fn surf(&mut self) -> Surf {
        let n = self.f.w * self.f.h;
        if self.engine >= 3 { self.wet.ensure_solvent(); }
        let wt = &self.wet;
        assert!([self.height.len(), self.px.len(), self.film.len(), wt.vol.len(), wt.lat.len(), wt.hide.len(), wt.stroke.len(), wt.touched.len(), wt.floor.len(), wt.cover.len()].iter().all(|&l| l == n), "canvas buffers out of sync with frame");
        if !crate::engine7::active(self.engine) && self.base.as_ref().map(|b| b.0) != Some(self.surf_gen) {
            use rayon::prelude::*;
            let mut base = self.base.take().map(|b| b.1).unwrap_or_default();
            base.resize(n, 0.0);
            let low = contact_level(&self.height, self.f.w, self.f.h, ((1.5 / self.px_mm()).round() as usize).max(1));
            base.par_iter_mut().zip(self.height.par_iter().zip(low.par_iter())).for_each(|(b, (&hgt, &lo))| *b = (0.5 + (hgt - lo) / (2.0 * TOOTH_UM)).clamp(-0.2, 1.3));
            self.base = Some((self.surf_gen, base));
        }
        let base = if crate::engine7::active(self.engine) {
            let px_mm = self.px_mm();
            self.e7_contact.refresh(&self.height, self.surf_gen, self.f.w, self.f.h, px_mm).as_ptr()
        } else { self.base.as_ref().unwrap().1.as_ptr() };
        Surf {
            w: self.f.w, h: self.f.h, ox: self.f.x0, oy: self.f.y0, fw: self.f.full_w, fh: self.f.full_h, scale: self.f.scale,
            vol: self.wet.vol.as_mut_ptr(), lat: self.wet.lat.as_mut_ptr(), hide: self.wet.hide.as_mut_ptr(),
            stroke: self.wet.stroke.as_mut_ptr(), touched: self.wet.touched.as_mut_ptr(), floor: self.wet.floor.as_mut_ptr(),
            cover: self.wet.cover.as_mut_ptr(), base,
            dry: if self.wet.clock.px.len() == n { self.wet.clock.px.as_mut_ptr() } else { std::ptr::null_mut() },
            cure_now: self.engine >= 2, clump: self.engine >= 4, lean: self.engine >= 4,
            absorb: if self.engine >= 4 && self.absorb_any { self.absorb.as_mut_ptr() } else { std::ptr::null_mut() },
            drain: self.drain,
            solv: if self.wet.solv.len() == n { self.wet.solv.as_mut_ptr() } else { std::ptr::null_mut() },
            laid: if self.wet.laid.len() == n { self.wet.laid.as_mut_ptr() } else { std::ptr::null_mut() },
            laid_id: if self.wet.laid_id.len() == n { self.wet.laid_id.as_mut_ptr() } else { std::ptr::null_mut() },
            sweep_spacing: None, adaptive_sweep: self.adaptive_sweep, film: self.film_pass,
            receptive: self.receptive.as_ref().map_or(std::ptr::null(), |r| r.as_ptr()),
            skim: if self.brush_skim { BRUSH_SKIM_COATS } else { 0.0 },
            e7: crate::engine7::active(self.engine), volume_latent: self.engine >= crate::PIGMENT_MIXER,
            reach_end: self.engine >= crate::REACH_END, layers: self.engine >= crate::PIGMENT_MIXER,
        }
    }

    pub(crate) fn next_stroke_ids(&mut self, n: u32) -> u32 {
        let old = self.wet.current;
        let first = old.wrapping_add(1).max(1);
        self.wet.current = first.wrapping_add(n);
        if first <= old || self.wet.current < first { self.wet.forget_laid(); }
        first
    }

    pub(crate) fn assert_thinner_supported(&self, thinned: bool, what: &str) {
        assert!(!thinned || self.engine >= 3, "{what}: thinned paint needs engine 3 (this canvas is engine {}, which has no solvent in its film)", self.engine);
    }

    pub fn drag(&mut self, held: &mut Held, g: &Gesture, clip: Option<&Mask>) {
        held.tool.assert_valid();
        if self.engine < 3 { self.assert_thinner_supported(held.holds_solvent(), "Canvas::drag"); }
        if let Some(m) = clip { self.check_mask(m); }
        self.tally.stroke(&held.tool, &g.pts, self.mm_per_unit);
        let id = self.next_stroke_ids(1);
        let surf = self.surf();
        let mut scratch = Vec::new();
        if let Some((x0, y0, x1, y1)) = unsafe { drag_on(surf, held, g, clip.map(Clip::Mask), id, &mut scratch) } { self.wet.touch(x0, y0, x1, y1); }
    }

    pub fn touch(&mut self, held: &mut Held, t: &Touch, clip: Option<&Mask>) {
        held.tool.assert_valid();
        if self.engine < 3 { self.assert_thinner_supported(held.holds_solvent(), "Canvas::touch"); }
        if let Some(m) = clip { self.check_mask(m); }
        self.tally.touch();
        let id = self.next_stroke_ids(1);
        let surf = self.surf();
        let mut scratch = Vec::new();
        if let Some((x0, y0, x1, y1)) = unsafe { touch_on(surf, held, t, clip.map(Clip::Mask), id, &mut scratch) } { self.wet.touch(x0, y0, x1, y1); }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Clip<'a> { Mask(&'a Mask), Fence { fence: &'a crate::fence::Fence, u: f32, limit: Option<&'a Mask> } }
impl Clip<'_> {
    #[inline(always)]
    pub(crate) fn at(&self, i: usize) -> (f32, f32) {
        match self {
            Clip::Mask(m) => (m.data[i], 0.0),
            Clip::Fence { fence, u, limit } => { let (k, lift) = fence.at(i, *u); (k * limit.map_or(1.0, |l| l.data[i]), lift) }
        }
    }
}

fn lerp_f(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
pub(crate) fn cone(tool: &Tool, p: f32, coh: f32) -> f32 {
    if tool.point <= 0.0 { 1.0 } else { lerp_f(1.0, (p.max(0.0) / P_FULL).min(1.0).sqrt(), tool.point * coh) }
}
pub(crate) fn cohesion(held: &Held, full: f32) -> f32 {
    if held.tool.point <= 0.0 { return 1.0; }
    smoothstep(0.02, 0.2, held.bristles.iter().map(|b| b.vol + b.solvent).sum::<f32>() / (full * held.bristles.len().max(1) as f32))
}
#[inline] pub(crate) fn mix_cure(cure: f32, vol: f32, c: f32, v: f32) -> f32 { if v <= 0.0 { cure } else { cure + (c - cure) * v / (vol + v) } }

pub(crate) fn feed(bristles: &mut [Bristle], k: f32) {
    if k <= 0.0 || bristles.is_empty() { return; }
    let (mut tv, mut lat, mut hide, mut cure, mut ts) = (0.0f32, Latent::default(), [0.0f32; 10], 0.0f32, 0.0f32);
    for b in bristles.iter() {
        tv += b.vol; lat.add_parts(&b.lat, b.vol); ts += b.solvent; cure += b.cure * b.vol;
        for (l, bl) in lat.iter_mut().zip(b.lat.iter()) { *l += bl * b.vol; }
        for (h, bh) in hide.iter_mut().zip(&b.hide) { *h += bh * b.vol; }
    }
    if tv <= 1e-12 { return; }
    for l in lat.iter_mut() { *l /= tv; }
    lat.scale_parts(1.0 / tv);
    hide = hide.map(|h| h / tv);
    cure /= tv;
    let (share, share_s) = (k * tv / bristles.len() as f32, k * ts / bristles.len() as f32);
    for b in bristles.iter_mut() {
        if ts > 0.0 { b.solvent = b.solvent * (1.0 - k) + share_s; }
        b.vol *= 1.0 - k;
        b.cure = mix_cure(b.cure, b.vol, cure, share);
        mix_into(&mut b.vol, &mut b.lat, &mut b.hide, share, &lat, hide);
    }
}

pub(crate) fn footprint(tool: &Tool, pts: &[(f32, f32)], shake: f32, scale: f32, w: usize, h: usize) -> Option<Rect> {
    footprint_checked(tool, pts, shake, scale, w, h).unwrap_or_else(|| panic!("non-finite brush footprint (gesture or tool parameters)"))
}
pub(crate) fn footprint_checked(tool: &Tool, pts: &[(f32, f32)], shake: f32, scale: f32, w: usize, h: usize) -> Option<Option<Rect>> {
    if pts.is_empty() { return Some(None); }
    let px: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * scale, y * scale)).collect();
    footprint_of_path(tool, &if px.len() >= 2 { densify(&px) } else { px }, shake, scale, w, h)
}

fn footprint_of_path(tool: &Tool, path: &[(f32, f32)], shake: f32, s: f32, w: usize, h: usize) -> Option<Option<Rect>> {
    if path.is_empty() { return Some(None); }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in path { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
    let half = tool.width * 0.5 * s * (1.0 + tool.splay.abs() * 0.5);
    let root = (ROOT_MAX + 0.12 * tool.ragged.abs()) * std::f32::consts::SQRT_2 * half;
    let bend = tool.length * s * LEN_MAX + root * tool.splay.abs() * 0.3;
    let rb = (tool.hair_radius() * s).max(0.55);
    let pad = shake.abs() * (0.05 * tool.width + 0.12) * s * 1.5 + root + bend * 0.6 + 3.0 * (rb + 1.0) + if tool.point > 0.0 { 3.0 * half } else { 0.0 } + 4.0;
    if !(pad.is_finite() && x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) { return None; }
    let c = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
    let r = (c((x0 - pad).floor(), w), c((y0 - pad).floor(), h), c((x1 + pad).ceil() + 1.0, w), c((y1 + pad).ceil() + 1.0, h));
    Some((r.2 > r.0 && r.3 > r.1).then_some(r))
}

fn limit(r: Option<Option<Rect>>) -> Rect { r.flatten().unwrap_or((0, 0, 0, 0)) }

fn sweep_step(tool: &Tool, g: &Gesture, path: &[(f32, f32)], arc: &[f32], scale: f32, base: f32, adaptive: bool) -> f32 {
    let total = arc.last().copied().unwrap_or(0.0);
    if !adaptive || tool.width * scale <= 4.0 * base || total <= 0.0 { return base; }
    let (mut curvature, mut previous) = (0.0f32, None::<((f32, f32), f32)>);
    for (i, pair) in path.windows(2).enumerate() {
        let len = arc[i + 1] - arc[i];
        if len <= 1e-3 { continue; }
        let dir = ((pair[1].0 - pair[0].0) / len, (pair[1].1 - pair[0].1) / len);
        if let Some((last, last_len)) = previous { curvature = curvature.max(((dir.0 - last.0).powi(2) + (dir.1 - last.1).powi(2)).sqrt() / (0.5 * (len + last_len))); }
        previous = Some((dir, len));
    }
    let samples = ((total / base).ceil() as usize).max(1);
    let (mut pc, mut prev_p) = (0.0f32, g.pressure_at(0.0).clamp(0.0, 1.0));
    let mut peak_p = prev_p;
    for i in 1..=samples {
        let p = g.pressure_at((i as f32 * base).min(total) / total).clamp(0.0, 1.0);
        pc = pc.max((p - prev_p).abs()); peak_p = peak_p.max(p); prev_p = p;
    }
    let step = base * (tool.width * scale / (2.0 * base)).min(0.25 / (curvature * base).max(1e-6)).min(0.08 / pc.max(1e-6)).clamp(2.0, 4.0);
    let contacts = ((total / step).ceil() as usize).max(1);
    let sampled_peak = (0..=contacts).map(|i| g.pressure_at((i as f32 * step).min(total) / total).clamp(0.0, 1.0)).fold(0.0f32, f32::max);
    if sampled_peak < 0.5 * peak_p { base } else { step }
}

pub(crate) unsafe fn drag_on(mut sf: Surf, held: &mut Held, g: &Gesture, clip: Option<Clip<'_>>, id: u32, scratch: &mut Vec<f32>) -> Bounds {
    g.assert_valid();
    let mut bounds: Bounds = None;
    if g.pts.is_empty() { return bounds; }
    let s = sf.scale;
    let pts: Vec<(f32, f32)> = g.pts.iter().map(|&(x, y)| (x * s, y * s)).collect();
    let path = if pts.len() >= 2 { densify(&pts) } else { vec![pts[0], pts[0]] };
    let mut arc = vec![0.0f32; path.len()];
    for i in 1..path.len() { arc[i] = arc[i - 1] + ((path[i].0 - path[i - 1].0).powi(2) + (path[i].1 - path[i - 1].1).powi(2)).sqrt(); }
    let (total, tool) = (arc[arc.len() - 1], held.tool.clone());
    let pointed = tool.point > 0.0;
    let rb = (tool.hair_radius() * s).max(if pointed { FINE_RB } else { 0.55 });
    let (full, base_step) = (held.full(), rb.max(1.25));
    let step = sweep_step(&tool, g, &path, &arc, s, base_step, !sf.e7 && sf.adaptive_sweep);
    sf.sweep_spacing = (step > base_step).then_some(base_step);
    let nsteps = ((total / step).ceil() as usize).max(1);
    let bend_len = tool.length * (0.25 + 0.75 * (1.0 - tool.stiffness));
    let lim = limit(footprint_of_path(&tool, &path, g.shake, s, sf.fw, sf.fh));
    for b in &mut held.bristles { b.prev = [None, None]; b.bend = (0.0, 0.0); }
    let (mut seg, mut last_dir, nb) = (0usize, (1.0f32, 0.0f32), held.bristles.len());
    let half_max = tool.width * 0.5 * s * (1.0 + tool.splay * 0.5);
    let (mut excl, mut shift, mut contact, mut order) = (if pointed { vec![rb; nb] } else { Vec::new() }, if pointed { vec![0.0f32; nb] } else { Vec::new() }, vec![None; nb], if pointed { Vec::with_capacity(nb) } else { Vec::new() });
    let feed_k = tool.point * (1.0 - (-(step / s) / (FEED_WIDTHS * tool.width).max(0.3)).exp());
    let tip = held.bristles.iter().enumerate().min_by(|a, b| a.1.thresh.total_cmp(&b.1.thresh)).map_or(0, |(i, _)| i);
    let (lw, hs, rate) = ((tool.width * 2.5 + 6.0) * s, id as u64 * 7919, (1.0 - (-(step / s) / (bend_len.max(0.0) + 1e-3)).exp()).clamp(0.0, 1.0));
    let mut run_steps = |mut win: Option<&mut crate::engine7::window::Window>| {
        for k in 0..=nsteps {
            let d = (k as f32 * step).min(total);
            while seg + 1 < path.len() - 1 && arc[seg + 1] < d { seg += 1; }
            let seg_len = (arc[seg + 1] - arc[seg]).max(1e-6);
            let f = ((d - arc[seg]) / seg_len).clamp(0.0, 1.0);
            let ((ax, ay), (bx, by)) = (path[seg], path[seg + 1]);
            let dir = if seg_len > 1e-3 { ((bx - ax) / seg_len, (by - ay) / seg_len) } else { last_dir };
            last_dir = dir;
            let off = g.shake * (0.05 * tool.width + 0.12) * s * (wander(d / lw, hs + 1) + 0.5 * wander(d / (lw * 0.37), hs + 2));
            let (hx, hy) = (ax + (bx - ax) * f - dir.1 * off, ay + (by - ay) * f + dir.0 * off);
            let p = (g.pressure_at(if total > 0.0 { d / total } else { 0.5 }) * (1.0 + g.shake * 0.14 * wander(d / (lw * 0.8), hs + 3))).clamp(0.0, 1.0);
            let (st, ct) = match g.orient { Orient::Across => dir.1.atan2(dir.0) + std::f32::consts::FRAC_PI_2, Orient::Along => dir.1.atan2(dir.0), Orient::Fixed(a) => a }.sin_cos();
            let coh = cohesion(held, full);
            let half = tool.width * 0.5 * s * (0.45 + 0.55 * p) * (1.0 + tool.splay * (p - 0.5)) * cone(&tool, p, coh);
            let (spread, lag) = (tool.splay * p * 0.3, if k == nsteps && sf.reach_end { 0.0 } else { 0.6 });
            for (bi, b) in held.bristles.iter_mut().enumerate() {
                let reach = (p - b.thresh) / (1.0 - b.thresh).max(1e-3);
                if reach <= 0.0 && !(bi == tip && p > 0.0) { b.prev = [None, None]; contact[bi] = None; continue; }
                let wv = wander(d / s / tool.width.max(2.0) * 1.3, b.seed) * tool.ragged;
                let (ox, oy) = ((b.rx + wv * 0.12) * half, (b.ry + wv * 0.05) * half);
                let root = (hx + ox * ct - oy * st, hy + ox * st + oy * ct);
                let trail = tool.length * s * b.len * p;
                let target = (-dir.0 * trail + (ox * ct - oy * st) * spread, -dir.1 * trail + (ox * st + oy * ct) * spread);
                b.bend.0 += (target.0 - b.bend.0) * rate;
                b.bend.1 += (target.1 - b.bend.1) * rate;
                contact[bi] = Some(((root.0 + b.bend.0 * lag, root.1 + b.bend.1 * lag), reach.max(0.0)));
            }
            if pointed {
                order.clear();
                for (bi, ct) in contact.iter().enumerate() {
                    excl[bi] = rb; shift[bi] = 0.0;
                    if let Some(((cx, cy), _)) = ct { order.push(((cx - hx) * -dir.1 + (cy - hy) * dir.0, bi)); }
                }
                order.sort_by(|a, b| a.0.total_cmp(&b.0));
                let bridge = |g: f32| g.min(rb) + (g - g.min(rb)) * coh;
                for m in 0..order.len() {
                    let lo = bridge(if m > 0 { 0.5 * (order[m].0 - order[m - 1].0) } else { rb });
                    let hi = bridge(if m + 1 < order.len() { 0.5 * (order[m + 1].0 - order[m].0) } else { rb });
                    excl[order[m].1] = (0.5 * (lo + hi)).clamp((0.01 * rb).max(1e-4), half_max.max(rb));
                    shift[order[m].1] = (0.5 * (hi - lo)).clamp(-half_max, half_max);
                }
            }
            for (bi, b) in held.bristles.iter_mut().enumerate() {
                let Some((cur, reach)) = contact[bi] else { continue };
                let prev = b.prev[0].unwrap_or(if pointed && k > 0 { (cur.0 - dir.0 * step, cur.1 - dir.1 * step) } else { cur });
                let (rk, sh) = if pointed { (excl[bi], shift[bi]) } else { (rb, 0.0) };
                let (a, c) = ((prev.0 - dir.1 * sh, prev.1 + dir.0 * sh), (cur.0 - dir.1 * sh, cur.1 + dir.0 * sh));
                if let Some(w) = win.as_deref_mut() {
                    unsafe { crate::engine7::exchange::exchange_with(sf, b, &tool, a, c, rk, reach, full, None, 1.0, clip, id, scratch, &mut bounds, lim, w) };
                } else {
                    unsafe { exchange(sf, b, &tool, a, c, rk, reach, full, None, 1.0, clip, id, scratch, &mut bounds, lim) };
                }
                b.prev[0] = Some(cur);
            }
            if feed_k > 0.0 { feed(&mut held.bristles, feed_k); }
        }
    };
    if sf.e7 { crate::engine7::window::with(|w| run_steps(Some(w))); } else { run_steps(None); }
    bounds.map(|(x0, y0, x1, y1)| (x0 - sf.ox, y0 - sf.oy, x1 - sf.ox, y1 - sf.oy))
}

pub(crate) fn ghost_step(br: &mut Bristle, tool: &Tool, seg: f32, s: f32, rb: f32, dep: Option<f32>) {
    let travel = (seg / s).max(rb / s * 0.5);
    let l = if br.solvent > 0.0 { br.vol + br.solvent } else { br.vol };
    let left = match dep {
        None => l * (1.0 - (1.0 - (-travel / tool.run).exp()) * GHOST_TOUCH),
        Some(v) => (l - v.min(l * 0.5) * GHOST_TOUCH).max(0.0),
    };
    if br.solvent > 0.0 { let f = if l > 0.0 { left / l } else { 0.0 }; br.vol *= f; br.solvent *= f; } else { br.vol = left; }
}

pub(crate) fn capsule_cover(a: (f32, f32), b: (f32, f32), rb: f32, fine: bool, r: Rect) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (seg2, mut sum) = (dx * dx + dy * dy, 0.0f32);
    for y in r.1..r.3 {
        for x in r.0..r.2 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if fine { sum += fine_cover(a, b, rb, px, py); continue; }
            let t = if seg2 > 1e-8 { (((px - a.0) * dx + (py - a.1) * dy) / seg2).clamp(0.0, 1.0) } else { 0.0 };
            let dist = ((a.0 + dx * t - px).powi(2) + (a.1 + dy * t - py).powi(2)).sqrt();
            if dist <= rb + 0.5 { sum += 1.0 - smoothstep(rb * 0.5, rb + 0.5, dist); }
        }
    }
    sum
}

pub(crate) fn strip_cover(dist: f32, rb: f32) -> f32 { ((dist + 0.5).min(rb) - (dist - 0.5).max(-rb)).clamp(0.0, 1.0) }

pub(crate) fn fine_cover(a: (f32, f32), b: (f32, f32), rb: f32, px: f32, py: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let seg = (dx * dx + dy * dy).sqrt();
    let (ux, uy, lo, hi) = if seg > 1e-4 { (dx / seg, dy / seg, 0.0, seg) } else { (1.0, 0.0, -rb, rb) };
    let (rx, ry) = (px - a.0, py - a.1);
    let (t, q) = (rx * ux + ry * uy, ry * ux - rx * uy);
    const R: f32 = std::f32::consts::FRAC_1_SQRT_2;
    if q.abs() > rb + R || t < lo - R || t > hi + R { return 0.0; }
    if ux.abs() < 1e-6 || uy.abs() < 1e-6 { return strip_cover(q.abs(), rb) * ((t + 0.5).min(hi) - (t - 0.5).max(lo)).clamp(0.0, 1.0); }
    let (nx, ny) = (-uy, ux);
    let corner = |s: f32, r: f32| (a.0 - px + ux * s + nx * r, a.1 - py + uy * s + ny * r);
    let (mut poly, mut n) = ([(0.0f32, 0.0f32); 8], 4);
    poly[..4].copy_from_slice(&[corner(lo, -rb), corner(hi, -rb), corner(hi, rb), corner(lo, rb)]);
    for side in 0..4 {
        let (axis, sign) = (side / 2, if side % 2 == 0 { 1.0f32 } else { -1.0 });
        let d = |p: (f32, f32)| sign * if axis == 0 { p.0 } else { p.1 } - 0.5;
        let (mut out, mut m) = ([(0.0f32, 0.0f32); 8], 0);
        for k in 0..n {
            let (p, q) = (poly[k], poly[(k + 1) % n]);
            let (dp, dq) = (d(p), d(q));
            if dp <= 0.0 { out[m] = p; m += 1; }
            if (dp <= 0.0) != (dq <= 0.0) && m < 8 { let s = dp / (dp - dq); out[m] = (p.0 + (q.0 - p.0) * s, p.1 + (q.1 - p.1) * s); m += 1; }
        }
        if m < 3 { return 0.0; }
        (poly, n) = (out, m);
    }
    (0.5 * (0..n).map(|k| { let (p, q) = (poly[k], poly[(k + 1) % n]); p.0 * q.1 - q.0 * p.1 }).sum::<f32>().abs()).clamp(0.0, 1.0)
}

pub(crate) fn wander(t: f32, seed: u64) -> f32 {
    let i = t.floor();
    let f = t - i;
    let a = crate::rng::hash2(i as i64, 0, seed);
    (a + (crate::rng::hash2(i as i64 + 1, 0, seed) - a) * f * f * (3.0 - 2.0 * f)) * 2.0 - 1.0
}

fn pickup_fraction(rate: f32, passes: f32) -> f32 {
    let rate = rate.clamp(0.0, 1.0);
    if passes <= 1.0 { rate } else { 1.0 - (1.0 - rate).powf(passes) }
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn exchange(
    sf: Surf, br: &mut Bristle, tool: &Tool, a: (f32, f32), b: (f32, f32), rb: f32, reach: f32,
    full: f32, dep: Option<f32>, excl: f32, clip: Option<Clip<'_>>, id: u32, wts: &mut Vec<f32>,
    bounds: &mut Bounds, lim: Rect,
) {
    let _ = wts;
    unsafe {
        let ((w, h), (ox, oy, bw_buf), s) = ((sf.fw, sf.fh), (sf.ox, sf.oy, sf.w), sf.scale);
        let px_area = 1.0 / (s * s);
        let (cx0, cy0) = (((a.0.min(b.0) - rb - 1.0).floor().max(0.0)) as usize, ((a.1.min(b.1) - rb - 1.0).floor().max(0.0)) as usize);
        let (cx1, cy1) = (((a.0.max(b.0) + rb + 1.0).ceil().max(0.0) as usize).min(w), ((a.1.max(b.1) + rb + 1.0).ceil().max(0.0) as usize).min(h));
        if cx1 <= cx0 || cy1 <= cy0 { return; }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let seg2 = dx * dx + dy * dy;
        let seg = seg2.sqrt();
        let pickup_passes = sf.sweep_spacing.map_or(1.0, |sp| (seg / sp).max(1.0));
        let (x0, y0, x1, y1) = (cx0.max(ox), cy0.max(oy), cx1.min(ox + sf.w), cy1.min(oy + sf.h));
        let windowed = (x0, y0, x1, y1) != (cx0, cy0, cx1, cy1);
        if x1 <= x0 || y1 <= y0 { ghost_step(br, tool, seg, s, rb, dep); return; }
        debug_assert!(x0 >= lim.0 && y0 >= lim.1 && x1 <= lim.2 && y1 <= lim.3, "bristle contact ({x0},{y0},{x1},{y1}) outside {lim:?}");
        let (x0, y0, x1, y1) = (x0.max(lim.0), y0.max(lim.1), x1.min(lim.2), y1.min(lim.3));
        if x1 <= x0 || y1 <= y0 { return; }
        let (has_dry, has_solv, has_rec) = (!sf.dry.is_null(), !sf.solv.is_null(), !sf.receptive.is_null());
        let lat_len = if sf.volume_latent { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        let (mx, my) = if seg > 1e-4 { (dx / seg, dy / seg) } else { (0.0, 0.0) };
        let ((nx, ny), fine) = ((-my, mx), tool.point > 0.0 && dep.is_none());
        let liquid = if br.solvent > 0.0 { br.vol + br.solvent } else { br.vol };
        let phi = if br.solvent > 0.0 { br.solvent / liquid } else { 0.0 };
        let pass_film = sf.film.filter(|_| !sf.laid.is_null());
        let thinned = phi > 0.0 && !sf.laid.is_null();
        let capped = thinned || pass_film.is_some();
        let cap = pass_film.map_or(f32::INFINITY, |f| f.0).min(if thinned { crate::thinner::stroke_limit_um(phi) / COAT_UM } else { f32::INFINITY });
        let wick = (if tool.point > 0.0 { tool.point * smoothstep(0.02, 0.25, liquid / full) } else { 0.0 }).max(WET_REACH * smoothstep(0.1, 0.8, liquid / full));
        let (th, r_out, give) = (1.0 - reach.max(wick) * 1.6, rb + 0.5, 0.15 + 0.45 * (1.0 - tool.stiffness).clamp(0.0, 1.0));
        let r_out2 = r_out * r_out;

        thread_local! { static HITS: std::cell::RefCell<Vec<(usize, usize, usize, f32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
        HITS.with(|cell| {
            let mut hits = cell.borrow_mut();
            hits.clear();
            let (mut sum_w, mut sum_cov, mut sum_tack, mut sum_k, mut sum_r) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in y0..y1 {
                let (py, row) = (y as f32 + 0.5, (y - oy) * bw_buf);
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    let cov = if fine { fine_cover(a, b, rb, px, py) } else {
                        let t = if seg2 > 1e-8 { (((px - a.0) * dx + (py - a.1) * dy) / seg2).clamp(0.0, 1.0) } else { 0.0 };
                        let (qx, qy) = (a.0 + dx * t - px, a.1 + dy * t - py);
                        let d2 = qx * qx + qy * qy;
                        if d2 > r_out2 { continue; }
                        let dist = d2.sqrt();
                        if dep.is_some() { 1.0 - smoothstep(0.0, rb, dist) } else { 1.0 - smoothstep(rb * 0.5, r_out, dist) }
                    };
                    if cov <= 0.0 { continue; }
                    sum_cov += cov;
                    let i = row + x - ox;
                    let surf = (*sf.base.add(i) + 0.35 * *sf.vol.add(i)).min(1.5);
                    let wt = match clip {
                        None => cov * smoothstep(th - give, th + 0.2, surf),
                        Some(Clip::Mask(m)) => cov * smoothstep(th - give, th + 0.2, surf) * m.data[y * w + x],
                        Some(c @ Clip::Fence { .. }) => { let (k, lift) = c.at(y * w + x); let wt = cov * smoothstep(th + lift - give, th + lift + 0.2, surf) * k; sum_k += wt * k * k; wt }
                    };
                    if wt <= 0.0 { continue; }
                    hits.push((i, x, y, wt));
                    sum_w += wt;
                    sum_r += if has_rec { wt * *sf.receptive.add(i) } else { wt };
                    if has_dry { let p = *sf.dry.add(i); sum_tack += wt * crate::drying::feel(*sf.vol.add(i), p.cure, p.sub).1; }
                }
            }
            if sum_w <= 1e-6 { return; }
            let (tack, travel, touch) = (sum_tack / sum_w, (seg / s).max(rb / s * 0.5), (sum_w / sum_cov.max(1e-6)).min(1.0));
            let mut dep_total = match dep { None => liquid * (1.0 - (-travel / tool.run).exp()) * touch, Some(v) => v.min(liquid * 0.5) * touch };
            if matches!(clip, Some(Clip::Fence { .. })) { dep_total *= (sum_k / sum_w).min(1.0); }
            if tack > 0.0 {
                let g = crate::drying::grab(tack) * crate::drying::stick(b.0, b.1, rb, br.seed, tack);
                dep_total = match dep { None => liquid * (1.0 - (-travel * g / tool.run).exp()) * touch, Some(_) => dep_total * g }.min(liquid * 0.9);
            }
            let stiffen = (((br.hide[1] * (1.0 - br.hide[3]).powi(2)).clamp(0.0, 1.0) - 0.4) / 0.6).clamp(0.0, 1.0);
            if sf.clump && dep.is_none() && !fine && stiffen > 0.0 {
                let bands = (tool.width / (2.0 * tool.hair_radius() * (1.0 + 4.0 * stiffen * stiffen))).clamp(2.0, 48.0);
                let u = (br.rx.clamp(-1.0, 1.0) + 1.0) * 0.5 * bands;
                let (b0, f) = (u.floor(), u - u.floor());
                let h0 = crate::rng::hash2(b0 as i64, id as i64, 0x51C0);
                let band = h0 + (crate::rng::hash2(b0 as i64 + 1, id as i64, 0x51C0) - h0) * smoothstep(0.0, 1.0, f);
                dep_total = (dep_total * (1.0 + 0.6 * stiffen * (2.0 * band - 1.0))).min(liquid * 0.95);
            }
            let share = if windowed { sum_cov / capsule_cover(a, b, rb, fine, (cx0, cy0, cx1, cy1)).max(1e-6) } else { 1.0 };
            let dep_per_w = dep_total * share.min(1.0) / sum_w / px_area;
            let hunger = 0.35 + 0.65 * (1.0 - liquid / full).clamp(0.0, 1.0).powf(1.5);
            let hair = if fine || dep.is_some() { rb } else { (tool.hair_radius() * s).min(rb) };
            let push_k = tool.push * (seg / (2.0 * hair)).clamp(0.0, 1.0) * (hair / rb);
            let off = if dep.is_some() { rb + 1.0 }
                else if sf.clump && stiffen > 0.0 && !fine && br.rx.abs() > 0.7 { (2.0 * tool.hair_radius() * s * (1.0 + 4.0 * stiffen * stiffen)).max(2.0 * hair).min(3.0) }
                else { 2.0 * hair };
            let (spread, mut got_v, mut got_c, mut got_s, mut laid_liq) = (dep.is_none(), 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            let (mut got_l, mut got_h) = (Latent::default(), [0.0f32; 10]);
            let (keep, bhide) = if sf.lean && br.hide[3] > 0.0 {
                let mut h = br.hide; h[3] = 0.0;
                (1.0 - br.hide[3].clamp(0.0, 0.95), if sf.drain { fluid_of(h) } else { h })
            } else { (1.0, if sf.drain { fluid_of(br.hide) } else { br.hide }) };
            let (bcure, do_pickup) = (br.cure, tool.pickup > 0.0);
            for &(i, x, y, wt) in hits.iter() {
                let (v, fl) = (*sf.vol.add(i), if has_dry { crate::drying::fluid((*sf.dry.add(i)).cure) } else { 1.0 });
                if *sf.touched.add(i) != id { *sf.touched.add(i) = id; *sf.floor.add(i) = v * (1.0 - tool.pickup * fl); }
                if do_pickup && v > 1e-6 {
                    let own = if *sf.stroke.add(i) == id { 0.15 } else { 1.0 };
                    let take = (v * if pickup_passes > 1.0 { pickup_fraction(tool.pickup * wt * hunger * own * fl, pickup_passes) } else { tool.pickup * wt * hunger * own * fl }).min((v - *sf.floor.add(i)).max(0.0));
                    if take > 0.0 {
                        let tv = take * px_area;
                        got_v += tv;
                        let picked = sf.pickup_lat(i, take);
                        let l = picked.as_ref().unwrap_or(&*sf.lat.add(i));
                        if !l.parts.is_empty() { got_l.add_parts(l, tv); }
                        for k in 0..lat_len { got_l[k] += l[k] * tv; }
                        if has_dry { got_c += (*sf.dry.add(i)).cure * tv; }
                        if has_solv {
                            let sv = &mut *sf.solv.add(i);
                            if *sv > 0.0 { let ts = (*sv * take / v).min(*sv); *sv -= ts; sf.film_give(i, ts / COAT_UM); got_s += ts / COAT_UM * px_area; }
                        }
                        let hp = sf.take(i, take);
                        for k in 0..hp.len() { got_h[k] += hp[k] * tv; }
                    }
                }
                let takes = if has_rec { *sf.receptive.add(i) } else { 1.0 };
                if dep_per_w > 0.0 && !capped && phi <= 0.0 {
                    let cv = &mut *sf.cover.add(i);
                    *cv = if fine { ((if *sf.vol.add(i) < 1e-6 { 0.0 } else { *cv }) + wt * excl).min(1.0) } else { 1.0 };
                    sf.lay_prepared(i, dep_per_w * wt * takes, keep, &br.lat, bhide, bcure, sf.skim);
                    *sf.stroke.add(i) = id;
                } else if dep_per_w > 0.0 {
                    let mut d = dep_per_w * wt * takes;
                    if let Some((_, from)) = pass_film { d *= film_lay(&sf, i, from, cap * clip.map_or(1.0, |c| c.at(y * w + x).0), id, d); }
                    else if capped {
                        let used = if *sf.laid_id.add(i) == id { *sf.laid.add(i) } else { 0.0 };
                        d = d.min((cap - used).max(0.0));
                        (*sf.laid_id.add(i), *sf.laid.add(i)) = (id, used + d);
                    }
                    if d > 0.0 {
                        let cv = &mut *sf.cover.add(i);
                        *cv = if fine { ((if *sf.vol.add(i) < 1e-6 { 0.0 } else { *cv }) + wt * excl).min(1.0) } else { 1.0 };
                        sf.lay_prepared(i, d * (1.0 - phi), keep, &br.lat, bhide, bcure, sf.skim);
                        if has_solv { *sf.solv.add(i) += d * phi * COAT_UM; }
                        *sf.stroke.add(i) = id;
                        laid_liq += d * px_area;
                    }
                }
                if push_k > 0.0 {
                    let v = *sf.vol.add(i);
                    let m = v * push_k * wt * fl;
                    if m > 1e-6 {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let side = if (px - a.0) * nx + (py - a.1) * ny >= 0.0 { 1.0 } else { -1.0 };
                        let (tx, ty) = (px + (nx * side * 0.75 + mx * 0.45) * off, py + (ny * side * 0.75 + my * 0.45) * off);
                        let mut to = [(0.0f32, 0.0f32, 0.0f32); 4];
                        let n_to = if spread {
                            let (gx, gy) = (tx - 0.5, ty - 0.5);
                            let ((fx, fy), (bx, by)) = ((gx - gx.floor(), gy - gy.floor()), (gx.floor() + 0.5, gy.floor() + 0.5));
                            to = [(bx, by, (1.0 - fx) * (1.0 - fy)), (bx + 1.0, by, fx * (1.0 - fy)), (bx, by + 1.0, (1.0 - fx) * fy), (bx + 1.0, by + 1.0, fx * fy)];
                            4
                        } else { to[0] = (tx, ty, 1.0); 1 };
                        for &(tx, ty, share) in &to[..n_to] {
                            if share <= 0.0 { continue; }
                            let inside = tx >= ox as f32 && ty >= oy as f32 && (tx as usize) < w.min(ox + sf.w) && (ty as usize) < h.min(oy + sf.h);
                            if inside && tx >= lim.0 as f32 && ty >= lim.1 as f32 && (tx as usize) < lim.2 && (ty as usize) < lim.3 {
                                let (tx, ty) = (tx as usize, ty as usize);
                                let j = (ty - oy) * bw_buf + tx - ox;
                                let m = m * share * clip.map_or(1.0, |c| c.at(ty * w + tx).0) * sf.takes(j);
                                let (sol, vi) = (if has_solv { *sf.solv.add(i) / COAT_UM } else { 0.0 }, *sf.vol.add(i));
                                let ms = if sol > 0.0 && vi > 0.0 { (sol * m / vi).min(sol) } else { 0.0 };
                                let (m, ms) = if let Some((_, from)) = pass_film.filter(|_| j != i && m > 0.0) {
                                    let f = film_lay(&sf, j, from, cap * clip.map_or(1.0, |c| c.at(ty * w + tx).0), id, m + ms);
                                    (m * f, ms * f)
                                } else if capped && j != i && m > 0.0 {
                                    let used = if *sf.laid_id.add(j) == id { *sf.laid.add(j) } else { 0.0 };
                                    let room = (cap - used).max(0.0);
                                    let f = if m + ms > room { room / (m + ms) } else { 1.0 };
                                    (*sf.laid_id.add(j), *sf.laid.add(j)) = (id, used + (m + ms) * f);
                                    (m * f, ms * f)
                                } else { (m, ms) };
                                if j != i && m > 0.0 {
                                    if ms > 0.0 { let si = &mut *sf.solv.add(i); let mu = (ms * COAT_UM).min(*si); *si -= mu; sf.film_give(i, mu / COAT_UM); *sf.solv.add(j) += mu; }
                                    let cure = if has_dry { (*sf.dry.add(i)).cure } else { 0.0 };
                                    let cj = &mut *sf.cover.add(j);
                                    *cj = if fine { ((if *sf.vol.add(j) < 1e-6 { 0.0 } else { *cj }) + (m / v.max(1e-9)).min(1.0) * *sf.cover.add(i)).min(1.0) } else { 1.0 };
                                    let (hd, picked) = sf.take_with_lat(i, m);
                                    sf.add(j, m, picked.as_ref().unwrap_or(&*sf.lat.add(i)), hd, cure);
                                }
                            }
                        }
                    }
                }
            }
            if phi > 0.0 || pass_film.is_some() {
                let gone = (laid_liq + dep_total * (1.0 - share.min(1.0))).min(liquid);
                br.vol = (br.vol - gone * (1.0 - phi)).max(0.0);
                br.solvent = (br.solvent - gone * phi).max(0.0);
            } else if !has_rec { br.vol = (br.vol - dep_total).max(0.0); }
            else { br.vol = (br.vol - dep_total * (sum_r / sum_w).min(1.0)).max(0.0); }
            br.solvent += got_s;
            if got_v > 0.0 {
                for k in 0..lat_len { got_l[k] /= got_v; }
                got_l.scale_parts(1.0 / got_v);
                for g in &mut got_h { *g /= got_v; }
                br.cure = mix_cure(br.cure, br.vol, got_c / got_v, got_v);
                crate::wet::mix_into_n(&mut br.vol, &mut br.lat, &mut br.hide, got_v, &got_l, got_h, lat_len);
            }
            let pad = (off + 2.0) as usize;
            grow(bounds, x0.saturating_sub(pad).max(ox), y0.saturating_sub(pad).max(oy), (x1 + pad).min(ox + sf.w), (y1 + pad).min(oy + sf.h));
        });
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Touch { pub at: (f32, f32), pub pressure: f32, pub drag: (f32, f32), pub twist: f32, pub angle: f32 }
impl Touch {
    pub fn at(x: f32, y: f32) -> Self { Touch { at: (x, y), pressure: 0.6, drag: (0.0, 0.0), twist: 0.0, angle: 0.0 } }
    pub fn pressure(mut self, p: f32) -> Self { self.pressure = p; self }
    pub fn drag(mut self, dx: f32, dy: f32) -> Self { self.drag = (dx, dy); self }
    pub fn twist(mut self, a: f32) -> Self { self.twist = a; self }
    pub fn angle(mut self, a: f32) -> Self { self.angle = a; self }
    pub fn validate(&self) -> Result<(), String> {
        for (name, v) in [("at.x", self.at.0), ("at.y", self.at.1), ("pressure", self.pressure), ("drag.x", self.drag.0), ("drag.y", self.drag.1), ("twist", self.twist), ("angle", self.angle)] {
            if !v.is_finite() { return Err(format!("Touch {name} is not finite: {v}")); }
        }
        Ok(())
    }
    #[track_caller] pub(crate) fn assert_valid(&self) { if let Err(e) = self.validate() { panic!("{e}"); } }
}

pub(crate) fn root_area(kind: Kind) -> f32 {
    use std::f32::consts::PI;
    match kind { Kind::Round | Kind::Rigger | Kind::Blender => PI, Kind::Filbert => PI * 0.3, Kind::Flat => 0.72, Kind::Fan => 0.4 }
}
pub(crate) fn touch_half(tool: &Tool, p: f32, s: f32) -> f32 { tool.width * 0.5 * s * (0.45 + 0.55 * p) * (1.0 + tool.splay * (p - 0.5)) * cone(tool, p, 1.0) }
pub(crate) fn touch_rb(tool: &Tool, p: f32, s: f32) -> f32 {
    let spacing = touch_half(tool, p, s) * (root_area(tool.kind) / tool.bristles.max(1) as f32).sqrt();
    (tool.hair_radius() * s).max(1.4 * spacing).max(0.75)
}
pub(crate) fn touch_footprint(tool: &Tool, t: &Touch, scale: f32, w: usize, h: usize) -> Option<Rect> {
    touch_footprint_checked(tool, t, scale, w, h).unwrap_or_else(|| panic!("non-finite touch footprint (touch or tool parameters)"))
}
pub(crate) fn touch_footprint_checked(tool: &Tool, t: &Touch, s: f32, w: usize, h: usize) -> Option<Option<Rect>> {
    let p = t.pressure.clamp(0.0, 1.0);
    let half = tool.width * 0.5 * s * (1.0 + tool.splay.abs() * 0.5);
    let reach = half * ROOT_MAX * std::f32::consts::SQRT_2 * (1.0 + 0.3 * tool.splay.abs()) * (1.0 + 0.5 * (LEN_MAX - 1.0));
    let pad = reach + 3.0 * (touch_rb(tool, p, s) + 1.0) + 4.0;
    let ((x0, y0), (x1, y1)) = ((t.at.0 * s + t.drag.0.min(0.0) * s, t.at.1 * s + t.drag.1.min(0.0) * s), (t.at.0 * s + t.drag.0.max(0.0) * s, t.at.1 * s + t.drag.1.max(0.0) * s));
    if !(pad.is_finite() && x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) { return None; }
    let c = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
    let r = (c((x0 - pad).floor(), w), c((y0 - pad).floor(), h), c((x1 + pad).ceil() + 1.0, w), c((y1 + pad).ceil() + 1.0, h));
    Some((r.2 > r.0 && r.3 > r.1).then_some(r))
}

pub(crate) unsafe fn touch_on(sf: Surf, held: &mut Held, t: &Touch, clip: Option<Clip<'_>>, id: u32, scratch: &mut Vec<f32>) -> Bounds {
    t.assert_valid();
    let (mut bounds, s, tool, full, p) = (None, sf.scale, held.tool.clone(), held.full(), t.pressure.clamp(0.0, 1.0));
    let ((cx, cy), (dx, dy)) = ((t.at.0 * s, t.at.1 * s), (t.drag.0 * s, t.drag.1 * s));
    let (rb, lim) = (touch_rb(&tool, p, s), limit(touch_footprint_checked(&tool, t, s, sf.fw, sf.fh)));
    let steps = (TOUCH_STEPS + ((dx * dx + dy * dy).sqrt() / rb.max(1.0)).ceil() as usize).min(64);
    let at = |k: usize| { let u = (k as f32 + 0.5) / steps as f32; (u, p * (std::f32::consts::PI * u).sin().max(0.0).sqrt()) };
    let reach_of = |b: &Bristle, pk: f32| (pk - b.thresh) / (1.0 - b.thresh).max(1e-3);
    let spacing_u = touch_half(&tool, p, s) / s * (root_area(tool.kind) / held.bristles.len().max(1) as f32).sqrt();
    let film = TOUCH_FILM * tool.lay * spacing_u * spacing_u * (0.4 + 0.6 * p);
    let sums: Vec<f32> = held.bristles.iter().map(|b| (0..steps).map(|k| reach_of(b, at(k).1).max(0.0)).sum()).collect();
    for b in &mut held.bristles { b.prev = [None, None]; }
    let mut run_touch = |mut win: Option<&mut crate::engine7::window::Window>| {
        for k in 0..steps {
            let (u, pk) = at(k);
            let (half, (st, ct), (hx, hy)) = (touch_half(&tool, pk, s), (t.angle + t.twist * u).sin_cos(), (cx + dx * u, cy + dy * u));
            for (bi, b) in held.bristles.iter_mut().enumerate() {
                let reach = reach_of(b, pk);
                if reach <= 0.0 { b.prev[0] = None; continue; }
                let spread = (1.0 + tool.splay * pk * 0.3) * (1.0 + 0.5 * (b.len - 1.0));
                let (ox, oy) = (b.rx * half * spread, b.ry * half * spread);
                let cur = (hx + ox * ct - oy * st, hy + ox * st + oy * ct);
                let prev = b.prev[0].unwrap_or(cur);
                let v = film * ((b.vol + b.solvent) / full).min(1.0) * reach / sums[bi].max(1e-6);
                if let Some(w) = win.as_deref_mut() {
                    unsafe { crate::engine7::exchange::exchange_with(sf, b, &tool, prev, cur, rb, reach, full, Some(v), 1.0, clip, id, scratch, &mut bounds, lim, w) };
                } else {
                    unsafe { exchange(sf, b, &tool, prev, cur, rb, reach, full, Some(v), 1.0, clip, id, scratch, &mut bounds, lim) };
                }
                b.prev[0] = Some(cur);
            }
        }
    };
    if sf.e7 { crate::engine7::window::with(|w| run_touch(Some(w))); } else { run_touch(None); }
    bounds.map(|(x0, y0, x1, y1)| (x0 - sf.ox, y0 - sf.oy, x1 - sf.ox, y1 - sf.oy))
}

#[derive(Clone, Debug)]
pub struct Spatter { pub at: (f32, f32), pub toward: (f32, f32), pub spread: f32, pub force: f32, pub seed: u64 }
impl Spatter {
    pub fn validate(&self) -> Result<(), String> {
        for (name, v) in [("at.x", self.at.0), ("at.y", self.at.1), ("toward.x", self.toward.0), ("toward.y", self.toward.1), ("spread", self.spread), ("force", self.force)] {
            if !v.is_finite() { return Err(format!("Spatter {name} is not finite: {v}")); }
        }
        Ok(())
    }
    #[track_caller] pub(crate) fn assert_valid(&self) { if let Err(e) = self.validate() { panic!("{e}"); } }
}

#[allow(clippy::too_many_arguments)]
unsafe fn lay_droplet(sf: &Surf, i: usize, v: f32, phi: f32, cap: f32, capped: bool, id: u32, lat: &Latent, hide: Prop, cure: f32) -> f32 {
    let mut d = v.max(0.0);
    unsafe {
        if capped {
            let used = if *sf.laid_id.add(i) == id { *sf.laid.add(i) } else { 0.0 };
            d = d.min((cap - used).max(0.0));
            (*sf.laid_id.add(i), *sf.laid.add(i)) = (id, used + d);
        }
        if d > 0.0 {
            *sf.cover.add(i) = 1.0;
            sf.add(i, d * (1.0 - phi), lat, hide, cure);
            if phi > 0.0 && !sf.solv.is_null() { *sf.solv.add(i) += d * phi * COAT_UM; }
            *sf.stroke.add(i) = id;
        }
    }
    d
}

impl Canvas {
    pub fn spatter(&mut self, held: &mut Held, sp: &Spatter, clip: Option<&Mask>) -> usize {
        held.tool.assert_valid(); sp.assert_valid();
        if self.engine < 3 { self.assert_thinner_supported(held.holds_solvent(), "Canvas::spatter"); }
        if let Some(m) = clip { self.check_mask(m); }
        self.tally.touch();
        let (id, mm_per_px, sf) = (self.next_stroke_ids(1), self.px_mm(), self.surf());
        let (s, mut rng, force, full, n) = (sf.scale, Rng::new(sp.seed), sp.force.clamp(0.0, 1.0), held.full(), held.bristles.len().max(1) as f32);
        let per_vol = 0.08 * (held.tool.width * s * mm_per_px).max(0.5).powi(3) / (full * n);
        let mut budget: Vec<f32> = held.bristles.iter().map(|b| {
            let liquid = b.vol + b.solvent;
            let stiff = (b.hide[1] * b.vol / liquid.max(1e-9)).clamp(0.0, 1.0);
            let fluid = ((1.0 - stiff) * (1.0 + b.hide[3].clamp(0.0, 0.9))).clamp(0.0, 1.5);
            (liquid - full * (0.2 + 0.6 * stiff)).max(0.0) * (force.powf(0.8) * (0.15 + 0.6 * fluid)).clamp(0.0, 0.95)
        }).collect();
        let total: f32 = budget.iter().sum();
        if total <= 0.0 { return 0; }
        let stiff_mean = held.bristles.iter().map(|b| b.hide[1] * b.vol / (b.vol + b.solvent).max(1e-9)).sum::<f32>() / n;
        let r_med = (0.32 * (1.25 - force) * (0.6 + 0.8 * stiff_mean)).clamp(0.04, 1.2);
        let (reach, dir, spread, px_mm2, (cx0, cy0)) = ((sp.toward.0.hypot(sp.toward.1)).max(1e-3), sp.toward.1.atan2(sp.toward.0), sp.spread.clamp(0.0, 1.5), mm_per_px * mm_per_px, (sp.at.0 * s, sp.at.1 * s));
        let (mut bounds, mut count, mut left, mut guard) = (None, 0usize, total, 0);
        let (mut cum, mut cells, mut spill) = (Vec::with_capacity(budget.len()), Vec::new(), Vec::new());
        while left > total * 0.002 && guard < 40000 {
            guard += 1;
            cum.clear();
            let mut acc = 0.0;
            for &v in &budget { acc += v; cum.push(acc); }
            if acc <= 0.0 { break; }
            let pick = rng.f() * acc;
            let bi = cum.iter().position(|&c| c >= pick).unwrap_or(budget.len() - 1);
            let r = (r_med * (0.55 * rng.normal()).exp()).clamp(0.03, 2.5);
            let take = ((4.0 / 3.0) * std::f32::consts::PI * r * r * r / per_vol).min(budget[bi]);
            budget[bi] -= take; left -= take;
            let b = &mut held.bristles[bi];
            let solvent_share = b.solvent / (b.vol + b.solvent).max(1e-9);
            b.vol = (b.vol - take * (1.0 - solvent_share)).max(0.0);
            b.solvent = (b.solvent - take * solvent_share).max(0.0);
            let th = dir + (0.5 * spread * rng.normal()).clamp(-1.2 * spread, 1.2 * spread);
            let d = reach * (0.35 + 0.65 * rng.f()) * (r / r_med).powf(0.25).clamp(0.5, 1.6);
            let (st, ct) = th.sin_cos();
            let (px, py) = (cx0 + ct * d * s, cy0 + st * d * s);
            let r_land = r * (2.2 - 0.9 * (b.hide[1] * (1.0 - solvent_share)).clamp(0.0, 1.0)) / mm_per_px;
            let sq = (1.0 + 1.2 * force * (d / reach) * rng.f()).sqrt();
            let (ra, rb) = ((r_land * sq).max(0.35), (r_land / sq).max(0.35));
            let area_px = std::f32::consts::PI * ra * rb;
            let coats_mean = take * per_vol / (area_px * px_mm2).max(1e-9) * 1000.0 / COAT_UM;
            let ext = ra.max(rb) + 1.0;
            let ((x0, x1), (y0, y1)) = (((px - ext).floor() as i64, (px + ext).ceil() as i64), ((py - ext).floor() as i64, (py + ext).ceil() as i64));
            let (lat, hide, cure) = (b.lat.clone(), b.hide, b.cure);
            cells.clear();
            let mut wsum = 0.0;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if x < 0 || y < 0 || x as usize >= sf.fw || y as usize >= sf.fh { continue; }
                    let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                    let q = ((dx * ct + dy * st) / ra).powi(2) + ((-dx * st + dy * ct) / rb).powi(2);
                    let w = if q < 1.0 { (1.0 - q).sqrt() } else if ra < 1.0 && q < 2.0 { 0.15 * (2.0 - q) } else { 0.0 };
                    if w > 0.0 { wsum += w; cells.push((x as usize, y as usize, w)); }
                }
            }
            if wsum <= 0.0 { continue; }
            let capped = solvent_share > 0.0 && !sf.laid.is_null() && !sf.laid_id.is_null();
            let cap = if capped { crate::thinner::stroke_limit_um(solvent_share) / COAT_UM } else { f32::INFINITY };
            let mut landed = false;
            spill.clear();
            for &(x, y, w) in &cells {
                if x < sf.ox || y < sf.oy || x >= sf.ox + sf.w || y >= sf.oy + sf.h { continue; }
                let m = clip.map_or(1.0, |m| m.data[y * sf.fw + x]);
                if m <= 0.0 { continue; }
                let v = coats_mean * area_px * w / wsum * m;
                let d = unsafe { lay_droplet(&sf, (y - sf.oy) * sf.w + x - sf.ox, v, solvent_share, cap, capped, id, &lat, hide, cure) };
                if v - d > 0.0 { spill.push((x, y, v - d)); }
                if d > 0.0 { grow(&mut bounds, x - sf.ox, y - sf.oy, x - sf.ox + 1, y - sf.oy + 1); landed = true; }
            }
            for &(x, y, v) in &spill {
                let (share, mut rem) = (v / 8.0, v);
                for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if rem <= 0.0 || nx < sf.ox as i64 || ny < sf.oy as i64 || nx >= (sf.ox + sf.w) as i64 || ny >= (sf.oy + sf.h) as i64 { continue; }
                    let (nx, ny) = (nx as usize, ny as usize);
                    if clip.is_some_and(|m| m.data[ny * sf.fw + nx] <= 0.0) { continue; }
                    let d = unsafe { lay_droplet(&sf, (ny - sf.oy) * sf.w + nx - sf.ox, share.min(rem), solvent_share, cap, capped, id, &lat, hide, cure) };
                    if d > 0.0 { rem -= d; grow(&mut bounds, nx - sf.ox, ny - sf.oy, nx - sf.ox + 1, ny - sf.oy + 1); }
                }
            }
            if landed { count += 1; }
        }
        if let Some((x0, y0, x1, y1)) = bounds { self.wet.touch(x0, y0, x1, y1); }
        count
    }
}

pub(crate) fn ground_draw(cap: &mut f32, v: f32, t: f32, hd: &mut Prop) -> f32 {
    if *cap <= 0.0 { return t; }
    let take = (*cap).min(0.8 * v * OIL_SHARE * hd[4].max(0.0));
    if take <= 0.0 { return t; }
    *cap -= take;
    let lean = (take / (t * OIL_SHARE * hd[4].max(0.0)).max(1e-9)).min(0.9);
    hd[4] *= 1.0 - lean;
    hd[1] = (hd[1] * (1.0 + lean) * (1.0 + lean)).min(1.0);
    (t - take).max(0.0)
}

pub(crate) fn ground_drain(cap: &mut f32, t: f32, hd: &mut Prop) -> f32 {
    if *cap <= 0.0 || t <= 0.0 { return t; }
    let (floor, packed, top) = (hd[6].max(0.0), hd[7].clamp(0.0, 1.0), surface_oil(hd));
    if packed >= 1.0 || top <= floor { return t; }
    let q = hd[8].clamp(0.05, 0.95);
    let r = q * (top - floor) / (1.0 - q + q * top);
    let fluid = t * (1.0 - packed);
    let take = (*cap).min(fluid * r);
    if take <= 0.0 { return t; }
    *cap -= take;
    let u = (take / r).min(fluid);
    let (left, under) = ((t - take).max(1e-9), packed * t + u - take);
    hd[0] *= t / (t - take);
    hd[7] = (under / left).clamp(0.0, 1.0);
    hd[4] = ((under * floor + (fluid - u) * top) / left).max(0.0);
    t - take
}

pub(crate) fn take_from(hd: &mut Prop, vol: f32, v: f32) -> Prop {
    let mut got = fluid_of(*hd);
    let packed = hd[7].clamp(0.0, 1.0);
    if packed <= 0.0 || vol <= 0.0 || v <= 0.0 { return got; }
    let (o, floor, top, v) = (hd[4].max(0.0), hd[6].max(0.0), surface_oil(hd), v.min(vol));
    let from_top = v.min(vol * (1.0 - packed));
    let from_packed = v - from_top;
    got[4] = (top * from_top + floor.min(o) * from_packed) / v;
    let left = vol - v;
    if left > 1e-9 {
        hd[4] = ((o * vol - got[4] * v) / left).max(0.0);
        hd[7] = ((packed * vol - from_packed) / left).clamp(0.0, 1.0);
    }
    got
}

#[inline] pub(crate) fn fluid_of(mut hd: Prop) -> Prop { hd[7] = 0.0; hd }
pub(crate) fn skim_top(hd: &mut Prop, vol: f32, buried: f32) -> Prop { let mut below = *hd; *hd = take_from(&mut below, vol, vol - buried); below }
pub(crate) fn restore_buried(hd: &mut Prop, below: &Prop, share: f32) { for k in 4..hd.len() { hd[k] += (below[k] - hd[k]) * share; } }
pub(crate) fn surface_oil(hd: &Prop) -> f32 {
    let (o, floor, packed) = (hd[4].max(0.0), hd[6].max(0.0), hd[7].clamp(0.0, 1.0));
    if packed < 1.0 - 1e-4 { ((o - packed * floor) / (1.0 - packed)).max(floor.min(o)) } else { o }
}

#[derive(Clone)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Knife {
    pub width: f32, vol: f32, solvent: f32, lat: Latent, hide: Prop, cure: f32,
    shows_packing: bool, spectral_films: bool, volume_latent: bool,
}

impl std::fmt::Debug for Knife {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Knife").field("width", &self.width).field("vol", &self.vol).field("solvent", &self.solvent)
            .field("lat", &self.lat).field("hide", &if self.shows_packing { &self.hide[..] } else { &self.hide[..5] })
            .field("cure", &self.cure).finish()
    }
}

impl Knife {
    pub fn check_path(pts: &[(f32, f32)], scale: f32) -> Result<(), &'static str> {
        if pts.is_empty() || pts.len() > 2000 || !(scale.is_finite() && scale > 0.0)
            || pts.iter().any(|&(x, y)| !x.is_finite() || !y.is_finite() || x.abs() > 20_000.0 || y.abs() > 20_000.0)
        { return Err("points must be finite and on or near the canvas (at most 2000)"); }
        let length = crate::path::length(pts) * scale;
        if !length.is_finite() || length > 70_000.0 { return Err("path is too long to sample"); }
        Ok(())
    }
    pub fn new(width: f32) -> Self {
        Knife { width: if width.is_finite() { width.clamp(1.0, 1000.0) } else { 1.0 }, vol: 0.0, solvent: 0.0, lat: Latent::default(), hide: [0.0; 10], cure: 0.0, shows_packing: false, spectral_films: false, volume_latent: false }
    }
    pub fn with_engine(mut self, engine: u32) -> Self { self.volume_latent = engine >= crate::PIGMENT_MIXER; self }
    pub fn with_packing(mut self, on: bool) -> Self { self.shows_packing = on; self }
    pub fn full(&self) -> f32 { self.width * self.width * 24.0 }
    pub fn load(&mut self, paint: Paint, amount: f32) {
        if !(0.0..=1.0).contains(&amount) || !self.width.is_finite() || !(1.0..=1000.0).contains(&self.width) { return; }
        let paint = if self.volume_latent { paint.with_engine(crate::PIGMENT_MIXER) } else { paint };
        self.volume_latent = paint.volume_latent;
        let liquid = amount * self.full();
        let v = liquid * (1.0 - paint.thinner);
        if v > 0.0 { self.spectral_films = (self.vol > 1e-9 && self.spectral_films) || paint.spectral_films; }
        self.solvent += liquid * paint.thinner;
        let lat = paint.latent();
        self.cure = mix_cure(self.cure, self.vol, 0.0, v);
        mix_into(&mut self.vol, &mut self.lat, &mut self.hide, v, &lat, paint.prop());
    }
    pub fn paint(&self) -> Option<Paint> {
        if self.vol <= 1e-9 { return None; }
        let color = if self.volume_latent { crate::mixer::decode9(&self.lat) } else { crate::mixer::decode(&self.lat) };
        let p = Paint::km(color, self.hide[0], self.hide[1].clamp(0.0, 1.0)).with_drying(self.hide[2]);
        Some(Paint { pigment_latent: Some(self.lat.color), spectral_films: self.spectral_films, volume_latent: self.volume_latent, parts: self.lat.parts.clone(), solvent: self.hide[3], oil: self.hide[4], packed: self.hide[5], floor: self.hide[6], oil_volume: self.hide[8], thinner: self.solvent / (self.vol + self.solvent), ..p })
    }
    pub fn wipe(&mut self) { self.vol = 0.0; self.solvent = 0.0; self.spectral_films = false; }
    pub fn fullness(&self) -> f32 { (self.vol + self.solvent) / self.full() }
    pub fn carried_parts(&self) -> &[(usize, f32)] { if self.vol > 0.0 { &self.lat.parts } else { &[] } }
}

unsafe fn knife_add(sf: &Surf, i: usize, v: f32, k: &Knife, skim: bool) {
    unsafe {
        if !skim { sf.add(i, v, &k.lat, k.hide, k.cure); }
        else { Surf { skim: SKIM_COATS, ..*sf }.lay(i, v, &k.lat, k.hide, k.cure); }
    }
}

impl Canvas {
    pub fn knife(&mut self, k: &mut Knife, pts: &[(f32, f32)], pressure: (f32, f32), angle: Option<f32>, lay: bool, lift: f32) {
        k.volume_latent = self.engine >= crate::PIGMENT_MIXER;
        if Knife::check_path(pts, self.f.scale).is_err() || !pressure.0.is_finite() || !pressure.1.is_finite() || angle.is_some_and(|a| !a.is_finite()) || !lift.is_finite() || !(k.width.is_finite() && (1.0..=1000.0).contains(&k.width)) { return; }
        self.assert_thinner_supported(k.solvent > 0.0, "Canvas::knife");
        k.spectral_films = self.spectral_films();
        self.tally.stroke(&Tool::hog_flat(k.width), pts, self.mm_per_unit);
        let (id, tears, skim) = (self.next_stroke_ids(1), self.engine >= 5, self.knife_skim);
        let (mut held, mut held_solvent, tseed) = (0.0f32, 0.0f32, (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x7EA2);
        let (height, s_mm, sf) = (self.height.as_ptr(), self.px_mm(), self.surf());
        let (s, px_area) = (sf.scale, 1.0 / (sf.scale * sf.scale));
        let p: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * s, y * s)).collect();
        let path = if p.len() >= 2 { densify(&p) } else { vec![p[0], p[0]] };
        let mut arc = vec![0.0f32; path.len()];
        for i in 1..path.len() { arc[i] = arc[i - 1] + ((path[i].0 - path[i - 1].0).powi(2) + (path[i].1 - path[i - 1].1).powi(2)).sqrt(); }
        let (total, half) = (arc[arc.len() - 1].max(1e-6), k.width * s * 0.5);
        let (tear_d, tear_u) = (((0.9 * s_mm).min(1.0 / 3.0), (2.7 * s_mm).min(0.5)), (4.0f32.min(half * 0.5).max(1.0), 11.0f32.min(half * 0.5).max(1.0)));
        let (fw, fh) = (sf.fw as isize, sf.fh as isize);
        let pix = |x: f32, y: f32| -> Option<usize> {
            let (xi, yi) = (x.floor() as isize, y.floor() as isize);
            (xi >= sf.ox as isize && yi >= sf.oy as isize && xi < (sf.ox + sf.w) as isize && yi < (sf.oy + sf.h) as isize && xi < fw && yi < fh)
                .then(|| (yi as usize - sf.oy) * sf.w + xi as usize - sf.ox)
        };
        let (mut bounds, n, mut j, mut last) = (None, ((total / 0.7).ceil() as usize).max(1), 0usize, (path[0], (1.0f32, 0.0f32)));
        let (nb, reach) = (((2.0 * half / 0.7).ceil() as usize).max(2), ((FLEX_MM / (s_mm * 0.7)).ceil() as usize).max(1));
        let (mut blade, mut hs, mut rest, mut deq) = (Vec::with_capacity(nb + 1), Vec::with_capacity(nb + 1), Vec::with_capacity(nb + 1), std::collections::VecDeque::with_capacity(nb + 1));
        for t in 0..=n {
            let d = total * t as f32 / n as f32;
            while j + 1 < path.len() - 1 && arc[j + 1] < d { j += 1; }
            let (a, b) = (path[j], path[(j + 1).min(path.len() - 1)]);
            let f = ((d - arc[j]) / (arc[(j + 1).min(path.len() - 1)] - arc[j]).max(1e-6)).clamp(0.0, 1.0);
            let c = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let m = dx.hypot(dy);
            let dir = if m > 1e-6 { (dx / m, dy / m) } else { last.1 };
            last = (c, dir);
            let e = match angle { Some(a) => (a.cos(), a.sin()), None => (-dir.1, dir.0) };
            let gap = 300.0 * (1.0 - (pressure.0 + (pressure.1 - pressure.0) * (d / total)).clamp(0.0, 1.0)).powf(1.5);
            blade.clear();
            for q in 0..=nb {
                let u = -half + 2.0 * half * q as f32 / nb as f32;
                let (x, y) = (c.0 + e.0 * u, c.1 + e.1 * u);
                if let Some(i) = pix(x, y) && blade.last().map(|b: &(usize, f32, (f32, f32))| b.0) != Some(i) { blade.push((i, u / half, (x, y))); }
            }
            if blade.is_empty() { continue; }
            hs.clear();
            for b in &blade { hs.push(unsafe { *height.add(b.0) }); }
            rest.resize(hs.len(), f32::MIN);
            deq.clear();
            let (blen, r) = (hs.len(), reach);
            for i in 0..blen + r {
                if i < blen {
                    let v = hs[i];
                    while deq.back().is_some_and(|&j| hs[j] <= v) { deq.pop_back(); }
                    deq.push_back(i);
                }
                if i >= r {
                    let center = i - r;
                    while deq.front().is_some_and(|&j| j + r < center) { deq.pop_front(); }
                    rest[center] = hs[*deq.front().unwrap()];
                }
            }
            for (bi, &(i, u, (x, y))) in blade.iter().enumerate() {
                let plane = rest[bi] + gap;
                let tn = if tears { crate::surface::vnoise(u * tear_u.0 + 7.0, d * tear_d.0, tseed) * 0.7 + crate::surface::vnoise(u * tear_u.1, d * tear_d.1, tseed ^ 0x51) * 0.3 } else { 0.5 };
                unsafe {
                    let (v, sol) = (*sf.vol.add(i), if sf.solv.is_null() { 0.0 } else { *sf.solv.add(i) / COAT_UM });
                    let (top, fl) = (*height.add(i) + (v + sol) * COAT_UM, if sf.dry.is_null() { 1.0 } else { crate::drying::fluid((*sf.dry.add(i)).cure) });
                    if top > plane && v > 1e-6 {
                        let cut = ((top - plane) / COAT_UM).min(v + sol) * fl;
                        let (ex, ex_s) = (cut * v / (v + sol), cut * sol / (v + sol));
                        if ex <= 1e-7 { continue; }
                        let l = sf.pickup_lat(i, ex).unwrap_or_else(|| (*sf.lat.add(i)).clone());
                        let cure = if sf.dry.is_null() { 0.0 } else { (*sf.dry.add(i)).cure };
                        let hd = sf.take(i, ex);
                        if !sf.solv.is_null() { *sf.solv.add(i) -= ex_s * COAT_UM; }
                        let o = half * u.signum() * 0.2 + 1.5 * u.signum();
                        if let Some(jx) = (u.abs() > 0.85).then(|| pix(x + e.0 * o, y + e.1 * o)).flatten() {
                            sf.add(jx, ex, &l, hd, cure);
                            if !sf.solv.is_null() { *sf.solv.add(jx) += ex_s * COAT_UM; }
                            *sf.cover.add(jx) = 1.0;
                            grow(&mut bounds, (x + e.0 * o) as usize, (y + e.1 * o) as usize, (x + e.0 * o) as usize + 1, (y + e.1 * o) as usize + 1);
                        } else {
                            let tv = ex * px_area;
                            k.solvent += ex_s * px_area;
                            k.cure = mix_cure(k.cure, k.vol, cure, tv);
                            mix_into(&mut k.vol, &mut k.lat, &mut k.hide, tv, &l, hd);
                        }
                    } else if lay && top < plane && tears && plane - top <= 2.0 * gap + PRESS_IN_UM && (plane - top > (2.0 * gap + PRESS_IN_UM) * (0.45 + 1.1 * tn) || u.abs() > 0.72 && tn < (u.abs() - 0.72) / 0.28 * 1.1 || d < (1.0 + 7.0 * tn) / s_mm) {
                        if k.vol > 1e-9 && *sf.stroke.add(i) != id {
                            let liquid = k.vol + k.solvent;
                            let hold = ((plane - top) / COAT_UM).min(liquid / px_area * 0.25) * px_area;
                            let solvent = hold * k.solvent / liquid;
                            k.solvent -= solvent; held_solvent += solvent;
                            k.vol -= hold - solvent; held += hold - solvent;
                        }
                    } else if lay && top < plane && plane - top <= (2.0 * gap + PRESS_IN_UM) * if tears { 0.45 + 1.1 * tn } else { 1.0 } && k.vol > 1e-9 {
                        let liquid = k.vol + k.solvent;
                        let give = ((plane - top) / COAT_UM).min(liquid / px_area * 0.25);
                        let phi = k.solvent / liquid;
                        if give > 1e-7 {
                            knife_add(&sf, i, give * (1.0 - phi), k, skim);
                            if !sf.solv.is_null() { *sf.solv.add(i) += give * phi * COAT_UM; }
                            *sf.cover.add(i) = 1.0;
                            k.vol = (k.vol - give * (1.0 - phi) * px_area).max(0.0);
                            k.solvent = (k.solvent - give * phi * px_area).max(0.0);
                        }
                    }
                    *sf.stroke.add(i) = id;
                    grow(&mut bounds, x as usize, y as usize, x as usize + 1, y as usize + 1);
                }
            }
        }
        if lift > 0.0 && k.vol > 1e-9 {
            let ((c, dir), phi, leave) = (last, k.solvent / (k.vol + k.solvent), (k.vol + k.solvent) * lift.clamp(0.0, 1.0));
            let e = match angle { Some(a) => (a.cos(), a.sin()), None => (-dir.1, dir.0) };
            let mut cells = Vec::new();
            for q in 0..=nb {
                let u = -half + 2.0 * half * q as f32 / nb as f32;
                for back in [0.0f32, 1.0, 2.0] {
                    let (x, y) = (c.0 + e.0 * u + dir.0 * back, c.1 + e.1 * u + dir.1 * back);
                    if let Some(i) = pix(x, y) {
                        let t = if tears { smoothstep(0.25, 0.65, crate::surface::vnoise(u / half * 6.0 + 3.0, back, tseed ^ 0x11F7)) } else { 1.0 };
                        cells.push((i, (1.0 - (u / half).powi(2)).max(0.2) * (1.0 - 0.3 * back) * t, (x, y)));
                    }
                }
            }
            let tw: f32 = cells.iter().map(|c| c.1).sum();
            if tw > 0.0 {
                for (i, wgt, (x, y)) in cells {
                    let v = leave * wgt / tw / px_area;
                    unsafe {
                        knife_add(&sf, i, v * (1.0 - phi), k, skim);
                        if !sf.solv.is_null() { *sf.solv.add(i) += v * phi * COAT_UM; }
                        *sf.cover.add(i) = 1.0; *sf.stroke.add(i) = id;
                    }
                    grow(&mut bounds, x as usize, y as usize, x as usize + 1, y as usize + 1);
                }
                k.vol = (k.vol - leave * (1.0 - phi)).max(0.0);
                k.solvent = (k.solvent - leave * phi).max(0.0);
            }
        }
        k.vol += held; k.solvent += held_solvent;
        if let Some((x0, y0, x1, y1)) = bounds.map(|(x0, y0, x1, y1)| (x0 - sf.ox, y0 - sf.oy, x1 - sf.ox, y1 - sf.oy)) { self.wet.touch(x0, y0, x1, y1); }
    }
}

#[cfg(test)]
mod kernel_traps {
    use super::*;
    use crate::color::hex;

    #[test]
    fn ploughing_films_at_the_threshold_leaves_the_recorded_cure() {
        let mut c = Canvas::new(600, 2.0, hex("#e8e0d0")).with_size_mm(440.0).with_engine(2);
        c.wait(1.0);
        let (n, lat, mut rng) = (c.f.w * c.f.h, Paint::body(hex("#50586a")).latent(), Rng::new(9));
        for i in 0..n {
            let thin = rng.f() < 0.5;
            c.wet.vol[i] = if thin { 1.0e-5 * (1.0 + 0.05 * rng.f()) } else { 2e-3 };
            c.wet.lat[i] = lat.clone();
            c.wet.clock.px[i].cure = if thin { 0.1 } else { 0.05 };
        }
        c.wet.dirty = Some((0, 0, c.f.w, c.f.h));
        let before: Vec<f32> = c.wet.clock.px.iter().map(|p| p.cure).collect();
        let mut h = Held::new(Tool { pickup: 0.0, push: 1.0, ..Tool::filbert(12.0) }, 4);
        for (k, y) in [150.0f32, 250.0, 350.0].into_iter().enumerate() {
            c.drag(&mut h, &Gesture::line((80.0, y), (920.0, y + 30.0 * k as f32)).pressure(0.8, 0.8), None);
        }
        assert!((0..n).filter(|&i| before[i] > 0.0 && c.wet.clock.px[i].cure == 0.0).count() > 1000);
        let expected = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/plough_volume_cure.png")).unwrap().to_rgb16();
        assert_eq!(expected.dimensions(), (c.f.w as u32, c.f.h as u32));
        for (i, pixel) in expected.pixels().enumerate() {
            for (ch, (val, sc)) in [(c.wet.vol[i], 0.01), (c.wet.clock.px[i].cure, 0.1)].into_iter().enumerate() {
                assert!(val.is_finite() && (0.0..=sc).contains(&val) && ((val / sc * 65535.0).round() as u16).abs_diff(pixel[ch]) <= 2);
            }
        }
    }
}

#[cfg(test)]
mod volume_mixing {
    use super::*;

    #[test]
    fn raw_rgb_loads_use_the_tools_engine_before_mixing() {
        for engine in [1, 2, 3, 4, 5, 7, 8, 9] {
            let (a, b) = (Paint::body([0.2, 0.4, 0.7]), Paint::new([0.6, 0.1, 0.2], 0.5, 0.6));
            let encode = if engine >= crate::PIGMENT_MIXER { crate::mixer::encode9 } else { crate::mixer::encode };
            let expected: [f32; LAT] = std::array::from_fn(|k| (encode(&a.color)[k] + encode(&b.color)[k]) * 0.5);
            let mut held = Held::new(Tool::hog_flat(20.0), 17).with_engine(engine);
            held.load(a.clone(), 0.5);
            assert!(held.bristles.iter().all(|br| br.lat.color == encode(&a.color)));
            let taken = crate::hand::Hand::new((0.0, 0.0), 100.0, 17).with_engine(engine).take(Tool::hog_flat, 0.2, a.clone(), 0.5);
            assert!(taken.bristles.iter().all(|br| br.lat.color == encode(&a.color)));
            held.load_part(b.clone(), 0.5, &Part::ALL);
            assert!(held.bristles.iter().all(|br| (0..LAT).all(|k| (br.lat[k] - expected[k]).abs() < 2e-6)));
            let mut knife = Knife::new(20.0).with_engine(engine);
            knife.load(a.clone(), 0.5);
            let loaded = knife.paint().unwrap();
            assert_eq!(loaded.latent().color, encode(&a.color));
            knife.load(b, 0.5);
            assert!((0..LAT).all(|k| (knife.lat[k] - expected[k]).abs() < 2e-6));
            for stipple in [false, true] {
                let mut canvas = Canvas::new(64, 1.0, [0.8; 3]).with_engine(engine);
                let (mask, rgb) = (Mask::from_fn(canvas.f, |_, _| 1.0), a.color);
                if stipple { canvas.stipple(&mask, &crate::Stipple::new(Tool::hog_flat(100.0)).color(move |_, _| rgb).jitter(0.0, 0.0).coverage(|_, _| 1.0), 17); }
                else { canvas.work(&mask, &crate::Handling::new(Tool::hog_flat(100.0)).color(move |_, _| rgb).jitter(0.0, 0.0).coverage(1.0), 17); }
                assert!(canvas.wet_total() > 0.0 && canvas.wet.lat.iter().enumerate().filter(|(i, _)| canvas.wet.vol[*i] > 0.0).all(|(_, lat)| (0..LAT).all(|k| (lat[k] - encode(&rgb)[k]).abs() < 2e-6)));
            }
        }
    }

    #[test]
    fn palette_tools_and_wet_exchange_keep_the_same_extensive_pigments() {
        let mut p = crate::Palette::new("mixing", crate::palette::catalog());
        (p.engine, p.glaze_film, p.carried_paint) = (9, true, true);
        for (a, b, med) in [("green earth", "magenta", 0.0), ("Prussian blue", "lead white", 0.9), ("yellow ochre", "lead white", 0.8), ("raw umber", "lead white", 0.0)] {
            let (a, b) = (p.tubes.iter().position(|t| t.name == a).unwrap(), p.tubes.iter().position(|t| t.name == b).unwrap());
            let (pa, pb) = (p.pile(vec![(a, 1.0)]).paint(med), p.pile(vec![(b, 1.0)]).paint(0.0));
            let expected = p.pile(vec![(a, (1.0 - med) / (2.0 - med)), (b, 1.0 / (2.0 - med))]).paint(med * 0.5);
            let check = |lat: &Latent, hide: Prop| {
                assert!((0..LAT).all(|k| (lat[k] - expected.latent()[k]).abs() < 2e-6) && (hide[0] - expected.scatter).abs() < 2e-6);
                for &(i, f) in &lat.parts { assert!((f - expected.parts.iter().find(|x| x.0 == i).unwrap().1).abs() < 2e-6); }
            };
            let mut knife = Knife::new(20.0); knife.load(pa.clone(), 0.5); knife.load(pb.clone(), 0.5);
            let mixed = knife.paint().unwrap(); check(&mixed.latent(), mixed.prop());
            let mut held = Held::new(Tool::hog_flat(20.0), 17); held.load(pa.clone(), 0.5); held.load(pb.clone(), 0.5);
            for br in &held.bristles { check(&br.lat, br.hide); }
            let mut c = Canvas::new(2, 1.0, [0.8; 3]).with_engine(9).with_glaze_film(true);
            let sf = c.surf();
            unsafe {
                sf.add(0, 0.5, &pa.latent(), pa.prop(), 0.0); sf.add(0, 0.5, &pb.latent(), pb.prop(), 0.0);
                let film = crate::engine7::add::Film::of(&sf);
                film.add(1, 0.5, &crate::engine7::add::Paint7::new(false, false, &pa.latent(), pa.prop(), 0.0));
                film.add(1, 0.5, &crate::engine7::add::Paint7::new(false, false, &pb.latent(), pb.prop(), 0.0));
            }
            for i in 0..2 { check(&c.wet.lat[i], c.wet.hide[i]); }
        }
    }
}

#[cfg(test)]
mod skim_pigments {
    use super::*;

    #[test]
    fn skimming_packing_layers_and_pickup_invariants() {
        for engine in [7, 9] {
            for path in ["brush", "engine7", "knife"] {
                let mut c = Canvas::new(2, 1.0, [0.3; 3]).with_engine(engine).with_drain(true);
                c.wet.vol[0] = 1.0; c.wet.hide[0] = [0.8, 0.6, 1.0, 0.0, 0.4, 0.7, 0.4, 1.0, 0.4, 0.0];
                let mut sf = c.surf(); sf.skim = SKIM_COATS;
                let mut knife = Knife::new(20.0);
                knife.load(Paint { oil: 1.0, packed: 0.7, floor: 0.4, oil_volume: 0.4, ..Paint::body([1.0; 3]) }, 1.0);
                for pass in 0..=3 {
                    let added = if pass == 0 { 0.0 } else { 0.25 };
                    unsafe { match path {
                        "brush" => sf.lay(0, added, &knife.lat, knife.hide, 0.0),
                        "engine7" => crate::engine7::add::Film::of(&sf).lay(0, added, &crate::engine7::add::Paint7::new(sf.lean, sf.drain, &knife.lat, knife.hide, 0.0), sf.skim),
                        _ => knife_add(&sf, 0, added, &knife, true),
                    } }
                    let (vol, hd) = (c.wet.vol[0], c.wet.hide[0]);
                    let packed = if pass == 0 { 1.0 } else { 1.0 - SKIM_COATS };
                    assert!((vol - (1.0 + 0.25 * pass as f32)).abs() < 1e-6 && (vol * hd[7] - packed).abs() < 1e-6 && (vol * hd[4] - (0.4 + 0.25 * pass as f32)).abs() < 1e-6);
                }
            }
        }
        // mixed_skims_let_go_of_their_layers
        let mut c = Canvas::new(2, 1.0, [0.3; 3]).with_engine(9);
        let paints = [Paint::body([0.01; 3]), Paint::body([1.0; 3]), Paint::body([0.5, 0.2, 0.1])];
        (c.wet.vol[0], c.wet.lat[0], c.wet.hide[0]) = (1.0, paints[0].latent(), paints[0].prop());
        let sf = c.surf();
        for p in &paints { unsafe { sf.lay_layers(0, 0.25, &p.latent(), p.prop(), 0.0, SKIM_COATS) }; }
        assert!(c.wet.lat[0].layers.len() > 1);
        unsafe { sf.add(0, 0.25, &paints[1].latent(), paints[1].prop(), 0.0) };
        assert!(c.wet.lat[0].layers.is_empty() && c.wet.lat[0].layers.capacity() == 0);
        // retained_pickup_lifts_fluid_oil_before_packed_paint
        let mut c = Canvas::new(2, 1.0, [0.3; 3]).with_engine(9).with_drain(true);
        let (base, top) = (Paint::body([0.01; 3]), Paint::body([1.0; 3]));
        let (mut below, mut above) = (base.prop(), top.prop());
        (below[4], below[6], below[7], above[4], above[6], above[7]) = (0.4, 0.4, 1.0, 0.7, 0.4, 0.5);
        (c.wet.vol[0], c.wet.lat[0], c.wet.hide[0]) = Latent::from_layers(vec![
            crate::wet::Layer { share: 0.6, lat: base.latent(), hide: below },
            crate::wet::Layer { share: 0.4, lat: top.latent(), hide: above },
        ]);
        let (sf, mut oil, mut packed) = (c.surf(), 0.52, 0.8);
        for (take, lo, lp) in [(0.1, 1.0, 0.0), (0.2, 0.7, 0.1), (0.3, 0.4, 0.3)] {
            let got = unsafe { sf.take(0, take) };
            oil -= take * lo; packed -= lp;
            assert!((got[4] - lo).abs() < 1e-6 && got[7] == 0.0 && (c.wet.vol[0] * c.wet.hide[0][4] - oil).abs() < 1e-6 && (c.wet.vol[0] * c.wet.hide[0][7] - packed).abs() < 1e-6);
        }
        assert!(c.wet.lat[0].layers.is_empty() && c.wet.lat[0] == base.latent());
    }

    #[test]
    fn fallback_plough_keeps_inventory_when_the_last_skim_layer_is_lifted() {
        let mut c = Canvas::new(128, 1.0, [0.3; 3]).with_engine(9);
        let (i, mut light) = (30 * c.f.w + 60, Paint::body([1.0; 3]).latent());
        (c.wet.vol[i], c.wet.lat[i], c.wet.hide[i]) = (1.0, Paint::body([0.01; 3]).latent(), Paint::body([0.01; 3]).prop());
        c.wet.lat[i].parts = vec![(0, 1.0)]; light.parts = vec![(1, 1.0)];
        let sf = c.surf();
        unsafe { sf.lay_layers(i, 0.25, &light, Paint::body([1.0; 3]).prop(), 0.0, 0.25); sf.take(i, 0.499); }
        let inv = |c: &Canvas| {
            let mut sum = vec![0.0f64; LAT + 2];
            for (&v, l) in c.wet.vol.iter().zip(&c.wet.lat) {
                for q in 0..LAT { sum[q] += v as f64 * l[q] as f64; }
                for &(q, f) in &l.parts { sum[LAT + q] += v as f64 * f as f64; }
            }
            sum
        };
        let (before, mut held, mut bounds) = (inv(&c), Held::new(Tool { pickup: 0.0, push: 1.0, ..Tool::filbert(100.0) }, 4), None);
        let gen0 = crate::engine7::window::with(|s| s.generation);
        unsafe { crate::engine7::exchange::exchange(sf, &mut held.bristles[0], &held.tool, (10.5, 30.5), (110.5, 30.5), 4.0, 1.0, 1.0, None, 1.0, None, 1, &mut Vec::new(), &mut bounds, (0, 0, 128, 128)); }
        assert_eq!(crate::engine7::window::with(|s| s.generation), gen0);
        assert!(c.wet.lat[i].layers.is_empty() && c.wet.vol.iter().filter(|&&v| v > 0.0).count() > 2);
        for (a, b) in before.into_iter().zip(inv(&c)) { assert!((a - b).abs() < 2e-7); }
    }

    #[test]
    fn skimming_preserves_each_pigment_and_reveals_the_buried_paint() {
        let mut p = crate::Palette::new("skim", crate::palette::catalog());
        (p.engine, p.glaze_film, p.carried_paint) = (9, true, true);
        let (black, white) = (p.tubes.iter().position(|t| t.name == "bone black").unwrap(), p.tubes.iter().position(|t| t.name == "lead white").unwrap());
        let (dark, light) = (p.pile(vec![(black, 1.0)]).paint(0.0), p.pile(vec![(white, 1.0)]).paint(0.0));
        let inv = |c: &Canvas, k: &Knife, brush: Option<&Held>| {
            let (mut lat, mut rec) = ([0.0f64; LAT], vec![0.0f64; p.tubes.len()]);
            let mut add = |v: f64, l: &Latent| { for q in 0..LAT { lat[q] += v * l[q] as f64; } for &(q, a) in &l.parts { rec[q] += v * a as f64; } };
            let area = 1.0 / (c.f.scale as f64).powi(2);
            for (i, &v) in c.wet.vol.iter().enumerate() { add(v as f64 * area, &c.wet.lat[i]); }
            add(k.vol as f64, &k.lat);
            if let Some(b) = brush { for br in &b.bristles { add(br.vol as f64, &br.lat); } }
            (lat, rec)
        };
        for brush in [false, true] {
            for skim in [false, true] {
                let mut c = Canvas::new(200, 1.0, [1.0; 3]).with_engine(9).with_drain(true).with_glaze_film(true).with_knife_skim(!brush && skim).with_brush_skim(brush && skim);
                let mut base = Knife::new(120.0); base.load(dark.clone(), 1.0);
                c.knife(&mut base, &[(500.0, 250.0), (500.0, 750.0)], (0.45, 0.45), Some(0.0), true, 0.1);
                let (mut knife, mut held) = (Knife::new(120.0), Held::new(Tool { pickup: 0.0, push: 0.0, ..Tool::hog_flat(100.0) }, 17));
                if brush { held.load(light.clone(), 1.0); } else { knife.load(light.clone(), 1.0); }
                let before = inv(&c, &knife, brush.then_some(&held));
                if brush { c.drag(&mut held, &Gesture::line((500.0, 350.0), (500.0, 650.0)).ramps(0.0, 0.0), None); }
                else { c.knife(&mut knife, &[(500.0, 350.0), (500.0, 650.0)], (0.05, 0.05), Some(0.0), true, 0.1); }
                let after = inv(&c, &knife, brush.then_some(&held));
                for (a, b) in before.0.iter().zip(after.0).chain(before.1.iter().zip(after.1)) { assert!((a - b).abs() <= 1e-5 * a.abs().max(1.0)); }
                let mut saved = Vec::new(); c.write_state(&mut saved, "skim").unwrap();
                let (mut restored, _) = Canvas::read_state(&mut &saved[..]).unwrap();
                assert_eq!((&restored.wet.lat, restored.seen()), (&c.wet.lat, c.seen()));
                if skim {
                    let (mut worked, mut pickup) = (c.clone(), Held::new(Tool::hog_flat(100.0), 23));
                    worked.drag(&mut pickup, &Gesture::line((500.0, 350.0), (500.0, 650.0)).ramps(0.0, 0.0), None);
                    assert!(pickup.carried_parts().iter().any(|&(q, v)| q == black && v > 0.0));
                    let sf = restored.surf();
                    let i = restored.wet.lat.iter().position(|l| l.layers.len() > 1 && l.layers[0].lat.parts == vec![(black, 1.0)]).unwrap();
                    let take = restored.wet.vol[i] - 0.5 * restored.wet.vol[i] * restored.wet.lat[i].layers[0].share;
                    unsafe { assert!(sf.pickup_lat(i, take).unwrap().parts.iter().any(|&(q, v)| q == black && v > 0.0)); sf.take(i, take); }
                    assert_eq!(restored.wet.lat[i].parts, vec![(black, 1.0)]);
                }
            }
        }
    }
}

#[cfg(test)]
mod knife_skim {
    use super::*;
    use crate::color::{hex, luminance};

    #[test]
    fn a_skimming_knife_keeps_its_light_on_wet_dark_paint() {
        let run = |skim: bool, dried: bool| {
            let mut c = Canvas::new(300, 1.0, hex("#e8e0d0")).with_engine(crate::engine7::ENGINE).with_knife_skim(skim);
            let mut k = Knife::new(120.0);
            for x in [350.0, 450.0, 550.0, 650.0] { k.load(Paint::body(hex("#1c2430")), 1.0); c.knife(&mut k, &[(x, 250.0), (x, 750.0)], (0.45, 0.45), Some(0.0), true, 0.1); }
            if dried { c.dry(); }
            k.wipe(); k.load(Paint::body(hex("#f2ece0")), 1.0);
            c.knife(&mut k, &[(500.0, 350.0), (500.0, 650.0)], (0.05, 0.05), Some(0.0), true, 0.1);
            let (seen, w, s) = (c.seen(), c.f.w, c.f.scale);
            let px = |u: f32| (u * s) as usize;
            let lum: Vec<f32> = (px(420.0)..px(580.0)).flat_map(|y| (px(470.0)..px(530.0)).map(move |x| y * w + x)).map(|i| luminance(seen[i])).collect();
            lum.iter().sum::<f32>() / lum.len() as f32
        };
        let (dried, wet, stirred) = (run(true, true), run(true, false), run(false, false));
        assert!(wet > 0.85 * dried && stirred < 0.6 * dried, "dried={dried} wet={wet} stirred={stirred}");
    }
}
