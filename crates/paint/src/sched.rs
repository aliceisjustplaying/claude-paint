//! Parallel tile scheduler for `work` and `stipple` passes.

use crate::bristle::{Bounds, Surf};
use crate::canvas::Canvas;
use crate::mask::Mask;
use crate::rng::Rng;
use rayon::Scope;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) type Rect = (usize, usize, usize, usize);

pub(crate) fn work_tile_scale(strokes: &[usize]) -> f32 {
    let longest = strokes.iter().copied().max().unwrap_or(0).max(32);
    (32.0 / longest as f32).sqrt().max(0.5)
}

pub(crate) fn quarter_work_tile_scale(strokes: &[usize]) -> f32 {
    if strokes.iter().any(|&n| n > 32) { 0.25 } else { 1.0 }
}

pub(crate) fn union(a: Bounds, b: Bounds) -> Bounds {
    match (a, b) {
        (None, r) | (r, None) => r,
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
    }
}

pub(crate) fn clip_mask<'a>(mask: &'a Mask, limit: Option<&'a Mask>, clip: bool, storage: &'a mut Option<Mask>) -> Option<&'a Mask> {
    match (limit, clip) {
        (Some(l), true) => Some(storage.insert(mask.clone().mul(l))),
        (Some(l), false) => Some(l),
        (None, true) => Some(mask),
        (None, false) => None,
    }
}

pub(crate) fn checkerboard_order(tw: usize, th: usize, rng: &mut Rng) -> Vec<usize> {
    let mut phases = [0usize, 1, 2, 3];
    for i in (1..4).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        phases.swap(i, j);
    }
    let parity = |t: usize| (t % tw) % 2 + 2 * ((t / tw) % 2);
    phases.iter().flat_map(|&p| (0..tw * th).filter(move |&t| parity(t) == p)).collect()
}

pub(crate) fn sweep_down((tw, th): (usize, usize)) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..tw * th).collect();
    idx.sort_by_key(|&i| (i / tw, (i % tw) % 2, i));
    idx
}

fn disjoint_groups(order: &[usize], rects: &[Option<Rect>]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &t in order {
        let Some(a) = rects[t] else { continue };
        if let Some(g) = groups.iter_mut().find(|g| g.iter().all(|&u| {
            let b = rects[u].unwrap();
            !(a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3)
        })) {
            g.push(t);
        } else {
            groups.push(vec![t]);
        }
    }
    groups
}

struct Ctx<'a, T, W> {
    order: &'a [usize],
    succ: Vec<Vec<usize>>,
    pending: Vec<AtomicUsize>,
    out: Vec<Mutex<Option<T>>>,
    work: &'a W,
    stats: Option<&'a crate::engine7::BatchStats>,
}

fn run<'a, 's, T: Send, W: Fn(usize) -> T + Sync>(c: &'a Ctx<'a, T, W>, s: &Scope<'s>, k: usize) where 'a: 's {
    let v = match c.stats { Some(st) => st.tile(|| (c.work)(c.order[k])), None => (c.work)(c.order[k]) };
    *c.out[k].lock().unwrap() = Some(v);
    for &j in &c.succ[k] {
        if c.pending[j].fetch_sub(1, Ordering::AcqRel) == 1 {
            if let Some(st) = c.stats { st.ready(1); }
            s.spawn(move |s| run(c, s, j));
        }
    }
}

pub(crate) fn run_ordered<T: Send, W: Fn(usize) -> T + Sync>(order: &[usize], rects: &[Option<Rect>], stats: Option<&crate::engine7::BatchStats>, work: W) -> Vec<T> {
    let n = order.len();
    if n == 0 { return Vec::new(); }
    if n == 1 {
        if let Some(st) = stats { st.ready(1); return vec![st.tile(|| work(order[0]))]; }
        return vec![work(order[0])];
    }
    let overlaps = |a: Rect, b: Rect| a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
    let r: Vec<Rect> = order.iter().map(|&i| rects[i].expect("tile without footprint")).collect();
    let (mut succ, mut count) = (vec![Vec::new(); n], vec![0usize; n]);
    let cw = r.iter().map(|q| q.2 - q.0).max().unwrap_or(1).max(1);
    let ch = r.iter().map(|q| q.3 - q.1).max().unwrap_or(1).max(1);
    let mut seen: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    for j in 0..n {
        let (cx, cy) = (r[j].0 / cw, r[j].1 / ch);
        for gy in cy.saturating_sub(1)..=cy + 1 {
            for gx in cx.saturating_sub(1)..=cx + 1 {
                if let Some(v) = seen.get(&(gx, gy)) {
                    for &i in v {
                        if overlaps(r[i], r[j]) { succ[i].push(j); count[j] += 1; }
                    }
                }
            }
        }
        seen.entry((cx, cy)).or_default().push(j);
    }
    let ctx = Ctx {
        order, succ, pending: count.iter().map(|&c| AtomicUsize::new(c)).collect(),
        out: (0..n).map(|_| Mutex::new(None)).collect(), work: &work, stats,
    };
    let ready: Vec<usize> = (0..n).filter(|&k| count[k] == 0).collect();
    if let Some(st) = stats { st.ready(ready.len()); }
    rayon::scope(|s| {
        for k in ready {
            let c = &ctx;
            s.spawn(move |s| run(c, s, k));
        }
    });
    ctx.out.into_iter().map(|m| m.into_inner().unwrap().expect("tile never ran")).collect()
}

pub(crate) enum TileOrder { Asked(Vec<usize>), Default(Vec<usize>), Quarter(Vec<usize>) }

pub(crate) struct Pass {
    pub grid: (usize, usize),
    pub order: TileOrder,
    pub rects: Vec<Option<Rect>>,
    pub secs: Vec<f64>,
    pub ids: Vec<u32>,
    pub slice: Option<f64>,
}

fn batches(order: &[usize], secs: &[f64], slice: Option<f64>, bounded: bool) -> Vec<(Vec<usize>, f64)> {
    let Some(limit) = slice.filter(|s| *s > 0.0) else {
        return vec![(order.to_vec(), order.iter().map(|&t| secs[t]).sum())];
    };
    let mut out: Vec<(Vec<usize>, f64)> = vec![(Vec::new(), 0.0)];
    for &t in order {
        let last = out.last_mut().unwrap();
        let split = if bounded { !last.0.is_empty() && last.1 + secs[t] > limit } else { last.1 >= limit };
        if split { out.push((vec![t], secs[t])); } else { last.0.push(t); last.1 += secs[t]; }
    }
    out
}

impl Canvas {
    pub(crate) fn paint_pass(&mut self, pass: Pass, serial: bool, paint: impl Fn(Surf, usize, u32) -> Bounds + Sync) {
        let Pass { grid, order, rects, secs, ids, slice } = pass;
        let regroup = matches!(order, TileOrder::Quarter(_));
        let order = match order {
            TileOrder::Default(_) | TileOrder::Quarter(_) if slice.is_some() => sweep_down(grid),
            TileOrder::Asked(o) | TileOrder::Default(o) | TileOrder::Quarter(o) => o,
        };
        let bounded = matches!((slice, self.hand_slice_secs()), (Some(limit), Some(base)) if limit > base);
        let batches = batches(&order, &secs, slice, bounded);
        let n_batches = batches.len();
        let mut offsets = vec![0u32; ids.len()];
        for (bi, (order, bsecs)) in batches.into_iter().enumerate() {
            let mut in_batch = order.clone();
            in_batch.sort_unstable();
            let n: u32 = in_batch.iter().map(|&t| ids[t]).sum();
            let first = if n > 0 { self.next_stroke_ids(n) } else { 0 };
            let mut acc = 0u32;
            for &t in &in_batch { offsets[t] = acc; acc += ids[t]; }
            let order = if regroup { disjoint_groups(&order, &rects).into_iter().flatten().collect() } else { order };
            let f = self.f;
            let order: Vec<usize> = order.into_iter().filter(|&t| rects[t].is_some_and(|r| f.clip(r).is_some())).collect();
            if std::env::var_os("PAINT_DEBUG").is_some() { eprintln!("  {} tiles", order.len()); }
            let surf = self.surf();
            let stats = crate::engine7::stats().then(crate::engine7::BatchStats::default);
            let t0 = std::time::Instant::now();
            let dirty = if serial {
                order.iter().map(|&t| paint(surf, t, first.wrapping_add(offsets[t]))).fold(None, union)
            } else {
                run_ordered(&order, &rects, stats.as_ref(), |t| paint(surf, t, first.wrapping_add(offsets[t]))).into_iter().fold(None, union)
            };
            if let Some(st) = &stats { st.print(order.len(), t0.elapsed().as_secs_f64()); }
            if let Some((x0, y0, x1, y1)) = dirty { self.wet.touch(x0, y0, x1, y1); }
            if bi + 1 < n_batches { self.hand_pass(bsecs); }
        }
    }
}
