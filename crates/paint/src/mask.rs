//! Float coverage masks the size of the canvas.

use crate::canvas::Frame;
use crate::noise::Fbm;
use crate::shape::Shape;
use rayon::prelude::*;

#[derive(Clone)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Mask {
    pub f: Frame,
    pub data: Vec<f32>,
}

impl Mask {
    pub fn empty(f: Frame) -> Self { Mask { f, data: vec![0.0; f.w * f.h] } }
    pub fn full(f: Frame) -> Self { Mask { f, data: vec![1.0; f.w * f.h] } }

    pub fn from_fn(f: Frame, g: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let (mut data, inv) = (vec![0.0; f.w * f.h], 1.0 / f.scale);
        data.par_chunks_mut(f.w).enumerate().for_each(|(y, row)| {
            let yu = (y as f32 + 0.5) * inv;
            for (x, v) in row.iter_mut().enumerate() { *v = g((x as f32 + 0.5) * inv, yu); }
        });
        Mask { f, data }
    }

    pub fn from_shape(f: Frame, shape: Shape) -> Self {
        let mut m = Mask::empty(f);
        let paths = shape.paths();
        if !paths.is_empty() {
            let mut tm = tiny_skia::Mask::new(f.w as u32, f.h as u32).unwrap();
            let xf = tiny_skia::Transform::from_scale(f.scale, f.scale);
            for path in &paths { tm.fill_path(path, tiny_skia::FillRule::Winding, true, xf); }
            for (d, s) in m.data.iter_mut().zip(tm.data()) { *d = *s as f32 / 255.0; }
        }
        m
    }

    /// Approximate Gaussian blur (3 box passes via `surface::box_blur_into`, zero transposes).
    pub fn blur(mut self, radius: f32) -> Self {
        let r = (radius * self.f.scale / 1.7).round() as usize;
        if r == 0 { return self; }
        let mut tmp = Vec::new();
        for _ in 0..3 {
            crate::surface::box_blur_into(&self.data, self.f.w, self.f.h, r, &mut tmp);
            std::mem::swap(&mut self.data, &mut tmp);
        }
        self
    }

    /// Break up the 0.5 contour with FBM noise (skips noise outside the transition band).
    pub fn roughen(self, seed: u32, period: f32, amount: f32, edge: f32) -> Self {
        let n = Fbm::new(seed, 5, period);
        let (mut sd, _) = self.signed_distance_px();
        let (f, s) = (self.f, self.f.scale);
        let (inv, half, shift) = (1.0 / s, (edge * s * 0.5).max(0.5), amount * s);
        let band = shift.abs() * 1.25 + half + 1.0;
        sd.par_chunks_mut(f.w).zip(self.data.par_chunks(f.w)).enumerate().for_each(|(y, (row, old))| {
            let yu = (y as f32 + 0.5) * inv;
            for (x, (d, &v)) in row.iter_mut().zip(old).enumerate() {
                let d0 = if d.abs() < 1.0 && v > 0.0 && v < 1.0 { v - 0.5 } else { *d };
                *d = if d0.abs() > band {
                    if d0 > 0.0 { 1.0 } else { 0.0 }
                } else {
                    crate::smoothstep(-half, half, d0 + n.get((x as f32 + 0.5) * inv, yu) * shift)
                };
            }
        });
        Mask { f, data: sd }
    }

    pub fn map(mut self, g: impl Fn(f32) -> f32 + Sync) -> Self {
        self.data.par_iter_mut().for_each(|v| *v = g(*v));
        self
    }

    pub fn mul_fn(mut self, g: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let (inv, w) = (1.0 / self.f.scale, self.f.w);
        self.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let yu = (y as f32 + 0.5) * inv;
            for (x, v) in row.iter_mut().enumerate() { *v *= g((x as f32 + 0.5) * inv, yu); }
        });
        self
    }

    pub fn mul(mut self, o: &Mask) -> Self { self.data.par_iter_mut().zip(&o.data).for_each(|(a, b)| *a *= b); self }
    pub fn union(mut self, o: &Mask) -> Self { self.data.par_iter_mut().zip(&o.data).for_each(|(a, b)| *a = a.max(*b)); self }
    pub fn subtract(mut self, o: &Mask) -> Self { self.data.par_iter_mut().zip(&o.data).for_each(|(a, b)| *a *= 1.0 - b); self }
    pub fn invert(self) -> Self { self.map(|v| 1.0 - v) }
    #[inline] pub fn at(&self, i: usize) -> f32 { self.data[i] }

    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let f = self.f;
        let (px, py) = (x * f.scale - 0.5, y * f.scale - 0.5);
        let (x0, y0) = (px.floor(), py.floor());
        let (tx, ty) = (px - x0, py - y0);
        let at = |i: f32, j: f32| self.data[(j as isize).clamp(0, f.h as isize - 1) as usize * f.w + (i as isize).clamp(0, f.w as isize - 1) as usize];
        let a = at(x0, y0) + (at(x0 + 1.0, y0) - at(x0, y0)) * tx;
        let b = at(x0, y0 + 1.0) + (at(x0 + 1.0, y0 + 1.0) - at(x0, y0 + 1.0)) * tx;
        a + (b - a) * ty
    }

    pub fn distance(&self) -> Mask {
        let (d, _) = self.signed_distance_px();
        let inv = 1.0 / self.f.scale;
        Mask { f: self.f, data: d.into_iter().map(|v| v * inv).collect() }
    }

    pub(crate) fn signed_distance_px(&self) -> (Vec<f32>, Vec<u32>) {
        signed_distance_region(self.f, &self.data.par_iter().map(|&v| v >= 0.5).collect::<Vec<bool>>())
    }

    pub fn offset(&self, d: f32) -> Mask {
        let (sd, _) = self.signed_distance_px();
        let k = d * self.f.scale;
        Mask { f: self.f, data: sd.into_par_iter().map(|v| (v + k + 0.5).clamp(0.0, 1.0)).collect() }
    }

    pub fn dilate(&self, d: f32) -> Mask { self.offset(d.abs()) }
    pub fn erode(&self, d: f32) -> Mask { self.offset(-d.abs()) }

    pub fn rim(&self, width: f32, soft: f32) -> Mask {
        let (sd, _) = self.signed_distance_px();
        let (w0, s) = (width * self.f.scale, soft.max(1e-3) * self.f.scale);
        let data = sd.into_par_iter().map(|v| (v + 0.5).clamp(0.0, 1.0) * (1.0 - crate::smoothstep(w0 - s * 0.5, w0 + s * 0.5, v))).collect();
        Mask { f: self.f, data }
    }

    pub fn band(self, lo: f32, hi: f32, soft: f32) -> Mask {
        let s = soft.max(1e-6);
        self.map(move |v| crate::smoothstep(lo - s, lo + s, v) * (1.0 - crate::smoothstep(hi - s, hi + s, v)))
    }

    pub fn soften(&self, width: impl Fn(f32, f32) -> f32 + Sync) -> Mask {
        soften_region(self.f, self.data.par_iter().map(|&v| v >= 0.5).collect(), width)
    }

    pub fn soften_graded(&self, width: impl Fn(f32, f32) -> f32 + Sync) -> Mask {
        let mut out = self.soften(width);
        out.data.par_iter_mut().zip(&self.data).for_each(|(r, &v)| *r = if v >= 0.5 { r.min(v) } else { r.max(v) });
        out
    }

    pub fn reach(&self, d: impl Fn(f32, f32) -> f32 + Sync) -> Mask {
        let (sd, near) = self.signed_distance_px();
        let (f, inv) = (self.f, 1.0 / self.f.scale);
        let data = sd.into_par_iter().zip(near.par_iter()).zip(self.data.par_iter()).map(|((v, &j), &m)| {
            if j == u32::MAX { return m; }
            let j = j as usize;
            let k = (d(((j % f.w) as f32 + 0.5) * inv, ((j / f.w) as f32 + 0.5) * inv) * f.scale).max(1.0);
            (1.0 - crate::smoothstep(0.0, k, -v)).max(m)
        }).collect();
        Mask { f, data }
    }
}

pub(crate) fn signed_distance_region(f: Frame, inside: &[bool]) -> (Vec<f32>, Vec<u32>) {
    let (w, h) = (f.w, f.h);
    let n = w * h;
    let (mut col, mut sd, mut col_arg, mut near) = (vec![0.0f32; n], vec![0.0f32; n], vec![0u32; n], vec![0u32; n]);
    edt_into(&|i| !inside[i], w, h, &mut col, None, &mut sd, None, &|_, d2, _| d2);
    edt_into(&|i| inside[i], w, h, &mut col, Some(&mut col_arg), &mut sd, Some(&mut near), &|i, d_in, d_out| {
        if inside[i] { d_out.sqrt() - 0.5 } else { 0.5 - d_in.sqrt() }
    });
    (sd, near)
}

pub(crate) fn soften_region(f: Frame, inside: Vec<bool>, width: impl Fn(f32, f32) -> f32 + Sync) -> Mask {
    let (mut sd, near) = signed_distance_region(f, &inside);
    drop(inside);
    let inv = 1.0 / f.scale;
    sd.par_iter_mut().zip(near.par_iter()).for_each(|(v, &j)| {
        *v = if j == u32::MAX { 0.0 } else {
            let j = j as usize;
            let s = (width(((j % f.w) as f32 + 0.5) * inv, ((j / f.w) as f32 + 0.5) * inv) * f.scale).max(1.0);
            crate::smoothstep(-0.5 * s, 0.5 * s, *v)
        };
    });
    Mask { f, data: sd }
}

struct EdtScratch {
    f: Vec<f64>,
    d: Vec<f64>,
    arg: Vec<u32>,
    v: Vec<usize>,
    z: Vec<f64>,
}

impl EdtScratch {
    fn new(n: usize) -> Self {
        Self { f: vec![0.0; n], d: vec![0.0; n], arg: vec![0; n], v: vec![0; n], z: vec![0.0; n + 1] }
    }

    fn run(&mut self, n: usize) {
        let (f, d, arg, v, z) = (&self.f[..n], &mut self.d[..n], &mut self.arg[..n], &mut self.v[..n], &mut self.z[..n + 1]);
        let mut k = 0usize;
        (v[0], z[0], z[1]) = (0, f64::NEG_INFINITY, f64::INFINITY);
        let inter = |q: usize, p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
        for q in 1..n {
            let mut s = inter(q, v[k]);
            while s <= z[k] { k -= 1; s = inter(q, v[k]); }
            k += 1;
            (v[k], z[k], z[k + 1]) = (q, s, f64::INFINITY);
        }
        let mut k = 0;
        for q in 0..n {
            while z[k + 1] < q as f64 { k += 1; }
            let p = v[k];
            d[q] = (q as f64 - p as f64).powi(2) + f[p];
            arg[q] = p as u32;
        }
    }
}

/// Exact squared Euclidean distance transform (Felzenszwalb & Huttenlocher) with per-worker scratch reuse.
#[allow(clippy::too_many_arguments)]
pub(crate) fn edt_into(
    seed: &(dyn Fn(usize) -> bool + Sync),
    w: usize,
    h: usize,
    col: &mut [f32],
    mut col_arg: Option<&mut [u32]>,
    d: &mut [f32],
    idx: Option<&mut [u32]>,
    combine: &(dyn Fn(usize, f32, f32) -> f32 + Sync),
) {
    const BIG: f64 = 1e20;
    let col_pass = |sc: &mut EdtScratch, x: usize, c: &mut [f32], a: Option<&mut [u32]>| {
        for y in 0..h { sc.f[y] = if seed(y * w + x) { 0.0 } else { BIG }; }
        sc.run(h);
        for y in 0..h { c[y] = sc.d[y] as f32; }
        if let Some(a) = a { a.copy_from_slice(&sc.arg[..h]); }
    };
    match col_arg.as_deref_mut() {
        Some(ca) => col.par_chunks_mut(h).zip(ca.par_chunks_mut(h)).enumerate().for_each_init(|| EdtScratch::new(h), |sc, (x, (c, a))| col_pass(sc, x, c, Some(a))),
        None => col.par_chunks_mut(h).enumerate().for_each_init(|| EdtScratch::new(h), |sc, (x, c)| col_pass(sc, x, c, None)),
    }
    let (col, ca): (&[f32], Option<&[u32]>) = (col, col_arg.as_deref());
    let row_pass = |sc: &mut EdtScratch, y: usize, dr: &mut [f32], ir: Option<&mut [u32]>| {
        for x in 0..w { sc.f[x] = col[x * h + y] as f64; }
        sc.run(w);
        for x in 0..w {
            let empty = sc.d[x] >= BIG * 0.5;
            dr[x] = combine(y * w + x, if empty { f32::MAX } else { sc.d[x] as f32 }, dr[x]);
        }
        if let (Some(ir), Some(ca)) = (ir, ca) {
            for x in 0..w {
                let qx = sc.arg[x] as usize;
                ir[x] = if sc.d[x] >= BIG * 0.5 { u32::MAX } else { (ca[qx * h + y] as usize * w + qx) as u32 };
            }
        }
    };
    match idx {
        Some(ix) => d.par_chunks_mut(w).zip(ix.par_chunks_mut(w)).enumerate().for_each_init(|| EdtScratch::new(w), |sc, (y, (dr, ir))| row_pass(sc, y, dr, Some(ir))),
        None => d.par_chunks_mut(w).enumerate().for_each_init(|| EdtScratch::new(w), |sc, (y, dr)| row_pass(sc, y, dr, None)),
    }
}
