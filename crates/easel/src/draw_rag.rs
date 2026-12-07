//! Rag in Lua (`rag{}`, `r:wipe`, `r:blot`, `r:dip`, `r:refold`) over `paint::rag`.

use crate::api::{S, check_keys, err, num, paint_mask_of, points, seed_of};
use crate::time::{self, Verb};
use mlua::{Lua, MetaMethod, Result, Table, UserData, UserDataFields, UserDataMethods, Value};
use paint::rag::{FULL, PAD_MM, Rag, RagPass, pace};
use std::cell::RefCell;
use std::rc::Rc;

const RAG_KEYS: &[&str] = &["width", "seed"];
const WIPE_KEYS: &[&str] = &["pressure", "angle", "passes", "refold", "seed"];
const BLOT_KEYS: &[&str] = &["pressure", "seed"];

fn no_canvas() -> mlua::Error { mlua::Error::runtime("no canvas yet: call canvas{} first") }

fn full_note(r: &Rag, strokes: Option<(usize, usize)>, verb: &str) -> String {
    match (strokes, r.soaked >= FULL) {
        (Some((full, n)), false) => format!("rag: the face in use is full: {full} of {n} strokes began on it and lifted almost nothing (load {:.2}). A refold (r:refold(), or refold= in the wipe) turns out a cleaner face.\n", r.load),
        (Some((full, n)), true) => format!("rag: the whole cloth is full: {full} of {n} strokes lifted almost nothing (load {:.2}, soaked {:.2}). rag() takes a fresh one.\n", r.load, r.soaked),
        (None, false) => format!("rag: the face in use was full when this {verb} began, so it lifted almost nothing (load {:.2}). r:refold() turns out a cleaner face.\n", r.load),
        (None, true) => format!("rag: the whole cloth is full, so this {verb} lifted almost nothing (load {:.2}, soaked {:.2}). rag() takes a fresh one.\n", r.load, r.soaked),
    }
}

pub struct RagU { rag: Rc<RefCell<Rag>>, st: S }

fn pressure_ok(p: f32) -> Result<f32> {
    if !p.is_finite() { err("pressure: want a number 0..1") } else { Ok(p.clamp(0.0, 1.0)) }
}

fn pressures(o: Option<&Table>) -> Result<Vec<f32>> {
    let Some(o) = o else { return Ok(vec![0.5]) };
    match o.get::<Value>("pressure")? {
        Value::Nil => Ok(vec![0.5]),
        Value::Integer(n) => Ok(vec![pressure_ok(n as f32)?]),
        Value::Number(n) => Ok(vec![pressure_ok(n as f32)?]),
        Value::Table(t) => {
            let v: Vec<f32> = t.sequence_values::<f32>().collect::<Result<_>>()?;
            if v.is_empty() { return err("pressure: a number 0..1 or a list of them along the path"); }
            v.into_iter().map(pressure_ok).collect()
        }
        o => err(format!("pressure: want a number or a list, got {}", o.type_name())),
    }
}

fn seed(st: &S, lua: &Lua, o: Option<&Table>) -> Result<u64> {
    match o { Some(o) => seed_of(st, o), None => seed_of(st, &lua.create_table()?) }
}

impl UserData for RagU {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("width", |_, r| Ok(r.rag.borrow().width));
        f.add_field_method_get("load", |_, r| Ok(r.rag.borrow().load));
        f.add_field_method_get("soaked", |_, r| Ok(r.rag.borrow().soaked));
        f.add_field_method_get("fold", |_, r| Ok(r.rag.borrow().fold));
        f.add_field_method_get("damp", |_, r| {
            let now = time::read("rag_now", || Ok(r.st.borrow().canvas.as_ref().map(|c| c.now_min())))?;
            let g = r.rag.borrow();
            Ok(now.map_or(g.damp, |n| g.damp_at(n)))
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::NewIndex, |_, _, (k, _): (Value, Value)| -> Result<()> {
            let k = k.to_string().unwrap_or_else(|_| "that".into());
            err(format!("a rag's {k} can't be set: the cloth changes only as it is used; r:refold() turns a cleaner part outward, rag() takes a fresh one"))
        });
        m.add_meta_method(MetaMethod::ToString, |_, r, ()| {
            let r = r.rag.borrow();
            Ok(format!("rag(width {:.0}, load {:.2})", r.width, r.load))
        });
        m.add_method("wipe", |lua, u, (a, o): (Value, Option<Table>)| {
            if let Some(o) = &o { check_keys(o, WIPE_KEYS, "wipe")?; }
            let pr = pressures(o.as_ref())?;
            match &a {
                Value::UserData(_) => {
                    let m = paint_mask_of(&u.st, &a)?;
                    let get = |k: &str| o.as_ref().map(|o| num(o, k)).transpose().map(Option::flatten);
                    if pr.len() != 1 { return err("wipe: over a mask, pressure is one number"); }
                    let (angle, passes) = (get("angle")?.unwrap_or(0.0), get("passes")?.unwrap_or(1.0));
                    if !angle.is_finite() { return err("wipe: angle is in radians"); }
                    if !(1.0..=20.0).contains(&passes) || passes.fract() != 0.0 { return err(format!("wipe: passes {passes}: a whole number 1..20")); }
                    let refold = match get("refold")? {
                        Some(l) if l.is_finite() => Some(l.clamp(0.0, 1.0)),
                        Some(_) => return err("wipe: refold is a load 0..1"),
                        None => None,
                    };
                    let pass = RagPass { pressure: pr[0], angle, passes: passes as u32, refold, seed: seed(&u.st, lua, o.as_ref())?, graded: u.st.borrow().tubes.calls_agree };
                    time::verb(&u.st, Verb::Pass, |s| {
                        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                        let (n, full) = c.rag_region(&mut u.rag.borrow_mut(), &m, &pass);
                        if c.rag_lift() && full > 0 { s.out.push_str(&full_note(&u.rag.borrow(), Some((full, n)), "wipe")); }
                        Ok(())
                    })
                }
                Value::Table(_) => {
                    if let Some(o) = &o {
                        for k in ["angle", "passes", "refold"] {
                            if o.contains_key(k)? { return err(format!("wipe: {k}= is for wiping a mask; along a path, give pressure= (and seed=)")); }
                        }
                    }
                    let pts = points(&a)?;
                    if pts.is_empty() || pts.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
                        return err("wipe: want points {{x, y}, ...} along the path");
                    }
                    let sd = seed(&u.st, lua, o.as_ref())?;
                    time::verb(&u.st, Verb::Marks, |s| {
                        let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                        let full = u.rag.borrow().load >= FULL;
                        c.rag_wipe(&mut u.rag.borrow_mut(), &pts, &pr, sd);
                        if c.rag_lift() && full { s.out.push_str(&full_note(&u.rag.borrow(), None, "wipe")); }
                        Ok(())
                    })
                }
                o => err(format!("wipe: want a mask or points, got {}; use r:wipe(rect(100,100,200,200)) or r:wipe(o:mask()) for a closed outline; an open outline uses o:below(), o:above() or o:band(10)", o.type_name())),
            }
        });
        m.add_method("blot", |lua, u, (x, y, o): (f32, f32, Option<Table>)| {
            if let Some(o) = &o { check_keys(o, BLOT_KEYS, "blot")?; }
            if !x.is_finite() || !y.is_finite() { return err("blot: x and y are canvas units"); }
            let pr = pressures(o.as_ref())?;
            if pr.len() != 1 { return err("blot: pressure is one number"); }
            let sd = seed(&u.st, lua, o.as_ref())?;
            time::verb(&u.st, Verb::Marks, |s| {
                let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                let full = u.rag.borrow().load >= FULL;
                c.rag_blot(&mut u.rag.borrow_mut(), x, y, pr[0], sd);
                if c.rag_lift() && full { s.out.push_str(&full_note(&u.rag.borrow(), None, "blot")); }
                Ok(())
            })
        });
        m.add_method("dip", |_, u, amount: Option<f32>| {
            let a = amount.unwrap_or(0.5);
            if !a.is_finite() { return err("dip: amount is 0..1"); }
            time::unmarked_verb(&u.st, Verb::Marks, |s| {
                let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
                let now = c.now_min();
                u.rag.borrow_mut().dip(a, now, c.tally_mut());
                Ok(())
            })
        });
        m.add_method("refold", |_, u, ()| {
            time::unmarked_verb(&u.st, Verb::Marks, |s| {
                u.rag.borrow_mut().refold(s.canvas.as_mut().ok_or_else(no_canvas)?.tally_mut());
                Ok(())
            })
        });
    }
}

pub fn has_rag(engine: u32) -> bool { engine >= 3 }

pub fn install(lua: &Lua, st: S) -> Result<()> {
    lua.globals().set("rag", lua.create_function(move |lua, o: Option<Table>| {
        if let Some(o) = &o { check_keys(o, RAG_KEYS, "rag")?; }
        let mmu = st.borrow().canvas.as_ref().ok_or_else(no_canvas)?.mm_per_unit();
        let width = match o.as_ref().map(|o| num(o, "width")).transpose()?.flatten() {
            Some(w) if w > 0.0 && w.is_finite() => w,
            Some(w) => return err(format!("rag: width {w}: want > 0 (canvas units)")),
            None => PAD_MM / mmu,
        };
        let rag = Rc::new(RefCell::new(Rag::new(width, seed(&st, lua, o.as_ref())?)));
        st.borrow_mut().rags.push(Rc::downgrade(&rag));
        crate::replay_checkpoint::hold_tools(&st);
        time::unmarked_verb(&st, Verb::Marks, |s| { s.canvas.as_mut().ok_or_else(no_canvas)?.tally_mut().secs += pace::FRESH; Ok(()) })?;
        Ok(RagU { rag, st: st.clone() })
    })?)
}

#[cfg(test)]
mod tests {
    use crate::session::Session;

    const W: usize = 240;
    const CANVAS: &str = r#"canvas{size=440, aspect=1.5, linen=15, seed=2, ground={{pile={{"lead white", 3}, {"yellow ochre", 1}}, um=40, apply="brush"}}}"#;
    fn run(s: &mut Session, src: &str) -> String { s.run(src).unwrap_or_else(|e| panic!("{src}: {e}")).out }

    #[test]
    fn rag_engine_gating_faint_mask_and_full_face_notes() {
        let mut tubes = paint::Palette::tube_box();
        tubes.engine = 2;
        let mut old = Session::with_box(W, tubes).unwrap();
        run(&mut old, CANVAS);
        assert_eq!(run(&mut old, r#"local n, keys, h = 0, {}, 0
for k in pairs(_G) do n = n + 1; keys[n] = tostring(k) end
for _, k in ipairs(keys) do for i = 1, #k do h = (h * 31 + k:byte(i)) % 4294967296 end end
print(n, h, type(rag))"#).trim(), "69\t602616302\tnil");
        let mut new = Session::new(W).unwrap();
        run(&mut new, CANVAS);
        assert_eq!(run(&mut new, "print(type(rag))").trim(), "function");

        let lift = |scale: f32| {
            let mut s = Session::with_box(W, crate::session::box_for(None).unwrap()).unwrap();
            run(&mut s, CANVAS);
            let lum = |s: &Session| {
                let c = s.canvas().unwrap();
                let (f, seen) = (c.window(), c.seen());
                let px: Vec<f32> = (0..f.w * f.h).filter(|i| (130.0..270.0).contains(&((i % f.w) as f32 / f.scale)) && (130.0..270.0).contains(&((i / f.w) as f32 / f.scale))).map(|i| seen[i][1]).collect();
                px.iter().sum::<f32>() / px.len() as f32
            };
            run(&mut s, r#"work(rect(50, 50, 350, 350), {hand="broad", pile=pile{{"bone black", 1}, medium=0.5}, coverage=0.6, fill=true, seed=1})"#);
            let before = lum(&s);
            run(&mut s, &format!("r = rag{{width=60, seed=3}}; r:wipe(rect(100, 100, 300, 300):map(function(v) return {scale} * v end), {{pressure=0.6, seed=4}})"));
            lum(&s) - before
        };
        let (full, faint) = (lift(1.0), lift(0.25));
        assert!(full > 0.0 && (0.1..0.5).contains(&(faint / full)));

        let src = r#"work(rect(0, 0, 1000, 600), {hand="broad", pile=pile{{"bone black", 1}}, coverage=2, fill=true, seed=1})
r = rag{width=30}
r:wipe(rect(0, 0, 1000, 600), {pressure=0.6})
r:wipe({{100, 300}, {900, 300}})"#;
        let mut tubes = paint::Palette::tube_box();
        tubes.engine = paint::engine7::ENGINE;
        let mut old7 = Session::with_box(W, tubes.clone()).unwrap();
        run(&mut old7, CANVAS);
        assert!(!run(&mut old7, src).contains("rag:"));
        tubes.rag_lift = true;
        let mut lift_s = Session::with_box(W, tubes).unwrap();
        run(&mut lift_s, CANVAS);
        let out = run(&mut lift_s, &format!("{src}\nlocal load = r.load; r:blot(500, 300); assert(r.load == load)"));
        assert!(out.contains("rag: the face in use is full: ") && out.contains("when this wipe began") && out.contains("when this blot began"), "{out}");
    }
}
