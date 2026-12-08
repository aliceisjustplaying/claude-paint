//! Solids (`body.*`, `terrain{}`) and lit depth buffers (`form{}`) in Lua.

use crate::api::{FromLuaValue, S, check_keys, err, frame, num, pair, wrap};
use mlua::{Lua, MetaMethod, Result, Table, UserData, UserDataMethods, Value};
use paint::form::{Sample, V3, aerial};
use paint::{Form, Light, Mask, Relief, Sdf, Shade, Solid};
use std::sync::Arc;

#[derive(Clone)]
pub enum SolidU { Body(Arc<Sdf>), Relief(Arc<ReliefGrid>) }

pub struct ReliefGrid { area: [f32; 4], step: f32, nx: usize, ny: usize, z: Vec<f32>, facet: u16 }

impl ReliefGrid {
    fn get(&self, x: f32, y: f32) -> Option<(f32, u16)> {
        let (fx, fy) = ((x - self.area[0]) / self.step, (y - self.area[1]) / self.step);
        if fx < 0.0 || fy < 0.0 || fx > (self.nx - 1) as f32 || fy > (self.ny - 1) as f32 { return None; }
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let at = |a: usize, b: usize| self.z[b * self.nx + a];
        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        if a.is_nan() || b.is_nan() || c.is_nan() || d.is_nan() {
            let n = at(if tx < 0.5 { i } else { i + 1 }, if ty < 0.5 { j } else { j + 1 });
            return (!n.is_nan()).then_some((n, self.facet));
        }
        Some(((a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty, self.facet))
    }
}

fn softness(soft: Option<f32>, what: &str) -> Result<f32> {
    match soft.unwrap_or(0.12) {
        s if s.is_finite() && s >= 0.0 => Ok(s),
        s => err(format!("{what}: soft must be a finite width of 0 or more, got {s}")),
    }
}

pub(crate) fn v3(v: &Value, what: &str) -> Result<V3> {
    match v {
        Value::Table(t) => Ok([t.get(1)?, t.get(2)?, t.get::<Option<f32>>(3)?.unwrap_or(0.0)]),
        _ => err(format!("{what}: want {{x, y, z}}")),
    }
}

fn body_of(v: &Value) -> Result<Arc<Sdf>> {
    match v {
        Value::UserData(u) => match &*u.borrow::<SolidU>()? {
            SolidU::Body(b) => Ok(b.clone()),
            _ => err("want a body (body.ellipsoid, body.block); terrain doesn't combine"),
        },
        o => err(format!("want a body, got {}", o.type_name())),
    }
}

pub(crate) fn solid_of(v: &Value) -> Result<SolidU> {
    match v {
        Value::UserData(u) => Ok(u.borrow::<SolidU>()?.clone()),
        o => err(format!("want a solid (body.ellipsoid, body.block, terrain{{}}), got {}", o.type_name())),
    }
}

fn body_of_self(s: &SolidU) -> Result<Arc<Sdf>> {
    match s { SolidU::Body(b) => Ok(b.clone()), _ => err("only bodies turn, cut, weather and combine (not terrain)") }
}

fn solid_bounds(s: &SolidU) -> [f32; 4] {
    match s { SolidU::Body(b) => (**b).bounds(), SolidU::Relief(g) => g.area }
}

impl UserData for SolidU {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("turn", |_, s, (c, yaw, pitch, roll): (Value, f32, Option<f32>, Option<f32>)| {
            Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().turn(v3(&c, "turn center")?, yaw, pitch.unwrap_or(0.0), roll.unwrap_or(0.0)))))
        });
        m.add_method("cut", |_, s, (at, n, facet, round): (Value, Value, Option<u16>, Option<f32>)| {
            Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().cut(v3(&at, "cut at")?, v3(&n, "cut normal")?, facet.unwrap_or(10), round.unwrap_or(2.0)))))
        });
        m.add_method("rough", |_, s, (amp, period, seed, ridged): (f32, f32, Option<u32>, Option<bool>)| {
            Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().rough(amp, period, seed.unwrap_or(1), ridged.unwrap_or(false)))))
        });
        m.add_method("facet", |_, s, id: u16| Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().facet(id)))));
        m.add_method("union", |_, s, (o, smooth): (Value, Option<f32>)| Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().union((*body_of(&o)?).clone(), smooth.unwrap_or(0.0))))));
        m.add_method("subtract", |_, s, (o, smooth): (Value, Option<f32>)| Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().subtract((*body_of(&o)?).clone(), smooth.unwrap_or(0.0))))));
        m.add_meta_method(MetaMethod::Add, |_, s, o: Value| Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().union((*body_of(&o)?).clone(), 0.0)))));
        m.add_meta_method(MetaMethod::Sub, |_, s, o: Value| Ok(SolidU::Body(Arc::new((*body_of_self(s)?).clone().subtract((*body_of(&o)?).clone(), 0.0)))));
        m.add_method("bounds", |_, s, ()| Ok(solid_bounds(s).to_vec()));
        m.add_meta_method(MetaMethod::ToString, |_, s, ()| {
            let b = solid_bounds(s);
            let k = match s { SolidU::Body(_) => "body", SolidU::Relief(_) => "terrain" };
            Ok(format!("{k}(bounds {:.0}, {:.0}, {:.0}, {:.0})", b[0], b[1], b[2], b[3]))
        });
    }
}

pub trait FormHolder: Send + Sync {
    fn form(&self) -> &Form;
    fn built_z(&self, _part: u16, z: f32) -> f32 { z }
}
impl FormHolder for Form { fn form(&self) -> &Form { self } }

pub struct FormU { pub src: Arc<dyn FormHolder>, pub parts: u16 }
impl FormU { fn f(&self) -> &Form { self.src.form() } }

#[derive(Clone)]
pub struct FieldU { pub form: Arc<dyn FormHolder>, pub kind: FieldKind, pub span: f32 }

#[derive(Clone, Copy)]
pub enum FieldKind { Fall, Across, Edge }

impl UserData for FieldU {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::ToString, |_, fu, ()| Ok(match fu.kind {
            FieldKind::Fall => "field(fall)".into(),
            FieldKind::Across => "field(across)".into(),
            FieldKind::Edge => format!("field(edge, span {})", fu.span),
        }));
    }
}

impl FieldU {
    pub fn angle(&self, fallback: f32) -> Box<dyn Fn(f32, f32) -> f32 + Sync> {
        let (form, kind, span) = (self.form.clone(), self.kind, self.span);
        Box::new(move |x, y| {
            let f = form.form();
            match kind {
                FieldKind::Fall => f.sample(x, y).map_or(fallback, |s| s.fall()),
                FieldKind::Across => f.sample(x, y).map_or(fallback, |s| s.across()),
                FieldKind::Edge => if f.sample(x, y).is_some() { f.edge_angle(x, y, span) } else { fallback },
            }
        })
    }
}

pub(crate) fn fill_shade(t: &Table, s: &Shade) -> Result<()> {
    t.raw_set("turn", s.turn)?;
    t.raw_set("direct", s.direct)?;
    t.raw_set("cast", s.cast)?;
    t.raw_set("bounce", s.bounce)?;
    t.raw_set("sky", s.sky)?;
    t.raw_set("value", s.value)
}

pub(crate) fn shade_table(lua: &Lua, s: &Shade) -> Result<Table> {
    let t = lua.create_table_with_capacity(0, 6)?;
    fill_shade(&t, s)?;
    Ok(t)
}

fn fill_vec3(t: &Table, v: [f32; 3]) -> Result<()> {
    t.raw_set(1, v[0])?;
    t.raw_set(2, v[1])?;
    t.raw_set(3, v[2])
}

fn fill_sample(t: &Table, n_tbl: &Table, shade_tbl: &Table, s: &Sample, src: &dyn FormHolder) -> Result<()> {
    t.raw_set("part", s.part)?;
    t.raw_set("facet", s.facet)?;
    t.raw_set("z", src.built_z(s.part, s.z))?;
    fill_vec3(n_tbl, s.n)?;
    t.raw_set("dist", s.dist)?;
    t.raw_set("fall", s.fall())?;
    t.raw_set("across", s.across())?;
    fill_shade(shade_tbl, &s.shade)?;
    t.raw_set("lit", s.shade.lit(0.12))
}

fn parts_of(o: Option<&Table>, all: u16) -> Result<Vec<u16>> {
    match o.map(|o| o.get::<Value>("parts")).transpose()? {
        None | Some(Value::Nil) => Ok((1..=all).collect()),
        Some(Value::Integer(p)) => Ok(vec![p as u16]),
        Some(Value::Table(t)) => t.sequence_values::<u16>().collect(),
        Some(o) => err(format!("parts: want a part number or a list, got {}", o.type_name())),
    }
}

impl UserData for FormU {
    fn add_fields<F: mlua::UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("parts", |_, fu| Ok(fu.parts));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("sample", |lua, fu, (x, y): (f32, f32)| match fu.f().sample(x, y) {
            None => Ok(Value::Nil),
            Some(s) => {
                let (t, n_tbl, sh_tbl) = (lua.create_table_with_capacity(0, 9)?, lua.create_table_with_capacity(3, 0)?, lua.create_table_with_capacity(0, 6)?);
                t.raw_set("n", n_tbl.clone())?;
                t.raw_set("shade", sh_tbl.clone())?;
                fill_sample(&t, &n_tbl, &sh_tbl, &s, &*fu.src)?;
                Ok(Value::Table(t))
            }
        });
        m.add_method("shade", |lua, fu, (x, y): (f32, f32)| shade_table(lua, &fu.f().shade(x, y)));
        m.add_method("lit_at", |_, fu, (x, y, soft): (f32, f32, Option<f32>)| Ok(fu.f().shade(x, y).lit(softness(soft, "lit_at")?)));
        m.add_method("value", |_, fu, (x, y): (f32, f32)| Ok(fu.f().shade(x, y).value));
        m.add_method("fall", |_, fu, (x, y): (f32, f32)| Ok(fu.f().fall(x, y)));
        m.add_method("across", |_, fu, (x, y): (f32, f32)| Ok(fu.f().across(x, y)));
        m.add_method("part", |_, fu, (x, y): (f32, f32)| Ok(fu.f().part(x, y)));
        m.add_method("dist", |_, fu, (x, y, far): (f32, f32, Option<f32>)| Ok(fu.f().dist(x, y, far.unwrap_or(1e9))));
        m.add_method("bend", |_, fu, (x, y, span): (f32, f32, Option<f32>)| Ok(fu.f().bend(x, y, span.unwrap_or(2.5))));
        m.add_method("edge_angle", |_, fu, (x, y, span): (f32, f32, Option<f32>)| Ok(fu.f().edge_angle(x, y, span.unwrap_or(2.5))));
        m.add_method("field", |_, fu, (kind, span): (String, Option<f32>)| {
            let kind = match kind.as_str() {
                "fall" => FieldKind::Fall,
                "across" => FieldKind::Across,
                "edge" => FieldKind::Edge,
                o => return err(format!("field {o:?}: \"fall\", \"across\" or \"edge\"")),
            };
            Ok(FieldU { form: fu.src.clone(), kind, span: span.unwrap_or(2.5) })
        });
        m.add_method("parts_mask", |_, fu, parts: Value| {
            crate::api::forbid_in_callback("form:parts_mask")?;
            let ps = match parts {
                Value::Integer(p) => vec![p as u16],
                Value::Table(t) => t.sequence_values::<u16>().collect::<Result<_>>()?,
                Value::Nil => (1..=fu.parts).collect(),
                o => return err(format!("parts_mask: want a part or a list, got {}", o.type_name())),
            };
            Ok(wrap(fu.f().mask(|s| if ps.contains(&s.part) { 1.0 } else { 0.0 })))
        });
        for (name, inv) in [("lit", false), ("shadow", true)] {
            m.add_method(name, move |_, fu, o: Option<Table>| {
                crate::api::forbid_in_callback(if inv { "form:shadow" } else { "form:lit" })?;
                if let Some(o) = &o { check_keys(o, &["parts", "soft"], name)?; }
                let ps = parts_of(o.as_ref(), fu.parts)?;
                let soft = softness(o.as_ref().map(|o| num(o, "soft")).transpose()?.flatten(), name)?;
                Ok(wrap(fu.f().mask(|s| if ps.contains(&s.part) { let l = s.shade.lit(soft); if inv { 1.0 - l } else { l } } else { 0.0 })))
            });
        }
        m.add_method("silhouette", |_, fu, o: Option<Table>| {
            crate::api::forbid_in_callback("form:silhouette")?;
            if let Some(o) = &o { check_keys(o, &["parts", "soft", "haze"], "silhouette")?; }
            let ps = parts_of(o.as_ref(), fu.parts)?;
            let soft = o.as_ref().map(|o| num(o, "soft")).transpose()?.flatten().unwrap_or(0.4);
            let haze = o.as_ref().map(|o| pair(o, "haze")).transpose()?.flatten();
            Ok(wrap(fu.f().silhouette(&ps, |s| match haze { Some((k, vis)) => soft + k * aerial(s.dist, vis).powi(2), None => soft })))
        });
        m.add_method("edges", |_, fu, o: Option<Table>| {
            crate::api::forbid_in_callback("form:edges")?;
            let (mut turn, mut step, mut span, mut concave) = (0.8, 3.0, 2.5, false);
            if let Some(o) = &o {
                check_keys(o, &["turn", "step", "span", "concave"], "edges")?;
                turn = num(o, "turn")?.unwrap_or(turn);
                step = num(o, "step")?.unwrap_or(step);
                span = num(o, "span")?.unwrap_or(span);
                concave = o.get::<Option<bool>>("concave")?.unwrap_or(false);
            }
            let mut e = fu.f().edges(turn, step, span);
            if concave {
                let form = fu.f();
                let hollow = Mask::from_fn(e.f, |x, y| paint::smoothstep(0.3, 0.7, -form.bend(x, y, span)));
                e = e.mul(&hollow);
            }
            Ok(wrap(e))
        });
        m.add_method("mask", |lua, fu, g: mlua::Function| {
            crate::api::forbid_in_callback("form:mask")?;
            let f = fu.f().f;
            let mut data = vec![0.0f32; f.w * f.h];
            let (t, n_tbl, sh_tbl) = (lua.create_table_with_capacity(0, 9)?, lua.create_table_with_capacity(3, 0)?, lua.create_table_with_capacity(0, 6)?);
            t.raw_set("n", n_tbl.clone())?;
            t.raw_set("shade", sh_tbl.clone())?;
            let inv = 1.0 / f.scale;
            let _cb = crate::api::enter_callback();
            let mut n = 0usize;
            for y in 0..f.h {
                let uy = (y as f32 + 0.5) * inv;
                for x in 0..f.w {
                    if n & 63 == 0 { crate::api::check_deadline()?; }
                    n += 1;
                    if let Some(s) = fu.f().sample((x as f32 + 0.5) * inv, uy) {
                        fill_sample(&t, &n_tbl, &sh_tbl, &s, &*fu.src)?;
                        data[y * f.w + x] = g.call::<f32>(t.clone())?.clamp(0.0, 1.0);
                    }
                }
            }
            Ok(wrap(Mask { f, data }))
        });
        m.add_meta_method(MetaMethod::ToString, |_, fu, ()| Ok(format!("form({} parts)", fu.parts)));
    }
}

pub(crate) fn light_of(t: &Table) -> Result<Light> {
    check_keys(t, &["from", "front", "ambient", "bounce", "bounce_from", "penumbra", "reach", "thickness", "across_parts"], "light")?;
    let mut l = Light::new(pair(t, "from")?.unwrap_or((-1.0, -0.7)), num(t, "front")?.unwrap_or(0.5));
    if let Some(a) = num(t, "ambient")? { l = l.ambient(a); }
    if let Some(b) = num(t, "bounce")? {
        let from = match t.get::<Value>("bounce_from")? { Value::Nil => l.bounce_dir, v => v3(&v, "bounce_from")? };
        l = l.bounce(b, from);
    }
    if let Some(p) = num(t, "penumbra")? { l = l.penumbra(p); }
    if let Some(r) = num(t, "reach")? { l = l.reach(r); }
    if let Some(th) = num(t, "thickness")? { l = l.thickness(th); }
    if let Some(a) = t.get::<Option<bool>>("across_parts")? { l = l.across_parts(a); }
    Ok(l)
}

pub fn install(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let body = lua.create_table()?;
    body.set("ellipsoid", lua.create_function(|_, (c, r): (Value, Value)| Ok(SolidU::Body(Arc::new(Sdf::ellipsoid(v3(&c, "center")?, v3(&r, "radii")?)))))?)?;
    body.set("block", lua.create_function(|_, (c, size, round): (Value, Value, Option<f32>)| Ok(SolidU::Body(Arc::new(Sdf::block(v3(&c, "center")?, v3(&size, "size")?, round.unwrap_or(2.0))))))?)?;
    body.set("half_space", lua.create_function(|_, (at, n): (Value, Value)| Ok(SolidU::Body(Arc::new(Sdf::half_space(v3(&at, "at")?, v3(&n, "normal")?)))))?)?;
    g.set("body", body)?;

    g.set("terrain", lua.create_function(|_, o: Table| {
        check_keys(&o, &["area", "height", "step", "facet"], "terrain")?;
        let a: Vec<f32> = o.get("area")?;
        if a.len() != 4 { return err("terrain: area = {x0, y0, x1, y1}"); }
        let area = [a[0].min(a[2]), a[1].min(a[3]), a[0].max(a[2]), a[1].max(a[3])];
        let h: mlua::Function = o.get("height")?;
        let step = num(&o, "step")?.unwrap_or(1.0).max(0.25);
        if !area.iter().all(|v| v.is_finite()) || !step.is_finite() || area[2] - area[0] < step || area[3] - area[1] < step {
            return err("terrain: area = {x0, y0, x1, y1} with x1 - x0 and y1 - y0 at least one step");
        }
        let (nx, ny) = (((area[2] - area[0]) / step).ceil() as usize + 1, ((area[3] - area[1]) / step).ceil() as usize + 1);
        if nx.saturating_mul(ny) > 4001 * 4001 { return err("terrain: at most 4001 x 4001 samples (a larger step or a smaller area)"); }
        let mut z = Vec::with_capacity(nx * ny);
        for j in 0..ny { for i in 0..nx { z.push(h.call::<Option<f32>>((area[0] + i as f32 * step, area[1] + j as f32 * step))?.unwrap_or(f32::NAN)); } }
        Ok(SolidU::Relief(Arc::new(ReliefGrid { area, step, nx: nx.max(2), ny: ny.max(2), z, facet: o.get::<Option<u16>>("facet")?.unwrap_or(0) })))
    })?)?;

    g.set("form", lua.create_function(move |_, o: Table| {
        let f = frame(&st)?;
        let (mut form, mut parts) = (Form::new(f), 0u16);
        for kv in o.clone().pairs::<Value, Value>() {
            match &kv?.0 {
                Value::Integer(_) => {}
                Value::String(s) if &*s.to_str()? == "light" => {}
                _ => return err("form{}: a list of {solid, dist=} entries and light={...}"),
            }
        }
        for e in o.clone().sequence_values::<Value>() {
            let (solid, dist) = match e? {
                v @ Value::UserData(_) => (solid_of(&v)?, Value::Nil),
                Value::Table(t) => { check_keys(&t, &["dist"], "form entry")?; (solid_of(&t.get::<Value>(1)?)?, t.get("dist")?) }
                o => return err(format!("form entry: want a solid or {{solid, dist=}}, got {}", o.type_name())),
            };
            let (at, per_z) = match dist {
                Value::Nil => (0.0, 0.0),
                Value::Table(t) => (t.get(1)?, t.get::<Option<f32>>(2)?.unwrap_or(0.0)),
                v => (f32::from_lua_value(v)?, 0.0),
            };
            let dist = move |_: f32, _: f32, z: f32| at + per_z * z;
            match &solid {
                SolidU::Body(b) => form.add_at(&**b, &dist),
                SolidU::Relief(g) => { let g = g.clone(); form.add_at(&Relief::new(g.area, move |x, y| g.get(x, y)), &dist) }
            };
            parts += 1;
        }
        if let Some(l) = o.get::<Option<Table>>("light")? { form.light(light_of(&l)?); }
        crate::api::note_bytes(f.w * f.h * 28);
        Ok(FormU { src: Arc::new(form), parts })
    })?)?;

    g.set("aerial", lua.create_function(|_, (d, vis): (f32, f32)| Ok(aerial(d, vis)))?)?;
    Ok(())
}
