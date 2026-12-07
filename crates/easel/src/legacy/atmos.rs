//! Legacy atmosphere: physically based sky, volumetric clouds, haze, and receding ranges.

#![allow(dead_code)]

use super::geom::{V3, dot3, fma3, len3};
use paint::Frame;
use paint::color::Rgb;
use paint::mask::Mask;
use paint::noise::{Fbm, Fold, Octaves, Warp, Worley, rand01, uneven, vary};
use paint::scene::{Sun, World};
use paint::smoothstep;
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub const EARTH_R: f32 = 6_360_000.0;
const TOP_R: f32 = 6_420_000.0;
const RAYLEIGH: Rgb = [8.90e-6, 13.66e-6, 26.76e-6];
const RAYLEIGH_H: f32 = 8000.0;
const MIE: f32 = 3.996e-6;
const MIE_H: f32 = 1200.0;
const OZONE: Rgb = [2.8e-6, 1.881e-6, 0.14e-6];

#[inline] fn lum(c: Rgb) -> f32 { 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] }
#[inline] fn scale(c: Rgb, k: f32) -> Rgb { [c[0] * k, c[1] * k, c[2] * k] }
#[inline] fn plus(a: Rgb, b: Rgb) -> Rgb { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
#[inline] fn times(a: Rgb, b: Rgb) -> Rgb { [a[0] * b[0], a[1] * b[1], a[2] * b[2]] }
#[inline] fn exp3(t: Rgb) -> Rgb { [(-t[0]).exp(), (-t[1]).exp(), (-t[2]).exp()] }

fn sphere(o: V3, d: V3, r: f32) -> Option<(f32, f32)> {
    let (b, c) = (dot3(o, d), dot3(o, o) - r * r);
    let disc = b * b - c;
    if disc < 0.0 { return None; }
    let s = disc.sqrt();
    Some((-b - s, -b + s))
}

#[inline] fn phase_r(mu: f32) -> f32 { 3.0 / (16.0 * PI) * (1.0 + mu * mu) }
#[inline] fn phase_m(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    3.0 / (8.0 * PI) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * (1.0 + g2 - 2.0 * g * mu).max(1e-4).powf(1.5))
}
#[inline] fn hg(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    (1.0 - g2) / (4.0 * PI * (1.0 + g2 - 2.0 * g * mu).max(1e-4).powf(1.5))
}

// ---- sky

#[derive(Clone, Copy)]
pub struct Layer { pub alt: f32, pub thick: f32, pub density: f32, pub uneven: f32, noise: Fbm }

#[derive(Clone)]
pub struct Sky {
    pub sun: Sun,
    pub haze: f32,
    pub g: f32,
    pub uneven: f32,
    uneven_noise: Warp,
    uneven_fbm: Fbm,
    pub layers: Vec<Layer>,
    pub fill: f32,
    pub overcast: f32,
    pub alt: f32,
}

impl Sky {
    pub fn new(sun: Sun) -> Self {
        Sky {
            sun, haze: 1.5, g: 0.76, uneven: 0.0,
            uneven_noise: Warp::new(1, 40_000.0, 15_000.0), uneven_fbm: Fbm::new(1, 3, 60_000.0),
            layers: vec![], fill: 0.35, overcast: 0.0, alt: 2.0,
        }
    }
    pub fn haze(mut self, h: f32) -> Self { self.haze = h.max(0.0); self }
    pub fn uneven(mut self, amount: f32, period: f32, seed: u32) -> Self {
        self.uneven = amount.clamp(0.0, 1.0);
        self.uneven_noise = Warp::new(seed, period * 0.7, period * 0.4);
        self.uneven_fbm = Fbm::new(seed + 1, 3, period);
        self
    }
    pub fn layer(mut self, alt: f32, thick: f32, density: f32, uneven: f32, seed: u32) -> Self {
        self.layers.push(Layer { alt, thick, density, uneven, noise: Fbm::new(seed + 77, 3, 25_000.0) });
        self
    }
    pub fn fill(mut self, f: f32) -> Self { self.fill = f; self }
    pub fn overcast(mut self, o: f32) -> Self { self.overcast = o.clamp(0.0, 1.0); self }
    pub fn altitude(mut self, m: f32) -> Self { self.alt = m.max(0.5); self }
    pub fn sun_dir(&self) -> V3 { self.sun.dir() }
    #[inline] fn planet(&self, w: V3) -> V3 { [w[0], EARTH_R + w[1], w[2]] }

    fn mie_density(&self, p: V3, h: f32) -> f32 {
        let mut m = (-h / MIE_H).exp();
        if self.uneven > 0.0 {
            let (u, v) = self.uneven_noise.at(p[0], p[2]);
            m *= (1.0 + self.uneven * 1.4 * self.uneven_fbm.get(u, v)).max(0.05);
        }
        for l in &self.layers {
            let d = ((h - l.alt) / (0.5 * l.thick)).abs();
            if d < 1.0 { m += l.density * (1.0 - d * d) * (1.0 + l.uneven * 1.5 * l.noise.get(p[0], p[2])).max(0.0); }
        }
        m * self.haze
    }

    #[inline]
    fn medium(&self, p: V3) -> (Rgb, f32, f32) {
        let h = len3(p) - EARTH_R;
        let (r, m, o) = ((-h / RAYLEIGH_H).exp(), self.mie_density(p, h), (1.0 - ((h - 25_000.0) / 15_000.0).abs()).max(0.0));
        let me = MIE / 0.9 * m;
        ([RAYLEIGH[0] * r + me + OZONE[0] * o, RAYLEIGH[1] * r + me + OZONE[1] * o, RAYLEIGH[2] * r + me + OZONE[2] * o], r, m)
    }

    fn depth_to_top(&self, p: V3, d: V3, steps: usize) -> Option<Rgb> {
        if let Some((a, _)) = sphere(p, d, EARTH_R) && a > 0.0 { return None; }
        let far = sphere(p, d, TOP_R)?.1.max(0.0);
        let (mut tau, n) = ([0.0f32; 3], steps as f32);
        for i in 0..steps {
            let (a, b) = ((i as f32 / n).powi(2), ((i + 1) as f32 / n).powi(2));
            let dt = far * (b - a);
            let (e, _, _) = self.medium(fma3(p, d, far * 0.5 * (a + b)));
            for c in 0..3 { tau[c] += e[c] * dt; }
        }
        Some(tau)
    }

    pub fn sunlight_at(&self, w: V3) -> Rgb {
        self.depth_to_top(self.planet(w), self.sun.dir(), 12).map_or([0.0; 3], exp3)
    }
    pub fn sunlight(&self) -> Rgb { self.sunlight_at([0.0, self.alt, 0.0]) }

    pub fn dome(&self) -> Rgb {
        let (mut sum, mut w) = ([0.0f32; 3], 0.0);
        for (el, n) in [(80.0f32, 1usize), (50.0, 8), (22.0, 12), (6.0, 12)] {
            let e = el.to_radians();
            for i in 0..n {
                let az = i as f32 / n as f32 * TAU + 0.3;
                let k = e.sin() * e.cos().max(0.2);
                sum = plus(sum, scale(self.single([az.sin() * e.cos(), e.sin(), az.cos() * e.cos()], None), k));
                w += k;
            }
        }
        scale(sum, 1.0 / w)
    }

    fn radiance_with(&self, d: V3, fill: Option<Rgb>, oc_params: Option<(f32, Rgb)>) -> Rgb {
        let clear = self.single(d, fill);
        let Some((z, tint)) = oc_params else { return clear };
        let k = z * (1.0 + 2.0 * d[1].clamp(0.0, 1.0)) / 3.0;
        let (oc, o) = (scale(tint, k), self.overcast);
        [clear[0] * (1.0 - o) + oc[0] * o, clear[1] * (1.0 - o) + oc[1] * o, clear[2] * (1.0 - o) + oc[2] * o]
    }

    fn overcast_params(&self, fill: Option<Rgb>) -> Option<(f32, Rgb)> {
        if self.overcast <= 0.0 { return None; }
        let (day, sl) = (self.single([0.0, 1.0, 0.0], fill), self.sunlight());
        let z = 2.2 * lum(day).max(1e-6) + 0.02 * lum(sl) * self.sun.dir()[1].max(0.0);
        let tint = scale(plus(scale(sl, 0.7), [0.3, 0.3, 0.3]), 1.0 / (0.7 * lum(sl) + 0.3).max(1e-4));
        Some((z, tint))
    }

    pub fn radiance(&self, d: V3) -> Rgb {
        let fill = (self.fill > 0.0).then(|| scale(self.dome(), self.fill));
        self.radiance_with(d, fill, self.overcast_params(fill))
    }

    fn single(&self, d: V3, fill: Option<Rgb>) -> Rgb {
        let o = self.planet([0.0, self.alt, 0.0]);
        let Some((_, top)) = sphere(o, d, TOP_R) else { return [0.0; 3] };
        let end = match sphere(o, d, EARTH_R) { Some((a, _)) if a > 0.0 => a, _ => top };
        let l = self.sun.dir();
        let mu = dot3(d, l);
        let (pr, pm) = (phase_r(mu), phase_m(mu, self.g));
        let (mut tau, mut sum) = ([0.0f32; 3], [0.0f32; 3]);
        for i in 0..32usize {
            let (a, b) = ((i as f32 / 32.0).powi(2), ((i + 1) as f32 / 32.0).powi(2));
            let (t, dt) = (end * 0.5 * (a + b), end * (b - a));
            let p = fma3(o, d, t);
            let (e, r, m) = self.medium(p);
            let half = [tau[0] + 0.5 * e[0] * dt, tau[1] + 0.5 * e[1] * dt, tau[2] + 0.5 * e[2] * dt];
            let direct = self.depth_to_top(p, l, 8);
            for c in 0..3 {
                let (rs, ms) = (RAYLEIGH[c] * r, MIE * m);
                let mut s = 0.0;
                if let Some(ts) = direct { s += (rs * pr + ms * pm) * (-(half[c] + ts[c])).exp(); }
                if let Some(f) = fill { s += (rs + ms) * f[c] * (-half[c]).exp(); }
                sum[c] += s * dt;
                tau[c] += e[c] * dt;
            }
        }
        sum
    }

    pub fn transmittance(&self, d: V3, dist: f32) -> Rgb {
        let o = self.planet([0.0, self.alt, 0.0]);
        let mut tau = [0.0f32; 3];
        for i in 0..16usize {
            let (a, b) = ((i as f32 / 16.0).powi(2), ((i + 1) as f32 / 16.0).powi(2));
            let (e, _, _) = self.medium(fma3(o, d, dist * 0.5 * (a + b)));
            for c in 0..3 { tau[c] += e[c] * dist * (b - a); }
        }
        exp3(tau)
    }
}

// ---- sky field

#[derive(Clone, Copy, Debug)]
pub struct Exposure { pub white: f32, pub top: f32, pub bleach: f32, pub balance: Rgb }

impl Exposure {
    pub fn map(&self, c: Rgb) -> Rgb {
        let b = self.balance;
        let bl = lum(b).max(1e-6);
        let c = [c[0] * bl / b[0].max(1e-6), c[1] * bl / b[1].max(1e-6), c[2] * bl / b[2].max(1e-6)];
        let l = lum(c).max(1e-12);
        let v = l / self.white;
        let m = if v < 0.6 { v } else { 0.6 + 0.4 * (1.0 - (-(v - 0.6) / 0.4).exp()) };
        let mut o = scale(c, m * self.top / l);
        let over = smoothstep(0.7, 1.6, v) * self.bleach;
        let t = lum(o);
        for ch in &mut o { *ch = (*ch + (t - *ch) * over).clamp(0.0, self.top); }
        o
    }
}

fn bilinear<T: Copy>(v: &[T], x0: f32, y0: f32, cell: f32, nx: usize, ny: usize, x: f32, y: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    let u = ((x - x0) / cell).clamp(0.0, (nx - 1) as f32 - 1e-3);
    let w = ((y - y0) / cell).clamp(0.0, (ny - 1) as f32 - 1e-3);
    let (i, j) = (u as usize, w as usize);
    let (fu, fw) = (u - i as f32, w - j as f32);
    let at = |i: usize, j: usize| v[j * nx + i];
    lerp(lerp(at(i, j), at(i + 1, j), fu), lerp(at(i, j + 1), at(i + 1, j + 1), fu), fw)
}

#[inline] fn lerp_rgb(p: Rgb, q: Rgb, t: f32) -> Rgb { [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t] }

pub struct SkyField {
    pub sky: Sky,
    pub exposure: Exposure,
    cx: f32, horizon: f32, focal: f32,
    x0: f32, y0: f32, cell: f32, nx: usize, ny: usize,
    rad: Vec<Rgb>,
}

impl SkyField {
    pub fn new(sky: Sky, world: &World, cell: f32) -> Self {
        let v = world.view;
        let (x0, y0) = (v[0] - cell, v[1] - cell);
        let (nx, ny) = (((v[2] + 2.0 * cell) / cell).ceil() as usize + 1, ((v[3] + 2.0 * cell) / cell).ceil() as usize + 1);
        let (cx, horizon, focal) = (world.cx, world.horizon, world.focal);
        let fill = (sky.fill > 0.0).then(|| scale(sky.dome(), sky.fill));
        let oc = sky.overcast_params(fill);
        let rad: Vec<Rgb> = (0..nx * ny).into_par_iter().map(|i| {
            let (x, y) = (x0 + (i % nx) as f32 * cell, y0 + (i / nx) as f32 * cell);
            let yy = if y > horizon { 2.0 * horizon - y } else { y };
            sky.radiance_with(paint::form::unit([(x - cx) / focal, -(yy - horizon) / focal + 1e-4, 1.0]), fill, oc)
        }).collect();
        let mut ls: Vec<f32> = rad.iter().map(|&c| lum(c)).collect();
        ls.sort_by(f32::total_cmp);
        let white = ls[((ls.len() as f32 * 0.97) as usize).min(ls.len() - 1)].max(1e-9);
        SkyField { sky, exposure: Exposure { white, top: 0.86, bleach: 0.6, balance: [1.0; 3] }, cx, horizon, focal, x0, y0, cell, nx, ny, rad }
    }
    pub fn exposure(mut self, k: f32) -> Self { self.exposure.white /= k.max(1e-6); self }
    pub fn balance(mut self, light: Rgb, amount: f32) -> Self {
        let n = scale(light, 1.0 / lum(light).max(1e-6));
        self.exposure.balance = [1.0 + (n[0] - 1.0) * amount, 1.0 + (n[1] - 1.0) * amount, 1.0 + (n[2] - 1.0) * amount];
        self
    }
    pub fn radiance(&self, x: f32, y: f32) -> Rgb { bilinear(&self.rad, self.x0, self.y0, self.cell, self.nx, self.ny, x, y, lerp_rgb) }
    pub fn at(&self, x: f32, y: f32) -> Rgb { self.exposure.map(self.radiance(x, y)) }
    pub fn value(&self, x: f32, y: f32) -> f32 { lum(self.at(x, y)) }
    pub fn paint(&self, rad: Rgb) -> Rgb { self.exposure.map(rad) }
    pub fn airlight(&self, x: f32) -> Rgb { self.at(x, self.horizon - 0.004 * self.focal) }
}

// ---- clouds

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CloudKind { Cumulus, Bank, Stratus }

#[derive(Clone, Copy, Debug)]
pub struct Cloud {
    pub kind: CloudKind,
    pub lo: V3, pub hi: V3,
    pub density: f32, pub soft: f32, pub cover: f32,
    pub wind: (f32, f32),
    pub breaks: Option<(f32, f32)>,
    seed: u32,
    pub heap: f32,
}

struct PreparedCloud {
    c: Cloud,
    billow: Octaves,
    towers: Octaves,
    swell: Fbm,
    warp: Warp,
    stratus: Octaves,
    breaks: Option<(Worley, f32)>,
    sa: f32, ca: f32,
}

impl PreparedCloud {
    fn new(c: Cloud) -> Self {
        let (s, heap) = (c.seed, c.heap.max(1.0));
        let (sa, ca) = c.wind.0.sin_cos();
        let towers = match c.kind {
            CloudKind::Cumulus => Octaves::billow(s + 3, 3, heap * 1.6),
            _ => Octaves::billow(s + 3, 4, heap * 2.5),
        };
        PreparedCloud {
            billow: Octaves::billow(s + 1, 5, heap),
            towers,
            swell: Fbm::new(s + 5, 2, (c.hi[0] - c.lo[0]).max(1.0) * 0.4),
            warp: Warp::new(s + 7, heap * 2.0, heap * 0.8),
            stratus: Octaves::new(s + 9, 5, heap * 1.6, Fold::Plain),
            breaks: c.breaks.map(|(per, amt)| (Worley::new(s + 11, per), amt)),
            sa, ca, c,
        }
    }

    fn at(&self, p: V3, lod: f32) -> f32 {
        let c = &self.c;
        if p[0] < c.lo[0] || p[1] < c.lo[1] || p[2] < c.lo[2] || p[0] > c.hi[0] || p[1] > c.hi[1] || p[2] > c.hi[2] { return 0.0; }
        let y = (p[1] - c.lo[1]) / (c.hi[1] - c.lo[1]);
        let inside = match c.kind {
            CloudKind::Cumulus => {
                let (cx, cz) = ((c.lo[0] + c.hi[0]) * 0.5, (c.lo[2] + c.hi[2]) * 0.5);
                let (rx, rz) = ((c.hi[0] - c.lo[0]) * 0.5 / 1.1, (c.hi[2] - c.lo[2]) * 0.5 / 0.9);
                let (u, w) = ((p[0] - cx) / rx, (p[2] - cz) / rz);
                let r2 = u * u + w * w;
                let top = (1.0 - r2).max(0.0).powf(0.6) * (0.55 + 0.45 * self.towers.get(p[0], p[2])) / 1.1;
                (y - 0.03 * r2).min(top - y) * 3.0
            }
            CloudKind::Bank => {
                let u = (p[0] - c.lo[0]) / (c.hi[0] - c.lo[0]);
                let ends = smoothstep(0.0, 0.12, u) * smoothstep(1.0, 0.85, u);
                let top = ends * (0.3 + 0.45 * self.towers.get(p[0], p[2] * 0.5) + 0.35 * self.swell.get01(p[0], 0.3));
                let dz = (p[2] - c.lo[2]) / (c.hi[2] - c.lo[2]);
                (y - 0.02).min(top - y).min((dz.min(1.0 - dz) * 3.0).min(1.0) * 0.3) * 3.0
            }
            CloudKind::Stratus => {
                let along = (p[0] * self.ca + p[2] * self.sa) / c.wind.1;
                let across = -p[0] * self.sa + p[2] * self.ca;
                let (u, v) = self.warp.at(along, across);
                let mut cv = self.stratus.get_lod(u, v, lod) * 0.5 + 0.5 - (1.0 - c.cover);
                if let Some((w, amt)) = &self.breaks {
                    let cell = w.get(u * 0.8 + 0.2 * along, v);
                    if cell.rand() < *amt {
                        let size = 0.35 + 0.4 * ((cell.rand() * 7.3).fract());
                        cv -= 1.5 * (1.0 - cell.f1 / size).max(0.0).powf(0.7);
                    }
                }
                cv.min((1.0 - (2.0 * y - 1.0).abs()) * (0.3 + cv.max(0.0))) * 2.0
            }
        };
        let e = inside + 0.35 * (self.billow.get3([p[0], p[1] * 1.3, p[2]], lod) - 0.45);
        if e <= 0.0 { 0.0 } else { c.density * smoothstep(0.0, c.soft, e) }
    }
}

impl Cloud {
    pub fn cumulus(x: f32, z: f32, base: f32, width: f32, height: f32, seed: u32) -> Self {
        let r = width * 0.5;
        Cloud { kind: CloudKind::Cumulus, lo: [x - r * 1.1, base, z - r * 0.9], hi: [x + r * 1.1, base + height * 1.1, z + r * 0.9], density: 0.05, soft: 0.12, cover: 1.0, wind: (0.0, 1.0), breaks: None, seed, heap: height * 0.35 }
    }
    pub fn bank(x0: f32, x1: f32, z: f32, depth: f32, base: f32, top: f32, seed: u32) -> Self {
        Cloud { kind: CloudKind::Bank, lo: [x0, base, z], hi: [x1, top, z + depth], density: 0.04, soft: 0.15, cover: 1.0, wind: (0.0, 1.0), breaks: None, seed, heap: (top - base) * 0.4 }
    }
    pub fn stratus(base: f32, thick: f32, cover: f32, seed: u32) -> Self {
        Cloud { kind: CloudKind::Stratus, lo: [-80_000.0, base, 300.0], hi: [80_000.0, base + thick, 60_000.0], density: 0.02, soft: 0.25, cover, wind: (0.3, 3.0), breaks: None, seed, heap: 2500.0 }
    }
    pub fn density(mut self, d: f32) -> Self { self.density = d; self }
    pub fn soft(mut self, s: f32) -> Self { self.soft = s.max(0.01); self }
    pub fn wind(mut self, angle: f32, stretch: f32) -> Self { self.wind = (angle, stretch.max(1.0)); self }
    pub fn breaks(mut self, period: f32, amount: f32) -> Self { self.breaks = Some((period, amount)); self }
    pub fn heap(mut self, m: f32) -> Self { self.heap = m; self }
    pub fn reach(mut self, near: f32, far: f32) -> Self { self.lo[2] = near; self.hi[2] = far; self }

    fn span(&self, o: V3, d: V3) -> Option<(f32, f32)> {
        let (mut t0, mut t1) = (0.0f32, f32::MAX);
        for a in 0..3 {
            if d[a].abs() < 1e-9 {
                if o[a] < self.lo[a] || o[a] > self.hi[a] { return None; }
                continue;
            }
            let (mut a0, mut a1) = ((self.lo[a] - o[a]) / d[a], (self.hi[a] - o[a]) / d[a]);
            if a0 > a1 { std::mem::swap(&mut a0, &mut a1); }
            t0 = t0.max(a0);
            t1 = t1.min(a1);
        }
        (t1 > t0).then_some((t0, t1))
    }
}

pub struct Clouds { pub clouds: Vec<Cloud>, pub ground: f32, pub forward: f32 }

pub struct CloudField {
    x0: f32, y0: f32, cell: f32, nx: usize, ny: usize,
    alpha: Vec<f32>, lit: Vec<f32>, glow: Vec<f32>, amb: Vec<f32>, dist: Vec<f32>,
    rad: Vec<Rgb>,
    exposure: Exposure,
}

impl Clouds {
    pub fn new(clouds: Vec<Cloud>) -> Self { Clouds { clouds, ground: 0.15, forward: 0.65 } }

    pub fn field(&self, sky: &SkyField, world: &World, cell: f32) -> CloudField {
        let v = world.view;
        let (x0, y0) = (v[0] - cell, v[1] - cell);
        let nx = ((v[2] + 2.0 * cell) / cell).ceil() as usize + 1;
        let ny = (((world.horizon - y0) / cell).ceil() as usize + 2).min(((v[3] + 2.0 * cell) / cell).ceil() as usize + 1);
        let eye = [0.0, sky.sky.alt.max(world.eye), 0.0];
        let l = sky.sky.sun_dir();
        let skyr = &sky.sky;
        let dome = skyr.dome();
        let fill = (skyr.fill > 0.0).then(|| scale(dome, skyr.fill));
        let oc = skyr.overcast_params(fill);
        let upper = scale(dome, 1.0 + skyr.fill);
        let ground = scale(plus(scale(skyr.sunlight(), l[1].max(0.0) / PI), scale(upper, 0.5)), self.ground);
        let (fw, slab) = (self.forward, l[1].abs().max(0.08).sqrt());
        let prep: Vec<PreparedCloud> = self.clouds.iter().copied().map(PreparedCloud::new).collect();
        let density = |p: V3, lod: f32| -> f32 { prep.iter().map(|c| c.at(p, lod)).sum() };

        let px: Vec<(f32, f32, f32, f32, f32, Rgb)> = (0..nx * ny)
            .into_par_iter()
            .map_init(
                || (Vec::<(f32, f32, f32)>::new(), Vec::<f32>::new(), Vec::<(f32, f32, f32)>::new()),
                |(spans, cuts, pieces), i| {
                    let (x, y) = (x0 + (i % nx) as f32 * cell, y0 + (i / nx) as f32 * cell);
                    let d = paint::form::unit([(x - world.cx) / world.focal, -(y - world.horizon) / world.focal, 1.0]);
                    if d[1] <= 0.0 { return (0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3]); }
                    spans.clear();
                    for c in &prep {
                        if let Some((a, b)) = c.c.span(eye, d) && b > a { spans.push((a, b, (b - a) / 64.0)); }
                    }
                    if spans.is_empty() { return (0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3]); }
                    cuts.clear();
                    for &(a, b, _) in spans.iter() { cuts.push(a); cuts.push(b); }
                    cuts.sort_by(f32::total_cmp);
                    cuts.dedup();
                    pieces.clear();
                    for w in cuts.windows(2) {
                        let m = 0.5 * (w[0] + w[1]);
                        let step = spans.iter().filter(|&&(a, b, _)| a <= m && m <= b).map(|s| s.2).fold(f32::MAX, f32::min);
                        if step < f32::MAX { pieces.push((w[0], w[1], step)); }
                    }
                    let mu = dot3(d, l);
                    let oct: [(f32, f32, f32); 2] = [(1.0, 1.0, 1.0), (0.5, 0.5, 0.5)];
                    let phases = oct.map(|(_, _, c)| (0.75 * hg(mu, fw * c) + 0.25 * hg(mu, -0.25 * c)) * 4.0 * PI);
                    let (mut tr, mut sun_iso, mut sun_ph, mut amb, mut dsum, mut wsum) = (1.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    let (mut sun_col, mut got_col) = ([0.0f32; 3], false);
                    'march: for &(t0, t1, step) in pieces.iter() {
                        let n = ((t1 - t0) / step - 1e-3).ceil().max(1.0) as usize;
                        let dt = (t1 - t0) / n as f32;
                        for k in 0..n {
                            let t = t0 + (k as f32 + 0.5) * dt;
                            let p = fma3(eye, d, t);
                            let lod = t * cell / world.focal;
                            let sigma = density(p, lod);
                            if sigma <= 0.0 { continue; }
                            if !got_col { sun_col = skyr.sunlight_at(p); got_col = true; }
                            let (mut tau, mut s, mut q) = (0.0, 30.0f32, p);
                            for _ in 0..6 { q = fma3(q, l, s); tau += density(q, lod.max(s * 0.3)) * s; s *= 1.8; }
                            let (mut up, mut s, mut q) = (0.0, 60.0f32, p);
                            for _ in 0..3 { q = fma3(q, [0.0, 1.0, 0.0], s); up += density(q, lod.max(s * 0.3)) * s; s *= 2.0; }
                            let a = tr * (1.0 - (-sigma * dt).exp());
                            sun_iso += a * (-tau).exp();
                            for (o, &(ka, kb, _)) in oct.iter().enumerate() { sun_ph += a * ka * (-tau * kb).exp() * phases[o]; }
                            sun_ph += a * 1.2 * slab / (1.0 + 0.75 * 0.15 * tau);
                            amb += a * (-up * 0.5).exp();
                            dsum += a * t;
                            wsum += a;
                            tr *= (-sigma * dt).exp();
                            if tr < 0.005 { break 'march; }
                        }
                    }
                    let alpha = 1.0 - tr;
                    if alpha <= 1e-4 { return (0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3]); }
                    let dist = dsum / wsum.max(1e-6);
                    let mut rad = plus(scale(sun_col, sun_ph / (4.0 * PI)), scale(upper, amb * 1.2));
                    rad = plus(rad, scale(ground, alpha - amb.min(alpha)));
                    let t_air = skyr.transmittance(d, dist.min(80_000.0));
                    let behind = skyr.radiance_with(d, fill, oc);
                    let air = [behind[0] * (1.0 - t_air[0]), behind[1] * (1.0 - t_air[1]), behind[2] * (1.0 - t_air[2])];
                    (alpha, sun_iso / alpha, sun_ph, amb / alpha, dist, plus(times(rad, t_air), scale(air, alpha)))
                },
            )
            .collect();
        let n = nx * ny;
        let mut f = CloudField { x0, y0, cell, nx, ny, alpha: vec![0.0; n], lit: vec![0.0; n], glow: vec![0.0; n], amb: vec![0.0; n], dist: vec![0.0; n], rad: vec![[0.0; 3]; n], exposure: sky.exposure };
        for (i, p) in px.into_iter().enumerate() {
            (f.alpha[i], f.lit[i], f.glow[i], f.amb[i], f.dist[i], f.rad[i]) = p;
        }
        f
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CloudPoint { pub alpha: f32, pub lit: f32, pub glow: f32, pub ambient: f32, pub dist: f32 }

impl CloudField {
    fn get(&self, v: &[f32], x: f32, y: f32) -> f32 { bilinear(v, self.x0, self.y0, self.cell, self.nx, self.ny, x, y, |a, b, t| a + (b - a) * t) }
    pub fn alpha(&self, x: f32, y: f32) -> f32 { self.get(&self.alpha, x, y) }
    pub fn lit(&self, x: f32, y: f32) -> f32 { self.get(&self.lit, x, y) }
    pub fn glow(&self, x: f32, y: f32) -> f32 { self.get(&self.glow, x, y) }
    pub fn ambient(&self, x: f32, y: f32) -> f32 { self.get(&self.amb, x, y) }
    pub fn dist(&self, x: f32, y: f32) -> f32 { self.get(&self.dist, x, y) }
    pub fn soft(&self, x: f32, y: f32) -> f32 {
        let e = self.cell;
        let (gx, gy) = ((self.alpha(x + e, y) - self.alpha(x - e, y)) / (2.0 * e), (self.alpha(x, y + e) - self.alpha(x, y - e)) / (2.0 * e));
        (1.0 / (gx * gx + gy * gy).sqrt().max(1e-3)).min(1000.0)
    }
    pub fn color(&self, sky: &SkyField, x: f32, y: f32) -> Rgb {
        let a = self.alpha(x, y);
        let r = bilinear(&self.rad, self.x0, self.y0, self.cell, self.nx, self.ny, x, y, lerp_rgb);
        self.exposure.map(plus(scale(sky.radiance(x, y), 1.0 - a), r))
    }
    pub fn cloud_color(&self, x: f32, y: f32) -> Rgb {
        let r = bilinear(&self.rad, self.x0, self.y0, self.cell, self.nx, self.ny, x, y, lerp_rgb);
        self.exposure.map(scale(r, 1.0 / self.alpha(x, y).max(1e-3)))
    }
    pub fn mask(&self, f: Frame, g: impl Fn(&CloudPoint) -> f32 + Sync) -> Mask {
        Mask::from_fn(f, |x, y| {
            let a = self.alpha(x, y);
            if a <= 0.0 { return g(&CloudPoint::default()); }
            g(&CloudPoint { alpha: a, lit: self.lit(x, y), glow: self.glow(x, y), ambient: self.ambient(x, y), dist: self.dist(x, y) })
        })
    }
}

// ---- haze & ranges

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Silhouette { Peak, Dome, Plateau, Saddle, Cliff }

#[derive(Clone, Copy, Debug)]
pub struct Mass { pub x: f32, pub half: f32, pub h: f32, pub kind: Silhouette, pub lean: f32, pub at: f32 }

impl Mass {
    pub fn height(&self, x: f32) -> f32 {
        let u = (x - self.x) / self.half;
        if u.abs() >= 1.0 { return 0.0; }
        let u = u - self.lean * 0.5 * (1.0 - u * u);
        let a = u.abs().min(1.0);
        let f = match self.kind {
            Silhouette::Peak => (1.0 - a).powf(1.6),
            Silhouette::Dome => (1.0 - a * a).max(0.0).powf(0.9),
            Silhouette::Plateau => (0.92 + 0.08 * u * self.at.signum()) * (1.0 - smoothstep(0.55, 1.0, a).powf(0.7)),
            Silhouette::Saddle => (1.0 - a).powf(0.9) * (1.0 - 0.38 * (-((u - self.at * 0.4) / 0.22).powi(2)).exp()),
            Silhouette::Cliff => {
                let (c, dir) = (self.at.clamp(-0.6, 0.6), if self.lean >= 0.0 { 1.0 } else { -1.0 });
                let (s, cc) = (u * dir, c * dir);
                if s < cc { ((s + 1.0) / (cc + 1.0)).powf(1.3) } else { (1.0 - smoothstep(cc, cc + 0.12, s)) * 0.85 + 0.15 * (1.0 - (s - cc) / (1.0 - cc)).max(0.0) }
            }
        };
        self.h * f.max(0.0)
    }
}

#[derive(Clone, Copy)]
pub struct Haze {
    pub visibility: f32,
    pub height: f32,
    pub mist: Option<(f32, f32, f32)>,
    mist_noise: Option<Fbm>,
}

impl Haze {
    pub fn new(visibility: f32) -> Self { Haze { visibility, height: 1200.0, mist: None, mist_noise: None } }
    pub fn height(mut self, h: f32) -> Self { self.height = h.max(50.0); self }
    pub fn mist(mut self, top: f32, density: f32, uneven: f32, seed: u32) -> Self {
        self.mist = Some((top, density, uneven));
        self.mist_noise = Some(Fbm::new(seed + 3, 3, 3000.0));
        self
    }
    pub fn loss(&self, eye: f32, dist: f32, h: f32, x: f32) -> f32 {
        let (b0, hh, dy) = (3.912 / self.visibility, self.height, h - eye);
        let mean = if dy.abs() < 1.0 { (-eye / hh).exp() } else { hh * ((-eye / hh).exp() - (-h / hh).exp()) / dy };
        let mut tau = b0 * dist * mean.max(0.0) + 1.2e-5 * dist * (-(0.5 * (eye + h)) / 8000.0).exp();
        if let (Some((top, dens, uneven)), Some(n)) = (self.mist, self.mist_noise) {
            let top = top + uneven * n.get(x, dist * 0.7);
            let lo = eye.min(h);
            let below = if h >= top && eye >= top { 0.0 } else if dy.abs() < 1.0 { 1.0 } else { ((top - lo) / dy.abs()).clamp(0.0, 1.0) };
            let deep = smoothstep(top, top - 0.6 * (top - lo).abs().max(1.0), h);
            tau += b0 * dens * dist * below * (0.25 + 0.75 * deep);
        }
        1.0 - (-tau).exp()
    }
}

#[derive(Clone)]
pub struct RangeLayer {
    pub k: usize, pub z: f32, pub skew: f32,
    pub masses: Vec<Mass>,
    pub floor: f32,
    detail: Octaves,
    floor_n: Fbm,
    warp_n: Fbm,
    hm0: f32,
    rough: f32,
}

impl RangeLayer {
    pub fn z_at(&self, x: f32) -> f32 { (self.z + self.skew * x).max(50.0) }
    pub fn height(&self, x: f32, lod: f32) -> f32 {
        let mut h = self.floor * (0.6 + 0.4 * self.floor_n.get01(x, 1.3));
        let x = x + self.rough * 3.0 * self.hm0 * self.warp_n.get(x, 0.7);
        let k = 0.04 * self.hm0;
        for m in &self.masses {
            let v = m.height(x);
            let d = (h - v).abs();
            h = h.max(v) + if d < k { (k - d).powi(2) / (4.0 * k) * 0.3 } else { 0.0 };
        }
        let hm = self.masses.iter().map(|m| m.h).fold(0.0, f32::max).max(self.floor);
        let big = self.detail.get_lod(x * 2.5, 0.5, lod * 2.5) - 0.5;
        let fine = self.detail.get_lod(x * 12.0, 3.5, lod * 12.0) - 0.5;
        h + self.rough * (1.2 * h.max(self.floor) * big + 0.12 * hm * fine * (0.3 + big.abs() * 2.0)) * smoothstep(0.0, hm * 0.3, h)
    }
    pub fn world_x(&self, w: &World, x: f32) -> f32 {
        let a = (x - w.cx) / w.focal;
        a * self.z / (1.0 - a * self.skew).max(0.05)
    }
    pub fn curvature(dist: f32) -> f32 { dist * dist / (2.0 * EARTH_R) * (1.0 - 0.13) }
    pub fn crest(&self, w: &World, x: f32) -> f32 {
        let wx = self.world_x(w, x);
        let z = self.z_at(wx);
        w.horizon + w.focal * (w.eye - (self.height(wx, z / w.focal) - Self::curvature(z))) / z
    }
    pub fn height_at(&self, w: &World, x: f32, y: f32) -> f32 {
        let z = self.z_at(self.world_x(w, x));
        w.eye - (y - w.horizon) * z / w.focal + Self::curvature(z)
    }
    pub fn haze(&self, w: &World, air: &Haze, x: f32, y: f32) -> f32 {
        let wx = self.world_x(w, x);
        air.loss(w.eye, self.z_at(wx), self.height_at(w, x, y).max(0.0), wx)
    }
}

#[derive(Clone, Debug)]
pub struct Ranges {
    pub near: f32, pub far: f32, pub count: usize,
    pub heights: (f32, f32), pub irregular: f32, pub oblique: f32, pub seed: u32,
    pub kinds: Vec<Silhouette>,
}

impl Ranges {
    pub fn new(near: f32, far: f32, count: usize, seed: u32) -> Self {
        Ranges { near, far, count, heights: (300.0, 1400.0), irregular: 0.8, oblique: 0.5, seed, kinds: vec![Silhouette::Peak, Silhouette::Dome, Silhouette::Plateau, Silhouette::Saddle, Silhouette::Cliff] }
    }
    pub fn heights(mut self, near: f32, far: f32) -> Self { self.heights = (near, far); self }
    pub fn irregular(mut self, k: f32) -> Self { self.irregular = k; self }
    pub fn oblique(mut self, k: f32) -> Self { self.oblique = k; self }
    pub fn kinds(mut self, k: &[Silhouette]) -> Self { self.kinds = k.to_vec(); self }

    pub fn build(&self, w: &World) -> Vec<RangeLayer> {
        let (s, irr, n) = (self.seed, self.irregular, self.count.max(1));
        let (ln, lf) = (self.near.ln(), self.far.ln());
        let ts = uneven(n, 0.0, 1.0, irr, 0.5 * irr, s);
        let mut out = Vec::with_capacity(n);
        for (k, t) in ts.iter().enumerate() {
            let z = (ln + (lf - ln) * t).exp();
            let r = |j: i32| rand01(k as i32, j, s);
            let hw = 0.5 * w.view[2] / w.focal * z * 1.3;
            let h_top = vary(self.heights.0 + (self.heights.1 - self.heights.0) * t, 0.55 * irr, k, s + 1);
            let (a, b) = if r(1) < 0.35 * irr + 0.1 && k > 0 {
                if r(2) < 0.5 { (-hw, hw * (-0.2 + 0.8 * r(3))) } else { (-hw * (-0.2 + 0.8 * r(3)), hw) }
            } else { (-hw, hw) };
            let width_of = |kind: Silhouette, q: f32| match kind {
                Silhouette::Peak => 1.4 + 1.1 * q,
                Silhouette::Dome | Silhouette::Cliff => 2.5 + 1.5 * q,
                Silhouette::Plateau => 3.0 + 2.0 * q,
                Silhouette::Saddle => 3.0 + 1.5 * q,
            };
            let typical = if irr <= 0.0 { 2.0 } else { 3.0 };
            let nm = (((b - a) / (2.0 * h_top * 1.6) * (0.7 + 0.6 * r(4) * irr)).round() as usize).clamp(1, 12);
            let xs = uneven(nm + 2, a, b, irr, 0.5 * irr, s + 10 + k as u32);
            let main = ((r(6) * nm as f32) as usize).min(nm - 1);
            let masses: Vec<Mass> = xs[1..=nm].iter().enumerate().map(|(j, &x)| {
                let q = |i: i32| rand01(k as i32 * 31 + j as i32, i, s + 5);
                let kind = if irr <= 0.0 { Silhouette::Peak } else { self.kinds[(q(1) * self.kinds.len() as f32) as usize % self.kinds.len()] };
                let h = h_top * if irr <= 0.0 { 0.9 + 0.1 * q(2) } else if j == main { 1.0 } else { 0.3 + 0.6 * q(2) };
                let half = h * if irr <= 0.0 { typical } else { width_of(kind, q(3)) };
                Mass { x, half, h, kind, lean: (q(4) * 2.0 - 1.0) * irr, at: q(5) * 2.0 - 1.0 }
            }).collect();
            let hm0 = masses.iter().map(|m| m.h).fold(0.0, f32::max).max(1.0);
            let seed = s + 100 + k as u32;
            out.push(RangeLayer {
                k, z, skew: (r(7) * 2.0 - 1.0) * 0.25 * self.oblique * irr, masses,
                floor: h_top * if irr <= 0.0 { 0.3 } else { 0.15 + 0.35 * r(8) },
                detail: Octaves::ridged(s + 40 + k as u32, 6, (h_top * 3.0).max(200.0)),
                floor_n: Fbm::new(seed + 21, 2, 4.0 * z.max(1000.0) * 0.4),
                warp_n: Fbm::new(seed + 23, 3, hm0 * 2.5),
                hm0, rough: 0.08 + 0.14 * irr,
            });
        }
        out
    }

    pub fn regular(&self, w: &World) -> Vec<RangeLayer> { Ranges { irregular: 0.0, oblique: 0.0, ..self.clone() }.build(w) }
}
