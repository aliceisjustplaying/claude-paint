//! Time and drying: the painting clock, oxidation stages, and wet-film baking.

use crate::canvas::Canvas;
use crate::surface::{COAT_UM, SET_TIME, vnoise};
use crate::smoothstep;
use rayon::prelude::*;

thread_local! {
    static FILM_SCRATCH: std::cell::RefCell<[Vec<f32>; 5]> = std::cell::RefCell::new(Default::default());
    static BAKE_SCRATCH: std::cell::RefCell<[Vec<f32>; 8]> = std::cell::RefCell::new(Default::default());
}

pub const TOUCH_DRY_MIN: f32 = 24.0 * 60.0;
pub const TOUCH_DRY_MIN_3: f32 = 60.0 * 60.0;
pub const STROKE: f32 = 1.5;
pub const GEL: f32 = 0.15;
pub const OPEN_SHARE: f32 = 0.6;
const THICK: f32 = 0.7;
const FAT: f32 = 0.6;
const GRAB: f32 = 2.0;
pub const FILM_MM: f32 = 1.25;
const PAR_MIN: usize = 32_768;

pub mod drier {
    pub const LEAD_WHITE: f32 = 2.0; pub const UMBER: f32 = 2.4; pub const CHROME_YELLOW: f32 = 1.8;
    pub const PRUSSIAN_BLUE: f32 = 1.8; pub const SMALT: f32 = 1.6; pub const COBALT_BLUE: f32 = 1.4;
    pub const SIENNA: f32 = 1.2; pub const RED_EARTH: f32 = 1.0; pub const OCHRE: f32 = 0.8;
    pub const ULTRAMARINE: f32 = 0.8; pub const VERMILION: f32 = 0.4; pub const BONE_BLACK: f32 = 0.4;
    pub const LAMP_BLACK: f32 = 0.35; pub const MADDER_LAKE: f32 = 0.3; pub const ZINC_WHITE: f32 = 0.35;
    pub const RED_LEAD: f32 = 2.2; pub const NAPLES_YELLOW: f32 = 1.6; pub const ANTWERP_BLUE: f32 = 1.6;
    pub const COPPER: f32 = 1.6; pub const MARS: f32 = 1.1; pub const VIRIDIAN: f32 = 1.0;
    pub const CHROMATE: f32 = 1.0; pub const ZINC_YELLOW: f32 = 0.8; pub const INDIAN_YELLOW: f32 = 0.8;
    pub const BONE_BROWN: f32 = 0.3; pub const CADMIUM: f32 = 0.6; pub const BITUMEN: f32 = 0.15;
    pub mod engine3 {
        pub const BONE_BLACK: f32 = 0.9; pub const COBALT_BLUE: f32 = 2.2; pub const PRUSSIAN_BLUE: f32 = 2.4;
        pub const BURNT_SIENNA: f32 = 2.3; pub const CADMIUM: f32 = 0.9; pub const ULTRAMARINE: f32 = 0.95;
        pub const ALIZARIN: f32 = 0.4;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace { open: f32, set: f32 }
impl Pace {
    const EVEN: Pace = Pace { open: 1.0, set: 1.0 };
    pub(crate) fn of(engine: u32) -> Pace {
        if engine >= 3 {
            let k = TOUCH_DRY_MIN / TOUCH_DRY_MIN_3;
            Pace { open: k * GEL / OPEN_SHARE, set: k * (1.0 - GEL) / (1.0 - OPEN_SHARE) }
        } else { Pace::EVEN }
    }
    fn age(self, c: f32, dt: f32, r: f32) -> f32 {
        if self == Pace::EVEN { return c + dt * r; }
        if c >= GEL { return c + dt * r * self.set; }
        let to_gel = (GEL - c) / (r * self.open);
        if dt <= to_gel { c + dt * r * self.open } else { GEL + (dt - to_gel) * r * self.set }
    }
    pub(crate) fn to_dry(self, c: f32, r: f32) -> f32 {
        if self == Pace::EVEN || c >= GEL { return (1.0 - c).max(0.0) / (r * self.set); }
        (GEL - c) / (r * self.open) + (1.0 - GEL) / (r * self.set)
    }
    pub(crate) fn set_rate(self, r: f32) -> f32 { if self == Pace::EVEN { r } else { r * self.set } }
    pub(crate) fn open_rate(self, r: f32) -> f32 { if self == Pace::EVEN { r } else { r * self.open } }
}

#[inline]
pub(crate) fn lean_of(drain: bool, hd: &crate::wet::Prop) -> f32 {
    if drain { hd[1] + (1.0 - hd[1].clamp(0.0, 1.0)) * hd[7].clamp(0.0, 1.0) } else { hd[1] }
}
pub(crate) fn rate(vol: f32, stiff: f32, drying: f32) -> f32 {
    drying.max(0.01) / (TOUCH_DRY_MIN * vol.max(0.0).powf(THICK).max(0.5) * (1.0 + FAT * (1.0 - stiff.clamp(0.0, 1.0))))
}
#[inline] pub(crate) fn fluid(c: f32) -> f32 { 1.0 - smoothstep(0.0, GEL, c) }
#[inline] fn set_tack(s: f32) -> f32 { if s >= 1.0 { 0.0 } else { 1.0 - smoothstep(GEL, 1.0, s) } }
#[inline] pub(crate) fn feel(vol: f32, cure: f32, sub: f32) -> (f32, f32) {
    (fluid(cure), (if vol > 1e-3 { smoothstep(0.5 * GEL, GEL, cure) } else { 0.0 }).max(set_tack(sub)))
}
#[inline] pub(crate) fn stick(x: f32, y: f32, rb: f32, seed: u64, tack: f32) -> f32 {
    if tack <= 0.0 { return 1.0; }
    let l = 3.0 * rb.max(1.0);
    (1.0 + tack * (2.2 * smoothstep(0.3, 0.7, vnoise(x / l, y / l, seed ^ 0x5717_c1c5)) - 1.1)).max(0.0)
}
#[inline] pub(crate) fn grab(tack: f32) -> f32 { 1.0 + GRAB * tack }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage { Open, Setting, Tacky, Dry }

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Px { pub cure: f32, pub lev: f32, pub seen: f32, pub sub: f32, pub srate: f32, pub th: f32 }
impl Px { pub const FRESH: Px = Px { cure: 0.0, lev: SET_TIME, seen: 0.0, sub: 1.0, srate: 0.0, th: 0.0 }; }

#[derive(Clone, Debug, Default)]
pub(crate) struct Clock {
    pub now: f64,
    pub px: Vec<Px>,
    pub mark: u32,
    pub tacky: Option<(usize, usize, usize, usize)>,
}

fn union(a: Option<(usize, usize, usize, usize)>, b: (usize, usize, usize, usize)) -> (usize, usize, usize, usize) {
    match a { None => b, Some(a) => (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)) }
}

impl Canvas {
    pub fn clock(&self) -> f64 { self.wet.clock.now }

    pub fn wait(&mut self, minutes: f32) {
        let dt = minutes.max(0.0);
        assert!(dt.is_finite(), "Canvas::wait: minutes must be finite (got {minutes}); use dry() to wait until touch-dry");
        if self.engine >= 3 && self.wet.has_solvent(self.f.w) { self.wait_on_grid(dt); return; }
        let start = self.wet.clock.now;
        self.age_from(dt, false, start + dt as f64);
        self.wet.clock.now += dt as f64;
        self.skin_advance(start, self.wet.clock.now);
    }

    fn wait_on_grid(&mut self, dt: f32) {
        const TICKS: f64 = crate::thinner::FLOW_TICKS as f64;
        if self.engine >= 9 && dt > 0.0 {
            let n = self.f.w * self.f.h;
            if self.wet.clock.px.len() != n { self.wet.clock.px = vec![Px::FRESH; n]; }
            self.absorb_with(true);
            self.level_open();
        }
        let (start, end) = (self.wet.clock.now, self.wet.clock.now + dt as f64);
        let (mut t, mut aged) = (start, start);
        let mut solvent: Vec<usize> = self.wet.solv.iter().enumerate().filter_map(|(i, &s)| (s > 0.0).then_some(i)).collect();
        while t < end {
            let ticks = if self.engine >= 5 && self.peak_mobility(&solvent) * 0.25 / self.px_mm().powi(2) <= 0.0025 { 4.0 } else { TICKS };
            let next = (((t * ticks).floor() + 1.0) / ticks).min(end);
            self.evaporate_indices((next - t) as f32, &mut solvent);
            if next == (aged.floor() + 1.0).min(end) {
                self.age_from((next - aged) as f32, true, next);
                aged = next;
            }
            self.spread((next - t) as f32, &mut solvent);
            t = next;
            self.wet.clock.now = t;
            if solvent.is_empty() {
                if end > aged { self.age_from((end - aged) as f32, true, end); }
                break;
            }
        }
        self.wet.clock.now = end;
        self.skin_advance(start, end);
    }

    fn wait_out_solvent(&mut self) {
        while self.wet.has_solvent(self.f.w) {
            let step = (self.wet.clock.now.floor() + 1.0 - self.wet.clock.now) as f32;
            self.wait_on_grid(if step > 0.0 { step } else { 1.0 });
        }
    }

    fn age_from(&mut self, dt: f32, flow: bool, end: f64) {
        let (w, n) = (self.f.w, self.f.w * self.f.h);
        if self.wet.clock.px.len() != n { self.wet.clock.px = vec![Px::FRESH; n]; }
        self.absorb_with(flow);
        if self.engine >= 9 && dt > 0.0 { self.level_open(); }
        let low = if flow { f32::MIN_POSITIVE } else { 1e-5 };
        if let Some((x0, y0, x1, y1)) = self.wet.dirty {
            let ((x1, y1), pace, drain) = ((x1.min(w), y1.min(self.f.h)), Pace::of(self.engine), self.drain);
            let (vol, hide) = (&self.wet.vol, &self.wet.hide);
            let age_row = |j: usize, row: &mut [Px]| {
                for x in x0..x1 {
                    let i = (y0 + j) * w + x;
                    if vol[i] >= low { row[x].cure = pace.age(row[x].cure, dt, rate(row[x].th, lean_of(drain, &hide[i]), hide[i][2])); }
                }
            };
            if (x1 - x0) * (y1 - y0) >= PAR_MIN { self.wet.clock.px[y0 * w..y1 * w].par_chunks_mut(w).enumerate().for_each(|(j, r)| age_row(j, r)); }
            else { for (j, r) in self.wet.clock.px[y0 * w..y1 * w].chunks_mut(w).enumerate() { age_row(j, r); } }
        }
        if let Some((x0, y0, x1, y1)) = self.wet.clock.tacky {
            let tacky_row = |row: &mut [Px]| {
                let mut any = false;
                for p in &mut row[x0..x1] { if p.sub < 1.0 { p.sub += dt * p.srate; any |= p.sub < 1.0; } }
                any
            };
            let left = if (x1 - x0) * (y1 - y0) >= PAR_MIN {
                self.wet.clock.px[y0 * w..y1 * w].par_chunks_mut(w).map(tacky_row).reduce(|| false, |a, b| a | b)
            } else {
                self.wet.clock.px[y0 * w..y1 * w].chunks_mut(w).fold(false, |acc, r| acc | tacky_row(r))
            };
            if !left { self.wet.clock.tacky = None; }
        }
        self.bake(false, end);
    }

    fn film_thickness(&self, b: (usize, usize, usize, usize)) -> Vec<f32> {
        let ((w, h), (x0, y0, x1, y1)) = ((self.f.w, self.f.h), (b.0, b.1, b.2.min(self.f.w), b.3.min(self.f.h)));
        if x1 <= x0 || y1 <= y0 { return Vec::new(); }
        let q = FILM_MM / self.px_mm();
        let r = ((0.5 * ((1.0 + 6.0 * q * q).sqrt() - 1.0)).round() as usize).max(1);
        let pad = 2 * r;
        let (ex0, ey0, ex1, ey1) = (x0.saturating_sub(pad), y0.saturating_sub(pad), (x1 + pad).min(w), (y1 + pad).min(h));
        let (ew, eh) = (ex1 - ex0, ey1 - ey0);
        let mut scratch = FILM_SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
        let [v, m, mid, bv, bm] = &mut scratch;
        v.resize(ew * eh, 0.0); v.fill(0.0);
        m.resize(ew * eh, 0.0); m.fill(0.0);
        for y in 0..eh {
            for x in 0..ew {
                let a = self.wet.vol[(ey0 + y) * w + ex0 + x];
                if a >= 1e-5 { v[y * ew + x] = a; m[y * ew + x] = 1.0; }
            }
        }
        crate::surface::box_blur_into(v, ew, eh, r, mid);
        crate::surface::box_blur_into(mid, ew, eh, r, bv);
        crate::surface::box_blur_into(m, ew, eh, r, mid);
        crate::surface::box_blur_into(mid, ew, eh, r, bm);
        let bw = x1 - x0;
        let mut out = vec![0.0f32; bw * (y1 - y0)];
        for y in y0..y1 {
            for x in x0..x1 {
                let k = (y - ey0) * ew + x - ex0;
                if m[k] > 0.0 { out[(y - y0) * bw + x - x0] = bv[k] / bm[k].max(1e-6); }
            }
        }
        FILM_SCRATCH.with(|s| *s.borrow_mut() = scratch);
        out
    }

    pub fn drying_at(&self, x: f32, y: f32) -> Stage { self.stage_at_index(self.f.index(x, y)) }
    pub fn stages(&self) -> Vec<Stage> { (0..self.f.w * self.f.h).map(|i| self.stage_at_index(i)).collect() }

    pub fn stage_shares(&self) -> [f64; 4] {
        let ((x0, y0, x1, y1), mut n) = (self.keep, [0u64; 4]);
        for y in y0..y1 { for x in x0..x1 { n[self.stage_at_index(y * self.f.w + x) as usize] += 1; } }
        let t = n.iter().sum::<u64>().max(1) as f64;
        n.map(|k| k as f64 / t)
    }

    pub(crate) fn stage_at_index(&self, i: usize) -> Stage {
        let p = self.wet.clock.px.get(i).copied().unwrap_or(Px::FRESH);
        if self.wet.vol[i] >= 1e-3 { if p.cure < 0.5 * GEL { Stage::Open } else { Stage::Setting } }
        else if p.sub < 1.0 { Stage::Tacky } else { Stage::Dry }
    }

    pub fn dry(&mut self) {
        if self.engine >= 3 && self.wet.has_solvent(self.f.w) { self.wait_out_solvent(); }
        if self.engine >= 9 && self.wet.dirty.is_some() && self.wet.clock.px.len() != self.f.w * self.f.h {
            self.wet.clock.px = vec![Px::FRESH; self.f.w * self.f.h];
        }
        if !self.wet.clock.px.is_empty() { self.absorb_with(false); }
        if self.engine >= 9 { self.level_open(); }
        let mut left = 0.0f32;
        if let Some((x0, y0, x1, y1)) = self.wet.dirty {
            let (w, x1, y1) = (self.f.w, x1.min(self.f.w), y1.min(self.f.h));
            let th = if self.wet.clock.px.is_empty() { self.film_thickness((x0, y0, x1, y1)) } else { Vec::new() };
            let (bw, pace, drain) = (x1 - x0, Pace::of(self.engine), self.drain);
            let (vol, hide, px) = (&self.wet.vol, &self.wet.hide, &self.wet.clock.px);
            let row_max = |y: usize| {
                let mut m = 0.0f32;
                for x in x0..x1 {
                    let i = y * w + x;
                    if vol[i] >= 1e-5 {
                        let (c, t) = px.get(i).map_or((0.0, th.get((y - y0) * bw + x - x0).copied().unwrap_or(0.0)), |p| (p.cure, p.th));
                        m = m.max(pace.to_dry(c, rate(t, lean_of(drain, &hide[i]), hide[i][2])));
                    }
                }
                m
            };
            left = if (x1 - x0) * (y1 - y0) >= PAR_MIN { (y0..y1).into_par_iter().map(row_max).reduce(|| 0.0, f32::max) } else { (y0..y1).map(row_max).fold(0.0, f32::max) };
        }
        if let Some((x0, y0, x1, y1)) = self.wet.clock.tacky.take() {
            let w = self.f.w;
            for y in y0..y1 {
                for p in &mut self.wet.clock.px[y * w + x0..y * w + x1] {
                    if p.sub < 1.0 { left = left.max((1.0 - p.sub) / p.srate.max(1e-9)); p.sub = 1.0; }
                }
            }
        }
        let start = self.wet.clock.now;
        self.bake(true, start);
        self.wet.clock.now += left as f64;
        self.skin_advance(start, self.wet.clock.now);
    }

    fn absorb_with(&mut self, flow: bool) {
        let Some((x0, y0, x1, y1)) = self.wet.dirty else { self.wet.clock.mark = self.wet.current; return; };
        let (w, x1, y1, mark, now) = (self.f.w, x1.min(self.f.w), y1.min(self.f.h), self.wet.clock.mark, self.engine >= 2);
        let par = (x1 - x0) * (y1 - y0) >= PAR_MIN;
        let fresh = |i: usize| self.wet.vol[i] >= 1e-5 && (self.wet.touched[i] > mark || self.wet.stroke[i] > mark || (now && self.wet.clock.px[i].seen != self.wet.vol[i]) || self.wet.clock.px[i].th <= 0.0);
        let any = if par { (y0..y1).into_par_iter().any(|y| (x0..x1).any(|x| fresh(y * w + x))) } else { (y0..y1).any(|y| (x0..x1).any(|x| fresh(y * w + x))) };
        let th = if any { self.film_thickness((x0, y0, x1, y1)) } else { Vec::new() };
        let (bw, wet) = (x1 - x0, &mut self.wet);
        let (vol, touched, stroke) = (&wet.vol, &wet.touched, &wet.stroke);
        let absorb_row = |j: usize, row: &mut [Px]| {
            for x in x0..x1 {
                let (i, v, p) = ((y0 + j) * w + x, vol[(y0 + j) * w + x], &mut row[x]);
                if !(v >= 1e-5) { if !(flow && v > 0.0) { (p.cure, p.lev, p.seen, p.th) = (0.0, SET_TIME, 0.0, 0.0); } continue; }
                let worked = touched[i] > mark || stroke[i] > mark || (now && p.seen != v);
                if worked { if !now { p.cure *= p.seen.min(v) / v; } p.lev = SET_TIME * fluid(p.cure); }
                if worked || p.th <= 0.0 { p.th = th[j * bw + x - x0]; }
                p.seen = v;
            }
        };
        if par { wet.clock.px[y0 * w..y1 * w].par_chunks_mut(w).enumerate().for_each(|(j, r)| absorb_row(j, r)); }
        else { for (j, r) in wet.clock.px[y0 * w..y1 * w].chunks_mut(w).enumerate() { absorb_row(j, r); } }
        wet.clock.mark = wet.current;
    }

    fn clear_bare_solvent(&mut self, ex: (usize, usize, usize, usize)) {
        if self.wet.solv.is_empty() { return; }
        let w = self.f.w;
        for y in ex.1..ex.3 {
            for x in ex.0..ex.2 { if self.wet.vol[y * w + x] == 0.0 { self.wet.solv[y * w + x] = 0.0; } }
        }
    }

    fn bake(&mut self, all: bool, end: f64) { BAKE_SCRATCH.with(|s| self.bake_with_scratch(all, end, &mut s.borrow_mut())); }

    fn level_open(&mut self) {
        let Some((x0, y0, x1, y1)) = self.wet.dirty else { return };
        let ((w, h), pad) = ((self.f.w, self.f.h), ((2.0 / self.px_mm()).ceil() as usize).max(2));
        let ex = (x0.saturating_sub(pad), y0.saturating_sub(pad), (x1 + pad).min(w), (y1 + pad).min(h));
        if !(ex.1..ex.3).any(|y| (ex.0..ex.2).any(|x| { let i = y * w + x; self.wet.vol[i] >= 1e-5 && self.wet.clock.px[i].lev > 0.0 })) { return; }
        let (ew, eh) = (ex.2 - ex.0, ex.3 - ex.1);
        let (mut add, mut stiff, mut sets, mut fluid) = (Vec::with_capacity(ew * eh), Vec::with_capacity(ew * eh), Vec::with_capacity(ew * eh), Vec::with_capacity(if self.drain { ew * eh } else { 0 }));
        for y in ex.1..ex.3 {
            for x in ex.0..ex.2 {
                let i = y * w + x;
                add.push(if self.wet.vol[i] >= 1e-5 { self.wet.vol[i] * COAT_UM } else { 0.0 });
                stiff.push(self.wet.hide[i][1]);
                sets.push(self.wet.clock.px[i].lev);
                if self.drain { fluid.push(1.0 - self.wet.hide[i][7].clamp(0.0, 1.0)); }
            }
        }
        let mut transport = Vec::new();
        let t = self.settle_with_transport(ex, &add, &stiff, &sets, true, self.drain.then_some(&fluid[..]), Some(&mut transport), false);
        self.transport_settled(ex, &add, &t, &transport, &mut []);
        for y in ex.1..ex.3 {
            for x in ex.0..ex.2 {
                let (i, k) = (y * w + x, (y - ex.1) * ew + x - ex.0);
                if add[k] > 0.0 {
                    self.wet.vol[i] = t[k] / COAT_UM;
                    let p = &mut self.wet.clock.px[i];
                    p.seen = self.wet.vol[i]; p.lev = 0.0;
                }
            }
        }
    }

    fn transport_settled(&mut self, ex: (usize, usize, usize, usize), add: &[f32], t: &[f32], transport: &[(usize, usize, f32)], oil: &mut [f32]) {
        let (w, ew, eh) = (self.f.w, ex.2 - ex.0, ex.3 - ex.1);
        let mut volumes = add.to_vec();
        let packed: Vec<_> = add.iter().enumerate().map(|(k, &a)| a * self.wet.hide[(ex.1 + k / ew) * w + ex.0 + k % ew][7]).collect();
        let timed = self.wet.clock.px.len() == self.f.w * self.f.h;
        for &(from, to, amount) in transport {
            let (i, j) = ((ex.1 + from / ew) * w + ex.0 + from % ew, (ex.1 + to / ew) * w + ex.0 + to % ew);
            let source = self.wet.lat[i].clone();
            let prop = if self.drain { crate::bristle::take_from(&mut self.wet.hide[i], volumes[from], amount) } else { crate::bristle::fluid_of(self.wet.hide[i]) };
            let volume = volumes[to] + amount;
            let weight = amount / volume;
            if timed {
                let cure = self.wet.clock.px[i].cure;
                self.wet.clock.px[j].cure += (cure - self.wet.clock.px[j].cure) * weight;
            }
            for k in 0..crate::wet::LAT { self.wet.lat[j][k] += (source[k] - self.wet.lat[j][k]) * weight; }
            self.wet.lat[j].blend_parts(&source, weight);
            for k in 0..self.wet.hide[j].len() { self.wet.hide[j][k] += (prop[k] - self.wet.hide[j][k]) * weight; }
            volumes[from] -= amount; volumes[to] = volume;
        }
        for y in 0..eh {
            for x in 0..ew {
                let k = y * ew + x;
                if t[k] <= 0.0 { continue; }
                let hd = &mut self.wet.hide[(ex.1 + y) * w + ex.0 + x];
                hd[7] = packed[k] / t[k];
                if !oil.is_empty() { oil[k] = if self.drain { crate::bristle::surface_oil(hd) * crate::wet::PACKED_OIL / hd[5].max(0.05) } else { hd[4] }; }
            }
        }
    }

    fn bake_with_scratch(&mut self, all: bool, end: f64, scratch: &mut [Vec<f32>; 8]) {
        let Some((x0, y0, x1, y1)) = self.wet.dirty else { return };
        let ((w, h), pad) = ((self.f.w, self.f.h), ((2.0 / self.px_mm()).ceil() as usize).max(2));
        let ex = (x0.saturating_sub(pad), y0.saturating_sub(pad), (x1.min(w) + pad).min(w), (y1.min(h) + pad).min(h));
        let ((ew, eh), par) = ((ex.2 - ex.0, ex.3 - ex.1), (ex.2 - ex.0) * (ex.3 - ex.1) >= PAR_MIN);
        let has_gel = |y: usize| (ex.0..ex.2).any(|x| { let i = y * w + x; self.wet.vol[i] >= 1e-5 && self.wet.clock.px.get(i).is_some_and(|p| p.cure >= GEL) });
        if !all && !if par { (ex.1..ex.3).into_par_iter().any(has_gel) } else { (ex.1..ex.3).any(has_gel) } { return; }
        let [add, stiff, oil, sets, rates, cv, prev, fluid] = scratch;
        for (v, fill) in [(&mut *add, 0.0), (&mut *stiff, 0.5), (&mut *oil, 1.0), (&mut *sets, SET_TIME)] { v.resize(ew * eh, fill); v.fill(fill); }
        let (drain, pace) = (self.drain, Pace::of(self.engine));
        if drain { fluid.resize(ew * eh, 1.0); fluid.fill(1.0); }
        rates.resize(if all { 0 } else { ew * eh }, 0.0); rates.fill(0.0);
        let (mut any, cp) = (false, &self.wet.clock.px);
        for y in 0..eh {
            for x in 0..ew {
                let (i, v) = ((ex.1 + y) * w + ex.0 + x, self.wet.vol[(ex.1 + y) * w + ex.0 + x]);
                if v >= 1e-5 && (all || cp.get(i).is_some_and(|p| p.cure >= GEL)) {
                    let (k, hd) = (y * ew + x, &self.wet.hide[i]);
                    (add[k], stiff[k], oil[k]) = (v * COAT_UM, hd[1], hd[4]);
                    if drain { oil[k] = crate::bristle::surface_oil(hd) * crate::wet::PACKED_OIL / hd[5].max(0.05); fluid[k] = 1.0 - hd[7].clamp(0.0, 1.0); }
                    if let Some(p) = cp.get(i) {
                        sets[k] = p.lev;
                        if !all { rates[k] = pace.set_rate(rate(p.th, lean_of(drain, hd), hd[2])); }
                    }
                    any = true;
                }
            }
        }
        if all { self.wet.dirty = None; }
        if !any {
            if all {
                for y in ex.1..ex.3 { for v in &mut self.wet.vol[y * w + ex.0..y * w + ex.2] { if *v < 1e-5 { *v = 0.0; } } }
                self.clear_bare_solvent(ex);
            }
            return;
        }
        let t = if self.engine >= 9 {
            for y in 0..eh { for x in 0..ew { self.height[(ex.1 + y) * w + ex.0 + x] += add[y * ew + x]; } }
            self.surf_gen += 1;
            add.clone()
        } else {
            self.settle_for(ex, add, stiff, sets, self.engine >= 4, drain.then_some(&fluid[..]))
        };
        if self.engine >= 4 {
            for y in 0..eh {
                for x in 0..ew {
                    let k = y * ew + x;
                    if add[k] > 0.0 {
                        let (i, coats) = ((ex.1 + y) * w + ex.0 + x, t[k].max(0.0) / COAT_UM);
                        self.gloss[i] += (smoothstep(0.15, 1.3, oil[k]) - self.gloss[i]) * smoothstep(0.05, 0.6, coats);
                        self.absorb[i] *= (-coats / 0.4).exp();
                    }
                }
            }
        }
        let cover = {
            cv.clear();
            let mut any_partial = false;
            for y in ex.1..ex.3 {
                let row = y * w;
                for x in ex.0..ex.2 {
                    let c = if self.wet.vol[row + x] >= 1e-5 { self.wet.cover[row + x] } else { 0.0 };
                    any_partial |= c > 0.0 && c < 1.0;
                    cv.push(c);
                }
            }
            if any_partial {
                for _ in 0..2 {
                    prev.clone_from(cv);
                    let held = |x: usize, y: usize| prev[(y - ex.1) * ew + x - ex.0];
                    for y in ex.1 + 1..ex.3.saturating_sub(1) {
                        for x in ex.0 + 1..ex.2.saturating_sub(1) {
                            let c = held(x, y);
                            if c >= 1.0 || c <= 0.0 { continue; }
                            let across = [((x - 1, y), (x + 1, y)), ((x, y - 1), (x, y + 1)), ((x - 1, y - 1), (x + 1, y + 1)), ((x + 1, y - 1), (x - 1, y + 1))];
                            cv[(y - ex.1) * ew + x - ex.0] = across.iter().fold(c, |m, &(a, b)| m.max(held(a.0, a.1).min(held(b.0, b.1))));
                        }
                    }
                }
            }
            &*cv
        };
        let (px_um, spectral, volume_latent) = (self.px_mm() * 1000.0, self.spectral_films(), self.engine >= crate::PIGMENT_MIXER);
        if spectral && self.backing.is_empty() { self.backing.resize(self.px.len(), Default::default()); }
        let wet = &mut self.wet;
        let (lat, hide) = (&wet.lat, &wet.hide);
        let bake_row = |j: usize, px: &mut [crate::Rgb], vv: &mut [f32], ff: &mut [f32], cvr: &mut [f32], mut backing: Option<&mut [crate::mixer::Backing]>| {
            let y = ex.1 + j;
            for x in ex.0..ex.2 {
                let k = j * ew + x - ex.0;
                if vv[x] < 1e-5 { if all { vv[x] = 0.0; cvr[x] = 1.0; } continue; }
                if add[k] <= 0.0 { continue; }
                let (ti, i) = (t[k] / COAT_UM, y * w + x);
                let cov = crate::wet::bead_cover(cover[k], ti, px_um);
                px[x] = if let Some(bk) = backing.as_deref_mut() {
                    bk[x] = bk[x].under(px[x]).over_wet(&lat[i], hide[i][0], ti, cov);
                    bk[x].color
                } else {
                    crate::wet::over_latent(&lat[i], hide[i][0], px[x], ti, cov, false, volume_latent)
                };
                ff[x] += ti; vv[x] = 0.0; cvr[x] = 1.0;
            }
        };
        if par {
            let bk_rows = if spectral { rayon::iter::Either::Left(self.backing[ex.1 * w..ex.3 * w].par_chunks_mut(w).map(Some)) } else { rayon::iter::Either::Right((ex.1..ex.3).into_par_iter().map(|_| None)) };
            self.px[ex.1 * w..ex.3 * w].par_chunks_mut(w).zip(wet.vol[ex.1 * w..ex.3 * w].par_chunks_mut(w)).zip(self.film[ex.1 * w..ex.3 * w].par_chunks_mut(w)).zip(wet.cover[ex.1 * w..ex.3 * w].par_chunks_mut(w)).zip(bk_rows).enumerate()
                .for_each(|(j, ((((px, vv), ff), cvr), bk))| bake_row(j, px, vv, ff, cvr, bk));
        } else {
            for j in 0..eh {
                let s = (ex.1 + j) * w;
                let bk = spectral.then(|| &mut self.backing[s..s + w]);
                bake_row(j, &mut self.px[s..s + w], &mut wet.vol[s..s + w], &mut self.film[s..s + w], &mut wet.cover[s..s + w], bk);
            }
        }
        self.clear_bare_solvent(ex);
        if self.skins() {
            for y in 0..eh {
                for x in 0..ew {
                    let k = y * ew + x;
                    if add[k] > 0.0 {
                        let i = (ex.1 + y) * w + ex.0 + x;
                        self.skin_bake(i, t[k], self.wet.clock.px.get(i).map_or(0.0, |p| p.cure), end);
                    }
                }
            }
        }
        if self.wet.clock.px.is_empty() { return; }
        let tacky_row = |j: usize, row: &mut [Px]| {
            let mut span: Option<(usize, usize)> = None;
            for x in ex.0..ex.2 {
                let k = j * ew + x - ex.0;
                if add[k] <= 0.0 { continue; }
                let p = &mut row[x];
                if all || p.cure >= 1.0 { p.sub = 1.0; }
                else { p.sub = p.cure; p.srate = rates[k]; span = Some(span.map_or((x, x + 1), |(a, _)| (a, x + 1))); }
                (p.cure, p.lev, p.seen, p.th) = (0.0, SET_TIME, 0.0, 0.0);
            }
            span
        };
        let spans: Vec<Option<(usize, usize)>> = if par {
            self.wet.clock.px[ex.1 * w..ex.3 * w].par_chunks_mut(w).enumerate().map(|(j, r)| tacky_row(j, r)).collect()
        } else {
            self.wet.clock.px[ex.1 * w..ex.3 * w].chunks_mut(w).enumerate().map(|(j, r)| tacky_row(j, r)).collect()
        };
        for (j, s) in spans.into_iter().enumerate() {
            if let Some((a, b)) = s { self.wet.clock.tacky = Some(union(self.wet.clock.tacky, (a, ex.1 + j, b, ex.1 + j + 1))); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bristle::{Gesture, Held, Tool};
    use crate::color::hex;
    use crate::surface::Linen;
    use crate::wet::Paint;

    fn canvas() -> Canvas { Canvas::new(300, 1.0, hex("#c8b89a")).with_linen(Linen::fine(3)) }
    fn band(c: &mut Canvas, p: Paint, y: f32, seed: u64) {
        let mut h = Held::new(Tool::filbert(40.0), seed);
        h.load(p, 1.0);
        c.drag(&mut h, &Gesture::new(vec![(150.0, y), (850.0, y)]).pressure(0.9, 0.9), None);
    }
    fn lead_white() -> Paint { Paint::body(hex("#e8e4d8")).with_drying(drier::LEAD_WHITE) }

    #[test]
    fn solvent_wet_settling_does_not_depend_on_wait_partition() {
        let mut c = Canvas::new(32, 1.0, [1.0; 3]).with_engine(9).with_size_mm(4.0);
        let paint = Paint::new([0.4; 3], 0.9, 0.1).with_drying(0.01);
        c.wet.solv = vec![0.0; 32 * 32];
        for y in 8..24 {
            for x in 8..24 {
                let i = y * 32 + x;
                c.wet.vol[i] = if x < 16 { 4.0 } else { 0.5 };
                c.wet.lat[i] = paint.latent(); c.wet.hide[i] = paint.prop(); c.wet.solv[i] = 20.0; c.wet.cover[i] = 1.0;
            }
        }
        c.wet.dirty = Some((8, 8, 24, 24));
        let mut single = c.clone();
        single.wait(1.0);
        for parts in [4, crate::thinner::FLOW_TICKS] {
            let mut split = c.clone();
            for _ in 0..parts { split.wait(1.0 / parts as f32); }
            for (&a, &b) in single.wet.vol.iter().zip(&split.wet.vol) { assert!((a - b).abs() * COAT_UM <= 1e-3); }
            assert!(split.wet.clock.px.iter().zip(&split.wet.vol).all(|(p, &v)| v < 1e-5 || p.lev == 0.0));
            let mut baked = single.clone(); baked.dry(); split.dry();
            for (&a, &b) in baked.height.iter().zip(&split.height) { assert!((a - b).abs() <= 1e-3); }
        }
    }

    #[test]
    fn settling_carries_cure_before_the_receiving_film_ages() {
        let mut c = Canvas::new(16, 1.0, [1.0; 3]).with_engine(9).with_size_mm(2.0);
        let paint = Paint::new([0.4; 3], 0.9, 0.1);
        for i in 0..256 { c.wet.vol[i] = if i % 16 < 8 { 4.0 } else { 0.5 }; c.wet.lat[i] = paint.latent(); c.wet.hide[i] = paint.prop(); c.wet.cover[i] = 1.0; }
        c.wet.dirty = Some((0, 0, 16, 16));
        c.wait(0.0);
        for (i, p) in c.wet.clock.px.iter_mut().enumerate() { p.cure = if i % 16 < 8 { 0.0 } else { GEL - 1e-6 }; p.lev = SET_TIME * fluid(p.cure); }
        let inv = |c: &Canvas| c.wet.vol.iter().zip(&c.wet.clock.px).map(|(&v, p)| v as f64 * p.cure as f64).sum::<f64>();
        let before = inv(&c);
        c.level_open();
        assert!((before - inv(&c)).abs() < 1e-5);
        let (r, v) = (8 * 16 + 8, c.wet.vol[8 * 16 + 8]);
        assert!(v > 0.5 && (c.wet.clock.px[r].cure - (GEL - 1e-6) * 0.5 / v).abs() < 1e-6);
        c.wait(0.1);
        assert_eq!((c.wet.vol[r], c.film[r]), (v, 0.0));

        let mut c = Canvas::new(3, 1.0, [1.0; 3]).with_engine(9);
        c.wet.clock.px = vec![Px::FRESH; 9];
        for (i, cure) in [(0, 0.12), (1, 0.0), (2, 0.03)] { c.wet.hide[i] = paint.prop(); c.wet.lat[i] = paint.latent(); c.wet.clock.px[i].cure = cure; }
        c.transport_settled((0, 0, 3, 1), &[20.0, 10.0, 10.0], &[15.0, 10.0, 15.0], &[(0, 1, 5.0), (1, 2, 5.0)], &mut [0.0; 3]);
        for (i, cure) in [(0, 0.12), (1, 0.04), (2, 1.0 / 30.0)] { assert!((c.wet.clock.px[i].cure - cure).abs() < 1e-6); }
    }

    #[test]
    fn settling_conserves_extensive_pigments_at_different_dilutions() {
        let mut p = crate::Palette::new("settling dilutions", crate::palette::catalog());
        (p.engine, p.glaze_film, p.carried_paint) = (9, true, true);
        let mut c = Canvas::new(3, 1.0, [1.0; 3]).with_engine(9);
        for (i, name, med) in [(0, "Prussian blue", 0.9), (1, "lead white", 0.0)] {
            let paint = p.pile(vec![(p.tubes.iter().position(|t| t.name == name).unwrap(), 1.0)]).paint(med);
            c.wet.lat[i] = paint.latent(); c.wet.hide[i] = paint.prop();
        }
        let inv = |c: &Canvas, vols: &[f32; 9]| {
            let mut v: Vec<f64> = (0..crate::wet::LAT).map(|k| (0..9).map(|i| vols[i] as f64 * c.wet.lat[i][k] as f64).sum()).collect();
            v.extend((0..p.tubes.len()).map(|t| (0..9).map(|i| vols[i] as f64 * c.wet.lat[i].parts.iter().filter(|x| x.0 == t).map(|x| x.1 as f64).sum::<f64>()).sum::<f64>()));
            v
        };
        let (a0, a1) = ([20.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], [15.0, 15.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let before = inv(&c, &a0);
        c.transport_settled((0, 0, 3, 3), &a0, &a1, &[(0, 1, 5.0)], &mut [0.0; 9]);
        for (a, b) in before.iter().zip(inv(&c, &a1)) { assert!((a - b).abs() < 1e-6 * a.abs().max(1.0)); }
    }

    #[test]
    fn settling_transfers_surface_oil_and_keeps_the_packed_layer() {
        let mut c = Canvas::new(3, 1.0, [1.0; 3]).with_engine(9).with_drain(true);
        let paint = Paint::body(hex("#405070"));
        for (i, oil, pk) in [(0, 0.8, 0.5), (1, 0.7, 0.0), (2, 0.9, 0.5)] {
            c.wet.lat[i] = paint.latent(); c.wet.hide[i] = paint.prop();
            (c.wet.hide[i][4], c.wet.hide[i][5], c.wet.hide[i][6], c.wet.hide[i][7]) = (oil, crate::wet::PACKED_OIL, 0.6, pk);
        }
        let mut oil = [0.0; 3];
        c.transport_settled((0, 0, 3, 1), &[20.0, 10.0, 10.0], &[15.0, 15.0, 10.0], &[(0, 1, 5.0)], &mut oil);
        for (i, bulk, top, pk) in [(0, 11.0 / 15.0, 1.0, 10.0), (1, 0.8, 0.8, 0.0), (2, 0.9, 1.2, 5.0)] {
            assert!((c.wet.hide[i][4] - bulk).abs() < 1e-6 && (oil[i] - top).abs() < 1e-6 && (c.wet.hide[i][7] * [15.0, 15.0, 10.0][i] - pk).abs() < 1e-6);
        }
        let t = [14.0, 15.0, 11.0];
        c.transport_settled((0, 0, 3, 1), &[15.0, 15.0, 10.0], &t, &[(0, 2, 3.0), (2, 0, 2.0)], &mut oil);
        for (i, bulk, top, pk) in [(0, 10.25 / 14.0, 1.0625, 10.0), (1, 0.8, 0.8, 0.0), (2, 9.75 / 11.0, 1.125, 5.0)] {
            assert!((c.wet.hide[i][4] - bulk).abs() < 1e-6 && (oil[i] - top).abs() < 1e-6 && (c.wet.hide[i][7] * t[i] - pk).abs() < 1e-6);
        }
        assert!((t.iter().enumerate().map(|(i, v)| v * c.wet.hide[i][4]).sum::<f32>() - 32.0).abs() < 1e-5);
    }

    #[test]
    fn untouched_relief_does_not_depend_on_wait_partition() {
        for (size, mm) in [(128, 700.0), (400, 80.0)] {
            let mut c = Canvas::new(size, 1.0, [0.45; 3]).with_engine(9).with_size_mm(mm).with_drain(true).with_glaze_film(true);
            for (x, um) in [(220.0, 25.0f32), (500.0, 76.2), (780.0, 254.0)] {
                let mut k = crate::Knife::new(260.0); k.load(Paint::new([0.45; 3], 0.9, 0.8), 1.0);
                let p = 1.0 - (um / 300.0).powf(2.0 / 3.0);
                c.knife(&mut k, &[(x, 100.0), (x, 900.0)], (p, p), Some(0.0), true, 0.0);
            }
            c.wait(0.0);
            let mut dry = c.clone(); dry.dry();
            let total = dry.clock() as f32 * 1.1;
            for share in [0.25, 0.6, 1.0] {
                let mut single = c.clone(); single.wait(total * share);
                for n in [10, 100] {
                    let mut split = c.clone();
                    for step in 0..n {
                        split.wait(total * share / n as f32);
                        if step == n / 2 { let mut b = Vec::new(); split.write_state(&mut b, "").unwrap(); split = Canvas::read_state(&mut &b[..]).unwrap().0; }
                    }
                    for (a, b) in single.wet_surface().iter().zip(split.wet_surface()) { assert!((a - b).abs() <= 1e-3); }
                    if share == 1.0 { assert_eq!((&single.height, &single.film, &single.height), (&split.height, &split.film, &dry.height)); }
                }
            }
        }
    }

    #[test]
    fn covers_stay_above_dry_paint_without_inventing_peaks() {
        let mut base = Canvas::new(384, 1.0, [0.45; 3]).with_engine(9).with_size_mm(48.0);
        for pass in 0..3 {
            let mut h = Held::new(Tool::hog_flat(200.0), 17 + pass).with_engine(9);
            h.load(Paint::new([0.45; 3], 0.9, 1.0), 1.0);
            base.drag(&mut h, &Gesture::line((200.0, 490.0 + pass as f32 * 5.0), (800.0, 490.0 + pass as f32 * 5.0)).ramps(0.0, 0.0).shake(0.0), None);
        }
        for _ in 0..2000 { base.wait(60.0); if base.wet.vol.iter().all(|v| *v < 1e-5) { break; } }
        base.dry();
        assert!(base.height.iter().any(|h| *h > 500.0));
        for gap in [5.0f32, 120.0] {
            let (mut c, mut k) = (base.clone(), crate::Knife::new(260.0));
            k.load(Paint::new([0.45; 3], 0.9, 0.1), 1.0);
            let p = 1.0 - (gap / 300.0).powf(2.0 / 3.0);
            c.knife(&mut k, &[(300.0, 500.0), (700.0, 500.0)], (p, p), Some(std::f32::consts::FRAC_PI_2), true, 0.0);
            let fresh = c.wet_surface();
            let ceiling = fresh.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            c.dry();
            for ((wet, baked), old) in fresh.iter().zip(&c.height).zip(&base.height) { assert!(wet >= old && baked >= old && *baked <= ceiling + 1e-3); }
        }
    }

    #[test]
    fn settling_conserves_each_colorant_in_overlapping_knife_marks() {
        let mut p = crate::Palette::new("drying", crate::palette::catalog());
        (p.engine, p.glaze_film, p.carried_paint) = (9, true, true);
        let tube = |name| p.tubes.iter().position(|t| t.name == name).unwrap();
        let mut c = Canvas::new(400, 1.0, [1.0; 3]).with_engine(9).with_drain(true).with_glaze_film(true);
        let mut k = crate::Knife::new(200.0);
        k.load(p.pile(vec![(tube("Prussian blue"), 1.0)]).paint(0.9), 1.0);
        c.knife(&mut k, &[(420.0, 250.0), (420.0, 750.0)], (0.45, 0.45), Some(0.0), true, 0.1);
        k.wipe();
        k.load(p.pile(vec![(tube("lead white"), 1.0)]).paint(0.9), 1.0);
        c.knife(&mut k, &[(580.0, 350.0), (580.0, 650.0)], (0.9, 0.9), Some(0.0), true, 0.9);
        let inv = |c: &Canvas, coats: &[f32]| {
            let mut v: Vec<f64> = (0..crate::wet::LAT).map(|pig| coats.iter().enumerate().map(|(i, &u)| u as f64 * c.wet.lat[i][pig] as f64 * c.wet.hide[i][0] as f64 / crate::mixer::scattering9(&c.wet.lat[i]).max(1e-9) as f64).sum()).collect();
            v.extend((0..p.tubes.len()).map(|t| coats.iter().enumerate().map(|(i, &u)| u as f64 * c.wet.lat[i].parts.iter().filter(|x| x.0 == t).map(|x| x.1 as f64).sum::<f64>()).sum::<f64>()));
            v
        };
        let (before, vol, old) = (inv(&c, &c.wet.vol), c.wet.vol.iter().map(|&v| v as f64).sum::<f64>(), c.film.clone());
        c.dry();
        let film: Vec<_> = c.film.iter().zip(old).map(|(a, b)| a - b).collect();
        for (&a, &b) in before.iter().zip(&inv(&c, &film)) { assert!((a - b).abs() <= a.abs() * 1e-5 + 1e-6); }
        assert!((vol - film.iter().map(|&v| v as f64).sum::<f64>()).abs() <= vol * 1e-6);
    }

    #[test]
    fn a_scraped_nan_film_can_wait_without_a_thickness_buffer() {
        let mut c = canvas().with_engine(crate::ENGINE);
        band(&mut c, lead_white(), 400.0, 1);
        c.wait(0.01);
        for p in &mut c.wet.clock.px { p.cure = f32::NAN; }
        let mut knife = crate::bristle::Knife::new(8.0);
        c.knife(&mut knife, &[(644.0, 390.0), (644.0, 410.0)], (1.0, 1.0), Some(0.0), false, 1.0);
        assert!(c.wet.vol.iter().any(|v| v.is_nan()));
        for v in &mut c.wet.vol { if *v > 0.0 { *v = f32::NAN; } }
        c.wait(1.0);
    }

    #[test]
    fn checkpoint_mid_drying_resumes_exactly() {
        let mut a = canvas();
        band(&mut a, lead_white(), 400.0, 1); a.wait(45.0);
        band(&mut a, Paint::scumble(hex("#405070")), 430.0, 2);
        let mut buf = Vec::new(); a.write_state(&mut buf, "").unwrap();
        let (mut b, _) = Canvas::read_state(&mut std::io::Cursor::new(buf)).unwrap();
        for c in [&mut a, &mut b] { c.wait(120.0); band(c, Paint::body(hex("#a04020")), 460.0, 3); c.wait(30.0); c.dry(); }
        crate::tests::image_tolerance::assert_fields_close(a.px.iter().flatten().copied(), b.px.iter().flatten().copied());
        crate::tests::image_tolerance::assert_fields_close(a.height.iter().copied(), b.height.iter().copied());
        crate::tests::image_tolerance::assert_fields_close(a.film.iter().copied(), b.film.iter().copied());
        assert_eq!(a.clock(), b.clock());
    }
}
