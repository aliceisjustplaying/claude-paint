//! Raw unprimed canvas (bare cotton duck or linen cloth).

use crate::canvas::Canvas;
use crate::color::{Rgb, hex};
use crate::pigment::layer1;
use rayon::prelude::*;
use std::borrow::Cow;

const S_CLOTH: f32 = 6.0;
const BACKING: f32 = 0.35;
pub(crate) const WEAVE_AMP: f32 = 0.16;
pub const NAME_MAX: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct Fabric {
    pub name: Cow<'static, str>,
    pub color: Rgb,
    pub cap_um: f32,
    pub warp_bias: f32,
}

impl Fabric {
    pub fn cotton_duck() -> Fabric { Fabric { name: "cotton duck".into(), color: hex("#e3d9c4"), cap_um: 300.0, warp_bias: 1.3 } }
    pub fn linen() -> Fabric { Fabric { name: "linen".into(), color: hex("#a8966f"), cap_um: 220.0, warp_bias: 1.2 } }
    pub fn all() -> [Fabric; 2] { [Fabric::cotton_duck(), Fabric::linen()] }
    pub fn named(n: &str) -> Option<Fabric> {
        match n { "cotton duck" | "cotton" | "duck" => Some(Fabric::cotton_duck()), "linen" => Some(Fabric::linen()), _ => None }
    }
    pub fn names() -> &'static str { "\"cotton duck\" or \"linen\"" }
    pub fn is_valid(&self) -> bool {
        self.name.len() <= NAME_MAX
            && self.color.iter().all(|&c| c.is_finite() && c >= 0.0)
            && self.cap_um.is_finite() && self.cap_um > 0.0
            && self.warp_bias.is_finite() && self.warp_bias > 0.0
    }
}

#[derive(Clone)]
pub struct Soak {
    pub(crate) fabric: Fabric,
    pub(crate) t0: f64,
    pub(crate) seed: u64,
    pub(crate) kf: Rgb,
    pub(crate) weave: Vec<f32>,
}

#[inline]
fn cloth(k: f32, s: f32) -> f32 {
    let (r, t) = layer1(k.max(0.0), s.max(1e-4), 1.0);
    r + t * t * BACKING / (1.0 - r * BACKING).max(1e-6)
}

fn solve_k(target: f32) -> f32 {
    if target >= cloth(0.0, S_CLOTH) { return 0.0; }
    let (mut lo, mut hi) = (0.0f32, 60.0f32);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if cloth(mid, S_CLOTH) > target { lo = mid; } else { hi = mid; }
    }
    0.5 * (lo + hi)
}

impl Soak {
    pub(crate) fn new(fabric: Fabric, t0: f64, seed: u64, weave: Vec<f32>) -> Soak {
        let kf = std::array::from_fn(|c| solve_k(fabric.color[c]));
        Soak { fabric, t0, seed, kf, weave }
    }
    pub(crate) fn shade(&self, i: usize) -> Rgb {
        let sf = S_CLOTH * self.weave[i];
        std::array::from_fn(|c| cloth(self.kf[c], sf))
    }
    pub fn describe(&self, _i: usize) -> String { "raw".to_string() }
}

impl Canvas {
    pub fn raw_canvas(&mut self, fabric: Fabric, seed: u64) {
        assert!(self.f.is_whole(), "a raw canvas is painted whole, not as a crop render: the weave is measured over the whole cloth");
        assert!(self.engine >= 3, "a raw canvas is engine 3's");
        assert!(fabric.is_valid(), "an invalid fabric: {fabric:?}");
        assert!(self.ground_um == 0.0 && self.film.iter().chain(&self.wet.vol).all(|&v| v == 0.0), "a raw canvas is set up bare: no ground, no paint");
        let (w, h) = (self.f.w, self.f.h);
        let n = (w * h).max(1) as f64;
        let m = self.height.iter().map(|&z| z as f64).sum::<f64>() / n;
        let sd = (self.height.iter().map(|&z| (z as f64 - m).powi(2)).sum::<f64>() / n).sqrt().max(1e-6) as f32;
        let m = m as f32;
        let weave: Vec<f32> = self.height.par_iter().map(|&z| 1.0 + WEAVE_AMP * ((z - m) / (2.0 * sd)).clamp(-1.0, 1.0)).collect();
        self.soak = Some(Box::new(Soak::new(fabric, self.clock(), seed, weave)));
        self.soak_render((0, 0, w, h));
    }

    pub fn is_raw(&self) -> bool { self.soak.is_some() }
    pub fn fabric(&self) -> Option<Fabric> { self.soak.as_ref().map(|s| s.fabric.clone()) }

    pub fn soaked_at(&self, x: f32, y: f32) -> Option<String> {
        let s = self.soak.as_ref()?;
        let f = self.f;
        if !f.holds(x, y) { return None; }
        let i = ((y * f.scale).floor() as usize - f.y0) * f.w + ((x * f.scale).floor() as usize - f.x0);
        let mut d = s.describe(i);
        if self.film[i] > 1e-3 { d.push_str(", under a paint film"); }
        else if self.wet.vol[i] > 1e-3 { d.push_str(", under wet paint"); }
        Some(d)
    }

    pub(crate) fn soak_render(&mut self, b: (usize, usize, usize, usize)) {
        let Some(s) = self.soak.as_ref() else { return };
        let w = self.f.w;
        let (x0, y0, x1, y1) = (b.0, b.1, b.2.min(w), b.3.min(self.f.h));
        if x1 <= x0 || y1 <= y0 { return; }
        let film = &self.film;
        self.px[y0 * w..y1 * w].par_chunks_mut(w).enumerate().for_each(|(j, row)| {
            for x in x0..x1 {
                let i = (y0 + j) * w + x;
                if film[i] < 1e-3 { row[x] = s.shade(i); }
            }
        });
    }
}
