//! Engine 7: faster brush exchange, footprints, and block contact cache over engine 5.

#[allow(dead_code)]
pub(crate) mod add;
pub mod contact_cache;
pub mod exchange;
pub mod footprint;
pub mod window;

pub use footprint::Footprint;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub const ENGINE: u32 = 7;
pub type Rect = (usize, usize, usize, usize);

#[inline]
pub fn active(v: u32) -> bool { v >= ENGINE }

pub fn stats() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("E7_STATS").is_some_and(|v| v == "1"))
}

#[derive(Default)]
pub(crate) struct BatchStats {
    ready: AtomicUsize,
    peak_ready: AtomicUsize,
    running: AtomicUsize,
    peak_running: AtomicUsize,
    tile_ns: AtomicU64,
}

impl BatchStats {
    pub(crate) fn ready(&self, n: usize) {
        let now = self.ready.fetch_add(n, Ordering::Relaxed) + n;
        self.peak_ready.fetch_max(now, Ordering::Relaxed);
    }

    pub(crate) fn tile<T>(&self, work: impl FnOnce() -> T) -> T {
        let now = self.running.fetch_add(1, Ordering::Relaxed) + 1;
        self.peak_running.fetch_max(now, Ordering::Relaxed);
        let t = std::time::Instant::now();
        let v = work();
        self.tile_ns.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.running.fetch_sub(1, Ordering::Relaxed);
        self.ready.fetch_sub(1, Ordering::Relaxed);
        v
    }

    pub(crate) fn print(&self, tiles: usize, wall: f64) {
        static BATCH: AtomicUsize = AtomicUsize::new(0);
        let b = BATCH.fetch_add(1, Ordering::Relaxed) + 1;
        let tile_secs = self.tile_ns.load(Ordering::Relaxed) as f64 * 1e-9;
        eprintln!("E7BATCH\t{b}\t{tiles}\t{}\t{}\t{wall:.6}\t{tile_secs:.6}", self.peak_ready.load(Ordering::Relaxed), self.peak_running.load(Ordering::Relaxed));
    }
}

pub(crate) fn trace_stroke(sf: &crate::bristle::Surf, held: &crate::bristle::Held, g: &crate::bristle::Gesture, id: u32) {
    let r = |r: Option<Rect>| r.map_or("-".to_string(), |(x0, y0, x1, y1)| format!("{x0},{y0},{x1},{y1}"));
    let exact = Footprint::exact(held, g, id, sf.scale, sf.fw, sf.fh);
    let conservative = Footprint::conservative(&held.tool, g, sf.scale, sf.fw, sf.fh);
    eprintln!("E7NODE\t{id}\t-\t-\t-\t{}\t{}", r(exact), r(conservative));
}
