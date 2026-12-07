//! Stippling: covering an area with many small touches of a brush tip.

use crate::bristle::{Bounds, Held, Rect, Tool, Touch, touch_footprint, touch_on};
use crate::canvas::Canvas;
use crate::color::{Rgb, from_oklab, to_oklab};
use crate::mask::Mask;
use crate::palette::Palette;
use crate::rng::Rng;
use crate::wet::Paint;
use rayon::prelude::*;

type Field<'a, T> = Box<dyn Fn(f32, f32) -> T + Sync + 'a>;

pub struct Stipple<'a> {
    pub dip_with: Option<crate::handling::Dip<'a>>,
    pub tool: Tool,
    pub pressure: (f32, f32),
    pub coverage: Field<'a, f32>,
    pub color: Field<'a, Rgb>,
    pub hiding: f32,
    pub stiff: f32,
    pub jitter: (f32, f32),
    pub mix_jitter: f32,
    pub pile: Option<(&'a Palette, crate::palette::Mixture, f32)>,
    pub thinner: f32,
    pub dip_every: usize,
    pub load: f32,
    pub wipe: f32,
    pub drag: f32,
    pub drag_angle: Option<f32>,
    pub twist: f32,
    pub cluster: f32,
    pub clump: Option<f32>,
    pub feather: f32,
    pub clip: bool,
    pub limit: Option<std::sync::Arc<Mask>>,
}

impl<'a> Stipple<'a> {
    pub fn new(tool: Tool) -> Self {
        Stipple {
            dip_with: None, tool, pressure: (0.4, 0.75), coverage: Box::new(|_, _| 1.0), color: Box::new(|_, _| [0.5; 3]),
            hiding: 0.4, stiff: 0.3, jitter: (0.015, 0.004), mix_jitter: 0.05, pile: None, thinner: 0.0, dip_every: 24,
            load: 0.5, wipe: 0.5, drag: 0.0, drag_angle: None, twist: 0.3, cluster: 0.15, clump: None, feather: 0.6,
            clip: false, limit: None,
        }
    }
    pub fn pressure(mut self, a: f32, b: f32) -> Self { self.pressure = (a, b); self }
    pub fn coverage(mut self, f: impl Fn(f32, f32) -> f32 + Sync + 'a) -> Self { self.coverage = Box::new(f); self }
    pub fn color(mut self, f: impl Fn(f32, f32) -> Rgb + Sync + 'a) -> Self { self.color = Box::new(f); self }
    pub fn piled(mut self, palette: &'a Palette, pile: crate::palette::Mixture, medium: f32) -> Self { self.pile = Some((palette, pile, medium.clamp(-0.5, 1.0))); self }
    pub fn thinner(mut self, t: f32) -> Self { self.thinner = t; self }
    pub fn paint(mut self, hiding: f32, stiff: f32) -> Self { self.hiding = hiding; self.stiff = stiff; self }
    pub fn jitter(mut self, l: f32, hue: f32) -> Self { self.jitter = (l, hue); self }
    pub fn mix_jitter(mut self, sd: f32) -> Self { self.mix_jitter = sd; self }
    pub fn dips(mut self, every: usize, load: f32, wipe: f32) -> Self { self.dip_every = every.max(1); self.load = load; self.wipe = wipe; self }
    pub fn drag(mut self, len: f32, angle: Option<f32>) -> Self { self.drag = len; self.drag_angle = angle; self }
    pub fn twist(mut self, sd: f32) -> Self { self.twist = sd; self }
    pub fn cluster(mut self, amount: f32, size: Option<f32>) -> Self { self.cluster = amount; self.clump = size; self }
    pub fn feather(mut self, k: f32) -> Self { self.feather = k; self }
    pub fn clip(mut self, on: bool) -> Self { self.clip = on; self }
    pub fn limit(mut self, m: std::sync::Arc<Mask>) -> Self { self.limit = Some(m); self }

    fn mark_area(&self) -> f32 { let r = 0.4 * self.tool.width; std::f32::consts::PI * r * r }
    fn paint_for(&self, color: Rgb, rng: &mut Rng) -> Paint {
        let lab = to_oklab(color);
        Paint::new(from_oklab([lab[0] + rng.normal() * self.jitter.0, lab[1] + rng.normal() * self.jitter.1, lab[2] + rng.normal() * self.jitter.1]), self.hiding, self.stiff)
    }
}

struct Plan { dip_seed: u64, touch: Touch, dip: Option<Paint>, color_at: (f32, f32), rect: Rect, want: Rgb }

impl Canvas {
    pub fn stipple(&mut self, mask: &Mask, sp: &Stipple, seed: u64) { self.stipple_with(&mut crate::tally::Piles::default(), mask, sp, seed); }

    pub fn stipple_with(&mut self, piles: &mut crate::tally::Piles, mask: &Mask, sp: &Stipple, seed: u64) {
        sp.tool.assert_valid();
        self.assert_thinner_supported(sp.thinner > 0.0 && sp.pile.is_some(), "Canvas::stipple");
        self.check_mask(mask);
        let (f, t0) = (mask.f, std::time::Instant::now());
        let (mut bx0, mut by0, mut bx1, mut by1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for y in 0..f.h {
            let row = &mask.data[y * f.w..(y + 1) * f.w];
            if let (Some(a), Some(b)) = (row.iter().position(|&v| v > 0.0), row.iter().rposition(|&v| v > 0.0)) {
                bx0 = bx0.min(a); bx1 = bx1.max(b + 1); by0 = by0.min(y); by1 = by1.max(y + 1);
            }
        }
        if bx1 <= bx0 { return; }
        let inv = 1.0 / f.scale;
        let (ux0, uy0, ux1, uy1) = (bx0 as f32 * inv, by0 as f32 * inv, bx1 as f32 * inv, by1 as f32 * inv);
        let cov = |x: f32, y: f32| ((sp.coverage)(x, y) * mask.data[f.index(x, y)]).max(0.0);
        let peak = |step: usize| (by0..by1).into_par_iter().filter(|y| (y - by0) % step == 0).map(|y| {
            let row = &mask.data[y * f.w..(y + 1) * f.w];
            (bx0..bx1).step_by(step).filter(|&x| row[x] > 0.0).map(|x| cov((x as f32 + 0.5) * inv, (y as f32 + 0.5) * inv)).fold(0.0f32, f32::max)
        }).reduce(|| 0.0, f32::max);
        let step = ((sp.tool.width * 0.5).min(1.0) * f.scale).floor().max(1.0) as usize;
        let mut dmax = peak(step);
        if dmax <= 1e-4 && step > 1 { dmax = peak(1); }
        let dmax = dmax * 1.15;
        if dmax <= 1e-4 { return; }
        let g = (sp.mark_area() / dmax).sqrt().max(0.3 * inv);
        let cl = crate::noise::Fbm::new((seed as u32).wrapping_mul(2654435761) ^ 0x5717, 3, sp.clump.unwrap_or(sp.tool.width * 4.0).max(inv));
        let (cols, rows) = (((ux1 - ux0) / g).ceil() as usize + 1, ((uy1 - uy0) / g).ceil() as usize + 1);
        let pts: Vec<(f32, f32)> = (0..rows).into_par_iter().flat_map_iter(|j| {
            let mut rng = Rng::new(seed ^ (j as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x57_1BB1E);
            let (cov, cl) = (&cov, &cl);
            (0..cols).filter_map(move |i| {
                let (x, y, keep) = (ux0 + (i as f32 + rng.f()) * g, uy0 + (j as f32 + rng.f()) * g, rng.f());
                if x >= ux1 || y >= uy1 { return None; }
                let c = cov(x, y);
                if c <= 0.0 { return None; }
                let k = ((1.0 - sp.cluster) + sp.cluster * 2.0 * cl.get01(x, y).powf(1.5) * 1.6).max(0.0);
                (keep < c / dmax * k).then_some((x, y))
            })
        }).collect();
        if pts.is_empty() { return; }

        let big = Touch::at(f.width() * 0.5, f.height() * 0.5).pressure(sp.pressure.1.max(sp.pressure.0)).drag(sp.drag * 2.0, sp.drag * 2.0);
        let r = touch_footprint(&sp.tool, &big, f.scale, usize::MAX / 4, usize::MAX / 4).expect("touch footprint");
        let (cxp, cyp) = (big.at.0 * f.scale, big.at.1 * f.scale);
        let reach = ((cxp - r.0 as f32).max(r.2 as f32 - cxp).max(cyp - r.1 as f32).max(r.3 as f32 - cyp)) * inv;
        let tile = (2.0 * reach + 4.0 * inv).max(sp.tool.width * 12.0).max(16.0);
        let (tw, th) = ((f.width() / tile).ceil().max(1.0) as usize, (f.height() / tile).ceil().max(1.0) as usize);
        let mut tiles: Vec<Vec<(f32, f32)>> = vec![Vec::new(); tw * th];
        for &(x, y) in &pts { tiles[((y / tile) as usize).min(th - 1) * tw + ((x / tile) as usize).min(tw - 1)].push((x, y)); }
        let mut plans: Vec<Vec<Plan>> = tiles.par_iter().enumerate().map(|(ti, pts)| {
            let mut rng = Rng::new(seed ^ 0x7111E ^ (ti as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
            let cell = (g * (sp.dip_every as f32).sqrt()).max(sp.tool.width * 2.0);
            let (tx0, ty0) = ((ti % tw) as f32 * tile, (ti / tw) as f32 * tile);
            let mut keyed: Vec<(u64, (f32, f32))> = pts.iter().map(|&(x, y)| {
                let row = ((y - ty0) / cell).max(0.0) as u64;
                let col = ((x - tx0) / cell).max(0.0) as u64;
                let col = if row.is_multiple_of(2) { col } else { 1_000 - col.min(1_000) };
                ((row << 40) | (col << 24) | (rng.next_u64() & 0xFF_FFFF), (x, y))
            }).collect();
            keyed.sort_by_key(|k| k.0);
            let pts: Vec<(f32, f32)> = keyed.into_iter().map(|k| k.1).collect();
            pts.iter().enumerate().map(|(k, &(x, y))| {
                let cv = cov(x, y);
                let dip = (k % sp.dip_every == 0).then_some(Paint::km([0.0; 3], 0.0, 0.0));
                let color_at = if dip.is_some() {
                    let grp = &pts[k..(k + sp.dip_every).min(pts.len())];
                    let (sx, sy) = grp.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
                    (sx / grp.len() as f32, sy / grp.len() as f32)
                } else { (x, y) };
                let a = sp.drag_angle.map_or(rng.range(0.0, std::f32::consts::TAU), |a| a + rng.normal() * 0.2);
                let len = sp.drag * rng.range(0.4, 1.6);
                let touch = Touch {
                    at: (x, y), pressure: rng.range(sp.pressure.0, sp.pressure.1) * (1.0 - sp.feather * (1.0 - cv.min(1.0))),
                    drag: (a.cos() * len, a.sin() * len), twist: rng.normal() * sp.twist, angle: rng.range(0.0, std::f32::consts::TAU),
                };
                Plan { dip_seed: 0, touch, dip, color_at, rect: touch_footprint(&sp.tool, &touch, f.scale, f.w, f.h).unwrap_or((0, 0, 0, 0)), want: [0.0; 3] }
            }).collect()
        }).collect();
        let t_geom = t0.elapsed().as_secs_f32();
        let mut prng = Rng::new(seed ^ 0xD1B);
        for t in &mut plans {
            for p in t {
                if let Some(d) = p.dip.as_mut() {
                    if let Some((pal, pile, medium)) = &sp.pile {
                        p.want = pile.color;
                        p.dip_seed = prng.next_u64();
                        *d = pal.remix(pile, sp.mix_jitter, &mut Rng::new(p.dip_seed)).laid(*medium);
                        if sp.thinner > 0.0 { *d = d.clone().with_thinner(sp.thinner); }
                    } else {
                        p.want = (sp.color)(p.color_at.0, p.color_at.1);
                        *d = sp.paint_for(p.want, &mut Rng::new(prng.next_u64()));
                    }
                }
            }
        }
        let mut tile_secs = Vec::with_capacity(plans.len());
        for t in &plans {
            let secs0 = self.tally.secs;
            for p in t {
                self.tally.touch();
                if p.dip.is_some() { piles.trip(&mut self.tally, p.want); }
            }
            tile_secs.push(self.tally.secs - secs0);
        }
        let (n, t_plan) = (plans.iter().map(Vec::len).sum::<usize>(), t0.elapsed().as_secs_f32());
        let mut storage = None;
        let clip = crate::sched::clip_mask(mask, sp.limit.as_deref(), sp.clip, &mut storage);
        let rects: Vec<Option<Rect>> = plans.iter().map(|t| t.iter().filter(|p| p.rect.2 > p.rect.0).map(|p| p.rect).reduce(|a, r| (a.0.min(r.0), a.1.min(r.1), a.2.max(r.2), a.3.max(r.3)))).collect();
        let order = crate::sched::checkerboard_order(tw, th, &mut Rng::new(seed ^ 0xFA5E));
        let ids = plans.iter().map(|t| t.len() as u32).collect();
        let slice = self.covering_slice_secs(self.hand_slice_secs(), plans.iter().flatten().filter_map(|p| p.dip.clone()), &tile_secs);
        let pass = crate::sched::Pass { grid: (tw, th), order: crate::sched::TileOrder::Default(order), rects, secs: tile_secs, ids, slice };
        let engine = self.engine;
        self.paint_pass(pass, sp.dip_with.is_some(), |surf, ti, first_id| {
            let mut held = Held::new(sp.tool.clone(), seed ^ 0x5717 ^ (ti as u64).wrapping_mul(0x9E37_79B9)).with_engine(engine);
            let (mut scratch, mut b) = (Vec::new(), None::<Bounds>.flatten());
            for (k, p) in plans[ti].iter().enumerate() {
                if let Some(paint) = p.dip.clone() {
                    held.wipe(sp.wipe);
                    held.load(sp.dip_with.as_ref().map_or(paint, |dip| dip(&held, &[(0, 1.0)], p.dip_seed)), sp.load);
                }
                if p.rect.2 <= p.rect.0 { continue; }
                // SAFETY: every pixel a touch reaches lies inside its passage's rect; run_ordered serializes overlaps.
                b = crate::sched::union(b, unsafe { touch_on(surf, &mut held, &p.touch, clip.map(crate::bristle::Clip::Mask), first_id.wrapping_add(k as u32), &mut scratch) });
            }
            b
        });
        if std::env::var_os("PAINT_DEBUG").is_some() {
            eprintln!("stipple: {n} touches, reach {reach:.1}, tiles {tw}x{th} ({tile:.0} units), plan {t_geom:.2}s + paint {:.2}s, total {:.2}s", t_plan - t_geom, t0.elapsed().as_secs_f32());
        }
    }
}
