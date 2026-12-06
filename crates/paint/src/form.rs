//! Depth and lighting fields for caller-supplied solids (x right, y down, z toward viewer).

use crate::canvas::Frame;
use crate::mask::Mask;
use noise::{NoiseFn, Perlin};
use rayon::prelude::*;

pub type V3 = [f32; 3];

#[inline]
pub(crate) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
#[inline]
pub fn unit(a: V3) -> V3 {
    let l = len(a).max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}
#[inline]
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub dir: V3,
    pub ambient: f32,
    pub bounce: f32,
    pub bounce_dir: V3,
    pub penumbra: f32,
    pub reach: f32,
    pub thickness: f32,
    pub across_parts: bool,
}

impl Light {
    pub fn new(from: (f32, f32), front: f32) -> Self {
        let dir = unit([from.0, from.1, front]);
        Light { dir, ambient: 0.15, bounce: 0.25, bounce_dir: unit([-dir[0] * 0.7, 0.8, 0.3]), penumbra: 0.06, reach: 400.0, thickness: 1e9, across_parts: true }
    }
    pub fn ambient(mut self, a: f32) -> Self { self.ambient = a; self }
    pub fn bounce(mut self, amount: f32, from: V3) -> Self { self.bounce = amount; self.bounce_dir = unit(from); self }
    pub fn penumbra(mut self, p: f32) -> Self { self.penumbra = p; self }
    pub fn reach(mut self, r: f32) -> Self { self.reach = r; self }
    pub fn thickness(mut self, t: f32) -> Self { self.thickness = t; self }
    pub fn across_parts(mut self, on: bool) -> Self { self.across_parts = on; self }

    pub fn shade(&self, n: V3, cast: f32) -> Shade {
        let turn = dot(n, self.dir);
        let direct = turn.max(0.0) * (1.0 - cast);
        let bounce = dot(n, self.bounce_dir).max(0.0) * (1.0 - direct.min(1.0));
        let sky = (0.5 - 0.5 * n[1]).clamp(0.0, 1.0);
        let value = (self.ambient * sky + (1.0 - self.ambient) * direct + self.bounce * bounce).clamp(0.0, 1.0);
        Shade { turn, direct, cast, bounce, sky, value }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shade {
    pub turn: f32,
    pub direct: f32,
    pub cast: f32,
    pub bounce: f32,
    pub sky: f32,
    pub value: f32,
}

impl Shade {
    pub fn lit(&self, soft: f32) -> f32 {
        if soft <= 0.0 {
            if self.direct > 0.0 { 1.0 } else { 0.0 }
        } else {
            crate::smoothstep(-soft * 0.5, soft * 0.5, self.direct - soft * 0.5)
        }
    }
}

pub fn aerial(dist: f32, visibility: f32) -> f32 {
    1.0 - (-dist.max(0.0) / visibility.max(1e-6)).exp()
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub z: f32,
    pub n: V3,
    pub facet: u16,
}

pub trait Solid: Sync {
    fn bounds(&self) -> [f32; 4];
    fn hit(&self, x: f32, y: f32) -> Option<Hit>;
    fn z_range(&self) -> (f32, f32) { (0.0, 0.0) }
    fn hit_in(&self, x: f32, y: f32, _zr: (f32, f32)) -> Option<Hit> { self.hit(x, y) }
}

#[derive(Clone)]
pub enum Sdf {
    Ellipsoid { c: V3, r: V3 },
    Block { c: V3, half: V3, round: f32 },
    Plane { at: V3, n: V3 },
    Union(Vec<Sdf>, f32),
    Inter(Vec<Sdf>, f32),
    Subtract(Box<Sdf>, Box<Sdf>, f32),
    Turn { body: Box<Sdf>, c: V3, m: [V3; 3] },
    Rough { body: Box<Sdf>, amp: f32, period: f32, noise: Box<Perlin>, ridged: bool },
    Facet(Box<Sdf>, u16),
}

fn smin(a: f32, b: f32, k: f32) -> (f32, f32) {
    if k <= 0.0 {
        return if a < b { (a, 0.0) } else { (b, 1.0) };
    }
    let h = (0.5 + 0.5 * (a - b) / k).clamp(0.0, 1.0);
    (b + (a - b) * (1.0 - h) - k * h * (1.0 - h), h)
}

impl Sdf {
    pub fn ellipsoid(c: V3, r: V3) -> Sdf { Sdf::Ellipsoid { c, r } }
    pub fn block(c: V3, size: V3, round: f32) -> Sdf { Sdf::Block { c, half: [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5], round } }
    pub fn half_space(at: V3, n: V3) -> Sdf { Sdf::Plane { at, n: unit(n) } }
    pub fn cut(self, at: V3, n: V3, facet: u16, round: f32) -> Sdf { Sdf::Inter(vec![self, Sdf::Facet(Box::new(Sdf::half_space(at, n)), facet)], round) }
    pub fn union(self, o: Sdf, smooth: f32) -> Sdf { Sdf::Union(vec![self, o], smooth) }
    pub fn subtract(self, o: Sdf, smooth: f32) -> Sdf { Sdf::Subtract(Box::new(self), Box::new(o), smooth) }
    pub fn rough(self, amp: f32, period: f32, seed: u32, ridged: bool) -> Sdf {
        Sdf::Rough { body: Box::new(self), amp, period, noise: Box::new(Perlin::new(seed)), ridged }
    }
    pub fn facet(self, id: u16) -> Sdf { Sdf::Facet(Box::new(self), id) }

    pub fn turn(self, c: V3, yaw: f32, pitch: f32, roll: f32) -> Sdf {
        let ((sy, cy), (sp, cp), (sr, cr)) = (yaw.sin_cos(), pitch.sin_cos(), roll.sin_cos());
        let ry = [[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]];
        let rp = [[1.0, 0.0, 0.0], [0.0, cp, sp], [0.0, -sp, cp]];
        let rr = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
        let mul = |a: [V3; 3], b: [V3; 3]| std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()));
        Sdf::Turn { body: Box::new(self), c, m: mul(rr, mul(rp, ry)) }
    }

    pub fn eval(&self, p: V3) -> (f32, u16) {
        match self {
            Sdf::Ellipsoid { c, r } => {
                let q = sub(p, *c);
                let k0 = len([q[0] / r[0], q[1] / r[1], q[2] / r[2]]);
                let k1 = len([q[0] / (r[0] * r[0]), q[1] / (r[1] * r[1]), q[2] / (r[2] * r[2])]);
                (if k1 > 1e-9 { k0 * (k0 - 1.0) / k1 } else { -r[0].min(r[1]).min(r[2]) }, 0)
            }
            Sdf::Block { c, half, round } => {
                let q = sub(p, *c);
                let r = round.min(half[0]).min(half[1]).min(half[2]);
                let d = [q[0].abs() - half[0] + r, q[1].abs() - half[1] + r, q[2].abs() - half[2] + r];
                let o = len([d[0].max(0.0), d[1].max(0.0), d[2].max(0.0)]);
                let ax = if d[0] >= d[1] && d[0] >= d[2] { 0 } else if d[1] >= d[2] { 1 } else { 2 };
                (o + d[0].max(d[1]).max(d[2]).min(0.0) - r, 1 + 2 * ax as u16 + (q[ax] < 0.0) as u16)
            }
            Sdf::Plane { at, n } => (dot(sub(p, *at), *n), 0),
            Sdf::Union(v, k) => v[1..].iter().fold(v[0].eval(p), |acc, s| {
                let e = s.eval(p);
                let (d, h) = smin(acc.0, e.0, *k);
                (d, if h > 0.5 { e.1 } else { acc.1 })
            }),
            Sdf::Inter(v, k) => v[1..].iter().fold(v[0].eval(p), |acc, s| {
                let e = s.eval(p);
                let (d, h) = smin(-acc.0, -e.0, *k);
                (-d, if h > 0.5 { e.1 } else { acc.1 })
            }),
            Sdf::Subtract(a, b, k) => {
                let (ea, eb) = (a.eval(p), b.eval(p));
                let (d, h) = smin(-ea.0, eb.0, *k);
                (-d, if h > 0.5 { eb.1 } else { ea.1 })
            }
            Sdf::Turn { body, c, m } => {
                let q = sub(p, *c);
                body.eval([
                    m[0][0] * q[0] + m[1][0] * q[1] + m[2][0] * q[2] + c[0],
                    m[0][1] * q[0] + m[1][1] * q[1] + m[2][1] * q[2] + c[1],
                    m[0][2] * q[0] + m[1][2] * q[1] + m[2][2] * q[2] + c[2],
                ])
            }
            Sdf::Rough { body, amp, period, noise, ridged } => {
                let (d, id) = body.eval(p);
                if d > amp * 2.0 {
                    return (d - amp, id);
                }
                let s = 1.0 / *period as f64;
                let (mut n, mut a, mut f) = (0.0f64, 1.0f64, 1.0f64);
                for o in 0..4 {
                    let v = noise.get([p[0] as f64 * s * f, p[1] as f64 * s * f + 31.7 * o as f64, p[2] as f64 * s * f]);
                    n += a * if *ridged { 0.5 - v.abs() } else { v };
                    a *= 0.5;
                    f *= 2.03;
                }
                (d - *amp * n as f32, id)
            }
            Sdf::Facet(b, id) => (b.eval(p).0, *id),
        }
    }

    pub fn aabb(&self) -> (V3, V3) {
        match self {
            Sdf::Ellipsoid { c, r } => (sub(*c, *r), [c[0] + r[0], c[1] + r[1], c[2] + r[2]]),
            Sdf::Block { c, half, .. } => (sub(*c, *half), [c[0] + half[0], c[1] + half[1], c[2] + half[2]]),
            Sdf::Plane { .. } => ([-1e6; 3], [1e6; 3]),
            Sdf::Union(v, k) => v[1..].iter().fold(v[0].aabb(), |mut b, s| {
                let o = s.aabb();
                for i in 0..3 { b.0[i] = b.0[i].min(o.0[i]) - k; b.1[i] = b.1[i].max(o.1[i]) + k; }
                b
            }),
            Sdf::Inter(v, _) => v[1..].iter().fold(v[0].aabb(), |mut b, s| {
                let o = s.aabb();
                for i in 0..3 { b.0[i] = b.0[i].max(o.0[i]); b.1[i] = b.1[i].min(o.1[i]); }
                b
            }),
            Sdf::Subtract(a, _, _) => a.aabb(),
            Sdf::Turn { body, c, m } => {
                let (lo, hi) = body.aabb();
                if lo.iter().chain(hi.iter()).any(|v| v.abs() >= 1e6) { return ([-1e6; 3], [1e6; 3]); }
                let (mut a, mut b) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
                for k in 0..8 {
                    let q = sub([if k & 1 == 0 { lo[0] } else { hi[0] }, if k & 2 == 0 { lo[1] } else { hi[1] }, if k & 4 == 0 { lo[2] } else { hi[2] }], *c);
                    for i in 0..3 { let v = c[i] + dot(m[i], q); a[i] = a[i].min(v); b[i] = b[i].max(v); }
                }
                (a, b)
            }
            Sdf::Rough { body, amp, .. } => {
                let ((lo, hi), a) = (body.aabb(), amp * 1.5);
                ([lo[0] - a, lo[1] - a, lo[2] - a], [hi[0] + a, hi[1] + a, hi[2] + a])
            }
            Sdf::Facet(b, _) => b.aabb(),
        }
    }

    pub fn shifted(&self, d: V3) -> Sdf {
        let m = |c: &V3| [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
        match self {
            Sdf::Ellipsoid { c, r } => Sdf::Ellipsoid { c: m(c), r: *r },
            Sdf::Block { c, half, round } => Sdf::Block { c: m(c), half: *half, round: *round },
            Sdf::Plane { at, n } => Sdf::Plane { at: m(at), n: *n },
            Sdf::Union(v, k) => Sdf::Union(v.iter().map(|s| s.shifted(d)).collect(), *k),
            Sdf::Inter(v, k) => Sdf::Inter(v.iter().map(|s| s.shifted(d)).collect(), *k),
            Sdf::Subtract(a, b, k) => Sdf::Subtract(Box::new(a.shifted(d)), Box::new(b.shifted(d)), *k),
            Sdf::Turn { body, c, m: r } => Sdf::Turn { body: Box::new(body.shifted(d)), c: m(c), m: *r },
            Sdf::Rough { body, amp, period, noise, ridged } => Sdf::Rough { body: Box::new(body.shifted(d)), amp: *amp, period: *period, noise: noise.clone(), ridged: *ridged },
            Sdf::Facet(b, id) => Sdf::Facet(Box::new(b.shifted(d)), *id),
        }
    }

    pub fn normal(&self, p: V3, h: f32) -> V3 {
        let mut g = [0.0f32; 3];
        for e in [[1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, 1.0f32]] {
            let d = self.eval([p[0] + e[0] * h, p[1] + e[1] * h, p[2] + e[2] * h]).0;
            for i in 0..3 { g[i] += e[i] * d; }
        }
        unit(g)
    }

    pub(crate) fn hit_z(&self, x: f32, y: f32, (z_front, z_back): (f32, f32)) -> Option<Hit> {
        if let Sdf::Ellipsoid { c, r } = self {
            let (u, v) = ((x - c[0]) as f64 / r[0] as f64, (y - c[1]) as f64 / r[1] as f64);
            let e = 1.0 - u * u - v * v;
            if e < 0.0 { return None; }
            let z = c[2] + (r[2] as f64 * e.sqrt()) as f32;
            let q = [x - c[0], y - c[1], z - c[2]];
            return Some(Hit { z, n: unit([q[0] / (r[0] * r[0]), q[1] / (r[1] * r[1]), q[2] / (r[2] * r[2])]), facet: 0 });
        }
        const MIN_STEP: f32 = 0.25;
        let eps = 0.02;
        let found = |z: f32| {
            let p = [x, y, z];
            Some(Hit { z, n: self.normal(p, 0.08), facet: self.eval(p).1 })
        };
        let (mut z, mut prev, mut steps) = (z_front, z_front, 0u32);
        loop {
            let (d, _) = self.eval([x, y, z]);
            if d < eps && d >= 0.0 {
                let (mut zr, mut dr) = (z, d);
                for _ in 0..4 {
                    if dr.abs() < 1e-4 { break; }
                    let h = 0.05;
                    let g = (self.eval([x, y, zr + h]).0 - self.eval([x, y, zr - h]).0) / (2.0 * h);
                    if g < 1e-4 { break; }
                    let zn = zr - (dr / g).clamp(-4.0, 4.0);
                    let dn = self.eval([x, y, zn]).0;
                    if dn.abs() >= dr.abs() { break; }
                    (zr, dr) = (zn, dn);
                }
                return found(zr);
            }
            if d < 0.0 {
                let (mut a, mut b) = (prev, z);
                for _ in 0..24 {
                    let m = 0.5 * (a + b);
                    if self.eval([x, y, m]).0 < 0.0 { b = m } else { a = m }
                }
                return found(0.5 * (a + b));
            }
            steps += 1;
            prev = z;
            z -= (d * 0.8).max(if steps < 160 { eps * 0.5 } else { MIN_STEP });
            if z < z_back { return None; }
        }
    }
}

impl Solid for Sdf {
    fn bounds(&self) -> [f32; 4] {
        let (lo, hi) = self.aabb();
        [lo[0], lo[1], hi[0], hi[1]]
    }
    fn z_range(&self) -> (f32, f32) {
        let (lo, hi) = self.aabb();
        (hi[2] + 1.0, lo[2] - 1.0)
    }
    fn hit(&self, x: f32, y: f32) -> Option<Hit> { self.hit_z(x, y, self.z_range()) }
    fn hit_in(&self, x: f32, y: f32, zr: (f32, f32)) -> Option<Hit> { self.hit_z(x, y, zr) }
}

pub struct Relief<F: Fn(f32, f32) -> Option<(f32, u16)> + Sync> {
    pub area: [f32; 4],
    pub f: F,
}

impl<F: Fn(f32, f32) -> Option<(f32, u16)> + Sync> Relief<F> {
    pub fn new(area: [f32; 4], f: F) -> Self { Relief { area, f } }
}

impl<F: Fn(f32, f32) -> Option<(f32, u16)> + Sync> Solid for Relief<F> {
    fn bounds(&self) -> [f32; 4] { self.area }
    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let (z, facet) = (self.f)(x, y)?;
        let e = 0.3;
        let diff = |a: Option<(f32, u16)>, b: Option<(f32, u16)>| match (a, b) {
            (Some(a), Some(b)) => (a.0 - b.0) / (2.0 * e),
            (Some(a), None) => (a.0 - z) / e,
            (None, Some(b)) => (z - b.0) / e,
            _ => 0.0,
        };
        let dx = diff((self.f)(x + e, y), (self.f)(x - e, y));
        let dy = diff((self.f)(x, y + e), (self.f)(x, y - e));
        Some(Hit { z, n: unit([-dx, -dy, 1.0]), facet })
    }
}

pub type PartId = u16;

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub part: PartId,
    pub facet: u16,
    pub z: f32,
    pub n: V3,
    pub dist: f32,
    pub shade: Shade,
}

impl Sample {
    pub fn fall(&self) -> f32 { fall_angle(self.n) }
    pub fn across(&self) -> f32 { fall_angle(self.n) - std::f32::consts::FRAC_PI_2 }
}

pub fn fall_angle(n: V3) -> f32 {
    let (dx, dy) = (-n[1] * n[0], 1.0 - n[1] * n[1]);
    if dx.abs() + dy.abs() < 1e-5 { std::f32::consts::FRAC_PI_2 } else { dy.atan2(dx) }
}

pub struct Form {
    pub f: Frame,
    z: Vec<f32>,
    n: Vec<V3>,
    part: Vec<PartId>,
    facet: Vec<u16>,
    dist: Vec<f32>,
    cast: Vec<f32>,
    light: Option<Light>,
    parts: PartId,
}

impl Form {
    pub fn new(f: Frame) -> Self {
        let n = f.w * f.h;
        Form { f, z: vec![f32::NEG_INFINITY; n], n: vec![[0.0, 0.0, 1.0]; n], part: vec![0; n], facet: vec![0; n], dist: vec![0.0; n], cast: vec![0.0; n], light: None, parts: 0 }
    }
    pub fn add(&mut self, s: &dyn Solid, dist: f32) -> PartId { self.add_by(s, &|_, _, _| dist, false) }
    pub fn add_at(&mut self, s: &dyn Solid, dist: &(dyn Fn(f32, f32, f32) -> f32 + Sync)) -> PartId { self.add_by(s, dist, false) }
    pub fn add_nearest(&mut self, s: &dyn Solid, dist: &(dyn Fn(f32, f32, f32) -> f32 + Sync)) -> PartId { self.add_by(s, dist, true) }

    fn add_by(&mut self, s: &dyn Solid, dist: &(dyn Fn(f32, f32, f32) -> f32 + Sync), by_dist: bool) -> PartId {
        self.parts += 1;
        let id = self.parts;
        let (f, b, zr) = (self.f, s.bounds(), s.z_range());
        let px0 = ((b[0] * f.scale).floor().max(0.0) as usize).min(f.w);
        let py0 = ((b[1] * f.scale).floor().max(0.0) as usize).min(f.h);
        let px1 = ((b[2] * f.scale).ceil().max(0.0) as usize + 1).min(f.w);
        let py1 = ((b[3] * f.scale).ceil().max(0.0) as usize + 1).min(f.h);
        if px1 <= px0 || py1 <= py0 { return id; }
        let (inv, rows, w) = (1.0 / f.scale, py0 * f.w..py1 * f.w, f.w);
        self.z[rows.clone()].par_chunks_mut(w)
            .zip(self.n[rows.clone()].par_chunks_mut(w))
            .zip(self.part[rows.clone()].par_chunks_mut(w))
            .zip(self.facet[rows.clone()].par_chunks_mut(w))
            .zip(self.dist[rows].par_chunks_mut(w))
            .enumerate()
            .for_each(|(r, ((((zr_row, nr), pr), fr), dr))| {
                let y = ((py0 + r) as f32 + 0.5) * inv;
                for px in px0..px1 {
                    let x = (px as f32 + 0.5) * inv;
                    if let Some(h) = s.hit_in(x, y, zr) {
                        let d = by_dist.then(|| dist(x, y, h.z));
                        if d.map_or(h.z > zr_row[px], |d| pr[px] == 0 || d < dr[px]) {
                            zr_row[px] = h.z;
                            nr[px] = h.n;
                            pr[px] = id;
                            fr[px] = h.facet;
                            dr[px] = d.unwrap_or_else(|| dist(x, y, h.z));
                        }
                    }
                }
            });
        self.light = None;
        id
    }

    pub fn light(&mut self, l: Light) {
        let f = self.f;
        let lxy = (l.dir[0] * l.dir[0] + l.dir[1] * l.dir[1]).sqrt();
        if lxy < 1e-3 {
            self.cast.fill(0.0);
            self.light = Some(l);
            return;
        }
        let (sx, sy, rise) = (l.dir[0] / lxy, l.dir[1] / lxy, l.dir[2] / lxy);
        let zmax = self.z.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let (step, z, part) = (1.0 / f.scale, &self.z, &self.part);
        self.cast.par_iter_mut().enumerate().for_each(|(i, out)| {
            if part[i] == 0 { *out = 0.0; return; }
            let (x, y) = (((i % f.w) as f32 + 0.5) * step, ((i / f.w) as f32 + 0.5) * step);
            let (z0, mut t, mut occl) = (z[i] + 0.3, step * 1.5, 0.0f32);
            while t < l.reach {
                let ray = z0 + rise * t;
                if rise >= 0.0 && ray > zmax { break; }
                let (qx, qy) = (x + sx * t, y + sy * t);
                if qx < 0.0 || qy < 0.0 || qx >= f.width() || qy >= f.height() { break; }
                let j = f.index(qx, qy);
                if part[j] != 0 && (l.across_parts || part[j] == part[i]) {
                    let hgt = z[j] - ray;
                    if hgt < l.thickness {
                        occl = occl.max(0.5 + 0.5 * hgt / (l.penumbra * t + 0.3));
                        if occl >= 1.0 { break; }
                    }
                }
                t += step;
            }
            *out = crate::smoothstep(0.0, 1.0, occl);
        });
        self.light = Some(l);
    }

    pub fn light_given(&mut self, l: Light, cast: impl Fn(f32, f32, &Sample) -> f32 + Sync) {
        let (f, inv) = (self.f, 1.0 / self.f.scale);
        self.light = None;
        self.cast = (0..f.w * f.h).into_par_iter().map(|i| {
            let (x, y) = (((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv);
            self.sample_i(i).map_or(0.0, |s| cast(x, y, &s).clamp(0.0, 1.0))
        }).collect();
        self.light = Some(l);
    }

    pub fn lighting(&self) -> Option<Light> { self.light }

    fn sample_i(&self, i: usize) -> Option<Sample> {
        let part = self.part[i];
        if part == 0 { return None; }
        let n = self.n[i];
        Some(Sample { part, facet: self.facet[i], z: self.z[i], n, dist: self.dist[i], shade: self.light.map_or(Shade::default(), |l| l.shade(n, self.cast[i])) })
    }

    pub fn sample(&self, x: f32, y: f32) -> Option<Sample> {
        if x < 0.0 || y < 0.0 || x >= self.f.width() || y >= self.f.height() { return None; }
        self.sample_i(self.f.index(x, y))
    }
    pub fn shade(&self, x: f32, y: f32) -> Shade { self.sample(x, y).map_or(Shade::default(), |s| s.shade) }
    pub fn fall(&self, x: f32, y: f32) -> f32 { self.sample(x, y).map_or(std::f32::consts::FRAC_PI_2, |s| s.fall()) }
    pub fn across(&self, x: f32, y: f32) -> f32 { self.fall(x, y) - std::f32::consts::FRAC_PI_2 }
    pub fn part(&self, x: f32, y: f32) -> PartId { self.sample(x, y).map_or(0, |s| s.part) }
    pub fn dist(&self, x: f32, y: f32, far: f32) -> f32 { self.sample(x, y).map_or(far, |s| s.dist) }

    pub fn mask(&self, g: impl Fn(&Sample) -> f32 + Sync) -> Mask {
        Mask { f: self.f, data: (0..self.f.w * self.f.h).into_par_iter().map(|i| self.sample_i(i).map_or(0.0, |s| g(&s))).collect() }
    }

    pub fn silhouette(&self, parts: &[PartId], soft: impl Fn(&Sample) -> f32 + Sync) -> Mask {
        let inside: Vec<bool> = self.part.par_iter().map(|p| *p != 0 && parts.contains(p)).collect();
        let f = self.f;
        crate::mask::soften_region(f, inside, |x, y| self.sample_i(f.index(x, y)).map_or(0.0, |s| soft(&s)))
    }

    pub fn edges(&self, turn: f32, step: f32, span: f32) -> Mask {
        let (f, k) = (self.f, (span * self.f.scale).round().max(1.0) as isize);
        let data = (0..f.w * f.h).into_par_iter().map(|i| {
            if self.part[i] == 0 { return 0.0; }
            let (x, y, mut e) = ((i % f.w) as isize, (i / f.w) as isize, 0.0f32);
            for (dx, dy) in [(k, 0), (0, k), (k, k), (k, -k)] {
                let (a, b) = ((x - dx, y - dy), (x + dx, y + dy));
                if a.0 < 0 || a.1 < 0 || b.0 < 0 || b.1 < 0 || a.0 >= f.w as isize || a.1 >= f.h as isize || b.0 >= f.w as isize || b.1 >= f.h as isize { continue; }
                let (ia, ib) = (a.1 as usize * f.w + a.0 as usize, b.1 as usize * f.w + b.0 as usize);
                if self.part[ia] == 0 || self.part[ib] == 0 { continue; }
                if self.part[ia] != self.part[ib] { e = 1.0; continue; }
                let ((na, nb), ddx, ddy, dz) = ((self.n[ia], self.n[ib]), (2 * dx) as f32 / f.scale, (2 * dy) as f32 / f.scale, self.z[ib] - self.z[ia]);
                let ang = dot(na, nb).clamp(-1.0, 1.0).acos();
                let run = (ddx * ddx + ddy * ddy).sqrt();
                e = e.max(crate::smoothstep(turn * 0.7, turn * 1.3, ang * run / (run * run + dz * dz).sqrt().max(1e-6)));
                let slope = |n: V3| -(n[0] * ddx + n[1] * ddy) / n[2].max(0.2);
                e = e.max(crate::smoothstep(step * 0.7, step * 1.3, (dz - 0.5 * (slope(na) + slope(nb))).abs()));
            }
            e
        }).collect();
        Mask { f, data }
    }

    pub fn bend(&self, x: f32, y: f32, span: f32) -> f32 {
        let mut best = 0.0f32;
        for (dx, dy) in [(span, 0.0), (0.0, span)] {
            if let (Some(a), Some(b)) = (self.sample(x - dx, y - dy), self.sample(x + dx, y + dy)) && a.part == b.part {
                let p = [2.0 * dx, 2.0 * dy, b.z - a.z];
                let k = dot(p, sub(b.n, a.n)) / len(p).max(1e-6);
                if k.abs() > best.abs() { best = k; }
            }
        }
        best
    }

    pub fn edge_angle(&self, x: f32, y: f32, span: f32) -> f32 {
        let s = |dx: f32, dy: f32| self.sample(x + dx, y + dy);
        let (Some(l), Some(r), Some(u), Some(d)) = (s(-span, 0.0), s(span, 0.0), s(0.0, -span), s(0.0, span)) else {
            let has = |dx: f32, dy: f32| f32::from(u8::from(s(dx, dy).is_some()));
            return (has(0.0, span) - has(0.0, -span)).atan2(has(span, 0.0) - has(-span, 0.0)) + std::f32::consts::FRAC_PI_2;
        };
        let (a, b) = if dot(l.n, r.n) < dot(u.n, d.n) { (l, r) } else { (u, d) };
        if a.part != b.part || (a.z - b.z).abs() > span * 2.0 {
            return (d.z - u.z).atan2(r.z - l.z) + std::f32::consts::FRAC_PI_2;
        }
        let c = cross(a.n, b.n);
        if c[0].abs() + c[1].abs() < 1e-5 { 0.0 } else { c[1].atan2(c[0]) }
    }
}
