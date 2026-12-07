//! Painter's layer over grown broadleaved wood: drawn limbs, banded wood strokes, twig mass.

#![allow(dead_code)]

use super::super::geom::{P, bounds_of, edge_dist, inside_poly};
use super::{Limb, Tree};
use paint::path::{dist, length};
use paint::{Frame, Mask, Shape, lerp};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct WoodStroke { pub pts: Vec<P>, pub w: Vec<f32>, pub limb: usize, pub tip: bool, pub fine: bool, pub own: usize }

fn subdivide(p: &[P], w: &[f32], own: usize, h: f32) -> (Vec<P>, Vec<f32>, usize) {
    let (mut op, mut ow, mut own2) = (vec![p[0]], vec![w[0]], 1);
    for k in 1..p.len() {
        let (a, b) = (p[k - 1], p[k]);
        let m = ((dist(a, b) / h).ceil() as usize).max(1);
        for j in 1..=m {
            let t = j as f32 / m as f32;
            op.push((lerp(a.0, b.0, t), lerp(a.1, b.1, t)));
            ow.push(lerp(w[k - 1], w[k], t));
        }
        if k < own { own2 = op.len(); }
    }
    (op, ow, own2)
}

impl Tree {
    pub fn is_fine(&self, l: &Limb) -> bool { l.twig || l.w[0] < 2.0 * self.twig_w }

    pub fn drawn(&self, detail: f32) -> Vec<bool> {
        let n = self.limbs.len();
        if detail >= 1.0 { return vec![true; n]; }
        let fine: Vec<bool> = self.limbs.iter().map(|l| self.is_fine(l)).collect();
        let len: Vec<f32> = self.limbs.iter().map(|l| length(&l.pts)).collect();
        let mut on: Vec<bool> = fine.iter().map(|f| !f).collect();
        let (x0, y0, x1, y1) = bounds_of(&self.crown);
        let reach = (0.2 * (x1 - x0).min(y1 - y0)).max(1.0);
        let mut cand: Vec<(f32, usize)> = (0..n).filter(|&i| fine[i] && self.limbs[i].pts.len() >= 2).map(|i| {
            let l = &self.limbs[i];
            let tip = *l.pts.last().unwrap();
            let outer = if inside_poly(&self.crown, tip.0, tip.1) { 1.0 - (edge_dist(&self.crown, tip.0, tip.1) / reach).min(1.0) } else { 1.0 };
            (len[i] * if l.lead { 1.6 } else { 1.0 } * (0.6 + 0.8 * outer) * (0.5 + paint::rng::hash2(i as i64, 41, self.seed)), i)
        }).collect();
        cand.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let (budget, mut acc, gap) = (detail.max(0.0) * cand.iter().map(|c| len[c.1]).sum::<f32>(), 0.0, 0.5 * self.step);
        let mut starts: HashMap<usize, Vec<P>> = HashMap::new();
        for (_, i) in cand {
            if acc >= budget { break; }
            let l = &self.limbs[i];
            if let Some(p) = l.parent {
                let s0 = l.pts[0];
                if !l.lead && starts.get(&p).is_some_and(|v| v.iter().any(|q| (q.0 - s0.0).powi(2) + (q.1 - s0.1).powi(2) < gap * gap)) { continue; }
                starts.entry(p).or_default().push(s0);
            }
            let mut j = i;
            while !on[j] {
                on[j] = true;
                if fine[j] { acc += len[j]; }
                match self.limbs[j].parent { Some(p) => j = p, None => break }
            }
        }
        on
    }

    pub fn wood_strokes(&self, lo: f32, hi: f32, detail: f32) -> Vec<WoodStroke> {
        let (on, n) = (self.drawn(detail), self.limbs.len());
        let band = |w: f32| w >= lo && w < hi;
        let mut lead_of = vec![None; n];
        for (i, l) in self.limbs.iter().enumerate() {
            if l.lead && on[i] && l.pts.len() >= 2 && l.w.iter().all(|&w| band(w))
                && let Some(p) = l.parent && on[p] && self.limbs[p].w.last().is_some_and(|&w| band(w))
            { lead_of[p] = Some(i); }
        }
        let mut out = vec![];
        for (i, l) in self.limbs.iter().enumerate() {
            let m = l.pts.len();
            if !on[i] || m < 2 || (l.lead && l.parent.is_some_and(|p| lead_of[p] == Some(i))) { continue; }
            let mut k = 0;
            while k < m {
                if !band(l.w[k]) { k += 1; continue; }
                let s = k;
                while k < m && band(l.w[k]) { k += 1; }
                let (a, b) = (s.saturating_sub(1), if k < m { k + 1 } else { m });
                let (mut pts, mut w) = (l.pts[a..b].to_vec(), l.w[a..b].to_vec());
                if a == 0 && let Some(p) = l.parent && let Some(j) = self.limbs[p].pts.iter().position(|q| *q == l.pts[0]).filter(|&j| j > 0) {
                    let (q, r) = (self.limbs[p].pts[j - 1], self.limbs[p].pts[j]);
                    pts.insert(0, (0.5 * (q.0 + r.0), 0.5 * (q.1 + r.1)));
                    w.insert(0, l.w[0]);
                }
                let (tip, own) = (k >= m, pts.len());
                if tip && let Some(t) = lead_of[i] { pts.extend_from_slice(&self.limbs[t].pts[1..]); w.extend_from_slice(&self.limbs[t].w[1..]); }
                if pts.len() >= 2 {
                    let (pts, w, own) = if self.angular { subdivide(&pts, &w, own, 0.5) } else { (pts, w, own) };
                    out.push(WoodStroke { pts, w, limb: i, tip, fine: self.is_fine(l), own });
                }
            }
        }
        out
    }

    pub fn twig_mass(&self, f: Frame, detail: f32) -> Mask {
        let on = self.drawn(detail);
        let (mut shape, mut shape_on, mut tl, mut nt) = (Shape::new(), Shape::new(), 0.0, 0);
        for (i, l) in self.limbs.iter().enumerate() {
            if !self.is_fine(l) || l.pts.len() < 2 { continue; }
            if l.twig { tl += length(&l.pts); nt += 1; }
            let w = vec![0.5; l.pts.len()];
            if on[i] { shape_on = shape_on.ribbon(&l.pts, &w); } else { shape = shape.ribbon(&l.pts, &w); }
        }
        let reach = if nt > 0 { 0.5 * tl / nt as f32 } else { self.step };
        let mut m = Mask::from_shape(f, shape).union(&Mask::from_shape(f, shape_on).map(|v| 0.35 * v)).blur(reach);
        let mut v: Vec<f32> = m.data.iter().copied().filter(|&v| v > 1e-3).collect();
        if !v.is_empty() {
            let k = ((v.len() - 1) as f32 * 0.98) as usize;
            let q = (*v.select_nth_unstable_by(k, f32::total_cmp).1).max(1e-4);
            m = m.map(|x| (x / q).clamp(0.0, 1.0));
        }
        m
    }
}
