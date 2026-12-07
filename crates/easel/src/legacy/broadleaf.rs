//! Legacy broadleaved trees (space colonization) and field tree groups.

#![allow(dead_code)]

mod wood;
pub use wood::WoodStroke;

use super::geom::{ClumpGeom, ClumpStyle, LightSpec, P, V3, add3, bounds_of, dist2, dot3, edge_dist, inside_poly, len3, light_clumps, mul3, poly_span, raster_clumps_light, raster_clumps_mask, sub3, unit3};
use paint::noise::Fbm;
use paint::{Frame, Mask, Rng, Shape, lerp, smoothstep};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug)]
pub struct Species {
    pub name: String, pub step: f32, pub density: f32, pub influence: f32, pub kill: f32,
    pub up: f32, pub out: f32, pub crook: f32, pub kink: f32, pub inertia: f32, pub shell: f32,
    pub voids: f32, pub void_size: f32, pub depth: f32, pub scaffold: (u32, u32), pub trunk: f32,
    pub twig_w: f32, pub smooth: u32, pub twigs: f32, pub twig_len: f32, pub twig_spread: f32,
    pub twig_droop: f32, pub twig_zig: f32, pub twig_along: f32, pub clump: f32, pub squash: f32,
    pub hang: f32, pub fill: f32, pub ragged: f32, pub leafiness: f32, pub leafy_w: f32,
    pub touch: f32, pub touch_w: f32, pub hook: f32, pub droop: f32, pub flat: f32,
    pub touches: f32, pub marcescent: f32, pub leader: f32, pub pipe: f32, pub angular: f32,
}

impl Species {
    pub fn is_angular(&self) -> bool { self.angular > 0.0 }
    pub fn oak() -> Self {
        Species { name: "oak".into(), step: 0.024, density: 0.55, influence: 7.0, kill: 1.6, up: -0.12, out: 0.7, crook: 0.45, kink: 0.1, inertia: 0.35, shell: 0.45, voids: 0.55, void_size: 0.3, depth: 0.8, scaffold: (2, 4), trunk: 0.075, twig_w: 0.55, smooth: 1, twigs: 3.2, twig_len: 1.1, twig_spread: 0.9, twig_droop: 0.0, twig_zig: 0.45, twig_along: 0.35, clump: 0.026, squash: 0.72, hang: 0.2, fill: 0.85, ragged: 0.6, leafiness: 0.9, leafy_w: 3.2, touch: 0.013, touch_w: 0.4, hook: 0.9, droop: 0.25, flat: 0.1, touches: 7.0, marcescent: 0.025, leader: 0.3, pipe: 2.7, angular: 1.0 }
    }
    pub fn beech() -> Self { Species { name: "beech".into(), leader: 0.22, pipe: 2.5, angular: 0.0, up: 0.35, out: 0.15, crook: 0.12, kink: 0.0, inertia: 0.6, shell: 0.55, voids: 0.35, void_size: 0.25, trunk: 0.065, smooth: 3, twigs: 3.0, twig_len: 1.2, twig_spread: 0.7, twig_zig: 0.3, twig_along: 0.4, clump: 0.028, squash: 0.5, hang: 0.15, fill: 0.95, ragged: 0.35, leafiness: 1.1, touch: 0.012, touch_w: 0.38, hook: 0.45, droop: 0.1, flat: 0.75, marcescent: 0.1, ..Self::oak() } }
    pub fn lime() -> Self { Species { name: "lime".into(), leader: 0.55, pipe: 2.4, angular: 0.5, density: 0.7, up: 0.3, out: 0.1, crook: 0.18, kink: 0.02, inertia: 0.5, shell: 0.75, voids: 0.2, void_size: 0.22, scaffold: (4, 7), trunk: 0.06, smooth: 2, twig_len: 1.0, twig_zig: 0.35, twig_along: 0.5, clump: 0.024, squash: 0.8, fill: 0.95, ragged: 0.4, leafiness: 1.25, touch: 0.011, touch_w: 0.45, hook: 0.6, droop: 0.3, flat: 0.2, marcescent: 0.0, ..Self::oak() } }
    pub fn birch() -> Self { Species { name: "birch".into(), leader: 0.6, pipe: 2.4, angular: 0.0, step: 0.022, density: 0.45, up: 0.45, out: 0.05, crook: 0.2, kink: 0.02, inertia: 0.55, shell: 0.3, voids: 0.45, void_size: 0.28, depth: 0.7, scaffold: (5, 9), trunk: 0.04, twig_w: 0.4, smooth: 2, twigs: 2.0, twig_len: 2.8, twig_spread: 0.5, twig_droop: 1.0, twig_zig: 0.15, twig_along: 0.9, clump: 0.017, squash: 1.3, hang: 0.6, fill: 0.55, ragged: 0.4, leafiness: 1.1, leafy_w: 2.6, touch: 0.009, touch_w: 0.5, hook: 0.4, droop: 0.8, flat: 0.0, touches: 6.0, marcescent: 0.0, ..Self::oak() } }
    pub fn willow() -> Self { Species { name: "willow".into(), leader: 0.0, pipe: 2.6, angular: 0.0, step: 0.026, density: 0.5, influence: 8.0, up: 0.9, out: 0.12, crook: 0.06, kink: 0.0, inertia: 0.8, shell: 0.35, voids: 0.3, void_size: 0.2, scaffold: (0, 0), trunk: 0.13, twig_w: 0.5, smooth: 3, twigs: 1.5, twig_len: 1.6, twig_spread: 0.25, twig_zig: 0.05, twig_along: 0.3, clump: 0.022, squash: 1.4, hang: 0.45, fill: 0.7, ragged: 0.5, leafiness: 1.0, leafy_w: 3.0, touch: 0.016, touch_w: 0.3, hook: 0.35, droop: 0.55, flat: 0.0, touches: 6.0, marcescent: 0.0, ..Self::oak() } }
    pub fn named(name: &str) -> Option<Self> {
        Some(match name { "oak" => Self::oak(), "beech" => Self::beech(), "lime" | "linden" => Self::lime(), "birch" => Self::birch(), "willow" | "pollard" => Self::willow(), _ => return None })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Season { pub leaf: f32, pub size: f32, pub turn: f32, pub winter: bool }
impl Season {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "summer" => Season { leaf: 1.0, size: 1.0, turn: 0.0, winter: false },
            "spring" => Season { leaf: 0.8, size: 0.62, turn: 0.0, winter: false },
            "autumn" | "fall" => Season { leaf: 0.62, size: 0.9, turn: 0.65, winter: false },
            "late_autumn" | "late_fall" => Season { leaf: 0.28, size: 0.85, turn: 1.0, winter: false },
            "winter" | "bare" => Season { leaf: 0.0, size: 0.9, turn: 1.0, winter: true },
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Limb { pub pts: Vec<P>, pub w: Vec<f32>, pub z: Vec<f32>, pub order: u32, pub parent: Option<usize>, pub twig: bool, pub lead: bool }
#[derive(Clone, Copy, Debug)]
pub struct Clump { pub at: P, pub z: f32, pub depth: f32, pub r: f32, pub squash: f32, pub tilt: f32, pub fill: f32, pub lit: f32, pub shade: f32, pub turn: f32, pub dead: bool, pub limb: usize }
#[derive(Clone, Debug)]
pub struct Touch { pub pts: [P; 3], pub w: f32, pub lit: f32, pub z: f32, pub turn: f32, pub dead: bool, pub clump: usize }

#[derive(Clone, Debug)]
pub struct Tree {
    pub species: String, pub limbs: Vec<Limb>, pub clumps: Vec<Clump>, pub touches: Vec<Touch>,
    pub crown: Vec<P>, pub foot: P, pub fork: P, pub height: f32, pub step: f32, pub grain: f32,
    pub touch_w: f32, pub sun: V3, pub seed: u64, pub twig_w: f32, pub angular: bool, ragged: f32,
}

fn soften(poly: &[P], passes: usize) -> Vec<P> {
    let mut p = poly.to_vec();
    for _ in 0..passes {
        let n = p.len();
        p = (0..n).flat_map(|i| { let (a, b) = (p[i], p[(i + 1) % n]); [(0.75 * a.0 + 0.25 * b.0, 0.75 * a.1 + 0.25 * b.1), (0.25 * a.0 + 0.75 * b.0, 0.25 * a.1 + 0.75 * b.1)] }).collect();
    }
    p
}

fn resample(line: &[P], step: f32) -> Vec<P> {
    let (mut out, mut carry) = (vec![line[0]], 0.0);
    for w in line.windows(2) {
        let l = dist2(w[0], w[1]);
        let mut t = step - carry;
        while t <= l { out.push((lerp(w[0].0, w[1].0, t / l), lerp(w[0].1, w[1].1, t / l))); t += step; }
        carry = l - (t - step);
    }
    let last = *line.last().unwrap();
    if dist2(last, *out.last().unwrap()) > step * 0.3 { out.push(last); }
    out
}

struct Node { p: V3, parent: usize, dir: V3, head: V3, bias: V3, grow: bool, kids: u8, trunk: bool }
const ROOT: usize = usize::MAX;

fn straighten(nodes: &mut [Node], eps: f32) {
    let n = nodes.len();
    let mut kids = vec![vec![]; n];
    for (i, nd) in nodes.iter().enumerate() { if nd.parent != ROOT { kids[nd.parent].push(i); } }
    let joint = |i: usize, nodes: &[Node]| nodes[i].parent == ROOT || nodes[i].trunk || kids[i].len() != 1;
    fn dp(p: &[V3], a: usize, b: usize, eps: f32, keep: &mut [bool]) {
        if b <= a + 1 { return; }
        let ab = sub3(p[b], p[a]);
        let l2 = dot3(ab, ab).max(1e-9);
        let (mut best, mut at) = (0.0, a);
        for (k, &q) in p.iter().enumerate().take(b).skip(a + 1) {
            let dd = len3(sub3(q, add3(p[a], mul3(ab, (dot3(sub3(q, p[a]), ab) / l2).clamp(0.0, 1.0)))));
            if dd > best { best = dd; at = k; }
        }
        if best > eps { keep[at] = true; dp(p, a, at, eps, keep); dp(p, at, b, eps, keep); }
    }
    for j in 0..n {
        if !joint(j, nodes) { continue; }
        for &c in &kids[j] {
            let (mut run, mut cur) = (vec![j], c);
            loop { run.push(cur); if joint(cur, nodes) { break; } cur = kids[cur][0]; }
            if run.len() < 3 { continue; }
            let p: Vec<V3> = run.iter().map(|&i| nodes[i].p).collect();
            let mut keep = vec![false; p.len()];
            keep[0] = true; *keep.last_mut().unwrap() = true;
            dp(&p, 0, p.len() - 1, eps, &mut keep);
            let mut arc = vec![0.0f32; p.len()];
            for k in 1..p.len() { arc[k] = arc[k - 1] + len3(sub3(p[k], p[k - 1])); }
            let mut a = 0;
            for k in 1..p.len() {
                if !keep[k] { continue; }
                for m in a + 1..k {
                    let t = ((arc[m] - arc[a]) / (arc[k] - arc[a]).max(1e-6)).clamp(0.0, 1.0);
                    nodes[run[m]].p = add3(p[a], mul3(sub3(p[k], p[a]), t));
                }
                a = k;
            }
        }
    }
}

impl Tree {
    pub fn grow(crown: &[P], trunk: Option<&[P]>, sp: &Species, season: &Season, sun: V3, seed: u64) -> Tree {
        let (ox, oy) = (crown.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor(), crown.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor());
        let q = |p: &P| (((p.0 - ox) * 64.0).round() / 64.0, ((p.1 - oy) * 64.0).round() / 64.0);
        let c: Vec<P> = crown.iter().map(q).collect();
        let t: Option<Vec<P>> = trunk.map(|t| t.iter().map(q).collect());
        let mut tree = Self::grow_local(&c, t.as_deref(), sp, season, sun, seed);
        let mv = |p: &mut P| { p.0 += ox; p.1 += oy; };
        for l in &mut tree.limbs { l.pts.iter_mut().for_each(mv); }
        for c in &mut tree.clumps { mv(&mut c.at); }
        for t in &mut tree.touches { t.pts.iter_mut().for_each(mv); }
        tree.crown.iter_mut().for_each(mv); mv(&mut tree.foot); mv(&mut tree.fork);
        tree
    }

    fn grow_local(crown: &[P], trunk: Option<&[P]>, sp: &Species, season: &Season, sun: V3, seed: u64) -> Tree {
        let mut rng = Rng::new(seed ^ 0x00a4_72ee);
        let crown = if crown.len() < 12 { soften(crown, 3) } else { crown.to_vec() };
        let (x0, y0, x1, y1) = bounds_of(&crown);
        let (hc, wc, cx) = ((y1 - y0).max(4.0), (x1 - x0).max(4.0), 0.5 * (x0 + x1));
        let (d, twig_w, pollard) = ((sp.step * hc).max(0.5), (sp.twig_w * (hc / 400.0).sqrt()).max(0.2), sp.scaffold.1 == 0);
        let mut trunk_line: Vec<P> = match trunk {
            Some(t) if t.len() >= 2 => t.to_vec(),
            Some(t) if t.len() == 1 => vec![t[0], if pollard { (t[0].0, y1 - 0.02 * hc) } else { (t[0].0 + rng.normal() * 0.03 * wc, lerp(y1, y0, 0.3)) }],
            _ => {
                let foot = (cx + rng.normal() * 0.03 * wc, y1 + if pollard { 0.5 * hc } else { 0.45 * hc });
                vec![foot, if pollard { (foot.0, y1 - 0.02 * hc) } else { (cx + rng.normal() * 0.04 * wc, lerp(y1, y0, 0.3)) }]
            }
        };
        let (want_top, top) = (y1 - sp.leader * hc, *trunk_line.last().unwrap());
        if !pollard && top.1 > want_top + d {
            let (bx, by) = (cx + rng.normal() * 0.05 * wc, want_top);
            let k = ((top.1 - by) / (2.5 * d)).ceil().max(1.0) as usize;
            let prev = trunk_line[trunk_line.len().saturating_sub(2)];
            let lean = (top.0 - prev.0) / (prev.1 - top.1).abs().max(1.0);
            for i in 1..=k {
                let t = i as f32 / k as f32;
                trunk_line.push((lerp(top.0 + lean * (top.1 - by) * t, bx, t * t) + rng.normal() * sp.crook * d * 0.8, lerp(top.1, by, t)));
            }
        }
        let (foot, tpts, crook) = (trunk_line[0], resample(&trunk_line, d), Fbm::new(seed as u32 ^ 0x7c0c, 2, 6.0));
        let mut nodes: Vec<Node> = tpts.iter().enumerate().map(|(i, p)| {
            let wob = if i > 0 && i + 1 < tpts.len() { crook.get(i as f32, 0.3) * d * 0.25 * sp.crook } else { 0.0 };
            Node { p: [p.0 + wob, p.1, 0.0], parent: if i == 0 { ROOT } else { i - 1 }, dir: [0.0, -1.0, 0.0], head: [0.0, -1.0, 0.0], bias: [0.0; 3], grow: false, kids: 1, trunk: true }
        }).collect();
        let nt = nodes.len();
        (nodes[nt - 1].kids, nodes[nt - 1].grow) = (0, true);
        if nt >= 2 { nodes[nt - 1].dir = unit3(sub3(nodes[nt - 1].p, nodes[nt - 2].p)); }
        let in_crown: Vec<usize> = (0..nt - 1).filter(|&i| nodes[i].p[1] < y1 - 0.02 * hc && nodes[i].p[1] > nodes[nt - 1].p[1]).collect();
        if pollard {
            for n in &mut nodes[nt.saturating_sub(3)..nt] { n.grow = true; }
        } else if !in_crown.is_empty() {
            let k = rng.range(sp.scaffold.0 as f32, sp.scaffold.1 as f32 + 1.0) as usize;
            let mut pick: Vec<usize> = vec![];
            for _ in 0..k * 4 {
                if pick.len() >= k { break; }
                let i = in_crown[(rng.f() * in_crown.len() as f32) as usize % in_crown.len()];
                if pick.iter().all(|&j| (i as i32 - j as i32).abs() >= 2) { pick.push(i); }
            }
            for i in pick { nodes[i].grow = true; }
        }

        let voids = Fbm::new(seed as u32 ^ 0x6a95, 3, sp.void_size * wc);
        let area = (0.5 * (0..crown.len()).map(|i| { let (p, q) = (crown[i], crown[(i + 1) % crown.len()]); p.0 * q.1 - q.0 * p.1 }).sum::<f32>()).abs();
        let want = ((area / (d * d)) * sp.density).clamp(60.0, 5000.0) as usize;
        let (mut attr, mut tries) = (Vec::with_capacity(want), 0);
        while attr.len() < want && tries < want * 40 {
            tries += 1;
            let (x, y) = (rng.range(x0, x1), rng.range(y0, y1));
            if !inside_poly(&crown, x, y) { continue; }
            let Some((l, r)) = poly_span(&crown, y) else { continue };
            let (hw, mid) = (0.5 * (r - l), 0.5 * (l + r));
            let zmax = sp.depth * (hw * hw - (x - mid).powi(2)).max(0.0).sqrt();
            let e = edge_dist(&crown, x, y) / (0.5 * wc.min(hc));
            let zs = if rng.chance(sp.shell) {
                let s = rng.range(0.7, 1.0);
                if e > 0.5 && rng.chance(sp.shell) { continue; }
                if rng.chance(0.5) { s } else { -s }
            } else { rng.range(-1.0, 1.0) };
            let z = zs * zmax;
            if sp.voids > 0.0 && rng.f() < smoothstep(0.35 - sp.voids * 0.6, 0.35, -voids.get(x - x0 + 0.6 * z, y - y0 - 0.3 * z)) * sp.voids * 1.6 { continue; }
            attr.push([x, y, z]);
        }

        let (di, dk) = (sp.influence * d, sp.kill * d);
        let key = |p: V3| ((p[0] / di).floor() as i32, (p[1] / di).floor() as i32);
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() { grid.entry(key(n.p)).or_default().push(i); }
        let (mut alive, max_iter, mut idle) = (vec![true; attr.len()], ((hc + wc) / d * 2.5) as usize + 40, 0);
        for _ in 0..max_iter {
            let (mut pull, mut any): (HashMap<usize, V3>, bool) = (HashMap::new(), false);
            for (ai, &a) in attr.iter().enumerate() {
                if !alive[ai] { continue; }
                any = true;
                let (kx, ky) = key(a);
                let mut best = (f32::MAX, ROOT);
                for gx in kx - 1..=kx + 1 {
                    for gy in ky - 1..=ky + 1 {
                        if let Some(v) = grid.get(&(gx, gy)) {
                            for &ni in v { let dd = len3(sub3(a, nodes[ni].p)); if dd < best.0 { best = (dd, ni); } }
                        }
                    }
                }
                if best.1 == ROOT { continue; }
                if best.0 < dk { alive[ai] = false; continue; }
                if best.0 < di && nodes[best.1].grow {
                    let e = pull.entry(best.1).or_insert([0.0; 3]);
                    *e = add3(*e, unit3(sub3(a, nodes[best.1].p)));
                }
            }
            if !any { break; }
            if pull.is_empty() {
                idle += 1; if idle > 60 { break; }
                let tip = (0..nodes.len()).rev().find(|&i| nodes[i].grow).unwrap_or(nodes.len() - 1);
                if let Some(t) = attr.iter().zip(&alive).filter(|(_, a)| **a).map(|(p, _)| *p).min_by(|a, b| len3(sub3(*a, nodes[tip].p)).total_cmp(&len3(sub3(*b, nodes[tip].p)))) {
                    let dir = unit3(sub3(t, nodes[tip].p));
                    let p = add3(nodes[tip].p, mul3(dir, d));
                    nodes[tip].kids += 1;
                    let i = nodes.len();
                    nodes.push(Node { p, parent: tip, dir, head: dir, bias: [0.0; 3], grow: true, kids: 0, trunk: false });
                    grid.entry(key(p)).or_default().push(i);
                }
                continue;
            }
            idle = 0;
            let mut ks: Vec<usize> = pull.keys().copied().collect();
            ks.sort_unstable();
            for ni in ks {
                let n = &nodes[ni];
                if n.kids >= if n.trunk { 2 } else { 3 } { continue; }
                let mut dir = add3(add3(add3(add3(unit3(pull[&ni]), mul3(n.dir, sp.inertia)), [0.0, -sp.up, 0.0]), mul3(unit3([n.p[0] - cx, 0.0, n.p[2] * 0.6]), sp.out)), mul3(unit3([rng.normal(), rng.normal(), rng.normal()]), sp.crook));
                let mut bias = mul3(n.bias, 0.85);
                if rng.chance(sp.kink) { bias = mul3(unit3([rng.normal(), rng.normal() * 0.6, rng.normal()]), 0.9); }
                dir = unit3(add3(dir, bias));
                if n.parent != ROOT && dot3(dir, n.dir) < 0.57 { dir = unit3(add3(dir, mul3(n.dir, 0.9))); }
                let lateral = n.kids > 0;
                if sp.is_angular() && !lateral && n.parent != ROOT && !n.trunk {
                    for _ in 0..4 { if dot3(dir, n.head) >= 0.34 { break; } dir = unit3(add3(dir, mul3(n.head, 0.6))); }
                }
                let head = if lateral || n.trunk { dir } else { unit3(add3(mul3(n.head, 0.7), mul3(dir, 0.3))) };
                if dir[1] > 0.6 && !pollard { dir[1] = 0.6; dir = unit3(dir); }
                let p = add3(n.p, mul3(dir, d));
                if grid.get(&key(p)).is_some_and(|v| v.iter().any(|&j| len3(sub3(nodes[j].p, p)) < 0.35 * d)) { continue; }
                nodes[ni].kids += 1;
                let i = nodes.len();
                nodes.push(Node { p, parent: ni, dir, head, bias, grow: true, kids: 0, trunk: false });
                grid.entry(key(p)).or_default().push(i);
            }
        }
        for _ in 0..sp.smooth {
            let (n, mut child, mut count) = (nodes.len(), vec![ROOT; nodes.len()], vec![0u8; nodes.len()]);
            for (i, nd) in nodes.iter().enumerate() { if nd.parent != ROOT { child[nd.parent] = i; count[nd.parent] += 1; } }
            let old: Vec<V3> = nodes.iter().map(|n| n.p).collect();
            for i in 0..n {
                if nodes[i].parent != ROOT && count[i] == 1 && !nodes[i].trunk {
                    nodes[i].p = add3(mul3(old[i], 0.5), mul3(add3(old[nodes[i].parent], old[child[i]]), 0.25));
                }
            }
        }
        if sp.is_angular() { straighten(&mut nodes, sp.angular * 0.5 * d); }

        let (n, pexp) = (nodes.len(), sp.pipe);
        let mut wp = vec![0.0f32; n];
        for i in (0..n).rev() {
            if wp[i] == 0.0 { wp[i] = twig_w.powf(pexp); }
            if nodes[i].parent != ROOT { wp[nodes[i].parent] += wp[i]; }
        }
        let wraw: Vec<f32> = wp.iter().map(|v| v.powf(1.0 / pexp)).collect();
        let target = (sp.trunk * hc).max(twig_w * 2.0);
        let g = if wraw[0] > twig_w * 1.01 { (target / twig_w).ln() / (wraw[0] / twig_w).ln() } else { 1.0 };
        let mut width: Vec<f32> = wraw.iter().map(|&w| twig_w * (w / twig_w).max(1.0).powf(g)).collect();
        let tlen = nodes[nt - 1].p[1] - nodes[0].p[1];
        for (i, w) in width.iter_mut().enumerate().take(nt) {
            let t = ((nodes[i].p[1] - nodes[0].p[1]) / tlen.min(-1.0)).clamp(0.0, 1.0);
            *w = w.max(if nodes[i].p[1] > y1 - 0.05 * hc { target * (1.0 - 0.3 * t) } else { 0.0 }) * (1.0 + 0.55 * (-t * 16.0).exp());
        }
        let mut kids = vec![vec![]; n];
        for i in 1..n { if nodes[i].parent != ROOT { kids[nodes[i].parent].push(i); } }
        let (mut limbs, mut stack) = (Vec::new(), vec![(0usize, None, 0u32)]);
        while let Some((start, parent, order)) = stack.pop() {
            let (li, mut pts, mut w, mut z) = (limbs.len(), vec![], vec![], vec![]);
            if nodes[start].parent != ROOT {
                let q = nodes[start].parent;
                pts.push((nodes[q].p[0], nodes[q].p[1])); w.push(width[start].min(width[q])); z.push(nodes[q].p[2]);
            }
            let mut cur = start;
            loop {
                pts.push((nodes[cur].p[0], nodes[cur].p[1])); w.push(width[cur]); z.push(nodes[cur].p[2]);
                let ks = &kids[cur];
                if ks.is_empty() { break; }
                let main = *ks.iter().max_by(|a, b| width[**a].total_cmp(&width[**b])).unwrap();
                for &k in ks { if k != main { stack.push((k, Some(li), order + 1)); } }
                cur = main;
            }
            limbs.push(Limb { pts, w, z, order, parent, twig: false, lead: false });
        }
        let nl = limbs.len();
        for li in 0..nl {
            let l = limbs[li].clone();
            let m = l.pts.len();
            if m < 2 || l.order == 0 { continue; }
            let sprout = |rng: &mut Rng, at: usize, k: f32, side: f32, lead: bool, limbs: &mut Vec<Limb>| {
                let p = l.pts[at];
                let base = if at == 0 { (l.pts[1].0 - p.0, l.pts[1].1 - p.1) } else { (p.0 - l.pts[at - 1].0, p.1 - l.pts[at - 1].1) };
                let lo = if sp.is_angular() { 0.7 } else { 0.45 };
                let mut a = base.1.atan2(base.0) + if side == 0.0 { rng.normal() * 0.25 * sp.twig_spread } else { side * sp.twig_spread * rng.range(lo, 1.0) + rng.normal() * 0.12 };
                let tl = sp.twig_len * d * rng.range(0.6, 1.3) * k;
                let (mut pts, mut z, mut cur) = (vec![p], vec![l.z[at]], p);
                for s in 0..3 {
                    let mut sa = if s % 2 == 0 { 1.0 } else { -1.0 };
                    if sp.is_angular() && side != 0.0 { sa *= side; }
                    a += sp.twig_zig * sa * rng.range(0.3, 0.8);
                    let hang = sp.twig_droop * (s as f32 + 1.0) / 3.0;
                    let (dx, dy) = (a.cos() * (1.0 - 0.8 * hang), lerp(a.sin(), 1.0, hang));
                    let dl = (dx * dx + dy * dy).sqrt().max(1e-6);
                    cur = (cur.0 + dx / dl * tl / 3.0, cur.1 + dy / dl * tl / 3.0);
                    pts.push(cur); z.push(l.z[at] + rng.normal() * tl * 0.2);
                }
                let w0 = (l.w[at] * 0.6).min(twig_w * 0.9).max(0.15);
                let w = (0..pts.len()).map(|i| (w0 * (1.0 - 0.6 * i as f32 / 3.0)).max(0.12)).collect();
                limbs.push(Limb { pts, w, z, order: l.order + 1, parent: Some(li), twig: true, lead });
            };
            for j in 0..(sp.twigs + rng.f()) as usize {
                let at = if j == 0 { m - 1 } else { (m - 1).saturating_sub(j).max(1) };
                let side = if j == 0 { 0.0 } else if j % 2 == 1 { 1.0 } else { -1.0 };
                sprout(&mut rng, at, if j == 0 { 1.0 } else { 0.85 }, side, j == 0, &mut limbs);
            }
            for at in 1..m - 1 {
                if l.w[at] < twig_w * sp.leafy_w * 1.6 && rng.chance(sp.twig_along) {
                    let side = if rng.chance(0.5) { 1.0 } else { -1.0 };
                    sprout(&mut rng, at, 0.8, side, false, &mut limbs);
                }
            }
        }

        let (r0, mut clumps, keep, zspan) = (sp.clump * hc * season.size, Vec::new(), Fbm::new(seed as u32 ^ 0x1eaf, 2, 0.12 * wc), (sp.depth * 0.5 * wc).max(1.0));
        if r0 > 0.2 {
            for (li, l) in limbs.iter().enumerate() {
                if l.order == 0 { continue; }
                let (step, mut acc) = (d / sp.leafiness.max(0.05), rng.range(0.0, d / sp.leafiness.max(0.05)));
                for i in 1..l.pts.len() {
                    if l.w[i] >= twig_w * sp.leafy_w { continue; }
                    let (a, b) = (l.pts[i - 1], l.pts[i]);
                    let sl = dist2(a, b);
                    let mut t = acc;
                    while t < sl {
                        let f = t / sl.max(1e-6);
                        let (x, y, zz) = (lerp(a.0, b.0, f), lerp(a.1, b.1, f), lerp(l.z[i - 1], l.z[i], f));
                        t += step * rng.range(0.7, 1.3);
                        let dead_keep = season.winter && rng.chance(sp.marcescent) && smoothstep(y1, y0, y) < 0.65;
                        if season.winter && !dead_keep { continue; }
                        if !season.winter && season.leaf < 1.0 && 0.5 + 0.4 * keep.get(x - x0, y - y0) + 0.3 * (rng.f() - 0.5) > season.leaf { continue; }
                        let r = r0 * rng.range(0.7, 1.25) * if dead_keep { 0.6 } else { 1.0 };
                        let (dx, dy) = ((b.0 - a.0) / sl.max(1e-6), (b.1 - a.1) / sl.max(1e-6));
                        let off = rng.normal() * 0.4 * r;
                        let (cx2, cy2) = (x - dy * off, y + dx * off + sp.hang * r * sp.squash);
                        let along = dy.atan2(dx);
                        let along = if along > PI / 2.0 { along - PI } else if along < -PI / 2.0 { along + PI } else { along };
                        let tilt = if sp.squash < 1.0 { along * 0.4 } else { 0.0 } + rng.normal() * 0.15;
                        let outer = (edge_dist(&crown, cx2, cy2) / (0.25 * wc)).min(1.0);
                        let turn = if dead_keep { 1.0 } else { (season.turn * (0.55 + 0.45 * (1.0 - outer) + 0.35 * keep.get(y - y0, x - x0))).clamp(0.0, 1.0) };
                        clumps.push(Clump { at: (cx2, cy2), z: zz + rng.normal() * 0.3 * r, depth: (zz / zspan).clamp(-1.0, 1.0), r, squash: sp.squash * rng.range(0.85, 1.15), tilt, fill: (sp.fill * rng.range(0.85, 1.1) * if dead_keep { 0.6 } else { lerp(0.75, 1.0, season.leaf) }).min(1.0), lit: 0.0, shade: 0.0, turn, dead: dead_keep, limb: li });
                    }
                    acc = t - sl;
                }
            }
        }
        clumps.sort_by(|a, b| a.z.total_cmp(&b.z));
        let sun = unit3(sun);
        if !clumps.is_empty() {
            let rmean = clumps.iter().map(|c| c.r).sum::<f32>() / clumps.len() as f32;
            let pos: Vec<V3> = clumps.iter().map(|c| [c.at.0, c.at.1, c.z]).collect();
            let radii: Vec<f32> = clumps.iter().map(|c| c.r).collect();
            let fills: Vec<f32> = clumps.iter().map(|c| c.fill).collect();
            let res = light_clumps(&pos, &radii, &fills, sun, [cx, 0.5 * (y0 + y1), 0.0], [0.5 * wc, 0.5 * hc, zspan], &LightSpec { cell: rmean * 1.5, t_min: 0.6, perp2_k: 1.0, shade_k: 0.3, facing_pow: 1.2, outer_lo: 0.2, outer_hi: 0.9, outer_base: 0.45, shade_att: 0.75 });
            for (c, (lit, shade)) in clumps.iter_mut().zip(res) { c.lit = lit; c.shade = shade; }
        }
        let grain = if clumps.is_empty() { r0.max(1.0) } else { clumps.iter().map(|c| c.r).sum::<f32>() / clumps.len() as f32 };
        let touch_w = (sp.touch * hc * season.size.sqrt() * sp.touch_w).max(0.35);
        let mut tree = Tree { species: sp.name.clone(), limbs, clumps, touches: vec![], crown, foot, fork: (nodes[nt - 1].p[0], nodes[nt - 1].p[1]), height: hc, step: d, grain, touch_w, sun, seed, twig_w, angular: sp.is_angular(), ragged: sp.ragged };
        tree.touches = tree.lay_touches(sp, season, &mut rng);
        tree
    }

    fn lay_touches(&self, sp: &Species, season: &Season, rng: &mut Rng) -> Vec<Touch> {
        let (mut out, tl, s) = (Vec::new(), sp.touch * self.height * season.size.sqrt(), self.sun);
        for (ci, c) in self.clumps.iter().enumerate() {
            let (n, (st, ct)) = (((sp.touches * c.fill * (c.r / self.grain.max(0.1)).powi(2)) + rng.f()) as usize, c.tilt.sin_cos());
            for _ in 0..n {
                let (a, rr) = (rng.range(0.0, TAU), rng.f().powf(0.35));
                let (u, v) = (a.cos() * rr, a.sin() * rr);
                let (ox, oy) = (u * c.r, v * c.r * c.squash);
                let p = (c.at.0 + ox * ct - oy * st, c.at.1 + ox * st + oy * ct);
                let k = (1.0 - sp.droop - sp.flat).max(0.0);
                let (mut dx, mut dy) = (u * k + rng.normal() * 0.45, v * k + sp.droop + rng.normal() * 0.3 * (1.0 - sp.flat));
                if sp.flat > 0.0 { dx += sp.flat * if u >= 0.0 { 1.0 } else { -1.0 }; dy *= 1.0 - 0.6 * sp.flat; }
                let dl = (dx * dx + dy * dy).sqrt().max(1e-6);
                (dx, dy) = (dx / dl, dy / dl);
                let l = tl * rng.range(0.7, 1.3);
                let p1 = (p.0 + dx * l * 0.6, p.1 + dy * l * 0.6);
                let (hs, hc) = (sp.hook * rng.range(0.4, 1.2) * if rng.chance(0.5) { 1.0 } else { -1.0 }).sin_cos();
                let p2 = (p1.0 + (dx * hc - dy * hs) * l * 0.4, p1.1 + (dx * hs + dy * hc) * l * 0.4);
                let w3 = (1.0 - u * u - v * v).max(0.0).sqrt();
                let lit = (c.lit * (0.8 + 0.3 * (u * s[0] + v * s[1] + w3 * s[2]).clamp(-1.0, 1.0)) + rng.normal() * 0.06).clamp(0.0, 1.0);
                out.push(Touch { pts: [p, p1, p2], w: self.touch_w, lit, z: c.z + w3 * c.r * 0.5, turn: c.turn, dead: c.dead, clump: ci });
            }
        }
        out.sort_by(|a, b| a.z.total_cmp(&b.z));
        out
    }

    fn geoms(&self) -> Vec<ClumpGeom> { self.clumps.iter().map(|c| ClumpGeom { at: c.at, z: c.z, r: c.r, squash: c.squash, tilt: c.tilt, fill: c.fill, lit: c.lit }).collect() }
    fn style(&self) -> ClumpStyle { ClumpStyle { ragged: self.ragged, lobe_amp: 0.35, lo: 0.55, hi: 1.05, box_pad: 1.4, leaf_period: self.grain * 0.4, mask_lo: 0.42, mask_hi: 0.58, local_base: 0.8, local_amp: 0.3, rotated_uv: true, seed: self.seed } }
    pub fn leaves_where(&self, f: Frame, pick: impl Fn(&Clump) -> bool) -> Mask { raster_clumps_mask(f, &self.geoms(), &self.style(), |k| pick(&self.clumps[k])) }
    pub fn leaves(&self, f: Frame) -> Mask { self.leaves_where(f, |_| true) }
    pub fn light(&self, f: Frame) -> Mask {
        let (g, st) = (self.geoms(), self.style());
        let order: Vec<usize> = (0..g.len()).collect();
        let mask = raster_clumps_mask(f, &g, &st, |_| true);
        raster_clumps_light(f, &g, &order, self.sun, &st, &mask)
    }
    pub fn wood(&self, f: Frame, lo: f32, hi: f32) -> Mask {
        let mut shape = Shape::new();
        for l in &self.limbs {
            let (n, mut i) = (l.pts.len(), 0);
            while i < n {
                if !(l.w[i] >= lo && l.w[i] < hi) { i += 1; continue; }
                let s = i;
                while i < n && l.w[i] >= lo && l.w[i] < hi { i += 1; }
                let (a, b) = (s.saturating_sub(1), (i + 1).min(n));
                if b - a >= 2 { shape = shape.ribbon(&l.pts[a..b], &l.w[a..b]); }
            }
        }
        Mask::from_shape(f, shape)
    }
    pub fn trunk(&self, f: Frame) -> Mask {
        Mask::from_shape(f, self.limbs.iter().filter(|l| l.order == 0 && l.pts.len() >= 2).fold(Shape::new(), |s, l| s.ribbon(&l.pts, &l.w)))
    }
    pub fn mask(&self, f: Frame) -> Mask { self.leaves(f).union(&self.wood(f, 0.0, f32::MAX)) }
    pub fn crown_mask(&self, f: Frame) -> Mask { Mask::from_shape(f, Shape::new().poly(&self.crown)) }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for l in &self.limbs { for p in &l.pts { b = (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)); } }
        for c in &self.clumps { let r = c.r * 1.3; b = (b.0.min(c.at.0 - r), b.1.min(c.at.1 - r), b.2.max(c.at.0 + r), b.3.max(c.at.1 + r)); }
        b
    }
}

#[derive(Clone, Debug)]
pub struct Group { pub trees: Vec<Tree>, pub scale: Vec<f32>, pub haze: Vec<f32>, pub horizon: f32 }
#[derive(Clone, Debug)]
pub struct GroupSpec { pub extra: usize, pub horizon: Option<f32>, pub recede: f32, pub air: f32, pub spread: f32, pub narrow: f32, pub sun: V3 }
impl Default for GroupSpec { fn default() -> Self { GroupSpec { extra: 3, horizon: None, recede: 1.5, air: 0.5, spread: 0.5, narrow: 0.3, sun: [-0.55, -0.75, 0.35] } } }

impl Group {
    pub fn grow(crowns: &[Vec<P>], trunks: &[Option<Vec<P>>], species: &[Species], season: &Season, foot: Option<f32>, spec: &GroupSpec, seed: u64) -> Group {
        let mut rng = Rng::new(seed ^ 0x9e0_f1e1d);
        let (mut trees, mut feet) = (Vec::new(), Vec::new());
        for (i, c) in crowns.iter().enumerate() {
            let (sp, (_, y0, _, y1)) = (&species[i % species.len()], bounds_of(c));
            let cx = c.iter().map(|p| p.0).sum::<f32>() / c.len() as f32;
            let tr = trunks.get(i).cloned().flatten().or_else(|| foot.map(|fy| vec![(cx, fy)]));
            let t = Tree::grow(c, tr.as_deref(), sp, season, spec.sun, seed.wrapping_mul(131).wrapping_add(i as u64));
            feet.push((t.foot, y1 - y0, c.clone(), sp.clone()));
            trees.push((1.0, t, 1.0, 0.0));
        }
        let (fy, mean_h) = (feet.iter().map(|f| f.0.1).sum::<f32>() / feet.len().max(1) as f32, feet.iter().map(|f| f.1).sum::<f32>() / feet.len().max(1) as f32);
        let horizon = spec.horizon.unwrap_or(fy - 0.6 * mean_h);
        let (xs0, xs1) = feet.iter().fold((f32::MAX, f32::MIN), |b, f| (b.0.min(f.0.0), b.1.max(f.0.0)));
        let spanx = (xs1 - xs0).max(mean_h);
        for k in 0..spec.extra {
            let (ft, _, c, sp) = &feet[(rng.f() * feet.len() as f32) as usize % feet.len()];
            let dist = 1.0 + rng.range(0.15, 1.0) * spec.recede;
            let (s, x) = (1.0 / dist, lerp(xs0 - spec.spread * spanx, xs1 + spec.spread * spanx, rng.f()));
            let (nfy, flip, narrow) = (horizon + (fy - horizon) * s, if rng.chance(0.5) { -1.0 } else { 1.0 }, rng.chance(spec.narrow));
            let (sx, sy) = (s * if narrow { rng.range(0.45, 0.65) } else { rng.range(0.8, 1.2) }, s * if narrow { rng.range(1.05, 1.3) } else { rng.range(0.85, 1.1) });
            let wob = Fbm::new((seed as u32).wrapping_add(k as u32 * 977), 2, 0.9);
            let cc: Vec<P> = c.iter().enumerate().map(|(i, p)| {
                let a = i as f32 / c.len() as f32 * TAU;
                let r = 1.0 + 0.12 * wob.get(a.cos(), a.sin());
                (x + flip * (p.0 - ft.0) * sx * r, nfy + (p.1 - ft.1) * sy * r)
            }).collect();
            let t = Tree::grow(&cc, Some(&[(x, nfy)]), sp, season, spec.sun, seed.wrapping_mul(977).wrapping_add(k as u64 + 100));
            trees.push((dist, t, s, 1.0 - (-(dist - 1.0) * spec.air).exp()));
        }
        trees.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.foot.1.total_cmp(&b.1.foot.1)));
        Group { scale: trees.iter().map(|t| t.2).collect(), haze: trees.iter().map(|t| t.3).collect(), trees: trees.into_iter().map(|t| t.1).collect(), horizon }
    }
    pub fn shadow(&self, f: Frame) -> Mask {
        Mask::from_shape(f, self.trees.iter().fold(Shape::new(), |shape, t| {
            let (x0, _, x1, _) = t.bounds();
            let w = (x1 - x0) * 0.55;
            let h = (w * 0.12).max(1.0);
            shape.ellipse(t.foot.0 - self.trees[0].sun[0].signum() * w * 0.45, t.foot.1 + h * 0.3, w, h)
        }))
    }
}
