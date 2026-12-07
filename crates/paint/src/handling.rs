//! Working an area with a simulated brush (`Handling` + `Canvas::work`).

use crate::bristle::{Clip, Gesture, Held, Orient, Rect, Tool, footprint};
use crate::canvas::{Canvas, Frame};
use crate::color::{Rgb, from_oklab, to_oklab};
use crate::mask::Mask;
use crate::palette::Palette;
use crate::rng::Rng;
use crate::sched::TileOrder;
use crate::tally::Piles;
use crate::wet::Paint;

type Field<'a, T> = Box<dyn Fn(f32, f32) -> T + Sync + 'a>;
pub type Dip<'a> = Box<dyn Fn(&Held, &[(usize, f32)], u64) -> Paint + Sync + 'a>;

const FEATHER_OF_TRAIL: f32 = 1.0 / 6.0;
const OPEN_COATS: f32 = 0.05;
const DAB_SHARE: f32 = 0.6;
const FILL_BARE: f32 = 0.04;
const FILM_REACH: f32 = 0.97;
const SCALE_RANGE: (f32, f32) = (0.15, 6.0);

pub struct Handling<'a> {
    pub dip_with: Option<Dip<'a>>,
    pub tool: Tool,
    pub length: (f32, f32),
    pub coverage: f32,
    pub angle: Field<'a, f32>,
    pub angle_jitter: f32,
    pub color: Field<'a, Rgb>,
    pub jitter: (f32, f32),
    pub hiding: f32,
    pub stiff: f32,
    pub mix_jitter: f32,
    pub pile: Option<(&'a Palette, crate::palette::Mixture, f32)>,
    pub thinner: f32,
    pub load_at: Option<Field<'a, f32>>,
    pub scale_at: Option<Field<'a, f32>>,
    pub piles_at: Option<Vec<(crate::palette::Mixture, f32, f32, Field<'a, f32>)>>,
    pub cut_in: Option<Tool>,
    pub pressure: (f32, f32),
    pub orient: Orient,
    pub dip_every: usize,
    pub load: f32,
    pub wipe: f32,
    pub blender: bool,
    pub scrub: usize,
    pub film: Option<f32>,
    pub clip: bool,
    pub limit: Option<std::sync::Arc<Mask>>,
    pub fence: Option<std::sync::Arc<crate::fence::Fence>>,
    pub fill: Option<bool>,
    pub hug: bool,
    pub threshold: f32,
    pub ramps: (f32, f32),
    pub shake: f32,
    pub curve: f32,
    pub wave: f32,
    pub cross: f32,
    pub drift: (f32, f32),
    pub tail: f32,
    pub broken: f32,
    pub swell: f32,
    pub clump: f32,
    pub order: Option<Order>,
    pub part: crate::bristle::Part,
    pub second: Option<Second<'a>>,
}

pub struct Second<'a> {
    pub palette: &'a Palette,
    pub pile: crate::palette::Mixture,
    pub medium: f32,
    pub thinner: f32,
    pub load: f32,
    pub part: crate::bristle::Part,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Order { #[default] Passages, Sweep(f32), Scatter }

impl<'a> Handling<'a> {
    pub fn new(tool: Tool) -> Self {
        Handling {
            tool, length: (30.0, 90.0), coverage: 2.0, angle: Box::new(|_, _| 0.0), angle_jitter: 0.08,
            color: Box::new(|_, _| [0.5; 3]), jitter: (0.02, 0.006), hiding: 0.85, stiff: 0.8,
            pressure: (0.6, 0.9), orient: Orient::Across, dip_every: 1, load: 0.8 * 0.8, wipe: 0.6,
            blender: false, scrub: 0, film: None, clip: false, limit: None, fence: None, fill: None,
            hug: true, threshold: 0.3, ramps: (0.08, 0.15), shake: 1.0, mix_jitter: 0.08, pile: None,
            thinner: 0.0, load_at: None, scale_at: None, piles_at: None, dip_with: None, cut_in: None,
            curve: 0.05, wave: 0.25, cross: 0.0, drift: (0.12, 300.0), tail: 0.12, broken: 0.06,
            swell: 0.15, clump: 0.3, order: None, part: crate::bristle::Part::ALL, second: None,
        }
    }
    pub fn ruler(mut self) -> Self {
        self.curve = 0.0; self.cross = 0.0; self.drift.0 = 0.0; self.tail = 0.0;
        self.broken = 0.0; self.swell = 0.0; self.clump = 0.0;
        self.order(Order::Scatter)
    }
    pub fn curve(mut self, bow: f32, wave: f32) -> Self { self.curve = bow; self.wave = wave; self }
    pub fn cross(mut self, angle: f32) -> Self { self.cross = angle; self }
    pub fn drift(mut self, amount: f32, scale: f32) -> Self { self.drift = (amount, scale.max(1.0)); self }
    pub fn tail(mut self, share: f32) -> Self { self.tail = share.clamp(0.0, 1.0); self }
    pub fn broken(mut self, share: f32) -> Self { self.broken = share.clamp(0.0, 1.0); self }
    pub fn swell(mut self, sd: f32) -> Self { self.swell = sd; self }
    pub fn clump(mut self, amount: f32) -> Self { self.clump = amount.clamp(0.0, 1.0); self }
    pub fn order(mut self, order: Order) -> Self { self.order = Some(order); self }
    pub fn sweep(self, angle: f32) -> Self { self.order(Order::Sweep(angle)) }
    pub fn length(mut self, a: f32, b: f32) -> Self { self.length = (a, b); self }
    pub fn coverage(mut self, c: f32) -> Self { assert!(c.is_finite() && c >= 0.0, "Handling::coverage must be finite and ≥ 0, got {c}"); self.coverage = c; self }
    pub fn angle(mut self, f: impl Fn(f32, f32) -> f32 + Sync + 'a) -> Self { self.angle = Box::new(f); self }
    pub fn angle_jitter(mut self, a: f32) -> Self { self.angle_jitter = a; self }
    pub fn color(mut self, f: impl Fn(f32, f32) -> Rgb + Sync + 'a) -> Self { self.color = Box::new(f); self }
    pub fn jitter(mut self, l: f32, hue: f32) -> Self { self.jitter = (l, hue); self }
    pub fn paint(mut self, hiding: f32, stiff: f32) -> Self { self.hiding = hiding; self.stiff = stiff; self }
    pub fn piled(mut self, palette: &'a Palette, pile: crate::palette::Mixture, medium: f32) -> Self { self.pile = Some((palette, pile, medium.clamp(-0.5, 1.0))); self }
    pub fn thinner(mut self, t: f32) -> Self { self.thinner = t; self }
    pub fn cut_in(mut self, tool: Tool) -> Self { self.cut_in = Some(tool); self }
    pub fn load_at(mut self, f: impl Fn(f32, f32) -> f32 + Sync + 'a) -> Self { self.load_at = Some(Box::new(f)); self }
    pub fn mix_jitter(mut self, sd: f32) -> Self { self.mix_jitter = sd; self }
    pub fn load(mut self, amount: f32) -> Self { self.load = amount; self }
    pub fn pressure(mut self, a: f32, b: f32) -> Self { self.pressure = (a, b); self }
    pub fn orient(mut self, o: Orient) -> Self { self.orient = o; self }
    pub fn dips(mut self, every: usize, load: f32, wipe: f32) -> Self { self.dip_every = every.max(1); self.load = load; self.wipe = wipe; self }
    pub fn blender(mut self) -> Self { self.blender = true; self }
    pub fn film(mut self, coats: f32) -> Self { assert!(coats.is_finite() && coats > 0.0, "Handling::film must be finite and > 0, got {coats}"); self.film = Some(coats); self }
    pub fn scrub(mut self, n: usize) -> Self { self.scrub = n; self }
    pub fn fence(mut self, fence: std::sync::Arc<crate::fence::Fence>) -> Self { self.fence = Some(fence); self.clip = true; self }
    pub fn clip(mut self, on: bool) -> Self { self.clip = on; self }
    pub fn fill(mut self, on: bool) -> Self { self.fill = Some(on); self }
    pub fn fills(&self) -> bool { self.fill.unwrap_or(false) }
    pub fn limit(mut self, m: std::sync::Arc<Mask>) -> Self { self.limit = Some(m); self }
    pub fn hug(mut self, on: bool) -> Self { self.hug = on; self }
    pub fn threshold(mut self, t: f32) -> Self { self.threshold = t; self }
    pub fn ramps(mut self, attack: f32, release: f32) -> Self { self.ramps = (attack, release); self }
    pub fn shake(mut self, k: f32) -> Self { self.shake = k; self }
    pub fn scale_here(&self, f: Frame, x: f32, y: f32) -> f32 { scale_of(self, f, x, y) }

    fn mean_length(&self) -> f32 {
        let ((a, b), t) = (self.length, self.tail);
        (1.0 - t) * 0.5 * (a + b) + t * DAB_SHARE * 0.45 * a + t * (1.0 - DAB_SHARE) * 1.35 * b
    }
}

struct Plan {
    sources: Vec<(usize, f32)>,
    dip_seed: u64,
    dip2_seed: u64,
    pts: Vec<(f32, f32)>,
    pressure: f32,
    fade: f32,
    dip: Option<Paint>,
    load: f32,
    swell: Vec<f32>,
    passage: u32,
    fresh: bool,
    id: Option<u32>,
    want: Rgb,
    dip2: Option<(Paint, f32, Rgb)>,
    tool: Option<Tool>,
    sized: bool,
    pickup: Option<Rgb>,
}

impl Canvas {
    pub fn work(&mut self, mask: &Mask, hd: &Handling, seed: u64) { self.work_with(&mut Piles::default(), mask, hd, seed); }

    pub fn work_with(&mut self, piles: &mut Piles, mask: &Mask, hd: &Handling, seed: u64) {
        hd.tool.assert_valid();
        self.assert_thinner_supported(hd.pile.is_some() && (hd.thinner > 0.0 || hd.second.as_ref().is_some_and(|s| s.thinner > 0.0) || hd.piles_at.as_ref().is_some_and(|ps| ps.iter().any(|p| p.2 > 0.0))), "Canvas::work");
        if let Some(t) = &hd.cut_in { t.assert_valid(); }
        self.check_mask(mask);
        assert!(hd.coverage.is_finite() && hd.coverage >= 0.0, "Handling::coverage must be finite and ≥ 0, got {}", hd.coverage);
        if hd.coverage == 0.0 { return; }
        let (mut rng, f, mean_len) = (Rng::new(seed), mask.f, hd.mean_length());
        let gap = match hd.film {
            None => (hd.tool.width * mean_len.max(hd.tool.width) / hd.coverage.max(0.05)).sqrt().max(0.5),
            Some(_) => {
                let w = hd.tool.width;
                let area = (mean_len.max(w) + w) * (w + hd.scrub as f32 * 0.35 * w);
                (area / (-(1.0 - FILM_REACH * hd.coverage.min(1.0)).ln()).max(0.05)).sqrt().max(0.5)
            }
        };
        let scale_here = |x: f32, y: f32| scale_of(hd, f, x, y);
        let centers = match &hd.scale_at {
            None => place(hd, f, gap, mean_len, 1.0, seed, &mut rng),
            Some(_) => {
                let mut kmin = f32::MAX;
                let mut y = 0.0;
                while y <= f.height() {
                    let mut x = 0.0;
                    while x <= f.width() {
                        if mask_at(mask, x, y) >= hd.threshold { kmin = kmin.min(scale_here(x, y)); }
                        x += 2.0;
                    }
                    y += 2.0;
                }
                if kmin == f32::MAX {
                    for py in 0..f.h {
                        for px in 0..f.w {
                            if mask.data[py * f.w + px] >= hd.threshold { kmin = kmin.min(scale_here(f.ux(px), f.uy(py))); }
                        }
                    }
                }
                let kmin = if kmin == f32::MAX { 1.0 } else { kmin };
                place(hd, f, gap * kmin, mean_len * kmin, kmin, seed, &mut rng).into_iter().filter(|&(x, y, _)| rng.f() < (kmin / scale_here(x, y)).powi(2)).collect()
            }
        };
        let drift = crate::noise::Fbm::new((seed as u32) ^ 0xD21F, 3, hd.drift.1);
        let reach_in = hd.clip && hd.cut_in.is_none();
        let carry = !hd.clip && hd.cut_in.is_none() && hd.hug && !hd.blender;
        let (mut plans, mut ex, mut ey) = (Vec::with_capacity(centers.len()), 0.0f32, 0.0f32);
        for &(cx, cy, passage) in &centers {
            let mut inside = mask_at(mask, cx, cy) >= hd.threshold;
            let (cx, cy) = if inside || hd.cut_in.is_some() || !hd.hug { (cx, cy) }
                else if let Some(p) = hug_edge(hd, mask, (cx, cy), hd.tool.width * scale_here(cx, cy)) { inside = true; p }
                else { (cx, cy) };
            if !inside && !reach_in && !carry { continue; }
            let (len0, k) = (stroke_length(hd, &mut rng), scale_here(cx, cy));
            let len = if hd.scale_at.is_some() { len0 * k } else { len0 };
            let stool = hd.scale_at.as_ref().map(|_| sized(&hd.tool, k));
            let bend = rng.normal() * hd.angle_jitter;
            let pts: Vec<(f32, f32)> = if hd.scrub > 0 {
                let (sa, ca) = ((hd.angle)(cx, cy) + bend).sin_cos();
                let (amp, adv) = (len * 0.5, stool.as_ref().unwrap_or(&hd.tool).width * 0.35);
                (0..=hd.scrub * 2).map(|k| {
                    let (s, t) = (if k % 2 == 0 { -amp } else { amp }, (k as f32 - hd.scrub as f32) * adv * 0.5);
                    (cx + ca * s - sa * t + rng.normal() * 1.5, cy + sa * s + ca * t + rng.normal() * 1.5)
                }).collect()
            } else { hand_trace(hd, &drift, cx, cy, len, bend, &mut rng) };
            let (cx, cy) = if inside { (cx.clamp(0.0, f.width()), cy.clamp(0.0, f.height())) }
                else if let Some(p) = entry(mask, f, &pts, (cx, cy), hd.threshold) { p } else { continue };
            let width = stool.as_ref().map_or(hd.tool.width, |t| t.width);
            let pts = if hd.cut_in.is_some() { trim_inside(mask, &pts, (cx, cy), width) } else { pts };
            let pts = if carry && !inside { carry_in(mask, &pts, (cx, cy), width, hd.threshold) } else { pts };
            if pts.is_empty() { continue; }
            let pieces = if hd.scrub > 0 { vec![pts] } else { break_stroke(hd, pts, width, &mut rng) };
            for (kp, piece) in pieces.into_iter().enumerate() {
                let st = stool.as_ref().unwrap_or(&hd.tool);
                let n_knots = 2 + (len / (4.0 * st.width.max(1.0))).clamp(1.0, 4.0) as usize;
                let (rect, mut plan) = finish_plan(self, hd, st, (cx, cy), piece, &mut rng);
                if stool.is_some() { plan.tool = stool.clone(); plan.sized = true; plan.fresh = kp == 0; }
                if kp > 0 { plan.dip = None; plan.dip2 = None; }
                plan.passage = passage as u32;
                plan.load *= (len0 / hd.length.0.max(1e-3)).clamp(0.25, 1.0);
                if hd.swell > 0.0 { plan.swell = (0..n_knots).map(|_| (1.0 + rng.normal() * hd.swell).clamp(0.35, 1.6)).collect(); }
                if let Some(r) = rect {
                    let (px, py) = (cx * f.scale, cy * f.scale);
                    ex = ex.max((px - r.0 as f32).max(r.2 as f32 - px) / f.scale);
                    ey = ey.max((py - r.1 as f32).max(r.3 as f32 - py) / f.scale);
                }
                plans.push((cx, cy, rect, plan));
            }
        }
        if plans.is_empty() { return; }
        let mut storage = None;
        let clip_enabled = hd.clip && hd.cut_in.is_none();
        let clip = match &hd.fence {
            Some(fe) if clip_enabled => Some(Clip::Fence { fence: fe, u: 0.0, limit: hd.limit.as_deref() }),
            _ => crate::sched::clip_mask(mask, hd.limit.as_deref(), clip_enabled, &mut storage).map(Clip::Mask),
        };
        let before = self.wet.current;
        self.film_pass = hd.film.map(|c| (c, before.wrapping_add(1).max(1)));
        let slice = self.hand_slice_secs();
        let film0 = (hd.fills() && slice.is_some()).then(|| self.film.clone());
        self.run_plans(plans, (ex, ey), gap, &hd.tool, hd, hd.ramps, clip, seed, &mut rng, piles, slice);
        if hd.fills() { self.fill_gaps(mask, hd, before, film0.as_deref(), clip, seed); }
        if let Some(edge) = &hd.cut_in { self.cut_in_edges(mask, edge, hd, seed ^ 0xED6E, &mut rng, piles); }
        self.film_pass = None;
    }

    fn fill_gaps(&mut self, mask: &Mask, hd: &Handling, before: u32, film0: Option<&[f32]>, clip: Option<Clip<'_>>, seed: u64) {
        let (f, w) = (self.f, hd.tool.width.max(0.3));
        let cell = (0.5 * w).max(1.5 / f.scale);
        let (cw, ch) = ((f.width() / cell).ceil() as usize, (f.height() / cell).ceil() as usize);
        let (mut acc, thr) = (vec![(0u32, 0.0f32, 0.0f32); cw * ch], hd.threshold.max(0.5));
        for y in 0..f.h {
            let uy = f.uy(y);
            let ky = ((uy / cell) as usize).min(ch - 1) * cw;
            for x in 0..f.w {
                let i = y * f.w + x;
                let laid = film0.map_or(self.wet.vol[i], |f0| self.wet.vol[i] + (self.film[i] - f0[i]));
                if self.wet.stroke[i] > before && laid >= FILL_BARE { continue; }
                let ux = f.ux(x);
                if mask_at(mask, ux, uy) < thr { continue; }
                let e = &mut acc[ky + ((ux / cell) as usize).min(cw - 1)];
                e.0 += 1; e.1 += ux; e.2 += uy;
            }
        }
        let px_area = 1.0 / (f.scale * f.scale);
        let least = (0.005 * w * w).max(1.5 * px_area);
        let drift = crate::noise::Fbm::new((seed as u32) ^ 0xD21F, 3, hd.drift.1);
        let len = (0.5 * hd.length.0).clamp(w, 2.0 * w);
        let (bx0, by0, bx1, by1) = mask_cells(mask, thr, cell, cw, ch);
        let first = if bx1 >= bx0 && by1 >= by0 { self.next_stroke_ids(((bx1 + 1 - bx0) * (by1 + 1 - by0)) as u32) } else { 0 };
        let kmax = if hd.scale_at.is_none() { 1.0 } else {
            (by0..=by1).flat_map(|ky| (bx0..=bx1).map(move |kx| scale_of(hd, f, (kx as f32 + 0.5) * cell, (ky as f32 + 0.5) * cell))).fold(SCALE_RANGE.0, f32::max)
        };
        let reach = {
            const X: f32 = 1.0e4;
            let (rtool, rlen) = (sized(&hd.tool, kmax), len * kmax);
            footprint(&rtool, &[(X - 0.5 * rlen, X), (X + 0.5 * rlen, X)], hd.shake, 1.0, 1 << 16, 1 << 16)
                .map_or(rlen, |r| (X - r.0 as f32).max(r.2 as f32 - X).max(X - r.1 as f32).max(r.3 as f32 - X)) + 0.15 * rlen
        };
        let mut plans = Vec::new();
        for (key, &(n, sx, sy)) in acc.iter().enumerate() {
            if n == 0 || (n as f32) * px_area < least { continue; }
            let (kx, ky) = (key % cw, key / cw);
            if kx < bx0 || kx > bx1 || ky < by0 || ky > by1 { continue; }
            let mut rng = Rng::new(seed ^ 0xF111_0F11 ^ (key as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let (c, bend) = ((sx / n as f32, sy / n as f32), rng.normal() * hd.angle_jitter);
            let k = scale_of(hd, f, c.0, c.1).min(kmax);
            let dtool = hd.scale_at.as_ref().map(|_| sized(&hd.tool, k));
            let pts = hand_trace(hd, &drift, c.0, c.1, len * k, bend, &mut rng);
            let (rect, mut plan) = finish_plan(self, hd, dtool.as_ref().unwrap_or(&hd.tool), c, pts, &mut rng);
            plan.load *= (len / hd.length.0.max(1e-3)).clamp(0.25, 1.0);
            plan.fresh = true; plan.tool = dtool; plan.passage = 0x8000_0000 | key as u32;
            plan.id = Some(first.wrapping_add(((ky - by0) * (bx1 + 1 - bx0) + kx - bx0) as u32));
            plans.push((c.0, c.1, rect, plan));
        }
        if !plans.is_empty() {
            self.run_plans(plans, (reach, reach), w * 2.0, &hd.tool, hd, hd.ramps, clip, seed ^ 0xF111, &mut Rng::new(seed ^ 0xF111), &mut Piles::default(), None);
        }
    }

    fn cut_in_edges(&mut self, mask: &Mask, tool: &Tool, hd: &Handling, seed: u64, rng: &mut Rng, piles: &mut Piles) {
        let (f, step) = (mask.f, (tool.width * 0.5).max(1.0 / mask.f.scale));
        let inside = |p: (f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < f.width() && p.1 < f.height() && mask.data[f.index(p.0, p.1)] >= 0.5;
        let lines = crate::edge::contours(mask, step);
        let kmax = if hd.scale_at.is_none() { 1.0 } else { lines.iter().flatten().map(|&((x, y), _)| scale_of(hd, f, x, y)).fold(SCALE_RANGE.0, f32::max) };
        let reach = (hd.tool.width * kmax * 0.5 + tool.width * 0.5).max(tool.width * 0.5);
        let (mut plans, mut ex, mut ey, mut ring) = (Vec::new(), 0.0f32, 0.0f32, 0usize);
        loop {
            let inset = tool.width * (0.45 + 0.8 * ring as f32);
            if inset > reach { break; }
            for line in &lines {
                let mut runs: Vec<Vec<(f32, f32)>> = vec![vec![]];
                for &((x, y), (nx, ny)) in line {
                    let q = (x + nx * inset, y + ny * inset);
                    if inside(q) { runs.last_mut().unwrap().push(q); } else if !runs.last().unwrap().is_empty() { runs.push(vec![]); }
                }
                for run in runs.into_iter().filter(|r| r.len() >= 2) {
                    let mut k = 0;
                    while k + 1 < run.len() {
                        let (len, mut acc, mut j) = (rng.range(6.0, 16.0) * tool.width.max(1.0), 0.0, k);
                        while j + 1 < run.len() && acc < len {
                            acc += ((run[j + 1].0 - run[j].0).powi(2) + (run[j + 1].1 - run[j].1).powi(2)).sqrt();
                            j += 1;
                        }
                        let pts = run[k..=j].to_vec();
                        let c = pts[pts.len() / 2];
                        let (rect, plan) = finish_plan(self, hd, tool, c, pts, rng);
                        if let Some(r) = rect {
                            let (px, py) = (c.0 * f.scale, c.1 * f.scale);
                            ex = ex.max((px - r.0 as f32).max(r.2 as f32 - px) / f.scale);
                            ey = ey.max((py - r.1 as f32).max(r.3 as f32 - py) / f.scale);
                        }
                        plans.push((c.0, c.1, rect, plan));
                        if j + 1 >= run.len() { break; }
                        k = (k + (j - k) * 2 / 3).max(k + 1);
                    }
                }
            }
            ring += 1;
        }
        if !plans.is_empty() {
            self.run_plans(plans, (ex, ey), tool.width * 4.0, tool, hd, (0.03, 0.08), hd.limit.as_deref().map(Clip::Mask), seed, rng, piles, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_plans(&mut self, plans: Vec<(f32, f32, Option<Rect>, Plan)>, (ex, ey): (f32, f32), gap: f32, tool: &Tool, hd: &Handling, ramps: (f32, f32), clip: Option<Clip<'_>>, seed: u64, rng: &mut Rng, piles: &mut Piles, slice: Option<f64>) {
        let (f, margin) = (self.f, 2.0 / self.f.scale);
        let (ex, ey) = if crate::engine7::active(self.engine) {
            crate::engine7::Footprint::tile_reach(plans.iter().filter_map(|(cx, cy, r, _)| r.map(|r| ((*cx, *cy), r))), f.scale)
        } else { (ex, ey) };
        let (mut tile_x, mut tile_y) = ((2.0 * ex + margin).max(gap * 2.0), (2.0 * ey + margin).max(gap * 2.0));
        let (mut tw, mut th) = ((f.width() / tile_x).ceil().max(1.0) as usize, (f.height() / tile_y).ceil().max(1.0) as usize);
        let small_tiles = self.work_tile_mode();
        let mut quarter_tiles = false;
        if matches!(small_tiles.as_deref(), Some("1" | "quarter")) && plans.iter().all(|(_, _, _, p)| p.id.is_none()) {
            let mut counts = vec![0usize; tw * th];
            for (cx, cy, rect, _) in &plans {
                if rect.is_some() { counts[((*cy / tile_y) as usize).min(th - 1) * tw + ((*cx / tile_x) as usize).min(tw - 1)] += 1; }
            }
            let scale = if small_tiles.as_deref() == Some("quarter") { crate::sched::quarter_work_tile_scale(&counts) } else { crate::sched::work_tile_scale(&counts) };
            if scale < 1.0 {
                quarter_tiles = small_tiles.as_deref() == Some("quarter");
                tile_x *= scale; tile_y *= scale;
                (tw, th) = ((f.width() / tile_x).ceil().max(1.0) as usize, (f.height() / tile_y).ceil().max(1.0) as usize);
            }
        }
        let (mut tiles, mut rects) = ((0..tw * th).map(|_| Vec::new()).collect::<Vec<_>>(), vec![None; tw * th]);
        for (cx, cy, rect, p) in plans {
            let t = ((cy / tile_y) as usize).min(th - 1) * tw + ((cx / tile_x) as usize).min(tw - 1);
            if let Some(r) = rect { rects[t] = crate::sched::union(rects[t], Some(r)); tiles[t].push(p); }
        }
        let (mpu, mut secs) = (self.mm_per_unit, Vec::with_capacity(tiles.len()));
        for t in &mut tiles {
            let (secs0, mut since, mut last) = (self.tally.secs, 0, None);
            for p in t.iter_mut() {
                let moved = last != Some(p.passage);
                last = Some(p.passage);
                if since % hd.dip_every != 0 && !moved && !p.sized { p.dip = None; p.dip2 = None; since += 1; } else { since = 1; }
                self.tally.stroke(p.tool.as_ref().unwrap_or(tool), &p.pts, mpu);
                if p.dip.is_some() {
                    if hd.blender { self.tally.wipe(); }
                    else if p.fresh && !p.sized { self.tally.reload((1 + p.dip2.is_some() as u8 + p.pickup.is_some() as u8) as f64 / crate::tally::pace::DABS_PER_RELOAD); }
                    else {
                        piles.trip(&mut self.tally, p.want);
                        if let Some((_, _, want2)) = p.dip2.as_ref() { piles.trip(&mut self.tally, *want2); }
                        if let Some(c) = p.pickup { piles.trip(&mut self.tally, c); }
                    }
                }
            }
            secs.push(self.tally.secs - secs0);
        }
        let order = tile_order(hd.order.unwrap_or_default(), (tw, th), (tile_x, tile_y), rng);
        let ids = tiles.iter().map(|t| t.iter().filter(|p| p.id.is_none()).count() as u32).collect();
        let order = if hd.order.is_some() { TileOrder::Asked(order) } else if quarter_tiles { TileOrder::Quarter(order) } else { TileOrder::Default(order) };
        let slice = self.covering_slice_secs(slice, tiles.iter().flatten().flat_map(|p| p.dip.clone().into_iter().chain(p.dip2.clone().map(|(paint, _, _)| paint))), &secs);
        let pass = crate::sched::Pass { grid: (tw, th), order, rects, secs, ids, slice };
        if hd.blender && self.blend_feather { self.receptive = Some(self.receptive(tool)); }
        let engine = self.engine;
        self.paint_pass(pass, hd.dip_with.is_some(), |surf, ti, first_id| {
            let surf = if hd.blender { crate::bristle::Surf { skim: 0.0, ..surf } } else { surf };
            let mut held = Held::new(tool.clone(), seed ^ 0x5EED ^ (ti as u64).wrapping_mul(0x9E37_79B9)).with_engine(engine);
            let (mut scratch, mut b, mut k) = (Vec::new(), None, 0u32);
            for p in &tiles[ti] {
                let id = p.id.unwrap_or_else(|| { k += 1; first_id.wrapping_add(k - 1) });
                if p.fresh {
                    held = Held::new(p.tool.clone().unwrap_or_else(|| tool.clone()), seed ^ 0xF4E5 ^ (p.pts[0].0.to_bits() as u64) << 20 ^ p.pts[0].1.to_bits() as u64).with_engine(engine);
                }
                if let Some(paint) = p.dip.clone() {
                    if hd.blender { held.wipe(0.9); }
                    else {
                        held.wipe(hd.wipe);
                        let paint = hd.dip_with.as_ref().map_or(paint, |dip| dip(&held, &p.sources, p.dip_seed));
                        if hd.part == crate::bristle::Part::ALL { held.load(paint, p.load); }
                        else { held.load_part(paint, p.load, &crate::bristle::Part { seed: (p.pts[0].0.to_bits() as u64) << 21 ^ p.pts[0].1.to_bits() as u64 ^ 0x57EA, ..hd.part }); }
                        if let (Some((paint2, load2, _)), Some(s2)) = (p.dip2.clone(), hd.second.as_ref()) {
                            let src = hd.piles_at.as_ref().map_or(1, |ps| ps.len() + 1);
                            let paint2 = hd.dip_with.as_ref().map_or(paint2, |dip| dip(&held, &[(src, 1.0)], p.dip2_seed));
                            held.load_part(paint2, load2, &crate::bristle::Part { seed: (p.pts[0].1.to_bits() as u64) << 19 ^ p.pts[0].0.to_bits() as u64 ^ 0x5EC0, ..s2.part });
                        }
                    }
                }
                let g = Gesture::new(p.pts.clone()).pressure(p.pressure, p.pressure * p.fade).orient(hd.orient).ramps(ramps.0, ramps.1).shake(hd.shake).swell(p.swell.clone());
                let clip = match clip {
                    Some(Clip::Fence { fence, limit, .. }) => Some(Clip::Fence { fence, u: crate::fence::Fence::stroke_draw(p.pts[0], seed), limit }),
                    c => c,
                };
                if crate::engine7::stats() { crate::engine7::trace_stroke(&surf, &held, &g, id); }
                // SAFETY: every pixel this drag touches lies inside its tile's rect; run_ordered serializes overlaps.
                b = crate::sched::union(b, unsafe { crate::bristle::drag_on(surf, &mut held, &g, clip, id, &mut scratch) });
            }
            b
        });
        self.receptive = None;
    }

    fn receptive(&self, tool: &Tool) -> Vec<f32> {
        let ((w, h), px) = ((self.f.w, self.f.h), &self.wet.clock.px);
        let n = w * h;
        let open: Vec<f32> = (0..n).map(|i| {
            (if px.len() == n { crate::drying::fluid(px[i].cure) } else { 1.0 }) * crate::smoothstep(0.0, OPEN_COATS, self.wet.vol[i])
        }).collect();
        let q = FEATHER_OF_TRAIL * tool.length * self.f.scale;
        let r = ((0.5 * ((1.0 + 6.0 * q * q).sqrt() - 1.0)).round() as usize).max(1);
        let (mut tmp, mut near) = (Vec::new(), Vec::new());
        crate::surface::box_blur_into(&open, w, h, r, &mut tmp);
        crate::surface::box_blur_into(&tmp, w, h, r, &mut near);
        for (b, &o) in near.iter_mut().zip(&open) { *b = (2.0 * *b).min(1.0).max(o); }
        near
    }
}

fn finish_plan(cv: &Canvas, hd: &Handling, tool: &Tool, c: (f32, f32), pts: Vec<(f32, f32)>, rng: &mut Rng) -> (Option<Rect>, Plan) {
    let f = cv.f;
    let rect = if crate::engine7::active(cv.engine) {
        crate::engine7::Footprint::planned(tool, &pts, hd.shake, hd.orient, f.scale, f.full_w, f.full_h)
    } else {
        footprint(tool, &pts, hd.shake, f.scale, f.full_w, f.full_h)
    };
    let (pressure, fade) = (rng.range(hd.pressure.0, hd.pressure.1), rng.range(0.75, 1.05));
    let load_k = hd.load_at.as_ref().map_or(1.0, |f| f(c.0, c.1).max(0.0));
    if let Some((pal, pile0, medium0)) = &hd.pile {
        let mut sources = vec![(hd.piles_at.as_ref().map_or(0, Vec::len), 1.0)];
        let graded = hd.piles_at.as_ref().and_then(|ps| {
            let w: Vec<f32> = ps.iter().map(|p| { let v = (p.3)(c.0, c.1); if v.is_finite() { v.max(0.0) } else { 0.0 } }).collect();
            let tot: f32 = w.iter().sum();
            if tot <= 1e-6 || !tot.is_finite() { return None; }
            sources = w.iter().enumerate().filter(|(_, w)| **w > 0.0).map(|(i, w)| (i, w / tot)).collect();
            let mut order: Vec<usize> = (0..ps.len()).filter(|&k| w[k] > 0.0).collect();
            order.sort_by(|&a, &b| w[b].total_cmp(&w[a]).then(a.cmp(&b)));
            let (main, next) = (ps[order[0]].0.color, order.get(1).filter(|&&k| w[k] / tot >= 0.2).map(|&k| ps[k].0.color));
            let (mut parts, mut med, mut thinner, mut solv, mut oilr) = (Vec::<(usize, f32)>::new(), 0.0, 0.0, 0.0, 0.0);
            for (k, (m, md, th, _)) in ps.iter().enumerate() {
                let wk = w[k] / tot;
                if wk <= 0.0 { continue; }
                let ms = m.parts.iter().map(|p| p.1).sum::<f32>().max(1e-9);
                for &(i, f) in &m.parts {
                    if let Some(p) = parts.iter_mut().find(|p| p.0 == i) { p.1 += wk * f / ms; } else { parts.push((i, wk * f / ms)); }
                }
                med += wk * md; thinner += wk * th; solv += wk * m.solvent; oilr += wk * m.oil_rate;
            }
            let mut mix = pal.pile(parts);
            mix.solvent = solv; mix.oil_rate = oilr;
            Some((mix, med, thinner, main, next))
        });
        let (pile, medium, thinner) = match &graded { Some((m, md, t, _, _)) => (m, *md, *t), None => (pile0, *medium0, hd.thinner) };
        let (want, pickup) = match &graded { Some((_, _, _, main, next)) => (*main, *next), None => (pile.color, None) };
        let dip_seed = rng.next_u64();
        let mut prng = Rng::new(dip_seed);
        let paint = pal.remix(pile, hd.mix_jitter, &mut prng).laid(medium);
        let paint = if thinner > 0.0 { paint.with_thinner(thinner) } else { paint };
        let mut dip2_seed = 0;
        let dip2 = hd.second.as_ref().map(|s2| {
            dip2_seed = prng.next_u64() ^ 0x2D1F;
            (s2.palette.remix(&s2.pile, hd.mix_jitter, &mut Rng::new(dip2_seed)).laid(s2.medium).with_thinner(s2.thinner), s2.load * load_k, s2.pile.color)
        });
        return (rect, Plan { sources, dip_seed, dip2_seed, pts, pressure, fade, dip: Some(paint), load: hd.load * load_k, swell: Vec::new(), passage: 0, fresh: false, id: None, want, dip2, tool: None, sized: false, pickup });
    }
    let target = (hd.color)(c.0, c.1);
    let lab = to_oklab(target);
    let col = from_oklab([lab[0] + rng.normal() * hd.jitter.0, lab[1] + rng.normal() * hd.jitter.1, lab[2] + rng.normal() * hd.jitter.1]);
    (rect, Plan { sources: Vec::new(), dip_seed: 0, dip2_seed: 0, pts, pressure, fade, dip: Some(Paint::new(col, hd.hiding, hd.stiff)), load: hd.load * load_k, swell: Vec::new(), passage: 0, fresh: false, id: None, want: target, dip2: None, tool: None, sized: false, pickup: None })
}

fn resample_unit(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut dense = vec![pts[0]];
    for w in pts.windows(2) {
        let n = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt().ceil().max(1.0) as usize;
        for k in 1..=n { let t = k as f32 / n as f32; dense.push((w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t)); }
    }
    dense
}

fn nearest_idx(pts: &[(f32, f32)], c: (f32, f32)) -> usize {
    (0..pts.len()).min_by(|&a, &b| ((pts[a].0 - c.0).powi(2) + (pts[a].1 - c.1).powi(2)).total_cmp(&((pts[b].0 - c.0).powi(2) + (pts[b].1 - c.1).powi(2)))).unwrap()
}

fn trim_inside(mask: &Mask, pts: &[(f32, f32)], c: (f32, f32), width: f32) -> Vec<(f32, f32)> {
    let (f, dense, clear) = (mask.f, resample_unit(pts), width * 0.45);
    let at = |p: (f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < f.width() && p.1 < f.height() && mask.data[f.index(p.0, p.1)] >= 0.5;
    let inside_at = |i: usize| {
        let (a, b) = (dense[i.saturating_sub(1)], dense[(i + 1).min(dense.len() - 1)]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let n = (dx * dx + dy * dy).sqrt().max(1e-6);
        let ((nx, ny), p) = ((-dy / n * clear, dx / n * clear), dense[i]);
        at(p) && at((p.0 + nx, p.1 + ny)) && at((p.0 - nx, p.1 - ny))
    };
    let ci = nearest_idx(&dense, c);
    if !inside_at(ci) { return Vec::new(); }
    let (mut a, mut b) = (ci, ci);
    while a > 0 && inside_at(a - 1) { a -= 1; }
    while b + 1 < dense.len() && inside_at(b + 1) { b += 1; }
    let back = (width * 0.5).round() as usize;
    if a > 0 { a = (a + back).min(ci); }
    if b + 1 < dense.len() { b = b.saturating_sub(back).max(ci); }
    if b <= a { return vec![dense[ci], dense[(ci + 1).min(dense.len() - 1)]]; }
    dense[a..=b].iter().step_by(4).copied().chain(std::iter::once(dense[b])).collect()
}

fn hug_edge(hd: &Handling, mask: &Mask, c: (f32, f32), w: f32) -> Option<(f32, f32)> {
    let f = mask.f;
    let (sa, ca) = (hd.angle)(c.0.clamp(0.0, f.width()), c.1.clamp(0.0, f.height())).sin_cos();
    let (nx, ny) = (-sa, ca);
    let at = |p: (f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < f.width() && p.1 < f.height() && mask_at(mask, p.0, p.1) >= hd.threshold;
    let k = [0.15f32, -0.15, 0.3, -0.3, 0.5, -0.5].into_iter().find(|k| at((c.0 + nx * k * w, c.1 + ny * k * w)))?;
    let deeper = if hd.clip { k } else { k + k.signum() * 0.25 };
    let p = (c.0 + nx * deeper * w, c.1 + ny * deeper * w);
    Some(if at(p) { p } else { (c.0 + nx * k * w, c.1 + ny * k * w) })
}

fn carry_in(mask: &Mask, pts: &[(f32, f32)], c: (f32, f32), width: f32, threshold: f32) -> Vec<(f32, f32)> {
    let (f, dense) = (mask.f, resample_unit(pts));
    let at = |p: (f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < f.width() && p.1 < f.height() && mask_at(mask, p.0, p.1) >= threshold;
    let (ci, over) = (nearest_idx(&dense, c), (0.25 * width).ceil() as usize);
    let grow = |step: isize| -> usize {
        let (mut i, mut out) = (ci as isize, 0usize);
        while i + step >= 0 && ((i + step) as usize) < dense.len() {
            if at(dense[(i + step) as usize]) { out = 0; } else { out += 1; if out > over { break; } }
            i += step;
        }
        i as usize
    };
    let (a, b) = (grow(-1), grow(1));
    if b <= a { return Vec::new(); }
    let (p0, p1) = (dense[ci.saturating_sub(2)], dense[(ci + 2).min(dense.len() - 1)]);
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let m = |x: f32, y: f32| mask.sample(x.clamp(0.0, f.width() - 1e-3), y.clamp(0.0, f.height() - 1e-3));
    let h = 1.5 / f.scale.min(1.0);
    let (gx, gy) = (m(c.0 + h, c.1) - m(c.0 - h, c.1), m(c.0, c.1 + h) - m(c.0, c.1 - h));
    let (dn, gn) = ((dx * dx + dy * dy).sqrt(), (gx * gx + gy * gy).sqrt());
    if dn <= 1e-6 || gn <= 1e-6 || ((dx * gx + dy * gy) / (dn * gn)).abs() < 0.5 { return Vec::new(); }
    let mut run: Vec<(f32, f32)> = dense[a..=b].iter().step_by(4).copied().chain(std::iter::once(dense[b])).collect();
    if at(dense[a]) && !at(dense[b]) { run.reverse(); }
    run
}

fn mask_cells(mask: &Mask, thr: f32, cell: f32, cw: usize, ch: usize) -> (usize, usize, usize, usize) {
    use rayon::prelude::*;
    let mf = mask.f;
    let rows: Vec<Option<(usize, usize)>> = mask.data.par_chunks(mf.w).map(|row| Some((row.iter().position(|&v| v >= thr)?, row.iter().rposition(|&v| v >= thr)?))).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (y, r) in rows.iter().enumerate() {
        if let Some(&(a, b)) = r.as_ref() { x0 = x0.min(a); x1 = x1.max(b); y0 = y0.min(y); y1 = y1.max(y); }
    }
    if x0 == usize::MAX { return (1, 1, 0, 0); }
    let c = |px: usize, n: usize| (((px as f32 + 0.5) / mf.scale / cell) as usize).min(n - 1);
    (c(x0, cw), c(y0, ch), c(x1, cw), c(y1, ch))
}

fn sized(t: &Tool, k: f32) -> Tool { Tool { width: t.width * k, length: t.length * k, run: t.run * k, ..t.clone() } }

fn scale_of(hd: &Handling, f: Frame, x: f32, y: f32) -> f32 {
    hd.scale_at.as_ref().map_or(1.0, |sf| {
        let k = sf(x.clamp(0.0, f.width()), y.clamp(0.0, f.height()));
        if k.is_nan() { 1.0 } else { k.clamp(SCALE_RANGE.0, SCALE_RANGE.1) }
    })
}

fn mask_at(mask: &Mask, x: f32, y: f32) -> f32 { mask.data[mask.f.index(x, y)] }

fn place(hd: &Handling, f: Frame, gap: f32, mean_len: f32, wk: f32, seed: u64, rng: &mut Rng) -> Vec<(f32, f32, usize)> {
    let w = hd.tool.width.max(0.3) * wk;
    let len = mean_len.max(w);
    let (along, across, m) = (gap * (len / w).sqrt(), gap * (w / len).sqrt(), 0.5 * len + 0.5 * w);
    let ((x0, y0), (x1, y1), side) = ((-m, -m), (f.width() + m, f.height() + m), (1.6 * len).max(6.0 * gap));
    let (nx, ny) = (((x1 - x0) / side).ceil().max(1.0) as usize, ((y1 - y0) / side).ceil().max(1.0) as usize);
    let dens = crate::noise::Fbm::new((seed as u32) ^ 0xC1C1, 2, side * 1.3);
    let mut rank: Vec<usize> = (0..nx * ny).collect();
    for i in (1..rank.len()).rev() { let j = (rng.next_u64() % (i as u64 + 1)) as usize; rank.swap(i, j); }
    let (order, half, mut out) = (hd.order.unwrap_or_default(), side * std::f32::consts::FRAC_1_SQRT_2, Vec::new());
    for pj in 0..ny {
        for pi in 0..nx {
            let (sx, sy) = (x0 + pi as f32 * side, y0 + pj as f32 * side);
            let (pcx, pcy) = (sx + 0.5 * side, sy + 0.5 * side);
            let (sa, ca) = (hd.angle)(pcx.clamp(0.0, f.width()), pcy.clamp(0.0, f.height())).sin_cos();
            let (ou, ov) = (rng.f() * along, rng.f() * across);
            let (nu, nv) = ((half / along).ceil() as i32 + 1, (half / across).ceil() as i32 + 1);
            let dir = if rng.chance(0.5) { 1.0 } else { -1.0 };
            for j in -nv..nv {
                for i in -nu..nu {
                    let (u, v) = ((i as f32 + 0.5) * along + ou, (j as f32 + 0.5) * across + ov);
                    let (qx, qy) = (pcx + u * ca - v * sa, pcy + u * sa + v * ca);
                    if (qx - pcx).abs() > 0.5 * side + along + across || (qy - pcy).abs() > 0.5 * side + along + across { continue; }
                    let d = if hd.clump > 0.0 { 1.0 + hd.clump * 2.0 * dens.get(qx, qy).max(0.0) } else { 1.0 };
                    for _ in 0..(d.floor() as usize + usize::from(rng.chance(d.fract()))) {
                        let (u, v) = ((i as f32 + 0.5 + 0.7 * (rng.f() - 0.5)) * along + ou, (j as f32 + 0.5 + 0.7 * (rng.f() - 0.5)) * across + ov);
                        let (x, y) = (pcx + u * ca - v * sa, pcy + u * sa + v * ca);
                        if x < sx || x >= sx + side || y < sy || y >= sy + side { continue; }
                        let key = match order {
                            Order::Passages => dir * v + rng.normal() * across * 0.7,
                            Order::Sweep(s) => x * s.cos() + y * s.sin() + rng.normal() * gap * 0.3,
                            Order::Scatter => rng.f(),
                        };
                        out.push((x, y, pj * nx + pi, rank[pj * nx + pi], key));
                    }
                }
            }
        }
    }
    match order {
        Order::Passages => out.sort_by(|a, b| a.3.cmp(&b.3).then(a.4.total_cmp(&b.4))),
        _ => out.sort_by(|a, b| a.4.total_cmp(&b.4)),
    }
    out.into_iter().map(|(x, y, p, _, _)| (x, y, p)).collect()
}

fn stroke_length(hd: &Handling, rng: &mut Rng) -> f32 {
    let (a, b) = hd.length;
    if hd.tail > 0.0 && rng.chance(hd.tail) {
        if rng.chance(DAB_SHARE) { a * rng.range(0.2, 0.7) } else { b * rng.range(1.0, 1.7) }
    } else { rng.range(a, b) }
}

fn hand_trace(hd: &Handling, drift: &crate::noise::Fbm, cx: f32, cy: f32, len: f32, bend: f32, rng: &mut Rng) -> Vec<(f32, f32)> {
    let (fam, bow, s_curve, flip, reverse) = (if hd.cross != 0.0 && rng.chance(0.5) { -hd.cross } else { hd.cross }, hd.curve * rng.normal(), rng.chance(hd.wave), rng.chance(0.7), rng.chance(0.5));
    let len = len.max(0.1);
    let steps = (3 + (len / 30.0) as usize).min(9);
    let (h, dr) = (len / (2 * steps) as f32, hd.drift.0);
    let run = |bow: f32| {
        let (k0, k1) = if s_curve { (0.0, 48.0 * bow / (len * len)) } else { (8.0 * bow / len, 0.0) };
        let heading = |x: f32, y: f32, s: f32| (hd.angle)(x, y) + if dr != 0.0 { dr * drift.get(x, y) } else { 0.0 } + fam + bend + k0 * s + 0.5 * k1 * s * s;
        let (mut fwd, mut x, mut y) = (vec![(cx, cy)], cx, cy);
        for k in 0..steps { let (sa, ca) = heading(x, y, (k as f32 + 0.5) * h).sin_cos(); x += ca * h; y += sa * h; fwd.push((x, y)); }
        let (mut back, mut x, mut y) = (Vec::with_capacity(steps), cx, cy);
        for k in 0..steps { let (sa, ca) = heading(x, y, -(k as f32 + 0.5) * h).sin_cos(); x -= ca * h; y -= sa * h; back.push((x, y)); }
        back.reverse(); back.extend(fwd); back
    };
    let mut pts = run(bow);
    if bow != 0.0 && !s_curve && flip {
        let (a, m, b) = (pts[0], pts[pts.len() / 2], pts[pts.len() - 1]);
        if (m.0 - 0.5 * (a.0 + b.0)) * 0.45 + (m.1 - 0.5 * (a.1 + b.1)) * 0.9 > 0.0 { pts = run(-bow); }
    }
    if reverse { pts.reverse(); }
    pts
}

fn break_stroke(hd: &Handling, pts: Vec<(f32, f32)>, w: f32, rng: &mut Rng) -> Vec<Vec<(f32, f32)>> {
    let n = pts.len();
    if n < 5 || hd.broken <= 0.0 || !rng.chance(hd.broken) { return vec![pts]; }
    let cut = ((n as f32 * rng.range(0.3, 0.7)) as usize).clamp(2, n - 3);
    let (dx, dy) = (pts[cut + 1].0 - pts[cut].0, pts[cut + 1].1 - pts[cut].1);
    let d = (dx * dx + dy * dy).sqrt().max(1e-6);
    let ((tx, ty), off, shift, (st, ct), o) = ((dx / d, dy / d), rng.normal() * 0.3 * w, rng.range(-0.8, 0.6) * w, (rng.normal() * 0.06).sin_cos(), pts[cut]);
    let second = pts[cut..].iter().map(|&(x, y)| {
        let (rx, ry) = (x - o.0, y - o.1);
        (o.0 + rx * ct - ry * st - ty * off + tx * shift, o.1 + rx * st + ry * ct + tx * off + ty * shift)
    }).collect();
    vec![pts[..=cut].to_vec(), second]
}

fn entry(mask: &Mask, f: Frame, pts: &[(f32, f32)], c: (f32, f32), threshold: f32) -> Option<(f32, f32)> {
    let mut best: Option<((f32, f32), f32)> = None;
    let mut consider = |p: (f32, f32)| {
        if p.0 < 0.0 || p.1 < 0.0 || p.0 >= f.width() || p.1 >= f.height() || mask_at(mask, p.0, p.1) < threshold { return; }
        let d = (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2);
        if best.is_none_or(|(_, bd)| d < bd) { best = Some((p, d)); }
    };
    for (k, &p) in pts.iter().enumerate() {
        consider(p);
        if let Some(&q) = pts.get(k + 1) {
            for t in [0.25, 0.5, 0.75] { consider((p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)); }
        }
    }
    best.map(|(p, _)| p)
}

fn tile_order(order: Order, (tw, th): (usize, usize), (tile_x, tile_y): (f32, f32), rng: &mut Rng) -> Vec<usize> {
    match order {
        Order::Sweep(a) => {
            let ((sa, ca), bw) = (a.sin_cos(), tile_x.min(tile_y));
            let parity = |t: usize| (t % tw) % 2 + 2 * ((t / tw) % 2);
            let mut idx: Vec<usize> = (0..tw * th).collect();
            idx.sort_by_key(|&t| {
                let (x, y) = (((t % tw) as f32 + 0.5) * tile_x, ((t / tw) as f32 + 0.5) * tile_y);
                (((x * ca + y * sa) / bw).round() as i64, parity(t), t)
            });
            idx
        }
        _ => crate::sched::checkerboard_order(tw, th, rng),
    }
}

#[cfg(test)]
mod wet_edges {
    use super::Handling;
    use crate::bristle::{Gesture, Held, Tool};
    use crate::canvas::Canvas;
    use crate::color::{hex, luminance};
    use crate::mask::Mask;
    use crate::style::Style;
    use crate::wet::Paint;

    fn canvas(feather: bool, skim: bool) -> Canvas { Canvas::new(500, 1.0, hex("#e8e0d0")).with_engine(crate::engine7::ENGINE).with_blend_feather(feather).with_brush_skim(skim) }
    fn rect(c: &Canvas, x0: f32, y0: f32, x1: f32, y1: f32) -> Mask { Mask::from_fn(c.f, move |x, y| if (x0..x1).contains(&x) && (y0..y1).contains(&y) { 1.0 } else { 0.0 }) }
    fn fill(c: &mut Canvas, m: &Mask, color: &str, seed: u64) {
        let rgb = hex(color);
        c.work(m, &Handling::new(Tool::filbert(16.0)).color(move |_, _| rgb).paint(0.9, 0.9).load(0.8).coverage(3.0).angle(|_, _| 1.57).clip(true), seed);
    }
    fn lum(c: &Canvas, x0: f32, x1: f32) -> f32 {
        let (seen, w, s) = (c.seen(), c.f.w, c.f.scale);
        let px = |u: f32| (u * s) as usize;
        let l: Vec<f32> = (px(350.0)..px(650.0)).flat_map(|y| (px(x0)..px(x1)).map(move |x| y * w + x)).map(|i| luminance(seen[i])).collect();
        l.iter().sum::<f32>() / l.len() as f32
    }

    #[test]
    fn a_blend_feathers_a_wet_edge_onto_dry_paint_and_stops() {
        let mut c = canvas(false, false);
        let (ground, band) = (rect(&c, 100.0, 100.0, 900.0, 900.0), rect(&c, 300.0, 300.0, 400.0, 700.0));
        fill(&mut c, &ground, "#1c2430", 1);
        c.dry();
        fill(&mut c, &band, "#f2ece0", 2);
        let run = |mut c: Canvas| {
            let (dried, reg) = (lum(&c, 450.0, 550.0), rect(&c, 250.0, 300.0, 550.0, 700.0));
            c.work(&reg, &Style::oil().blend().unwrap(), 3);
            (lum(&c, 400.0, 406.0), lum(&c, 450.0, 550.0), dried)
        };
        let (edge, far, dried) = run(c.clone().with_blend_feather(true));
        assert!(edge > dried + 0.05 && far < dried + 0.01);
        let (_, far, dried) = run(c);
        assert!(far > dried + 0.08);
    }

    #[test]
    fn a_thin_stroke_on_wet_paint_keeps_its_value_under_a_gentle_blend() {
        let run = |skim: bool| {
            let mut c = canvas(true, skim);
            let layer = rect(&c, 200.0, 200.0, 800.0, 800.0);
            fill(&mut c, &layer, "#ece2c8", 1);
            let mut held = Held::new(Tool { point: 0.8, ..Tool::round_sable(2.4) }, 5);
            let xs: Vec<f32> = (0..8).map(|i| 280.0 + 60.0 * i as f32).collect();
            for &x in &xs {
                held.wipe(1.0);
                held.load(Paint::body(hex("#141210")), 0.7);
                c.drag(&mut held, &Gesture::new(vec![(x, 260.0), (x, 740.0)]).pressure(0.6, 0.6), None);
            }
            let contrast = |c: &Canvas| xs.iter().map(|&x| lum(c, x + 22.0, x + 32.0) - lum(c, x - 1.5, x + 1.5)).sum::<f32>() / xs.len() as f32;
            let drawn = contrast(&c);
            c.work(&layer, &Style::oil().blend().unwrap().coverage(1.0).angle(|_, _| 0.0), 3);
            (drawn, contrast(&c))
        };
        let ((drawn, blended), (drawn_mixed, blended_mixed)) = (run(true), run(false));
        assert!(drawn > 2.5 * drawn_mixed && blended > 0.5 * drawn && blended > 2.5 * blended_mixed);
    }

    #[test]
    fn a_blend_still_works_a_thin_wet_film_on_dry_paint() {
        let mut c = canvas(false, false);
        let ground = rect(&c, 100.0, 100.0, 900.0, 900.0);
        fill(&mut c, &ground, "#e4d8bc", 1);
        c.dry();
        let (film, st) = (rect(&c, 250.0, 250.0, 750.0, 750.0), Style::oil());
        c.work(&film, &st.scumble().color(|_, _| hex("#3a3040")).paint(0.6, 0.5).load(0.3).coverage(0.8), 2);
        let spread = |feather: bool| {
            let mut c = c.clone().with_blend_feather(feather);
            let sd = |c: &Canvas| {
                let (seen, w, s) = (c.seen(), c.f.w, c.f.scale);
                let px = |u: f32| (u * s) as usize;
                let l: Vec<f32> = (px(350.0)..px(650.0)).flat_map(|y| (px(350.0)..px(650.0)).map(move |x| y * w + x)).map(|i| luminance(seen[i])).collect();
                let m = l.iter().sum::<f32>() / l.len() as f32;
                (l.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / l.len() as f32).sqrt()
            };
            let before = sd(&c);
            c.work(&film, &st.blend().unwrap(), 3);
            (before, sd(&c))
        };
        let ((before, feathered), (_, plain)) = (spread(true), spread(false));
        assert!(feathered < 0.8 * before && feathered < 1.25 * plain);
    }
}
