//! The hand's ledger: marks counted as planned and estimated hand time.

use crate::bristle::{Kind, Tool};
use crate::canvas::Canvas;

pub mod pace {
    pub const FITTS_A: f64 = 0.1;
    pub const FITTS_B: f64 = 0.122;
    pub const STEER_B: f64 = 0.11;
    pub const TUNNEL: f64 = 4.0;
    pub const TUNNEL_MIN_MM: f64 = 3.0;
    pub const V_MAX: f64 = 400.0;
    pub const HOP_MIN_W: f64 = 2.0;
    pub const DWELL: f64 = 0.08;
    pub const TAP_MIN: f64 = 1.0 / 6.0;
    pub const RELOAD: f64 = 2.5;
    pub const REMIX: f64 = 20.0;
    pub const WIPE: f64 = 2.0;
    pub const DABS_PER_RELOAD: f64 = 8.0;
    pub const PENCIL_MM_S: f64 = 40.0;
    pub const PENCIL_LINE: f64 = 0.3;
    pub const GLAZE_MM2_S: f64 = 25.0 * 150.0 / 2.0;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Tally {
    pub strokes: u64,
    pub touches: u64,
    pub length_mm: f64,
    pub reloads: f64,
    pub remixes: u64,
    pub wipes: u64,
    pub lines: u64,
    pub secs: f64,
    pub clocked: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Piles { pub piles: Vec<[f32; 3]> }

impl Piles {
    pub const PILES: usize = 16;
    pub const SAME: f32 = 0.035;

    pub fn dip(&mut self, c: crate::Rgb) -> bool {
        let l = crate::color::to_oklab(c);
        let d = |p: &[f32; 3]| ((p[0] - l[0]).powi(2) + (p[1] - l[1]).powi(2) + (p[2] - l[2]).powi(2)).sqrt();
        if let Some(i) = self.piles.iter().rposition(|p| d(p) < Self::SAME) {
            let p = self.piles.remove(i);
            self.piles.push(p);
            return false;
        }
        if self.piles.len() >= Self::PILES { self.piles.remove(0); }
        self.piles.push(l);
        true
    }
    pub fn trip(&mut self, t: &mut Tally, c: crate::Rgb) { if self.dip(c) { t.remix() } else { t.reload(1.0) } }
    pub fn knife(&mut self, t: &mut Tally, c: crate::Rgb) { self.dip(c); t.knife(); }
}

fn mark_mm(tool: &Tool, mm_per_unit: f32) -> f64 {
    let w = tool.width as f64 * mm_per_unit as f64;
    match tool.kind { Kind::Rigger => 0.5 * w, _ => w }.max(0.05)
}

pub fn stroke_secs(len_mm: f64, w_mm: f64) -> f64 {
    let hop = len_mm.max(pace::HOP_MIN_W * w_mm);
    let aim = pace::FITTS_A + pace::FITTS_B * (1.0 + hop / (2.0 * w_mm)).log2();
    let tunnel = (pace::TUNNEL * w_mm).max(pace::TUNNEL_MIN_MM);
    aim + (pace::STEER_B * len_mm / tunnel).max(len_mm / pace::V_MAX)
}

pub fn touch_secs() -> f64 {
    (pace::FITTS_A + pace::FITTS_B * (1.0 + 3.0 / 2.0f64).log2() + pace::DWELL).max(pace::TAP_MIN)
}

impl Tally {
    pub fn stroke(&mut self, tool: &Tool, pts: &[(f32, f32)], mm_per_unit: f32) {
        let len = crate::path::length(pts) as f64 * mm_per_unit as f64;
        self.strokes += 1;
        self.length_mm += len;
        self.secs += stroke_secs(len, mark_mm(tool, mm_per_unit));
    }
    pub fn touch(&mut self) { self.touches += 1; self.secs += touch_secs(); }
    pub fn reload(&mut self, n: f64) { self.reloads += n; self.secs += n * pace::RELOAD; }
    pub fn remix(&mut self) { self.remixes += 1; self.secs += pace::REMIX + pace::RELOAD; }
    pub fn knife(&mut self) { self.remixes += 1; self.secs += pace::REMIX; }
    pub fn wipe(&mut self) { self.wipes += 1; self.secs += pace::WIPE; }
    pub fn draw(&mut self, lines: u64, mm: f64) { self.lines += lines; self.secs += lines as f64 * pace::PENCIL_LINE + mm.max(0.0) / pace::PENCIL_MM_S; }
    pub fn glaze(&mut self, area_mm2: f64) { self.secs += area_mm2.max(0.0) / pace::GLAZE_MM2_S; }
    pub fn since(&self, b: &Tally) -> Tally {
        Tally {
            strokes: self.strokes - b.strokes, touches: self.touches - b.touches, length_mm: self.length_mm - b.length_mm,
            reloads: self.reloads - b.reloads, remixes: self.remixes - b.remixes, wipes: self.wipes - b.wipes,
            lines: self.lines - b.lines, secs: self.secs - b.secs, clocked: self.clocked - b.clocked,
        }
    }
    pub fn minutes(&self) -> f64 { self.secs / 60.0 }
    pub(crate) fn to_words(self) -> [u64; 9] {
        [self.strokes, self.touches, self.remixes, self.wipes, self.lines, self.length_mm.to_bits(), self.reloads.to_bits(), self.secs.to_bits(), self.clocked.to_bits()]
    }
    pub(crate) fn from_words(w: [u64; 9]) -> Option<Tally> {
        let [strokes, touches, remixes, wipes, lines, ..] = w;
        let [length_mm, reloads, secs, clocked] = [w[5], w[6], w[7], w[8]].map(f64::from_bits);
        [length_mm, reloads, secs, clocked].iter().all(|v| v.is_finite()).then_some(Tally { strokes, touches, length_mm, reloads, remixes, wipes, lines, secs, clocked })
    }
}

impl std::fmt::Display for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} strokes ({:.1} m of path), {} touches, {:.0} reloads, {} piles mixed, {} wipes, {} pencil lines: {:.1} min",
            self.strokes, self.length_mm / 1000.0, self.touches, self.reloads, self.remixes, self.wipes, self.lines, self.minutes())
    }
}

#[cfg(feature = "hand-hook")]
pub mod hand_hook {
    use crate::Canvas;
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut(&Canvas)>;
    thread_local! { static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) }; }

    pub fn set(f: Option<Hook>) -> Option<Hook> { HOOK.with(|h| std::mem::replace(&mut *h.borrow_mut(), f)) }
    pub(crate) fn call(c: &Canvas) {
        let Some(mut f) = HOOK.with(|h| h.borrow_mut().take()) else { return };
        f(c);
        HOOK.with(|h| { let mut h = h.borrow_mut(); if h.is_none() { *h = Some(f); } });
    }
}

impl Canvas {
    pub fn set_hand_time(&mut self, slice_min: Option<f32>) {
        self.hand_slice = slice_min.filter(|s| s.is_finite() && *s > 0.0);
        self.tally.clocked = self.tally.secs;
    }
    pub fn hand_time(&self) -> Option<f32> { self.hand_slice }
    pub(crate) fn hand_slice_secs(&self) -> Option<f64> { self.hand_slice.map(|m| m as f64 * 60.0) }

    pub(crate) fn covering_slice_secs(&self, slice: Option<f64>, paints: impl IntoIterator<Item = crate::wet::Paint>, secs: &[f64]) -> Option<f64> {
        if std::env::var("PAINT_COARSE_AGING").is_ok_and(|v| v == "1") {
            slice.map(|s| self.bounded_slice_secs(s, paints, secs))
        } else { slice }
    }

    fn bounded_slice_secs(&self, slice: f64, paints: impl IntoIterator<Item = crate::wet::Paint>, secs: &[f64]) -> f64 {
        use crate::drying::{GEL, OPEN_SHARE, TOUCH_DRY_MIN, TOUCH_DRY_MIN_3, rate};
        let total: f64 = secs.iter().sum();
        if self.engine != 5 || self.f.w != self.f.full_w || self.f.h != self.f.full_h || total <= slice || !total.is_finite() || self.wet.clock.tacky.is_some() || self.wet.has_solvent(self.f.w) {
            return slice;
        }
        let mut drying = 0.01f32;
        for paint in paints {
            if paint.thinner > 0.0 || !paint.drying.is_finite() { return slice; }
            drying = drying.max(paint.drying);
        }
        let mut cure = 0.0f32;
        if let Some((x0, y0, x1, y1)) = self.wet.dirty {
            for y in y0..y1.min(self.f.h) {
                for x in x0..x1.min(self.f.w) {
                    let i = y * self.f.w + x;
                    if self.wet.vol[i] <= 0.0 { continue; }
                    let (c, d) = (self.wet.clock.px.get(i).map_or(0.0, |p| p.cure), self.wet.hide[i][2]);
                    if !c.is_finite() || !d.is_finite() || c >= 0.5 * GEL { return slice; }
                    (cure, drying) = (cure.max(c), drying.max(d));
                }
            }
        }
        let fastest = rate(0.0, 1.0, drying) as f64 * (TOUCH_DRY_MIN / TOUCH_DRY_MIN_3 * GEL / OPEN_SHARE) as f64;
        if cure as f64 + fastest * total / 60.0 >= (0.5 * GEL) as f64 { return slice; }
        let bounded = (4.0 * slice).min(3600.0).min(60.0 * 0.02 / fastest);
        let largest_tile = secs.iter().copied().fold(0.0f64, f64::max);
        if bounded >= slice + largest_tile { bounded } else { slice }
    }

    pub fn hand_owed_secs(&self) -> f64 {
        if self.hand_slice.is_none() { 0.0 } else { (self.tally.secs - self.tally.clocked).max(0.0) }
    }
    pub fn now_min(&self) -> f64 { self.clock() + self.hand_owed_secs() / 60.0 }

    pub fn clock_hand_min(&mut self) -> f64 {
        let owed = self.hand_owed_secs();
        if owed > 0.0 { self.hand_pass(owed); }
        if self.hand_slice.is_some() && (matches!(self.work_tile_mode().as_deref(), Some("1" | "quarter")) || (self.engine == 5 && std::env::var("PAINT_COARSE_AGING").is_ok_and(|v| v == "1"))) {
            self.tally.clocked = self.tally.secs;
        }
        owed / 60.0
    }

    pub(crate) fn hand_pass(&mut self, secs: f64) {
        self.wait((secs / 60.0) as f32);
        self.tally.clocked += secs;
        #[cfg(feature = "hand-hook")]
        hand_hook::call(self);
    }

    pub fn tally(&self) -> Tally { self.tally }
    pub fn tally_mut(&mut self) -> &mut Tally { &mut self.tally }
    pub fn mm_per_unit(&self) -> f32 { self.mm_per_unit }
}
