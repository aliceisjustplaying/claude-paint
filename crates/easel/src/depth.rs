//! Depth queries and pass restrictions (`visible=`, `behind=`, `at=`) against a world view.

use crate::api::{S, check_keys, err, mask_of, num, paint_mask, paint_mask_of, wrap};
use crate::world::{SpotU, ViewU};
use mlua::{Result, Table, UserDataMethods, Value};
use paint::Mask;
use paint::scene::{Depths, LayerDepth, Thing, World};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
enum Pick { Sky, Ground, Water, Body(usize), Layer(usize), Bodies, Layers }

#[derive(Clone, Debug)]
pub struct Sel(Vec<Pick>);

impl Sel {
    fn has(&self, t: Thing) -> bool {
        self.0.iter().any(|p| matches!(
            (p, t),
            (Pick::Sky, Thing::Sky) | (Pick::Ground, Thing::Ground) | (Pick::Water, Thing::Water) | (Pick::Bodies, Thing::Body(_)) | (Pick::Layers, Thing::Layer(_))
        ) || matches!((p, t), (Pick::Body(a), Thing::Body(b)) | (Pick::Layer(a), Thing::Layer(b)) if a == &b))
    }
    fn bodies(&self) -> impl Fn(usize) -> bool + Sync + '_ { move |b| self.has(Thing::Body(b)) }
}

fn pick(w: &World, v: &Value, out: &mut Vec<Pick>) -> Result<()> {
    match v {
        Value::Integer(n) => {
            let n = *n as usize;
            if n == 0 || n > w.bodies.len() { return err(format!("body {n}: this world has bodies 1 to {}", w.bodies.len())); }
            out.push(Pick::Body(n - 1));
        }
        Value::Number(n) if n.fract() == 0.0 => return pick(w, &Value::Integer(*n as i64), out),
        Value::String(s) => {
            let s = s.to_str()?.to_string();
            let p = match s.as_str() {
                "sky" => Pick::Sky,
                "ground" | "land" => Pick::Ground,
                "water" => Pick::Water,
                "surface" => { out.push(Pick::Ground); Pick::Water }
                "bodies" => Pick::Bodies,
                "layers" => Pick::Layers,
                name => match w.layer_named(name) {
                    Some(i) => Pick::Layer(i),
                    None => {
                        let names: Vec<&str> = w.layers.iter().map(|l| l.name.as_str()).collect();
                        return err(format!(
                            "no layer {name:?} in this view's world (layers: {}; also \"ground\", \"water\", \"surface\", \"sky\", \"bodies\", \"layers\" or a body number). Register it with w = w:layer({name:?}, mask, depth), then v = w:view()",
                            if names.is_empty() { "none".to_string() } else { names.join(", ") }
                        ));
                    }
                },
            };
            out.push(p);
        }
        Value::Table(t) => for x in t.sequence_values::<Value>() { pick(w, &x?, out)?; },
        o => return err(format!("want a body number, a layer name, \"ground\", \"water\", \"sky\" or a list, got {}", o.type_name())),
    }
    Ok(())
}

fn split_masks(v: &Value, masks: &mut Vec<Rc<Mask>>, names: &mut Vec<Value>) -> Result<()> {
    match v {
        Value::Table(t) => for x in t.sequence_values::<Value>() { split_masks(&x?, masks, names)?; },
        x if mask_of(x).is_ok() => masks.push(mask_of(x)?),
        x => names.push(x.clone()),
    }
    Ok(())
}

fn picks_of(w: &World, names: &[Value]) -> Result<Sel> {
    let mut out = Vec::new();
    for x in names { pick(w, x, &mut out)?; }
    Ok(Sel(out))
}

fn visible_of(w: &World, d: &Depths, v: &Value, normalize: impl Fn(Rc<Mask>) -> Rc<Mask>) -> Result<Mask> {
    let (mut masks, mut names) = (Vec::new(), Vec::new());
    split_masks(v, &mut masks, &mut names)?;
    let s = picks_of(w, &names)?;
    let mut out = d.visible(&|t| s.has(t));
    for m in masks {
        let m = normalize(m);
        out = out.invert().mul(&(*m).clone().invert()).invert();
    }
    Ok(out)
}

fn behind_of(st: &S, w: &World, d: &Depths, v: &Value, mut out: Mask) -> Result<Mask> {
    let (masks, names): (Vec<Value>, Vec<Value>) = match v {
        Value::Table(t) => t.sequence_values::<Value>().collect::<Result<Vec<_>>>()?.into_iter().partition(|x| mask_of(x).is_ok()),
        x if mask_of(x).is_ok() => (vec![x.clone()], vec![]),
        x => (vec![], vec![x.clone()]),
    };
    for x in &masks { out = out.subtract(&*paint_mask_of(st, x)?); }
    if !names.is_empty() {
        for p in picks_of(w, &names)?.0 {
            let one = Sel(vec![p]);
            out = out.mul(&d.behind(&|t| one.has(t)));
        }
    }
    Ok(out)
}

fn front_of(st: &S, w: &World, d: &Depths, v: &Value) -> Result<Mask> {
    let (mut masks, mut names) = (Vec::new(), Vec::new());
    split_masks(v, &mut masks, &mut names)?;
    let s = picks_of(w, &names)?;
    let mut front = d.front(&|t| s.has(t));
    if !masks.is_empty() {
        let mut over = Mask::empty(crate::api::frame(st)?);
        for m in masks { over = over.invert().mul(&(*paint_mask(st, m)).clone().invert()).invert(); }
        let hidden = d.visible(&|t| s.has(t)).mul(&over);
        for (f, h) in front.data.iter_mut().zip(&hidden.data) { *f += h; }
    }
    Ok(front)
}

fn agreeing(lua: &mlua::Lua) -> Option<S> {
    lua.app_data_ref::<S>().map(|s| s.clone()).filter(|s| s.borrow().tubes.calls_agree)
}

fn sel_of(w: &World, v: &Value) -> Result<Sel> { picks_of(w, std::slice::from_ref(v)) }

fn meters(w: &World, v: &Value) -> Result<f32> {
    match v {
        Value::Integer(n) => Ok(*n as f32),
        Value::Number(n) => Ok(*n as f32),
        Value::UserData(u) => Ok(u.borrow::<SpotU>()?.0.at[2]),
        Value::Table(t) => {
            let (x, y): (f32, f32) = (t.get(1)?, t.get(2)?);
            w.to_ground(x, y).map(|p| p[2]).ok_or_else(|| mlua::Error::runtime(format!("({x}, {y}) is not on the ground (sky or outside the view): give a depth in meters or a spot")))
        }
        o => err(format!("want a depth: meters, a spot, or a canvas point {{x, y}} on the ground, got {}", o.type_name())),
    }
}

pub(crate) fn layer_depth(w: &World, v: &Value) -> Result<LayerDepth> {
    match v {
        Value::String(s) if &*s.to_str()? == "ground" => Ok(LayerDepth::Ground),
        v => meters(w, v).map(LayerDepth::At),
    }
}

pub fn view_methods<M: UserDataMethods<ViewU>>(m: &mut M) {
    m.add_method("visible", |_, v, x: Value| Ok(wrap(visible_of(&v.0.world, v.0.view.depths(), &x, |m| m)?)));
    m.add_method("front", |lua, v, x: Value| {
        if let Some(st) = agreeing(lua) { return Ok(wrap(front_of(&st, &v.0.world, v.0.view.depths(), &x)?)); }
        let s = sel_of(&v.0.world, &x)?;
        Ok(wrap(v.0.view.depths().front(&|t| s.has(t))))
    });
    m.add_method("behind", |lua, v, x: Value| {
        if let Some(st) = agreeing(lua) {
            return Ok(wrap(behind_of(&st, &v.0.world, v.0.view.depths(), &x, Mask::full(crate::api::frame(&st)?))?));
        }
        let s = sel_of(&v.0.world, &x)?;
        Ok(wrap(v.0.view.depths().behind(&|t| s.has(t))))
    });
    m.add_method("at_depth", |_, v, z: Value| Ok(wrap(v.0.view.depths().at_depth(meters(&v.0.world, &z)?))));
    m.add_method("between", |_, v, (a, b): (Value, Value)| Ok(wrap(v.0.view.depths().between(meters(&v.0.world, &a)?, meters(&v.0.world, &b)?))));
    m.add_method("seen", |lua, v, (x, y): (f32, f32)| {
        let out = lua.create_table()?;
        for (i, (th, d, share)) in v.0.view.depths().seen_at(x, y).into_iter().enumerate() {
            let t = lua.create_table()?;
            match th {
                Thing::Sky => t.set("what", "sky")?,
                Thing::Ground => t.set("what", "ground")?,
                Thing::Water => t.set("what", "water")?,
                Thing::Body(b) => { t.set("what", "body")?; t.set("body", b + 1)?; }
                Thing::Layer(l) => { t.set("what", "layer")?; t.set("layer", v.0.world.layers[l].name.clone())?; }
            }
            t.set("depth", (d.is_finite() && d < f32::MAX).then_some(d))?;
            t.set("share", share)?;
            out.raw_set(i + 1, t)?;
        }
        Ok(out)
    });
    m.add_method("layers", |_, v, ()| Ok(v.0.world.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>()));
    m.add_method("cast_shadow", |_, v, o: Option<Table>| {
        let (soft, from) = match &o {
            Some(o) => { check_keys(o, &["soft", "from"], "cast_shadow")?; (num(o, "soft")?.unwrap_or(1.0), o.get::<Value>("from")?) }
            None => (1.0, Value::Nil),
        };
        let s = if from.is_nil() { Sel(vec![Pick::Bodies]) } else { sel_of(&v.0.world, &from)? };
        Ok(wrap(v.0.view.soft_shadows(soft, &s.bodies())))
    });
    m.add_method("contact_shadow", |_, v, o: Option<Table>| {
        let (reach, from) = match &o {
            Some(o) => { check_keys(o, &["reach", "from"], "contact_shadow")?; (num(o, "reach")?.unwrap_or(0.4), o.get::<Value>("from")?) }
            None => (0.4, Value::Nil),
        };
        let s = if from.is_nil() { Sel(vec![Pick::Bodies]) } else { sel_of(&v.0.world, &from)? };
        Ok(wrap(v.0.view.occlusion(reach, &s.bodies())))
    });
}

pub type Restricted = (Option<Rc<Mask>>, Option<Arc<Mask>>);

pub fn restrict(st: &S, o: &Table, m: Option<Rc<Mask>>) -> Result<Restricted> {
    let (vis, beh, at) = (o.get::<Value>("visible")?, o.get::<Value>("behind")?, o.get::<Value>("at")?);
    if vis.is_nil() && beh.is_nil() && at.is_nil() { return Ok((m, None)); }
    let view = match o.get::<Value>("view")? {
        Value::Nil => st.borrow().view.clone().ok_or_else(|| mlua::Error::runtime("visible=, behind= and at= need a world view: v = w:view() first (the last view made is used), or pass view=v"))?,
        Value::UserData(u) => u.borrow::<ViewU>()?.clone(),
        o => return err(format!("view: want a view (w:view()), got {}", o.type_name())),
    };
    let mut out = Mask::full(crate::api::frame(st)?);
    let (w, d) = (&view.0.world, view.0.view.depths());
    if !vis.is_nil() { out = out.mul(&visible_of(w, d, &vis, |m| paint_mask(st, m))?); }
    if !beh.is_nil() { out = behind_of(st, w, d, &beh, out)?; }
    if !at.is_nil() { out = out.mul(&d.at_depth(meters(w, &at)?)); }
    if st.borrow().tubes.engine >= 9 { out = out.map(|v| v.clamp(0.0, 1.0)); }
    let seed = match m { Some(m) => (*m).clone().mul(&out), None => out.clone() };
    Ok((Some(Rc::new(seed)), Some(Arc::new(out))))
}

pub fn restrict_mask(st: &S, o: &Table, m: Rc<Mask>) -> Result<(Rc<Mask>, Option<Arc<Mask>>)> {
    let (m, l) = restrict(st, o, Some(m))?;
    Ok((m.expect("a mask in, a mask out"), l))
}

pub(crate) fn layer_args(w: &World, name: &Value, mask: &Value, depth: &Value) -> Result<(String, Mask, LayerDepth)> {
    let Value::String(s) = name else { return err(format!("layer(name, mask, depth): name is a string, got {}", name.type_name())) };
    let name = s.to_str()?.to_string();
    if matches!(name.as_str(), "sky" | "ground" | "land" | "water" | "surface" | "bodies" | "layers") {
        return err(format!("layer name {name:?} is taken (it names a part of the world)"));
    }
    Ok((name, (*mask_of(mask)?).clone(), layer_depth(w, depth)?))
}

#[cfg(test)]
mod tests {
    use crate::session::{Session, box_for};

    #[test]
    fn view_queries_pick_as_passes_do() {
        for agree in [false, true] {
            let mut tubes = box_for(None).unwrap();
            tubes.calls_agree = agree;
            let mut s = Session::with_box(64, tubes).unwrap();
            s.run(r#"canvas{size=100, aspect=1, linen=15, seed=1, ground={{pile={{"lead white", 1}}, um=40, apply="knife"}}}"#).unwrap();
            let out = s.run(r#"local half = function(m) return m:map(function(v) return 0.5 * v end) end
w = world{horizon=250}:layer("near", half(rect(0, 0, 600, 1000)), 5):layer("far", half(rect(400, 0, 1000, 1000)), 10)
v = w:view()
print(v:behind({"near", "far"}):at(500, 100), v:behind("near"):at(500, 100) * v:behind("far"):at(500, 100))"#).unwrap().out;
            let got: Vec<f32> = out.lines().last().unwrap().split_whitespace().map(|v| v.parse().unwrap()).collect();
            assert!((got[0] - if agree { got[1] } else { 0.25 }).abs() < 1e-3);
            let masks = s.run(r#"local m = rect(0, 0, 200, 1000)
print(v:behind(m):at(100, 100), v:behind({"near", m}):at(100, 100), v:front(m):at(100, 100), v:front({"near", m}):at(100, 100), v:front("near"):at(100, 100))"#);
            match masks {
                Ok(r) => {
                    assert!(agree);
                    let got: Vec<f32> = r.out.lines().last().unwrap().split_whitespace().map(|v| v.parse().unwrap()).collect();
                    assert!(got[0].abs() < 1e-3 && got[1].abs() < 1e-3 && got[2].abs() < 1e-3 && (got[3] - 0.5).abs() < 1e-3 && got[4].abs() < 1e-3);
                }
                Err(e) => assert!(!agree, "{e}"),
            }
        }
    }
}
