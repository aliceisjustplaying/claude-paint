//! Legacy botanical tree growth (Palubicki et al. 2009), foliage clumps, and meadow swards.

#![allow(dead_code)]

use super::geom::{ClumpGeom, ClumpStyle, LightSpec, P, V3, add3, basis3, dist2, dot3, len3, light_clumps, mul3, raster_clumps_light, raster_clumps_mask, sub3, unit3};
use paint::Frame;
use paint::mask::Mask;
use paint::rng::Rng;
use paint::shape::Shape;
use std::collections::VecDeque;
use std::f32::consts::PI;

const UP: V3 = [0.0, 1.0, 0.0];
#[inline] fn norm3_up(a: V3) -> V3 { let l = len3(a); if l > 1e-9 { mul3(a, 1.0 / l) } else { UP } }

#[derive(Clone, Debug)]
pub struct Habit {
    pub years: u32, pub apical: f32, pub vigor: f32, pub shoot_max: u32, pub shorten: f32,
    pub branch_angle: f32, pub divergence: f32, pub node_buds: u32, pub tip_buds: (u32, u32),
    pub abort: f32, pub bud_life: u32, pub dormant: f32, pub tropism: [f32; 4], pub photo: f32,
    pub shade: f32, pub wander: f32, pub flat: f32, pub shed: f32, pub stub: f32,
    pub trunk: f32, pub twig: f32, pub flare: f32, pub roots: u32, pub lean: f32,
    pub decline: f32, pub decay: f32, pub breakage: f32, pub leaf: Leafing,
}

impl Habit {
    pub fn oak() -> Self {
        Habit { years: 24, apical: 0.53, vigor: 2.2, shoot_max: 4, shorten: 0.9, branch_angle: 1.0, divergence: 2.51, node_buds: 1, tip_buds: (2, 1), abort: 0.5, bud_life: 2, dormant: 0.03, tropism: [0.2, 0.0, -0.03, -0.06], photo: 0.45, shade: 3.2, wander: 0.16, flat: 0.55, shed: 0.15, stub: 0.5, trunk: 0.06, twig: 0.0012, flare: 0.25, roots: 3, lean: 0.0, decline: 0.0, decay: 0.0, breakage: 0.08, leaf: Leafing::oak() }
    }
    pub fn dead_oak() -> Self { Habit { decline: 0.8, decay: 0.6, breakage: 0.35, ..Self::oak() } }
    pub fn birch() -> Self { Habit { years: 20, apical: 0.6, vigor: 2.4, shoot_max: 5, shorten: 0.85, branch_angle: 0.7, divergence: 2.4, tip_buds: (1, 1), abort: 0.05, bud_life: 1, dormant: 0.0, tropism: [0.6, 0.12, -0.25, -0.5], photo: 0.3, shade: 3.0, wander: 0.18, flat: 0.5, shed: 0.14, trunk: 0.03, twig: 0.0008, flare: 0.1, roots: 0, breakage: 0.03, leaf: Leafing::birch(), ..Self::oak() } }
    pub fn spruce() -> Self { Habit { years: 26, apical: 0.8, vigor: 2.0, shoot_max: 3, shorten: 0.7, branch_angle: 1.35, divergence: 2.4, node_buds: 0, tip_buds: (5, 2), abort: 0.0, bud_life: 1, dormant: 0.0, tropism: [1.2, -0.03, -0.1, -0.2], photo: 0.08, shade: 6.0, wander: 0.08, flat: 0.4, shed: 0.08, stub: 0.6, trunk: 0.035, roots: 0, breakage: 0.0, leaf: Leafing::spruce(), ..Self::oak() } }
    pub fn beech() -> Self { Habit { apical: 0.57, shorten: 0.88, branch_angle: 0.85, divergence: PI, tip_buds: (1, 1), abort: 0.1, dormant: 0.01, tropism: [0.35, 0.08, -0.08, -0.12], photo: 0.35, shade: 4.5, wander: 0.1, flat: 0.5, shed: 0.1, trunk: 0.045, twig: 0.001, flare: 0.3, roots: 2, breakage: 0.03, leaf: Leafing::beech(), ..Self::oak() } }
    pub fn alder() -> Self { Habit { years: 20, apical: 0.68, shorten: 0.8, branch_angle: 1.05, divergence: 2.09, tip_buds: (1, 1), abort: 0.05, dormant: 0.02, tropism: [0.9, 0.05, -0.04, -0.08], photo: 0.3, shade: 3.6, wander: 0.14, flat: 0.5, shed: 0.14, trunk: 0.035, twig: 0.001, flare: 0.15, roots: 1, breakage: 0.05, leaf: Leafing::alder(), ..Self::oak() } }
    pub fn willow() -> Self { Habit { years: 18, apical: 0.52, vigor: 2.6, shoot_max: 5, branch_angle: 0.55, divergence: 2.4, abort: 0.25, dormant: 0.06, tropism: [0.4, 0.3, 0.05, -0.3], photo: 0.35, shade: 3.0, wander: 0.2, shed: 0.14, twig: 0.0009, roots: 1, lean: 0.1, breakage: 0.12, leaf: Leafing::willow(), ..Self::oak() } }
    pub fn grow(&self, base: P, height: f32, seed: u64) -> Skeleton { Grower::new(self, seed).run().skeleton(self, base, height, seed) }
}

#[derive(Clone, Debug)]
pub struct Limb {
    pub pts: Vec<P>, pub z: Vec<f32>, pub w: Vec<f32>, pub order: u32,
    pub parent: Option<usize>, pub at: usize, pub dead: bool, pub dead_from: usize,
    pub broken: bool, pub root: bool, pub age: Vec<u32>,
}

impl Limb {
    pub fn is_empty(&self) -> bool { self.pts.len() < 2 }
    pub fn dead_at(&self, i: usize) -> bool { i >= self.dead_from }
    pub fn dir(&self, i: usize) -> P {
        let (a, b) = (self.pts[i.saturating_sub(1)], self.pts[(i + 1).min(self.pts.len() - 1)]);
        super::geom::norm2((b.0 - a.0, b.1 - a.1))
    }
}

#[derive(Clone, Debug)]
pub struct Skeleton { pub limbs: Vec<Limb>, pub base: P, pub height: f32, pub pipe: f32, pub leaf: Leafing }

impl Skeleton {
    pub fn mask(&self, f: Frame) -> Mask {
        Mask::from_shape(f, self.limbs.iter().filter(|l| !l.is_empty()).fold(Shape::new(), |s, l| s.ribbon(&l.pts, &l.w)))
    }
    pub fn tips(&self) -> Vec<P> {
        self.limbs.iter().filter(|l| !l.broken && !l.root && !l.is_empty()).map(|l| *l.pts.last().unwrap()).collect()
    }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        self.limbs.iter().flat_map(|l| l.pts.iter()).fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
    }
}

#[derive(Clone, Debug)]
struct Bud { dir: V3, apical: bool, born: u32, q: f32, v: f32, sleeper: bool }
#[derive(Clone, Debug)]
struct Node {
    p: V3, parent: usize, main: bool, kids: Vec<usize>, order: u32, born: u32, phase: f32,
    buds: Vec<Bud>, alive: bool, dead: bool, broken: bool, wood: f32, q: f32, v: f32, count: f32,
}

const NONE: usize = usize::MAX;
const G: i32 = 160;
const GRID_O: V3 = [-(G as f32) * 0.5, -4.0, -(G as f32) * 0.5];

/// Tight-AABB shadow grid clamped to the original [0..G)^3 volume (avoids 16 MiB alloc/zero).
struct ShadowGrid { s: Vec<f32>, x0: i32, y0: i32, z0: i32, sx: usize, sy: usize, sz: usize }

impl ShadowGrid {
    fn build(leafy: &[V3]) -> Self {
        let (mut lo, mut hi) = ([G, G, G], [-1i32; 3]);
        for &p in leafy {
            let c = [(p[0] - GRID_O[0]).floor() as i32, (p[1] - GRID_O[1]).floor() as i32, (p[2] - GRID_O[2]).floor() as i32];
            lo[0] = lo[0].min((c[0] - 5).max(0)); hi[0] = hi[0].max((c[0] + 5).min(G - 1));
            lo[1] = lo[1].min((c[1] - 5).max(0)); hi[1] = hi[1].max(c[1].min(G - 1));
            lo[2] = lo[2].min((c[2] - 5).max(0)); hi[2] = hi[2].max((c[2] + 5).min(G - 1));
        }
        if lo[0] > hi[0] || lo[1] > hi[1] || lo[2] > hi[2] {
            return ShadowGrid { s: vec![], x0: 0, y0: 0, z0: 0, sx: 0, sy: 0, sz: 0 };
        }
        let (sx, sy, sz) = ((hi[0] - lo[0] + 1) as usize, (hi[1] - lo[1] + 1) as usize, (hi[2] - lo[2] + 1) as usize);
        let mut g = ShadowGrid { s: vec![0.0; sx * sy * sz], x0: lo[0], y0: lo[1], z0: lo[2], sx, sy, sz };
        for &p in leafy {
            let (ci, cj, ck) = ((p[0] - GRID_O[0]).floor() as i32, (p[1] - GRID_O[1]).floor() as i32, (p[2] - GRID_O[2]).floor() as i32);
            for q in 0..6i32 {
                let j = cj - q;
                if j < g.y0 || j >= g.y0 + sy as i32 { continue; }
                let a = 0.55f32.powi(q);
                let jr = (j - g.y0) as usize * sz;
                for dk in -q..=q {
                    let k = ck + dk;
                    if k < g.z0 || k >= g.z0 + sz as i32 { continue; }
                    let kr = (jr + (k - g.z0) as usize) * sx;
                    for di in -q..=q {
                        let i = ci + di;
                        if i >= g.x0 && i < g.x0 + sx as i32 { g.s[kr + (i - g.x0) as usize] += a; }
                    }
                }
            }
        }
        g
    }
    #[inline]
    fn at(&self, p: V3) -> f32 {
        let (i, j, k) = ((p[0] - GRID_O[0]).floor() as i32 - self.x0, (p[1] - GRID_O[1]).floor() as i32 - self.y0, (p[2] - GRID_O[2]).floor() as i32 - self.z0);
        if i < 0 || j < 0 || k < 0 || i as usize >= self.sx || j as usize >= self.sy || k as usize >= self.sz { return 0.0; }
        self.s[(j as usize * self.sz + k as usize) * self.sx + i as usize]
    }
}

struct Grower<'a> { h: &'a Habit, nodes: Vec<Node>, rng: Rng, grid: ShadowGrid, year: u32, stubs: Vec<(usize, V3, f32)> }

impl<'a> Grower<'a> {
    fn new(h: &'a Habit, seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ 0x9e37_79b9_7f4a_7c15);
        let root = Node {
            p: [0.0; 3], parent: NONE, main: true, kids: vec![], order: 0, born: 0, phase: rng.range(0.0, 2.0 * PI),
            buds: vec![Bud { dir: [h.lean.sin(), h.lean.cos(), 0.0], apical: true, born: 0, q: 0.0, v: 0.0, sleeper: false }],
            alive: true, dead: false, broken: false, wood: 1.0, q: 0.0, v: 0.0, count: 0.0,
        };
        Grower { h, nodes: vec![root], rng, grid: ShadowGrid::build(&[]), year: 0, stubs: vec![] }
    }
    fn run(mut self) -> Self { for y in 1..=self.h.years { self.year = y; self.step(); } self }
    fn live(&self) -> impl Iterator<Item = usize> + '_ { (0..self.nodes.len()).filter(|&i| self.nodes[i].alive) }

    fn step(&mut self) {
        let h = self.h.clone();
        let leafy: Vec<V3> = self.live().filter(|&i| self.nodes[i].born + 3 >= self.year).map(|i| self.nodes[i].p).collect();
        self.grid = ShadowGrid::build(&leafy);
        for i in 0..self.nodes.len() {
            if !self.nodes[i].alive { continue; }
            let (p, own) = (self.nodes[i].p, if self.nodes[i].born + 3 >= self.year { 1.0 } else { 0.0 });
            for b in &mut self.nodes[i].buds {
                b.q = (1.0 - (self.grid.at(add3(p, mul3(b.dir, 0.7))) - own).max(0.0) / h.shade).clamp(0.0, 1.0);
            }
        }
        let year = self.year;
        for i in 0..self.nodes.len() {
            if !self.nodes[i].alive { continue; }
            let abort = if self.nodes[i].order == 0 { h.abort * 0.5 } else { h.abort };
            let mut buds = std::mem::take(&mut self.nodes[i].buds);
            let heirs = buds.iter().any(|b| !b.apical);
            buds.retain(|b| if b.apical { !(heirs && self.rng.chance(abort)) } else { b.sleeper || year <= b.born + h.bud_life });
            self.nodes[i].buds = buds;
        }
        for i in (0..self.nodes.len()).rev() {
            if !self.nodes[i].alive { continue; }
            self.nodes[i].q = self.nodes[i].buds.iter().map(|b| b.q).sum::<f32>() + self.nodes[i].kids.iter().map(|&k| self.nodes[k].q).sum::<f32>();
            self.nodes[i].count = 1.0 + self.nodes[i].kids.iter().map(|&k| self.nodes[k].count).sum::<f32>();
        }
        for i in 1..self.nodes.len() {
            let n = &self.nodes[i];
            if !n.alive || n.main || n.born + 3 > self.year || n.count < 3.0 { continue; }
            if n.q / n.count < h.shed {
                let (par, dir, wood) = (n.parent, norm3_up(sub3(n.p, self.nodes[n.parent].p)), n.wood);
                self.stubs.push((par, dir, wood));
                self.kill(i);
                self.nodes[par].kids.retain(|&k| k != i);
            }
        }
        self.nodes[0].v = h.vigor * self.nodes[0].q;
        let lam = h.apical;
        for i in 0..self.nodes.len() {
            if !self.nodes[i].alive { continue; }
            let v = self.nodes[i].v;
            let qm = self.nodes[i].kids.iter().copied().find(|&k| self.nodes[k].main)
                .map_or_else(|| self.nodes[i].buds.iter().filter(|b| b.apical).map(|b| b.q).sum(), |k| self.nodes[k].q);
            let ql: f32 = self.nodes[i].kids.iter().filter(|&&k| !self.nodes[k].main).map(|&k| self.nodes[k].q).sum::<f32>()
                + self.nodes[i].buds.iter().filter(|b| !b.apical).map(|b| b.q).sum::<f32>();
            let d = lam * qm + (1.0 - lam) * ql;
            if d <= 1e-9 { continue; }
            let kids = self.nodes[i].kids.clone();
            for k in kids { self.nodes[k].v = v * (if self.nodes[k].main { lam } else { 1.0 - lam }) * self.nodes[k].q / d; }
            for b in &mut self.nodes[i].buds { b.v = v * (if b.apical { lam } else { 1.0 - lam }) * b.q / d; }
        }
        for i in 0..self.nodes.len() {
            if !self.nodes[i].alive || self.nodes[i].buds.is_empty() { continue; }
            let mut keep = vec![];
            for b in std::mem::take(&mut self.nodes[i].buds) {
                let n = (b.v.floor() as u32).min(h.shoot_max);
                if n == 0 { keep.push(b); } else { self.shoot(i, &b, n); }
            }
            self.nodes[i].buds = keep;
        }
        for i in (0..self.nodes.len()).rev() {
            if !self.nodes[i].alive { continue; }
            let tips = if self.nodes[i].kids.is_empty() { 1.0 } else { self.nodes[i].kids.iter().map(|&k| self.nodes[k].wood).sum() };
            self.nodes[i].wood = self.nodes[i].wood.max(tips);
        }
    }

    fn kill(&mut self, i: usize) {
        let mut stack = vec![i];
        while let Some(j) = stack.pop() {
            self.nodes[j].alive = false;
            stack.extend(self.nodes[j].kids.iter().copied());
        }
    }

    fn shoot(&mut self, from: usize, b: &Bud, n: u32) {
        let h = self.h;
        let order = if b.apical { self.nodes[from].order } else { self.nodes[from].order + 1 };
        let (trop, slen) = (h.tropism[(order as usize).min(3)], h.shorten.powi(order as i32));
        let (mut d, mut prev) = (b.dir, from);
        let mut phase = if b.apical { self.nodes[from].phase } else { self.rng.range(0.0, 2.0 * PI) };
        for m in 0..n {
            let p0 = self.nodes[prev].p;
            if m > 0 || b.apical {
                let gx = self.grid.at([p0[0] + 1.0, p0[1], p0[2]]) - self.grid.at([p0[0] - 1.0, p0[1], p0[2]]);
                let gy = self.grid.at([p0[0], p0[1] + 1.0, p0[2]]) - self.grid.at([p0[0], p0[1] - 1.0, p0[2]]);
                let gz = self.grid.at([p0[0], p0[1], p0[2] + 1.0]) - self.grid.at([p0[0], p0[1], p0[2] - 1.0]);
                let lg = [-gx, -gy, -gz];
                let light = if len3(lg) > 1e-4 { norm3_up(lg) } else { [0.0; 3] };
                let r = mul3([self.rng.normal(), self.rng.normal(), self.rng.normal()], h.wander);
                d = norm3_up(add3(add3(add3(d, mul3(light, h.photo)), mul3(UP, trop)), r));
            } else {
                d = norm3_up(add3(d, mul3([self.rng.normal(), self.rng.normal(), self.rng.normal()], h.wander * 0.5)));
            }
            d[2] *= 1.0 - h.flat;
            d = norm3_up(d);
            let idx = self.nodes.len();
            self.nodes.push(Node { p: add3(p0, mul3(d, slen)), parent: prev, main: m > 0 || b.apical, kids: vec![], order, born: self.year, phase, buds: vec![], alive: true, dead: false, broken: false, wood: 1.0, q: 0.0, v: 0.0, count: 1.0 });
            self.nodes[prev].kids.push(idx);
            let last = m + 1 == n;
            let lat = h.node_buds + if last { if order == 0 { h.tip_buds.0 } else { h.tip_buds.1 } } else { 0 };
            let (u, w) = basis3(d);
            let mut buds = vec![];
            for k in 0..lat {
                let az = if last && lat > 1 { phase + k as f32 * 2.0 * PI / lat as f32 } else { phase };
                phase += h.divergence;
                let side = add3(mul3(u, az.cos()), mul3(w, az.sin()));
                let ang = h.branch_angle * self.rng.range(0.8, 1.2);
                let bd = norm3_up(add3(mul3(d, ang.cos()), mul3(side, ang.sin())));
                buds.push(Bud { dir: bd, apical: false, born: self.year, q: 0.0, v: 0.0, sleeper: self.rng.chance(h.dormant) });
            }
            if last { buds.push(Bud { dir: d, apical: true, born: self.year, q: 0.0, v: 0.0, sleeper: false }); }
            (self.nodes[idx].buds, self.nodes[idx].phase) = (buds, phase);
            prev = idx;
        }
    }

    fn decline(&mut self, max_y: f32) {
        let (h, n, big) = (self.h, self.nodes.len(), self.nodes[0].wood);
        if h.decline > 0.0 {
            for i in 1..n {
                if !self.nodes[i].alive { continue; }
                let par = self.nodes[i].parent;
                if self.nodes[par].dead { self.nodes[i].dead = true; continue; }
                let t = self.nodes[i].p[1] / max_y;
                let p = h.decline * (0.35 + 0.9 * t) * if self.nodes[i].order <= 1 { 0.8 } else { 0.5 };
                if (self.nodes[i].order == 0 && t > 1.0 - 0.3 * h.decline) || (!self.nodes[i].main && self.rng.chance(p.min(0.97))) {
                    self.nodes[i].dead = true;
                }
            }
            let thin = 1.0 + h.decay * h.decay * 0.025 * big;
            for i in 1..n {
                if !self.nodes[i].alive || !self.nodes[i].dead || self.nodes[i].wood >= thin { continue; }
                let par = self.nodes[i].parent;
                if self.nodes[par].wood < thin && self.nodes[par].dead { continue; }
                if self.rng.chance(0.55 * (1.0 - 0.5 * h.decay)) {
                    let mut j = i;
                    let keep = if self.rng.chance(0.5) { 1 } else { 2 };
                    for _ in 1..keep {
                        let Some(k) = self.nodes[j].kids.iter().copied().filter(|&k| self.nodes[k].alive).max_by(|&a, &b| self.nodes[a].wood.total_cmp(&self.nodes[b].wood)) else { break };
                        for s in std::mem::replace(&mut self.nodes[j].kids, vec![k]).into_iter().filter(|&s| s != k) { self.kill(s); }
                        j = k;
                    }
                    for k in std::mem::take(&mut self.nodes[j].kids) { self.kill(k); }
                } else {
                    self.kill(i);
                    self.nodes[par].kids.retain(|&k| k != i);
                    if self.nodes[par].kids.is_empty() { self.nodes[par].broken = true; }
                }
            }
        }
        for i in 1..n {
            let nd = &self.nodes[i];
            if !nd.alive || nd.main || nd.wood < 0.01 * big + 3.0 { continue; }
            if !self.rng.chance(if nd.dead { h.breakage } else { h.breakage * 0.25 }) { continue; }
            let (mut chain, mut j) = (vec![i], i);
            while let Some(k) = self.nodes[j].kids.iter().copied().max_by(|&a, &b| self.nodes[a].wood.total_cmp(&self.nodes[b].wood)) {
                chain.push(k); j = k;
            }
            if chain.len() < 3 { continue; }
            let at = chain[((self.rng.range(0.15, 0.7) * chain.len() as f32) as usize).max(1)];
            for k in std::mem::take(&mut self.nodes[at].kids) { self.kill(k); }
            self.nodes[at].broken = true;
            self.nodes[at].buds.clear();
            if !self.nodes[at].dead {
                let mut k = at;
                while k != i && self.nodes[k].kids.len() <= 1 { self.nodes[k].dead = true; k = self.nodes[k].parent; }
            }
        }
    }

    fn chains(&self) -> Vec<(Vec<usize>, usize, Option<usize>, usize, u32)> {
        let mut out = vec![];
        let mut q = VecDeque::from([(0usize, None, 0usize, 0u32)]);
        while let Some((start, parent, at, order)) = q.pop_front() {
            let mut chain = if start != 0 { vec![self.nodes[start].parent] } else { vec![] };
            let mut j = start;
            loop {
                chain.push(j);
                let par = if self.nodes[j].parent == NONE { j } else { self.nodes[j].parent };
                let here = norm3_up(sub3(self.nodes[j].p, self.nodes[par].p));
                let next = self.nodes[j].kids.iter().copied().filter(|&k| self.nodes[k].alive).max_by(|&a, &b| {
                    let sc = |k: usize| self.nodes[k].wood * (1.2 + 0.3 * dot3(norm3_up(sub3(self.nodes[k].p, self.nodes[j].p)), here));
                    sc(a).total_cmp(&sc(b))
                });
                for k in self.nodes[j].kids.iter().copied().filter(|&k| self.nodes[k].alive && Some(k) != next) {
                    q.push_back((k, Some(out.len()), chain.len() - 1, order + 1));
                }
                match next { Some(k) => j = k, None => break }
            }
            out.push((chain, start, parent, at, order));
        }
        out
    }

    fn skeleton(mut self, h: &Habit, base: P, height: f32, seed: u64) -> Skeleton {
        let max_y0 = self.live().map(|i| self.nodes[i].p[1]).fold(1e-3, f32::max);
        self.decline(max_y0);
        let s = height / self.live().map(|i| self.nodes[i].p[1]).fold(1e-3, f32::max);
        let trunk_w = h.trunk * height;
        let tip_w0 = (h.twig * height).min(trunk_w * 0.5);
        let pk = (self.nodes[0].wood.max(2.0).ln() / (trunk_w / tip_w0).ln()).clamp(1.2, 3.5);
        let tip_w = trunk_w / self.nodes[0].wood.powf(1.0 / pk);
        let width = |wood: f32| tip_w * wood.powf(1.0 / pk);
        let proj = |p: V3| (base.0 + p[0] * s, base.1 - p[1] * s);
        let mut limbs = vec![];
        for (chain, start, parent, at, order) in self.chains() {
            let tip = *chain.last().unwrap();
            let (mut pts, mut z, mut w, mut age) = (vec![], vec![], vec![], vec![]);
            for (ci, &nd) in chain.iter().enumerate() {
                age.push(self.year.saturating_sub(self.nodes[nd].born));
                pts.push(proj(self.nodes[nd].p));
                z.push(self.nodes[nd].p[2] * s);
                let out = if ci == 0 && start != 0 { self.nodes[start].wood } else { chain.get(ci + 1).map_or(self.nodes[nd].wood * 0.7, |&k| self.nodes[k].wood) };
                w.push(width(out));
            }
            for i in 1..w.len() { w[i] = w[i].min(w[i - 1]); }
            if start == 0 {
                for (i, wi) in w.iter_mut().enumerate() { *wi *= 1.0 + h.flare * (-self.nodes[chain[i]].p[1] * s / (trunk_w * 0.8)).exp(); }
            }
            let dead_from = chain.windows(2).position(|p| self.nodes[p[1]].dead).unwrap_or(pts.len());
            limbs.push(Limb { pts, z, w, order, parent, at, dead: dead_from == 0, dead_from, broken: self.nodes[tip].broken, root: false, age });
        }
        let mut rng = Rng::new(seed ^ 0x51ab);
        for &(par, dir, wood) in &self.stubs {
            if !self.nodes[par].alive { continue; }
            let sw = width(wood);
            if sw < h.stub * width(self.nodes[par].wood) || sw < 0.004 * height { continue; }
            let p0 = proj(self.nodes[par].p);
            let (li, pi, _) = limbs.iter().enumerate().flat_map(|(li, l)| l.pts.iter().enumerate().map(move |(pi, &q)| (li, pi, dist2(q, p0)))).min_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
            let sw = sw.min(limbs[li].w[pi] * 0.8);
            let l = sw * rng.range(1.0, 2.5);
            let dl = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(0.2);
            limbs.push(Limb { pts: vec![p0, (p0.0 + dir[0] / dl * l, p0.1 - dir[1] / dl * l)], z: vec![self.nodes[par].p[2] * s; 2], w: vec![sw * 0.9, sw * 0.8], order: limbs[li].order + 1, parent: Some(li), at: pi, dead: true, dead_from: 0, broken: true, root: false, age: vec![h.years; 2] });
        }
        for r in 0..h.roots {
            let (side, a, l) = (if r % 2 == 0 { 1.0 } else { -1.0 }, rng.range(0.25, 0.6), trunk_w * rng.range(0.9, 1.8));
            let (x0, y0) = (base.0 + side * trunk_w * rng.range(0.1, 0.35), base.1 - trunk_w * rng.range(0.15, 0.35));
            let w0 = trunk_w * rng.range(0.4, 0.6);
            limbs.push(Limb { pts: vec![(x0, y0), (x0 + side * l * 0.5 * a.cos(), y0 + l * 0.5 * a.sin() * 0.8), (x0 + side * l * a.cos(), y0 + l * a.sin())], z: vec![0.0; 3], w: vec![w0, w0 * 0.55, w0 * 0.2], order: 1, parent: Some(0), at: 0, dead: false, dead_from: 3, broken: false, root: true, age: vec![h.years; 3] });
        }
        Skeleton { limbs, base, height, pipe: pk, leaf: h.leaf }
    }
}

// ---- leaves

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leafing {
    pub years: u32, pub clump: f32, pub spacing: f32, pub squash: f32, pub droop: f32,
    pub fill: f32, pub ragged: f32, pub bare: f32, pub tip: f32, pub inner: f32, pub inner_w: f32, pub spray: f32,
}

impl Leafing {
    pub fn oak() -> Self { Leafing { years: 3, clump: 0.024, spacing: 1.0, squash: 0.75, droop: 0.15, fill: 0.8, ragged: 0.55, bare: 0.12, tip: 0.5, inner: 0.45, inner_w: 0.3, spray: 2.5 } }
    pub fn birch() -> Self { Leafing { years: 3, clump: 0.018, spacing: 1.0, squash: 1.35, droop: 0.7, fill: 0.5, ragged: 0.35, bare: 0.18, tip: 0.2, inner: 0.25, inner_w: 0.2, spray: 1.5 } }
    pub fn beech() -> Self { Leafing { years: 3, clump: 0.028, spacing: 0.9, squash: 0.45, droop: 0.2, fill: 0.95, ragged: 0.25, bare: 0.05, tip: 0.25, inner: 0.6, inner_w: 0.35, spray: 2.0 } }
    pub fn alder() -> Self { Leafing { years: 3, clump: 0.024, spacing: 0.9, squash: 0.85, droop: 0.1, fill: 0.9, ragged: 0.3, bare: 0.06, tip: 0.2, inner: 0.6, inner_w: 0.35, spray: 2.0 } }
    pub fn willow() -> Self { Leafing { years: 3, clump: 0.022, spacing: 1.0, squash: 1.6, droop: 0.45, fill: 0.6, ragged: 0.45, bare: 0.1, tip: 0.3, inner: 0.35, inner_w: 0.25, spray: 1.5 } }
    pub fn spruce() -> Self { Leafing { years: 7, clump: 0.02, spacing: 0.8, squash: 0.5, droop: 0.35, fill: 0.9, ragged: 0.3, bare: 0.04, tip: 0.1, inner: 0.0, inner_w: 0.0, spray: 0.5 } }
}

#[derive(Clone, Copy, Debug)]
pub struct Clump { pub at: P, pub z: f32, pub r: f32, pub squash: f32, pub tilt: f32, pub fill: f32, pub lit: f32, pub shade: f32, pub limb: usize, pub mass: usize }

#[derive(Clone, Debug)]
pub struct Foliage { pub clumps: Vec<Clump>, pub sun: V3, pub ragged: f32, seed: u64 }

impl Skeleton {
    pub fn foliage_with(&self, leaf: &Leafing, sun: (f32, f32, f32), seed: u64) -> Foliage {
        let mut rng = Rng::new(seed ^ 0xf011_a6e5);
        let r0 = leaf.clump * self.height;
        let mut clumps = vec![];
        let mut mass = vec![0usize; self.limbs.len()];
        for (i, l) in self.limbs.iter().enumerate() { mass[i] = match l.parent { Some(p) if l.order > 1 => mass[p], _ => i }; }
        let trunk_w = self.limbs.first().map_or(1.0, |l| l.w[0]);
        if leaf.years > 0 && r0 > 0.0 {
            for (li, l) in self.limbs.iter().enumerate() {
                if l.root || l.is_empty() || (l.order >= 2 && rng.chance(leaf.bare)) { continue; }
                let mut arc = vec![0.0f32; l.pts.len()];
                for i in 1..l.pts.len() { arc[i] = arc[i - 1] + dist2(l.pts[i - 1], l.pts[i]); }
                let total = *arc.last().unwrap();
                let mut next = rng.range(0.0, 1.0) * r0 * leaf.spacing;
                for i in 0..l.pts.len() - 1 {
                    if l.dead_at(i) { break; }
                    let seg = arc[i + 1] - arc[i];
                    let young = l.age[i + 1] < leaf.years;
                    if !(young || (leaf.inner > 0.0 && l.w[i] < leaf.inner_w * trunk_w)) || seg <= 1e-6 { next = next.max(arc[i + 1]); continue; }
                    while next < arc[i + 1] {
                        if !young && !rng.chance(leaf.inner) { next += r0 * leaf.spacing * rng.range(0.7, 1.3); continue; }
                        let t = ((next - arc[i]) / seg).clamp(0.0, 1.0);
                        let (a, b) = (l.pts[i], l.pts[i + 1]);
                        let d = ((b.0 - a.0) / seg, (b.1 - a.1) / seg);
                        let r = r0 * rng.range(0.7, 1.25) * (1.0 + leaf.tip * (-(total - next) / (3.0 * r0)).exp());
                        let off = rng.normal() * 0.35 * r;
                        let z = l.z[i] + (l.z[i + 1] - l.z[i]) * t + rng.normal() * 0.3 * r;
                        let along = d.1.atan2(d.0);
                        let along = if along > PI / 2.0 { along - PI } else if along < -PI / 2.0 { along + PI } else { along };
                        let tilt = if leaf.squash < 1.0 { along * 0.35 } else { 0.0 } + rng.normal() * 0.12;
                        clumps.push(Clump {
                            at: (a.0 + (b.0 - a.0) * t - d.1 * off, a.1 + (b.1 - a.1) * t + d.0 * off + leaf.droop * r * leaf.squash),
                            z, r, squash: leaf.squash * rng.range(0.85, 1.15), tilt,
                            fill: (leaf.fill * rng.range(0.85, 1.1)).min(1.0), lit: 0.0, shade: 0.0, limb: li, mass: mass[li],
                        });
                        next += r0 * leaf.spacing * rng.range(0.7, 1.3);
                    }
                }
                let last = l.pts.len() - 1;
                if l.dead_from >= last && !l.broken && l.age[last] < leaf.years && leaf.spray > 0.0 {
                    let d = l.dir(last);
                    for _ in 0..(leaf.spray + rng.f()).floor() as usize {
                        let (r, reach, side) = (r0 * rng.range(0.6, 1.0) * (1.0 + leaf.tip), r0 * rng.range(0.6, 1.8), rng.normal());
                        let (z, tilt) = (l.z[last] + rng.normal() * reach, rng.normal() * 0.2);
                        clumps.push(Clump {
                            at: (l.pts[last].0 + d.0 * reach * 0.6 - d.1 * side * reach, l.pts[last].1 + d.1 * reach * 0.6 + d.0 * side * reach + leaf.droop * r * leaf.squash),
                            z, r, squash: leaf.squash * rng.range(0.85, 1.15), tilt,
                            fill: (leaf.fill * rng.range(0.85, 1.1)).min(1.0), lit: 0.0, shade: 0.0, limb: li, mass: mass[li],
                        });
                    }
                }
            }
        }
        let mut f = Foliage { clumps, sun: unit3([sun.0, sun.1, sun.2]), ragged: leaf.ragged, seed };
        f.light();
        f
    }
}

impl Foliage {
    fn light(&mut self) {
        if self.clumps.is_empty() { return; }
        let wsum: f32 = self.clumps.iter().map(|c| c.r * c.r).sum();
        let mean = |g: &dyn Fn(&Clump) -> f32| self.clumps.iter().map(|c| g(c) * c.r * c.r).sum::<f32>() / wsum;
        let center = [mean(&|c| c.at.0), mean(&|c| c.at.1), mean(&|c| c.z)];
        let rmax = self.clumps.iter().map(|c| c.r).fold(0.0, f32::max);
        let half = [mean(&|c| (c.at.0 - center[0]).powi(2)).sqrt() * 1.7 + rmax, mean(&|c| (c.at.1 - center[1]).powi(2)).sqrt() * 1.7 + rmax, mean(&|c| (c.z - center[2]).powi(2)).sqrt() * 1.7 + rmax];
        let pos: Vec<V3> = self.clumps.iter().map(|c| [c.at.0, c.at.1, c.z]).collect();
        let radii: Vec<f32> = self.clumps.iter().map(|c| c.r).collect();
        let fills: Vec<f32> = self.clumps.iter().map(|c| c.fill).collect();
        let res = light_clumps(&pos, &radii, &fills, self.sun, center, half, &LightSpec { cell: rmax, t_min: 0.5, perp2_k: 0.8, shade_k: 0.45, facing_pow: 1.3, outer_lo: 0.15, outer_hi: 0.85, outer_base: 0.4, shade_att: 0.8 });
        for (c, (lit, shade)) in self.clumps.iter_mut().zip(res) { c.lit = lit; c.shade = shade; }
    }
    fn geoms(&self) -> Vec<ClumpGeom> { self.clumps.iter().map(|c| ClumpGeom { at: c.at, z: c.z, r: c.r, squash: c.squash, tilt: c.tilt, fill: c.fill, lit: c.lit }).collect() }
    fn style(&self) -> ClumpStyle {
        ClumpStyle { ragged: self.ragged, lobe_amp: 0.32, lo: 0.5, hi: 1.1, box_pad: 1.0 + self.ragged * 0.35, leaf_period: self.grain() * 0.45, mask_lo: 0.4, mask_hi: 0.6, local_base: 0.82, local_amp: 0.25, rotated_uv: false, seed: self.seed }
    }
    pub fn back_to_front(&self) -> Vec<&Clump> { let mut v: Vec<&Clump> = self.clumps.iter().collect(); v.sort_by(|a, b| a.z.total_cmp(&b.z)); v }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        self.clumps.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, c| {
            let (rx, ry) = (c.r * 1.4, c.r * c.squash * 1.4);
            (b.0.min(c.at.0 - rx), b.1.min(c.at.1 - ry), b.2.max(c.at.0 + rx), b.3.max(c.at.1 + ry))
        })
    }
    pub fn grain(&self) -> f32 { if self.clumps.is_empty() { 1.0 } else { self.clumps.iter().map(|c| c.r).sum::<f32>() / self.clumps.len() as f32 } }
    pub fn mask(&self, f: Frame) -> Mask { raster_clumps_mask(f, &self.geoms(), &self.style(), |_| true) }
    pub fn lit(&self, f: Frame) -> Mask {
        let g = self.geoms();
        let st = self.style();
        let mut order: Vec<usize> = (0..g.len()).collect();
        order.sort_by(|&a, &b| g[a].z.total_cmp(&g[b].z));
        let mask = raster_clumps_mask(f, &g, &st, |_| true);
        raster_clumps_light(f, &g, &order, self.sun, &st, &mask)
    }
    pub fn envelope(&self, f: Frame, reach: f32) -> Mask { self.mask(f).dilate(reach).erode(reach) }
    pub fn gaps(&self, f: Frame, reach: f32) -> Mask { let m = self.mask(f); m.dilate(reach).erode(reach).subtract(&m) }
}

// ---- sward

#[derive(Clone, Copy, Debug)]
pub struct Wind { pub lean: f32, pub gust: f32, pub period: f32, pub seed: u64 }
impl Wind {
    pub fn calm() -> Self { Wind { lean: 0.0, gust: 0.08, period: 120.0, seed: 1 } }
    pub fn at(&self, x: f32, y: f32) -> f32 {
        self.lean + self.gust * (value_noise(x / self.period, y / self.period, self.seed) * 0.7 + value_noise(x * 2.3 / self.period, y * 2.3 / self.period, self.seed ^ 0x77) * 0.3)
    }
}

fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (tx, ty) = (x - xi, y - yi);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let h = |i: f32, j: f32| paint::rng::hash2(i as i64, j as i64, seed) * 2.0 - 1.0;
    let a = h(xi, yi) + (h(xi + 1.0, yi) - h(xi, yi)) * sx;
    let b = h(xi, yi + 1.0) + (h(xi + 1.0, yi + 1.0) - h(xi, yi + 1.0)) * sx;
    a + (b - a) * sy
}

#[derive(Clone, Copy, Debug)]
pub struct Sward {
    pub horizon: f32, pub near: f32, pub height: f32, pub spacing: f32, pub thin: f32, pub smallest: f32,
    pub blades: (u32, u32), pub fan: f32, pub curl: f32, pub flowers: f32, pub kinds: u32,
    pub patch: f32, pub patch_size: f32, pub wind: Wind,
}
impl Default for Sward {
    fn default() -> Self { Sward { horizon: 400.0, near: 666.0, height: 14.0, spacing: 4.0, thin: 0.5, smallest: 0.6, blades: (3, 7), fan: 0.7, curl: 0.35, flowers: 0.04, kinds: 3, patch: 0.6, patch_size: 90.0, wind: Wind::calm() } }
}

#[derive(Clone, Copy, Debug)]
pub struct Flower { pub at: P, pub r: f32, pub kind: u32 }
#[derive(Clone, Debug)]
pub struct Tuft { pub at: P, pub scale: f32, pub height: f32, pub lean: f32, pub blades: Vec<[P; 3]>, pub flower: Option<Flower>, pub lush: f32 }

impl Sward {
    pub fn scale_at(&self, y: f32) -> f32 { ((y - self.horizon) / (self.near - self.horizon)).max(0.0) }
    pub fn grow(&self, region: &Mask, seed: u64) -> Vec<Tuft> {
        let (f, mut rng) = (region.f, Rng::new(seed ^ 0x5a4d));
        let (mut bx0, mut by0, mut bx1, mut by1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (i, &v) in region.data.iter().enumerate() {
            if v >= 0.5 {
                let (x, y) = (((i % f.w) + f.x0) as f32 / f.scale, ((i / f.w) + f.y0) as f32 / f.scale);
                bx0 = bx0.min(x); bx1 = bx1.max(x); by0 = by0.min(y); by1 = by1.max(y);
            }
        }
        if bx1 < bx0 { return vec![]; }
        let by0 = by0.max(self.horizon + 1e-3);
        let cell = |s: f32| self.spacing * s.max(1e-3).powf(-self.thin);
        let cmin = cell(self.scale_at(by1).max(self.scale_at(by0).max(1e-3)));
        let n = ((bx1 - bx0) * (by1 - by0) / (cmin * cmin) * 1.6) as usize;
        let g = cmin * 0.5;
        let (gw, gh) = ((((bx1 - bx0) / g).ceil() as usize).max(1) + 1, (((by1 - by0) / g).ceil() as usize).max(1) + 1);
        let mut grid: Vec<Vec<P>> = vec![vec![]; gw * gh];
        let mut tufts = vec![];
        for _ in 0..n {
            let (x, y, u) = (rng.range(bx0, bx1), rng.range(by0, by1), rng.f());
            let s = self.scale_at(y);
            if s <= 0.0 || region.sample(x, y) < 0.5 { continue; }
            let p = 0.5 + 0.5 * (value_noise(x / self.patch_size, y / (self.patch_size * 0.4), seed ^ 0x11) * 0.7 + value_noise(x * 3.1 / self.patch_size, y * 3.1 / (self.patch_size * 0.4), seed ^ 0x13) * 0.3);
            let lush = (1.0 - self.patch + self.patch * 1.6 * p).clamp(0.0, 1.0);
            let c = cell(s);
            if u > (cmin / c).powi(2) * (0.35 + 0.65 * lush) { continue; }
            let rmin = 0.55 * c;
            let (gx, gy, k) = (((x - bx0) / g) as isize, ((y - by0) / g) as isize, (rmin / g).ceil() as isize);
            if ((gy - k).max(0)..=(gy + k).min(gh as isize - 1)).any(|j| ((gx - k).max(0)..=(gx + k).min(gw as isize - 1)).any(|i| grid[j as usize * gw + i as usize].iter().any(|q| (q.0 - x).powi(2) + (q.1 - y).powi(2) < rmin * rmin))) { continue; }
            let height = self.height * s * rng.range(0.6, 1.3) * (0.6 + 0.6 * lush);
            if height < self.smallest { continue; }
            grid[gy as usize * gw + gx as usize].push((x, y));
            let lean = self.wind.at(x, y) + rng.normal() * 0.12;
            let nb = (rng.range(self.blades.0 as f32, self.blades.1 as f32 + 1.0) * (0.35 + 0.65 * s.min(1.0))).floor().max(1.0) as usize;
            let (mut blades, mut tallest) = (Vec::with_capacity(nb), (0.0f32, (x, y - height)));
            for b in 0..nb {
                let a = lean + (if nb > 1 { (b as f32 / (nb - 1) as f32 - 0.5) * self.fan } else { 0.0 }) + rng.normal() * 0.1;
                let (len, foot) = (height * rng.range(0.55, 1.0), (x + rng.normal() * height * 0.06, y));
                let (s0, c0) = (a * 0.7).sin_cos();
                let (s1, c1) = (a + self.curl * (a.signum() * a.abs().min(0.6) / 0.6) * rng.range(0.5, 1.2)).sin_cos();
                let ctrl = (foot.0 + s0 * len * 0.55, foot.1 - c0 * len * 0.55);
                let tip = (ctrl.0 + s1 * len * 0.5, ctrl.1 - c1 * len * 0.5);
                if len > tallest.0 { tallest = (len, tip); }
                blades.push([foot, ctrl, tip]);
            }
            let bloom = 0.5 + 0.5 * value_noise(x / (self.patch_size * 0.6), y / (self.patch_size * 0.25), seed ^ 0xf1);
            let flower = (self.kinds > 0 && rng.chance(self.flowers * 2.5 * paint::smoothstep(0.45, 0.85, bloom))).then(|| {
                let kn = 0.5 + 0.5 * value_noise(x / (self.patch_size * 0.8), y / (self.patch_size * 0.3), seed ^ 0xf3);
                Flower { at: tallest.1, r: (height * rng.range(0.05, 0.09)).max(self.smallest * 0.3), kind: ((kn * self.kinds as f32) as u32).min(self.kinds - 1) }
            });
            tufts.push(Tuft { at: (x, y), scale: s, height, lean, blades, flower, lush });
        }
        tufts.sort_by(|a, b| a.at.1.total_cmp(&b.at.1));
        tufts
    }
}
