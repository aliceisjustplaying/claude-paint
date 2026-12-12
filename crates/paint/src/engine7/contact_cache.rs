//! Engine 7's contact level: the level a brush rests on (`Canvas::surf`'s
//! `base`), kept per block and rebuilt only where the height changed.
//!
//! Engine 5 rebuilds the whole canvas's level whenever any height changed
//! (a running median of ±1.5 r along rows then columns, then a box blur of
//! radius r/3, with r = 1.5 mm; `bristle::contact_level`). A pixel's level
//! depends only on the height within `halo` = 1.5 r + r/3 px of it, so a
//! height change in a rect stales only the blocks within that halo. Each
//! stale block is rebuilt from its own window of height grown by the halo,
//! with the same edge rule as the whole-canvas pass at the canvas's edges,
//! so a block's level is the whole-canvas level up to float rounding, and
//! the same bits however the cache got there (which blocks were stale with
//! it, or a fresh cache after a restore).

use rayon::prelude::*;

use crate::bristle::{TOOTH_UM, running_median};
/// The smallest block side (px).
const MIN_BLOCK: usize = 64;

/// A rect of pixels: `(x0, y0, x1, y1)`, end exclusive.
pub(crate) type Rect = (usize, usize, usize, usize);

#[derive(Clone, Default)]
pub(crate) struct ContactCache {
    w: usize,
    h: usize,
    /// 1.5 mm in px, rounded (as `Canvas::surf`).
    r: usize,
    /// The canvas's height generation the level was last brought up to.
    surf_gen: Option<u64>,
    block: usize,
    /// Blocks across.
    bw: usize,
    stale: Vec<bool>,
    /// The height as of the last refresh: what changed since is diffed
    /// against it.
    seen: Vec<f32>,
    base: Vec<f32>,
    /// Pixels of level rebuilt by the last refresh.
    pub(crate) rebuilt: usize,
}

impl ContactCache {
    fn rm(&self) -> usize {
        (3 * self.r).div_ceil(2).max(1)
    }

    fn rb(&self) -> usize {
        (self.r / 3).max(1)
    }

    /// How far (px) a height change reaches into the level.
    fn halo(&self) -> usize {
        self.rm() + self.rb()
    }

    /// The height changed in `rect`: every block whose level reads it is stale.
    pub(crate) fn invalidate(&mut self, rect: Rect) {
        let (x0, y0, x1, y1) = rect;
        if self.stale.is_empty() || x0 >= x1 || y0 >= y1 {
            return;
        }
        let (hl, b) = (self.halo(), self.block);
        let bh = self.stale.len() / self.bw;
        for by in y0.saturating_sub(hl) / b..(y1 + hl).div_ceil(b).min(bh) {
            for bx in x0.saturating_sub(hl) / b..(x1 + hl).div_ceil(b).min(self.bw) {
                self.stale[by * self.bw + bx] = true;
            }
        }
    }

    /// The contact level of `height` (a `w`×`h` canvas of `px_mm` mm per
    /// pixel at height generation `surf_gen`), rebuilt where it changed since the
    /// last call. A new size or pixel pitch rebuilds it all.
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
            for rect in self.diff(height) {
                self.invalidate(rect);
            }
        }
        self.surf_gen = Some(surf_gen);
        self.rebuild(height);
        &self.base
    }

    /// Bring `seen` up to `height`; returns the bounds of what changed in
    /// each block.
    fn diff(&mut self, height: &[f32]) -> Vec<Rect> {
        let (w, b) = (self.w, self.block);
        self.seen
            .par_chunks_mut(b * w)
            .zip(height.par_chunks(b * w))
            .enumerate()
            .flat_map_iter(|(by, (seen, now))| {
                let mut found: Vec<Option<Rect>> = vec![None; w.div_ceil(b)];
                for (y, (s_row, n_row)) in seen.chunks_mut(w).zip(now.chunks(w)).enumerate() {
                    let y = by * b + y;
                    for (bx, (s, n)) in s_row.chunks_mut(b).zip(n_row.chunks(b)).enumerate() {
                        // Only the extremes affect the invalidation rectangle.
                        let differs = |(a, b): (&f32, &f32)| a.to_bits() != b.to_bits();
                        let Some(lo) = s.iter().zip(n).position(differs) else { continue };
                        let hi = s.iter().zip(n).rposition(differs).unwrap() + 1;
                        s[lo..hi].copy_from_slice(&n[lo..hi]);
                        let (x0, x1) = (bx * b + lo, bx * b + hi);
                        found[bx] = Some(match found[bx] {
                            None => (x0, y, x1, y + 1),
                            Some((a, c, d, _)) => (a.min(x0), c, d.max(x1), y + 1),
                        });
                    }
                }
                found.into_iter().flatten()
            })
            .collect()
    }

    /// Rebuild every stale block.
    fn rebuild(&mut self, height: &[f32]) {
        let (w, h, b, bw) = (self.w, self.h, self.block, self.bw);
        if self.stale.is_empty() { return; }
        let (rm, rb, hl) = (self.rm(), self.rb(), self.halo());
        // Each block row has exclusive output. A fresh cache no longer
        // needs a second full canvas of finished blocks waiting to be copied.
        self.rebuilt = self.base.par_chunks_mut(b * w)
            .zip(self.stale.par_chunks(bw))
            .enumerate()
            .map(|(by, (band, stale))| {
                let (y0, y1) = (by * b, ((by + 1) * b).min(h));
                let mut pixels = 0;
                for (bx, &dirty) in stale.iter().enumerate() {
                    if !dirty { continue; }
                    let (x0, x1) = (bx * b, ((bx + 1) * b).min(w));
                    level(height, w, h, (x0, y0, x1, y1), rm, rb, hl, band);
                    pixels += (x1 - x0) * (y1 - y0);
                }
                pixels
            }).sum();
        self.stale.fill(false);
    }
}

/// The level over `run` of a `w`×`h` canvas's `height`, from the window of
/// `run` grown by the halo `hl` (clipped to the canvas, where the median and
/// blur repeat the edge as the whole-canvas pass does). `rm` is the median's
/// reach and `rb` the blur's radius.
/// The band starts at the first row of the block, at canvas column 0.
fn level(height: &[f32], w: usize, h: usize, run: Rect, rm: usize, rb: usize, hl: usize, band: &mut [f32]) {
    let (x0, y0, x1, y1) = run;
    let (wx0, wy0, wx1, wy1) = (x0.saturating_sub(hl), y0.saturating_sub(hl), (x1 + hl).min(w), (y1 + hl).min(h));
    let (ww, wh) = (wx1 - wx0, wy1 - wy0);
    let mut med = vec![0.0f32; ww * wh];
    for y in 0..wh {
        let row = &height[(wy0 + y) * w + wx0..(wy0 + y) * w + wx1];
        running_median(row, rm, &mut med[y * ww..(y + 1) * ww]);
    }
    let (mut col, mut out) = (vec![0.0f32; wh], vec![0.0f32; wh]);
    for x in 0..ww {
        for y in 0..wh {
            col[y] = med[y * ww + x];
        }
        running_median(&col, rm, &mut out);
        for y in 0..wh {
            med[y * ww + x] = out[y];
        }
    }
    let n = (2 * rb + 1) as f32;
    let mut tmp = vec![0.0f32; ww * wh];
    for (s, o) in med.chunks(ww).zip(tmp.chunks_mut(ww)) {
        let mut acc = 0.0f32;
        for k in 0..=2 * rb {
            acc += s[k.saturating_sub(rb).min(ww - 1)];
        }
        for (x, o) in o.iter_mut().enumerate() {
            *o = acc / n;
            acc += s[(x + rb + 1).min(ww - 1)] - s[x.saturating_sub(rb)];
        }
    }
    // Walk the vertical sums together. Each still starts at the halo
    // edge and advances in exactly the same order down its column.
    let rw = x1 - x0;
    let row = |y: usize| {
        let i = y * ww + x0 - wx0;
        &tmp[i..i + rw]
    };
    col.clear();
    col.resize(rw, 0.0);
    for k in 0..=2 * rb {
        let first = row(k.saturating_sub(rb).min(wh - 1));
        for x in 0..rw { col[x] += first[x]; }
    }
    for y in 0..y1 - wy0 {
        if y >= y0 - wy0 {
            let i = (wy0 + y) * w + x0;
            let j = (wy0 + y - y0) * w + x0;
            let dst = &mut band[j..j + rw];
            let src = &height[i..i + rw];
            for x in 0..rw {
                dst[x] = (0.5 + (src[x] - col[x] / n) / (2.0 * TOOTH_UM)).clamp(-0.2, 1.3);
            }
        }
        let top = row(y.saturating_sub(rb));
        let bottom = row((y + rb + 1).min(wh - 1));
        for x in 0..rw { col[x] += bottom[x] - top[x]; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_blocks_match_fresh_contact_even_at_boundaries() {
        let (w, h) = (211, 143);
        let mut height: Vec<_> = (0..w * h).map(|i| (i * 17 % 73) as f32 * 0.37).collect();
        let mut cache = ContactCache::default();
        cache.refresh(&height, 1, w, h, 0.375);
        assert_eq!(cache.rebuilt, w * h);
        // Compare each block, including partial edge blocks, to engine 5's
        // independent whole-window contact computation on the same halo.
        for y in (0..h).step_by(cache.block) {
            for x in (0..w).step_by(cache.block) {
                let (a, b) = (x.saturating_sub(cache.halo()), y.saturating_sub(cache.halo()));
                let (c, d) = ((x + cache.block + cache.halo()).min(w), (y + cache.block + cache.halo()).min(h));
                let window: Vec<_> = (b..d).flat_map(|j| height[j * w + a..j * w + c].iter().copied()).collect();
                let low = crate::bristle::contact_level(&window, c - a, d - b, cache.r);
                for j in y..(y + cache.block).min(h) {
                    for i in x..(x + cache.block).min(w) {
                        let median = low[(j - b) * (c - a) + i - a];
                        let expected = (0.5 + (height[j * w + i] - median) / (2.0 * TOOTH_UM)).clamp(-0.2, 1.3);
                        assert_eq!(cache.base[j * w + i].to_bits(), expected.to_bits());
                    }
                }
            }
        }
        for (generation, (x, y)) in [(63, 64), (w - 1, h - 1), (0, 0)].into_iter().enumerate() {
            height[y * w + x] += 100.0;
            let mut fresh = ContactCache::default();
            let expected = fresh.refresh(&height, 1, w, h, 0.375);
            let updated = cache.refresh(&height, generation as u64 + 2, w, h, 0.375);
            assert!(updated.iter().zip(expected).all(|(a, b)| a.to_bits() == b.to_bits()));
            assert!(cache.rebuilt > 0 && cache.rebuilt < w * h);
        }
        cache.refresh(&height, 5, w, h, 0.375);
        assert_eq!(cache.rebuilt, 0);
    }
}
