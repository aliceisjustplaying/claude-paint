//! Noise in canvas units: fBm, ridged/billowed octaves, domain warping, Worley, anisotropy, uneven placement.

use noise::{MultiFractal, NoiseFn, Perlin};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy)]
pub struct Fbm { f: &'static noise::Fbm<Perlin>, inv_period: f64 }

fn tables(seed: u32, octaves: usize, persistence: f64) -> &'static noise::Fbm<Perlin> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, usize, u64), &'static noise::Fbm<Perlin>>>> = OnceLock::new();
    let mut m = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry((seed, octaves, persistence.to_bits())).or_insert_with(|| {
        Box::leak(Box::new(noise::Fbm::<Perlin>::new(seed).set_octaves(octaves).set_persistence(persistence).set_lacunarity(2.0)))
    })
}

impl Fbm {
    pub fn new(seed: u32, octaves: usize, period: f32) -> Self { Fbm { f: tables(seed, octaves, 0.5), inv_period: 1.0 / period as f64 } }
    pub fn with_persistence(mut self, p: f64) -> Self { self.f = tables(noise::Seedable::seed(self.f), self.f.octaves, p); self }
    #[inline]
    pub fn get(&self, x: f32, y: f32) -> f32 { self.f.get([x as f64 * self.inv_period, y as f64 * self.inv_period]) as f32 }
    #[inline]
    pub fn get01(&self, x: f32, y: f32) -> f32 { (self.get(x, y) * 0.5 + 0.5).clamp(0.0, 1.0) }
}

fn octave_tables(seed: u32, octaves: usize) -> &'static [Perlin] {
    static CACHE: OnceLock<Mutex<HashMap<(u32, usize), &'static [Perlin]>>> = OnceLock::new();
    let mut m = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry((seed, octaves)).or_insert_with(|| {
        let v: Vec<Perlin> = (0..octaves).map(|i| Perlin::new(seed.wrapping_mul(7919).wrapping_add(i as u32 * 1013))).collect();
        Box::leak(v.into_boxed_slice())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold { Plain, Ridged, Billow }

#[derive(Clone, Copy)]
pub struct Octaves { src: &'static [Perlin], inv_period: f64, persistence: f32, fold: Fold }

impl Octaves {
    pub fn new(seed: u32, octaves: usize, period: f32, fold: Fold) -> Self {
        Octaves { src: octave_tables(seed, octaves.max(1)), inv_period: 1.0 / period as f64, persistence: 0.5, fold }
    }
    pub fn ridged(seed: u32, octaves: usize, period: f32) -> Self { Self::new(seed, octaves, period, Fold::Ridged) }
    pub fn billow(seed: u32, octaves: usize, period: f32) -> Self { Self::new(seed, octaves, period, Fold::Billow) }
    pub fn persistence(mut self, p: f32) -> Self { self.persistence = p; self }
    #[inline]
    fn fold(&self, n: f32) -> f32 {
        match self.fold { Fold::Plain => n, Fold::Ridged => { let r = 1.0 - n.abs().min(1.0); r * r } Fold::Billow => n.abs().min(1.0) }
    }
    #[inline]
    fn count(&self, footprint: f32) -> (usize, f32) {
        let n = self.src.len();
        if footprint <= 0.0 { return (n, 1.0); }
        let k = ((1.0 / self.inv_period as f32 / (2.0 * footprint)).max(1.0)).log2();
        let whole = (k.floor() as usize + 1).min(n);
        if whole < n { (whole + 1, k.fract()) } else { (n, 1.0) }
    }
    #[inline]
    pub fn get(&self, x: f32, y: f32) -> f32 { self.get_lod(x, y, 0.0) }
    fn sum_lod(&self, footprint: f32, mut sample: impl FnMut(&Perlin, f64) -> f64) -> f32 {
        let (n, last) = self.count(footprint);
        let (mut f, mut a, mut sum, mut norm) = (self.inv_period, 1.0f32, 0.0f32, 0.0f32);
        for (i, p) in self.src.iter().enumerate().take(n) {
            let w = if i + 1 == n { a * last } else { a };
            sum += w * self.fold(sample(p, f) as f32);
            norm += w;
            f *= 2.0;
            a *= self.persistence;
        }
        if norm > 0.0 { sum / norm } else { 0.0 }
    }
    pub fn get_lod(&self, x: f32, y: f32, footprint: f32) -> f32 {
        self.sum_lod(footprint, |p, f| p.get([x as f64 * f, y as f64 * f]))
    }
    pub fn get3(&self, p: [f32; 3], footprint: f32) -> f32 {
        self.sum_lod(footprint, |s, f| s.get([p[0] as f64 * f, p[1] as f64 * f, p[2] as f64 * f]))
    }
}

#[derive(Clone, Copy)]
pub struct Warp { wx: Fbm, wy: Fbm, pub amount: f32, twice: bool }

impl Warp {
    pub fn new(seed: u32, period: f32, amount: f32) -> Self {
        Warp { wx: Fbm::new(seed.wrapping_add(4001), 3, period), wy: Fbm::new(seed.wrapping_add(4002), 3, period), amount, twice: false }
    }
    pub fn twice(mut self) -> Self { self.twice = true; self }
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let (mut u, mut v) = (x, y);
        if self.twice {
            u = x + self.amount * 0.6 * self.wx.get(x + 5.2, y + 1.3);
            v = y + self.amount * 0.6 * self.wy.get(x - 8.3, y + 2.8);
        }
        (x + self.amount * self.wx.get(u, v), y + self.amount * self.wy.get(u + 3.7, v - 9.1))
    }
    #[inline]
    pub fn fbm(&self, n: &Fbm, x: f32, y: f32) -> f32 { let (u, v) = self.at(x, y); n.get(u, v) }
}

#[derive(Clone, Copy, Debug)]
pub struct Aniso { c: f32, s: f32, inv: f32 }

impl Aniso {
    pub fn new(angle: f32, stretch: f32) -> Self { let (s, c) = angle.sin_cos(); Aniso { c, s, inv: 1.0 / stretch.max(1e-3) } }
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> (f32, f32) { ((x * self.c + y * self.s) * self.inv, -x * self.s + y * self.c) }
    #[inline]
    pub fn fbm(&self, n: &Fbm, x: f32, y: f32) -> f32 { let (u, v) = self.at(x, y); n.get(u, v) }
}

#[inline]
fn hash3(a: i32, b: i32, c: i32, seed: u32) -> u32 {
    let mut h = seed.wrapping_mul(0x9E37_79B9) ^ (a as u32).wrapping_mul(0x85EB_CA6B) ^ (b as u32).wrapping_mul(0xC2B2_AE35) ^ (c as u32).wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}
#[inline]
fn unit_of(h: u32) -> f32 { (h >> 8) as f32 / (1u32 << 24) as f32 }

#[derive(Clone, Copy, Debug)]
pub struct Cell { pub f1: f32, pub f2: f32, pub id: u32, pub at: (f32, f32) }

impl Cell {
    pub fn edge(&self) -> f32 { self.f2 - self.f1 }
    pub fn rand(&self) -> f32 { unit_of(self.id) }
}

#[derive(Clone, Copy, Debug)]
pub struct Worley { seed: u32, period: f32, jitter: f32 }

impl Worley {
    pub fn new(seed: u32, period: f32) -> Self { Worley { seed, period, jitter: 1.0 } }
    pub fn jitter(mut self, j: f32) -> Self { self.jitter = j.clamp(0.0, 1.0); self }
    fn point(&self, i: i32, j: i32, k: i32) -> [f32; 3] {
        let h = hash3(i, j, k, self.seed);
        let r = |s: u32| 0.5 + self.jitter * (unit_of(hash3(i, j, k, self.seed ^ s ^ h)) - 0.5);
        [i as f32 + r(0x1111), j as f32 + r(0x2222), k as f32 + r(0x3333)]
    }
    pub fn get(&self, x: f32, y: f32) -> Cell {
        let (u, v) = (x / self.period, y / self.period);
        let (ci, cj) = (u.floor() as i32, v.floor() as i32);
        let (fu, fv) = (u - ci as f32, v - cj as f32);
        let (mut f1, mut f2, mut id, mut at) = (f32::MAX, f32::MAX, 0u32, (0.0, 0.0));
        for ring in 0..=3i32 {
            for dj in -ring..=ring {
                for di in -ring..=ring {
                    if di.abs().max(dj.abs()) != ring { continue; }
                    if ring > 1 {
                        let (gx, gy) = (gap(fu, di), gap(fv, dj));
                        if gx * gx + gy * gy >= f2 * f2 { continue; }
                    }
                    let p = self.point(ci + di, cj + dj, 0);
                    let d = ((p[0] - u).powi(2) + (p[1] - v).powi(2)).sqrt();
                    if d < f1 {
                        (f2, f1, id, at) = (f1, d, hash3(ci + di, cj + dj, 0, self.seed ^ 0xABCD), (p[0] * self.period, p[1] * self.period));
                    } else if d < f2 { f2 = d; }
                }
            }
        }
        Cell { f1, f2, id, at }
    }
}

#[inline]
fn gap(f: f32, d: i32) -> f32 {
    match d { 0 => 0.0, d if d > 0 => d as f32 - f, d => f - (d + 1) as f32 }
}

pub fn uneven(n: usize, lo: f32, hi: f32, irregular: f32, clump: f32, seed: u32) -> Vec<f32> {
    if n == 0 { return vec![]; }
    if n == 1 { return vec![0.5 * (lo + hi)]; }
    let r = |i: usize, s: u32| unit_of(hash3(i as i32, s as i32, 17, seed));
    let mut gaps: Vec<f32> = (0..n - 1).map(|i| {
        let z = (-2.0 * r(i, 1).max(1e-6).ln()).sqrt() * (std::f32::consts::TAU * r(i, 2)).cos();
        (irregular * 0.8 * z).exp()
    }).collect();
    if clump > 0.0 {
        let group = 2 + (r(0, 9) * 2.0) as usize;
        let mut k = (r(0, 8) * group as f32) as usize;
        for (i, g) in gaps.iter_mut().enumerate() {
            k += 1;
            *g *= if k.is_multiple_of(group) || r(i, 7) < 0.15 { 1.0 + 2.5 * clump } else { 1.0 - 0.7 * clump };
        }
    }
    let total: f32 = gaps.iter().sum();
    let mut out = Vec::with_capacity(n);
    let mut t = lo;
    out.push(t);
    for g in gaps { t += g / total * (hi - lo); out.push(t); }
    out
}

pub fn vary(v: f32, amount: f32, i: usize, seed: u32) -> f32 {
    v * (1.0 + amount * (2.0 * unit_of(hash3(i as i32, 3, 5, seed)) - 1.0))
}

pub fn rand01(i: i32, j: i32, seed: u32) -> f32 { unit_of(hash3(i, j, 11, seed)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worley_finds_the_true_nearest_features() {
        let w = Worley::new(15, 1.0);
        let c = w.get(-0.029999733, 0.7669997);
        assert_eq!(c.id, 409115953);
        assert!((c.f1 - 1.1241378).abs() < 1e-5);
        for seed in 0..10u32 {
            let w = Worley::new(seed, 1.0);
            for i in 0..100 {
                let (x, y) = (rand01(i, 1, seed) * 20.0 - 10.0, rand01(i, 2, seed) * 20.0 - 10.0);
                let (u, v) = (x / w.period, y / w.period);
                let (ci, cj) = (u.floor() as i32, v.floor() as i32);
                let mut all: Vec<_> = (-3..=3).flat_map(|dj| (-3..=3).map(move |di| (di, dj))).map(|(di, dj)| {
                    let p = w.point(ci + di, cj + dj, 0);
                    (((p[0] - u).powi(2) + (p[1] - v).powi(2)).sqrt(), hash3(ci + di, cj + dj, 0, w.seed ^ 0xABCD))
                }).collect();
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                let got = w.get(x, y);
                assert_eq!(got.id, all[0].1);
                assert!((got.f1 - all[0].0).abs() < 1e-6 && (got.f2 - all[1].0).abs() < 1e-6);
            }
        }
    }
}
