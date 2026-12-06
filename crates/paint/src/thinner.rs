//! Thinner: solvent (turpentine, spirits) knifed into a pile (engine 3+).

use crate::canvas::Canvas;
use crate::surface::COAT_UM;
use crate::wet::{LAT, Latent, Prop, mix_into_n};
use rayon::prelude::*;

pub const STROKE_FILM_UM: f32 = 6.0;
pub const TAU_MIN: f64 = 2.0;
pub const TAU_DOUBLING_UM: f64 = 100.0;
pub const SPREAD_MM2_MIN: f32 = 0.06;
pub const THIN_FILM_UM: f32 = 2.0;
pub const FLOW_TICKS: u32 = 64;
pub(crate) const SOLVENT_FLOOR: f32 = 1e-8;
const MAX_SUBSTEPS: usize = 64;
const MAX_OUT: f32 = 0.5;
const PAR_MIN: usize = 24_576;

pub fn stroke_limit_um(t: f32) -> f32 {
    if t.is_nan() || t <= 0.0 { f32::INFINITY } else { let t = t.min(0.95); STROKE_FILM_UM * (1.0 - t) / t }
}

pub fn evaporation_tau_min(paint_um: f32) -> f64 {
    let h = if paint_um.is_finite() { paint_um.max(0.0) as f64 } else { 0.0 };
    TAU_MIN * (1.0 + h / TAU_DOUBLING_UM)
}

#[inline]
pub fn thin_film(h_um: f32) -> f32 {
    let h3 = if h_um.is_finite() { h_um.max(0.0).powi(3) } else { 0.0 };
    h3 / (h3 + THIN_FILM_UM.powi(3))
}

pub fn spread_mm2_min(phi: f32) -> f32 {
    if phi.is_nan() || phi <= 0.0 { return 0.0; }
    let phi = phi.min(0.95);
    SPREAD_MM2_MIN * phi / (1.0 - phi)
}

#[derive(Default)]
struct FlowNext {
    pv: f32,
    ps: f32,
    lat: Latent,
    lat_dirty: bool,
    hide: Prop,
    cure: f32,
    changed: bool,
    mob: f32,
    th_in: f32,
    cap: f32,
}

#[derive(Default)]
struct FlowScratch {
    active: Vec<usize>,
    indices: Vec<usize>,
    out: Vec<[f32; 4]>,
    next: Vec<FlowNext>,
    slot: Vec<u32>,
    stamp: Vec<u32>,
    epoch: u32,
}

thread_local! {
    static FLOW_SCRATCH: std::cell::RefCell<FlowScratch> = std::cell::RefCell::new(FlowScratch::default());
}

impl Canvas {
    pub(crate) fn peak_mobility(&self, solvent: &[usize]) -> f32 {
        let mob = |&i: &usize| {
            let (h, s) = (self.wet.vol[i] * COAT_UM, self.wet.solv[i]);
            if s <= 0.0 || h + s <= 0.0 { return 0.0; }
            let fl = self.wet.clock.px.get(i).map_or(1.0, |p| crate::drying::fluid(p.cure));
            spread_mm2_min(s / (h + s)) * fl * thin_film(h + s)
        };
        if solvent.len() < PAR_MIN {
            solvent.iter().map(mob).fold(0.0, f32::max)
        } else {
            solvent.par_iter().map(mob).reduce(|| 0.0, f32::max)
        }
    }

    pub(crate) fn evaporate_indices(&mut self, dt: f32, solvent: &mut Vec<usize>) {
        let e5 = self.engine >= 5;
        let dt = dt as f64;
        solvent.retain(|&i| {
            let s = &mut self.wet.solv[i];
            if *s > 0.0 {
                let h = self.wet.vol[i] * COAT_UM;
                *s = (*s as f64 * (-dt / evaporation_tau_min(h)).exp()) as f32;
                let floor = if e5 { SOLVENT_FLOOR.max(1e-5 * (h + THIN_FILM_UM)) } else { SOLVENT_FLOOR };
                if *s < floor { *s = 0.0; }
            }
            *s > 0.0
        });
    }

    /// Solvent-wet paint diffusion for `dt` minutes.
    pub(crate) fn spread(&mut self, dt: f32, solvent: &mut Vec<usize>) {
        if solvent.is_empty() || dt <= 0.0 { return; }
        let (w, h) = (self.f.w, self.f.h);
        let drain = self.drain;
        let soaks = drain && self.engine >= 4 && self.absorb_any;
        let e9 = self.engine >= crate::PIGMENT_MIXER;
        let lat_len = if e9 { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        let dx = self.px_mm();
        let px2 = dx * dx;
        let timed = self.wet.clock.px.len() == w * h;
        let packed = |wet: &crate::wet::Wet, i: usize| if drain { wet.hide[i][7].clamp(0.0, 1.0) } else { 0.0 };
        let mob_of = |v: f32, s: f32, cure: f32| -> f32 {
            if s <= 0.0 || v + s <= 0.0 { return 0.0; }
            let fl = if timed { crate::drying::fluid(cure) } else { 1.0 };
            spread_mm2_min(s / (v + s)) * fl * thin_film((v + s) * COAT_UM)
        };
        let mob = |wet: &crate::wet::Wet, i: usize| -> f32 {
            mob_of(wet.vol[i] * (1.0 - packed(wet, i)), wet.solv[i] / COAT_UM, if timed { wet.clock.px[i].cure } else { 0.0 })
        };

        let mut scratch = FLOW_SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
        scratch.active.clear();
        let (mut m_max, mut x0, mut y0, mut x1, mut y1) = (0.0f32, usize::MAX, usize::MAX, 0usize, 0usize);
        for &i in solvent.iter() {
            let m = mob(&self.wet, i);
            if m > 0.0 {
                scratch.active.push(i);
                m_max = m_max.max(m);
                let (x, y) = (i % w, i / w);
                x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x + 1); y1 = y1.max(y + 1);
            }
        }
        if m_max <= 0.0 {
            FLOW_SCRATCH.with(|s| *s.borrow_mut() = scratch);
            return;
        }
        let mut moved: Option<(usize, usize, usize, usize)> = None;
        let original_len = solvent.len();
        let mut left = dt;
        let mut used = 0;

        while left > 0.0 && m_max > 0.0 && used < MAX_SUBSTEPS {
            let need = ((m_max * left / px2) / 0.2).ceil().max(1.0);
            let sub = if need > (MAX_SUBSTEPS - used) as f32 { 0.2 * px2 / m_max } else { left / need };
            let k = sub / px2;
            (x0, y0, x1, y1) = (x0.saturating_sub(1), y0.saturating_sub(1), (x1 + 1).min(w), (y1 + 1).min(h));
            let (rw, rh) = (x1 - x0, y1 - y0);
            let sparse = scratch.active.len() < rw * rh / 8;
            scratch.indices.clear();
            let mut use_slot = false;
            if sparse {
                for &i in &scratch.active {
                    let (x, y) = (i % w, i / w);
                    scratch.indices.push(i);
                    if x > 0 { scratch.indices.push(i - 1); }
                    if x + 1 < w { scratch.indices.push(i + 1); }
                    if y > 0 { scratch.indices.push(i - w); }
                    if y + 1 < h { scratch.indices.push(i + w); }
                }
                scratch.indices.sort_unstable();
                scratch.indices.dedup();
                if rw * rh <= 1_000_000 {
                    use_slot = true;
                    let n = rw * rh;
                    if scratch.slot.len() < n { scratch.slot.resize(n, 0); scratch.stamp.resize(n, 0); }
                    scratch.epoch = scratch.epoch.wrapping_add(1);
                    if scratch.epoch == 0 { scratch.stamp.fill(0); scratch.epoch = 1; }
                    let g = scratch.epoch;
                    for (idx, &i) in scratch.indices.iter().enumerate() {
                        let c = (i / w - y0) * rw + (i % w - x0);
                        scratch.stamp[c] = g;
                        scratch.slot[c] = idx as u32;
                    }
                }
            }
            let len = if sparse { scratch.indices.len() } else { rw * rh };
            let parallel = len >= PAR_MIN;
            let indices = &scratch.indices;
            let index = |k2: usize| if sparse { indices[k2] } else { (y0 + k2 / rw) * w + x0 + k2 % rw };
            let wet = &self.wet;
            let height = &self.height;
            let absorb = &self.absorb;

            let outflow = |k2: usize| -> [f32; 4] {
                let i = index(k2);
                let (x, y) = (i % w, i / w);
                let l = wet.vol[i] + wet.solv[i] / COAT_UM;
                let m = mob(wet, i);
                let lm = l - wet.vol[i] * packed(wet, i);
                if m <= 0.0 || l <= 0.0 || lm <= 0.0 { return [0.0; 4]; }
                let z = height[i] + l * COAT_UM;
                let nb = [(x > x0).then(|| i - 1), (x + 1 < x1).then(|| i + 1), (y > y0).then(|| i - w), (y + 1 < y1).then(|| i + w)];
                let (mut q, mut sum) = ([0.0f32; 4], 0.0f32);
                for (d, j) in nb.iter().enumerate() {
                    if let Some(j) = *j {
                        let zj = height[j] + wet.vol[j] * COAT_UM + wet.solv[j];
                        if z > zj { q[d] = m * k * (z - zj) / COAT_UM; sum += q[d]; }
                    }
                }
                if sum > MAX_OUT * lm {
                    let f = MAX_OUT * lm / sum;
                    for v in &mut q { *v *= f; }
                }
                q
            };
            scratch.out.clear();
            if parallel {
                (0..len).into_par_iter().map(outflow).collect_into_vec(&mut scratch.out);
            } else {
                scratch.out.extend((0..len).map(outflow));
            }
            if scratch.out.iter().all(|q| q[0] <= 0.0 && q[1] <= 0.0 && q[2] <= 0.0 && q[3] <= 0.0) { break; }
            used += 1;
            left -= sub;

            let cure_of = |i: usize| if timed { wet.clock.px[i].cure } else { 0.0 };
            let th_of = |i: usize| if timed { wet.clock.px[i].th } else { 0.0 };
            let (slot, stamp, epoch) = (&scratch.slot, &scratch.stamp, scratch.epoch);
            let at = |x: usize, y: usize| -> Option<usize> {
                if !sparse { Some((y - y0) * rw + x - x0) }
                else if use_slot { let c = (y - y0) * rw + x - x0; (stamp[c] == epoch).then(|| slot[c] as usize) }
                else { indices.binary_search(&(y * w + x)).ok() }
            };
            let out = &scratch.out;
            let gather = |k2: usize, cell: &mut FlowNext| {
                let i = index(k2);
                let (x, y) = (i % w, i / w);
                let (v, s) = (wet.vol[i], wet.solv[i] / COAT_UM);
                let l = v + s;
                let gone: f32 = out[k2].iter().sum();
                let from = [
                    (x > 0 && x > x0).then(|| (x - 1, y, 1usize)),
                    (x + 1 < x1).then(|| (x + 1, y, 0usize)),
                    (y > 0 && y > y0).then(|| (x, y - 1, 3usize)),
                    (y + 1 < y1).then(|| (x, y + 1, 2usize)),
                ];
                let mut any_in = false;
                for &(fx, fy, d) in from.iter().flatten() {
                    if let Some(ki) = at(fx, fy) && out[ki][d] > 0.0 { any_in = true; break; }
                }
                cell.lat_dirty = false;
                if gone <= 0.0 && !any_in {
                    let cure = cure_of(i);
                    let hide = wet.hide[i];
                    let flowing = if drain { v * (1.0 - hide[7].clamp(0.0, 1.0)) } else { v };
                    cell.changed = false;
                    cell.mob = mob_of(flowing, s, cure);
                    return;
                }
                let keep = if l > 0.0 { ((l - gone) / l).max(0.0) } else { 0.0 };
                let (mut pv, mut ps, mut hide, mut cure) = (v * keep, s * keep, wet.hide[i], cure_of(i));
                let pk = packed(wet, i);
                if pk > 0.0 && gone > 0.0 {
                    let lm = l - v * pk;
                    let (pl, sl) = (gone * v * (1.0 - pk) / lm, gone * s / lm);
                    (pv, ps) = ((v - pl).max(0.0), (s - sl).max(0.0));
                    if pv > 1e-9 {
                        let top = crate::bristle::surface_oil(&hide);
                        hide[4] = ((hide[4] * v - top * pl) / pv).max(0.0);
                        hide[7] = (pk * v / pv).min(1.0);
                    }
                }
                let init_lat = |cell: &mut FlowNext| {
                    if !cell.lat_dirty {
                        cell.lat.color[..lat_len].copy_from_slice(&wet.lat[i].color[..lat_len]);
                        cell.lat.parts.clone_from(&wet.lat[i].parts);
                        if !cell.lat.layers.is_empty() { cell.lat.layers.clear(); }
                        cell.lat_dirty = true;
                    }
                };
                let (mut qin, mut thin) = (0.0f32, 0.0f32);
                if any_in {
                    for &(fx, fy, d) in from.iter().flatten() {
                        let Some(ki) = at(fx, fy) else { continue };
                        let q = out[ki][d];
                        if q <= 0.0 { continue; }
                        let j = fy * w + fx;
                        let vj = wet.vol[j] * (1.0 - packed(wet, j));
                        let lj = vj + wet.solv[j] / COAT_UM;
                        if lj <= 0.0 { continue; }
                        let (qp, qs) = (q * vj / lj, q * (wet.solv[j] / COAT_UM) / lj);
                        if qp > 0.0 {
                            init_lat(cell);
                            qin += qp;
                            thin += qp * th_of(j);
                            cure = if pv + qp > 0.0 { cure + (cure_of(j) - cure) * qp / (pv + qp) } else { cure };
                            let hj = wet.hide[j];
                            let hj = if drain { let mut h = crate::bristle::fluid_of(hj); h[4] = crate::bristle::surface_oil(&hj); h } else { hj };
                            mix_into_n(&mut pv, &mut cell.lat, &mut hide, qp, &wet.lat[j], hj, lat_len);
                        }
                        ps += qs;
                    }
                }
                let mut cap = if soaks { absorb[i] } else { 0.0 };
                if soaks && qin > 0.0 {
                    let scatter = hide[0];
                    pv = crate::bristle::ground_drain(&mut cap, pv, &mut hide);
                    if e9 && scatter > 0.0 {
                        init_lat(cell);
                        cell.lat.concentrate(hide[0] / scatter);
                    }
                }
                let cure = if pv <= 0.0 { 0.0 } else { cure };
                let own = th_of(i);
                let th_in = if qin <= 0.0 { own } else if own > 0.0 && v * keep > 0.0 { (own * v * keep + thin) / (v * keep + qin) } else { thin / qin };
                let flowing = if drain { pv * (1.0 - hide[7].clamp(0.0, 1.0)) } else { pv };
                (cell.pv, cell.ps, cell.hide, cell.cure, cell.changed, cell.mob, cell.th_in, cell.cap) =
                    (pv, ps, hide, cure, true, mob_of(flowing, ps, cure), th_in, cap);
            };
            if scratch.next.len() < len { scratch.next.resize_with(len, FlowNext::default); }
            if parallel {
                scratch.next[..len].par_iter_mut().enumerate().for_each(|(k2, cell)| gather(k2, cell));
            } else {
                for (k2, cell) in scratch.next[..len].iter_mut().enumerate() { gather(k2, cell); }
            }

            m_max = 0.0;
            scratch.active.clear();
            for (k2, cell) in scratch.next[..len].iter_mut().enumerate() {
                let i = if sparse { scratch.indices[k2] } else { (y0 + k2 / rw) * w + x0 + k2 % rw };
                if cell.mob > 0.0 {
                    m_max = m_max.max(cell.mob);
                    scratch.active.push(i);
                }
                if !cell.changed { continue; }
                let (x, y) = (i % w, i / w);
                moved = Some(match moved {
                    None => (x, y, x + 1, y + 1),
                    Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x + 1), d.max(y + 1)),
                });
                let was_bare = self.wet.vol[i] < 1e-5;
                self.wet.vol[i] = cell.pv;
                if cell.ps > 0.0 && self.wet.solv[i] <= 0.0 { solvent.push(i); }
                self.wet.solv[i] = cell.ps * COAT_UM;
                if cell.lat_dirty {
                    let dst = &mut self.wet.lat[i];
                    dst.color[..lat_len].copy_from_slice(&cell.lat.color[..lat_len]);
                    dst.parts.clone_from(&cell.lat.parts);
                }
                if !self.wet.lat[i].layers.is_empty() {
                    self.wet.lat[i].layers = Vec::new();
                }
                self.wet.hide[i] = cell.hide;
                if soaks { self.absorb[i] = cell.cap; }
                if was_bare && cell.pv >= 1e-5 { self.wet.cover[i] = 1.0; }
                if timed {
                    let p = &mut self.wet.clock.px[i];
                    p.cure = cell.cure;
                    if !was_bare {
                        p.seen = cell.pv;
                    } else if cell.th_in > 0.0 {
                        p.th = cell.th_in;
                        if cell.pv >= 1e-5 {
                            (p.seen, p.lev) = (cell.pv, if e9 { 0.0 } else { crate::surface::SET_TIME * crate::drying::fluid(cell.cure) });
                        }
                    }
                }
            }
        }
        if solvent.len() != original_len {
            solvent.sort_unstable();
            solvent.dedup();
        }
        solvent.retain(|&i| self.wet.solv[i] > 0.0);
        if let Some((a, b, c, d)) = moved { self.wet.touch(a, b, c, d); }
        FLOW_SCRATCH.with(|s| *s.borrow_mut() = scratch);
    }

    pub fn cure_at(&self, x: f32, y: f32) -> f32 {
        let i = self.f.index(x, y);
        if self.wet.vol[i] < 1e-5 { return 0.0; }
        self.wet.clock.px.get(i).map_or(0.0, |p| p.cure)
    }
}

#[cfg(test)]
mod tests {
    use crate::canvas::Canvas;
    use crate::color::hex;
    use crate::wet::Paint;

    fn canvas(engine: u32) -> Canvas {
        let mut c = Canvas::new(120, 1.0, hex("#d8cdb8")).with_engine(engine);
        c.prime(hex("#b9a98c"), 0.9, 40.0, 0.6, 0.0, 7);
        c
    }

    fn sienna(t: f32) -> Paint {
        let p = Paint::new(hex("#9a5a2a"), 0.85, 0.8);
        if t > 0.0 { p.with_thinner(t) } else { p }
    }

    /// With the drain switch the flow's sparse set (`spread`'s `active` and
    /// its mobilities, built from `mob`) reads each film's packed share: two
    /// lone spots of paint packed through, under solvent, give up only their
    /// solvent, which still flows (they are in the set); half packed, they
    /// keep their packed paint and what leaves is the liquid above it, leaner
    /// in paint than an unpacked film's (and, thinner, it flows faster);
    /// without the switch the packed share is not read. (Two spots 60 px apart: the set is sparse, 2 of a box
    /// some 60 × 3 px.)
    #[test]
    fn the_sparse_flow_set_moves_only_the_liquid_above_packed_paint() {
        let run = |drain: bool, pk: f32| {
            let mut c = canvas(5).with_drain(drain);
            c.wet.ensure_solvent();
            let w = c.f.w;
            let y = c.f.h / 2;
            let lat = sienna(0.0).latent();
            let spots = [y * w + 30, y * w + 90];
            for &i in &spots {
                c.wet.vol[i] = 2.0;
                c.wet.solv[i] = super::COAT_UM;
                c.wet.lat[i] = lat.clone();
                c.wet.hide[i] = [0.8, 0.6, 1.0, 0.0, 1.0, 0.7, 0.6, pk, 0.5, 0.0];
                c.wet.stroke[i] = 1;
            }
            let mut solvent: Vec<usize> = spots.to_vec();
            c.spread(10.0, &mut solvent);
            let moved: f64 = spots.iter().flat_map(|&i| [i - 1, i + 1, i - w, i + w]).map(|j| c.wet.vol[j] as f64).sum();
            let solv: f64 = spots.iter().flat_map(|&i| [i - 1, i + 1, i - w, i + w]).map(|j| c.wet.solv[j] as f64).sum();
            (c.wet.vol.clone(), spots.map(|i| c.wet.vol[i]), moved, solv)
        };
        let (_, kept, moved, solv) = run(true, 1.0);
        assert!(kept == [2.0, 2.0] && moved == 0.0 && solv > 0.0, "packed through: only the solvent leaves ({kept:?} {moved} {solv})");
        let (fluid, half) = (run(true, 0.0), run(true, 0.5));
        assert!(fluid.2 > 0.0 && half.2 > 0.0 && half.1.iter().all(|&v| v >= 1.0 - 1e-6), "half packed keeps its packed paint: {:?}", half.1);
        assert!(half.2 / half.3 < fluid.2 / fluid.3, "the liquid above packed paint is leaner: {} < {}", half.2 / half.3, fluid.2 / fluid.3);
        crate::tests::image_tolerance::assert_fields_close(run(false, 1.0).0, fluid.0);
    }

    /// With the drain switch, thinned paint that flows off a film whose
    /// ground is saturated onto bare absorbent ground is laid there as a
    /// brush lays it (`Surf::add`): the ground drains it (`ground_drain`),
    /// so its packed share rises and the ground's absorbency there falls by
    /// the oil it took, and the paint is thinner by that oil. Without the
    /// switch the flow doesn't read the absorbency: it moves the paint as on
    /// an oil ground and leaves the absorbency as it was; with the switch on
    /// an oil ground it flows as without it.
    #[test]
    fn paint_the_flow_brings_onto_absorbent_ground_drains_there() {
        let run = |drain: bool, absorbent: f32| {
            let mut c = canvas(5).with_drain(drain);
            c.ground_finish(absorbent);
            c.wet.ensure_solvent();
            let (w, y) = (c.f.w, c.f.h / 2);
            let lat = sienna(0.0).latent();
            let src = y * w + 60;
            // (thick paint under as much solvent: the ground under it took
            // all it could)
            c.wet.vol[src] = 3.0;
            c.wet.solv[src] = 3.0 * super::COAT_UM;
            c.wet.lat[src] = lat;
            c.wet.hide[src] = [0.8, 0.0, 1.0, 0.0, 0.9, 0.7, 0.6, 0.0, 0.5, 0.0];
            c.wet.stroke[src] = 1;
            c.absorb[src] = 0.0;
            let mut solvent = vec![src];
            c.spread(10.0, &mut solvent);
            let near: Vec<usize> = [src - 1, src + 1, src - w, src + w].into();
            (c.wet.vol.clone(), c.wet.solv.clone(), c.wet.hide.clone(), c.absorb.clone(), near)
        };
        let full = crate::canvas::ABSORB_COATS;
        let (vol, _, hide, absorb, near) = run(true, 1.0);
        for &j in &near {
            assert!(vol[j] > 0.0 && hide[j][7] > 0.5 && absorb[j] < full - 1e-4, "drained where it came: {} coats packed {} absorbency {}", vol[j], hide[j][7], absorb[j]);
            assert!(hide[j][4] < 0.9, "leaner: {:?}", hide[j]);
        }
        let (off, oil) = (run(false, 1.0), run(false, 0.0));
        crate::tests::image_tolerance::assert_fields_close(off.0.iter().copied(), oil.0.iter().copied());
        crate::tests::image_tolerance::assert_fields_close(off.1.iter().copied(), oil.1.iter().copied());
        crate::tests::image_tolerance::assert_fields_close(off.2.iter().flatten().copied(), oil.2.iter().flatten().copied());
        assert!(off.3.iter().filter(|&&a| a != full).count() == 1, "nor changed (but under the source, set saturated)");
        for &j in &near {
            assert!(off.2[j][7] == 0.0 && vol[j] < off.0[j], "unpacked, and thicker by the oil: {} > {}", off.0[j], vol[j]);
        }
        let on_oil = run(true, 0.0);
        crate::tests::image_tolerance::assert_fields_close(on_oil.0, oil.0);
        crate::tests::image_tolerance::assert_fields_close(on_oil.1, oil.1);
        crate::tests::image_tolerance::assert_fields_close(on_oil.2.iter().flatten().copied(), oil.2.iter().flatten().copied());
    }

    #[test]
    fn drained_flow_conserves_integrated_scattering() {
        let mut c = canvas(5).with_drain(true);
        c.ground_finish(1.0);
        c.wet.ensure_solvent();
        let src = (c.f.h / 2) * c.f.w + c.f.w / 2;
        c.wet.vol[src] = 3.0;
        c.wet.solv[src] = 3.0 * super::COAT_UM;
        c.wet.lat[src] = sienna(0.0).latent();
        c.wet.hide[src] = [0.8, 0.0, 1.0, 0.0, 0.9, 0.7, 0.6, 0.0, 0.5, 0.0];
        c.wet.stroke[src] = 1;
        c.absorb[src] = 0.0;
        let mut solvent = vec![src];
        c.spread(10.0, &mut solvent);
        let mass: f64 = c.wet.vol.iter().zip(&c.wet.hide).map(|(&v, h)| (v * h[0]) as f64).sum();
        let volume: f32 = c.wet.vol.iter().sum();
        assert!(volume < 3.0 - 1e-4);
        assert!((mass - 2.4).abs() < 1e-6, "2.4 -> {mass}");
    }
}
