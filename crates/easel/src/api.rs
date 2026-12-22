//! Painter's Lua API over the claude-paint engine (`Studio`, `Brush`, `KnifeU`, `PileU`, `M`, `Noise`, `work`, `stipple`, `canvas`, etc.).

use crate::time::{self, Verb};
use mlua::{FromLua, Function, Lua, MetaMethod, ObjectLike, Result, Table, UserData, UserDataMethods, Value, Variadic};
use paint::palette::Mixture;
use paint::{Apply, Canvas, Fbm, Frame, Gesture, Ground, Handling, Held, Linen, Mask, Order, Orient, Palette, Rgb, Rng, Shape, Stipple, Style, Tool, Touch};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};

#[path = "draw_pencil.rs"]
pub(crate) mod draw_pencil;
#[path = "draw_rag.rs"]
mod draw_rag;
#[path = "draw_soak.rs"]
mod draw_soak;

pub const FIELD_STEP: f32 = 2.0;
const TOOL_KINDS: &str = "round, flat, filbert, fan, rigger, badger, stippler";
const TOOL_KEYS: &[&str] = &["kind", "width", "length", "stiffness", "hair", "run", "lay", "pickup", "push", "splay", "ragged", "point", "bristles"];
const WORK_KEYS: &[&str] = &["hand", "pile", "tool", "length", "coverage", "angle", "angle_jitter", "load_at", "cut_in", "pressure", "orient", "dips", "blender", "scrub", "clip", "threshold", "ramps", "shake", "curve", "cross", "drift", "tail", "broken", "swell", "clump", "order", "mix_jitter", "seed", "ruler", "load", "hug", "fill", "visible", "behind", "at", "view", "edge", "streak", "second", "scale_at", "piles"];
const STIPPLE_KEYS: &[&str] = &["tool", "width", "pile", "pressure", "coverage", "dips", "drag", "twist", "cluster", "feather", "clip", "mix_jitter", "seed", "visible", "behind", "at", "view"];
const PART_KEYS: &[&str] = &["side", "share", "streak"];
const EDGE_KEYS: &[&str] = &["found", "soft", "lost", "period", "seed", "quality", "waver", "reach"];
const GESTURE_REACH: f32 = 20_000.0;
const MAX_WAIT_MIN: f64 = 10.0 * 365.25 * 24.0 * 60.0;
const GC_EVERY_BYTES: usize = mask_cache::HOT_BYTES;

const CANVAS_HELP: &str = "canvas{size=<mm>, aspect=<width / height>, linen=<threads per cm>, ground={{pile={{\"<tube>\", <parts>}, ...}, um=<µm>, apply=\"<knife|roller|brush>\"}, ...}, seed=<n>}\n  size: width in mm; aspect: width / height; linen: threads per cm (or {warp, weft});\n  ground: layers bottom first, each a pile of tubes, a thickness in µm and how it is put on (\"knife\", \"roller\" or \"brush\"; a knife takes texture=0..1)\n  or paper={grammage=, tone={{\"<tube>\", <parts>}, ...}, felt={cell=, depth=}|false, laid={per_cm=, chain=, deficit=}, ...} instead of linen: a sheet of paper (a ground is then optional)\n  or raw=\"cotton duck\" (or \"linen\") and no ground: the bare cloth (engine 3)";

pub struct Studio {
    pub(crate) drying_feedback: crate::pass_feedback::DryingFeedback,
    pub width: usize, pub paper: bool, pub live: bool,
    pub canvas: crate::session::LiveCanvas, pub recording_ground: u64,
    pub style: Option<Rc<Style>>, pub setup: Option<String>, pub canvas_src: Option<String>,
    pub seed: u64, pub chunk: u64, pub calls: u64, pub mark_effects: u64,
    pub clock: f64, pub clock0: f64, pub field_secs: f64, pub rng: Rng,
    pub brushes: Vec<Weak<RefCell<Held>>>, pub knives: Vec<Weak<RefCell<paint::Knife>>>, pub rags: Vec<Weak<RefCell<paint::rag::Rag>>>,
    pub out: String, pub view: Option<crate::world::ViewU>, pub hand: crate::time::Hand,
    pub tubes: Rc<Palette>, pub board: crate::board::Board,
}

fn live_tools<T>(v: &mut Vec<Weak<RefCell<T>>>) -> Vec<Rc<RefCell<T>>> {
    v.retain(|w| w.strong_count() > 0);
    v.iter().filter_map(Weak::upgrade).collect()
}

impl Studio {
    pub fn new(width: usize, tubes: Palette) -> Self {
        let board = crate::board::Board { refuses_full: tubes.full_palette_refuses, ..Default::default() };
        Studio { drying_feedback: Default::default(), width, paper: false, live: false, canvas: Default::default(), recording_ground: 0, style: None, setup: None, canvas_src: None, seed: 1, chunk: 0, calls: 0, mark_effects: 0, clock: 0.0, clock0: 0.0, field_secs: 0.0, rng: Rng::new(1), brushes: Vec::new(), knives: Vec::new(), rags: Vec::new(), out: String::new(), view: None, hand: Default::default(), board, tubes: Rc::new(tubes) }
    }
    pub fn begin(&mut self, n: u64) {
        (self.chunk, self.calls, self.mark_effects, self.field_secs) = (n, 0, 0, 0.0);
        self.rng = Rng::new(mixseed(self.seed, n, 0xC0FFEE));
        self.out.clear(); self.drying_feedback.begin();
    }
    pub(crate) fn auto_seed(&mut self) -> u64 { self.calls += 1; mixseed(self.seed, self.chunk, self.calls) }
    pub fn live_knives(&mut self) -> Vec<Rc<RefCell<paint::Knife>>> { live_tools(&mut self.knives) }
    pub fn live_brushes(&mut self) -> Vec<Rc<RefCell<Held>>> { live_tools(&mut self.brushes) }
    pub fn live_rags(&mut self) -> Vec<Rc<RefCell<paint::rag::Rag>>> { live_tools(&mut self.rags) }
}

pub fn mixseed(a: u64, b: u64, c: u64) -> u64 {
    let mut z = a.wrapping_mul(0x9E3779B97F4A7C15) ^ b.wrapping_mul(0xBF58476D1CE4E5B9) ^ c.wrapping_mul(0x94D049BB133111EB);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

pub(crate) type S = Rc<RefCell<Studio>>;
pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T> { Err(mlua::Error::runtime(msg.into())) }
pub(crate) fn no_canvas() -> mlua::Error { mlua::Error::runtime("no canvas yet: the first chunk is canvas{size=, aspect=, linen=, ground=}") }
pub(crate) fn style(st: &S) -> Result<Rc<Style>> { st.borrow().style.clone().ok_or_else(no_canvas) }
pub(crate) fn frame(st: &S) -> Result<Frame> { Ok(st.borrow().canvas.as_ref().ok_or_else(no_canvas)?.frame()) }
pub(crate) fn current_frame(lua: &Lua) -> Result<Frame> { let st = lua.app_data_ref::<S>().ok_or_else(|| mlua::Error::runtime("no studio"))?; frame(&st) }
fn tally_wipe(st: &S) -> Result<()> { if let Some(c) = st.borrow_mut().canvas.try_mut()? { c.tally_mut().wipe(); } Ok(()) }
fn mark<R: time::EffectValue>(st: &S, target: time::Target<'_>, f: impl FnOnce(&mut Canvas) -> R) -> Result<R> { time::tool_verb(st, Verb::Marks, target, |s| Ok(f(s.canvas.edit()?))) }
fn add_part(parts: &mut Vec<(usize, f32)>, i: usize, w: f32) {
    match parts.iter_mut().find(|p| p.0 == i) { Some(p) => p.1 += w, None => parts.push((i, w)) }
}

// ---------------------------------------------------------------- fields

#[derive(Clone)]
pub(crate) struct Grid<const N: usize> { x0: f32, y0: f32, step: f32, nx: usize, ny: usize, v: Vec<[f32; N]> }

impl<const N: usize> Grid<N> {
    pub(crate) fn get(&self, x: f32, y: f32) -> [f32; N] {
        let (fx, fy) = (((x - self.x0) / self.step).clamp(0.0, (self.nx - 1) as f32), ((y - self.y0) / self.step).clamp(0.0, (self.ny - 1) as f32));
        let (i, j) = ((fx as usize).min(self.nx.saturating_sub(2)), (fy as usize).min(self.ny.saturating_sub(2)));
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let at = |a: usize, b: usize| self.v[b.min(self.ny - 1) * self.nx + a.min(self.nx - 1)];
        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        std::array::from_fn(|k| (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty)
    }
}

pub(crate) fn support(m: Option<&Mask>, f: Frame, pad: f32) -> (f32, f32, f32, f32) { support_with_pixels(m, f, pad).0 }

pub(crate) fn support_with_pixels(m: Option<&Mask>, f: Frame, pad: f32) -> ((f32, f32, f32, f32), (usize, usize, usize, usize)) {
    let (w, h) = (f.width(), f.height());
    let Some(m) = m else { return ((0.0, 0.0, w, h), (0, 0, f.w, f.h)) };
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, &v) in m.data.iter().enumerate() {
        if v > 0.0 { let (x, y) = (i % f.w, i / f.w); (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y)); }
    }
    if x0 == usize::MAX { return ((0.0, 0.0, 0.0, 0.0), (0, 0, 0, 0)); }
    let s = f.scale;
    ((((x0 as f32) / s - pad).max(0.0), ((y0 as f32) / s - pad).max(0.0), ((x1 + 1) as f32 / s + pad).min(w), ((y1 + 1) as f32 / s + pad).min(h)), (x0, y0, x1 + 1, y1 + 1))
}

pub(crate) fn grid<const N: usize>(st: &S, b: (f32, f32, f32, f32), mut f: impl FnMut(f32, f32) -> Result<[f32; N]>) -> Result<Grid<N>> {
    let t0 = std::time::Instant::now();
    let (nx, ny) = ((((b.2 - b.0) / FIELD_STEP).ceil() as usize + 1).max(2), (((b.3 - b.1) / FIELD_STEP).ceil() as usize + 1).max(2));
    let mut v = Vec::with_capacity(nx * ny);
    let _cb = enter_callback();
    let mut n = 0usize;
    for j in 0..ny {
        let y = (b.1 + j as f32 * FIELD_STEP).min(b.3 - 0.01).max(b.1);
        for i in 0..nx {
            if n & 63 == 0 { check_deadline()?; }
            n += 1;
            v.push(f((b.0 + i as f32 * FIELD_STEP).min(b.2 - 0.01).max(b.0), y)?);
        }
    }
    st.borrow_mut().field_secs += t0.elapsed().as_secs_f64();
    Ok(Grid { x0: b.0, y0: b.1, step: FIELD_STEP, nx, ny, v })
}

pub(crate) fn sample<const N: usize>(st: &S, fun: &Function, b: (f32, f32, f32, f32), conv: impl Fn(Value) -> Result<[f32; N]>) -> Result<Grid<N>> { grid(st, b, |x, y| conv(fun.call((x, y))?)) }
pub(crate) type FieldBox<T> = Box<dyn Fn(f32, f32) -> T + Sync>;
pub(crate) fn scalar_field(st: &S, v: &Value, b: (f32, f32, f32, f32), what: &str) -> Result<FieldBox<f32>> {
    if let Value::UserData(u) = v && let Ok(n) = u.borrow::<Noise>() { let n = *n; return Ok(Box::new(move |x, y| n.get01(x, y))); }
    match v {
        Value::Function(f) => {
            let g = sample::<1>(st, f, b, |r| match r { Value::Number(n) => Ok([n as f32]), Value::Integer(n) => Ok([n as f32]), o => err(format!("{what} function returned {}, want a number", o.type_name())) })?;
            Ok(Box::new(move |x, y| g.get(x, y)[0]))
        }
        Value::Number(n) => { let n = *n as f32; Ok(Box::new(move |_, _| n)) }
        Value::Integer(n) => { let n = *n as f32; Ok(Box::new(move |_, _| n)) }
        o => err(format!("{what}: want a number or a function(x, y), got {}", o.type_name())),
    }
}
fn angle_field(st: &S, v: &Value, b: (f32, f32, f32, f32)) -> Result<FieldBox<f32>> {
    if let Value::UserData(u) = v && let Ok(fu) = u.borrow::<crate::form::FieldU>() { return Ok(fu.angle(0.0)); }
    if let Some(f) = crate::legacy::angle_field(v) { return Ok(f); }
    let Value::Function(f) = v else { return scalar_field(st, v, b, "angle") };
    let g = sample::<2>(st, f, b, |r| {
        let a = match r { Value::Number(n) => n as f32, Value::Integer(n) => n as f32, o => return err(format!("angle function returned {}, want radians", o.type_name())) };
        Ok([a.cos(), a.sin()])
    })?;
    Ok(Box::new(move |x, y| { let [c, s] = g.get(x, y); s.atan2(c) }))
}

// ---------------------------------------------------------------- table helpers

pub(crate) fn num(t: &Table, k: &str) -> Result<Option<f32>> {
    let v = t.get::<Value>(k)?;
    let kind = v.type_name();
    t.weak_lua().upgrade().unpack(v).map_err(|_| mlua::Error::runtime(format!("{k}: want a number, got {kind}")))
}
pub(crate) fn num_or(t: &Table, k: &str, d: f32) -> Result<f32> { Ok(num(t, k)?.unwrap_or(d)) }
pub(crate) fn check_range(v: f32, lo: f32, hi: f32, msg: &str) -> Result<f32> { if (lo..=hi).contains(&v) { Ok(v) } else { err(msg) } }
pub(crate) fn num_in(t: &Table, k: &str, d: f32, lo: f32, hi: f32, msg: &str) -> Result<f32> { check_range(num_or(t, k, d)?, lo, hi, msg) }
pub(crate) fn opt<T: FromLua>(o: Option<&Table>, k: &str) -> Result<Option<T>> { o.map(|t| t.get::<Option<T>>(k)).transpose().map(Option::flatten) }
pub(crate) fn opt_or<T: FromLua>(o: Option<&Table>, k: &str, d: T) -> Result<T> { Ok(opt(o, k)?.unwrap_or(d)) }
pub(crate) fn opt_num(o: Option<&Table>, k: &str) -> Result<Option<f32>> { o.map(|t| num(t, k)).transpose().map(Option::flatten) }
pub(crate) fn opt_num_or(o: Option<&Table>, k: &str, d: f32) -> Result<f32> { Ok(opt_num(o, k)?.unwrap_or(d)) }

pub(crate) fn pair(t: &Table, k: &str) -> Result<Option<(f32, f32)>> {
    match t.get::<Value>(k)? {
        Value::Nil => Ok(None), Value::Number(n) => Ok(Some((n as f32, n as f32))), Value::Integer(n) => Ok(Some((n as f32, n as f32))),
        Value::Table(p) => Ok(Some((p.get(1)?, p.get(2)?))),
        o => err(format!("{k}: want a number or {{a, b}}, got {}", o.type_name())),
    }
}

fn num_or_pair_opt(t: &Table, k: &str) -> Result<Option<(f32, Option<f32>)>> {
    Ok(match t.get::<Value>(k)? { Value::Nil => None, Value::Table(p) => Some((p.get(1)?, p.get(2)?)), v => Some((f32::from_lua_value(v)?, None)) })
}

pub(crate) fn points(v: &Value) -> Result<Vec<(f32, f32)>> {
    let Value::Table(t) = v else { return err(format!("points: want {{{{x, y}}, ...}} or {{x1, y1, x2, y2, ...}}, got {}", v.type_name())) };
    match t.get::<Value>(1)? {
        Value::Table(_) => t.sequence_values::<Value>().enumerate().map(|(i, p)| {
            let shape = || mlua::Error::runtime(format!("points: point {}: want {{x, y}}, two numbers", i + 1));
            let Value::Table(p) = p? else { return Err(shape()) };
            Ok((p.get(1).map_err(|_| shape())?, p.get(2).map_err(|_| shape())?))
        }).collect(),
        _ => {
            let v: Vec<f32> = t.sequence_values::<f32>().enumerate().map(|(i, x)| x.map_err(|_| mlua::Error::runtime(format!("points: entry {}: want a number", i + 1)))).collect::<Result<_>>()?;
            if !v.len().is_multiple_of(2) { return err("points: a flat list needs an even count (x1, y1, x2, y2, ...)"); }
            Ok(v.chunks(2).map(|c| (c[0], c[1])).collect())
        }
    }
}

pub(crate) fn opt_keys(o: Option<&Table>, allowed: &[&str], what: &str) -> Result<()> { if let Some(t) = o { check_keys(t, allowed, what)?; } Ok(()) }
pub(crate) fn check_keys(t: &Table, allowed: &[&str], what: &str) -> Result<()> {
    for kv in t.clone().pairs::<Value, Value>() {
        if let Value::String(s) = &kv?.0 {
            let s = s.to_str()?.to_string();
            if !allowed.contains(&s.as_str()) { return err(format!("{what}: unknown option {s:?} (options: {})", allowed.join(", "))); }
        }
    }
    Ok(())
}

pub(crate) trait FromLuaValue: Sized { fn from_lua_value(v: Value) -> Result<Self>; }
impl FromLuaValue for f32 {
    fn from_lua_value(v: Value) -> Result<f32> {
        match v { Value::Number(n) => Ok(n as f32), Value::Integer(n) => Ok(n as f32), o => err(format!("want a number, got {}", o.type_name())) }
    }
}

// ---------------------------------------------------------------- tools

fn tool_named(kind: &str, width: f32) -> Result<Tool> {
    if !(width > 0.0 && width.is_finite()) { return err(format!("brush width {width}: want > 0 (canvas units; the canvas is 1000 wide)")); }
    Ok(match kind {
        "round" | "sable" => Tool::round_sable(width), "flat" | "hog" => Tool::hog_flat(width),
        "filbert" => Tool::filbert(width), "fan" => Tool::fan(width),
        "rigger" | "liner" => Tool::rigger(width), "badger" | "blender" => Tool::badger(width),
        "stippler" => Tool::stippler(width),
        o => return err(format!("brush kind {o:?}: use one of {TOOL_KINDS}")),
    })
}

pub(crate) fn tool_of(st: &S, v: &Value) -> Result<Tool> {
    match v {
        Value::UserData(u) => Ok(u.borrow::<Brush>()?.held.borrow().tool.clone()),
        Value::String(s) => {
            let s = s.to_str()?;
            let mut it = s.split_whitespace();
            let kind = it.next().unwrap_or("");
            let w: f32 = it.next().and_then(|w| w.parse().ok()).ok_or_else(|| mlua::Error::runtime(format!("tool {s:?}: want \"kind width\", e.g. \"filbert 8\"")))?;
            tool_named(kind, w)
        }
        Value::Table(t) => {
            if st.borrow().tubes.calls_agree { check_keys(t, TOOL_KEYS, "brush")?; }
            let kind: String = t.get::<Option<String>>("kind")?.or(t.get::<Option<String>>(1)?).unwrap_or_else(|| "round".into());
            let w: f32 = num(t, "width")?.or(t.get::<Option<f32>>(2)?).ok_or_else(|| mlua::Error::runtime("tool: needs a width"))?;
            let mut tool = tool_named(&kind, w)?;
            macro_rules! over { ($($f:ident),*) => { $( if let Some(v) = num(t, stringify!($f))? { tool.$f = v; } )* }; }
            over!(length, stiffness, hair, run, lay, pickup, push, splay, ragged, point);
            if let Some(b) = t.get::<Option<usize>>("bristles")? { tool.bristles = b; }
            tool.validate().map_err(mlua::Error::runtime)?;
            Ok(tool)
        }
        o => err(format!("tool: want a brush, \"kind width\" or {{kind=, width=}}, got {}", o.type_name())),
    }
}

fn orient_of(v: Value) -> Result<Option<Orient>> {
    Ok(match v {
        Value::Nil => None,
        Value::String(s) => match &*s.to_str()? {
            "across" => Some(Orient::Across), "along" => Some(Orient::Along),
            o => return err(format!("orient {o:?}: \"across\", \"along\" or an angle")),
        },
        Value::Number(n) => Some(Orient::Fixed(n as f32)),
        Value::Integer(n) => Some(Orient::Fixed(n as f32)),
        o => return err(format!("orient: got {}", o.type_name())),
    })
}

fn check_load(amount: Option<f32>, def: f32, finite: bool, unit: bool, what: &str) -> Result<f32> {
    let a = match amount {
        None => def,
        Some(a) if !finite || a.is_finite() => a,
        Some(a) => return err(format!("{what}: the amount is a share of a full load (0..1), not {a}")),
    };
    if unit && !(0.0..=1.0).contains(&a) { err(format!("{what}: amount is a share of a full load (0..1)")) } else { Ok(a) }
}

fn part_of(t: &Table, what: &str) -> Result<paint::Part> {
    let (side, streak) = (num_or(t, "side", 0.0)?, num_or(t, "streak", 0.0)?);
    let share = num_or(t, "share", if side != 0.0 { 0.5 } else { 1.0 })?;
    if !(-1.0..=1.0).contains(&side) || !(0.0..=1.0).contains(&share) || !(0.0..=1.0).contains(&streak) {
        return err(format!("{what}: side is -1..1 (which edge of the brush goes in), share 0..1 (how much of its width), streak 0..1 (how unevenly)"));
    }
    Ok(paint::Part { side, share, streak, seed: 0 })
}

#[derive(Clone)]
pub struct Brush { held: Rc<RefCell<Held>>, st: S }
pub struct KnifeU { pub(crate) k: Rc<RefCell<paint::Knife>>, st: S }

impl UserData for KnifeU {
    fn add_fields<F: mlua::UserDataFields<Self>>(f: &mut F) { f.add_field_method_get("width", |_, k| Ok(k.k.borrow().width)); }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("load", |_, k, (p, amount): (Value, Option<f32>)| {
            let amount = check_load(amount, 0.6, true, true, "k:load")?;
            let (carry, carried) = { let kb = k.k.borrow(); (0.5 * kb.fullness().min(1.0), kb.carried_parts().to_vec()) };
            let (paint, color) = brushload(&k.st, &p, &Value::Nil, "load", carry, &carried)?;
            k.k.borrow_mut().load(paint, amount);
            time::trip(&k.st, color)?;
            Ok(())
        });
        m.add_method("wipe", |_, k, ()| { k.k.borrow_mut().wipe(); tally_wipe(&k.st) });
        m.add_method("fullness", |_, k, ()| Ok(k.k.borrow().fullness()));
        for (name, lay) in [("lay", true), ("scrape", false)] {
            m.add_method(name, move |_, k, (pts, o): (Value, Option<Table>)| {
                let pts = points(&pts)?;
                if pts.is_empty() { return err(format!("k:{name}: needs points")); }
                let (mut pressure, mut angle, mut lift, mut edge, paper) = (if lay { (0.5, 0.5) } else { (1.0, 1.0) }, None, if lay { 0.1 } else { 0.0 }, 100.0f32, k.st.borrow().paper);
                opt_keys(o.as_ref(), if !lay && paper { &["pressure", "angle", "lift", "edge"] } else { &["pressure", "angle", "lift"] }, &format!("k:{name}"))?;
                if let Some(o) = &o {
                    if !lay && paper && let Some(e) = num(o, "edge")? { edge = check_range(e, 1.0, 1000.0, "k:scrape: edge is the blade's edge radius, µm (a painting knife's 20–500; a scalpel's about 1)")?; }
                    if let Some(p) = pair(o, "pressure")? { pressure = p; }
                    angle = num(o, "angle")?;
                    if let Some(l) = num(o, "lift")? { if !l.is_finite() { return err(format!("k:{name}: lift must be finite")); } lift = l.clamp(0.0, 1.0); }
                }
                if !pressure.0.is_finite() || !pressure.1.is_finite() || angle.is_some_and(|a| !a.is_finite()) { return err(format!("k:{name}: pressure and angle must be finite")); }
                if let Err(e) = paint::Knife::check_path(&pts, k.st.borrow().width as f32 / 1000.0) { return err(format!("k:{name}: {e}")); }
                mark(&k.st, time::Target::Knife(&k.k), |c| {
                    c.knife(&mut k.k.borrow_mut(), &pts, pressure, angle, lay, lift);
                    if !lay && paper { c.scrape_pastel(k.k.borrow().width, edge, &pts, pressure, angle); }
                })
            });
        }
    }
}

fn brush_load(b: &Brush, p: &Value, amount: Option<f32>, extra: &Value, reload: bool) -> Result<()> {
    let (what, rf, ca) = { let t = &b.st.borrow().tubes; (if reload { "reload" } else { "load" }, !reload || t.reload_finite, t.calls_agree) };
    let amount = check_load(amount, 0.8, rf, ca, &format!("b:{what}"))?;
    let (carry, carried) = { let h = b.held.borrow(); (h.fullness().min(1.0) * if reload { 0.15 } else { 1.0 }, h.carried_parts()) };
    if !reload && let Value::Table(t) = extra && !crate::legacy::on(&b.st) {
        check_keys(t, PART_KEYS, "b:load")?;
        let mut part = part_of(t, "b:load")?;
        let (paint, color) = brushload(&b.st, p, &Value::Nil, what, carry, &carried)?;
        part.seed = b.st.borrow_mut().rng.next_u64();
        b.held.borrow_mut().load_part(paint, amount, &part);
        time::trip(&b.st, color)?;
        return Ok(());
    }
    let (paint, color) = brushload(&b.st, p, extra, what, carry, &carried)?;
    if reload { b.held.borrow_mut().reload(paint, amount); } else { b.held.borrow_mut().load(paint, amount); }
    time::trip(&b.st, color)?;
    Ok(())
}

fn brush_gesture(b: &Brush, pts: Value, o: Option<Table>) -> Result<()> {
    let Value::Table(t) = &pts else { return err("gesture: want {{x, y, p}, ...}") };
    let mut ctl = Vec::new();
    for p in t.sequence_values::<Table>() {
        let p = p?;
        let pr: Option<f32> = p.get(3)?;
        if pr.is_some_and(|v| !(0.0..=1.0).contains(&v)) { return err("gesture: a point's pressure p is 0..1"); }
        let (x, y): (f32, f32) = (p.get(1)?, p.get(2)?);
        if !(x.is_finite() && y.is_finite() && x.abs() <= GESTURE_REACH && y.abs() <= GESTURE_REACH) {
            return err(format!("gesture: the point {{{x}, {y}}} is not on or near the canvas (units, within {GESTURE_REACH} of its corner)"));
        }
        ctl.push((x, y, pr));
    }
    let n = ctl.len();
    if n < 2 { return err("gesture: needs at least two points"); }
    if n > 2000 { return err("gesture: one stroke, of at most 2000 points"); }
    let given: Vec<(usize, f32)> = ctl.iter().enumerate().filter_map(|(i, c)| c.2.map(|p| (i, p))).collect();
    let pres: Vec<f32> = (0..n).map(|i| match (given.iter().rev().find(|g| g.0 <= i), given.iter().find(|g| g.0 >= i)) {
        (Some(a), Some(c)) if c.0 > a.0 => a.1 + (c.1 - a.1) * (i - a.0) as f32 / (c.0 - a.0) as f32,
        (Some(a), _) => a.1, (_, Some(c)) => c.1, _ => 0.8,
    }).collect();
    opt_keys(o.as_ref(), &["wobble", "orient", "ramps", "shake", "clip"], "gesture")?;
    let wobble = check_range(opt_num_or(o.as_ref(), "wobble", 0.0)?, 0.0, 100.0, "gesture: wobble must be 0 to 100 units")?;
    let (g_orient, ramps, shake, clip) = match &o {
        Some(o) => (orient_of(o.get("orient")?)?, pair(o, "ramps")?, num(o, "shake")?, mask_opt(&b.st, o.get("clip")?)?),
        None => (None, None, None, None),
    };
    let seg_k: Vec<usize> = ctl.windows(2).map(|p| (((p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)) / 1.5).ceil().max(2.0) as usize).collect();
    let samples: usize = seg_k.iter().sum();
    if samples > 100_000 { return err("gesture: the sampled stroke is too long (at most 100000 samples)"); }
    let at = |i: isize| { let i = i.clamp(0, n as isize - 1) as usize; (ctl[i].0, ctl[i].1, pres[i]) };
    let (mut path, mut at_ctl) = (Vec::with_capacity(samples + 1), Vec::with_capacity(n));
    for (i, &k) in seg_k.iter().enumerate() {
        at_ctl.push(path.len());
        let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for j in 0..k {
            let (t, t2, t3) = (j as f32 / k as f32, (j as f32 / k as f32).powi(2), (j as f32 / k as f32).powi(3));
            let cr = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            path.push((cr(p0.0, p1.0, p2.0, p3.0), cr(p0.1, p1.1, p2.1, p3.1), p1.2 + (p2.2 - p1.2) * t));
        }
    }
    at_ctl.push(path.len()); path.push(at(n as isize - 1));
    if wobble > 0.0 {
        let (nz, mut out, mut s_len) = (Fbm::new(b.st.borrow_mut().rng.next_u64() as u32, 2, 40.0), path.clone(), 0.0f32);
        for i in 1..path.len() - 1 {
            let (dx, dy) = (path[i + 1].0 - path[i - 1].0, path[i + 1].1 - path[i - 1].1);
            let m = dx.hypot(dy).max(1e-6);
            s_len += (path[i].0 - path[i - 1].0).hypot(path[i].1 - path[i - 1].1);
            let w = wobble * nz.get(s_len, 0.0);
            (out[i].0, out[i].1) = (out[i].0 - dy / m * w, out[i].1 + dx / m * w);
        }
        path = out;
    }
    let mut arc = vec![0.0f32; path.len()];
    for i in 1..path.len() { arc[i] = arc[i - 1] + (path[i].0 - path[i - 1].0).hypot(path[i].1 - path[i - 1].1); }
    let total = arc[arc.len() - 1].max(1e-6);
    let closest = at_ctl.windows(2).map(|w| arc[w[1]] - arc[w[0]]).filter(|&d| d > 1e-3).fold(f32::MAX, f32::min);
    let spans = if closest == f32::MAX { 16 } else { ((2.0 * total / closest).ceil() as usize).clamp(16, 512) };
    let mut knots: Vec<f32> = (0..=spans).map(|q| {
        let d = total * q as f32 / spans as f32;
        let j = arc.partition_point(|&a| a < d).clamp(1, arc.len() - 1);
        let (a0, a1) = (arc[j - 1], arc[j]);
        (path[j - 1].2 + (path[j].2 - path[j - 1].2) * if a1 > a0 { (d - a0) / (a1 - a0) } else { 0.0 }).max(0.0)
    }).collect();
    for i in 0..n {
        let ((p, bef, aft), q) = ((pres[i], pres[i.saturating_sub(1)], pres[(i + 1).min(n - 1)]), ((arc[at_ctl[i]] / total * spans as f32).round() as usize).min(spans));
        if p >= bef && p >= aft { knots[q] = knots[q].max(p); } else if p <= bef && p <= aft { knots[q] = knots[q].min(p); }
    }
    let (ra, rz) = ramps.unwrap_or((0.02, if b.st.borrow().tubes.engine >= paint::REACH_END { 0.0 } else { 0.05 }));
    let mut g = Gesture::new(path.iter().map(|p| (p.0, p.1)).collect()).pressure(1.0, 1.0).swell(knots).ramps(ra, rz);
    if let Some(or) = g_orient { g = g.orient(or); }
    if let Some(s) = shake { g = g.shake(s); }
    mark(&b.st, time::Target::Brush(&b.held), |c| c.drag(&mut b.held.borrow_mut(), &g, clip.as_deref()))
}

impl UserData for Brush {
    fn add_fields<F: mlua::UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("width", |_, b| Ok(b.held.borrow().tool.width));
        f.add_field_method_get("kind", |_, b| Ok(format!("{:?}", b.held.borrow().tool.kind).to_lowercase()));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("load", |_, b, (p, a, e): (Value, Option<f32>, Value)| brush_load(b, &p, a, &e, false));
        m.add_method("reload", |_, b, (p, a, e): (Value, Option<f32>, Value)| brush_load(b, &p, a, &e, true));
        m.add_method("wipe", |_, b, frac: Option<f32>| { b.held.borrow_mut().wipe(frac.unwrap_or(0.85)); tally_wipe(&b.st) });
        m.add_method("fullness", |_, b, ()| Ok(b.held.borrow().fullness()));
        m.add_method("mark_width", |_, b, p: f32| Ok(b.held.borrow().tool.mark_width(p)));
        m.add_method("pressure_for", |_, b, w: f32| Ok(b.held.borrow().tool.pressure_for(w)));
        m.add_method("stroke", |_, b, (pts, o): (Value, Option<Table>)| {
            let pts = points(&pts)?;
            if pts.len() < 2 { return err("stroke: needs at least two points"); }
            let (mut g, mut clip) = (Gesture::new(pts), None);
            opt_keys(o.as_ref(), &["pressure", "ramps", "orient", "shake", "swell", "clip"], "stroke")?;
            if let Some(o) = &o {
                if let Some((a, z)) = pair(o, "pressure")? { g = g.pressure(a, z); }
                if let Some((a, z)) = pair(o, "ramps")? { g = g.ramps(a, z); }
                if let Some(or) = orient_of(o.get("orient")?)? { g = g.orient(or); }
                if let Some(s) = num(o, "shake")? { g = g.shake(s); }
                if let Some(s) = o.get::<Option<Vec<f32>>>("swell")? { g = g.swell(s); }
                clip = mask_opt(&b.st, o.get("clip")?)?;
            }
            mark(&b.st, time::Target::Brush(&b.held), |c| c.drag(&mut b.held.borrow_mut(), &g, clip.as_deref()))
        });
        m.add_method("gesture", |_, b, (pts, o): (Value, Option<Table>)| brush_gesture(b, pts, o));
        m.add_method("touch", |_, b, (x, y, o): (f32, f32, Option<Table>)| {
            let (mut t, mut clip) = (Touch::at(x, y), None);
            opt_keys(o.as_ref(), &["pressure", "drag", "twist", "angle", "clip"], "touch")?;
            if let Some(o) = &o {
                if let Some(p) = num(o, "pressure")? { t = t.pressure(p); }
                if let Some((dx, dy)) = pair(o, "drag")? { t = t.drag(dx, dy); }
                if let Some(a) = num(o, "twist")? { t = t.twist(a); }
                if let Some(a) = num(o, "angle")? { t = t.angle(a); }
                clip = mask_opt(&b.st, o.get("clip")?)?;
            }
            mark(&b.st, time::Target::Brush(&b.held), |c| c.touch(&mut b.held.borrow_mut(), &t, clip.as_deref()))
        });
        m.add_method("spatter", |_, b, o: Table| {
            check_keys(&o, &["at", "toward", "spread", "force", "clip"], "spatter")?;
            let at = pair(&o, "at")?.ok_or_else(|| mlua::Error::runtime("spatter: at={x, y}, where the brush is flicked"))?;
            let toward = pair(&o, "toward")?.ok_or_else(|| mlua::Error::runtime("spatter: toward={dx, dy}, the flick's direction and how far the paint carries (units)"))?;
            if !(at.0.is_finite() && at.1.is_finite() && toward.0.is_finite() && toward.1.is_finite()) {
                return err(format!("spatter: at and toward are numbers (units), not {{{}, {}}} and {{{}, {}}}", at.0, at.1, toward.0, toward.1));
            }
            let spread = num_in(&o, "spread", 0.45, 0.0, 1.5, "spatter: spread is half the cone's angle in radians, 0 to 1.5")?;
            let force = num_in(&o, "force", 0.6, 0.0, 1.0, "spatter: force is how hard the flick is, 0 to 1")?;
            let (clip, sp) = (mask_opt(&b.st, o.get("clip")?)?, paint::Spatter { at, toward, spread, force, seed: b.st.borrow_mut().rng.next_u64() });
            mark(&b.st, time::Target::Brush(&b.held), |c| c.spatter(&mut b.held.borrow_mut(), &sp, clip.as_deref()))
        });
        m.add_meta_method(MetaMethod::ToString, |_, b, ()| {
            let h = b.held.borrow();
            Ok(format!("brush({:?} {}, {:.0}% full)", h.tool.kind, h.tool.width, 100.0 * h.fullness()).to_lowercase())
        });
    }
}

fn add_dust<M: UserDataMethods<Brush>>(m: &mut M) {
    m.add_method("dust", |_, b, (pts, o): (Value, Option<Table>)| {
        let pts = points(&pts)?;
        if pts.len() < 2 { return err("b:dust: needs at least two points"); }
        let (mut p, mut tip) = (0.6f32, paint::sheet::HOG_TIP_UM);
        if let Some(o) = &o {
            check_keys(o, &["pressure", "tip"], "b:dust")?;
            if let Some(v) = num(o, "pressure")? { if !v.is_finite() { return err("b:dust: pressure is a number, 0 to 1"); } p = v.clamp(0.0, 1.0); }
            if let Some(v) = num(o, "tip")? { tip = check_range(v, 2.0, 200.0, "b:dust: tip is the bristles' tip radius, µm (2 to 200; a hog bristle's about 50)")?; }
        }
        let (width, full_w, full) = { let h = b.held.borrow(); (h.tool.mark_width(p), h.tool.width, h.fullness()) };
        if full > 0.02 { return err("b:dust: the brush has paint on it; a dry brush brushes pastel off (b:wipe(1) first)"); }
        time::dry_tool_verb(&b.st, Verb::Pass, time::Target::Brush(&b.held), |s| {
            let c = s.canvas.edit()?;
            if let Err(e) = paint::Knife::check_path(&pts, c.frame().scale) { return err(format!("b:dust: {e}")); }
            let (w_mm, mut held) = (full_w * c.mm_per_unit(), b.held.borrow().pastel_mg);
            let (v, secs) = c.dust_pastel(width, tip, &pts, &mut held, paint::sheet::BRUSH_HOLDS_MG_MM3 * w_mm * 2.0 * 0.3 * w_mm);
            b.held.borrow_mut().pastel_mg = held;
            c.tally_mut().secs += secs as f64;
            Ok(v)
        })
    });
}

// ---------------------------------------------------------------- piles

#[derive(Clone)]
pub struct PileU { pub mix: Mixture, pub medium: f32, pub thinner: Option<f32>, parts: Vec<(String, f32)>, pub heap: u64, st: Option<S> }

impl UserData for PileU {
    fn add_fields<F: mlua::UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("medium", |_, p| Ok(p.current().medium));
        f.add_field_method_get("thinner", |_, p| Ok(p.current().thinner));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("add", |_, p, t: Table| {
            check_keys(&t, &["medium"], "p:add")?;
            let st = p.st.clone().ok_or_else(|| mlua::Error::runtime("p:add: this pile isn't on a palette"))?;
            if p.heap == 0 { return err("p:add: this pile isn't on the palette board"); }
            let medium = num_in(&t, "medium", 0.0, 0.0, 0.95, "p:add: medium is the share of oil medium in the added paint, 0 to 0.95")?;
            let (add, _) = parse_tube_parts(&st.borrow().tubes.clone(), &t, "p:add", false)?;
            check_set_out(&st, &add, "p:add")?;
            { let s = &mut *st.borrow_mut(); s.board.add(p.heap, &add, medium, &s.tubes).map_err(mlua::Error::runtime)?; }
            let now = resolve(&st, p.clone());
            time::knife(&st, now.mix.color)?;
            Ok(now)
        });
        m.add_method("parts", |lua, p, ()| {
            let t = lua.create_table()?;
            for (name, k) in &p.current().parts { t.push(lua.create_sequence_from([Value::String(lua.create_string(name)?), Value::Number(*k as f64)])?)?; }
            Ok(t)
        });
        m.add_meta_method(MetaMethod::ToString, |_, p, ()| Ok(p.current().recipe()));
    }
}

impl PileU {
    fn current(&self) -> Self { match &self.st { Some(st) => resolve(st, self.clone()), None => self.clone() } }
    pub fn recipe(&self) -> String {
        let total: f64 = self.parts.iter().map(|(_, k)| *k as f64).sum();
        let parts: Vec<String> = self.parts.iter().map(|(n, k)| format!("{n} {} ({:.0}%)", fmt_num(*k), 100.0 * *k as f64 / total)).collect();
        let mut tail = if self.medium < 0.0 { format!("blotted {}", fmt_num(-self.medium)) } else { format!("medium {}", fmt_num(self.medium)) };
        if let Some(t) = self.thinner.filter(|&t| t > 0.0) { tail += &format!(", thinner {}", fmt_num(t)); }
        if self.mix.solvent > 0.0 { tail += &format!(", turps {}", fmt_num(self.mix.solvent)); }
        if self.mix.oil_rate != 1.0 { tail += if self.mix.oil_rate < 0.7 { ", in poppy oil" } else { ", in walnut oil" }; }
        format!("pile({}; {tail})", parts.join(", "))
    }
    pub fn thinner(&self) -> f32 { self.thinner.unwrap_or(0.0) }
    pub fn paint(&self) -> paint::Paint { thinned(self.mix.laid(self.medium), self.thinner()) }
}

fn thinned(p: paint::Paint, t: f32) -> paint::Paint { if t > 0.0 { p.with_thinner(t) } else { p } }
fn fmt_num(v: f32) -> String { if (v - v.round()).abs() < 1e-6 { format!("{}", v.round() as i64) } else { format!("{v}") } }

pub(crate) fn lua_src(v: &Value) -> Result<String> {
    Ok(match v {
        Value::Nil => "nil".into(), Value::Boolean(b) => b.to_string(), Value::Integer(i) => i.to_string(),
        Value::Number(n) if n.is_finite() => format!("{n:?}"),
        Value::String(t) => {
            let mut q = String::from("\"");
            for &b in t.as_bytes().iter() {
                match b { b'"' => q.push_str("\\\""), b'\\' => q.push_str("\\\\"), 32..=126 => q.push(b as char), o => q.push_str(&format!("\\{o:03}")) }
            }
            q.push('"'); q
        }
        Value::Table(t) => {
            let n = t.raw_len();
            let mut items: Vec<String> = (1..=n).map(|i| lua_src(&t.raw_get::<Value>(i)?)).collect::<Result<_>>()?;
            let mut keyed = Vec::new();
            for pair in t.clone().pairs::<Value, Value>() {
                let (k, v) = pair?;
                let key = match &k {
                    Value::Integer(i) if (1..=n as i64).contains(i) => continue,
                    Value::String(s) => {
                        let s = s.to_str()?.to_string();
                        if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit()) { s } else { format!("[{}]", lua_src(&k)?) }
                    }
                    _ => format!("[{}]", lua_src(&k)?),
                };
                keyed.push((key, lua_src(&v)?));
            }
            keyed.sort();
            items.extend(keyed.into_iter().map(|(k, v)| format!("{k}={v}")));
            format!("{{{}}}", items.join(", "))
        }
        o => return err(format!("{} can't be written as Lua", o.type_name())),
    })
}

fn parse_tube_parts(tubes: &Palette, t: &Table, what: &str, list_names: bool) -> Result<(Vec<(usize, f32)>, Vec<(String, f32)>)> {
    let (mut parts, mut given, hint) = (Vec::new(), Vec::new(), if list_names { " (tubes() lists the names)" } else { "" });
    for e in t.sequence_values::<Value>() {
        let Value::Table(e) = e? else { return err(format!("{what}: each part is {{\"tube name\", parts}}{hint}")) };
        let name: String = e.get::<Option<String>>(1)?.ok_or_else(|| mlua::Error::runtime(format!("{what}: each part is {{\"tube name\", parts}}")))?;
        let k: f32 = e.get::<Option<f32>>(2)?.ok_or_else(|| mlua::Error::runtime(format!("{what}: {name:?} needs a number of parts")))?;
        if !(k > 0.0 && k.is_finite()) { return err(format!("{what}: {name:?}: parts > 0")); }
        let i = tubes.tubes.iter().position(|t| t.name == name).ok_or_else(|| mlua::Error::runtime(
            if list_names { format!("{what}: no tube {name:?} (tubes: {})", tubes.tubes.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")) } else { format!("{what}: no tube {name:?}") }
        ))?;
        add_part(&mut parts, i, k);
        given.push((name, k));
    }
    if parts.is_empty() { return err(format!("{what}: needs at least one tube{}", if list_names { ": {{\"tube name\", parts}, ...} (tubes() lists the names)" } else { "" })); }
    Ok((parts, given))
}

pub(crate) fn parts_of(tubes: &Palette, t: &Table, what: &str) -> Result<(Vec<(usize, f32)>, Vec<(String, f32)>)> {
    let (mut parts, given) = parse_tube_parts(tubes, t, what, true)?;
    let sum: f32 = parts.iter().map(|p| p.1).sum();
    if tubes.calls_agree && !sum.is_finite() { return err(format!("{what}: the parts add up to more than the easel can count; give smaller numbers in the same proportions")); }
    for p in &mut parts { p.1 /= sum; }
    Ok((parts, given))
}

pub(crate) fn pile_of(v: &Value, what: &str) -> Result<PileU> {
    match v {
        Value::UserData(u) if u.borrow::<PileU>().is_ok() => Ok(u.borrow::<PileU>()?.clone()),
        Value::Nil => err(format!("{what}: needs a pile (p = pile{{{{\"tube name\", parts}}, ...}})")),
        o => err(format!("{what}: want a pile (made with pile{{...}}), got {}", o.type_name())),
    }
}

pub(crate) fn pile_now(st: &S, v: &Value, what: &str, carry: f32) -> Result<PileU> {
    let p = pile_of(v, what)?;
    visit(st, &p, carry, what, &[])?;
    Ok(resolve(st, p))
}

fn visit(st: &S, p: &PileU, carry: f32, what: &str, parts: &[(usize, f32)]) -> Result<()> {
    if p.heap == 0 { return Ok(()); }
    let s = &mut *st.borrow_mut();
    let res = if s.tubes.carried_paint {
        if s.tubes.engine >= paint::PIGMENT_MIXER { s.board.visit_with9(p.heap, carry, parts) } else { s.board.visit_with(p.heap, carry, parts) }
    } else { s.board.visit(p.heap, carry) };
    res.map_err(|crate::board::Full| mlua::Error::runtime(s.board.full(&s.tubes, &format!("{what}: that pile was scraped off, and knifing it again needs room"))))
}

pub(crate) fn resolve(st: &S, p: PileU) -> PileU {
    if p.heap == 0 { return p; }
    let s = st.borrow();
    let Some(h) = s.board.heap(p.heap).filter(|h| h.changed) else { return p };
    let parts = h.parts.iter().map(|&(i, v)| (s.tubes.tubes[i].name.to_string(), v * h.given_sum)).collect();
    let mut mix = s.tubes.pile(h.fractions());
    (mix.solvent, mix.oil_rate) = (h.solvent, h.oil_rate);
    PileU { mix, medium: h.medium, parts, thinner: p.thinner.map(|_| h.thinner), ..p }
}

fn check_set_out(st: &S, parts: &[(usize, f32)], what: &str) -> Result<()> {
    let s = st.borrow();
    if let Some(set) = &s.board.set_out && let Some(&(i, _)) = parts.iter().find(|p| !set.contains(&p.0)) {
        return err(format!("{what}: {:?} isn't set out on the palette (palette{{set_out={{...}}}} sets out the tubes)", s.tubes.tubes[i].name));
    }
    Ok(())
}

fn brushload(st: &S, p: &Value, extra: &Value, what: &str, carry: f32, parts: &[(usize, f32)]) -> Result<(paint::Paint, Rgb)> {
    if let Some(r) = crate::legacy::brushload(st, p, extra)? { return Ok(r); }
    if !extra.is_nil() { return err(format!("b:{what}(pile, amount): a pile carries its own medium; mix another pile for other paint")); }
    let p = pile_of(p, &format!("b:{what}"))?;
    visit(st, &p, carry, &format!("b:{what}"), parts)?;
    let (p, sty) = (resolve(st, p), style(st)?);
    let (tubes, seed) = { let mut s = st.borrow_mut(); (s.tubes.clone(), s.rng.next_u64()) };
    Ok((thinned(tubes.remix(&p.mix, sty.mix_jitter, &mut Rng::new(seed)).laid(p.medium), p.thinner()), p.mix.color))
}

// ---------------------------------------------------------------- masks & noise

#[path = "mask_cache.rs"]
mod mask_cache;
pub use mask_cache::M;
pub(crate) fn begin_chunk(lua: &Lua) {
    GC.with(|g| *g.borrow_mut() = (Some(lua.weak()), 0));
}

pub(crate) fn mask_of(v: &Value) -> Result<Rc<Mask>> {
    match v {
        Value::UserData(u) if u.is::<M>() => Ok(u.borrow::<M>()?.read()),
        o => err(format!("want a mask, got {}; use rect(100,100,200,200) or convert a drawn outline with o:mask() (closed), o:below()/o:above() (open), or o:band(10). Call the method: o.mask is not a mask", o.type_name())),
    }
}

pub(crate) fn paint_mask(st: &S, mut m: Rc<Mask>) -> Rc<Mask> {
    if st.borrow().tubes.engine >= 9 && m.data.iter().any(|&v| !(0.0..=1.0).contains(&v)) {
        for v in &mut Rc::make_mut(&mut m).data { *v = v.clamp(0.0, 1.0); }
    }
    m
}
pub(crate) fn paint_mask_of(st: &S, v: &Value) -> Result<Rc<Mask>> { Ok(paint_mask(st, mask_of(v)?)) }
fn mask_opt(st: &S, v: Value) -> Result<Option<Rc<Mask>>> { if v.is_nil() { Ok(None) } else { paint_mask_of(st, &v).map(Some) } }

thread_local! {
    static GC: RefCell<(Option<mlua::WeakLua>, usize)> = const { RefCell::new((None, 0)) };
    static IN_CALLBACK: Cell<u32> = const { Cell::new(0) };
    static DEADLINE: Cell<Option<(std::time::Instant, u64)>> = const { Cell::new(None) };
}

pub(crate) struct CallbackGuard;
impl Drop for CallbackGuard {
    fn drop(&mut self) { IN_CALLBACK.with(|c| c.set(c.get().saturating_sub(1))); }
}
pub(crate) fn enter_callback() -> CallbackGuard {
    IN_CALLBACK.with(|c| c.set(c.get() + 1));
    CallbackGuard
}
pub(crate) fn set_deadline(deadline: Option<std::time::Instant>, limit_min: u64) {
    DEADLINE.with(|d| d.set(deadline.map(|t| (t, limit_min))));
}
pub(crate) fn check_deadline() -> Result<()> {
    DEADLINE.with(|d| match d.get() {
        Some((t, limit_min)) if std::time::Instant::now() > t => {
            err(format!("the chunk ran longer than {limit_min} minutes and was stopped; nothing it did was kept"))
        }
        _ => Ok(()),
    })
}
pub(crate) fn forbid_in_callback(op: &str) -> Result<()> {
    if IN_CALLBACK.with(Cell::get) > 0 {
        return err(format!("{op}: cannot build or transform a full-canvas mask inside a per-point callback (it runs once per sampled point and can exhaust memory); compute the mask once outside the callback and sample it with m:at(x, y)"));
    }
    check_deadline()
}

pub(crate) fn wrap(m: Mask) -> M { note_bytes(m.data.len() * 4); M::new(m) }
pub(crate) fn wrap_heavy(m: Mask) -> M { note_bytes(m.data.len() * 16); M::new(m) }
pub(crate) fn note_bytes(bytes: usize) {
    let lua = GC.with(|g| { let mut g = g.borrow_mut(); g.1 += bytes; if g.1 > GC_EVERY_BYTES { g.1 = 0; g.0.as_ref().and_then(|w| w.try_upgrade()) } else { None } });
    if let Some(l) = lua { let _ = l.gc_collect(); }
}

impl UserData for M {
    fn add_methods<M_: UserDataMethods<Self>>(m: &mut M_) {
        macro_rules! m_wrap { ($($name:literal, $f:expr;)*) => { $( m.add_method($name, $f); )* }; }
        macro_rules! m_bin { ($($mm:ident => $op:ident, $label:literal);*) => { $( m.add_meta_method(MetaMethod::$mm, |_, a, b: Value| { forbid_in_callback($label)?; Ok(wrap(a.copy().$op(&*mask_of(&b)?))) }); )* }; }
        m_wrap! {
            "blur", |_, a, r: f32| { forbid_in_callback("mask:blur")?; Ok(wrap_heavy(a.copy().blur(r))) };
            "roughen", |_, a, (am, per, sd, ed): (f32, Option<f32>, Option<u32>, Option<f32>)| { forbid_in_callback("mask:roughen")?; Ok(wrap_heavy(a.copy().roughen(sd.unwrap_or(1), per.unwrap_or(40.0), am, ed.unwrap_or(0.0)))) };
            "offset", |_, a, d: f32| { forbid_in_callback("mask:offset")?; Ok(wrap_heavy(a.read().offset(d))) };
            "grow", |_, a, d: f32| { forbid_in_callback("mask:grow")?; Ok(wrap_heavy(a.read().dilate(d))) };
            "shrink", |_, a, d: f32| { forbid_in_callback("mask:shrink")?; Ok(wrap_heavy(a.read().erode(d))) };
            "rim", |_, a, (w, s): (f32, Option<f32>)| { forbid_in_callback("mask:rim")?; Ok(wrap_heavy(a.read().rim(w, s.unwrap_or(1.0)))) };
            "band", |_, a, (lo, hi, s): (f32, f32, Option<f32>)| { forbid_in_callback("mask:band")?; Ok(wrap(a.copy().band(lo, hi, s.unwrap_or(1.0)))) };
            "distance", |_, a, (): ()| { forbid_in_callback("mask:distance")?; Ok(wrap_heavy(a.read().distance())) };
            "invert", |_, a, (): ()| { forbid_in_callback("mask:invert")?; Ok(wrap(a.copy().invert())) };
        }
        m.add_method("soften", |lua, a, w: f32| {
            forbid_in_callback("mask:soften")?;
            let graded = lua.app_data_ref::<S>().is_some_and(|st| st.borrow().tubes.blend_at_masks);
            Ok(wrap_heavy(if graded { a.read().soften_graded(move |_, _| w) } else { a.read().soften(move |_, _| w) }))
        });
        let area = |a: &M| a.area();
        m.add_method("at", |_, a, (x, y): (f32, f32)| Ok(a.sample(x, y)));
        m.add_method("area", move |_, a, ()| Ok(area(a)));
        m.add_method("times", |_, a, g: Value| {
            forbid_in_callback("mask:times")?;
            match g {
                Value::Function(f) => Ok(wrap({ let mask = a.copy(); let field = eval_mask(mask.f, &f)?; mask.mul(&field) })),
                v => Ok(wrap(a.copy().mul(&*mask_of(&v)?))),
            }
        });
        m.add_method("map", |_, a, f: Function| {
            forbid_in_callback("mask:map")?;
            let mut out = a.copy();
            let _cb = enter_callback();
            for (n, v) in out.data.iter_mut().enumerate() {
                if n & 63 == 0 { check_deadline()?; }
                *v = f.call(*v)?;
            }
            Ok(wrap(out))
        });
        m_bin!(Add => union, "mask + mask"; Mul => mul, "mask * mask"; Sub => subtract, "mask - mask");
        m.add_meta_method(MetaMethod::Unm, |_, a, ()| { forbid_in_callback("-mask")?; Ok(wrap(a.copy().invert())) });
        m.add_meta_method(MetaMethod::ToString, move |_, a, ()| Ok(format!("mask({:.0} sq units)", area(a))));
    }
}

fn eval_mask(f: Frame, g: &Function) -> Result<Mask> {
    forbid_in_callback("mask")?;
    let (mut data, inv) = (vec![0.0f32; f.w * f.h], 1.0 / f.scale);
    let _cb = enter_callback();
    let mut n = 0usize;
    for y in 0..f.h {
        let yu = (y as f32 + 0.5) * inv;
        for x in 0..f.w {
            if n & 63 == 0 { check_deadline()?; }
            n += 1;
            data[y * f.w + x] = g.call::<f32>(((x as f32 + 0.5) * inv, yu))?.clamp(0.0, 1.0);
        }
    }
    Ok(Mask { f, data })
}

pub(crate) fn curve_of(v: &Value, w: f32) -> Result<Vec<(f32, f32)>> {
    match v {
        Value::Function(f) => (0..=250).map(|i| { let x = w * i as f32 / 250.0; Ok((x, f.call::<f32>(x)?)) }).collect(),
        Value::Table(_) => points(v),
        v => err(format!("the curve: want points {{{{x, y}}, ...}} or {{x1, y1, x2, y2, ...}}, or a function(x) giving y; got {}", v.type_name())),
    }
}

#[derive(Clone, Copy)]
pub enum NoiseKind { Fbm(Fbm), Octaves(paint::noise::Octaves) }
#[derive(Clone, Copy)]
pub struct Noise { kind: NoiseKind, warp: Option<paint::noise::Warp>, stretch: Option<paint::noise::Aniso> }

impl Noise {
    fn get(&self, mut x: f32, mut y: f32) -> f32 {
        if let Some(a) = &self.stretch { (x, y) = a.at(x, y); }
        if let Some(w) = &self.warp { (x, y) = w.at(x, y); }
        match &self.kind { NoiseKind::Fbm(f) => f.get(x, y), NoiseKind::Octaves(o) => o.get(x, y) }
    }
    fn get01(&self, x: f32, y: f32) -> f32 {
        match (&self.kind, &self.warp, &self.stretch) { (NoiseKind::Fbm(f), None, None) => f.get01(x, y), _ => (self.get(x, y) * 0.5 + 0.5).clamp(0.0, 1.0) }
    }
}

impl UserData for Noise {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Call, |_, n, (x, y): (f32, f32)| Ok(n.get(x, y)));
        m.add_method("at", |_, n, (x, y): (f32, f32)| Ok(n.get(x, y)));
        m.add_method("at01", |_, n, (x, y): (f32, f32)| Ok(n.get01(x, y)));
    }
}

pub struct WorleyU(paint::noise::Worley);
impl UserData for WorleyU {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("at", |_, w, (x, y): (f32, f32)| { let c = w.0.get(x, y); Ok((c.f1, c.f2, c.edge(), c.rand())) });
        m.add_meta_method(MetaMethod::Call, |_, w, (x, y): (f32, f32)| Ok(w.0.get(x, y).f1));
    }
}

// ---------------------------------------------------------------- work & stipple

pub(crate) fn edge_quality(st: &S, v: &Value, region: &Mask, b: (f32, f32, f32, f32), seed: u64) -> Result<Mask> {
    let f = region.f;
    match v {
        Value::String(s) => {
            let q = match &*s.to_str()? {
                "found" | "crisp" | "hard" => 0.0, "firm" => 0.25, "soft" => 0.5, "loose" => 0.75, "lost" => 1.0,
                o => return err(format!("edge {o:?}: \"found\", \"firm\", \"soft\", \"loose\" or \"lost\" (or a number 0..1, a function, a mask or a table)")),
            };
            Ok(Mask::from_fn(f, move |_, _| q))
        }
        Value::UserData(u) if u.borrow::<M>().is_ok() => Ok((*paint_mask_of(st, v)?).clone()),
        Value::Table(t) => {
            check_keys(t, EDGE_KEYS, "edge")?;
            if let Some(q) = t.get::<Option<Value>>("quality")? { return edge_quality(st, &q, region, b, seed); }
            let (fo, so, lo) = (num_or(t, "found", 0.0)?, num_or(t, "soft", 0.0)?, num_or(t, "lost", 0.0)?);
            if !(fo >= 0.0 && so >= 0.0 && lo >= 0.0) || fo + so + lo <= 0.0 { return err("edge={found=, soft=, lost=}: shares of the contour, at least one above 0"); }
            Ok(paint::fence::stretches(region, (fo, so, lo), num_or(t, "period", 40.0)?, 6.0, t.get::<Option<u64>>("seed")?.unwrap_or(seed)))
        }
        v => { let g = scalar_field(st, v, b, "edge")?; Ok(Mask::from_fn(f, move |x, y| g(x, y).clamp(0.0, 1.0))) }
    }
}

fn pass_pile(st: &S, value: &Value, what: &str) -> Result<PileU> {
    if !st.borrow().tubes.carried_paint { return pile_now(st, value, what, 0.5); }
    let p = pile_of(value, what)?;
    if p.heap != 0 {
        let mut s = st.borrow_mut();
        s.board.reknife(p.heap).map_err(|crate::board::Full| mlua::Error::runtime(s.board.full(&s.tubes, &format!("{what}: that pile was scraped off, and knifing it again needs room"))))?;
    }
    Ok(resolve(st, p))
}

fn pass_dips(board: Arc<Mutex<crate::board::Board>>, tubes: Palette, piles: Vec<PileU>, jitter: f32) -> paint::handling::Dip<'static> {
    let sources: Vec<_> = piles.into_iter().map(|p| { let th = p.thinner(); (p.heap, p.mix, p.medium, th) }).collect();
    Box::new(move |held, weights, seed| {
        let (mut board, carry, mut resolved) = (board.lock().unwrap(), held.carried_parts(), Vec::with_capacity(weights.len()));
        for &(source, weight) in weights {
            let (id, original, medium, thinner) = &sources[source];
            if tubes.engine >= paint::PIGMENT_MIXER { board.visit_with9(*id, held.fullness().min(1.0), &carry) } else { board.visit_with(*id, held.fullness().min(1.0), &carry) }.expect("pass heaps were prepared before painting");
            let (mix, medium, thinner) = match board.heap(*id) {
                Some(h) if h.changed => { let mut m = tubes.pile(h.fractions()); (m.solvent, m.oil_rate) = (h.solvent, h.oil_rate); (m, h.medium, h.thinner) }
                _ => (original.clone(), *medium, *thinner),
            };
            resolved.push((mix, medium, thinner, weight));
        }
        let (mix, medium, thinner) = if resolved.len() == 1 {
            let (m, md, th, _) = resolved.pop().unwrap(); (m, md, th)
        } else {
            let (mut parts, mut medium, mut thinner, mut solvent, mut oil_rate) = (Vec::new(), 0.0, 0.0, 0.0, 0.0);
            for (mix, md, th, weight) in resolved {
                let sum = mix.parts.iter().map(|p| p.1).sum::<f32>().max(1e-9);
                for (i, frac) in mix.parts { add_part(&mut parts, i, weight * frac / sum); }
                (medium, thinner, solvent, oil_rate) = (medium + weight * md, thinner + weight * th, solvent + weight * mix.solvent, oil_rate + weight * mix.oil_rate);
            }
            let mut mix = tubes.pile(parts);
            (mix.solvent, mix.oil_rate) = (solvent, oil_rate);
            (mix, medium, thinner)
        };
        thinned(tubes.remix(&mix, jitter, &mut Rng::new(seed)).laid(medium), thinner)
    })
}

fn clip_opt(st: &S, o: &Table, limit: Option<Arc<Mask>>) -> Result<(Option<bool>, Option<Arc<Mask>>)> {
    match o.get::<Value>("clip")? {
        Value::Nil => Ok((None, limit)),
        Value::Boolean(b) => Ok((Some(b), limit)),
        Value::UserData(u) if u.borrow::<M>().is_ok() => {
            let m = (*paint_mask(st, u.borrow::<M>()?.read())).clone();
            Ok((Some(false), Some(Arc::new(match limit { Some(l) => m.mul(&l), None => m }))))
        }
        v => err(format!("clip= is true, false or a mask, got {}", v.type_name())),
    }
}

pub(crate) fn seed_of(st: &S, o: &Table) -> Result<u64> {
    Ok(match o.get::<Option<u64>>("seed")? { Some(s) => s, None => st.borrow_mut().auto_seed() })
}

fn parse_dips(o: &Table, (e0, l0, w0): (usize, f32, f32)) -> Result<Option<(usize, f32, f32)>> {
    o.get::<Option<Table>>("dips")?.map(|d| Ok((d.get::<Option<usize>>(1)?.unwrap_or(e0), d.get::<Option<f32>>(2)?.unwrap_or(l0), d.get::<Option<f32>>(3)?.unwrap_or(w0)))).transpose()
}

fn prepare_pass(st: &S, o: &Table, mask: Rc<Mask>, keys: &[&str], what: &str) -> Result<(Rc<Mask>, Rc<Mask>, Option<Arc<Mask>>, Frame)> {
    check_keys(o, keys, what)?;
    let region = paint_mask(st, mask);
    let (mask, limit) = crate::depth::restrict_mask(st, o, region.clone())?;
    Ok((region, mask, limit, frame(st)?))
}

fn dip_board_opt(st: &S, tubes: &Palette, sources: Vec<PileU>, jitter: f32) -> Option<(paint::handling::Dip<'static>, Arc<Mutex<crate::board::Board>>)> {
    if !(tubes.carried_paint && st.borrow().board.dirty > 0.0) || sources.is_empty() { return None; }
    let b = Arc::new(Mutex::new(st.borrow().board.clone()));
    Some((pass_dips(b.clone(), tubes.clone(), sources, jitter), b))
}

#[allow(clippy::too_many_arguments)]
fn run_pass(
    st: &S, o: &Table, region: &Rc<Mask>, mask: &Rc<Mask>, bounds: (usize, usize, usize, usize),
    verb: &str, board: Option<Arc<Mutex<crate::board::Board>>>, paint: impl FnOnce(&mut Studio, &mut Canvas),
) -> Result<()> {
    let (mut names, mut fclip) = (Vec::new(), None);
    for key in ["visible", "behind", "at", "clip"] {
        let v = o.raw_get::<Value>(key)?;
        if !v.is_nil() && (key != "clip" || matches!(v, Value::UserData(_))) {
            names.push(format!("{key}="));
            if key == "clip" { fclip = Some(mask_of(&v)?); }
        }
    }
    let options = names.join("/");
    time::verb(st, Verb::Pass, |s| {
        crate::pass_feedback::drying_pass(s, mask, fclip.as_deref(), bounds, verb);
        let before = s.canvas.as_ref().ok_or_else(no_canvas)?.tally();
        let mut c = s.canvas.take_for_pass()?;
        paint(s, &mut c);
        let made = c.tally().since(&before);
        s.canvas.put_after_pass(c);
        crate::pass_feedback::pass(s, region, mask, fclip.as_deref(), &options, verb, made.strokes + made.touches);
        if let Some(b) = &board { s.board = b.lock().unwrap().clone(); }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
fn make_pile(st: &S, parts: Vec<(usize, f32)>, given: Vec<(String, f32)>, given_sum: f32, medium: f32, solvent: f32, thinner: Option<f32>, oil_rate: f32, name: Option<String>, what: &str) -> Result<PileU> {
    let mut mix = st.borrow().tubes.pile(parts.clone());
    (mix.solvent, mix.oil_rate) = (solvent, oil_rate);
    let medium = mix.effective_medium(medium);
    let heap = {
        let s = &mut *st.borrow_mut();
        s.board.knife(parts, given_sum, medium, solvent, oil_rate, name).map_err(|crate::board::Full| mlua::Error::runtime(s.board.full(&s.tubes, what)))?
    };
    st.borrow_mut().board.heap_mut(heap).unwrap().thinner = thinner.unwrap_or(0.0);
    time::knife(st, mix.color)?;
    Ok(PileU { mix, medium, thinner, parts: given, heap, st: Some(st.clone()) })
}

fn work(st: &S, mask: Rc<Mask>, o: Table, preset: Option<&str>) -> Result<()> {
    let (region, mask, limit, f) = prepare_pass(st, &o, mask, &crate::legacy::work_keys(st, WORK_KEYS), "work")?;
    let (sty, hand) = (style(st)?, o.get::<Option<String>>("hand")?.unwrap_or_else(|| preset.unwrap_or("body").into()));
    let blending = hand == "blend" || o.get::<Option<bool>>("blender")?.unwrap_or(false);
    let graded = o.get::<Option<Table>>("piles")?.map(|t| -> Result<_> {
        let mut v = Vec::new();
        for e in t.sequence_values::<Table>() {
            let e = e?;
            let w = e.get::<Value>(2)?;
            if let Value::Number(n) = &w && !n.is_finite() { return err(format!("work piles: a weight is a number or function(x, y), not {n}")); }
            v.push((pass_pile(st, &e.get::<Value>(1)?, "work piles")?, w));
        }
        if v.is_empty() { return err("work: piles={{pile, weight}, ...} needs at least one pile"); }
        Ok(v)
    }).transpose()?;
    let pile = match o.get::<Value>("pile")? {
        Value::Nil if graded.is_some() => Some(graded.as_ref().unwrap()[0].0.clone()),
        Value::Nil if blending || crate::legacy::on(st) => None,
        v => Some(pass_pile(st, &v, "work")?),
    };
    let tubes = st.borrow().tubes.clone();
    let mut h: Handling = match hand.as_str() {
        "broad" => sty.broad(), "body" => sty.body(), "detail" => sty.detail(), "hatch" => sty.hatch(),
        "glaze" => sty.glaze(), "scumble" => sty.scumble(),
        "blend" => sty.blend().ok_or_else(|| mlua::Error::runtime("this style has no blender"))?,
        o => return err(format!("hand {o:?}: broad, body, detail, hatch, glaze, scumble or blend")),
    };
    if st.borrow().canvas.as_ref().is_some_and(|c| c.glaze_film()) {
        match hand.as_str() { "glaze" => h = h.film(Style::GLAZE_FILM), "scumble" => h = h.film(Style::SCUMBLE_FILM), _ => {} }
    }
    if let Some(t) = o.get::<Option<Value>>("tool")? { h.tool = tool_of(st, &t)?; }
    let len = h.length.1.max(h.length.0);
    if let Some((a, b)) = pair(&o, "length")? { h = h.length(a, b); }
    let (b, feedback_bounds) = support_with_pixels(Some(&mask), f, h.length.1.max(len) + h.tool.width * 2.0);
    macro_rules! opt_apply {
        (num $($k:ident),+) => { $( if let Some(v) = num(&o, stringify!($k))? { h = h.$k(v); } )+ };
        (pair $($k:ident),+) => { $( if let Some((a, z)) = pair(&o, stringify!($k))? { h = h.$k(a, z); } )+ };
        (bool $($k:ident),+) => { $( if let Some(v) = o.get::<Option<bool>>(stringify!($k))? { h = h.$k(v); } )+ };
        (flag $($k:ident),+) => { $( if o.get::<Option<bool>>(stringify!($k))?.unwrap_or(false) { h = h.$k(); } )+ };
    }
    opt_apply!(num coverage);
    if let Some(v) = o.get::<Option<Value>>("angle")? { h.angle = angle_field(st, &v, b)?; }
    opt_apply!(num angle_jitter); opt_apply!(bool hug);
    if let Some(p) = &pile { h = h.piled(&tubes, p.mix.clone(), p.medium).thinner(p.thinner()); }
    if let Some(v) = num(&o, "streak")? { h.part = paint::Part { streak: check_range(v, 0.0, 1.0, "work: streak is 0..1 (how unevenly each dip loads the brush)")?, ..paint::Part::ALL }; }
    let second_pile = o.get::<Option<Table>>("second")?.map(|t| -> Result<_> {
        check_keys(&t, &["pile", "load", "side", "share", "streak"], "work second")?;
        if pile.is_none() { return err("work: second= is a second dip after the pile's; give pile= too"); }
        let (p2, part, load) = (pass_pile(st, &t.get::<Value>("pile")?, "work second")?, part_of(&t, "work second")?, check_load(num(&t, "load")?, 0.4, true, false, "work second")?);
        h.second = Some(paint::handling::Second { palette: &tubes, pile: p2.mix.clone(), medium: p2.medium, thinner: p2.thinner(), load, part });
        Ok(p2)
    }).transpose()?;
    if pile.is_none() && crate::legacy::on(st) { crate::legacy::work(st, &o, &mut h, &hand, blending, b)?; }
    opt_apply!(bool fill);
    if let Some(v) = o.get::<Option<Value>>("load_at")? { h.load_at = Some(scalar_field(st, &v, b, "load_at")?); }
    if let Some(g) = &graded && g.len() >= 2 {
        h.piles_at = Some(g.iter().map(|(p, w)| {
            if w.is_nil() { return err("work piles: each entry is {pile, weight} (a number or function(x, y))"); }
            Ok((p.mix.clone(), p.medium, p.thinner(), scalar_field(st, w, b, "work piles weight")?))
        }).collect::<Result<_>>()?);
    }
    if let Some(v) = o.get::<Option<Value>>("scale_at")? { h.scale_at = Some(scalar_field(st, &v, b, "scale_at")?); }
    if let Some(t) = o.get::<Option<Value>>("cut_in")? { h = h.cut_in(tool_of(st, &t)?); }
    opt_apply!(pair pressure);
    if let Some(or) = orient_of(o.get("orient")?)? { h = h.orient(or); }
    if let Some((e, l, w)) = parse_dips(&o, (h.dip_every, h.load, h.wipe))? { h = h.dips(e, l, w); }
    opt_apply!(num load); opt_apply!(flag blender);
    if let Some(n) = o.get::<Option<usize>>("scrub")? { h = h.scrub(n); }
    let (clip, limit) = clip_opt(st, &o, limit)?;
    if let Some(c) = clip { h = h.clip(c); }
    opt_apply!(num threshold); opt_apply!(pair ramps); opt_apply!(num shake);
    let (seed, edge_v) = (seed_of(st, &o)?, o.get::<Value>("edge")?);
    if !edge_v.is_nil() {
        if h.cut_in.is_some() { return err("work: edge= and cut_in= both say how the edge is made; give one"); }
        let (es, q) = (seed ^ 0xED6E_F00D, edge_quality(st, &edge_v, &mask, b, seed ^ 0xED6E_F00D)?);
        let (waver, reach) = match &edge_v { Value::Table(t) => (num_or(t, "waver", 1.0)?, num_or(t, "reach", 1.0)?), _ => (1.0, 1.0) };
        let width = h.tool.width;
        h = h.fence(Arc::new(paint::fence::Fence::new(&mask, &q, width, waver, reach, es)));
    }
    opt_apply!(flag ruler);
    if let Some((bow, wave)) = num_or_pair_opt(&o, "curve")? { let cur_wave = h.wave; h = h.curve(bow, wave.unwrap_or(cur_wave)); }
    opt_apply!(num cross); opt_apply!(pair drift); opt_apply!(num tail, broken, swell, clump, mix_jitter);
    match o.get::<Value>("order")? {
        Value::Nil => {}
        Value::String(s) => h = h.order(match &*s.to_str()? {
            "passages" => Order::Passages, "scatter" => Order::Scatter,
            "down" => Order::Sweep(std::f32::consts::FRAC_PI_2), "across" => Order::Sweep(0.0),
            o => return err(format!("order {o:?}: \"passages\", \"scatter\", \"down\", \"across\" or a sweep angle")),
        }),
        v => h = h.sweep(f32::from_lua_value(v)?),
    }
    let limit = if st.borrow().tubes.blend_at_masks && !h.clip && (blending || hand == "glaze") && !matches!(o.get::<Value>("clip")?, Value::UserData(_)) {
        let (half, hd) = (h.tool.width * 0.5, &h);
        let reach = region.reach(|x, y| half * hd.scale_here(f, x, y));
        Some(Arc::new(match limit { Some(l) => reach.mul(&l), None => reach }))
    } else { limit };
    if let Some(l) = limit { h = h.limit(l); }
    h.tool.validate().map_err(mlua::Error::runtime)?;
    let board = if !h.blender && pile.is_some() {
        let mut sources: Vec<_> = graded.map(|ps| ps.into_iter().map(|(p, _)| p).collect()).unwrap_or_default();
        sources.extend(pile); sources.extend(second_pile);
        dip_board_opt(st, &tubes, sources, h.mix_jitter).map(|(dip, b)| { h.dip_with = Some(dip); b })
    } else { None };
    run_pass(st, &o, &region, &mask, feedback_bounds, if preset == Some("blend") { "blend" } else { "work" }, board, |s, c| c.work_with(&mut s.hand.piles, &mask, &h, seed))
}

fn stipple(st: &S, mask: Rc<Mask>, o: Table) -> Result<()> {
    let (region, mask, limit, f) = prepare_pass(st, &o, mask, &crate::legacy::stipple_keys(st, STIPPLE_KEYS), "stipple")?;
    let tool = match o.get::<Option<Value>>("tool")? { Some(t) => tool_of(st, &t)?, None => Tool::stippler(num_or(&o, "width", 2.0)?) };
    let (b, feedback_bounds) = support_with_pixels(Some(&mask), f, tool.width * 2.0 + 4.0);
    let (tubes, legacy, mut source_pile) = (st.borrow().tubes.clone(), o.get::<Value>("pile")?.is_nil() && crate::legacy::on(st), None);
    let mut sp = if legacy { Stipple::new(tool) } else {
        let pile = pass_pile(st, &o.get::<Value>("pile")?, "stipple")?;
        let th = pile.thinner();
        source_pile = Some(pile.clone());
        Stipple::new(tool).piled(&tubes, pile.mix, pile.medium).thinner(th)
    };
    if legacy { crate::legacy::stipple(st, &o, &mut sp, b)?; }
    sp = sp.feather(num_or(&o, "feather", 0.0)?);
    if let Some(v) = o.get::<Option<Value>>("coverage")? { sp.coverage = scalar_field(st, &v, b, "coverage")?; }
    if let Some((a, z)) = pair(&o, "pressure")? { sp = sp.pressure(a, z); }
    if let Some((e, l, w)) = parse_dips(&o, (sp.dip_every, sp.load, sp.wipe))? { sp = sp.dips(e, l, w); }
    if let Some((a, b)) = num_or_pair_opt(&o, "drag")? { sp = sp.drag(a, b); }
    if let Some(t) = num(&o, "twist")? { sp = sp.twist(t); }
    if let Some((a, b)) = num_or_pair_opt(&o, "cluster")? { sp = sp.cluster(a, b); }
    let (clip, limit) = clip_opt(st, &o, limit)?;
    if let Some(c) = clip { sp = sp.clip(c); }
    if let Some(j) = num(&o, "mix_jitter")? { sp = sp.mix_jitter(j); }
    if let Some(l) = limit { sp = sp.limit(l); }
    sp.tool.validate().map_err(mlua::Error::runtime)?;
    let seed = seed_of(st, &o)?;
    let board = source_pile.and_then(|p| dip_board_opt(st, &tubes, vec![p], sp.mix_jitter)).map(|(dip, b)| { sp.dip_with = Some(dip); b });
    run_pass(st, &o, &region, &mask, feedback_bounds, "stipple", board, |s, c| c.stipple_with(&mut s.hand.piles, &mask, &sp, seed))
}

// ---------------------------------------------------------------- install

pub fn install(lua: &Lua, st: S) -> Result<()> {
    lua.set_app_data(st.clone());
    GC.with(|g| *g.borrow_mut() = (Some(lua.weak()), 0));
    let g = lua.globals();

    macro_rules! def { ($tbl:expr, $name:literal, $s:ident, $f:expr) => {{ let $s = st.clone(); $tbl.set($name, lua.create_function($f)?)?; }}; }
    macro_rules! def_fn { ($name:literal, $f:expr) => { g.set($name, lua.create_function($f)?)?; }; }
    macro_rules! def_shape { ($name:literal, $f:ident, $p:pat_param => $ty:ty, $body:expr) => {
        def!(g, $name, s1, move |_, $p: $ty| { forbid_in_callback($name)?; let $f = frame(&s1)?; Ok(wrap(Mask::from_shape($f, $body))) });
    }; }

    def!(g, "print", s1, move |lua, args: Variadic<Value>| {
        let tostring: Function = lua.globals().get("tostring")?;
        let parts: Vec<String> = args.iter().map(|a| tostring.call::<String>(a.clone())).collect::<Result<_>>()?;
        let mut s = s1.borrow_mut();
        s.out.push_str(&parts.join("\t")); s.out.push('\n');
        Ok(())
    });

    let math: Table = g.get("math")?;
    def!(math, "random", s1, move |lua, args: Variadic<Value>| {
        let int = |i: usize| -> Result<i64> {
            let v = args[i].clone();
            match lua.coerce_integer(v.clone())? {
                Some(k) => Ok(k),
                None if lua.coerce_number(v.clone())?.is_some() => err(format!("bad argument #{} to 'random' (number has no integer representation)", i + 1)),
                None => err(format!("bad argument #{} to 'random' (number expected, got {})", i + 1, v.type_name())),
            }
        };
        let (m, n) = match args.len() {
            0 => return Ok(Value::Number(s1.borrow_mut().rng.f() as f64)),
            1 => match int(0)? { 0 => return Ok(Value::Integer(s1.borrow_mut().rng.next_u64() as i64)), n => (1, n) },
            2 => (int(0)?, int(1)?),
            _ => return err("wrong number of arguments to 'random'"),
        };
        if m > n { return err("bad argument #1 to 'random' (interval is empty)"); }
        let (rng, lim) = (&mut s1.borrow_mut().rng, n.wrapping_sub(m) as u64);
        if lim < 1 << 24 { let w = lim as i64 + 1; return Ok(Value::Integer(m + ((rng.f() as f64 * w as f64).floor() as i64).min(w - 1))); }
        let mask = u64::MAX >> lim.leading_zeros();
        let x = loop { let x = rng.next_u64() & mask; if x <= lim { break x; } };
        Ok(Value::Integer((m as u64).wrapping_add(x) as i64))
    });
    def!(math, "randomseed", s1, move |_, s: u64| { s1.borrow_mut().rng = Rng::new(s); Ok(()) });
    def!(g, "rand", s1, move |_, (a, b): (Option<f32>, Option<f32>)| {
        let mut s = s1.borrow_mut();
        Ok(match (a, b) { (None, _) => s.rng.f(), (Some(hi), None) => s.rng.range(0.0, hi), (Some(lo), Some(hi)) => s.rng.range(lo, hi) })
    });
    def!(g, "randn", s1, move |_, (mean, sd): (Option<f32>, Option<f32>)| Ok(mean.unwrap_or(0.0) + sd.unwrap_or(1.0) * s1.borrow_mut().rng.normal()));

    def!(g, "canvas", s1, move |lua, o: Option<Table>| {
        let o = o.ok_or_else(|| mlua::Error::runtime(CANVAS_HELP))?;
        if !crate::studio::painter_lua() && crate::legacy::asks(&o)? { return crate::legacy::canvas(lua, &s1, o); }
        let raw_ok = draw_soak::has_raw(s1.borrow().tubes.engine);
        check_keys(&o, if raw_ok { &["size", "aspect", "linen", "paper", "ground", "seed", "raw"] } else { &["size", "aspect", "linen", "paper", "ground", "seed"] }, "canvas")?;
        if s1.borrow().canvas.is_some() { return err("the canvas is already set up (canvas{} is the first chunk)"); }
        let mm = check_range(num(&o, "size")?.ok_or_else(|| mlua::Error::runtime(format!("canvas: size= (the width in mm)\n{CANVAS_HELP}")))?, 50.0, 5000.0, "canvas: size is the canvas width in mm, 50 to 5000")?;
        let aspect = check_range(num(&o, "aspect")?.ok_or_else(|| mlua::Error::runtime(format!("canvas: aspect= (width / height)\n{CANVAS_HELP}")))?, 0.2, 5.0, "canvas: aspect is width / height, between 0.2 and 5")?;
        let (tubes, paper_ok, width) = { let s = s1.borrow(); (s.tubes.clone(), s.paper, s.width) };
        let seed = o.get::<Option<u64>>("seed")?.unwrap_or(1);
        let paper = match o.get::<Value>("paper")? {
            Value::Nil => None,
            Value::Table(t) => {
                if !paper_ok { return err(format!("canvas: paper= needs the paper-and-pastel switch, which this painting doesn't have: its log's head has no {:?} line (it was begun before paper)", crate::session::PAPER_MARK)); }
                if o.contains_key("linen")? { return err("canvas: a sheet of paper or linen, not both"); }
                if raw_ok && o.contains_key("raw")? { return err("canvas: a sheet of paper or a raw canvas, not both"); }
                Some(paper_of(&tubes, &t, seed)?)
            }
            v => return err(format!("canvas: paper= is a table of the sheet's make ({{grammage=, tone=, felt=, ...}}), got {}", v.type_name())),
        };
        let (mut c, sty, support) = match paper {
            Some((p, tone)) => {
                let ground = match o.get::<Value>("ground")? { Value::Nil => Vec::new(), g => ground_of(&tubes, &g)? };
                let sty = Style { name: "oil", width_mm: mm, raw: tone, ground, ..Style::oil_with((*tubes).clone()) };
                (sty.prepare_paper(width, aspect, seed, p), sty, format!("paper={} g/m²", fmt_num(p.grammage)))
            }
            None => {
                let or_paper = if paper_ok { ", or paper= (a sheet of paper)" } else { "" };
                let (warp, weft) = pair(&o, "linen")?.ok_or_else(|| mlua::Error::runtime(format!("canvas: linen= (threads per cm: one number, or {{warp, weft}}){or_paper}\n{CANVAS_HELP}")))?;
                if !((4.0..=60.0).contains(&warp) && (4.0..=60.0).contains(&weft)) { return err("canvas: linen threads per cm, 4 to 60"); }
                let fabric = if raw_ok { draw_soak::fabric_of(&o)? } else { None };
                let ground = if fabric.is_some() { Vec::new() } else { ground_of(&tubes, &o.get::<Value>("ground")?)? };
                let mut sty = Style { name: "oil", width_mm: mm, linen: Linen { warp_per_cm: warp, weft_per_cm: weft, ..Linen::fine(1) }, ground, ..Style::oil_with((*tubes).clone()) };
                if let Some(f) = &fabric { sty.raw = f.color; }
                let mut c = crate::ground_cache::prepare(&sty, width, aspect, seed);
                let support = match &fabric { None => format!("linen={{{warp}, {weft}}}"), Some(f) => format!("linen={{{warp}, {weft}}}, raw={:?}", f.name) };
                if let Some(f) = fabric { c.raw_canvas(f, seed); }
                (c, sty, support)
            }
        };
        c = c.with_drain(tubes.drain);
        let h = c.height();
        {
            let mut s = s1.borrow_mut();
            (s.seed, s.clock0, s.clock, s.hand) = (seed, c.clock(), 0.0, time::Hand::default());
            s.rng = Rng::new(mixseed(seed, s.chunk, 0xC0FFEE));
            time::start(&mut c);
            s.recording_ground = crate::live_frames::ground_signature(&c);
            s.canvas.install(Some(c));
            s.style = Some(Rc::new(sty));
            s.canvas_src = Some(format!("canvas{}", lua_src(&Value::Table(o))?));
            s.setup = Some(format!("size={}, aspect={aspect}, {support}, seed={seed}", fmt_num(mm)));
        }
        let hv = if h.fract() == 0.0 { Value::Integer(h as i64) } else { Value::Number(h as f64) };
        lua.globals().set("W", 1000)?; lua.globals().set("H", hv.clone())?;
        Ok(hv)
    });

    def!(g, "tubes", s1, move |_, ()| Ok(s1.borrow().tubes.tubes.iter().map(|t| t.name.to_string()).collect::<Vec<_>>()));

    def!(g, "pile", s1, move |_, (t, extra): (Table, Variadic<Value>)| {
        if !extra.is_empty() { return err(r#"pile: expected exactly one table; put tube parts and options in the same table: pile{{"lead white", 1}, medium=0.2}; not pile(recipe, options)"#); }
        let engine = s1.borrow().tubes.engine;
        if engine < 4 && t.contains_key("turps")? {
            return err(format!("pile: turps= needs engine 4; this painting is painted with engine {engine} (its log says so), where turpentine does nothing"));
        }
        check_keys(&t, if engine >= 4 { &["medium", "thinner", "blot", "turps", "oil", "name"] } else if engine >= 3 { &["medium", "thinner"] } else { &["medium"] }, "pile")?;
        let medium = num_in(&t, "medium", 0.0, 0.0, 0.95, "pile: medium is the share of oil medium mixed in, 0 (as from the tube) to 0.95")?;
        let blot = num_in(&t, "blot", 0.0, 0.0, 0.5, "pile: blot is the share of the paint's oil drawn out on blotting paper, 0 to 0.5")?;
        if blot > 0.0 && medium > 0.0 { return err("pile: blot draws oil out and medium adds it; give one"); }
        let turps = num_in(&t, "turps", 0.0, 0.0, 0.9, "pile: turps is the share of turpentine the paint is thinned with, 0 to 0.9")?;
        let thinner = if engine >= 3 {
            let v = match t.get::<Value>("thinner")? {
                Value::Nil => 0.0, Value::Integer(i) => i as f32, Value::Number(x) => x as f32,
                o => return err(format!("pile: thinner is the share of solvent (turpentine, spirits) by volume, 0 to 0.9; got {}", o.type_name())),
            };
            Some(check_range(v, 0.0, 0.9, &format!("pile: thinner {v}: the share of solvent (turpentine, spirits) by volume, 0 (none) to 0.9"))?)
        } else { None };
        let oil_rate = match t.get::<Option<String>>("oil")?.as_deref() {
            None | Some("linseed") => 1.0, Some("walnut") => 0.8, Some("poppy") => 0.6,
            Some(o) => return err(format!("pile: oil {o:?}: \"linseed\", \"walnut\" or \"poppy\"")),
        };
        let (parts, given) = parts_of(&s1.borrow().tubes.clone(), &t, "pile")?;
        if s1.borrow().canvas.is_none() { return Err(no_canvas()); }
        check_set_out(&s1, &parts, "pile")?;
        let given_sum = given.iter().map(|g| g.1).sum();
        make_pile(&s1, parts, given, given_sum, if blot > 0.0 { -blot } else { medium }, turps, thinner, oil_rate, t.get::<Option<String>>("name")?, "pile")
    });

    if st.borrow().tubes.engine >= 4 {
        def!(g, "mix", s1, move |_, t: Table| {
            check_keys(&t, &["name"], "mix")?;
            if s1.borrow().canvas.is_none() { return Err(no_canvas()); }
            let (mut parts, mut wsum, mut medium, mut solvent, mut thinner, mut oil, pmix) = (Vec::new(), 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, s1.borrow().tubes.engine >= paint::PIGMENT_MIXER);
            for e in t.sequence_values::<Table>() {
                let e = e?;
                let (p, w) = (pile_now(&s1, &e.get::<Value>(1)?, "mix", 0.35)?, e.get::<Option<f32>>(2)?.unwrap_or(1.0));
                if !(w > 0.0 && w.is_finite()) { return err("mix: each heap's share is > 0"); }
                let pw = w * if pmix { (1.0 - p.medium).clamp(0.0, 1.5).max(1e-3) } else { 1.0 };
                for &(i, f) in &p.mix.parts { add_part(&mut parts, i, f * pw); }
                (medium, solvent, thinner, oil, wsum) = (medium + p.medium * w, solvent + p.mix.solvent * w, thinner + p.thinner() * w, oil + p.mix.oil_rate * w, wsum + w);
            }
            if wsum <= 0.0 { return err("mix: give the heaps to knife together: mix{{p1, 1}, {p2, 0.5}}"); }
            let psum = if pmix { parts.iter().map(|q| q.1).sum() } else { wsum };
            if s1.borrow().tubes.calls_agree && ![wsum, psum, medium, solvent, thinner, oil].iter().all(|v| v.is_finite()) {
                return err("mix: the shares add up to more than the easel can count; give smaller numbers in the same proportions");
            }
            parts.iter_mut().for_each(|q| q.1 /= psum);
            let given = { let tubes = &s1.borrow().tubes; parts.iter().map(|&(i, v)| (tubes.tubes[i].name.to_string(), v * wsum)).collect() };
            make_pile(&s1, parts, given, wsum, medium / wsum, solvent / wsum, Some(thinner / wsum), oil / wsum, t.get::<Option<String>>("name")?, "mix")
        });

        def!(g, "palette", s1, move |_, t: Option<Table>| {
            if let Some(t) = &t {
                check_keys(t, &["dirty", "set_out", "clean", "scrape"], "palette")?;
                if let Some(d) = num(t, "dirty")? { s1.borrow_mut().board.dirty = check_range(d, 0.0, 1.0, "palette: dirty is how dirty the board is kept, 0 (clean) to 1")?; }
                if let Some(list) = t.get::<Option<Table>>("set_out")? {
                    let tubes = s1.borrow().tubes.clone();
                    let set: Vec<usize> = list.sequence_values::<String>().map(|n| {
                        let n = n?;
                        tubes.tubes.iter().position(|x| x.name == n).ok_or_else(|| mlua::Error::runtime(format!("palette: no tube {n:?} in the box")))
                    }).collect::<Result<_>>()?;
                    s1.borrow_mut().board.set_out = (!set.is_empty()).then_some(set);
                }
                if t.get::<Option<bool>>("clean")?.unwrap_or(false) { s1.borrow_mut().board.clean(); }
                if let Some(list) = t.get::<Option<Table>>("scrape")? {
                    let mut heaps = Vec::new();
                    for v in list.sequence_values::<Value>() {
                        match v? {
                            Value::String(name) => {
                                let (name, s) = (name.to_str()?.to_string(), s1.borrow());
                                let named: Vec<u64> = s.board.live().iter().filter(|h| crate::board::label(h) == name).map(|h| h.id).collect();
                                if named.is_empty() {
                                    let on: Vec<String> = s.board.live().iter().map(|h| format!("{:?}", crate::board::label(h))).collect();
                                    return err(format!("palette: scrape: no pile on the palette is listed as {name:?} (on it now: {})", if on.is_empty() { "none".into() } else { on.join(", ") }));
                                }
                                heaps.extend(named);
                            }
                            v => {
                                let p = pile_of(&v, "palette scrape")?;
                                if p.heap == 0 { return err("palette: scrape takes piles knifed on this palette"); }
                                heaps.push(p.heap);
                            }
                        }
                    }
                    for h in heaps { s1.borrow_mut().board.scrape(h); }
                }
            }
            let s = s1.borrow();
            Ok(s.board.describe(&s.tubes))
        });
    }

    def_fn!("smoothstep", |_, (a, b, x): (f32, f32, f32)| Ok(paint::smoothstep(a, b, x)));
    def_fn!("lerp", |_, (a, b, t): (f32, f32, f32)| Ok(paint::lerp(a, b, t)));
    def_fn!("clamp", |_, (x, a, b): (f32, Option<f32>, Option<f32>)| Ok(x.clamp(a.unwrap_or(0.0), b.unwrap_or(1.0))));
    def_fn!("noise", |_, o: Option<Table>| {
        let Some(o) = o else { return Ok(Noise { kind: NoiseKind::Fbm(Fbm::new(1, 4, 200.0)), warp: None, stretch: None }) };
        check_keys(&o, &["seed", "octaves", "period", "persistence", "kind", "warp", "stretch"], "noise")?;
        let (seed, oct, period, pers) = (o.get::<Option<u32>>("seed")?.unwrap_or(1), o.get::<Option<usize>>("octaves")?.unwrap_or(4), num_or(&o, "period", 200.0)?, o.get::<Option<f64>>("persistence")?);
        use paint::noise::{Fold, Octaves};
        let kind = match o.get::<Option<String>>("kind")?.as_deref().unwrap_or("fbm") {
            "fbm" => NoiseKind::Fbm(Fbm::new(seed, oct, period).with_persistence(pers.unwrap_or(0.5))),
            k @ ("ridged" | "billow" | "plain") => {
                let mut n = Octaves::new(seed, oct, period, match k { "ridged" => Fold::Ridged, "billow" => Fold::Billow, _ => Fold::Plain });
                if let Some(p) = pers { n = n.persistence(p as f32); }
                NoiseKind::Octaves(n)
            }
            k => return err(format!("noise kind {k:?}: fbm, ridged, billow or plain")),
        };
        let warp = o.get::<Option<Table>>("warp")?.map(|t| -> Result<_> {
            let mut w = paint::noise::Warp::new(seed.wrapping_add(17), t.get(1)?, t.get(2)?);
            if t.get::<Option<bool>>(3)?.unwrap_or(false) { w = w.twice(); }
            Ok(w)
        }).transpose()?;
        Ok(Noise { kind, warp, stretch: pair(&o, "stretch")?.map(|(a, k)| paint::noise::Aniso::new(a, k)) })
    });
    def_fn!("worley", |_, o: Option<Table>| {
        opt_keys(o.as_ref(), &["seed", "period", "jitter"], "worley")?;
        let mut w = paint::noise::Worley::new(opt_or(o.as_ref(), "seed", 1)?, opt_num_or(o.as_ref(), "period", 40.0)?);
        if let Some(j) = opt_num(o.as_ref(), "jitter")? { w = w.jitter(j); }
        Ok(WorleyU(w))
    });
    def_fn!("uneven", |_, (n, lo, hi, irr, clump, seed): (usize, f32, f32, Option<f32>, Option<f32>, Option<u32>)| Ok(paint::noise::uneven(n, lo, hi, irr.unwrap_or(0.6), clump.unwrap_or(0.3), seed.unwrap_or(1))));

    def!(g, "mask", s1, move |_, f: Function| Ok(wrap(eval_mask(frame(&s1)?, &f)?)));
    def!(g, "everywhere", s1, move |_, ()| { forbid_in_callback("everywhere")?; Ok(wrap(Mask::full(frame(&s1)?))) });
    def_shape!("ellipse", _f, (cx, cy, rx, ry) => (f32, f32, f32, Option<f32>), Shape::new().ellipse(cx, cy, rx, ry.unwrap_or(rx)));
    def_shape!("rect", _f, (x, y, w, h) => (f32, f32, f32, f32), Shape::new().rect(x, y, w, h));
    def_shape!("poly", _f, (p, smooth) => (Value, Option<bool>), {
        let pts = points(&p)?;
        if pts.len() < 3 { return err("poly: needs at least three points"); }
        if smooth.unwrap_or(false) { Shape::new().smooth_poly(&pts) } else { Shape::new().poly(&pts) }
    });
    def_shape!("below", f, (c, bottom) => (Value, Option<f32>), Shape::new().below(&curve_of(&c, f.width())?, bottom.unwrap_or(f.height() + 1.0)));
    def!(g, "above", s1, move |_, c: Value| { forbid_in_callback("above")?; let f = frame(&s1)?; Ok(wrap(Mask::from_shape(f, Shape::new().below(&curve_of(&c, f.width())?, f.height() + 1.0)).invert())) });
    def_shape!("ribbon", _f, (p, w) => (Value, Value), {
        let pts = points(&p)?;
        let ws: Vec<f32> = match w {
            Value::Table(t) => t.sequence_values::<f32>().collect::<Result<_>>()?,
            Value::Number(n) => vec![n as f32; pts.len()], Value::Integer(n) => vec![n as f32; pts.len()],
            v => return err(format!("ribbon: widths: want one width or a table of one per point, got {}", v.type_name())),
        };
        if ws.len() != pts.len() || pts.len() < 2 { return err("ribbon: needs >= 2 points and one width per point (or one width)"); }
        Shape::new().ribbon(&pts, &ws)
    });
    def!(g, "brush", s1, move |lua, (a, w): (Value, Option<f32>)| {
        let tool = match (&a, w) { (Value::String(s), Some(w)) => tool_named(&s.to_str()?, w)?, (v, _) => tool_of(&s1, v)? };
        let (seed, engine, drain, paper) = { let mut s = s1.borrow_mut(); (s.auto_seed(), s.tubes.engine, s.tubes.drain, s.paper) };
        let held = Rc::new(RefCell::new(Held::new(tool, seed).with_engine(engine).with_packing(drain)));
        s1.borrow_mut().brushes.push(Rc::downgrade(&held));
        let b = Brush { held, st: s1.clone() };
        if paper { lua.create_any_userdata(b) } else { lua.create_userdata(b) }
    });
    if st.borrow().tubes.engine >= 4 {
        def!(g, "knife", s1, move |_, o: Option<Table>| {
            opt_keys(o.as_ref(), &["width"], "knife")?;
            let width = check_range(opt_num_or(o.as_ref(), "width", 20.0)?, 2.0, 200.0, "knife{width=}: the blade's length in units, 2 to 200")?;
            let (engine, drain) = { let s = s1.borrow(); (s.tubes.engine, s.tubes.drain) };
            let k = Rc::new(RefCell::new(paint::Knife::new(width).with_engine(engine).with_packing(drain)));
            s1.borrow_mut().knives.push(Rc::downgrade(&k));
            Ok(KnifeU { k, st: s1.clone() })
        });
    }
    def!(g, "work", s1, move |_, (m, o): (Value, Table)| work(&s1, mask_of(&m)?, o, None));
    def!(g, "blend", s1, move |lua, (m, o): (Value, Option<Table>)| work(&s1, mask_of(&m)?, o.unwrap_or(lua.create_table()?), Some("blend")));
    def!(g, "stipple", s1, move |_, (m, o): (Value, Table)| stipple(&s1, mask_of(&m)?, o));
    def!(g, "wait", s1, move |_, minutes: f64| {
        if !(0.0..=MAX_WAIT_MIN).contains(&minutes) { return err(format!("wait({minutes}): want minutes from 0 to {MAX_WAIT_MIN} (10 years); days are fine: wait(3 * 24 * 60)")); }
        time::verb(&s1, Verb::Wait, |s| { s.canvas.edit()?.wait(minutes as f32); Ok(()) })?;
        Ok(time::time_of_day(s1.borrow().clock))
    });
    def!(g, "drying", s1, move |_, (x, y): (f32, f32)| {
        time::verb(&s1, Verb::Query, |s| {
            let stage = s.canvas.as_ref().ok_or_else(no_canvas)?.drying_at(x, y);
            s.drying_feedback.queried(x, y, stage);
            Ok(match stage { paint::Stage::Open => "open", paint::Stage::Setting => "setting", paint::Stage::Tacky => "tacky", paint::Stage::Dry => "dry" }.to_string())
        })
    });

    if !crate::studio::painter_lua() { crate::finish::install(lua, st.clone())?; }
    crate::form::install(lua, st.clone())?;
    crate::world::install(lua, st.clone())?;
    draw_pencil::install(lua, st.clone())?;
    if draw_rag::has_rag(st.borrow().tubes.engine) { draw_rag::install(lua, st.clone())?; }
    if draw_soak::has_raw(st.borrow().tubes.engine) { draw_soak::install(lua, st.clone())?; }
    crate::draw_outline::install(lua, st.clone())?;
    crate::draw_edges::install(lua, st)?;
    Ok(())
}

pub(crate) fn install_paper(lua: &Lua, st: S) -> Result<()> {
    lua.register_userdata_type::<Brush>(|reg| { <Brush as UserData>::register(reg); add_dust(reg); })?;
    draw_pencil::install_paper(lua, st)
}

fn paper_of(tubes: &Palette, t: &Table, seed: u64) -> Result<(paint::paper::Paper, paint::Rgb)> {
    use paint::paper::{Felt, Laid, Paper};
    check_keys(t, &["grammage", "fiber", "fiber_width", "thickness", "coarseness", "porosity", "floc", "floc_size", "press", "calender", "felt", "laid", "absorbent", "stiffness", "tone"], "paper")?;
    let d = Paper::drawing(seed);
    let get = |k: &str, def: f32, lo: f32, hi: f32| num_in(t, k, def, lo, hi, &format!("paper: {k} between {lo} and {hi}"));
    let felt = match t.get::<Value>("felt")? {
        Value::Nil => d.felt, Value::Boolean(false) => None,
        Value::Table(f) => {
            check_keys(&f, &["cell", "depth"], "paper felt")?;
            let (cell, depth) = (num_or(&f, "cell", 0.8)?, num_or(&f, "depth", 20.0)?);
            if !(cell.is_finite() && depth.is_finite()) { return err("paper: felt= cell and depth are numbers (mm, µm)"); }
            Some(Felt { cell_mm: cell.clamp(0.1, 5.0), depth_um: depth.clamp(0.0, 200.0) })
        }
        _ => return err("paper: felt= {cell=mm, depth=µm}, or false for none"),
    };
    let laid = match t.get::<Value>("laid")? {
        Value::Nil | Value::Boolean(false) => None,
        Value::Table(l) => {
            check_keys(&l, &["per_cm", "chain", "deficit"], "paper laid")?;
            let (pc, ch, df) = (num_or(&l, "per_cm", 10.0)?, num_or(&l, "chain", 25.0)?, num_or(&l, "deficit", 0.15)?);
            if !(pc.is_finite() && ch.is_finite() && df.is_finite()) { return err("paper: laid= per_cm, chain and deficit are numbers"); }
            Some(Laid { per_cm: pc.clamp(2.0, 20.0), chain_mm: ch.clamp(5.0, 60.0), deficit: df.clamp(0.0, 0.5) })
        }
        _ => return err("paper: laid= {per_cm=, chain=mm, deficit=}"),
    };
    let p = Paper {
        grammage: get("grammage", d.grammage, 40.0, 600.0)?, fiber_mm: get("fiber", d.fiber_mm, 0.3, 10.0)?,
        fiber_um: get("fiber_width", d.fiber_um, 8.0, 60.0)?, thick_um: get("thickness", d.thick_um, 2.0, 30.0)?,
        coarseness: get("coarseness", d.coarseness, 0.04, 0.5)?, porosity: get("porosity", d.porosity, 0.2, 0.8)?,
        floc: get("floc", d.floc, 0.0, 1.0)?, floc_mm: get("floc_size", d.floc_mm, 0.2, 10.0)?,
        press: get("press", d.press, 0.3, 1.0)?, calender: get("calender", d.calender, 0.0, 1.0)?,
        absorbent: get("absorbent", d.absorbent, 0.0, 1.0)?, z_mpa: get("stiffness", d.z_mpa, 2.0, 500.0)?,
        felt, laid, seed,
    };
    let tone = match t.get::<Value>("tone")? {
        Value::Nil => paint::hex("#e8e0cf"),
        Value::Table(p) => tubes.dry_color(&parts_of(tubes, &p, "paper tone")?.0),
        v => return err(format!("paper: tone= is parts of tubes ({{{{\"tube\", parts}}, ...}}), got {}", v.type_name())),
    };
    Ok((p, tone))
}

fn ground_of(tubes: &Palette, v: &Value) -> Result<Vec<Ground>> {
    let Value::Table(t) = v else { return err(format!("canvas: ground= (the layers, bottom first)\n{CANVAS_HELP}")) };
    let mut out = Vec::new();
    for l in t.sequence_values::<Value>() {
        let Value::Table(l) = l? else { return err(format!("canvas: each ground layer is a table\n{CANVAS_HELP}")) };
        check_keys(&l, &["pile", "um", "apply", "texture", "absorbent"], "ground layer")?;
        let Value::Table(p) = l.get::<Value>("pile")? else { return err(format!("canvas: a ground layer needs pile={{{{tube, parts}}, ...}}\n{CANVAS_HELP}")) };
        let m = tubes.pile(parts_of(tubes, &p, "ground")?.0);
        let um = check_range(num(&l, "um")?.ok_or_else(|| mlua::Error::runtime("canvas: a ground layer needs um= (its thickness in µm)"))?, 5.0, 400.0, "canvas: a ground layer is 5 to 400 µm thick")?;
        let texture = num_or(&l, "texture", 0.3)?.clamp(0.0, 1.0);
        let apply = match l.get::<Option<String>>("apply")?.as_deref() {
            Some("knife") => Apply::Knife { texture }, Some("roller") => Apply::Roller, Some("brush") => Apply::Brush,
            _ => return err("canvas: a ground layer's apply= is \"knife\", \"roller\" or \"brush\""),
        };
        let absorbent = match l.get::<Value>("absorbent")? {
            Value::Nil => 0.0, Value::Boolean(b) => f32::from(b),
            Value::Number(n) if !n.is_nan() => (n as f32).clamp(0.0, 1.0), Value::Integer(n) => (n as f32).clamp(0.0, 1.0),
            _ => return err("canvas: a ground layer's absorbent= is true or 0..1"),
        };
        if absorbent > 0.0 && tubes.engine < 4 {
            return err(format!("canvas: a ground layer's absorbent= needs engine 4; this painting is painted with engine {} (its log says so), where a ground absorbs nothing", tubes.engine));
        }
        out.push(Ground { color: m.color, hiding: m.hiding, paint: (tubes.engine >= paint::PIGMENT_MIXER).then(|| m.paint(0.0)), um, stiff: m.stiff, apply, absorbent });
    }
    if out.is_empty() { return err(format!("canvas: ground= needs at least one layer\n{CANVAS_HELP}")); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::session::{Session, box_for};

    #[test]
    fn clip_carried_paint_and_math_random() {
        let run_clip = |engine: u32, clamped: bool| {
            let mut s = Session::replay_with(96, box_for(Some(&format!("--@ engine {engine}\n"))).unwrap()).unwrap();
            s.run(r#"canvas{size=400, aspect=1, linen=15, seed=7, ground={{pile={{"lead white",1}}, um=120, apply="knife"}}}; p=pile{{"cobalt blue",1}}; d=rect(250,250,500,500):distance(); b=brush("flat",40); b:load(p,0.8)"#).unwrap();
            s.run(if clamped { "m=d:map(function(v) return clamp(v,0,1) end)" } else { "m=d" }).unwrap();
            s.run("b:stroke({{100,500},{900,500}},{pressure={0.8,0.8},ramps={0,0},clip=m})").unwrap();
            crate::state_digest_line(&s, 0, 0.0)
        };
        assert_ne!(run_clip(8, false), run_clip(8, true));
        assert_eq!(run_clip(9, false), run_clip(9, true));

        let r = |src: &str| Session::replay(200).unwrap().run(src).map(|r| r.out);
        assert_eq!(r(r#"math.randomseed(7); local t={}
            for _=1,6 do t[#t+1]=math.random(2,4) end; for _=1,3 do t[#t+1]=math.random(100) end
            t[#t+1]=math.random(-3,3); t[#t+1]=math.random(5.0); t[#t+1]=string.format("%.9f",math.random())
            print(table.concat(t," "))"#).unwrap(), "4 4 3 2 2 3 85 32 34 0 3 0.080516815\n");
        assert!(r("math.random(5, 1)").unwrap_err().contains("interval is empty"));
    }

    #[test]
    fn callback_mask_bomb_rejected_and_deadline_checked() {
        let mut s = Session::replay(96).unwrap();
        s.run(r#"canvas{size=400, aspect=1, linen=15, seed=7, ground={{pile={{"lead white",1}}, um=120, apply="knife"}}}
            p = pile{{"cobalt blue",1}}
            p2 = pile{{"yellow ochre",1}}
            m = rect(200, 200, 400, 400)"#).unwrap();

        let t0 = std::time::Instant::now();
        let e = s.run(r#"work(m, {piles={{p, function(x, y) return m:grow(12):at(x, y) end}, {p2, 0.5}}, tool="flat 12", coverage=0.5})"#).unwrap_err();
        assert!(t0.elapsed() < std::time::Duration::from_secs(1), "took {:?}", t0.elapsed());
        assert!(e.contains("mask:grow") && e.contains("m:at(x, y)"), "unexpected error: {e}");

        let e = s.run(r#"mask(function(x, y) return rect(0, 0, 100, 100):at(x, y) end)"#).unwrap_err();
        assert!(e.contains("rect") && e.contains("m:at(x, y)"), "unexpected error: {e}");

        let e = s.run(r#"m:times(function(x, y) return m:blur(4):at(x, y) end)"#).unwrap_err();
        assert!(e.contains("mask:blur") && e.contains("m:at(x, y)"), "unexpected error: {e}");

        let e = s.run(r#"m:map(function(v) return m:invert():at(0, 0) end)"#).unwrap_err();
        assert!(e.contains("mask:invert") && e.contains("m:at(x, y)"), "unexpected error: {e}");

        // Hoisting the mask outside the callback and sampling with :at(x, y) works cleanly
        // (and proves IN_CALLBACK reset cleanly after prior errors).
        s.run(r#"local g = m:grow(12); work(m, {piles={{p, function(x, y) return g:at(x, y) end}, {p2, 0.5}}, tool="flat 12", coverage=0.3})"#).unwrap();

        // Live session with an already-expired chunk limit stops inside Rust callback loops.
        let mut live = Session::new(96).unwrap();
        live.run(r#"canvas{size=400, aspect=1, linen=15, seed=7, ground={{pile={{"lead white",1}}, um=120, apply="knife"}}}
            p = pile{{"cobalt blue",1}}; p2 = pile{{"yellow ochre",1}}; m = rect(200, 200, 400, 400)"#).unwrap();
        live.chunk_limit = std::time::Duration::ZERO;
        let e = live.run(r#"work(m, {piles={{p, function(x, y) return 1 end}, {p2, 0.5}}, tool="flat 12", coverage=0.3})"#).unwrap_err();
        assert!(e.contains("ran longer than"), "expected deadline error, got: {e}");
    }
}
