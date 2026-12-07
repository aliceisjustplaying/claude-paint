//! Brush footprints for engine 7.

use super::Rect;
use crate::bristle::{FINE_RB, Gesture, Held, Kind, LEN_MAX, Orient, ROOT_MAX, Tool, footprint, wander};

pub struct Footprint;

impl Footprint {
    pub fn exact(held: &Held, g: &Gesture, id: u32, scale: f32, w: usize, h: usize) -> Option<Rect> {
        let r = if held.tool.point > 0.0 { bound(&held.tool, &g.pts, g.shake, g.orient, Some(g), scale, w, h) } else { hairs(held, g, id, scale, w, h) };
        within(r?, Self::conservative(&held.tool, g, scale, w, h)?)
    }
    pub fn conservative(tool: &Tool, g: &Gesture, scale: f32, w: usize, h: usize) -> Option<Rect> { footprint(tool, &g.pts, g.shake, scale, w, h) }
    pub fn planned(tool: &Tool, pts: &[(f32, f32)], shake: f32, orient: Orient, scale: f32, w: usize, h: usize) -> Option<Rect> {
        within(bound(tool, pts, shake, orient, None, scale, w, h)?, footprint(tool, pts, shake, scale, w, h)?)
    }
    pub fn tile_reach(strokes: impl IntoIterator<Item = ((f32, f32), Rect)>, scale: f32) -> (f32, f32) {
        let (mut rx, mut ry): (Vec<f32>, Vec<f32>) = strokes.into_iter().map(|((cx, cy), r)| {
            let (px, py) = (cx * scale, cy * scale);
            ((px - r.0 as f32).max(r.2 as f32 - px) / scale, (py - r.1 as f32).max(r.3 as f32 - py) / scale)
        }).unzip();
        let at = |v: &mut Vec<f32>| { v.sort_by(f32::total_cmp); v.get(((v.len() as f32 * 0.9) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0) };
        (at(&mut rx), at(&mut ry))
    }
}

fn within(r: Rect, c: Rect) -> Option<Rect> { let r = (r.0.max(c.0), r.1.max(c.1), r.2.min(c.2), r.3.min(c.3)); (r.2 > r.0 && r.3 > r.1).then_some(r) }
const NORMAL_MAX: f32 = 2.0 * 1.732;

fn roots(kind: Kind) -> (f32, f32, f32) {
    let j = 0.02 * NORMAL_MAX;
    let (rx, ry, r) = match kind {
        Kind::Round | Kind::Rigger | Kind::Blender => (1.0, 1.0, 1.0),
        Kind::Filbert => (1.0, 0.3, 1.0),
        Kind::Flat => (1.0, 0.18, 1.0f32.hypot(0.18)),
        Kind::Fan => { let (rx, ry) = (0.95f32.sin(), 0.35 * (1.0 - 0.95f32.cos()) + 0.04); (rx, ry, rx.hypot(ry)) }
    };
    ((rx + j).min(ROOT_MAX), (ry + j).min(ROOT_MAX), (r + j * std::f32::consts::SQRT_2).min(ROOT_MAX * std::f32::consts::SQRT_2))
}

fn walk(pts: &[(f32, f32)], s: f32, step: f32, mut f: impl FnMut(f32, f32, (f32, f32), (f32, f32))) {
    let pts: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * s, y * s)).collect();
    let path = if pts.len() >= 2 { crate::path::densify(&pts) } else { vec![pts[0], pts[0]] };
    let mut arc = vec![0.0f32; path.len()];
    for i in 1..path.len() { arc[i] = arc[i - 1] + ((path[i].0 - path[i - 1].0).powi(2) + (path[i].1 - path[i - 1].1).powi(2)).sqrt(); }
    let (total, mut seg, mut last_dir) = (arc[arc.len() - 1], 0usize, (1.0f32, 0.0f32));
    let nsteps = ((total / step).ceil() as usize).max(1);
    for k in 0..=nsteps {
        let d = (k as f32 * step).min(total);
        while seg + 1 < path.len() - 1 && arc[seg + 1] < d { seg += 1; }
        let seg_len = (arc[seg + 1] - arc[seg]).max(1e-6);
        let f0 = ((d - arc[seg]) / seg_len).clamp(0.0, 1.0);
        let ((ax, ay), (bx, by)) = (path[seg], path[seg + 1]);
        let dir = if seg_len > 1e-3 { ((bx - ax) / seg_len, (by - ay) / seg_len) } else { last_dir };
        last_dir = dir;
        f(d, total, (ax + (bx - ax) * f0, ay + (by - ay) * f0), dir);
    }
}

fn theta(orient: Orient, dir: (f32, f32)) -> f32 {
    match orient { Orient::Across => dir.1.atan2(dir.0) + std::f32::consts::FRAC_PI_2, Orient::Along => dir.1.atan2(dir.0), Orient::Fixed(a) => a }
}
fn hair_rb(tool: &Tool, s: f32) -> f32 { (tool.hair_radius() * s).max(if tool.point > 0.0 { FINE_RB } else { 0.55 }) }
fn bend_rate(tool: &Tool, step: f32, s: f32) -> f32 {
    (1.0 - (-(step / s) / (tool.length * (0.25 + 0.75 * (1.0 - tool.stiffness)).max(0.0) + 1e-3)).exp()).clamp(0.0, 1.0)
}

fn reach(tool: &Tool, b: (f32, f32, f32, f32), rk: f32, off: f32, w: usize, h: usize) -> Option<Rect> {
    let pad = (if tool.push > 0.0 { (rk + 1.0).max(rk + std::f32::consts::FRAC_1_SQRT_2 + 0.875 * off + 0.5) } else { rk + 1.0 }) + 1.0;
    let (x0, y0, x1, y1) = (b.0 - pad, b.1 - pad, b.2 + pad, b.3 + pad);
    if b.0 > b.2 || b.1 > b.3 || !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) { return None; }
    let c = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
    let r = (c(x0.floor(), w), c(y0.floor(), h), c(x1.ceil() + 1.0, w), c(y1.ceil() + 1.0, h));
    (r.2 > r.0 && r.3 > r.1).then_some(r)
}

fn hairs(held: &Held, g: &Gesture, id: u32, s: f32, w: usize, h: usize) -> Option<Rect> {
    if g.pts.is_empty() { return None; }
    let (tool, rb) = (&held.tool, hair_rb(&held.tool, s));
    let (step, tip) = (rb.max(1.25), held.bristles.iter().enumerate().min_by(|a, b| a.1.thresh.total_cmp(&b.1.thresh)).map_or(0, |(i, _)| i));
    let (rate, lw, hs) = (bend_rate(tool, step, s), (tool.width * 2.5 + 6.0) * s, id as u64 * 7919);
    let (mut state, mut b) = (vec![((0.0f32, 0.0f32), false); held.bristles.len()], (f32::MAX, f32::MAX, f32::MIN, f32::MIN));
    walk(&g.pts, s, step, |d, total, (hx, hy), dir| {
        let off = g.shake * (0.05 * tool.width + 0.12) * s * (wander(d / lw, hs + 1) + 0.5 * wander(d / (lw * 0.37), hs + 2));
        let (hx, hy) = (hx - dir.1 * off, hy + dir.0 * off);
        let p = (g.pressure_at(if total > 0.0 { d / total } else { 0.5 }) * (1.0 + g.shake * 0.14 * wander(d / (lw * 0.8), hs + 3))).clamp(0.0, 1.0);
        let ((st, ct), half, spread) = (theta(g.orient, dir).sin_cos(), tool.width * 0.5 * s * (0.45 + 0.55 * p) * (1.0 + tool.splay * (p - 0.5)), tool.splay * p * 0.3);
        for (bi, (br, (bend, down))) in held.bristles.iter().zip(state.iter_mut()).enumerate() {
            if (p - br.thresh) / (1.0 - br.thresh).max(1e-3) <= 0.0 && !(bi == tip && p > 0.0) { *down = false; continue; }
            let wv = wander(d / s / tool.width.max(2.0) * 1.3, br.seed) * tool.ragged;
            let (ox, oy) = ((br.rx + wv * 0.12) * half, (br.ry + wv * 0.05) * half);
            let root = (hx + ox * ct - oy * st, hy + ox * st + oy * ct);
            let trail = tool.length * s * br.len * p;
            bend.0 += (-dir.0 * trail + (ox * ct - oy * st) * spread - bend.0) * rate;
            bend.1 += (-dir.1 * trail + (ox * st + oy * ct) * spread - bend.1) * rate;
            let cur = (root.0 + bend.0 * 0.6, root.1 + bend.1 * 0.6);
            b = (b.0.min(cur.0), b.1.min(cur.1), b.2.max(cur.0), b.3.max(cur.1));
            *down = true;
        }
    });
    reach(tool, b, rb, (2.0 * (tool.hair_radius() * s).min(rb)).max(3.0), w, h)
}

fn half_max(tool: &Tool, s: f32, lo: f32, hi: f32) -> f32 {
    let f = |p: f32| (tool.width * 0.5 * s * (0.45 + 0.55 * p) * (1.0 + tool.splay * (p - 0.5))).abs();
    let mut m = f(lo).max(f(hi));
    if tool.splay > 0.0 {
        let v = -(0.45 * tool.splay + 0.55 * (1.0 - 0.5 * tool.splay)) / (1.1 * tool.splay);
        if v > lo && v < hi { m = m.max(f(v)); }
    }
    m
}

#[allow(clippy::too_many_arguments)]
fn bound(tool: &Tool, pts: &[(f32, f32)], shake: f32, orient: Orient, g: Option<&Gesture>, s: f32, w: usize, h: usize) -> Option<Rect> {
    if pts.is_empty() { return None; }
    let (pointed, rb) = (tool.point > 0.0, hair_rb(tool, s));
    let (step, (rx, ry, rr), rag) = (rb.max(1.25), roots(tool.kind), tool.ragged);
    let rate = bend_rate(tool, step, s);
    let (ox, oy, or) = (rx + 0.12 * rag, ry + 0.05 * rag, rr + 0.13 * rag);
    let (lmin, lmax) = ((1.0 - 0.15 * rag * NORMAL_MAX).clamp(0.4, LEN_MAX), (1.0 + 0.15 * rag * NORMAL_MAX).clamp(0.4, LEN_MAX));
    let (trail, drift, breathe) = (tool.length * s, shake.abs() * (0.05 * tool.width + 0.12) * s * 1.5, (shake * 0.14).abs());
    let (mut b, mut bx, mut by) = ((f32::MAX, f32::MAX, f32::MIN, f32::MIN), (0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let relax = |b: &mut (f32, f32), lo: f32, hi: f32| { b.0 += rate * (lo - b.0).min(0.0); b.1 += rate * (hi - b.1).max(0.0); };
    walk(pts, s, step, |d, total, (hx, hy), dir| {
        let (plo, phi) = match g {
            Some(g) => { let p = g.pressure_at(if total > 0.0 { d / total } else { 0.5 }); let (pa, pb) = (p * (1.0 - breathe), p * (1.0 + breathe)); (pa.min(pb).clamp(0.0, 1.0), pa.max(pb).clamp(0.0, 1.0)) }
            None => (0.0, 1.0),
        };
        if phi <= 0.0 { return; }
        let (half, (st, ct)) = (half_max(tool, s, plo, phi), theta(orient, dir).sin_cos());
        let (rot_x, rot_y) = ((ox * ct.abs() + oy * st.abs()).min(or) * half, (ox * st.abs() + oy * ct.abs()).min(or) * half);
        let (spread, ta, tb) = (tool.splay * phi * 0.3, -trail * lmin * plo, -trail * lmax * phi);
        relax(&mut bx, (dir.0 * ta).min(dir.0 * tb) - spread * rot_x, (dir.0 * ta).max(dir.0 * tb) + spread * rot_x);
        relax(&mut by, (dir.1 * ta).min(dir.1 * tb) - spread * rot_y, (dir.1 * ta).max(dir.1 * tb) + spread * rot_y);
        let (sx, sy) = (dir.1.abs() * drift, dir.0.abs() * drift);
        b = (b.0.min(hx - sx - rot_x + 0.6 * bx.0), b.1.min(hy - sy - rot_y + 0.6 * by.0), b.2.max(hx + sx + rot_x + 0.6 * bx.1), b.3.max(hy + sy + rot_y + 0.6 * by.1));
    });
    let widest = tool.width * 0.5 * s * (1.0 + tool.splay * 0.5);
    let (rk, extra, off) = if pointed { (widest.max(rb), widest + step, 2.0 * widest.max(rb)) } else { (rb, 0.0, (2.0 * rb).max(3.0)) };
    reach(tool, (b.0 - extra, b.1 - extra, b.2 + extra, b.3 + extra), rk, off, w, h)
}
