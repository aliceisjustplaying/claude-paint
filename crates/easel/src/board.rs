//! Palette board: finite live heaps, dirt transfer, mixing-area residue, and limited set-outs.

use paint::Palette;

pub const LIVE: usize = 16;
const DIRT_CAP: f32 = 0.5;
const VISIT: f32 = 0.03;
const RESIDUE_FOLLOW: f32 = 0.12;
const SEEP: f32 = 0.08;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Heap {
    pub id: u64,
    pub name: Option<String>,
    pub parts: Vec<(usize, f32)>,
    pub given_sum: f32,
    pub medium: f32,
    pub solvent: f32,
    pub oil_rate: f32,
    pub thinner: f32,
    pub dirt: Vec<(usize, f32)>,
    pub changed: bool,
    pub added: bool,
    pub scraped: bool,
}

fn add_part(dst: &mut Vec<(usize, f32)>, i: usize, v: f32) {
    if let Some(p) = dst.iter_mut().find(|p| p.0 == i) { p.1 += v; } else { dst.push((i, v)); }
}

impl Heap {
    pub fn volume(&self) -> f32 { self.parts.iter().map(|p| p.1).sum() }
    pub fn dirt_volume(&self) -> f32 { self.dirt.iter().map(|p| p.1).sum() }
    pub fn fractions(&self) -> Vec<(usize, f32)> {
        let mut all = self.parts.clone();
        for &(i, v) in &self.dirt { add_part(&mut all, i, v); }
        let s: f32 = all.iter().map(|p| p.1).sum();
        all.retain(|p| p.1 > 0.0);
        for p in &mut all { p.1 /= s.max(1e-9); }
        all
    }
    pub fn dirt_share(&self) -> f32 { let d = self.dirt_volume(); d / (self.volume() + d).max(1e-9) }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Board {
    pub heaps: Vec<Heap>,
    pub next_id: u64,
    pub dirty: f32,
    pub set_out: Option<Vec<usize>>,
    pub last: Option<(Vec<(usize, f32)>, f32)>,
    pub residue: Vec<(usize, f32)>,
    pub residue_amount: f32,
    pub refuses_full: bool,
}

#[derive(Debug)]
pub struct Full;

fn blend(a: &[(usize, f32)], b: &[(usize, f32)], t: f32) -> Vec<(usize, f32)> {
    let mut out: Vec<(usize, f32)> = a.iter().map(|&(i, f)| (i, f * (1.0 - t))).collect();
    for &(i, f) in b { add_part(&mut out, i, f * t); }
    out.retain(|p| p.1 > 1e-6);
    out
}

impl Board {
    pub fn knife(&mut self, parts: Vec<(usize, f32)>, given_sum: f32, medium: f32, solvent: f32, oil_rate: f32, name: Option<String>) -> Result<u64, Full> {
        if self.refuses_full && self.live().len() >= LIVE { return Err(Full); }
        self.next_id += 1;
        let id = self.next_id;
        let mut h = Heap { id, name, parts, given_sum, medium, solvent, oil_rate, thinner: 0.0, dirt: Vec::new(), changed: false, added: false, scraped: false };
        if self.dirty > 0.0 && self.residue_amount > 0.0 {
            let v = SEEP * self.dirty * self.residue_amount;
            h.dirt = self.residue.iter().map(|&(i, f)| (i, f * v)).collect();
            h.changed = true;
        }
        self.heaps.push(h);
        self.scrape_old();
        Ok(id)
    }

    fn scrape_old(&mut self) {
        let mut extra = self.heaps.iter().filter(|h| !h.scraped).count().saturating_sub(LIVE);
        for h in &mut self.heaps {
            if extra == 0 { break; }
            if !h.scraped { h.scraped = true; extra -= 1; }
        }
    }

    pub fn heap(&self, id: u64) -> Option<&Heap> { self.heaps.iter().find(|h| h.id == id) }
    pub fn heap_mut(&mut self, id: u64) -> Option<&mut Heap> { self.heaps.iter_mut().find(|h| h.id == id) }

    pub(crate) fn reknife(&mut self, id: u64) -> Result<(), Full> {
        if let Some(pos) = self.heaps.iter().position(|h| h.id == id && h.scraped) {
            if self.refuses_full && self.live().len() >= LIVE { return Err(Full); }
            let mut h = self.heaps.remove(pos);
            h.scraped = false;
            h.dirt.clear();
            h.changed = h.added;
            self.heaps.push(h);
            self.scrape_old();
        }
        Ok(())
    }

    pub fn scrape(&mut self, id: u64) { if let Some(h) = self.heap_mut(id) { h.scraped = true; } }

    pub fn visit(&mut self, id: u64, carry: f32) -> Result<(), Full> {
        let last = self.last.as_ref().map(|p| p.0.clone());
        self.visit_parts(id, carry, last.as_deref().unwrap_or(&[]), false)
    }
    pub fn visit_with(&mut self, id: u64, carry: f32, parts: &[(usize, f32)]) -> Result<(), Full> { self.visit_parts(id, carry, parts, false) }
    pub fn visit_with9(&mut self, id: u64, carry: f32, parts: &[(usize, f32)]) -> Result<(), Full> { self.visit_parts(id, carry, parts, true) }

    fn visit_parts(&mut self, id: u64, carry: f32, parts: &[(usize, f32)], extensive: bool) -> Result<(), Full> {
        self.reknife(id)?;
        if self.dirty <= 0.0 { return Ok(()); }
        let dirty = self.dirty;
        let Some(h) = self.heap_mut(id) else { return Ok(()) };
        let conc = if extensive { parts.iter().map(|p| p.1).sum() } else { 1.0 };
        if !parts.is_empty() && conc > 0.0 {
            let own = h.fractions();
            let differs: f32 = parts.iter().map(|&(i, f)| (f / conc - own.iter().find(|p| p.0 == i).map_or(0.0, |p| p.1)).max(0.0)).sum();
            if differs > 0.01 {
                let room = (DIRT_CAP * h.volume() - h.dirt_volume()).max(0.0);
                let v = (VISIT * dirty * carry.clamp(0.0, 1.0) * h.volume()).min(room / conc);
                if v > 0.0 {
                    for &(i, f) in parts { add_part(&mut h.dirt, i, f * v); }
                    h.changed = true;
                }
            }
        }
        let (fr, medium) = (h.fractions(), h.medium);
        self.residue = if self.residue_amount <= 0.0 { fr.clone() } else { blend(&self.residue, &fr, RESIDUE_FOLLOW) };
        self.residue_amount = (self.residue_amount + RESIDUE_FOLLOW).min(1.0);
        self.last = Some((fr, medium));
        Ok(())
    }

    pub fn add(&mut self, id: u64, add: &[(usize, f32)], medium: f32, tubes: &Palette) -> Result<(), String> {
        if self.heap(id).is_none() { return Err("p:add: that pile is no longer on the palette".into()); }
        self.reknife(id).map_err(|Full| self.full(tubes, "p:add: that pile was scraped off, and knifing it again needs room"))?;
        let h = self.heap_mut(id).ok_or("p:add: that pile is no longer on the palette")?;
        let conserved = tubes.engine >= paint::PIGMENT_MIXER;
        let k = 1.0 / h.given_sum.max(1e-9);
        let (before, before_m) = (h.volume(), tubes.pile(h.fractions()).effective_medium(h.medium));
        let more: f32 = add.iter().map(|&(_, v)| if conserved { v / h.given_sum } else { v * k }).sum();
        if !(more.is_finite() && (before + more).is_finite()) { return Err("p:add: more paint than the heap can count".into()); }
        if conserved {
            let c = (1.0 - before_m).clamp(0.0, 1.5).max(1e-3);
            for p in h.parts.iter_mut().chain(&mut h.dirt) { p.1 *= c; }
        }
        let mut added = 0.0;
        for &(i, v) in add {
            let v = if conserved { v / h.given_sum } else { v * k };
            added += v;
            add_part(&mut h.parts, i, v * if conserved { (1.0 - medium).clamp(0.0, 1.5).max(1e-3) } else { 1.0 });
        }
        if conserved {
            let scale = (before + added) / h.volume();
            for p in h.parts.iter_mut().chain(&mut h.dirt) { p.1 *= scale; }
        }
        let total = (before + added).max(1e-9);
        let retained = before / total;
        h.medium = tubes.pile(h.fractions()).effective_medium((before_m * before + medium * added) / total);
        h.solvent *= retained;
        h.thinner *= retained;
        h.oil_rate = h.oil_rate * retained + (1.0 - retained);
        h.changed = true;
        h.added = true;
        h.scraped = false;
        Ok(())
    }

    pub fn clean(&mut self) {
        self.residue.clear();
        self.residue_amount = 0.0;
        self.last = None;
        for h in &mut self.heaps {
            if !h.dirt.is_empty() {
                for p in &mut h.dirt { p.1 *= 0.3; }
                h.changed = true;
            }
        }
    }

    pub fn live(&self) -> Vec<&Heap> { self.heaps.iter().filter(|h| !h.scraped).collect() }

    pub fn describe(&self, tubes: &Palette) -> String {
        let mut s = format!(
            "palette: {} heap(s) (of {LIVE}); dirty {}{}\n",
            self.live().len(), self.dirty,
            self.set_out.as_ref().map_or_else(String::new, |v| format!("; set out: {}", v.iter().map(|&i| tubes.tubes[i].name).collect::<Vec<_>>().join(", ")))
        );
        for (n, h) in self.live().iter().enumerate() {
            let med = if h.medium > 0.0 { format!(" (medium {:.2})", h.medium) } else if h.medium < 0.0 { format!(" (blotted {:.2})", -h.medium) } else { String::new() };
            let dirt = if h.dirt_share() > 0.005 { format!("  [{:.0}% dirt]", 100.0 * h.dirt_share()) } else { String::new() };
            s += &format!("  {}. {}{med}: {}{dirt}\n", n + 1, label(h), recipe(h, tubes));
        }
        s
    }

    pub fn summary(&self) -> Option<String> {
        let live = self.live();
        if live.is_empty() { return None; }
        let names: Vec<String> = live.iter().map(|h| format!("{:?}", label(h))).collect();
        let full = if live.len() >= LIVE { " (full)" } else { "" };
        Some(format!("palette: {}/{LIVE}{full} ({})", live.len(), names.join(", ")))
    }

    pub fn full(&self, tubes: &Palette, what: &str) -> String {
        let heaps: Vec<String> = self.live().iter().map(|h| format!("{:?} ({})", label(h), recipe(h, tubes))).collect();
        let oldest = format!("{:?}", self.live().first().map_or("pile 1".to_string(), |h| label(h)));
        format!("{what}: the palette is full. It holds {LIVE} piles and takes no more until one is scraped off. On it now, oldest first: {}. palette{{scrape={{p1, {oldest}}}}} scrapes off the pile p1 and the one listed as {oldest}.", heaps.join("; "))
    }
}

pub fn label(h: &Heap) -> String { h.name.clone().unwrap_or_else(|| format!("pile {}", h.id)) }

fn recipe(h: &Heap, tubes: &Palette) -> String {
    h.fractions().iter().filter(|p| p.1 >= 0.005).map(|&(i, f)| format!("{} {:.2}", tubes.tubes[i].name, f)).collect::<Vec<_>>().join(" + ")
}
