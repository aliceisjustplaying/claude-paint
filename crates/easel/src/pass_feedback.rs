use crate::api::Studio;
use paint::{Mask, Stage};
use std::collections::{HashMap, hash_map::Entry};

#[derive(Default)]
pub(crate) struct DryingFeedback {
    queries: Vec<(f32, f32, Stage)>,
    query_index: HashMap<(u32, u32), usize>,
    lines: usize,
    omitted: usize,
}

impl DryingFeedback {
    pub(crate) fn begin(&mut self) {
        self.queries.clear();
        self.query_index.clear();
        self.lines = 0;
        self.omitted = 0;
    }

    pub(crate) fn queried(&mut self, x: f32, y: f32, stage: Stage) {
        if x.is_nan() || y.is_nan() {
            self.queries.push((x, y, stage));
            return;
        }
        let key = (if x == 0.0 { 0 } else { x.to_bits() }, if y == 0.0 { 0 } else { y.to_bits() });
        match self.query_index.entry(key) {
            Entry::Occupied(e) => self.queries[*e.get()].2 = stage,
            Entry::Vacant(e) => { e.insert(self.queries.len()); self.queries.push((x, y, stage)); }
        }
    }
}

pub(crate) fn drying_pass(s: &mut Studio, mask: &Mask, clip: Option<&Mask>, (x0, y0, x1, y1): (usize, usize, usize, usize), verb: &str) {
    let Some(c) = s.canvas.as_ref() else { return };
    let f = mask.f;
    let mut weights = [0.0f64; 4];
    for y in y0..y1 {
        let uy = f.uy(y);
        let row = y * f.w;
        for x in x0..x1 {
            let i = row + x;
            let w = mask.data[i] * clip.map_or(1.0, |m| m.data[i]);
            if w > 0.0 { weights[c.drying_at(f.ux(x), uy) as usize] += w as f64; }
        }
    }
    let lines_before = s.drying_feedback.lines;
    let mut omitted = false;
    let total: f64 = weights.iter().sum();
    if total > 0.0 && weights[1] + weights[2] >= total * 0.1 {
        if s.drying_feedback.lines < 3 {
            let (setting, tacky) = (weights[1] * 100.0 / total, weights[2] * 100.0 / total);
            s.out.push_str(&format!("{verb}: {:.0}% of this pass went onto setting or tacky paint (setting {setting:.0}%, tacky {tacky:.0}%).\n", setting + tacky));
            s.drying_feedback.lines += 1;
        } else { omitted = true; }
    }
    for &(x, y, stage) in &s.drying_feedback.queries {
        let i = f.index(x, y);
        if !f.holds(x, y) || mask.data[i] * clip.map_or(1.0, |m| m.data[i]) <= 0.0 || c.drying_at(x, y) != stage { continue; }
        if s.drying_feedback.lines < 3 {
            let name = match stage { Stage::Open => "open", Stage::Setting => "setting", Stage::Tacky => "tacky", Stage::Dry => "dry" };
            s.out.push_str(&format!("{verb}: the paint at {x},{y} was {name} when this pass went over it (drying() said so earlier in this chunk).\n"));
            s.drying_feedback.lines += 1;
        } else {
            omitted |= matches!(stage, Stage::Setting | Stage::Tacky);
        }
    }
    s.drying_feedback.omitted += usize::from(omitted && s.drying_feedback.lines == lines_before);
}

pub(crate) fn finish(s: &mut Studio) {
    if s.drying_feedback.omitted > 0 {
        s.out.push_str(&format!("(and {} more passes on setting or tacky paint)\n", s.drying_feedback.omitted));
    }
}

pub(crate) fn pass(s: &mut Studio, original: &Mask, mask: &Mask, clip: Option<&Mask>, options: &str, verb: &str, marks: u64) {
    // Fast path: neither notice can fire when marks were laid and no depth/clip option was passed.
    if marks > 0 && options.is_empty() { return; }
    let scale2 = mask.f.scale as f64 * mask.f.scale as f64;
    let (mut total, mut kept) = (0.0f64, 0.0f64);
    if options.is_empty() {
        let cap = 25.0 * scale2;
        for (i, &v) in mask.data.iter().enumerate() {
            kept += (v * clip.map_or(1.0, |c| c.data[i])).max(0.0) as f64;
            if kept >= cap { return; }
        }
    } else {
        for (i, &v) in original.data.iter().enumerate() {
            total += v.max(0.0) as f64;
            kept += (mask.data[i] * clip.map_or(1.0, |c| c.data[i])).max(0.0) as f64;
        }
    }
    let area = kept / scale2;
    if marks == 0 && kept == 0.0 {
        s.out.push_str(&format!("{verb}: nothing to paint: the mask covers 0 sq units (m:area() is 0), so this pass laid no paint.\n"));
    } else if marks == 0 && area < 25.0 {
        s.out.push_str(&format!("{verb}: almost nothing to paint: the mask covers only {area:.0} sq units, so this pass laid almost no paint.\n"));
    }
    if !options.is_empty() && total > 0.0 && kept < total * 0.05 {
        let original_area = total / scale2;
        s.out.push_str(&format!("{verb}: {options} kept {:.0}% of the mask to paint ({area:.0} of its {original_area:.0} sq units).\n", 100.0 * kept / total));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn drying_queries_deduplicate_by_position() {
        let mut fb = super::DryingFeedback::default();
        fb.queried(0.0, 3.0, paint::Stage::Open);
        fb.queried(2.0, 1.0, paint::Stage::Dry);
        fb.queried(-0.0, 3.0, paint::Stage::Tacky);
        fb.queried(2.0, 1.0, paint::Stage::Setting);
        assert_eq!(fb.queries, vec![(0.0, 3.0, paint::Stage::Tacky), (2.0, 1.0, paint::Stage::Setting)]);
        fb.queried(f32::NAN, 1.0, paint::Stage::Open);
        assert_eq!((fb.queries.len(), fb.query_index.len()), (3, 2));
        fb.begin();
        assert!(fb.queries.is_empty());
    }
}
