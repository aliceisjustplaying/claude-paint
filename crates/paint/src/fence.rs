//! Found, soft, and lost edges for a pass boundary.

use crate::mask::Mask;
use crate::noise::Fbm;
use crate::smoothstep;
use rayon::prelude::*;

pub(crate) const LIFT: f32 = 0.7;

pub struct Fence {
    d: Vec<f32>,
    q: Vec<f32>,
    width: f32,
    px: f32,
    reach: f32,
}

fn shape(q: f32) -> (f32, f32, f32) {
    let q = q.clamp(0.0, 1.0);
    if q <= 0.5 {
        let t = q * 2.0;
        (0.02 * t, 0.12 + 0.13 * t, 0.06 + 0.74 * t)
    } else {
        let t = (q - 0.5) * 2.0;
        (0.02 + 0.08 * t, 0.25 + 0.15 * t, 0.8 + 1.4 * t)
    }
}

impl Fence {
    pub fn new(region: &Mask, quality: &Mask, width: f32, waver: f32, reach: f32, seed: u64) -> Fence {
        let f = region.f;
        assert!(quality.f.w == f.w && quality.f.h == f.h, "Fence: the quality field must be a whole-canvas mask");
        let dist = region.distance();
        let period = (4.0 * width).clamp(6.0, 40.0);
        let slow = Fbm::new((seed as u32) ^ 0xFE4C, 3, period);
        let fine = Fbm::new((seed as u32) ^ 0x0E0F, 2, (period * 0.2).max(1.5));
        let w = f.w;
        let d = dist.data.par_iter().enumerate().map(|(i, &dv)| {
            if dv.abs() > 6.0 * width + 12.0 { return dv; }
            let q = quality.data[i].clamp(0.0, 1.0);
            let (x, y) = (f.ux(i % w), f.uy(i / w));
            dv + waver * (0.3 + 0.1 * width) * (1.0 + 2.0 * q) * (0.8 * slow.get(x, y) + 0.35 * fine.get(x, y))
        }).collect();
        Fence { d, q: quality.data.clone(), width, px: 1.0 / f.scale, reach }
    }

    pub fn stroke_draw(first: (f32, f32), seed: u64) -> f32 {
        let mut h = seed ^ 0x0FE7_CE00 ^ ((first.0.to_bits() as u64) << 21) ^ first.1.to_bits() as u64;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^= h >> 33;
        (h >> 40) as f32 / (1u64 << 24) as f32
    }

    #[inline]
    pub(crate) fn at(&self, i: usize, u: f32) -> (f32, f32) {
        let d = self.d[i];
        if d > 0.0 { return (1.0, 0.0); }
        let (a, b, c) = shape(self.q[i]);
        let o = self.width * self.reach * (a + b * u);
        let f = smoothstep(-o - (self.px + self.width * c), -o, d);
        (f, LIFT * (1.0 - f))
    }

    pub fn shares(&self) -> (f32, f32, f32) {
        let band = self.width.max(2.0);
        let (mut n, mut fo, mut lo) = (0usize, 0usize, 0usize);
        for (&d, &q) in self.d.iter().zip(&self.q) {
            if d.abs() < band {
                n += 1;
                if q < 0.25 { fo += 1; } else if q >= 0.75 { lo += 1; }
            }
        }
        let n = n.max(1) as f32;
        (fo as f32 / n, (n - fo as f32 - lo as f32) / n, lo as f32 / n)
    }
}

pub fn stretches(region: &Mask, shares: (f32, f32, f32), period: f32, band: f32, seed: u64) -> Mask {
    let f = region.f;
    let total = (shares.0 + shares.1 + shares.2).max(1e-6);
    let (fo, so) = (shares.0 / total, shares.1 / total);
    let n = Fbm::new((seed as u32) ^ 0x57E7, 3, period.max(2.0));
    let dist = region.distance();
    let w = f.w;
    let mut vals: Vec<f32> = dist.data.iter().enumerate().step_by(7)
        .filter(|(_, d)| d.abs() < band)
        .map(|(i, _)| n.get(f.ux(i % w), f.uy(i / w))).collect();
    if vals.is_empty() { return Mask::from_fn(f, |_, _| 0.5); }
    vals.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f32| vals[((p * (vals.len() - 1) as f32).round() as usize).min(vals.len() - 1)];
    let (t1, t2) = (at(fo), at(fo + so));
    let tw = 0.04 * (vals[vals.len() - 1] - vals[0]).max(1e-3);
    Mask::from_fn(f, move |x, y| {
        let v = n.get(x, y);
        0.5 * smoothstep(t1 - tw, t1 + tw, v) + 0.5 * smoothstep(t2 - tw, t2 + tw, v)
    })
}
