//! Bounded per-thread working window for engine 7's brush exchange.

use super::Rect;
use std::cell::RefCell;

pub const CAPACITY: usize = 1024;

pub(crate) const VOL: usize = 0;
pub(crate) const LAT0: usize = 1;
pub(crate) const HIDE0: usize = LAT0 + crate::wet::LAT;
pub(crate) const CURE: usize = HIDE0 + 10;
pub(crate) const COVER: usize = CURE + 1;
pub(crate) const SOLV: usize = COVER + 1;
pub(crate) const PACK: usize = SOLV + 1;

#[derive(Clone, Copy)]
pub(crate) struct Hit {
    pub i: usize,
    pub x: u32,
    pub y: u32,
    pub fl: f32,
}

#[derive(Clone)]
pub(crate) struct Acc {
    pub parts: Vec<(usize, f32)>,
    pub j: usize,
    pub k: f32,
    pub mask: u64,
    pub a: [f32; PACK],
}

#[derive(Default)]
pub struct Window {
    pub interior: Rect,
    pub read_halo: Rect,
    pub generation: u64,
    pub weights: Vec<f32>,
    pub(crate) hits: Vec<Hit>,
    cells: Vec<Acc>,
    stamp: Vec<u64>,
    used: Vec<u32>,
}

impl Window {
    pub(crate) fn begin(&mut self, read_halo: Rect, interior: Rect) {
        self.read_halo = read_halo;
        self.interior = interior;
        self.generation += 1;
        self.hits.clear();
        self.weights.clear();
        self.used.clear();
        let n = interior.2.saturating_sub(interior.0) * interior.3.saturating_sub(interior.1);
        if self.cells.len() < n {
            self.cells.resize(n, Acc { parts: Vec::new(), j: 0, k: 0.0, mask: 0, a: [0.0; PACK] });
            self.stamp.resize(n, 0);
        }
    }

    #[inline]
    pub(crate) fn cell(&mut self, x: usize, y: usize, j: usize, k: impl FnOnce() -> f32) -> &mut Acc {
        let r = self.interior;
        debug_assert!(x >= r.0 && y >= r.1 && x < r.2 && y < r.3, "plough cell ({x}, {y}) outside {r:?}");
        let c = (y - r.1) * (r.2 - r.0) + (x - r.0);
        if self.stamp[c] != self.generation {
            self.stamp[c] = self.generation;
            let cell = &mut self.cells[c];
            cell.parts.clear();
            cell.j = j;
            cell.k = k();
            cell.mask = 0;
            cell.a[VOL] = 0.0;
            cell.a[HIDE0..PACK].fill(0.0);
            self.used.push(c as u32);
        }
        &mut self.cells[c]
    }

    pub(crate) fn is_empty(&self) -> bool { self.used.is_empty() }
    pub(crate) fn hit_cells(&self) -> impl Iterator<Item = &Acc> + '_ {
        self.used.iter().map(|&c| &self.cells[c as usize])
    }
}

thread_local! {
    static WINDOW: RefCell<Window> = RefCell::new(Window { weights: Vec::with_capacity(CAPACITY), hits: Vec::with_capacity(CAPACITY), ..Window::default() });
}

pub fn with<R>(f: impl FnOnce(&mut Window) -> R) -> R {
    WINDOW.with(|w| f(&mut w.borrow_mut()))
}
