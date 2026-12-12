//! A bounded working window for engine 7's exchange (lane STIL-68).
//!
//! Contract (frozen, CONTRACTS-e7.md): a window owns a mutable `interior`
//! and reads, never writes, a `read_halo` around it; `generation` counts the
//! ordered contact snapshots it has taken. Its scratch is reusable and
//! bounded by `CAPACITY` pixels; a contact larger than that runs the
//! unchanged engine-5 kernel before any mutation. The kernel keeps one
//! window per thread (`with`).
//!
//! For one contact the window holds the capsule's contact list (the pixels
//! a hair touches, in raster order, with their weights in `weights`) and
//! the paint its plough moves, gathered per destination pixel of the
//! interior. Only destinations actually visited take an accumulator.
//! The slot lookup is reused without clearing it between contacts.

use super::Rect;
use crate::bristle::PaintSum;
use std::cell::RefCell;

/// The most pixels a window's scratch holds.
pub const CAPACITY: usize = 1024;

/// A pixel the capsule touches: its buffer index, its whole-canvas position
/// and how fluid its paint is (its weight is the same entry of `weights`).
#[derive(Clone, Copy)]
pub(crate) struct Hit {
    pub i: usize,
    pub x: u32,
    pub y: u32,
    pub fl: f32,
}

/// Paint ploughed into one interior pixel during one contact: its buffer
/// index, the clip's acceptance there (read once) and the paint sum.
#[derive(Default)]
pub(crate) struct Acc {
    pub paint: PaintSum,
    pub j: usize,
    pub k: f32,
    pub cover: f32,
}

#[derive(Default)]
pub struct Window {
    /// Pixels this contact may change (global, end-exclusive).
    pub interior: Rect,
    /// Pixels it may read: the interior and its halo (global, end-exclusive).
    pub read_halo: Rect,
    /// Ordered contact snapshots taken so far.
    pub generation: u64,
    /// Per-pixel contact weights, reused across contacts (≤ `CAPACITY`).
    pub weights: Vec<f32>,
    /// The touched pixels, in raster order, parallel to `weights`.
    pub(crate) hits: Vec<Hit>,
    /// Dense prefix of accumulators in first-hit order and its inverse
    /// (row-major interior index to cell). Entries in slots can be stale.
    cells: Vec<Acc>,
    used: usize,
    slots: Vec<usize>,
    pub(crate) pickup_parts: Vec<(usize, f32)>,
}

impl Window {
    /// Start a contact that reads `read_halo` and writes `interior`.
    pub(crate) fn begin(&mut self, read_halo: Rect, interior: Rect) {
        self.read_halo = read_halo;
        self.interior = interior;
        self.generation += 1;
        self.hits.clear();
        self.weights.clear();
        self.used = 0;
        let n = interior.2.saturating_sub(interior.0) * interior.3.saturating_sub(interior.1);
        if self.slots.len() < n {
            self.slots.resize(n, usize::MAX);
        }
    }

    /// The plough cell of interior pixel (`x`, `y`). Met for the first
    /// time this contact, it starts empty at buffer index `j`, with the
    /// acceptance `k()` gives.
    #[inline]
    pub(crate) fn cell(&mut self, x: usize, y: usize, j: usize, k: impl FnOnce() -> f32) -> (usize, f32) {
        let r = self.interior;
        debug_assert!(x >= r.0 && y >= r.1 && x < r.2 && y < r.3, "plough cell ({x}, {y}) outside the interior {r:?}");
        let c = (y - r.1) * (r.2 - r.0) + (x - r.0);
        // A slot is valid only if the active prefix maps back to this
        // pixel. Within one contact every destination has a unique j.
        let slot = self.slots[c];
        if slot < self.used && self.cells[slot].j == j {
            return (slot, self.cells[slot].k);
        }
        let slot = self.used;
        self.slots[c] = slot;
        self.used += 1;
        if slot == self.cells.len() {
            self.cells.push(Acc::default());
        } else {
            let cell = &mut self.cells[slot];
            // Retain the sparse pigment allocation across contacts.
            cell.paint.lat.parts.clear();
            cell.paint.lat.color.fill(0.0);
            cell.paint.hide.fill(0.0);
            cell.paint.vol = 0.0;
            cell.paint.cure = 0.0;
            cell.paint.solvent = 0.0;
            cell.cover = 0.0;
        }
        let cell = &mut self.cells[slot];
        cell.j = j;
        cell.k = k();
        (slot, cell.k)
    }

    #[inline]
    pub(crate) fn started(&mut self, slot: usize) -> &mut Acc {
        debug_assert!(slot < self.used);
        &mut self.cells[slot]
    }

    /// Visit each destination once, in first-hit order.
    pub(crate) fn land(&mut self, f: impl FnMut(&mut Acc)) {
        self.cells[..self.used].iter_mut().for_each(f);
    }
}

thread_local! {
    static WINDOW: RefCell<Window> = RefCell::new(Window { weights: Vec::with_capacity(CAPACITY), hits: Vec::with_capacity(CAPACITY), ..Window::default() });
}

/// Run `f` with this thread's window.
pub fn with<R>(f: impl FnOnce(&mut Window) -> R) -> R {
    WINDOW.with(|w| f(&mut w.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_slots_cannot_alias_the_next_contacts_paint() {
        let mut w = Window::default();
        let full = (0, 0, 32, 32);
        w.begin(full, full);
        let (a, _) = w.cell(17, 4, 145, || 0.25);
        w.started(a).paint.lat.parts.push((7, 0.5));
        w.started(a).paint.vol = 2.0;
        w.cell(0, 0, 0, || 1.0);
        assert_eq!(w.cells.len(), 2);

        w.begin(full, full);
        // The old lookup for (17, 4) now points to (0, 0).
        let (b, _) = w.cell(0, 0, 0, || 0.75);
        assert_eq!(w.started(b).paint.vol, 0.0);
        assert!(w.started(b).paint.lat.parts.is_empty());
        let (a, k) = w.cell(17, 4, 145, || 0.5);
        assert_eq!(k, 0.5);
        assert_eq!(w.cell(17, 4, 145, || unreachable!()), (a, k));
        let mut landed = Vec::new();
        w.land(|cell| landed.push((cell.j, cell.k)));
        assert_eq!(landed, [(0, 0.75), (145, 0.5)]);
    }
}
