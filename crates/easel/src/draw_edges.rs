//! `lose(region, {pile=, ...})`: lightly loaded brush strokes dragged across a region's edge.

use crate::api::{S, check_keys, err, frame, num, pair, seed_of, support, tool_of};
use crate::time::{self, Verb};
use mlua::{Lua, Result, Table, Value};
use paint::rng::Rng;
use paint::{Gesture, Held};

const KEYS: &[&str] = &["pile", "where", "tool", "reach", "load", "pressure", "angle", "every", "seed"];

fn lose(lua: &Lua, st: &S, m: Value, o: Option<Table>) -> Result<usize> {
    let region = crate::api::paint_mask_of(st, &m)?;
    let o = match o { Some(t) => t, None => lua.create_table()? };
    check_keys(&o, KEYS, "lose")?;
    let f = frame(st)?;
    let tool = match o.get::<Option<Value>>("tool")? { Some(t) => tool_of(st, &t)?, None => paint::Tool::filbert(4.0) };
    tool.validate().map_err(mlua::Error::runtime)?;
    let w = tool.width;
    let seed = seed_of(st, &o)?;
    let b = support(Some(&region), f, 4.0 * w + 20.0);
    let q = match o.get::<Value>("where")? {
        Value::Nil => paint::mask::Mask::from_fn(f, |_, _| 1.0),
        v => crate::api::edge_quality(st, &v, &region, b, seed ^ 0x105E)?,
    };
    let (out_r, in_r) = pair(&o, "reach")?.unwrap_or((0.8 * w, 1.2 * w));
    if !(out_r >= 0.0 && in_r > 0.0) { return err("lose: reach={out, in} in units, out ≥ 0, in > 0"); }
    let load = num(&o, "load")?.unwrap_or(0.2).clamp(0.01, 1.0);
    let (p0, p1) = pair(&o, "pressure")?.unwrap_or((0.35, 0.02));
    let every = num(&o, "every")?.unwrap_or(1.2).max(0.2);
    let fixed_angle = num(&o, "angle")?;
    let pile = crate::api::pile_now(st, &o.get::<Value>("pile")?, "lose", 0.5)?;
    let tubes = st.borrow().tubes.clone();
    let jitter = crate::api::style(st)?.mix_jitter;

    let lines = paint::edge::contours(&region, (every * w).max(0.5));
    let mut rng = Rng::new(seed ^ 0x105E_ED6E);
    let mut plans = Vec::new();
    for line in &lines {
        for &((x, y), (nx, ny)) in line {
            let qv = q.sample(x, y).clamp(0.0, 1.0);
            if rng.range(0.0, 1.0) >= qv { continue; }
            let (tx, ty) = (-ny, nx);
            let side = if rng.range(0.0, 1.0) < 0.5 { 1.0 } else { -1.0 };
            let (dx, dy) = match fixed_angle {
                Some(a) => { let (c, s) = (a.cos(), a.sin()); if c * nx + s * ny >= 0.0 { (c, s) } else { (-c, -s) } }
                None => { let th = (0.45 + 0.15 * rng.normal()).clamp(0.2, 0.8); let (c, s) = (th.cos(), th.sin()); (tx * side * c + nx * s, ty * side * c + ny * s) }
            };
            let across = (dx * nx + dy * ny).max(0.15);
            let a = (out_r * rng.range(0.5, 1.2) / across).min(6.0 * w);
            let bb = (in_r * rng.range(0.4, 1.1) * (0.5 + 0.5 * qv) / across).min(8.0 * w);
            let (start, end) = ((x - dx * a, y - dy * a), (x + dx * bb, y + dy * bb));
            let bow = rng.normal() * 0.06 * (a + bb);
            let mid = (0.5 * (start.0 + end.0) - dy * bow, 0.5 * (start.1 + end.1) + dx * bow);
            plans.push(vec![start, mid, end]);
        }
    }
    let mut held = Held::new(tool, seed ^ 0x5EED).with_engine(tubes.engine);
    let n = plans.len();
    for pts in plans {
        let paint = tubes.remix(&pile.mix, jitter, &mut Rng::new(rng.next_u64())).laid(pile.medium);
        let paint = if pile.thinner() > 0.0 { paint.with_thinner(pile.thinner()) } else { paint };
        held.wipe(0.9);
        held.load(paint, load);
        time::trip(st, pile.mix.color);
        let g = Gesture::new(pts).pressure(p0, p1).ramps(0.25, 0.6);
        time::verb(st, Verb::Marks, |s| { s.canvas.as_mut().ok_or_else(crate::api::no_canvas)?.drag(&mut held, &g, None); Ok(()) })?;
    }
    Ok(n)
}

pub fn install(lua: &Lua, st: S) -> Result<()> {
    lua.globals().set("lose", lua.create_function(move |lua, (m, o): (Value, Option<Table>)| lose(lua, &st, m, o))?)
}
