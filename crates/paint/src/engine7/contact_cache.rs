//! Engine 7's block-cached contact level (`base`).

use rayon::prelude::*;

const TOOTH_UM: f32 = 60.0;
const MIN_BLOCK: usize = 64;
pub(crate) type Rect = (usize, usize, usize, usize);

#[derive(Clone, Default)]
pub(crate) struct ContactCache {
    w: usize, h: usize, r: usize, surf_gen: Option<u64>, block: usize, bw: usize,
    stale: Vec<bool>, seen: Vec<f32>, base: Vec<f32>, pub(crate) rebuilt: usize,
}

impl ContactCache {
    fn rm(&self) -> usize { (3 * self.r).div_ceil(2).max(1) }
    fn rb(&self) -> usize { (self.r / 3).max(1) }
    fn halo(&self) -> usize { self.rm() + self.rb() }

    pub(crate) fn invalidate(&mut self, (x0, y0, x1, y1): Rect) {
        if self.stale.is_empty() || x0 >= x1 || y0 >= y1 { return; }
        let (hl, b, bh) = (self.halo(), self.block, self.stale.len() / self.bw);
        for by in y0.saturating_sub(hl) / b..(y1 + hl).div_ceil(b).min(bh) {
            for bx in x0.saturating_sub(hl) / b..(x1 + hl).div_ceil(b).min(self.bw) { self.stale[by * self.bw + bx] = true; }
        }
    }

    pub(crate) fn refresh(&mut self, height: &[f32], surf_gen: u64, w: usize, h: usize, px_mm: f32) -> &[f32] {
        assert_eq!(height.len(), w * h, "contact cache: height is not {w}×{h}");
        let r = ((1.5 / px_mm).round() as usize).max(1);
        self.rebuilt = 0;
        if (self.w, self.h, self.r) != (w, h, r) || self.seen.len() != w * h {
            *self = ContactCache { w, h, r, ..Default::default() };
            self.block = (2 * self.halo()).max(MIN_BLOCK);
            self.bw = w.div_ceil(self.block);
            self.stale = vec![true; self.bw * h.div_ceil(self.block)];
            self.seen = height.to_vec();
            self.base = vec![0.0; w * h];
        } else if self.surf_gen == Some(surf_gen) {
            return &self.base;
        } else {
            for rect in self.diff(height) { self.invalidate(rect); }
        }
        self.surf_gen = Some(surf_gen);
        self.rebuild(height);
        &self.base
    }

    fn diff(&mut self, height: &[f32]) -> Vec<Rect> {
        let (w, b) = (self.w, self.block);
        self.seen.par_chunks_mut(b * w).zip(height.par_chunks(b * w)).enumerate().flat_map_iter(|(by, (seen, now))| {
            let mut found: Vec<Option<Rect>> = vec![None; w.div_ceil(b)];
            for (y, (s_row, n_row)) in seen.chunks_mut(w).zip(now.chunks(w)).enumerate() {
                let y = by * b + y;
                for (x, (s, &n)) in s_row.iter_mut().zip(n_row).enumerate() {
                    if s.to_bits() != n.to_bits() {
                        *s = n;
                        let f = &mut found[x / b];
                        *f = Some(match *f { None => (x, y, x + 1, y + 1), Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x + 1), e.max(y + 1)) });
                    }
                }
            }
            found.into_iter().flatten()
        }).collect()
    }

    fn rebuild(&mut self, height: &[f32]) {
        let (w, h, b, bw, rm, rb, hl) = (self.w, self.h, self.block, self.bw, self.rm(), self.rb(), self.halo());
        let blocks: Vec<Rect> = (0..self.stale.len()).filter(|&k| self.stale[k]).map(|k| ((k % bw) * b, (k / bw) * b, ((k % bw + 1) * b).min(w), ((k / bw + 1) * b).min(h))).collect();
        let levels: Vec<(Rect, Vec<f32>)> = blocks.into_par_iter().map(|block| (block, level(height, w, h, block, rm, rb, hl))).collect();
        for ((x0, y0, x1, y1), lv) in levels {
            let rw = x1 - x0;
            for y in y0..y1 { self.base[y * w + x0..y * w + x1].copy_from_slice(&lv[(y - y0) * rw..(y - y0 + 1) * rw]); }
            self.rebuilt += rw * (y1 - y0);
        }
        self.stale.fill(false);
    }
}

fn level(height: &[f32], w: usize, h: usize, (x0, y0, x1, y1): Rect, rm: usize, rb: usize, hl: usize) -> Vec<f32> {
    let (wx0, wy0, wx1, wy1) = (x0.saturating_sub(hl), y0.saturating_sub(hl), (x1 + hl).min(w), (y1 + hl).min(h));
    let (ww, wh) = (wx1 - wx0, wy1 - wy0);
    let mut med = vec![0.0f32; ww * wh];
    for y in 0..wh { crate::bristle::running_median(&height[(wy0 + y) * w + wx0..(wy0 + y) * w + wx1], rm, &mut med[y * ww..(y + 1) * ww]); }
    let (mut col, mut out) = (vec![0.0f32; wh], vec![0.0f32; wh]);
    for x in 0..ww {
        for y in 0..wh { col[y] = med[y * ww + x]; }
        crate::bristle::running_median(&col, rm, &mut out);
        for y in 0..wh { med[y * ww + x] = out[y]; }
    }
    let (n, mut tmp) = ((2 * rb + 1) as f32, vec![0.0f32; ww * wh]);
    for (s, o) in med.chunks(ww).zip(tmp.chunks_mut(ww)) {
        let mut acc = 0.0f32;
        for k in 0..=2 * rb { acc += s[k.saturating_sub(rb).min(ww - 1)]; }
        for (x, o) in o.iter_mut().enumerate() { *o = acc / n; acc += s[(x + rb + 1).min(ww - 1)] - s[x.saturating_sub(rb)]; }
    }
    let (rw, rh) = (x1 - x0, y1 - y0);
    let mut lv = vec![0.0f32; rw * rh];
    for x in x0 - wx0..x1 - wx0 {
        let mut acc = 0.0f32;
        for k in 0..=2 * rb { acc += tmp[k.saturating_sub(rb).min(wh - 1) * ww + x]; }
        for y in 0..wh {
            if (y0 - wy0..y1 - wy0).contains(&y) {
                lv[(y + wy0 - y0) * rw + x + wx0 - x0] = (0.5 + (height[(wy0 + y) * w + wx0 + x] - acc / n) / (2.0 * TOOTH_UM)).clamp(-0.2, 1.3);
            }
            acc += tmp[(y + rb + 1).min(wh - 1) * ww + x] - tmp[y.saturating_sub(rb) * ww + x];
        }
    }
    lv
}
