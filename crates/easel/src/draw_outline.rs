//! Drawn outlines and skeleton-grown silhouettes in Lua (`outline{}`, `body_of{}`).

use crate::api::{S, check_keys, err, frame, mask_of, num, points, seed_of, wrap};
use mlua::{AnyUserData, Lua, MetaMethod, ObjectLike, Result, Table, UserData, UserDataFields, UserDataMethods, Value};
use paint::outline::{Bone, Character, Outline, hand_scale};
use std::rc::Rc;

#[derive(Clone)]
pub struct OutlineU { o: Rc<Outline>, st: S }

pub(crate) fn outline_path(v: &AnyUserData) -> Option<(Vec<(f32, f32)>, bool)> {
    let o = v.borrow::<OutlineU>().ok()?;
    let l = o.o.lines.first()?;
    Some((l.pts.clone(), l.closed))
}

pub(crate) fn outline_corners(v: &AnyUserData) -> Option<Vec<(f32, f32)>> {
    let o = v.borrow::<OutlineU>().ok()?;
    let l = o.o.lines.first()?;
    Some(l.corners.iter().filter_map(|&i| l.pts.get(i).copied()).collect())
}

fn pts_table(lua: &Lua, pts: &[(f32, f32)]) -> Result<Table> {
    let t = lua.create_table_with_capacity(pts.len(), 0)?;
    for (i, p) in pts.iter().enumerate() { t.raw_set(i + 1, lua.create_sequence_from([p.0, p.1])?)?; }
    Ok(t)
}

const CHARS: &str = "firm, searching, broken, soft";
const MIN_SIZE: f32 = 1.0;
const MIN_LOBE: f32 = 0.5;
const OUTLINE_KEYS: &[&str] = &["pts", "corners", "corner_angle", "closed", "open", "char", "seed", "size", "amount", "lobe", "edge"];
const BODY_KEYS: &[&str] = &["spine", "widths", "limbs", "blend", "char", "seed", "size", "amount", "lobe", "edge"];
const PAINT_KEYS: &[&str] = &["pressure", "shake", "clip", "dip", "every", "ramps"];

fn character(o: &Table, pts: &[(f32, f32)], default: &str) -> Result<(Character, f32)> {
    let name: String = o.get::<Option<String>>("char")?.unwrap_or_else(|| default.into());
    let mut ch = Character::named(&name).ok_or_else(|| mlua::Error::runtime(format!("char {name:?}: one of {CHARS}")))?;
    let scale = match num(o, "size")? {
        Some(s) if s >= MIN_SIZE => s,
        Some(s) => return err(format!("size {s}: want at least {MIN_SIZE} (the hand's scale in units)")),
        None => {
            let (x0, y0, x1, y1) = pts.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
            hand_scale((x1 - x0).hypot(y1 - y0))
        }
    };
    if let Some(l) = num(o, "lobe")? {
        if l <= 0.0 { ch.lobe = 0.0; }
        else if !(l >= MIN_LOBE) { return err(format!("lobe {l}: want 0 (none) or at least {MIN_LOBE} units")); }
        else { ch.lobe = l / scale; if ch.lobe_height == 0.0 { ch.lobe_height = 0.35; } }
    }
    if let Some(e) = num(o, "edge")? {
        ch.edge = e.max(0.0) / scale;
        if ch.edge_var == 0.0 { ch.edge_var = 0.5; }
    }
    if let Some(k) = num(o, "amount")? { ch = ch.amount(k); }
    Ok((ch, scale))
}

fn closed_of(o: &Table, n: usize) -> Result<bool> {
    Ok(match (o.get::<Option<bool>>("closed")?, o.get::<Option<bool>>("open")?) {
        (Some(c), _) => c,
        (None, Some(op)) => !op,
        (None, None) => n >= 3,
    })
}

fn marked_points(o: &Table) -> Result<(Vec<(f32, f32)>, Vec<bool>)> {
    let src: Table = match o.get::<Value>("pts")? {
        Value::Table(t) => t,
        Value::Nil => o.clone(),
        v => return err(format!("outline pts: want {{{{x, y}}, ...}}, got {}", v.type_name())),
    };
    let (mut pts, mut marks, mut any_mark) = (Vec::new(), Vec::new(), false);
    match src.get::<Value>(1)? {
        Value::Table(_) => for p in src.sequence_values::<Table>() {
            let p = p?;
            pts.push((p.get::<f32>(1)?, p.get::<f32>(2)?));
            let m = match p.get::<Value>(3)? {
                Value::Nil => false,
                Value::Boolean(b) => { any_mark = true; b }
                Value::String(s) => { any_mark = true; s.to_str()?.starts_with('c') }
                v => return err(format!("outline point {}: a third element marks a corner (\"c\" or true), got {}", pts.len(), v.type_name())),
            };
            marks.push(m);
        },
        Value::Nil => return err("outline: needs points, e.g. outline{{100,200}, {150,180,\"c\"}, {200,220}, char=\"firm\"}"),
        _ => pts = points(&Value::Table(src))?,
    }
    let n = pts.len();
    let corners = match o.get::<Value>("corners")? {
        Value::Nil if any_mark => marks,
        Value::Nil => paint::outline::auto_corners(&pts, closed_of(o, n)?, num(o, "corner_angle")?.unwrap_or(60.0)),
        Value::Boolean(b) => vec![b; n],
        Value::Table(t) => {
            let mut c = vec![false; n];
            for i in t.sequence_values::<usize>() {
                let i = i?;
                if i == 0 || i > n { return err(format!("corners: index {i} out of 1..{n}")); }
                c[i - 1] = true;
            }
            c
        }
        v => return err(format!("corners: a list of point indices, true or false, got {}", v.type_name())),
    };
    Ok((pts, corners))
}

fn widths_of(v: Value, n: usize, what: &str) -> Result<Vec<f32>> {
    let w: Vec<f32> = match v {
        Value::Table(t) => t.sequence_values::<f32>().collect::<Result<_>>()?,
        Value::Number(x) => vec![x as f32; n],
        Value::Integer(x) => vec![x as f32; n],
        Value::Nil => return err(format!("{what}: needs widths (one per point, or one number)")),
        v => return err(format!("{what} widths: got {}", v.type_name())),
    };
    if w.len() != n { return err(format!("{what}: {} widths for {n} points", w.len())); }
    if w.iter().any(|&x| x.is_nan() || x <= 0.0) { return err(format!("{what}: widths must be > 0")); }
    Ok(w)
}

fn outline(st: &S, o: Table) -> Result<OutlineU> {
    check_keys(&o, OUTLINE_KEYS, "outline")?;
    let (pts, corners) = marked_points(&o)?;
    if pts.len() < 2 { return err("outline: needs at least two points"); }
    let (ch, scale) = character(&o, &pts, "firm")?;
    Ok(OutlineU { o: Rc::new(Outline::draw(&pts, &corners, closed_of(&o, pts.len())?, ch, seed_of(st, &o)?, Some(scale))), st: st.clone() })
}

fn body_of(st: &S, o: Table) -> Result<OutlineU> {
    check_keys(&o, BODY_KEYS, "body_of")?;
    let spine = points(&o.get::<Value>("spine")?)?;
    if spine.is_empty() { return err("body_of: needs spine={{x, y}, ...} (one point is a blob)"); }
    let mut bones = vec![Bone { widths: widths_of(o.get("widths")?, spine.len(), "body_of spine")?, pts: spine }];
    if let Some(ls) = o.get::<Option<Table>>("limbs")? {
        for (k, l) in ls.sequence_values::<Table>().enumerate() {
            let l = l?;
            let pts = match l.get::<Value>("pts")? { Value::Nil => points(&Value::Table(l.clone()))?, v => points(&v)? };
            if pts.len() < 2 { return err(format!("body_of limb {}: needs at least two points", k + 1)); }
            let wv = match l.get::<Value>("widths")? { Value::Nil => l.get::<Value>("width")?, v => v };
            if wv.is_nil() { return err(format!("body_of limb {}: needs widths={{...}} or width=", k + 1)); }
            bones.push(Bone { widths: widths_of(wv, pts.len(), "body_of limb")?, pts });
        }
    }
    let all: Vec<_> = bones.iter().flat_map(|b| b.pts.iter().zip(&b.widths).flat_map(|(p, w)| [(p.0 - w * 0.5, p.1 - w * 0.5), (p.0 + w * 0.5, p.1 + w * 0.5)])).collect();
    let (ch, scale) = character(&o, &all, "soft")?;
    let blend = num(&o, "blend")?.unwrap_or(0.8).max(0.0);
    Ok(OutlineU { o: Rc::new(Outline::body(&bones, blend, ch, seed_of(st, &o)?, Some(scale), st.borrow().tubes.limbs_join_nearest)), st: st.clone() })
}

impl UserData for OutlineU {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("scale", |_, o| Ok(o.o.scale));
        f.add_field_method_get("closed", |_, o| Ok(o.o.lines.first().is_some_and(|l| l.closed)));
        f.add_field_method_get("ramps", |_, o| Ok(vec![o.o.ch.ramps.0, o.o.ch.ramps.1]));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        for op in [MetaMethod::Add, MetaMethod::Sub, MetaMethod::Mul] {
            m.add_meta_function(op, |_, _: (Value, Value)| -> Result<()> {
                err("outline arithmetic needs masks: use o:mask() - other:mask() for closed outlines; open outlines use o:below(), o:above() or o:band(10)")
            });
        }
        m.add_method("mask", |_, o, ()| {
            if o.o.is_open() { return err("outline:mask(): this line is open; use :below() or :above() (or closed=true)"); }
            Ok(wrap(o.o.mask(frame(&o.st)?)))
        });
        m.add_method("below", |_, o, bottom: Option<f32>| { let f = frame(&o.st)?; Ok(wrap(o.o.below(f, bottom.unwrap_or(f.height() + 1.0)))) });
        m.add_method("above", |_, o, ()| Ok(wrap(o.o.above(frame(&o.st)?))));
        m.add_method("band", |_, o, (w, taper): (f32, Option<f32>)| {
            if w.is_nan() || w <= 0.0 { return err("band(width): want > 0"); }
            Ok(wrap(o.o.band(frame(&o.st)?, w, taper.unwrap_or(0.0).clamp(0.0, 1.0))))
        });
        m.add_method("inset", |_, o, (d, k): (f32, Option<f32>)| Ok(OutlineU { o: Rc::new(o.o.offset(-d, k.unwrap_or(0.4))), st: o.st.clone() }));
        m.add_method("offset", |_, o, (d, k): (f32, Option<f32>)| Ok(OutlineU { o: Rc::new(o.o.offset(d, k.unwrap_or(0.4))), st: o.st.clone() }));
        m.add_method("path", |lua, o, i: Option<usize>| {
            let l = o.o.lines.get(i.unwrap_or(1).saturating_sub(1)).ok_or_else(|| mlua::Error::runtime(format!("path: this outline has {} line(s)", o.o.lines.len())))?;
            pts_table(lua, &l.pts)
        });
        m.add_method("paths", |lua, o, ()| {
            let t = lua.create_table()?;
            for (i, l) in o.o.lines.iter().enumerate() { t.raw_set(i + 1, pts_table(lua, &l.pts)?)?; }
            Ok(t)
        });
        m.add_method("corners", |lua, o, ()| {
            let t = lua.create_table()?;
            if let Some(l) = o.o.lines.first() {
                for (i, &c) in l.corners.iter().enumerate() { t.raw_set(i + 1, lua.create_sequence_from([l.pts[c].0, l.pts[c].1])?)?; }
            }
            Ok(t)
        });
        m.add_method("strokes", |lua, o, ()| {
            let t = lua.create_table()?;
            for (i, s) in o.o.strokes.iter().enumerate() {
                let st = lua.create_table()?;
                st.set("pts", pts_table(lua, &s.pts)?)?;
                st.set("pressure", lua.create_sequence_from(s.pressure.iter().copied())?)?;
                t.raw_set(i + 1, st)?;
            }
            Ok(t)
        });
        m.add_method("length", |_, o, ()| Ok(o.o.length()));
        m.add_method("at", |_, o, t: f32| {
            let (p, tg, n) = o.o.at(t).ok_or_else(|| mlua::Error::runtime("at: empty outline"))?;
            Ok((p.0, p.1, tg.0, tg.1, n.0, n.1))
        });
        m.add_method("paint", |lua, o, (b, opts): (AnyUserData, Option<Table>)| {
            let opts = opts.unwrap_or(lua.create_table()?);
            check_keys(&opts, PAINT_KEYS, "outline:paint")?;
            let (pk, shake) = (num(&opts, "pressure")?.unwrap_or(1.0), num(&opts, "shake")?.unwrap_or(0.3));
            let clip = match opts.get::<Value>("clip")? { Value::Nil => None, v => { mask_of(&v)?; Some(v) } };
            let (ramps, dip, every) = (opts.get::<Option<Table>>("ramps")?, opts.get::<Option<Table>>("dip")?, opts.get::<Option<usize>>("every")?.unwrap_or(3).max(1));
            let mut n = 0;
            for g in o.o.gestures(pk, shake) {
                if let Some(d) = &dip && n % every == 0 {
                    b.call_method::<()>("load", (d.get::<Value>(1)?, d.get::<Option<f32>>(2)?.unwrap_or(0.6)))?;
                }
                let so = lua.create_table()?;
                so.set("pressure", lua.create_sequence_from([g.pressure.0, g.pressure.1])?)?;
                match &ramps {
                    Some(r) => so.set("ramps", r.clone())?,
                    None => so.set("ramps", lua.create_sequence_from([g.attack, g.release])?)?,
                }
                so.set("swell", lua.create_sequence_from(g.swell.iter().copied())?)?;
                so.set("shake", g.shake)?;
                if let Some(c) = &clip { so.set("clip", c.clone())?; }
                b.call_method::<()>("stroke", (pts_table(lua, &g.pts)?, so))?;
                n += 1;
            }
            Ok(n)
        });
        m.add_meta_method(MetaMethod::ToString, |_, o, ()| {
            let l = &o.o.lines;
            Ok(format!(
                "outline({} line(s), {}, length {:.0}, {} strokes, {} corners, scale {:.0})",
                l.len(), if l.first().is_some_and(|l| l.closed) { "closed" } else { "open" },
                o.o.length(), o.o.strokes.len(), l.iter().map(|l| l.corners.len()).sum::<usize>(), o.o.scale
            ))
        });
    }
}

pub fn install(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let s1 = st.clone();
    g.set("outline", lua.create_function(move |_, o: Table| outline(&s1, o))?)?;
    g.set("body_of", lua.create_function(move |_, o: Table| body_of(&st, o))?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::session::{Session, box_for};

    const CANVAS: &str = r#"canvas{size=400, aspect=1, linen=15, seed=7, ground={{pile={{"lead white",3},{"yellow ochre",1}}, um=120, apply="knife"}}}"#;
    const TREE: &str = r#"m = body_of{spine={{500,960},{500,260}}, widths={60,30},
  limbs={{pts={{500,640},{700,500},{800,470}}, widths={24,16,12}}, {pts={{700,500},{730,400},{750,320}}, widths={12,9,6}}, {pts={{540,800},{640,760}}, widths={14,10}}, {pts={{460,400},{360,360}}, widths={14,10}}}, amount=0}:mask()
local bar = 0
for x = 540, 640, 4 do for y = 490, 510, 2 do bar = math.max(bar, m:at(x, y)) end end
print(string.format("%.2f %.2f %.2f", bar, m:at(530, 800), m:at(474, 400)))"#;

    fn covered(s: &mut Session) -> Vec<f32> { s.run(TREE).unwrap().out.split_whitespace().map(|v| v.parse().unwrap()).collect() }

    #[test]
    fn body_of_joins_a_limb_to_the_nearest_limb() {
        let mut s = Session::with_box(320, box_for(None).unwrap()).unwrap();
        s.run(CANVAS).unwrap();
        let [bar, near, far] = covered(&mut s)[..] else { panic!() };
        assert!(bar < 0.05 && near > 0.5 && far < 0.05);
        let path = std::env::temp_dir().join(format!("easel-limbs-{}.ckpt", std::process::id()));
        let program = s.program("painting");
        crate::save::write(&s, &program, &path).unwrap();
        let mut restored = crate::save::read(&path).unwrap().session;
        let _ = std::fs::remove_file(&path);
        assert!(covered(&mut restored)[0] < 0.05);
        let mut old = Session::replay_with(320, box_for(Some("--@ engine 7\n")).unwrap()).unwrap();
        old.run(CANVAS).unwrap();
        let [bar, _, far] = covered(&mut old)[..] else { panic!() };
        assert!(bar > 0.5 && far > 0.5);
    }
}
