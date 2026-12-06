//! Mask 0.5 iso-contours via flat-array marching squares.

use crate::mask::Mask;

const NONE: u32 = u32::MAX;

/// Contour polylines of `m` at level 0.5, sampled on a `step`-unit grid, with unit inward normals.
pub fn contours(m: &Mask, step: f32) -> Vec<Vec<((f32, f32), (f32, f32))>> {
    let f = m.f;
    let (w, h) = (f.width(), f.height());
    let (nx, ny) = ((w / step).ceil() as usize + 1, (h / step).ceil() as usize + 1);
    let mut v = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        let y = (j as f32 * step).min(h - 1e-3);
        for i in 0..nx { v.push(m.data[f.index((i as f32 * step).min(w - 1e-3), y)]); }
    }
    let val = |i: usize, j: usize| v[j * nx + i];
    // Flat edge id: ((j * nx + i) * 2 + dir) where dir 0 = horizontal, 1 = vertical; degree <= 2.
    let eid = |i: usize, j: usize, d: usize| ((j * nx + i) * 2 + d) as u32;
    let mut adj = vec![[NONE; 2]; nx * ny * 2];
    let mut active = Vec::new();
    let mut link = |a: u32, b: u32| {
        for (u, v) in [(a, b), (b, a)] {
            let slot = &mut adj[u as usize];
            if slot[0] == NONE { slot[0] = v; active.push(u); } else if slot[1] == NONE { slot[1] = v; }
        }
    };
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let idx = (val(i, j) >= 0.5) as u8 | ((val(i + 1, j) >= 0.5) as u8) << 1
                | ((val(i + 1, j + 1) >= 0.5) as u8) << 2 | ((val(i, j + 1) >= 0.5) as u8) << 3;
            let (top, right, bottom, left) = (eid(i, j, 0), eid(i + 1, j, 1), eid(i, j + 1, 0), eid(i, j, 1));
            match idx {
                0 | 15 => {}
                1 | 14 => link(left, top),
                2 | 13 => link(top, right),
                3 | 12 => link(left, right),
                4 | 11 => link(right, bottom),
                6 | 9 => link(top, bottom),
                7 | 8 => link(left, bottom),
                5 => { link(left, top); link(right, bottom); }
                10 => { link(top, right); link(left, bottom); }
                _ => unreachable!(),
            }
        }
    }
    active.sort_unstable();
    let mut used = vec![false; adj.len()];
    let mut lines = Vec::new();
    let walk = |start: u32, used: &mut [bool]| {
        let mut line = vec![start];
        used[start as usize] = true;
        let mut cur = start;
        while let Some(&n) = adj[cur as usize].iter().find(|&&n| n != NONE && !used[n as usize]) {
            used[n as usize] = true;
            line.push(n);
            cur = n;
        }
        line
    };
    for pass in [true, false] {
        for &k in &active {
            if !used[k as usize] && (!pass || adj[k as usize][1] == NONE) {
                lines.push(walk(k, &mut used));
            }
        }
    }
    let cross = |e: u32| -> (f32, f32) {
        let (cell, d) = (e as usize / 2, e as usize % 2);
        let (i, j) = (cell % nx, cell / nx);
        let (a, b, (x0, y0), (x1, y1)) = if d == 0 { (val(i, j), val(i + 1, j), (i, j), (i + 1, j)) } else { (val(i, j), val(i, j + 1), (i, j), (i, j + 1)) };
        let t = ((0.5 - a) / (b - a)).clamp(0.0, 1.0);
        ((x0 as f32 + (x1 as f32 - x0 as f32) * t) * step, (y0 as f32 + (y1 as f32 - y0 as f32) * t) * step)
    };
    let grad = |x: f32, y: f32| {
        let s = |x: f32, y: f32| m.data[f.index(x.clamp(0.0, w - 1e-3), y.clamp(0.0, h - 1e-3))];
        let (gx, gy) = (s(x + step, y) - s(x - step, y), s(x, y + step) - s(x, y - step));
        let n = gx.hypot(gy).max(1e-6);
        (gx / n, gy / n)
    };
    lines.into_iter().filter(|l| l.len() >= 2).map(|l| l.into_iter().map(|e| { let p = cross(e); (p, grad(p.0, p.1)) }).collect()).collect()
}
