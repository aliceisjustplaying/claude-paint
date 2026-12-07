//! Finishing verbs (developer/replay only): varnish, cracks, relief over the whole dry picture.

use crate::api::{S, check_keys, err, no_canvas, num, style};
use crate::time::{self, Verb};
use mlua::{Lua, Result, Table};
use paint::{Canvas, Cracks, Fbm, Mask, Pigment, hex};

const MASTIC: &str = "#e6d3a4";

fn brushed(c: &mut Canvas, m: Option<&Mask>) {
    let f = c.frame();
    let mm2 = match m {
        Some(m) => m.data.iter().map(|&v| v as f64).sum::<f64>() / (m.f.scale as f64).powi(2),
        None => (f.width() * f.height()) as f64,
    } * (c.mm_per_unit() as f64).powi(2);
    c.tally_mut().glaze(mm2);
}

fn needs_dry(st: &S, what: &str) -> Result<()> {
    let w = time::read("wet_share", || {
        let sh = st.borrow().canvas.as_ref().ok_or_else(no_canvas)?.stage_shares();
        Ok(sh[0] + sh[1] + sh[2])
    })?;
    if w > 0.0 {
        let pc = if w < 0.005 { "under 1%".into() } else { format!("{:.0}%", 100.0 * w) };
        return err(format!("{what}: the paint is not all dry yet ({pc} of the canvas is still open, setting or tacky; drying(x, y) tells where): wait first"));
    }
    Ok(())
}

pub fn chunk(coats: &str, varnish: bool, cracks: bool, relief: bool) -> String {
    if !(varnish || cracks || relief) { return String::new(); }
    let mut s = String::from(
        "-- finishing, applied after the session by scripts/finish_painting
local function when_dry(f)
  for _ = 1, 120 do
    local ok, e = pcall(f)
    if ok then return end
    if not tostring(e):find('not all dry', 1, true) then error(e, 0) end
    wait(30 * 24 * 60)
  end
  error('still not dry after ten years', 0)
end",
    );
    if varnish { s.push_str(&format!("\nwhen_dry(function() varnish{{coats={coats}}} end)")); }
    if cracks { s.push_str("\nwhen_dry(function() cracks{} end)"); }
    if relief { s.push_str("\nwhen_dry(function() relief() end)"); }
    s
}

pub(crate) fn install(lua: &Lua, st: S) -> Result<()> {
    let g = lua.globals();
    let st1 = st.clone();
    g.set("varnish", lua.create_function(move |_, o: Option<Table>| {
        let (coats, vary, seed) = match &o {
            None => (0.4, 0.12, 98),
            Some(o) => {
                check_keys(o, &["coats", "vary", "seed"], "varnish")?;
                (num(o, "coats")?.unwrap_or(0.4), num(o, "vary")?.unwrap_or(0.12), o.get::<Option<u32>>("seed")?.unwrap_or(98))
            }
        };
        if !(coats.is_finite() && vary.is_finite() && coats >= 0.0 && vary >= 0.0) {
            return err("varnish: coats and vary must be nonnegative and finite");
        }
        needs_dry(&st1, "varnish")?;
        time::verb(&st1, Verb::Pass, |s| {
            let var = Fbm::new(s.seed as u32 + seed, 3, 400.0);
            let c = s.canvas.as_mut().ok_or_else(no_canvas)?;
            c.glaze(&Pigment::varnish(hex(MASTIC)), None, |x, y| coats + vary * var.get(x, y));
            let laid = coats > 0.0 || vary > 0.0;
            if laid { c.varnished(); }
            if laid || c.engine() < 4 { brushed(c, None); }
            Ok(())
        })
    })?)?;
    let st1 = st.clone();
    g.set("cracks", lua.create_function(move |_, o: Option<Table>| {
        let mut k = Cracks::aged(st1.borrow().seed);
        if let Some(o) = &o {
            check_keys(o, &["island_mm", "ground_um", "width_um", "depth_um", "cupping_um", "dirt", "corners", "vary", "veil", "hierarchy", "patchy", "grain", "grime", "seed"], "cracks")?;
            k.island_mm = num(o, "island_mm")?.or(k.island_mm);
            k.ground_um = num(o, "ground_um")?.or(k.ground_um);
            k.width_um = num(o, "width_um")?.or(k.width_um);
            macro_rules! over { ($($f:ident),*) => { $( if let Some(v) = num(o, stringify!($f))? { k.$f = v; } )* }; }
            over!(depth_um, cupping_um, dirt, vary, veil, hierarchy, patchy, grain, grime);
            if let Some(c) = o.get::<Option<bool>>("corners")? { k.corners = c; }
            if let Some(sd) = o.get::<Option<u64>>("seed")? { k.seed = sd; }
        }
        needs_dry(&st1, "cracks")?;
        time::verb(&st1, Verb::Query, |s| {
            s.canvas.as_mut().ok_or_else(no_canvas)?.crack(&k);
            Ok(())
        }).inspect(|_| st1.borrow_mut().mark_effects += 1)
    })?)?;
    let st1 = st.clone();
    g.set("relief", lua.create_function(move |_, (strength, gloss): (Option<f32>, Option<f32>)| {
        let sty = style(&st1)?;
        needs_dry(&st1, "relief")?;
        time::verb(&st1, Verb::Query, |s| {
            s.canvas.as_mut().ok_or_else(no_canvas)?.relief(strength.unwrap_or(sty.relief.0), gloss.unwrap_or(sty.relief.1));
            Ok(())
        }).inspect(|_| st1.borrow_mut().mark_effects += 1)
    })?)?;
    Ok(())
}
