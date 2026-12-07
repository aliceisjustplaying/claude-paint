//! Drawing in Lua: graphite pencils, black chalk, eraser, fixative, and (with paper switch) pastel sticks, smudge, feel, paper mask, blow, tap.

use crate::api::{S, check_keys, err, frame, num, paint_mask_of, points, seed_of, wrap};
use mlua::{Lua, Result, Table, Value};
use paint::graphite::{self, Lead, Mark};
use paint::{Canvas, Mask, Shape};

const PENCIL_KEYS: &[&str] = &["grade", "kind"];
const LINE_KEYS: &[&str] = &["pressure", "smooth", "ruler", "tremor", "seed"];
const SKETCH_KEYS: &[&str] = &["pressure", "passes", "wander", "smooth", "tremor", "seed"];
const HATCH_KEYS: &[&str] = &["angle", "spacing", "length", "pressure", "seed"];
const ERASE_KEYS: &[&str] = &["strength", "width"];
const SMUDGE_KEYS: &[&str] = &["force", "pad", "speed", "angle", "passes", "pattern"];
const STICK_KEYS: &[&str] = &["kind", "soft", "diameter", "length"];
const STROKE_KEYS: &[&str] = &["force", "alt", "azimuth", "roll", "speed"];
const PENCIL_META: &str = "easel.pencil";
const FORCE_AT_FULL: f32 = 5.0;
const PASTEL_RESAMPLING_ERROR: &str = "pastel path: too much resampling; draw a shorter path or use fewer points";

fn no_canvas() -> mlua::Error { mlua::Error::runtime("no canvas yet: call canvas{} first") }
fn opt_num(o: Option<&Table>, k: &str) -> Result<Option<f32>> { o.map(|o| num(o, k)).transpose().map(Option::flatten) }
fn opt_bool(o: Option<&Table>, k: &str, def: bool) -> Result<bool> { Ok(o.map(|o| o.get::<Option<bool>>(k)).transpose()?.flatten().unwrap_or(def)) }
fn opt_seed(st: &S, lua: &Lua, o: Option<&Table>) -> Result<u64> { match o { Some(o) => seed_of(st, o), None => seed_of(st, &lua.create_table()?) } }
fn mm_per_unit(c: &Canvas) -> f32 { c.px_mm() * c.window().scale }
fn mmu_st(st: &S) -> Result<f32> { Ok(mm_per_unit(st.borrow().canvas.as_ref().ok_or_else(no_canvas)?)) }

fn lead_of(p: &Table) -> Result<Lead> {
    match p.get::<Option<String>>("kind")?.as_deref().unwrap_or("graphite") {
        "chalk" => Ok(Lead::chalk()),
        "graphite" => {
            let g: String = p.get::<Option<String>>("grade")?.unwrap_or_else(|| "HB".into());
            Lead::pencil(&g).ok_or_else(|| mlua::Error::runtime(format!("pencil grade {g:?}: 9H..H, F, HB, B..9B (e.g. \"2H\", \"HB\", \"2B\", \"4B\")")))
        }
        o => err(format!("pencil kind {o:?}: graphite or chalk")),
    }
}

fn validate_pastel_path(c: &Canvas, pts: &[(f32, f32)], pad_radius_mm: Option<f32>) -> Result<()> {
    if pts.len() > 4096 { return err("pastel path: a path holds at most 4096 points"); }
    let mmu = mm_per_unit(c);
    if pts.iter().any(|&(x, y)| !x.is_finite() || !y.is_finite() || !(x * mmu).is_finite() || !(y * mmu).is_finite()) {
        return err("pastel path: point coordinates are finite numbers");
    }
    let (mut total, mut samples) = (0.0f32, 0.0f64);
    for w in pts.windows(2) {
        let len = if pad_radius_mm.is_some() {
            ((w[1].0 * mmu - w[0].0 * mmu).powi(2) + (w[1].1 * mmu - w[0].1 * mmu).powi(2)).sqrt()
        } else {
            ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt() * mmu
        };
        total += len;
        if let Some(r) = pad_radius_mm { samples += (len / (r * 0.5)).ceil().max(1.0) as f64; }
    }
    if pad_radius_mm.is_none() { samples = (total / c.px_mm()).ceil().max(1.0) as f64 + 1.0; }
    if !total.is_finite() || !samples.is_finite() || samples > 100_000.0 || (pad_radius_mm.is_none() && samples * pts.len() as f64 > 10_000_000.0) {
        return err(PASTEL_RESAMPLING_ERROR);
    }
    Ok(())
}

fn validate_pastel_marks(st: &S, pts: &[(f32, f32)], sketch: Option<(bool, usize)>) -> Result<()> {
    let s = st.borrow();
    let c = s.canvas.as_ref().ok_or_else(no_canvas)?;
    validate_pastel_path(c, pts, None)?;
    let samples = 1.0 + pts.windows(2).map(|w| (paint::path::dist(w[0], w[1]) / 0.25).ceil().max(1.0) as f64).sum::<f64>();
    if !samples.is_finite() || samples > 100_000.0 { return err(PASTEL_RESAMPLING_ERROR); }
    if let Some((smooth, passes)) = sketch {
        let dense = graphite::resample(pts, smooth, 0.25);
        let total = paint::path::arclen(&dense).last().copied().unwrap_or(0.0) as f64;
        let generated = passes as f64 * (1.1 * total / 0.25 + 2.0 * (1.0 + total / 100.0));
        if !total.is_finite() || generated > 100_000.0 || samples * generated > 10_000_000.0 { return err(PASTEL_RESAMPLING_ERROR); }
    }
    Ok(())
}

fn is_stick(st: &S, p: &Table) -> Result<bool> {
    Ok(st.borrow().paper && p.get::<Option<String>>("kind")?.as_deref() == Some("stick"))
}

pub(crate) fn stick_of(p: &Table) -> Result<paint::pastel::Stick> {
    use paint::pastel::{Section, Stick};
    let size: f32 = p.get("size")?;
    let section = match p.get::<String>("section")?.as_str() {
        "square" => Section::Square { side_mm: size },
        _ => Section::Round { d_mm: size },
    };
    let v: Vec<f32> = p.get::<Table>("facets")?.sequence_values::<f32>().collect::<Result<_>>()?;
    let facets = v.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    Ok(Stick { section, length_mm: p.get("length")?, facets, hardness: p.get("hardness")?, wear: p.get("wear")?, color: [p.get("r")?, p.get("g")?, p.get("b")?] })
}

fn store_stick(lua: &Lua, p: &Table, s: &paint::pastel::Stick) -> Result<()> {
    let ft = lua.create_table_with_capacity(s.facets.len() * 4, 0)?;
    for f in &s.facets { for v in f { ft.push(*v)?; } }
    p.set("facets", ft)?;
    p.set("length", s.length_mm)
}

fn along(o: Option<&Table>, key: &str, n: usize, default: f32) -> Result<Vec<f32>> {
    let Some(o) = o else { return Ok(vec![default; n]) };
    match o.get::<Value>(key)? {
        Value::Nil => Ok(vec![default; n]),
        Value::Integer(v) => Ok(vec![v as f32; n]),
        Value::Number(v) => Ok(vec![v as f32; n]),
        Value::Table(t) => {
            let v: Vec<f32> = t.sequence_values::<f32>().collect::<Result<_>>()?;
            if v.is_empty() { return err(format!("{key}: a number, or a list of them along the stroke")); }
            Ok((0..n).map(|i| {
                if v.len() == 1 || n == 1 { return v[0]; }
                let u = i as f32 / (n - 1) as f32 * (v.len() - 1) as f32;
                let k = (u.floor() as usize).min(v.len() - 2);
                v[k] + (v[k + 1] - v[k]) * (u - k as f32)
            }).collect())
        }
        o => err(format!("{key}: want a number or a list, got {}", o.type_name())),
    }
}

#[allow(clippy::too_many_arguments)]
fn stick_stroke(lua: &Lua, st: &S, p: &Table, pts: &[(f32, f32)], force: &[f32], alt: &[f32], az: &[f32], roll: &[f32], speed: &[f32]) -> Result<f32> {
    use paint::pastel::{Pose, StrokePoint};
    validate_pastel_path(st.borrow().canvas.as_ref().ok_or_else(no_canvas)?, pts, None)?;
    let mut stick = stick_of(p)?;
    let base_roll = p.raw_get::<Option<f32>>("turned")?.unwrap_or(0.0);
    if !base_roll.is_finite() || alt.iter().chain(az).chain(roll).chain(force).chain(speed).any(|v| !v.is_finite()) {
        return err("a pastel stick's force, alt, azimuth, roll and speed are numbers");
    }
    let sp: Vec<StrokePoint> = (0..pts.len()).map(|i| StrokePoint {
        x: pts[i].0, y: pts[i].1, speed: speed[i].max(1.0),
        pose: Pose { force: force[i].max(0.0), alt: alt[i].clamp(0.0, 90.0).to_radians(), az: az[i].to_radians(), roll: (base_roll + roll[i]).to_radians() },
    }).collect();
    let (volume, length, facets) = crate::time::verb_dry(st, crate::time::Verb::Pass, |s| {
        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
        let l = c.stick_stroke(&mut stick, &sp);
        c.tally_mut().secs += l.secs as f64 + 0.25;
        Ok((l.volume_mm3, stick.length_mm, stick.facets.clone()))
    })?;
    (stick.length_mm, stick.facets) = (length, facets);
    store_stick(lua, p, &stick)?;
    Ok(volume)
}

fn stick_marks(lua: &Lua, st: &S, p: &Table, marks: &[Mark]) -> Result<f32> {
    let mut v = 0.0;
    for m in marks {
        let idx: Vec<usize> = (0..m.pts.len()).step_by(8).chain(std::iter::once(m.pts.len() - 1)).collect();
        let pts: Vec<(f32, f32)> = idx.iter().map(|&i| m.pts[i]).collect();
        let force: Vec<f32> = idx.iter().map(|&i| m.pressure[i] * FORCE_AT_FULL).collect();
        let n = pts.len();
        v += stick_stroke(lua, st, p, &pts, &force, &vec![60.0; n], &vec![45.0; n], &vec![0.0; n], &vec![80.0; n])?;
    }
    Ok(v)
}

fn profile(o: Option<&Table>, default: f32) -> Result<Vec<f32>> {
    let Some(o) = o else { return Ok(vec![default]) };
    match o.get::<Value>("pressure")? {
        Value::Nil => Ok(vec![default]),
        Value::Integer(n) => Ok(vec![n as f32]),
        Value::Number(n) => Ok(vec![n as f32]),
        Value::Table(t) => {
            let v: Vec<f32> = t.sequence_values::<f32>().collect::<Result<_>>()?;
            if v.is_empty() { err("pressure: a number 0..1 or a list of them along the line") } else { Ok(v) }
        }
        o => err(format!("pressure: want a number or a list, got {}", o.type_name())),
    }
}

fn draw_marks(st: &S, p: &Table, marks: &[Mark], seed: u64) -> Result<f32> {
    let lead = lead_of(p)?;
    let mut worn = p.get::<Option<f32>>("worn")?.unwrap_or(0.0);
    let drawn = crate::time::verb(st, crate::time::Verb::Pass, |s| {
        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
        let mut drawn = 0.0;
        for (k, m) in marks.iter().enumerate() {
            let d = c.draw(&lead, m, worn, seed.wrapping_add(k as u64 * 0x9E37));
            worn += d;
            drawn += d;
        }
        c.tally_mut().draw(marks.len() as u64, drawn as f64);
        Ok((drawn, worn))
    })?;
    p.set("worn", drawn.1)?;
    Ok(drawn.0)
}

fn tremor_units(st: &S, o: Option<&Table>) -> Result<f32> {
    match opt_num(o, "tremor")? { Some(t) => Ok(t.max(0.0)), None => Ok(0.15 / mmu_st(st)?) }
}

pub fn install(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let methods = lua.create_table()?;
    let st1 = st.clone();
    methods.set("line", lua.create_function(move |lua, (p, pts, o): (Table, Value, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, LINE_KEYS, "line")?; }
        let pts = points(&pts)?;
        if pts.len() < 2 { return err("line: needs at least two points"); }
        let (prof, smooth, ruler, tremor, seed) = (profile(o.as_ref(), 0.5)?, opt_bool(o.as_ref(), "smooth", true)?, opt_bool(o.as_ref(), "ruler", false)?, tremor_units(&st1, o.as_ref())?, opt_seed(&st1, lua, o.as_ref())?);
        let stick = is_stick(&st1, &p)?;
        if stick { validate_pastel_marks(&st1, &pts, None)?; }
        let m = graphite::hand_line(&pts, &prof, smooth, ruler, tremor, seed);
        if stick { stick_marks(lua, &st1, &p, &[m]) } else { draw_marks(&st1, &p, &[m], seed) }
    })?)?;
    let st1 = st.clone();
    methods.set("rule", lua.create_function(move |lua, (p, a, b, o): (Table, Value, Value, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, &["pressure", "seed"], "rule")?; }
        let (a, b) = (points(&a)?, points(&b)?);
        if a.len() != 1 || b.len() != 1 { return err("rule(a, b): two points {x, y}"); }
        let (prof, seed, stick) = (profile(o.as_ref(), 0.5)?, opt_seed(&st1, lua, o.as_ref())?, is_stick(&st1, &p)?);
        if stick { validate_pastel_marks(&st1, &[a[0], b[0]], None)?; }
        let m = graphite::hand_line(&[a[0], b[0]], &prof, false, true, 0.0, seed);
        if stick { stick_marks(lua, &st1, &p, &[m]) } else { draw_marks(&st1, &p, &[m], seed) }
    })?)?;
    let st1 = st.clone();
    methods.set("sketch", lua.create_function(move |lua, (p, pts, o): (Table, Value, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, SKETCH_KEYS, "sketch")?; }
        let pts = points(&pts)?;
        if pts.len() < 2 { return err("sketch: needs at least two points"); }
        let pressure = opt_num(o.as_ref(), "pressure")?.unwrap_or(0.3);
        let passes = opt_num(o.as_ref(), "passes")?.unwrap_or(3.0).clamp(1.0, 12.0) as usize;
        let wander = opt_num(o.as_ref(), "wander")?.unwrap_or(2.0 / mmu_st(&st1)?).max(0.0);
        let (smooth, tremor, seed, stick) = (opt_bool(o.as_ref(), "smooth", true)?, tremor_units(&st1, o.as_ref())?, opt_seed(&st1, lua, o.as_ref())?, is_stick(&st1, &p)?);
        if stick { validate_pastel_marks(&st1, &pts, Some((smooth, passes)))?; }
        let marks = graphite::sketch_marks(&pts, pressure, passes, wander, smooth, tremor, seed);
        if stick { stick_marks(lua, &st1, &p, &marks) } else { draw_marks(&st1, &p, &marks, seed) }
    })?)?;
    let st1 = st.clone();
    methods.set("hatch", lua.create_function(move |lua, (p, m, o): (Table, Value, Option<Table>)| {
        let paper = st1.borrow().paper;
        if let Some(o) = &o { check_keys(o, if paper { &["angle", "spacing", "length", "pressure", "graded", "seed"] } else { HATCH_KEYS }, "hatch")?; }
        let m = paint_mask_of(&st1, &m)?;
        let mmu = mmu_st(&st1)?;
        let angle = opt_num(o.as_ref(), "angle")?.unwrap_or(-0.9);
        let spacing = opt_num(o.as_ref(), "spacing")?.unwrap_or((1.5 / mmu).max(2.5));
        let length = opt_num(o.as_ref(), "length")?.unwrap_or(12.0 / mmu);
        let pressure = opt_num(o.as_ref(), "pressure")?.unwrap_or(0.45);
        if !(spacing > 0.0 && length > 0.0) { return err("hatch: spacing and length want > 0 (units)"); }
        let seed = opt_seed(&st1, lua, o.as_ref())?;
        let graded = if paper { opt_bool(o.as_ref(), "graded", false)? } else { false };
        let marks = graphite::hatch_marks_graded(&m, angle, spacing, length, pressure, graded, seed);
        if is_stick(&st1, &p)? { stick_marks(lua, &st1, &p, &marks) } else { draw_marks(&st1, &p, &marks, seed) }
    })?)?;
    let st1 = st.clone();
    methods.set("sharpen", lua.create_function(move |_, p: Table| {
        if st1.borrow().tubes.calls_agree && is_stick(&st1, &p)? {
            return err("sharpen: a pastel stick has no point to sharpen; its end wears into facets as it draws (p.facets)");
        }
        p.set("worn", 0.0)
    })?)?;
    let st1 = st.clone();
    methods.set("width", lua.create_function(move |_, p: Table| {
        if st1.borrow().tubes.calls_agree && is_stick(&st1, &p)? {
            return err("width: a pastel stick draws no line of one width; a look with hold and at shows where it would touch");
        }
        Ok(lead_of(&p)?.width_mm(p.get::<Option<f32>>("worn")?.unwrap_or(0.0)) / mmu_st(&st1)?)
    })?)?;

    let meta = lua.create_table()?;
    meta.set("__index", methods)?;
    meta.set("__metatable", false)?;
    let st1 = st.clone();
    meta.set("__tostring", lua.create_function(move |_, p: Table| {
        let kind: String = p.get::<Option<String>>("kind")?.unwrap_or_else(|| "graphite".into());
        let worn = p.get::<Option<f32>>("worn")?.unwrap_or(0.0);
        Ok(if kind == "chalk" { format!("black chalk (worn {worn:.0} mm)") }
        else if is_stick(&st1, &p)? {
            let s = stick_of(&p)?;
            format!("pastel {} {} ({} MPa, {:.1} mm long, {} facets)", p.get::<String>("section")?, p.get::<Option<String>>("name")?.unwrap_or_default(), (s.hardness * 10.0).round() / 10.0, s.length_mm, s.facets.len())
        } else { format!("pencil {} (worn {worn:.0} mm)", p.get::<Option<String>>("grade")?.unwrap_or_else(|| "HB".into())) })
    })?)?;
    lua.set_named_registry_value(PENCIL_META, meta.clone())?;

    let m1 = meta.clone();
    g.set("pencil", lua.create_function(move |lua, a: Value| {
        let p = lua.create_table()?;
        match a {
            Value::Nil => p.set("grade", "HB")?,
            Value::String(s) => p.set("grade", s)?,
            Value::Table(o) => {
                check_keys(&o, PENCIL_KEYS, "pencil")?;
                p.set("grade", o.get::<Option<String>>("grade")?.unwrap_or_else(|| "HB".into()))?;
                if let Some(k) = o.get::<Option<String>>("kind")? { p.set("kind", k)?; }
            }
            o => return err(format!("pencil: want {{grade=\"2B\"}} or \"2B\", got {}", o.type_name())),
        }
        if p.get::<Option<String>>("kind")?.is_none() { p.set("kind", "graphite")?; }
        p.set("worn", 0.0)?;
        lead_of(&p)?;
        p.set_metatable(Some(m1.clone()))?;
        Ok(p)
    })?)?;
    g.set("chalk", lua.create_function(move |lua, ()| {
        let p = lua.create_table()?;
        p.set("kind", "chalk")?;
        p.set("worn", 0.0)?;
        p.set_metatable(Some(meta.clone()))?;
        Ok(p)
    })?)?;

    let st1 = st.clone();
    g.set("erase", lua.create_function(move |_, (a, o): (Value, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, ERASE_KEYS, "erase")?; }
        let strength = opt_num(o.as_ref(), "strength")?.unwrap_or(0.9);
        let f = frame(&st1)?;
        let m = match &a {
            Value::UserData(_) => (*paint_mask_of(&st1, &a)?).clone(),
            Value::Table(_) => {
                let pts = points(&a)?;
                let w = opt_num(o.as_ref(), "width")?.unwrap_or(4.0 / mmu_st(&st1)?).max(0.1);
                let pts = if pts.len() == 1 { vec![pts[0], (pts[0].0 + 0.01, pts[0].1)] } else { pts };
                Mask::from_shape(f, Shape::new().ribbon(&pts, &vec![w; pts.len()])).blur(0.12 * w)
            }
            o => return err(format!("erase: want a mask or points, got {}", o.type_name())),
        };
        let mut s = st1.borrow_mut();
        s.canvas.as_mut().ok_or_else(no_canvas)?.erase(&m, strength);
        s.mark_effects += 1;
        Ok(())
    })?)?;
    let st1 = st.clone();
    g.set("fix", lua.create_function(move |_, a: Value| {
        let m = if a.is_nil() { None } else { Some(paint_mask_of(&st1, &a)?) };
        let mut s = st1.borrow_mut();
        let paper = s.paper;
        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
        if !c.drawing_optics() { c.fix_drawing(m.as_deref()); }
        if paper { c.fix_pastel(m.as_deref(), 0.15); }
        if c.drawing_optics() { c.fix_drawing(m.as_deref()); }
        s.mark_effects += 1;
        Ok(())
    })?)?;
    g.set("drawing_guide", lua.create_function(move |_, ()| {
        Ok(wrap(crate::time::read("drawing_guide", || Ok(st.borrow().canvas.as_ref().ok_or_else(no_canvas)?.drawing_guide()))?))
    })?)?;
    Ok(())
}

pub(crate) fn install_paper(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let meta: Table = lua.named_registry_value(PENCIL_META)?;
    let methods: Table = meta.raw_get("__index")?;
    let st1 = st.clone();
    methods.set("side", lua.create_function(move |lua, (p, pts, o): (Table, Value, Option<Table>)| {
        if !is_stick(&st1, &p)? { return err("side: only a pastel stick is laid on its side (pastel(pile))"); }
        if let Some(o) = &o { check_keys(o, &["force", "pressure", "speed", "roll"], "side")?; }
        let pts = points(&pts)?;
        if pts.len() < 2 { return err("side: needs at least two points"); }
        let n = pts.len();
        let force = match o.as_ref().map(|o| o.get::<Value>("force")).transpose()?.unwrap_or(Value::Nil) {
            Value::Nil => profile(o.as_ref(), 0.4)?.iter().map(|p| p * FORCE_AT_FULL).collect::<Vec<_>>(),
            _ => along(o.as_ref(), "force", n, 2.0)?,
        };
        let force = if force.len() == n { force } else { (0..n).map(|i| force[(i * force.len() / n).min(force.len() - 1)]).collect() };
        let az: Vec<f32> = (0..n).map(|i| { let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]); (b.1 - a.1).atan2(b.0 - a.0).to_degrees() + 90.0 }).collect();
        let (speed, roll) = (along(o.as_ref(), "speed", n, 60.0)?, along(o.as_ref(), "roll", n, 0.0)?);
        if st1.borrow().tubes.calls_agree {
            if force.iter().any(|&f| f > 20.0) { return err("side: force is newtons, 0 to 20 (light 0.1–0.5, normal 0.5–2, heavy 2–5)"); }
            if speed.iter().any(|&v| v > 2000.0) { return err("side: speed is mm/s, 1 to 2000 (hatching 60–400)"); }
        }
        stick_stroke(lua, &st1, &p, &pts, &force, &vec![0.0; n], &az, &roll, &speed)
    })?)?;
    let st1 = st.clone();
    methods.set("stroke", lua.create_function(move |lua, (p, pts, o): (Table, Value, Option<Table>)| {
        if !is_stick(&st1, &p)? { return err("stroke: a stroke of a pastel stick; a pencil draws with line"); }
        if let Some(o) = &o { check_keys(o, STROKE_KEYS, "stroke")?; }
        let pts = points(&pts)?;
        if pts.len() < 2 { return err("stroke: needs at least two points"); }
        let n = pts.len();
        let (force, alt, az, roll, speed) = (along(o.as_ref(), "force", n, 1.5)?, along(o.as_ref(), "alt", n, 60.0)?, along(o.as_ref(), "azimuth", n, 45.0)?, along(o.as_ref(), "roll", n, 0.0)?, along(o.as_ref(), "speed", n, 80.0)?);
        if force.iter().any(|f| !(0.0..=20.0).contains(f)) { return err("stroke: force is newtons, 0 to 20 (light 0.1–0.5, normal 0.5–2, heavy 2–5)"); }
        if speed.iter().any(|v| !(1.0..=2000.0).contains(v)) { return err("stroke: speed is mm/s, 1 to 2000 (hatching 60–400)"); }
        stick_stroke(lua, &st1, &p, &pts, &force, &alt, &az, &roll, &speed)
    })?)?;
    let st1 = st.clone();
    methods.set("roll", lua.create_function(move |_, (p, d): (Table, f32)| {
        if !is_stick(&st1, &p)? { return err("roll: a pastel stick turns in the fingers"); }
        if !d.is_finite() { return err("roll: degrees, a number"); }
        let r = p.raw_get::<Option<f32>>("turned")?.unwrap_or(0.0);
        p.raw_set("turned", (r + d).rem_euclid(360.0))
    })?)?;
    let st1 = st.clone();
    methods.set("snap", lua.create_function(move |_, (p, mm): (Table, f32)| {
        if !is_stick(&st1, &p)? { return err("snap: a pastel stick breaks"); }
        let l: f32 = p.get("length")?;
        if !(mm > 2.0 && mm < l) { return err(format!("snap: keep a piece between 2 mm and its length ({l:.0} mm)")); }
        p.set("length", mm)
    })?)?;

    let st1 = st.clone();
    g.set("pastel", lua.create_function(move |lua, (v, o): (Value, Option<Table>)| {
        let pile = crate::api::pile_of(&v, "pastel")?;
        let tubes = st1.borrow().tubes.clone();
        let pile = if tubes.pastel_current_heap { crate::api::resolve(&st1, pile) } else { pile };
        if let Some(o) = &o { check_keys(o, STICK_KEYS, "pastel")?; }
        let kind: String = o.as_ref().map(|o| o.get::<Option<String>>("kind")).transpose()?.flatten().unwrap_or_else(|| "soft".into());
        let (soft, dia) = (opt_num(o.as_ref(), "soft")?, opt_num(o.as_ref(), "diameter")?);
        if dia.is_some_and(|d| !d.is_finite()) { return err("pastel: diameter is the stick's width in mm, a number"); }
        let color = tubes.dry_color(&pile.mix.parts);
        let stick = match kind.as_str() {
            "soft" => paint::pastel::Stick::round(color, soft.unwrap_or(0.75), dia.unwrap_or(12.0).clamp(4.0, 25.0)),
            "hard" => paint::pastel::Stick::square(color, soft.unwrap_or(0.25), dia.unwrap_or(6.35).clamp(3.0, 15.0)),
            "pencil" => paint::pastel::Stick::pencil(color, soft.unwrap_or(0.35), dia.unwrap_or(4.5).clamp(2.0, 8.0)),
            k => return err(format!("pastel: kind {k:?}: soft (a round stick), hard (a square one) or pencil")),
        };
        if soft.is_some_and(|s| !(0.0..=1.0).contains(&s)) { return err("pastel: soft is 0 (hard) to 1 (very soft)"); }
        let p = lua.create_table()?;
        p.set("kind", "stick")?;
        p.set("section", match (kind.as_str(), stick.section) { ("pencil", _) => "pencil", (_, paint::pastel::Section::Square { .. }) => "square", _ => "round" })?;
        p.set("size", match stick.section { paint::pastel::Section::Round { d_mm } => d_mm, paint::pastel::Section::Square { side_mm } => side_mm })?;
        p.set("hardness", stick.hardness)?;
        p.set("wear", stick.wear)?;
        p.set("r", stick.color[0])?; p.set("g", stick.color[1])?; p.set("b", stick.color[2])?;
        p.set("name", pile.recipe())?;
        p.set("worn", 0.0)?;
        let len = match opt_num(o.as_ref(), "length")? {
            Some(l) if (5.0..=200.0).contains(&l) => l,
            Some(_) => return err("pastel: length is the stick's length in mm, 5 to 200"),
            None => stick.length_mm,
        };
        let mut stick = stick;
        stick.length_mm = len;
        store_stick(lua, &p, &stick)?;
        p.set_metatable(Some(meta.clone()))?;
        Ok(p)
    })?)?;

    let st1 = st.clone();
    g.set("smudge", lua.create_function(move |_, (a, o): (Value, Option<Table>)| {
        use paint::pastel::{AreaRub, Pattern, SMUDGE_MAX_PASSES, SMUDGE_MIN_FORCE, SMUDGE_PATH_FORCE, SMUDGE_PATH_SPEED};
        if let Some(o) = &o { check_keys(o, SMUDGE_KEYS, "smudge")?; }
        let (force, pad, speed, angle, passes) = (opt_num(o.as_ref(), "force")?, opt_num(o.as_ref(), "pad")?, opt_num(o.as_ref(), "speed")?, opt_num(o.as_ref(), "angle")?, opt_num(o.as_ref(), "passes")?);
        if speed.is_some_and(|v| !(v.is_finite() && v > 0.0)) { return err("smudge: speed is mm/s, a number above 0"); }
        if force.is_some_and(|f| !(SMUDGE_MIN_FORCE..=10.0).contains(&f)) || pad.is_some_and(|p| !(0.5..=400.0).contains(&p)) {
            return err("smudge: force is newtons (0.05 to 10); pad, the contact in mm² (a stump: 2–10; a fingertip: about 135 at 1 N)");
        }
        let pattern: Option<String> = o.as_ref().map(|o| o.get::<Option<String>>("pattern")).transpose()?.flatten();
        match &a {
            Value::Table(_) => {
                if angle.is_some() || passes.is_some() || pattern.is_some() {
                    return err("smudge: angle=, passes= and pattern= are for an area (a mask); along a path the finger follows the points");
                }
                let pts = points(&a)?;
                if pts.len() < 2 { return err("smudge: needs at least two points"); }
                let (force, speed) = (force.unwrap_or(SMUDGE_PATH_FORCE), speed.unwrap_or(SMUDGE_PATH_SPEED));
                crate::time::verb_dry(&st1, crate::time::Verb::Pass, |s| {
                    let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                    validate_pastel_path(c, &pts, Some((paint::pastel::pad_area(force, pad) / std::f32::consts::PI).sqrt()))?;
                    let secs = c.rub(&pts, force, pad, speed);
                    c.tally_mut().secs += secs as f64 + 0.5;
                    Ok(0)
                })
            }
            Value::UserData(_) => {
                let m = paint_mask_of(&st1, &a)?;
                if angle.is_some_and(|v| !(v.is_finite() && (-360.0..=360.0).contains(&v))) {
                    return err("smudge: angle is the lanes' direction in degrees, -360 to 360");
                }
                let passes = match passes {
                    None => None,
                    Some(p) if p.fract() == 0.0 && (1.0..=SMUDGE_MAX_PASSES as f32).contains(&p) => Some(p as u32),
                    Some(_) => return err(format!("smudge: passes is a whole number, 1 to {SMUDGE_MAX_PASSES}")),
                };
                let pattern = match pattern.as_deref() {
                    None => None,
                    Some("circles") => Some(Pattern::Circles),
                    Some("strokes") => Some(Pattern::Strokes),
                    Some(p) => return err(format!("smudge: pattern {p:?}: \"circles\" (loose circles, a fingertip's way) or \"strokes\" (straight, back and forth: a stump's)")),
                };
                let o = AreaRub { force, pad_mm2: pad, speed, angle_deg: angle, passes, pattern };
                crate::time::verb_dry(&st1, crate::time::Verb::Pass, |s| {
                    let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                    let out = c.rub_area(&m, o).map_err(mlua::Error::runtime)?;
                    c.tally_mut().secs += out.secs as f64 + 0.5;
                    Ok(0)
                })
            }
            _ => err("smudge: a finger is drawn along a path or worked over an area, smudge(pts, {force=, pad=, speed=}) or smudge(mask, {force=, pad=, speed=, angle=, passes=, pattern=})"),
        }
    })?)?;
    let st1 = st.clone();
    g.set("feel", lua.create_function(move |_, (x, y): (f32, f32)| {
        crate::time::verb(&st1, crate::time::Verb::Query, |s| Ok(s.canvas.as_ref().ok_or_else(no_canvas)?.feel(x, y)))
    })?)?;
    let st1 = st.clone();
    g.set("lay_sheet", lua.create_function(move |_, (a, o): (Value, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, &["grammage", "tone"], "lay_sheet")?; }
        let m = paint_mask_of(&st1, &a)?;
        let grammage = opt_num(o.as_ref(), "grammage")?.unwrap_or(120.0);
        if !(40.0..=400.0).contains(&grammage) { return err("lay_sheet: grammage is g/m² (40 to 400; a mask is usually 80–160)"); }
        let mut s = st1.borrow_mut();
        let tone = match o.as_ref().map(|o| o.get::<Value>("tone")).transpose()?.unwrap_or(Value::Nil) {
            Value::Nil => paint::hex("#ece6d8"),
            Value::Table(t) => { let parts = crate::api::parts_of(&s.tubes, &t, "lay_sheet tone")?.0; s.tubes.dry_color(&parts) }
            v => return err(format!("lay_sheet: tone is parts of tubes, {{{{\"lead white\", 3}}, ...}}, not a {}", v.type_name())),
        };
        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
        let paper = paint::paper::Paper { grammage, ..paint::paper::Paper::drawing(0) };
        let mu = c.mean_micro_um().unwrap_or(8.0);
        c.lay_sheet(&m, paper.caliper_um(), mu, tone).map_err(mlua::Error::runtime)?;
        c.tally_mut().secs += 4.0;
        Ok(())
    })?)?;
    let st1 = st.clone();
    g.set("lift_sheet", lua.create_function(move |_, ()| {
        let mut s = st1.borrow_mut();
        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
        if !c.lift_sheet() { return err("lift_sheet: no sheet lies on the picture"); }
        c.tally_mut().secs += 2.0;
        Ok(())
    })?)?;
    let st1 = st.clone();
    g.set("blow", lua.create_function(move |_, (x, y, o): (f32, f32, Option<Table>)| {
        if let Some(o) = &o { check_keys(o, &["distance", "speed", "nozzle"], "blow")?; }
        let (h, u, d) = (opt_num(o.as_ref(), "distance")?.unwrap_or(50.0), opt_num(o.as_ref(), "speed")?.unwrap_or(12.0), opt_num(o.as_ref(), "nozzle")?.unwrap_or(8.0));
        if !(5.0..=500.0).contains(&h) || !(1.0..=80.0).contains(&u) || !(1.0..=40.0).contains(&d) {
            return err("blow: distance 5–500 mm, speed 1–80 m/s (a hard blow 12, peaks to 64; a bulb 20–60), nozzle 1–40 mm (lips about 8)");
        }
        crate::time::verb_dry(&st1, crate::time::Verb::Pass, |s| {
            let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
            let v = c.blow_pastel(x, y, h, u, d);
            c.tally_mut().secs += 1.5;
            Ok(v)
        })
    })?)?;
    g.set("tap", lua.create_function(move |_, o: Option<Table>| {
        if let Some(o) = &o { check_keys(o, &["g"], "tap")?; }
        let a = opt_num(o.as_ref(), "g")?.unwrap_or(100.0);
        if !(0.1..=1000.0).contains(&a) { return err("tap: g, the board's acceleration in gravities (a tapped edge 50–400; an upright sheet 1)"); }
        crate::time::verb_dry(&st, crate::time::Verb::Pass, |s| {
            let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
            let v = c.tap_pastel(a);
            c.tally_mut().secs += 3.0;
            Ok(v)
        })
    })?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::PASTEL_RESAMPLING_ERROR;
    use crate::session::{DRAWING_OPTICS_MARK, PASTEL_HEAP_MARK, SEALED_DRAWING_GUIDE_MARK, Session, box_for, logged_paper, parse_program};

    const W: usize = 160;
    const CANVAS: &str = r#"canvas{size=128, aspect=1.5, linen=15, seed=2, ground={{pile={{"lead white", 3}, {"yellow ochre", 1}}, um=40, apply="brush"}}}"#;
    const PAPER: &str = r#"canvas{size=64, aspect=1.25, seed=3, paper={grammage=200, tone={{"lead white", 4}, {"raw umber", 0.3}}}}"#;
    const RESAMPLING_PAPER: &str = r#"canvas{size=200, aspect=1.25, seed=3, paper={grammage=200, tone={{"lead white", 4}, {"raw umber", 0.3}}}}"#;

    fn run(s: &mut Session, src: &str) -> String { s.run(src).unwrap_or_else(|e| panic!("{src}: {e}")).out }
    fn state_bytes(s: &Session) -> Vec<u8> { let mut b = Vec::new(); s.canvas().unwrap().write_state(&mut b, "").unwrap(); b }

    #[test]
    fn paper_switch_globals_hatching_and_stick_limits() {
        let names = |s: &mut Session| {
            let g = run(s, "local k = {} for n in pairs(_G) do k[#k + 1] = tostring(n) end table.sort(k) print(table.concat(k, ' '))");
            let m = run(s, "local p = pencil() print(type(p.side), type(p.stroke), type(p.roll), type(p.snap), type(p.line))");
            (g.split_whitespace().map(str::to_string).collect::<Vec<_>>(), m.trim().to_string())
        };
        let mut off = Session::new(W).unwrap();
        run(&mut off, CANVAS);
        let (g_off, m_off) = names(&mut off);
        assert_eq!(m_off, "nil\tnil\tnil\tnil\tfunction");
        assert!(off.run(r#"local p = pencil() p.kind = "stick" p:line({{100, 100}, {300, 120}})"#).unwrap_err().contains("pencil kind \"stick\""));
        assert!(off.run("pencil():hatch(rect(100, 100, 100, 100), {graded=true})").unwrap_err().contains("hatch: unknown option \"graded\""));
        let mut on = Session::new(W).unwrap().with_paper(true).unwrap();
        run(&mut on, CANVAS);
        let (g_on, m_on) = names(&mut on);
        assert_eq!(g_on.iter().filter(|n| !g_off.contains(n)).collect::<Vec<_>>(), ["blow", "feel", "lay_sheet", "lift_sheet", "pastel", "smudge", "tap"]);
        assert_eq!(m_on, "function\tfunction\tfunction\tfunction\tfunction");
        assert!(!on.globals().contains("pastel") && Session::new(W).unwrap().with_paper(true).unwrap().with_paper(false).is_err());

        for agree in [false, true] {
            let mut tubes = box_for(None).unwrap();
            tubes.calls_agree = agree;
            let mut s = Session::with_box(W, tubes).unwrap().with_paper(true).unwrap();
            run(&mut s, PAPER);
            run(&mut s, r#"p = pastel(pile{{"vermilion", 1}}, {kind="soft"})"#);
            for (src, says) in [
                ("p:side({{100, 100}, {300, 100}}, {force=21})", "side: force is newtons, 0 to 20"),
                ("p:side({{100, 100}, {300, 100}}, {speed=2001})", "side: speed is mm/s, 1 to 2000"),
                ("p:sharpen()", "sharpen: a pastel stick has no point to sharpen"),
                ("p:width()", "width: a pastel stick draws no line of one width"),
            ] {
                match s.run(src) {
                    Err(e) => assert!(e.contains(if agree { says } else { "kind" }), "{src}: {e}"),
                    Ok(_) => assert!(!agree),
                }
            }
            run(&mut s, "p:side({{100, 100}, {300, 100}}, {force=20, speed=2000}); l = pencil('2B'); l:sharpen(); print(l:width())");
        }
        // Legacy hatching never reads __index.graded; paper hatching does.
        let mut legacy = Session::replay_with(64, box_for(Some("--@ engine 8\n")).unwrap()).unwrap();
        run(&mut legacy, CANVAS);
        run(&mut legacy, "graded_reads = 0; pencil():hatch(rect(100, 100, 500, 500), setmetatable({seed=9}, {__index=function(_, k) if k == 'graded' then graded_reads = graded_reads + 1; return true end end})); assert(graded_reads == 0)");
    }

    #[test]
    fn drawing_optics_pastel_heap_and_sealed_guide_round_trip() {
        for enabled in [false, true] {
            let old = "--@ engine 8\n--@ paper\n--@ sealed-drawing-guide\n";
            let mut s = Session::with_box(64, box_for(if enabled { None } else { Some(old) }).unwrap()).unwrap().with_paper(true).unwrap();
            run(&mut s, r#"canvas{size=64, aspect=1, seed=4, paper={grammage=200}}; p=pencil("6B") p:line({{100,500},{900,500}}, {ruler=true, pressure=0.8}) fix()"#);
            let orig = s.canvas().unwrap().pixels().to_vec();
            run(&mut s, r#"red=pastel(pile{{"vermilion",1}}, {kind="soft"}); red:stroke({{100,500},{900,500}}, {force=3, alt=60})"#);
            let program = s.program("optics");
            assert_eq!(program.lines().any(|l| l == DRAWING_OPTICS_MARK), enabled);
            assert_eq!(program.lines().any(|l| l == PASTEL_HEAP_MARK), enabled);
            let path = std::env::temp_dir().join(format!("easel-draw-opt-{}-{enabled}.ckpt", std::process::id()));
            crate::save::write(&s, &program, &path).unwrap();
            let mut restored = crate::save::read(&path).unwrap().session;
            std::fs::remove_file(path).unwrap();
            assert_eq!(restored.canvas().unwrap().drawing_optics(), enabled);
            for sess in [&mut s, &mut restored] { run(sess, "for i=1,50 do erase(everywhere(), {strength=1}) end"); }
            assert_eq!(s.canvas().unwrap().pixels(), restored.canvas().unwrap().pixels());
            let diff = s.canvas().unwrap().pixels().iter().zip(&orig).flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs())).fold(0.0f32, f32::max);
            assert_eq!(diff < 2e-5, enabled);
        }
        let mut s = Session::with_box(W, box_for(None).unwrap()).unwrap();
        run(&mut s, CANVAS);
        run(&mut s, r#"p = pencil("2B") p:line({{100, 200}, {900, 200}}, {ruler=true, pressure=0.7}); work(everywhere(), {hand="body", pile=pile{{"lead white", 1}}, coverage=3, fill=true, clip=true, seed=9})"#);
        let guide = s.canvas().unwrap().drawing_guide().data;
        assert!(guide.iter().any(|&v| v > 0.0) && s.program("sealed").lines().any(|l| l == SEALED_DRAWING_GUIDE_MARK));
        run(&mut s, "erase(everywhere(), {strength=1})");
        assert_eq!(s.canvas().unwrap().drawing_guide().data, guide);
    }

    #[test]
    fn pastel_paths_are_bounded_before_resampling() {
        let mut s = Session::new(W).unwrap().with_paper(true).unwrap();
        run(&mut s, RESAMPLING_PAPER);
        run(&mut s, r#"p = pastel(pile{{"vermilion", 1}}); p:stroke({{100, 100}, {300, 100}})"#);
        for call in ["p:stroke(path)", "p:side(path)", "smudge(path, {pad=0.5})", "p:line(path)"] {
            for (path, want) in [("{{100, 100}, {math.huge, 100}}", "finite numbers"), ("{{-3e38, 100}, {3e38, 100}}", PASTEL_RESAMPLING_ERROR)] {
                assert!(s.run(&format!("local path = {path}; {call}")).unwrap_err().contains(want), "{call} {path}");
            }
        }
        assert!(s.run("local path = {{100,100},{600,100}}; p:sketch(path, {passes=12})").unwrap_err().contains(PASTEL_RESAMPLING_ERROR));
        assert!(s.run("local path = {} for i=1,4097 do path[i]={100,100} end p:stroke(path)").unwrap_err().contains("at most 4096 points"));
    }

    #[test]
    fn stick_smudge_sheet_dust_scalpel_tap_and_blow_replay() {
        let mut s = Session::new(W).unwrap().with_paper(true).unwrap();
        run(&mut s, PAPER);
        assert!(run(&mut s, "print(feel(500, 400))").starts_with("paper: the tooth open"));
        run(&mut s, r#"p = pastel(pile{{"vermilion", 1}, {"lead white", 2}}, {kind="soft"})
            p:stroke({{200, 300}, {800, 320}}, {force=2.5, alt=55})
            p:roll(40); p:side({{200, 500}, {800, 500}}, {force=1.5}); p:snap(30)
            p:line({{200, 650}, {800, 600}}, {pressure=0.6}); p:hatch(rect(300, 200, 200, 150), {graded=true})
            smudge({{150, 310}, {900, 310}}, {force=1.5}); smudge(rect(300, 250, 400, 300), {angle=20, passes=2})
            b = brush("filbert", 40); assert(b:dust({{120, 400}, {900, 400}}) > 0); b:wipe(1)
            lay_sheet(rect(0, 0, 500, 800)) b:dust({{550, 350}, {850, 350}}) blow(700, 400) tap({g=1}) lift_sheet()
            fix(rect(0, 0, 1000, 450))"#);
        assert!(s.run("lay_sheet(rect(0, 0, 500, 800))").unwrap_err().contains("the chunk ended with a sheet laid on the picture"));
        assert!(s.run("lay_sheet(rect(0, 0, 500, 800)) knife{width=60}:scrape({{600, 300}, {800, 300}}) lift_sheet()").unwrap_err().contains("a dry brush (b:dust)"));
        let fixed = s.canvas().unwrap().pixels().to_vec();
        run(&mut s, "knife{width=200}:scrape({{500, 280}, {500, 420}}, {pressure=0.5, angle=0})");
        assert_eq!(s.canvas().unwrap().pixels(), fixed);
        run(&mut s, "knife{width=10}:scrape({{500, 280}, {500, 420}}, {pressure=0.5, angle=0, edge=1})");
        assert_ne!(s.canvas().unwrap().pixels(), fixed);
        let log = s.program("stick");
        assert!(logged_paper(&log));
        let mut r = Session::replay(W).unwrap().with_paper(true).unwrap();
        for chunk in parse_program(&log) { r.run(&chunk).unwrap(); }
        assert_eq!(state_bytes(&r), state_bytes(&s));
    }
}
