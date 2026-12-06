//! One world, one sun: camera, ground, water, bodies, shadows, occlusion, reflections, depths.

use crate::canvas::Frame;
use crate::form::{Form, Hit, Light, PartId, Sample, Sdf, Shade, Solid, V3, dot, unit};
use crate::mask::Mask;
use crate::noise::Fbm;
use crate::shape::Shape;
use rayon::prelude::*;

#[inline]
fn add(a: V3, b: V3, t: f32) -> V3 { [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t] }
#[inline]
pub fn to_form(v: V3) -> V3 { [v[0], -v[1], -v[2]] }
#[inline]
pub fn to_world(v: V3) -> V3 { [v[0], -v[1], -v[2]] }

const ZK: f32 = 1000.0;

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    pub azimuth: f32,
    pub elevation: f32,
}

impl Sun {
    pub fn deg(azimuth: f32, elevation: f32) -> Self { Sun { azimuth: azimuth.to_radians(), elevation: elevation.to_radians() } }
    pub fn dir(&self) -> V3 {
        let ((sa, ca), (se, ce)) = (self.azimuth.sin_cos(), self.elevation.sin_cos());
        [sa * ce, se, ca * ce]
    }
    pub fn up(&self) -> bool { self.elevation > 0.0 }
    pub fn glow(&self) -> f32 {
        let e = self.elevation.to_degrees();
        0.4 * crate::smoothstep(-14.0, -3.0, e) * (1.0 - crate::smoothstep(0.0, 10.0, e))
    }
    pub fn glow_dir(&self) -> V3 { Sun { azimuth: self.azimuth, elevation: self.elevation.max(0.1) }.dir() }
}

pub struct Water {
    pub level: f32,
    pub ripple: f32,
    pub wave: (f32, f32),
    sx: Fbm,
    sz: Fbm,
}

impl Water {
    pub fn new(level: f32) -> Self { Water { level, ripple: 0.0, wave: (1.2, 0.35), sx: Fbm::new(911, 3, 1.0), sz: Fbm::new(912, 3, 1.0) } }
    pub fn ripple(mut self, slope: f32, across: f32, deep: f32, seed: u32) -> Self {
        self.ripple = slope;
        self.wave = (across.max(1e-3), deep.max(1e-3));
        self.sx = Fbm::new(seed, 3, 1.0);
        self.sz = Fbm::new(seed + 1, 3, 1.0);
        self
    }
    pub fn normal(&self, x: f32, z: f32) -> V3 {
        if self.ripple <= 0.0 { return [0.0, 1.0, 0.0]; }
        let (u, v) = (x / self.wave.0, z / self.wave.1);
        unit([-0.4 * self.ripple * self.sx.get(u, v), 1.0, -self.ripple * self.sz.get(u, v)])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub s: f32,
    pub z: f32,
    pub at: V3,
}

impl Spot {
    pub fn p(&self, right: f32, up: f32, toward: f32) -> V3 { [self.x + right * self.s, self.y - up * self.s, self.z + toward * self.s] }
    pub fn m(&self, meters: f32) -> f32 { meters * self.s }
    pub fn size(&self, w: f32, h: f32, d: f32) -> V3 { [w * self.s, h * self.s, d * self.s] }
    pub fn world(&self, p: V3) -> V3 { [self.at[0] + (p[0] - self.x) / self.s, self.at[1] - (p[1] - self.y) / self.s, self.at[2] - (p[2] - self.z) / self.s] }
    pub fn local(&self, w: V3) -> V3 { [self.x + (w[0] - self.at[0]) * self.s, self.y - (w[1] - self.at[1]) * self.s, self.z - (w[2] - self.at[2]) * self.s] }
}

pub type BodyId = usize;

pub struct Body {
    pub sdf: Sdf,
    pub spot: Spot,
    pub visible: bool,
    center: V3,
    radius: f32,
    z0: f32,
    z_range: (f32, f32),
}

impl Body {
    pub fn dist(&self, w: V3) -> f32 { self.sdf.eval(self.spot.local(w)).0 / self.spot.s }
    pub fn normal(&self, w: V3) -> V3 { to_world(self.sdf.normal(self.spot.local(w), 0.08)) }
    fn span(&self, o: V3, d: V3, pad: f32) -> Option<(f32, f32)> {
        let q = [o[0] - self.center[0], o[1] - self.center[1], o[2] - self.center[2]];
        let r = self.radius + pad;
        let (b, c) = (dot(q, d), dot(q, q) - r * r);
        let disc = b * b - c;
        if disc < 0.0 { return None; }
        let s = disc.sqrt();
        let (t0, t1) = (-b - s, -b + s);
        (t1 >= 0.0).then_some((t0.max(0.0), t1))
    }
}

pub struct World {
    pub view: [f32; 4],
    pub eye: f32,
    pub horizon: f32,
    pub cx: f32,
    pub focal: f32,
    ground: Option<Box<dyn Fn(f32, f32) -> f32 + Sync + Send>>,
    pub water: Option<Water>,
    pub sun: Sun,
    pub sky: f32,
    pub bounce: f32,
    pub penumbra: f32,
    pub visibility: f32,
    pub backdrop: f32,
    pub far: f32,
    pub bodies: Vec<Body>,
    pub layers: Vec<Layer>,
    pub engine: u32,
}

impl World {
    pub fn new(view: [f32; 4], horizon: f32, eye: f32) -> Self {
        let mut w = World {
            view, eye, horizon, cx: view[0] + view[2] * 0.5, focal: 1.0, ground: None, water: None,
            sun: Sun::deg(-120.0, 35.0), sky: 0.2, bounce: 0.2, penumbra: 0.02, visibility: 2500.0,
            backdrop: 600.0, far: 20000.0, bodies: Vec::new(), layers: Vec::new(), engine: crate::ENGINE,
        };
        w.focal = view[2] * 0.5 / (45.0f32.to_radians() * 0.5).tan();
        w
    }
    pub fn fov(mut self, width: f32, deg: f32) -> Self { self.focal = width * 0.5 / (deg.to_radians() * 0.5).tan(); self }
    pub fn ground(mut self, h: impl Fn(f32, f32) -> f32 + Sync + Send + 'static) -> Self { self.ground = Some(Box::new(h)); self }
    pub fn water(mut self, w: Water) -> Self { self.water = Some(w); self }
    pub fn sun(mut self, sun: Sun) -> Self {
        let e = sun.elevation.to_degrees();
        self.sun = sun;
        self.sky = if sun.up() { 0.28 - 0.1 * crate::smoothstep(5.0, 60.0, e) } else { 0.4 };
        self.bounce = if sun.up() { 0.22 } else { 0.08 };
        self.penumbra = 0.012 + 0.03 * (1.0 - crate::smoothstep(3.0, 30.0, e));
        self
    }
    pub fn visibility(mut self, meters: f32) -> Self { self.visibility = meters; self }
    pub fn backdrop(mut self, meters: f32) -> Self { self.backdrop = meters; self }
    pub fn engine(mut self, v: u32) -> Self { self.engine = v; self }

    pub fn ground_at(&self, x: f32, z: f32) -> f32 { self.ground.as_ref().map_or(0.0, |g| g(x, z)) }
    pub fn surface(&self, x: f32, z: f32) -> f32 { let g = self.ground_at(x, z); self.water.as_ref().map_or(g, |w| g.max(w.level)) }
    pub fn is_water(&self, x: f32, z: f32) -> bool { self.water.as_ref().is_some_and(|w| self.ground_at(x, z) < w.level) }
    pub fn water_depth(&self, x: f32, z: f32) -> f32 { self.water.as_ref().map_or(0.0, |w| (w.level - self.ground_at(x, z)).max(0.0)) }
    pub fn ground_normal(&self, x: f32, z: f32) -> V3 {
        if self.ground.is_none() { return [0.0, 1.0, 0.0]; }
        let e = 0.05;
        unit([-(self.ground_at(x + e, z) - self.ground_at(x - e, z)) / (2.0 * e), 1.0, -(self.ground_at(x, z + e) - self.ground_at(x, z - e)) / (2.0 * e)])
    }
    pub fn project(&self, w: V3) -> Option<(f32, f32)> {
        (w[2] > 1e-4).then(|| (self.cx + self.focal * w[0] / w[2], self.horizon + self.focal * (self.eye - w[1]) / w[2]))
    }
    pub fn sees(&self, x: f32, y: f32) -> bool { let v = self.view; x >= v[0] && y >= v[1] && x < v[0] + v[2] && y < v[1] + v[3] }
    pub fn ray(&self, x: f32, y: f32) -> V3 { unit([(x - self.cx) / self.focal, -(y - self.horizon) / self.focal, 1.0]) }
    pub fn eye_pos(&self) -> V3 { [0.0, self.eye, 0.0] }
    pub fn scale_at(&self, z: f32) -> f32 { self.focal / z.max(1e-3) }

    /// World point on the ground/water at known finite depth `z` (exact inverse of `to_ground`, 4 flops).
    #[inline]
    fn ground_pt(&self, x: f32, z: f32) -> V3 {
        let wx = (x - self.cx) * z / self.focal;
        [wx, self.surface(wx, z), z]
    }

    pub fn to_ground(&self, x: f32, y: f32) -> Option<V3> {
        if !self.sees(x, y) { return None; }
        let dy = y - self.horizon;
        let at = |z: f32| ((x - self.cx) * z / self.focal, self.eye - dy * z / self.focal);
        if self.ground.is_none() {
            let level = self.surface(0.0, 0.0);
            if dy <= 1e-5 || level >= self.eye { return None; }
            let z = self.focal * (self.eye - level) / dy;
            return (z <= self.far).then(|| [at(z).0, level, z]);
        }
        let above = |z: f32| { let (wx, wy) = at(z); wy - self.surface(wx, z) };
        let (near, n) = (0.2f32, 72);
        let k = (self.far / near).powf(1.0 / n as f32);
        let (mut a, mut z) = (near, near);
        if above(near) <= 0.0 { return Some(self.ground_pt(x, near)); }
        for _ in 0..n {
            let b = z * k;
            if above(b) <= 0.0 {
                let mut hi = b;
                for _ in 0..22 { let m = 0.5 * (a + hi); if above(m) > 0.0 { a = m } else { hi = m } }
                return Some(self.ground_pt(x, hi));
            }
            (a, z) = (b, b);
        }
        None
    }

    pub fn spot(&self, x: f32, y: f32) -> Option<Spot> { self.to_ground(x, y).map(|w| self.spot_world(w)) }
    pub fn spot_at(&self, x: f32, z: f32) -> Spot { self.spot_world([x, self.surface(x, z), z]) }
    pub fn spot_bed(&self, x: f32, z: f32) -> Spot { self.spot_world([x, self.ground_at(x, z), z]) }
    fn spot_world(&self, w: V3) -> Spot {
        let (x, y) = self.project(w).unwrap_or((self.cx, self.horizon));
        Spot { x, y, s: self.scale_at(w[2]), z: -w[2] * ZK, at: w }
    }
    pub fn height(&self, x: f32, y: f32, meters: f32) -> f32 { self.spot(x, y).map_or(0.0, |s| s.m(meters)) }
    pub fn aerial(&self, z: f32) -> f32 { crate::form::aerial(z, self.visibility) }

    pub fn shadow_angle(&self, x: f32, y: f32) -> Option<f32> {
        if !self.sun.up() { return None; }
        let (g, d) = (self.to_ground(x, y)?, self.sun.dir());
        let h = (d[0] * d[0] + d[2] * d[2]).sqrt().max(1e-4);
        let step = 0.05 * g[2].max(1.0);
        let (qx, qz) = (g[0] - d[0] / h * step, (g[2] - d[2] / h * step).max(0.3));
        let (a, b) = (self.project(g)?, self.project([qx, self.surface(qx, qz), qz])?);
        Some((b.1 - a.1).atan2(b.0 - a.0))
    }

    pub fn sun_canvas(&self) -> Option<(f32, f32)> {
        let d = if self.sun.up() { self.sun.dir() } else { self.sun.glow_dir() };
        (d[2] > 0.05).then(|| (self.cx + self.focal * d[0] / d[2], self.horizon - self.focal * d[1] / d[2]))
    }

    pub fn place(&mut self, spot: Spot, sdf: Sdf) -> BodyId { self.add_body(spot, sdf, true) }
    pub fn proxy(&mut self, spot: Spot, sdf: Sdf) -> BodyId { self.add_body(spot, sdf, false) }
    fn add_body(&mut self, spot: Spot, sdf: Sdf, visible: bool) -> BodyId {
        let (spot, sdf, z0) = if self.engine >= 2 { (Spot { z: 0.0, ..spot }, sdf.shifted([0.0, 0.0, -spot.z]), spot.z) } else { (spot, sdf, 0.0) };
        let (lo, hi) = sdf.aabb();
        let (a, b) = (spot.world(lo), spot.world(hi));
        let center = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
        let radius = 0.5 * ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() + 0.05;
        self.bodies.push(Body { sdf, spot, visible, center, radius, z0, z_range: (hi[2] + 1.0, lo[2] - 1.0) });
        self.bodies.len() - 1
    }

    pub fn nearest(&self, w: V3) -> (f32, Option<BodyId>) {
        let mut best = (f32::INFINITY, None);
        for (i, b) in self.bodies.iter().enumerate() {
            let q = [w[0] - b.center[0], w[1] - b.center[1], w[2] - b.center[2]];
            if dot(q, q).sqrt() - b.radius > best.0 { continue; }
            let d = b.dist(w);
            if d < best.0 { best = (d, Some(i)); }
        }
        best
    }

    pub fn light(&self) -> Light {
        let d = to_form(if self.sun.up() { self.sun.dir() } else { self.sun.glow_dir() });
        let mut l = Light::new((d[0], d[1]), d[2]).ambient(self.sky).penumbra(self.penumbra).across_parts(false);
        l.dir = d;
        l.bounce(self.bounce, [-d[0] * 0.6, 0.8, -d[2] * 0.6])
    }

    #[allow(clippy::too_many_arguments)]
    fn cast_ray(&self, w: V3, n: V3, penumbra: f32, pad: f32, max_steps: usize, min_res: f32, casters: &(dyn Fn(BodyId) -> bool + Sync), terrain: bool) -> f32 {
        let (l, o, k, mut res) = (self.sun.dir(), add(w, n, 0.01), penumbra.max(1e-3), 1.0f32);
        for (i, b) in self.bodies.iter().enumerate() {
            if !casters(i) { continue; }
            let Some((t0, t1)) = b.span(o, l, pad) else { continue };
            let (mut t, mut steps) = (t0.max(0.02), 0);
            while t < t1 && steps < max_steps {
                let d = b.dist(add(o, l, t));
                if d < 1e-3 { return 1.0; }
                res = res.min(d / (k * t));
                if res < min_res { return 1.0; }
                t += d.clamp((0.004 + 0.002 * t).min(0.5), 0.5);
                steps += 1;
            }
        }
        if terrain && self.ground.is_some() && l[1] < 0.5 {
            let mut t = 0.3;
            while t < 60.0 {
                let p = add(o, l, t);
                let h = p[1] - self.ground_at(p[0], p[2]);
                if h < 0.0 { return 1.0; }
                res = res.min(h / (k * t * 4.0));
                t *= 1.25;
            }
        }
        1.0 - crate::smoothstep(0.0, 1.0, res.clamp(0.0, 1.0))
    }

    pub fn cast(&self, w: V3, n: V3) -> f32 {
        if !self.sun.up() { return 1.0 - self.sun.glow(); }
        self.cast_ray(w, n, self.penumbra, 0.3, 160, 0.01, &|_| true, true)
    }

    pub fn cast_soft(&self, w: V3, n: V3, penumbra: f32, casters: &(dyn Fn(BodyId) -> bool + Sync), terrain: bool) -> f32 {
        if !self.sun.up() { return 0.0; }
        self.cast_ray(w, n, penumbra, 0.3 + penumbra.max(1e-3) * 8.0, 200, 0.005, casters, terrain)
    }

    pub fn occlusion(&self, w: V3, n: V3, reach: f32, with_ground: bool) -> f32 {
        let (mut occ, mut wt, mut norm) = (0.0, 1.0, 0.0);
        for i in 1..=5 {
            let h = reach * i as f32 / 5.0;
            let q = add(w, n, h);
            let mut d = self.nearest(q).0;
            if with_ground { d = d.min(q[1] - self.surface(q[0], q[2])); }
            occ += wt * ((h - d) / h).clamp(0.0, 1.0);
            norm += wt;
            wt *= 0.7;
        }
        (occ / norm * 1.2).clamp(0.0, 1.0)
    }

    pub fn trace(&self, o: V3, d: V3, reach: f32) -> Option<(V3, BodyId)> {
        let mut best: Option<(f32, BodyId)> = None;
        for (i, b) in self.bodies.iter().enumerate() {
            let Some((t0, t1)) = b.span(o, d, 0.0) else { continue };
            let t1 = t1.min(reach).min(best.map_or(f32::INFINITY, |bb| bb.0));
            if self.engine >= 2 {
                if let Some(t) = march(b, o, d, t0, t1) { best = Some((t, i)); }
                continue;
            }
            let (mut t, mut steps) = (t0, 0);
            while t < t1 && steps < 200 {
                let dist = b.dist(add(o, d, t));
                if dist < 2e-3 { best = Some((t, i)); break; }
                t += dist.max(0.002 + 0.001 * t);
                steps += 1;
            }
        }
        best.map(|(t, i)| (add(o, d, t), i))
    }

    pub fn ribbon(&self, pts: &[(f32, f32)], width: impl Fn(f32) -> f32) -> Shape {
        let c = self.resample(pts, 12);
        let n = c.len();
        if n < 2 { return Shape::new(); }
        let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for i in 0..n {
            let (a, b) = (c[i.saturating_sub(1)], c[(i + 1).min(n - 1)]);
            let (tx, tz) = (b.0 - a.0, b.1 - a.1);
            let l = (tx * tx + tz * tz).sqrt().max(1e-6);
            let (nx, nz, hw) = (-tz / l, tx / l, 0.5 * width(i as f32 / (n - 1) as f32));
            for (side, out) in [(1.0, &mut left), (-1.0, &mut right)] {
                let (x, z) = (c[i].0 + side * nx * hw, (c[i].1 + side * nz * hw).max(0.3));
                if let Some(p) = self.project([x, self.surface(x, z), z]) { out.push(p); }
            }
        }
        right.reverse();
        left.extend(right);
        Shape::new().poly(&left)
    }
    pub fn line(&self, pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
        self.resample(pts, 12).into_iter().filter_map(|(x, z)| self.project([x, self.surface(x, z), z])).collect()
    }
    pub fn recede(&self, start: (f32, f32), step: (f32, f32), n: usize) -> Vec<Spot> {
        (0..n).map(|i| self.spot_at(start.0 + step.0 * i as f32, start.1 + step.1 * i as f32)).collect()
    }
    fn resample(&self, pts: &[(f32, f32)], k: usize) -> Vec<(f32, f32)> {
        let n = pts.len();
        if n < 3 { return pts.to_vec(); }
        let mut out = Vec::with_capacity((n - 1) * k + 1);
        for i in 0..n - 1 {
            let (p0, p1, p2, p3) = (pts[i.saturating_sub(1)], pts[i], pts[i + 1], pts[(i + 2).min(n - 1)]);
            for j in 0..k {
                let t = j as f32 / k as f32;
                let (t2, t3) = (t * t, t * t * t);
                let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3);
                out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
            }
        }
        out.push(pts[n - 1]);
        out
    }

    pub fn form_of(&self, f: Frame, bodies: &[BodyId]) -> Form {
        let mut form = Form::new(f);
        let spots: Vec<Spot> = bodies.iter().map(|&b| {
            let spot = self.bodies[b].spot;
            form.add_nearest(&self.bodies[b].sdf, &move |x, y, z| spot.world([x, y, z])[2]);
            spot
        }).collect();
        form.light_given(self.light(), |x, y, s| self.cast(spots[s.part as usize - 1].world([x, y, s.z]), to_world(s.n)));
        form
    }
    pub fn view(&self, f: Frame) -> View<'_> { View::new(self, f) }
    pub fn layer(&mut self, name: &str, mask: Mask, depth: LayerDepth) -> usize {
        self.layers.push(Layer { name: name.to_string(), mask, depth });
        self.layers.len() - 1
    }
    pub fn layer_named(&self, name: &str) -> Option<usize> { self.layers.iter().rposition(|l| l.name == name) }

    pub fn sky_occlusion(&self, w: V3, n: V3, reach: f32, by: &(dyn Fn(BodyId) -> bool + Sync), with_ground: bool) -> f32 {
        let reach = reach.max(1e-3);
        let near: Vec<&Body> = self.bodies.iter().enumerate().filter(|&(i, b)| {
            by(i) && { let q = [w[0] - b.center[0], w[1] - b.center[1], w[2] - b.center[2]]; dot(q, q) < (b.radius + reach).powi(2) }
        }).map(|(_, b)| b).collect();
        if near.is_empty() && !with_ground { return 0.0; }
        let t1 = unit(if n[1].abs() < 0.9 { [n[2], 0.0, -n[0]] } else { [0.0, -n[2], n[1]] });
        let t2 = [n[1] * t1[2] - n[2] * t1[1], n[2] * t1[0] - n[0] * t1[2], n[0] * t1[1] - n[1] * t1[0]];
        let o = add(w, n, 0.01 * reach + 0.005);
        const DIRS: usize = 16;
        let mut seen = 0.0;
        for k in 0..DIRS {
            let u = (k as f32 + 0.5) / DIRS as f32;
            let ((r, up), (s, c)) = ((u.sqrt(), (1.0 - u).sqrt()), (k as f32 * 2.399_963).sin_cos());
            let d = unit([t1[0] * r * c + t2[0] * r * s + n[0] * up, t1[1] * r * c + t2[1] * r * s + n[1] * up, t1[2] * r * c + t2[2] * r * s + n[2] * up]);
            let (mut vis, mut t) = (1.0f32, 0.04 * reach);
            while t < reach {
                let q = add(o, d, t);
                let mut dist = near.iter().map(|b| b.dist(q)).fold(f32::INFINITY, f32::min);
                if with_ground { dist = dist.min(q[1] - self.surface(q[0], q[2])); }
                vis = vis.min((dist / (0.5 * t)).max(crate::smoothstep(0.45 * reach, reach, t)).clamp(0.0, 1.0));
                if vis <= 0.0 { break; }
                t += dist.clamp(0.03 * reach, 0.25 * reach);
            }
            seen += vis;
        }
        1.0 - seen / DIRS as f32
    }
}

fn march(b: &Body, o: V3, d: V3, t0: f32, t1: f32) -> Option<f32> {
    const HIT: f32 = 2e-3;
    const CRAWL: usize = 256;
    let (mut t, mut last, mut least, mut steps) = (t0, t0, HIT, 0);
    while t < t1 {
        let dist = b.dist(add(o, d, t));
        if dist < HIT {
            if dist >= 0.0 || steps == 0 { return Some(t); }
            let (mut lo, mut hi) = (last, t);
            for _ in 0..24 { let mid = 0.5 * (lo + hi); if b.dist(add(o, d, mid)) < HIT { hi = mid } else { lo = mid } }
            return Some(hi);
        }
        last = t;
        steps += 1;
        if steps == CRAWL { least = ((t1 - t) / CRAWL as f32).max(HIT); }
        t += dist.max(least);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What { Off, Sky, Ground, Water, Body(BodyId) }

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub what: What,
    pub at: V3,
    pub n: V3,
    pub dist: f32,
    pub shade: Shade,
}

impl Point {
    pub fn sample(&self, part: PartId) -> Sample {
        Sample { part, facet: 0, z: 0.0, n: self.n, dist: self.dist, shade: self.shade }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Mirror {
    pub body: Option<BodyId>,
    pub src: (f32, f32),
    pub at: V3,
    pub n: V3,
    pub shade: Shade,
    pub fresnel: f32,
    pub travel: f32,
}

struct Placed<'a> { world: &'a World, body: &'a Body, depth: &'a [f32], f: Frame }

impl Solid for Placed<'_> {
    fn bounds(&self) -> [f32; 4] { self.body.sdf.bounds() }
    fn z_range(&self) -> (f32, f32) { self.body.z_range }
    fn hit(&self, x: f32, y: f32) -> Option<Hit> { self.hit_in(x, y, self.body.z_range) }
    fn hit_in(&self, x: f32, y: f32, zr: (f32, f32)) -> Option<Hit> {
        if !self.world.sees(x, y) { return None; }
        let h = self.body.sdf.hit_z(x, y, zr)?;
        let w = self.body.spot.world([x, y, h.z]);
        if w[2] > self.depth[self.f.index(x, y)] + 0.005 || w[1] < self.world.surface(w[0], w[2]) - 0.002 { return None; }
        Some(h)
    }
}

pub struct View<'w> {
    pub world: &'w World,
    pub f: Frame,
    pub form: Form,
    depth: Vec<f32>,
    ground_cast: Vec<f32>,
    parts: Vec<PartId>,
    body_of: Vec<BodyId>,
    depths: std::sync::OnceLock<Depths>,
}

impl<'w> View<'w> {
    fn new(world: &'w World, f: Frame) -> Self {
        let inv = 1.0 / f.scale;
        let xy = |i: usize| (((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv);
        let depth: Vec<f32> = (0..f.w * f.h).into_par_iter().map(|i| { let (x, y) = xy(i); world.to_ground(x, y).map_or(f32::INFINITY, |w| w[2]) }).collect();
        let (mut form, mut parts) = (Form::new(f), vec![0; world.bodies.len()]);
        for (i, b) in world.bodies.iter().enumerate() {
            if b.visible {
                let (p, spot) = (Placed { world, body: b, depth: &depth, f }, b.spot);
                parts[i] = form.add_nearest(&p, &move |x, y, z| spot.world([x, y, z])[2]);
            }
        }
        let mut body_of = vec![usize::MAX; parts.iter().copied().max().unwrap_or(0) as usize + 1];
        for (i, &p) in parts.iter().enumerate() { if p != 0 { body_of[p as usize] = i; } }
        form.light_given(world.light(), |x, y, s| {
            let b = &world.bodies[body_of[s.part as usize]];
            world.cast(b.spot.world([x, y, s.z]), to_world(s.n))
        });
        let ground_cast: Vec<f32> = (0..f.w * f.h).into_par_iter().map(|i| {
            let z = depth[i];
            if !z.is_finite() { return 0.0; }
            let w = world.ground_pt(((i % f.w) as f32 + 0.5) * inv, z);
            world.cast(w, world.ground_normal(w[0], w[2]))
        }).collect();
        View { world, f, form, depth, ground_cast, parts, body_of, depths: std::sync::OnceLock::new() }
    }

    pub fn part(&self, b: BodyId) -> PartId { self.parts[b] }
    pub fn built_z(&self, part: PartId, z: f32) -> f32 { self.body_at(part).map_or(z, |b| z + self.world.bodies[b].z0) }
    #[inline]
    fn body_at(&self, part: PartId) -> Option<BodyId> {
        (part != 0).then(|| self.body_of.get(part as usize).copied()).flatten().filter(|&b| b != usize::MAX)
    }

    pub fn at(&self, x: f32, y: f32) -> Point {
        let w = self.world;
        if let Some((s, b)) = self.form.sample(x, y).and_then(|s| self.body_at(s.part).map(|b| (s, b))) {
            let at = w.bodies[b].spot.world([x, y, s.z]);
            return Point { what: What::Body(b), at, n: s.n, dist: at[2], shade: s.shade };
        }
        if !w.sees(x, y) {
            return Point { what: What::Off, at: [0.0; 3], n: [0.0, 0.0, 1.0], dist: f32::INFINITY, shade: Shade::default() };
        }
        let i = self.f.index(x, y);
        let z = self.depth[i];
        if !z.is_finite() {
            return Point { what: What::Sky, at: add(w.eye_pos(), w.ray(x, y), w.far), n: [0.0, 0.0, 1.0], dist: f32::INFINITY, shade: Shade::default() };
        }
        let at = w.ground_pt(x, z);
        let water = w.is_water(at[0], at[2]);
        let n = to_form(if water { w.water.as_ref().unwrap().normal(at[0], at[2]) } else { w.ground_normal(at[0], at[2]) });
        Point { what: if water { What::Water } else { What::Ground }, at, n, dist: z, shade: w.light().shade(n, self.ground_cast[i]) }
    }

    pub fn cast(&self, x: f32, y: f32) -> f32 { self.form.sample(x, y).map_or_else(|| self.ground_cast[self.f.index(x, y)], |s| s.shade.cast) }
    pub fn mask(&self, g: impl Fn(&Point) -> f32 + Sync) -> Mask {
        let (f, inv) = (self.f, 1.0 / self.f.scale);
        Mask { f, data: (0..f.w * f.h).into_par_iter().map(|i| g(&self.at(((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv))).collect() }
    }
    pub fn sky(&self) -> Mask { self.mask(|p| (p.what == What::Sky) as u8 as f32) }
    pub fn land(&self) -> Mask { self.mask(|p| (p.what == What::Ground) as u8 as f32) }
    pub fn water(&self) -> Mask { self.mask(|p| (p.what == What::Water) as u8 as f32) }
    pub fn shadows(&self) -> Mask {
        let up = self.world.sun.up();
        self.mask(|p| if up && matches!(p.what, What::Ground | What::Water) { p.shade.cast } else { 0.0 })
    }
    pub fn contact(&self, reach: f32) -> Mask {
        let w = self.world;
        self.mask(|p| match p.what {
            What::Ground | What::Water => w.occlusion(p.at, w.ground_normal(p.at[0], p.at[2]), reach, false),
            What::Body(_) if p.at[1] - w.surface(p.at[0], p.at[2]) <= reach * 3.0 => w.occlusion(p.at, to_world(p.n), reach, true),
            _ => 0.0,
        })
    }

    fn mirror_at_pt(&self, x: f32, y: f32, p: V3, water: &Water) -> Mirror {
        let w = self.world;
        let (v, n) = (unit([p[0], p[1] - w.eye, p[2]]), water.normal(p[0], p[2]));
        let vn = dot(v, n);
        let mut r = add(v, n, -2.0 * vn);
        r[1] = r[1].max(0.002);
        let (r, fresnel) = (unit(r), 0.02 + 0.98 * (1.0 - (-vn).clamp(0.0, 1.0)).powi(5));
        if let Some((hit, b)) = w.trace(add(p, r, 0.01), r, w.backdrop) {
            let nb = w.bodies[b].normal(hit);
            let nf = to_form(nb);
            let travel = ((hit[0] - p[0]).powi(2) + (hit[1] - p[1]).powi(2) + (hit[2] - p[2]).powi(2)).sqrt();
            return Mirror { body: Some(b), src: w.project(hit).unwrap_or((x, y)), at: hit, n: nf, shade: w.light().shade(nf, w.cast(hit, nb)), fresnel, travel };
        }
        let (src, travel, at) = if r[2] > 1e-4 && w.backdrop > p[2] {
            let t = (w.backdrop - p[2]) / r[2];
            let q = add(p, r, t);
            (w.project(q).unwrap_or((x, y)), t, q)
        } else {
            ((x, 2.0 * w.horizon - y), w.far, add(p, r, w.far))
        };
        Mirror { body: None, src, at, n: [0.0, 0.0, 1.0], shade: Shade::default(), fresnel, travel }
    }

    pub fn mirror(&self, x: f32, y: f32) -> Option<Mirror> {
        let water = self.world.water.as_ref()?;
        let z = self.depth[self.f.index(x, y)];
        if !z.is_finite() || self.form.sample(x, y).is_some() { return None; }
        let p = self.world.ground_pt(x, z);
        self.world.is_water(p[0], p[2]).then(|| self.mirror_at_pt(x, y, p, water))
    }

    pub fn reflections(&self, bodies: &[BodyId]) -> Mask {
        let Some(water) = self.world.water.as_ref() else { return Mask::empty(self.f); };
        self.mask(|p| {
            if p.what != What::Water { return 0.0; }
            let Some((x, y)) = self.world.project(p.at) else { return 0.0 };
            matches!(self.mirror_at_pt(x, y, p.at, water).body, Some(b) if bodies.is_empty() || bodies.contains(&b)) as u8 as f32
        })
    }

    pub fn ground_depth(&self, x: f32, y: f32) -> f32 { self.depth[self.f.index(x, y)] }
    pub fn depths(&self) -> &Depths { self.depths.get_or_init(|| Depths::new(self)) }

    pub fn soft_shadows(&self, soft: f32, casters: &(dyn Fn(BodyId) -> bool + Sync)) -> Mask {
        let w = self.world;
        if !w.sun.up() { return Mask::empty(self.f); }
        let (k, d, f, inv) = (w.penumbra * soft.max(0.05), self.depths(), self.f, 1.0 / self.f.scale);
        let data = (0..f.w * f.h).into_par_iter().map_init(Vec::new, |buf, i| {
            let z = self.depth[i];
            if !z.is_finite() { return 0.0; }
            d.stack(i, buf);
            let (mut t, mut seen) = (1.0, 0.0);
            for &(_, c, th) in buf.iter() {
                if matches!(th, Thing::Ground | Thing::Water) { seen = t; break; }
                t *= 1.0 - c;
            }
            if seen <= 1e-4 { return 0.0; }
            let p = w.ground_pt(((i % f.w) as f32 + 0.5) * inv, z);
            seen * w.cast_soft(p, w.ground_normal(p[0], p[2]), k, casters, true)
        }).collect();
        Mask { f, data }
    }

    pub fn occlusion(&self, reach: f32, by: &(dyn Fn(BodyId) -> bool + Sync)) -> Mask {
        let (w, d, f, inv) = (self.world, self.depths(), self.f, 1.0 / self.f.scale);
        let data = (0..f.w * f.h).into_par_iter().map_init(Vec::new, |buf, i| {
            let (x, y) = (((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv);
            d.stack(i, buf);
            let (mut t, mut v) = (1.0, 0.0);
            for &(_, c, th) in buf.iter() {
                let share = c * t;
                if share > 1e-4 {
                    match th {
                        Thing::Ground | Thing::Water if self.depth[i].is_finite() => {
                            let p = w.ground_pt(x, self.depth[i]);
                            v += share * w.sky_occlusion(p, w.ground_normal(p[0], p[2]), reach, by, false);
                        }
                        Thing::Body(b) if self.parts[b] != 0 => {
                            if let Some(s) = self.form.sample(x, y).filter(|s| s.part == self.parts[b]) {
                                let p = w.bodies[b].spot.world([x, y, s.z]);
                                if p[1] - w.surface(p[0], p[2]) < reach {
                                    v += share * w.sky_occlusion(p, to_world(s.n), reach, &|o| o != b && by(o), true);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                t *= 1.0 - c;
                if t < 1e-4 { break; }
            }
            v
        }).collect();
        Mask { f, data }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayerDepth { At(f32), Ground }

#[derive(Clone)]
pub struct Layer { pub name: String, pub mask: Mask, pub depth: LayerDepth }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thing { Sky, Ground, Water, Body(BodyId), Layer(usize) }

struct Patch { x0: usize, y0: usize, w: usize, h: usize, cov: Vec<f32>, dep: Vec<f32> }

pub struct Depths {
    pub f: Frame,
    surface: Vec<f32>,
    inview: Vec<bool>,
    water: Vec<bool>,
    bodies: Vec<Option<Patch>>,
    layers: Vec<(Vec<f32>, LayerDepth)>,
}

pub type Seen = (f32, f32, Thing);

impl Depths {
    fn new(view: &View) -> Self {
        let (world, f, inv) = (view.world, view.f, 1.0 / view.f.scale);
        let surface = view.depth.clone();
        let inview = (0..f.w * f.h).map(|i| world.sees(((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv)).collect();
        let water = (0..f.w * f.h).into_par_iter().map(|i| {
            let z = surface[i];
            z.is_finite() && world.water.is_some() && { let p = world.ground_pt(((i % f.w) as f32 + 0.5) * inv, z); world.is_water(p[0], p[2]) }
        }).collect();
        let bodies = world.bodies.iter().map(|b| b.visible.then(|| Self::patch(world, b, f)).flatten()).collect();
        let layers = world.layers.iter().map(|l| {
            let cov = if l.mask.f.w == f.w && l.mask.f.h == f.h { l.mask.data.clone() } else {
                (0..f.w * f.h).map(|i| l.mask.sample(((i % f.w) as f32 + 0.5) * inv, ((i / f.w) as f32 + 0.5) * inv)).collect()
            };
            (cov, l.depth)
        }).collect();
        Depths { f, surface, inview, water, bodies, layers }
    }

    fn patch(world: &World, b: &Body, f: Frame) -> Option<Patch> {
        let ([bx0, by0, bx1, by1], v) = (b.sdf.bounds(), world.view);
        let px = |u: f32, n: usize| ((u * f.scale).max(0.0) as usize).min(n);
        let (x0, y0) = (px(bx0.max(v[0]).floor(), f.w).saturating_sub(1), px(by0.max(v[1]).floor(), f.h).saturating_sub(1));
        let (x1, y1) = ((px(bx1.min(v[0] + v[2]), f.w) + 2).min(f.w), (px(by1.min(v[1] + v[3]), f.h) + 2).min(f.h));
        if x1 <= x0 || y1 <= y0 { return None; }
        let (w, h, inv) = (x1 - x0, y1 - y0, 1.0 / f.scale);
        let probe = |x: f32, y: f32| -> Option<f32> {
            let p = b.spot.world([x, y, b.sdf.hit_z(x, y, b.z_range)?.z]);
            (p[1] >= world.surface(p[0], p[2]) - 0.002).then_some(p[2])
        };
        let center: Vec<Option<f32>> = (0..w * h).into_par_iter().map(|k| probe(((x0 + k % w) as f32 + 0.5) * inv, ((y0 + k / w) as f32 + 0.5) * inv)).collect();
        let (cov, dep): (Vec<f32>, Vec<f32>) = (0..w * h).into_par_iter().map(|k| {
            let (i, j, c) = (k % w, k / w, center[k]);
            let at = |a: isize, b: isize| {
                let (ii, jj) = (i as isize + a, j as isize + b);
                ii >= 0 && jj >= 0 && (ii as usize) < w && (jj as usize) < h && center[jj as usize * w + ii as usize].is_some()
            };
            let me = c.is_some();
            if at(-1, 0) == me && at(1, 0) == me && at(0, -1) == me && at(0, 1) == me {
                return c.map_or((0.0, f32::INFINITY), |d| (1.0, d));
            }
            let (mut n, mut s) = (0, 0.0);
            for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                if let Some(d) = probe(((x0 + i) as f32 + ox) * inv, ((y0 + j) as f32 + oy) * inv) { n += 1; s += d; }
            }
            if n == 0 { (0.0, f32::INFINITY) } else { (n as f32 / 4.0, s / n as f32) }
        }).unzip();
        Some(Patch { x0, y0, w, h, cov, dep })
    }

    pub fn stack(&self, i: usize, out: &mut Vec<Seen>) {
        out.clear();
        if !self.inview[i] { return; }
        let (px, py, s) = (i % self.f.w, i / self.f.w, self.surface[i]);
        for (b, p) in self.bodies.iter().enumerate() {
            if let Some(p) = p && px >= p.x0 && py >= p.y0 && px < p.x0 + p.w && py < p.y0 + p.h {
                let k = (py - p.y0) * p.w + (px - p.x0);
                if p.cov[k] > 1e-4 { out.push((p.dep[k], p.cov[k], Thing::Body(b))); }
            }
        }
        for (l, (cov, d)) in self.layers.iter().enumerate() {
            let c = cov[i];
            if c > 1e-4 {
                let z = match d { LayerDepth::At(z) => *z, LayerDepth::Ground => if s.is_finite() { s - 0.01 } else { f32::MAX } };
                out.push((z, c.min(1.0), Thing::Layer(l)));
            }
        }
        let what = if !s.is_finite() { Thing::Sky } else if self.water[i] { Thing::Water } else { Thing::Ground };
        out.push((s, 1.0, what));
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    pub fn at(&self, x: f32, y: f32) -> Vec<Seen> {
        let mut v = Vec::new();
        let px = ((x * self.f.scale) as isize).clamp(0, self.f.w as isize - 1) as usize;
        let py = ((y * self.f.scale) as isize).clamp(0, self.f.h as isize - 1) as usize;
        self.stack(py * self.f.w + px, &mut v);
        v
    }

    pub fn seen_at(&self, x: f32, y: f32) -> Vec<(Thing, f32, f32)> {
        let (mut t, mut out) = (1.0, Vec::new());
        for (d, c, th) in self.at(x, y) {
            if t <= 1e-5 { break; }
            out.push((th, d, c * t));
            t *= 1.0 - c;
        }
        out
    }

    pub fn map(&self, g: impl Fn(&[Seen]) -> f32 + Sync) -> Mask {
        let f = self.f;
        let data = (0..f.w * f.h).into_par_iter().map_init(Vec::new, |buf, i| {
            if !self.inview[i] { return 0.0; }
            self.stack(i, buf);
            g(buf).clamp(0.0, 1.0)
        }).collect();
        Mask { f, data }
    }

    pub fn visible(&self, sel: &(dyn Fn(Thing) -> bool + Sync)) -> Mask {
        self.map(|s| {
            let (mut t, mut v) = (1.0, 0.0);
            for &(_, c, th) in s { if sel(th) { v += c * t; } t *= 1.0 - c; if t < 1e-6 { break; } }
            v
        })
    }

    pub fn front(&self, sel: &(dyn Fn(Thing) -> bool + Sync)) -> Mask {
        self.map(|s| {
            let (mut ta, mut t, mut all, mut seen) = (1.0, 1.0, 0.0, 0.0);
            for &(_, c, th) in s {
                if sel(th) { all += c * ta; seen += c * t; ta *= 1.0 - c; }
                t *= 1.0 - c;
            }
            (all - seen).max(0.0)
        })
    }

    pub fn behind(&self, sel: &(dyn Fn(Thing) -> bool + Sync)) -> Mask {
        self.map(|s| {
            let Some(d) = s.iter().filter(|e| sel(e.2)).map(|e| e.0).reduce(f32::max) else { return 1.0 };
            s.iter().take_while(|e| e.0 <= d).fold(1.0, |t, e| t * (1.0 - e.1))
        })
    }

    pub fn at_depth(&self, z: f32) -> Mask {
        self.map(|s| s.iter().take_while(|e| e.0 < z).fold(1.0, |t, e| t * (1.0 - e.1)))
    }

    pub fn between(&self, near: f32, far: f32) -> Mask {
        self.map(|s| {
            let (mut t, mut v) = (1.0, 0.0);
            for &(dk, c, _) in s { if dk >= near && dk <= far { v += c * t; } t *= 1.0 - c; }
            v
        })
    }
}
