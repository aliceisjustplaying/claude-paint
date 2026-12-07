//! Broadleaved trees in Lua (`tree_in{}`, `tree_group{}`) over `legacy::broadleaf`.

#![allow(dead_code)]

use super::broadleaf::{Clump, Group, GroupSpec, Limb, Season, Species, Touch, Tree, WoodStroke};
use super::geom::{P, line_of, pt, pts_table, range_of, sun_vec};
use crate::api::{S, check_keys, err, frame, mask_of, num, seed_of, wrap};
use mlua::{AnyUserData, Lua, MetaMethod, ObjectLike, Result, Table, UserData, UserDataFields, UserDataMethods, Value};
use paint::Mask;
use std::rc::Rc;

#[derive(Clone)]
pub struct TreeU { t: Rc<Tree>, season: String, haze: f32, scale: f32, detail: f32, st: S }

fn detail_for(season: &Season) -> f32 { 0.35 + 0.65 * season.leaf.clamp(0.0, 1.0) }

const SPECIES: &str = "oak, beech, lime (or linden), birch";
const SPECIES_KEYS: &[&str] = &["step", "density", "influence", "kill", "up", "out", "crook", "kink", "inertia", "shell", "voids", "void_size", "depth", "girth", "twig_w", "twigs", "twig_len", "twig_spread", "twig_droop", "twig_zig", "twig_along", "clump", "squash", "hang", "fill", "ragged", "leafiness", "leafy_w", "touch", "touch_w", "hook", "droop", "flat", "touches", "marcescent", "scaffold", "smooth", "pipe", "leader", "angular"];
const TREE_KEYS: &[&str] = &["crown", "trunk", "species", "season", "sun", "seed", "leaf", "turn", "detail"];
const PAINT_KEYS: &[&str] = &["color", "load", "every", "pressure", "ramps", "shake", "clip", "lit", "depth", "turn", "dead", "fit", "share"];
const WOOD_KEYS: &[&str] = &["color", "load", "every", "min", "max", "twigs", "pressure", "ramps", "shake", "clip", "detail"];
const GROUP_KEYS: &[&str] = &["crowns", "trunks", "species", "season", "foot", "count", "horizon", "recede", "air", "spread", "narrow", "sun", "seed", "leaf", "turn", "detail"];

fn species_of(o: &Table, name: &str) -> Result<Species> {
    let mut s = Species::named(name).ok_or_else(|| mlua::Error::runtime(format!("species {name:?}: one of {SPECIES}")))?;
    macro_rules! over { ($($f:ident),*) => {$( if let Some(v) = num(o, stringify!($f))? { s.$f = v; } )*}; }
    over!(step, density, influence, kill, up, out, crook, kink, inertia, shell, voids, void_size, depth, twig_w, twigs, twig_len, twig_spread, twig_droop, twig_zig, twig_along, clump, squash, hang, fill, ragged, leafiness, leafy_w, touch, touch_w, hook, droop, flat, touches, marcescent, pipe, leader, angular);
    if let Some(v) = num(o, "girth")? { s.trunk = v; }
    if let Some(v) = o.get::<Option<u32>>("smooth")? { s.smooth = v.min(8); }
    if let Some(v) = o.get::<Option<Vec<u32>>>("scaffold")? { s.scaffold = (v.first().copied().unwrap_or(3), v.get(1).copied().unwrap_or(6)); }
    s.step = s.step.clamp(0.005, 0.2);
    Ok(s)
}

fn season_of(o: &Table) -> Result<(String, Season)> {
    let name = o.get::<Option<String>>("season")?.unwrap_or_else(|| "summer".into());
    let mut s = Season::named(&name).ok_or_else(|| mlua::Error::runtime(format!("season {name:?}: one of spring, summer, autumn, late_autumn, winter")))?;
    if let Some(v) = num(o, "leaf")? { s.leaf = v.clamp(0.0, 1.0); }
    if let Some(v) = num(o, "turn")? { s.turn = v.clamp(0.0, 1.0); }
    Ok((name, s))
}

fn trunk_of(v: Value) -> Result<Option<Vec<P>>> {
    match v {
        Value::Nil => Ok(None),
        v => {
            let p = line_of(&v, "trunk")?;
            if p.is_empty() { return err("trunk: want the foot first, then up to where it forks: {{x, y}, ...}"); }
            Ok(Some(p))
        }
    }
}

fn tree_in(st: &S, o: Table) -> Result<TreeU> {
    let keys: Vec<&str> = TREE_KEYS.iter().chain(SPECIES_KEYS).copied().collect();
    check_keys(&o, &keys, "tree_in")?;
    let sp = species_of(&o, &o.get::<Option<String>>("species")?.unwrap_or_else(|| "oak".into()))?;
    let (sname, season) = season_of(&o)?;
    let crown = line_of(&o.get::<Value>("crown")?, "tree_in crown")?;
    if crown.len() < 3 { return err("tree_in crown: needs at least three points (a closed shape round the crown)"); }
    let t = Tree::grow(&crown, trunk_of(o.get::<Value>("trunk")?)?.as_deref(), &sp, &season, sun_vec(&o)?, seed_of(st, &o)?);
    let detail = num(&o, "detail")?.unwrap_or(detail_for(&season)).clamp(0.0, 1.0);
    Ok(TreeU { t: Rc::new(t), season: sname, haze: 0.0, scale: 1.0, detail, st: st.clone() })
}

struct Pick { depth: (f32, f32), lit: (f32, f32), turn: (f32, f32), dead: Option<bool> }
impl Pick {
    fn of(o: Option<&Table>) -> Result<Pick> {
        let Some(o) = o else { return Ok(Pick { depth: (-2.0, 2.0), lit: (0.0, 1.0), turn: (0.0, 1.0), dead: None }) };
        Ok(Pick { depth: range_of(o, "depth", (-2.0, 2.0))?, lit: range_of(o, "lit", (0.0, 1.0))?, turn: range_of(o, "turn", (0.0, 1.0))?, dead: o.get("dead")? })
    }
    fn ok(&self, depth: f32, lit: f32, turn: f32, dead: bool) -> bool {
        let ho = |v: f32, r: (f32, f32)| v >= r.0 && (v < r.1 || r.1 >= 1.0);
        depth >= self.depth.0 && depth <= self.depth.1 && ho(lit, self.lit) && ho(turn, self.turn) && self.dead.is_none_or(|d| d == dead)
    }
    fn clump(&self, c: &Clump) -> bool { self.ok(c.depth, c.lit, c.turn, c.dead) }
    fn touch(&self, t: &Tree, s: &Touch) -> bool { self.ok(t.clumps[s.clump].depth, s.lit, s.turn, s.dead) }
}

fn touch_table(lua: &Lua, t: &Tree, s: &Touch) -> Result<Table> {
    let o = lua.create_table()?;
    o.set("pts", pts_table(lua, &s.pts)?)?; o.set("w", s.w)?; o.set("lit", s.lit)?; o.set("z", s.z)?;
    o.set("depth", t.clumps[s.clump].depth)?; o.set("turn", s.turn)?; o.set("dead", s.dead)?; o.set("clump", s.clump + 1)?;
    Ok(o)
}

fn limb_table(lua: &Lua, i: usize, l: &Limb) -> Result<Table> {
    let t = lua.create_table()?;
    t.set("i", i + 1)?; t.set("pts", pts_table(lua, &l.pts)?)?;
    t.set("w", lua.create_sequence_from(l.w.iter().copied())?)?;
    t.set("z", lua.create_sequence_from(l.z.iter().copied())?)?;
    t.set("order", l.order)?; t.set("parent", l.parent.map(|p| p + 1))?; t.set("twig", l.twig)?;
    Ok(t)
}

fn lay(lua: &Lua, trees: &[Rc<Tree>], b: &AnyUserData, opts: Option<Table>) -> Result<usize> {
    let opts = opts.unwrap_or(lua.create_table()?);
    check_keys(&opts, PAINT_KEYS, "tree:paint")?;
    let (pick, color) = (Pick::of(Some(&opts))?, opts.get::<Value>("color")?);
    if color.is_nil() { return err("tree:paint: needs color= (a color, or function(touch) returning one)"); }
    let (load, every) = (num(&opts, "load")?.unwrap_or(0.8), opts.get::<Option<usize>>("every")?.unwrap_or(10).max(1));
    let (press, ramps) = (range_of(&opts, "pressure", (0.75, 0.05))?, range_of(&opts, "ramps", (0.1, 0.55))?);
    let (shake, share, fit, clip) = (num(&opts, "shake")?.unwrap_or(0.4), num(&opts, "share")?.unwrap_or(1.0).clamp(0.0, 1.0), opts.get::<Option<bool>>("fit")?.unwrap_or(true), opts.get::<Value>("clip")?);
    if !clip.is_nil() { mask_of(&clip)?; }
    let (bw, mut n, mut seen) = (b.get::<f32>("width")?, 0, 0usize);
    for t in trees {
        for s in t.touches.iter().filter(|s| pick.touch(t, s)) {
            seen += 1;
            if share < 1.0 && paint::rng::hash2(seen as i64, 7, t.seed) > share { continue; }
            if n % every == 0 {
                let c = match &color { Value::Function(g) => g.call::<Value>(touch_table(lua, t, s)?)?, c => c.clone() };
                b.call_method::<()>("reload", (c, load))?;
            }
            let so = lua.create_table()?;
            let p0 = if fit { (b.call_method::<f32>("pressure_for", s.w.min(bw))? * press.0 / 0.75).clamp(0.05, 1.0) } else { press.0 };
            so.set("pressure", lua.create_sequence_from([p0, press.1])?)?;
            so.set("ramps", lua.create_sequence_from([ramps.0, ramps.1])?)?;
            so.set("shake", shake)?;
            if !clip.is_nil() { so.set("clip", clip.clone())?; }
            b.call_method::<()>("stroke", (pts_table(lua, &s.pts)?, so))?;
            n += 1;
        }
    }
    Ok(n)
}

fn plan_stroke(s: &WoodStroke, twigs: bool, bw: f32, end: Option<f32>, ramps: Option<(f32, f32)>, press: &dyn Fn(f32) -> Result<f32>) -> Result<Option<(usize, Vec<f32>, (f32, f32))>> {
    let m = if twigs { s.pts.len() } else { s.own };
    if m < 2 { return Ok(None); }
    let (pts, w) = (&s.pts[..m], &s.w[..m]);
    let arc = paint::path::arclen(pts);
    let total = arc[m - 1].max(1e-6);
    let nk = ((total / (0.75 * bw).max(0.5)).ceil() as usize + 1).clamp(2, 24);
    let (mut knots, mut j) = (Vec::with_capacity(nk), 0);
    for q in 0..nk {
        let d = total * q as f32 / (nk - 1) as f32;
        while j + 2 < m && arc[j + 1] < d { j += 1; }
        let f = ((d - arc[j]) / (arc[j + 1] - arc[j]).max(1e-6)).clamp(0.0, 1.0);
        knots.push(press(w[j] + (w[j + 1] - w[j]) * f)?.clamp(0.05, 1.0));
    }
    if s.tip && let Some(e) = end { *knots.last_mut().unwrap() = e.clamp(0.02, 1.0); }
    let (ra, rr) = ramps.unwrap_or((0.0, if s.tip { 0.12 } else { 0.0 }));
    Ok(Some((m, knots, (ra, if s.tip { rr } else { 0.0 }))))
}

fn lay_wood(lua: &Lua, t: &Tree, b: &AnyUserData, opts: Option<Table>, detail: f32) -> Result<usize> {
    let opts = opts.unwrap_or(lua.create_table()?);
    check_keys(&opts, WOOD_KEYS, "tree:paint_wood")?;
    let color = opts.get::<Value>("color")?;
    if color.is_nil() { return err("tree:paint_wood: needs color= (a color, or function(limb) returning one)"); }
    let (load, every) = (num(&opts, "load")?.unwrap_or(0.85), opts.get::<Option<usize>>("every")?.unwrap_or(5).max(1));
    let (lo, hi) = (num(&opts, "min")?.unwrap_or(0.0), num(&opts, "max")?.unwrap_or(f32::MAX));
    let (twigs, detail) = (opts.get::<Option<bool>>("twigs")?.unwrap_or(true), num(&opts, "detail")?.unwrap_or(detail).clamp(0.0, 1.0));
    let ramps = if opts.get::<Value>("ramps")?.is_nil() { None } else { Some(range_of(&opts, "ramps", (0.0, 0.12))?) };
    let (shake, end, clip) = (num(&opts, "shake")?.unwrap_or(0.3), num(&opts, "pressure")?, opts.get::<Value>("clip")?);
    let bw: f32 = b.call_method("mark_width", 1.0f32)?;
    let press = |w: f32| -> Result<f32> { b.call_method::<f32>("pressure_for", w.min(bw)) };
    let mut n = 0;
    for s in t.wood_strokes(lo, hi, detail) {
        let l = &t.limbs[s.limb];
        if !twigs && l.twig { continue; }
        let Some((m, pressure, (ra, rr))) = plan_stroke(&s, twigs, bw, end, ramps, &press)? else { continue };
        if n % every == 0 || b.call_method::<f32>("fullness", ())? < 0.3 {
            let c = match &color { Value::Function(g) => g.call::<Value>(limb_table(lua, s.limb, l)?)?, c => c.clone() };
            b.call_method::<()>("reload", (c, load))?;
        }
        let so = lua.create_table()?;
        so.set("pressure", lua.create_sequence_from([1.0f32, 1.0])?)?;
        so.set("swell", lua.create_sequence_from(pressure)?)?;
        so.set("ramps", lua.create_sequence_from([ra, rr])?)?;
        so.set("shake", shake)?;
        if !clip.is_nil() { so.set("clip", clip.clone())?; }
        b.call_method::<()>("stroke", (pts_table(lua, &s.pts[..m])?, so))?;
        n += 1;
    }
    Ok(n)
}

impl UserData for TreeU {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("species", |_, o| Ok(o.t.species.clone()));
        f.add_field_method_get("season", |_, o| Ok(o.season.clone()));
        f.add_field_method_get("foot", |lua, o| pt(lua, o.t.foot));
        f.add_field_method_get("fork", |lua, o| pt(lua, o.t.fork));
        f.add_field_method_get("height", |_, o| Ok(o.t.height));
        f.add_field_method_get("step", |_, o| Ok(o.t.step));
        f.add_field_method_get("grain", |_, o| Ok(o.t.grain));
        f.add_field_method_get("touch_w", |_, o| Ok(o.t.touch_w));
        f.add_field_method_get("haze", |_, o| Ok(o.haze));
        f.add_field_method_get("scale", |_, o| Ok(o.scale));
        f.add_field_method_get("detail", |_, o| Ok(o.detail));
        f.add_field_method_get("crown", |lua, o| pts_table(lua, &o.t.crown));
        f.add_field_method_get("bounds", |lua, o| { let b = o.t.bounds(); lua.create_sequence_from([b.0, b.1, b.2, b.3]) });
        f.add_field_method_get("limbs", |lua, o| {
            let out = lua.create_table()?;
            for (i, l) in o.t.limbs.iter().enumerate() { out.raw_set(i + 1, limb_table(lua, i, l)?)?; }
            Ok(out)
        });
        f.add_field_method_get("clumps", |lua, o| {
            let out = lua.create_table()?;
            for (i, c) in o.t.clumps.iter().enumerate() {
                let t = lua.create_table()?;
                t.set("x", c.at.0)?; t.set("y", c.at.1)?; t.set("z", c.z)?; t.set("depth", c.depth)?;
                t.set("r", c.r)?; t.set("squash", c.squash)?; t.set("tilt", c.tilt)?; t.set("fill", c.fill)?;
                t.set("lit", c.lit)?; t.set("shade", c.shade)?; t.set("turn", c.turn)?; t.set("dead", c.dead)?; t.set("limb", c.limb + 1)?;
                out.raw_set(i + 1, t)?;
            }
            Ok(out)
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("leaves", |_, o, opts: Option<Table>| {
            if let Some(t) = &opts { check_keys(t, &["depth", "lit", "turn", "dead"], "tree:leaves")?; }
            let p = Pick::of(opts.as_ref())?;
            Ok(wrap(o.t.leaves_where(frame(&o.st)?, |c| p.clump(c))))
        });
        m.add_method("light", |_, o, ()| Ok(wrap(o.t.light(frame(&o.st)?))));
        m.add_method("lit", |_, o, from: Option<f32>| { let from = from.unwrap_or(0.55); Ok(wrap(o.t.light(frame(&o.st)?).map(move |v| paint::smoothstep(from - 0.04, from + 0.04, v)))) });
        m.add_method("shade", |_, o, from: Option<f32>| {
            let (f, from) = (frame(&o.st)?, from.unwrap_or(0.55));
            Ok(wrap(o.t.leaves(f).subtract(&o.t.light(f).map(move |v| paint::smoothstep(from - 0.04, from + 0.04, v)))))
        });
        m.add_method("gaps", |_, o, reach: Option<f32>| {
            let (f, r) = (frame(&o.st)?, reach.unwrap_or(o.t.grain * 1.6));
            let m = o.t.mask(f);
            Ok(wrap(m.dilate(r).erode(r).subtract(&m).mul(&o.t.crown_mask(f).dilate(r * 0.5))))
        });
        m.add_method("wood", |_, o, (lo, hi): (Option<f32>, Option<f32>)| Ok(wrap(o.t.wood(frame(&o.st)?, lo.unwrap_or(0.0), hi.unwrap_or(f32::MAX)))));
        m.add_method("trunk", |_, o, ()| Ok(wrap(o.t.trunk(frame(&o.st)?))));
        m.add_method("mask", |_, o, ()| Ok(wrap(o.t.mask(frame(&o.st)?))));
        m.add_method("crown_mask", |_, o, ()| Ok(wrap(o.t.crown_mask(frame(&o.st)?))));
        m.add_method("touches", |lua, o, opts: Option<Table>| {
            if let Some(t) = &opts { check_keys(t, &["depth", "lit", "turn", "dead"], "tree:touches")?; }
            let (p, out) = (Pick::of(opts.as_ref())?, lua.create_table()?);
            for (i, s) in o.t.touches.iter().filter(|s| p.touch(&o.t, s)).enumerate() { out.raw_set(i + 1, touch_table(lua, &o.t, s)?)?; }
            Ok(out)
        });
        m.add_method("paint", |lua, o, (b, opts): (AnyUserData, Option<Table>)| lay(lua, std::slice::from_ref(&o.t), &b, opts));
        m.add_method("paint_wood", |lua, o, (b, opts): (AnyUserData, Option<Table>)| lay_wood(lua, &o.t, &b, opts, o.detail));
        m.add_method("wood_strokes", |lua, o, opts: Option<Table>| {
            let (lo, hi, detail) = match &opts {
                Some(t) => { check_keys(t, &["min", "max", "detail"], "tree:wood_strokes")?; (num(t, "min")?.unwrap_or(0.0), num(t, "max")?.unwrap_or(f32::MAX), num(t, "detail")?.unwrap_or(o.detail).clamp(0.0, 1.0)) }
                None => (0.0, f32::MAX, o.detail),
            };
            let out = lua.create_table()?;
            for (i, s) in o.t.wood_strokes(lo, hi, detail).iter().enumerate() {
                let t = lua.create_table()?;
                t.set("pts", pts_table(lua, &s.pts)?)?; t.set("w", lua.create_sequence_from(s.w.iter().copied())?)?;
                t.set("tip", s.tip)?; t.set("fine", s.fine)?; t.set("limb", s.limb + 1)?;
                out.raw_set(i + 1, t)?;
            }
            Ok(out)
        });
        m.add_method("twig_mass", |_, o, detail: Option<f32>| Ok(wrap(o.t.twig_mass(frame(&o.st)?, detail.unwrap_or(o.detail).clamp(0.0, 1.0)))));
        m.add_meta_method(MetaMethod::ToString, |_, o, ()| {
            let t = &o.t;
            Ok(format!("tree_in({}, {}, crown {:.0} tall, {} limbs ({} twigs), {} clumps, {} touches, trunk {:.1} wide, step {:.1}, touch {:.2})",
                t.species, o.season, t.height, t.limbs.len(), t.limbs.iter().filter(|l| l.twig).count(), t.clumps.len(), t.touches.len(), t.limbs.first().map_or(0.0, |l| l.w[0]), t.step, t.touch_w))
        });
    }
}

pub struct GroupU { g: Rc<Group>, trees: Vec<Rc<Tree>>, season: String, detail: f32, st: S }

fn tree_group(lua: &Lua, st: &S, o: Table) -> Result<GroupU> {
    check_keys(&o, GROUP_KEYS, "tree_group")?;
    let Some(ct) = o.get::<Option<Table>>("crowns")? else { return err("tree_group: needs crowns={outline{...}, ...} (a few drawn crowns)"); };
    let mut crowns = vec![];
    for v in ct.sequence_values::<Value>() {
        let c = line_of(&v?, "tree_group crown")?;
        if c.len() < 3 { return err("tree_group crown: needs at least three points"); }
        crowns.push(c);
    }
    if crowns.is_empty() { return err("tree_group: crowns is empty"); }
    let mut trunks = vec![];
    if let Some(tt) = o.get::<Option<Table>>("trunks")? { for v in tt.sequence_values::<Value>() { trunks.push(trunk_of(v?)?); } }
    let empty = lua.create_table()?;
    let species: Vec<Species> = match o.get::<Value>("species")? {
        Value::Nil => vec![Species::oak()],
        Value::String(s) => vec![species_of(&empty, &s.to_str()?)?],
        Value::Table(t) => t.sequence_values::<String>().map(|s| species_of(&empty, &s?)).collect::<Result<_>>()?,
        v => return err(format!("tree_group species: a name or a list of names, got {}", v.type_name())),
    };
    if species.is_empty() { return err(format!("tree_group species: one or more of {SPECIES}")); }
    let (sname, season) = season_of(&o)?;
    let mut spec = GroupSpec { sun: sun_vec(&o)?, ..GroupSpec::default() };
    if let Some(c) = o.get::<Option<usize>>("count")? { spec.extra = c.min(60); }
    spec.horizon = num(&o, "horizon")?;
    spec.recede = num(&o, "recede")?.unwrap_or(spec.recede).max(0.0);
    spec.air = num(&o, "air")?.unwrap_or(spec.air).max(0.0);
    spec.spread = num(&o, "spread")?.unwrap_or(spec.spread).max(0.0);
    spec.narrow = num(&o, "narrow")?.unwrap_or(spec.narrow).clamp(0.0, 1.0);
    let g = Group::grow(&crowns, &trunks, &species, &season, num(&o, "foot")?, &spec, seed_of(st, &o)?);
    let trees = g.trees.iter().cloned().map(Rc::new).collect();
    let detail = num(&o, "detail")?.unwrap_or(detail_for(&season)).clamp(0.0, 1.0);
    Ok(GroupU { g: Rc::new(g), trees, season: sname, detail, st: st.clone() })
}

impl GroupU {
    fn idx(&self, i: Option<usize>) -> Result<usize> {
        let n = self.trees.len();
        match i { Some(i) if i >= 1 && i <= n => Ok(i - 1), Some(i) => err(format!("group: tree {i} out of 1..{n} (1 is the farthest)")), None => err(format!("group: which tree? 1 (farthest) .. {n} (nearest)")) }
    }
    fn tree(&self, i: usize) -> TreeU { TreeU { t: self.trees[i].clone(), season: self.season.clone(), haze: self.g.haze[i], scale: self.g.scale[i], detail: self.detail, st: self.st.clone() } }
}

impl UserData for GroupU {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("count", |_, g| Ok(g.trees.len()));
        f.add_field_method_get("horizon", |_, g| Ok(g.g.horizon));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("trees", |lua, g, ()| { let t = lua.create_table()?; for i in 0..g.trees.len() { t.raw_set(i + 1, g.tree(i))?; } Ok(t) });
        m.add_method("tree", |_, g, i: Option<usize>| Ok(g.tree(g.idx(i)?)));
        m.add_method("haze", |_, g, i: Option<usize>| Ok(g.g.haze[g.idx(i)?]));
        m.add_method("scale", |_, g, i: Option<usize>| Ok(g.g.scale[g.idx(i)?]));
        m.add_method("shadow", |_, g, ()| Ok(wrap(g.g.shadow(frame(&g.st)?))));
        m.add_method("mask", |_, g, ()| { let f = frame(&g.st)?; Ok(wrap(g.trees.iter().fold(Mask::empty(f), |m, t| m.union(&t.mask(f))))) });
        m.add_meta_method(MetaMethod::ToString, |_, g, ()| {
            let parts: Vec<String> = g.trees.iter().zip(&g.g.haze).map(|(t, h)| format!("{} {:.0} tall haze {:.2}", t.species, t.height, h)).collect();
            Ok(format!("tree_group({} trees, far to near: {})", parts.len(), parts.join(" | ")))
        });
    }
}

pub fn install(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let s1 = st.clone();
    g.set("tree_in", lua.create_function(move |_, o: Table| tree_in(&s1, o))?)?;
    g.set("tree_group", lua.create_function(move |lua, o: Table| tree_group(lua, &st, o))?)
}
