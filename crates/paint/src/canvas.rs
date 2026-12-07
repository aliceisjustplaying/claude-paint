//! The painting surface: color, paint relief and the woven support.

use crate::color::{self, Rgb};
use crate::mask::Mask;
use crate::pigment::Pigment;
use crate::rng::hash2;
use crate::surface::{COAT_UM, Linen, vnoise};
use rayon::prelude::*;

pub(crate) const OIL_GROUND_GLOSS: f32 = 0.5;
pub(crate) const SURFACE_REFLECTANCE: f32 = 0.04;
pub(crate) const ABSORB_COATS: f32 = 0.6;
const GLAZE_FILM: f32 = 0.3;
pub const MIN_FILM_UM: f32 = 0.05;

#[inline]
pub(crate) fn haze(p: Rgb, g: f32) -> Rgb {
    let k = SURFACE_REFLECTANCE * (1.0 - g.clamp(0.0, 1.0));
    [p[0] * (1.0 - k) + k, p[1] * (1.0 - k) + k, p[2] * (1.0 - k) + k]
}

#[inline]
pub(crate) fn formed_film(um: f32) -> f32 {
    if um >= MIN_FILM_UM { um } else { um * crate::smoothstep(0.5 * MIN_FILM_UM, MIN_FILM_UM, um) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    pub x0: usize,
    pub y0: usize,
    pub full_w: usize,
    pub full_h: usize,
}

impl Frame {
    pub const WIDTH_UNITS: f32 = 1000.0;
    pub fn new(w: usize, h: usize, scale: f32) -> Self { Frame { w, h, scale, x0: 0, y0: 0, full_w: w, full_h: h } }
    pub fn width(&self) -> f32 { Self::WIDTH_UNITS }
    pub fn height(&self) -> f32 { self.full_h as f32 / self.scale }
    #[inline]
    pub fn index(&self, x: f32, y: f32) -> usize {
        let px = (((x * self.scale) as isize) - self.x0 as isize).clamp(0, self.w as isize - 1) as usize;
        let py = (((y * self.scale) as isize) - self.y0 as isize).clamp(0, self.h as isize - 1) as usize;
        py * self.w + px
    }
    #[inline]
    pub fn holds(&self, x: f32, y: f32) -> bool {
        let (px, py) = ((x * self.scale).floor(), (y * self.scale).floor());
        px >= self.x0 as f32 && py >= self.y0 as f32 && px < (self.x0 + self.w) as f32 && py < (self.y0 + self.h) as f32
    }
    #[inline] pub fn ux(&self, x: usize) -> f32 { ((x + self.x0) as f32 + 0.5) * (1.0 / self.scale) }
    #[inline] pub fn uy(&self, y: usize) -> f32 { ((y + self.y0) as f32 + 0.5) * (1.0 / self.scale) }
    pub fn whole(&self) -> Frame { Frame::new(self.full_w, self.full_h, self.scale) }
    pub fn is_whole(&self) -> bool { self.w == self.full_w && self.h == self.full_h }
    pub fn window(&self, r: (usize, usize, usize, usize)) -> Frame {
        let (fw, fh) = (self.full_w, self.full_h);
        let (x0, y0) = (r.0.min(fw - 1), r.1.min(fh - 1));
        let (x1, y1) = (r.2.clamp(x0 + 1, fw), r.3.clamp(y0 + 1, fh));
        Frame { w: x1 - x0, h: y1 - y0, scale: self.scale, x0, y0, full_w: fw, full_h: fh }
    }
    pub fn rect(&self) -> (usize, usize, usize, usize) { (self.x0, self.y0, self.x0 + self.w, self.y0 + self.h) }
    pub fn clip(&self, r: (usize, usize, usize, usize)) -> Option<(usize, usize, usize, usize)> {
        let (a, b, c, d) = self.rect();
        let (x0, y0, x1, y1) = (r.0.max(a), r.1.max(b), r.2.min(c), r.3.min(d));
        (x1 > x0 && y1 > y0).then_some((x0 - a, y0 - b, x1 - a, y1 - b))
    }
    pub fn per_column<'a, G: Fn(f32) -> f32 + Sync + 'a>(&self, g: G) -> &'a (impl Fn(f32) -> f32 + Sync + 'a) {
        let (n, scale) = (self.full_w, self.scale);
        let inv = 1.0 / scale;
        let table: Vec<f32> = (0..n).into_par_iter().map(|i| g((i as f32 + 0.5) * inv)).collect();
        Box::leak(Box::new(move |x: f32| {
            let i = (x * scale - 0.5).round();
            if i >= 0.0 && (i as usize) < n && (i + 0.5) * inv == x { table[i as usize] } else { g(x) }
        }))
    }
    #[inline]
    pub fn whole_index(&self, i: usize) -> usize {
        if self.is_whole() { i } else { (i / self.w + self.y0) * self.full_w + i % self.w + self.x0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop { pub units: [f32; 4], pub margin: f32 }

static CROP: std::sync::Mutex<Option<Crop>> = std::sync::Mutex::new(None);
pub fn set_crop(crop: Option<Crop>) { *CROP.lock().unwrap() = crop; }

#[derive(Clone)]
pub struct Canvas {
    pub(crate) f: Frame,
    pub(crate) keep: (usize, usize, usize, usize),
    pub(crate) px: Vec<Rgb>,
    pub(crate) backing: Vec<crate::mixer::Backing>,
    pub(crate) height: Vec<f32>,
    pub(crate) film: Vec<f32>,
    pub(crate) gloss: Vec<f32>,
    pub(crate) absorb: Vec<f32>,
    pub(crate) absorb_any: bool,
    pub(crate) ground_um: f32,
    pub(crate) linen: Option<Linen>,
    pub(crate) paper: Option<crate::paper::Paper>,
    pub(crate) micro: Vec<f32>,
    pub(crate) mm_per_unit: f32,
    pub(crate) wet: crate::wet::Wet,
    pub(crate) surf_gen: u64,
    pub(crate) base: Option<(u64, Vec<f32>)>,
    pub(crate) e7_contact: crate::engine7::contact_cache::ContactCache,
    pub(crate) drawing: Option<Box<crate::graphite::Drawing>>,
    pub(crate) tally: crate::tally::Tally,
    pub(crate) hand_slice: Option<f32>,
    pub(crate) engine: u32,
    pub(crate) material: u32,
    pub(crate) skin: crate::skin::Film,
    pub(crate) quarter_tiles: bool,
    pub(crate) adaptive_sweep: bool,
    pub(crate) liquid_film_levels: bool,
    pub(crate) sealed_drawing_guide: bool,
    pub(crate) drawing_optics: bool,
    pub(crate) glaze_film: bool,
    pub(crate) film_pass: Option<(f32, u32)>,
    pub(crate) rag_lift: bool,
    pub(crate) knife_skim: bool,
    pub(crate) blend_feather: bool,
    pub(crate) brush_skim: bool,
    pub(crate) receptive: Option<Vec<f32>>,
    pub(crate) soak: Option<Box<crate::soak::Soak>>,
    pub(crate) drain: bool,
    pub(crate) sheet: Option<crate::sheet::Sheet>,
}

macro_rules! canvas_switches {
    ($($field:ident, $setter:ident => |$v:ident| $guard:expr;)*) => {$(
        pub fn $setter(mut self, enabled: bool) -> Self {
            let $v = self.engine;
            self.$field = enabled && ($guard);
            self
        }
        pub fn $field(&self) -> bool { self.$field }
    )*};
}

#[inline]
fn is_skim_engine(v: u32) -> bool { matches!(v, crate::engine7::ENGINE | crate::REACH_END | crate::PIGMENT_MIXER) }

impl Canvas {
    pub fn new(width_px: usize, aspect: f32, ground: Rgb) -> Self {
        Self::new_window(width_px, aspect, ground, *CROP.lock().unwrap())
    }

    pub fn new_window(width_px: usize, aspect: f32, ground: Rgb, crop: Option<Crop>) -> Self {
        let h = (width_px as f32 / aspect).round() as usize;
        let whole = Frame::new(width_px, h, width_px as f32 / Frame::WIDTH_UNITS);
        let (f, keep) = match crop {
            None => (whole, (0, 0, width_px, h)),
            Some(c) => {
                let (s, [a, b, cc, d], m) = (whole.scale, c.units, c.margin.max(0.0));
                let px = |u: f32, dm: f32| ((u + dm) * s).round().max(0.0) as usize;
                let want = whole.window((px(a.min(cc), 0.0), px(b.min(d), 0.0), px(a.max(cc), 0.0), px(b.max(d), 0.0)));
                let f = whole.window((px(a.min(cc), -m), px(b.min(d), -m), px(a.max(cc), m), px(b.max(d), m)));
                let k = f.clip(want.rect()).expect("crop outside the canvas");
                (f, k)
            }
        };
        let n = f.w * f.h;
        Canvas {
            f, keep, px: vec![ground; n], backing: Vec::new(), height: vec![0.0; n], film: vec![0.0; n],
            gloss: vec![OIL_GROUND_GLOSS; n], absorb: vec![0.0; n], absorb_any: false, ground_um: 0.0,
            linen: None, paper: None, micro: Vec::new(), mm_per_unit: 0.7, wet: crate::wet::Wet::new(n),
            surf_gen: 0, base: None, e7_contact: Default::default(), drawing: None, tally: Default::default(),
            hand_slice: None, engine: crate::ENGINE, material: 0, skin: Default::default(),
            quarter_tiles: false, adaptive_sweep: false, liquid_film_levels: false, sealed_drawing_guide: false,
            drawing_optics: false, glaze_film: false, film_pass: None, rag_lift: false, knife_skim: false,
            blend_feather: false, brush_skim: false, receptive: None, soak: None, drain: false, sheet: None,
        }
    }

    pub fn with_engine(mut self, v: u32) -> Self {
        self.engine = v;
        self.quarter_tiles &= v == 5;
        self.adaptive_sweep &= v == 5;
        self.liquid_film_levels &= v >= 4;
        self.glaze_film &= crate::engine7::active(v);
        self.rag_lift &= crate::engine7::active(v);
        self.knife_skim &= is_skim_engine(v);
        self.blend_feather &= is_skim_engine(v);
        self.brush_skim &= is_skim_engine(v);
        if v < crate::PIGMENT_MIXER { self.material = 0; }
        self
    }
    pub fn engine(&self) -> u32 { self.engine }

    canvas_switches! {
        drain, with_drain => |_v| true;
        quarter_tiles, with_quarter_tiles => |v| v == 5;
        adaptive_sweep, with_adaptive_sweep => |v| v == 5;
        glaze_film, with_glaze_film => |v| crate::engine7::active(v);
        liquid_film_levels, with_liquid_film_levels => |v| v >= 4;
        sealed_drawing_guide, with_sealed_drawing_guide => |_v| true;
        rag_lift, with_rag_lift => |v| crate::engine7::active(v);
        knife_skim, with_knife_skim => |v| is_skim_engine(v);
        blend_feather, with_blend_feather => |v| is_skim_engine(v);
        brush_skim, with_brush_skim => |v| is_skim_engine(v);
    }

    pub(crate) fn with_palette_switches(self, p: &crate::Palette) -> Self {
        self.with_quarter_tiles(p.quarter_tiles)
            .with_glaze_film(p.glaze_film)
            .with_liquid_film_levels(p.liquid_film_levels)
            .with_sealed_drawing_guide(p.sealed_drawing_guide)
            .with_drawing_optics(p.drawing_optics)
            .with_rag_lift(p.rag_lift)
            .with_knife_skim(p.knife_skim)
            .with_blend_feather(p.blend_feather)
            .with_brush_skim(p.brush_skim)
            .with_material(p.material)
    }

    pub(crate) fn work_tile_mode(&self) -> Option<String> {
        if self.engine != 5 { return None; }
        std::env::var("PAINT_SMALL_TILES").ok().or_else(|| self.quarter_tiles.then(|| "quarter".to_string()))
    }
    pub(crate) fn spectral_films(&self) -> bool { self.engine >= crate::PIGMENT_MIXER && self.glaze_film }

    pub fn with_drawing_optics(mut self, enabled: bool) -> Self {
        assert!(self.drawing.is_none() || self.drawing_optics == enabled, "drawing optics must be selected before drawing");
        self.drawing_optics = enabled;
        self
    }
    pub fn drawing_optics(&self) -> bool { self.drawing_optics }

    pub fn with_size_mm(mut self, width_mm: f32) -> Self {
        self.mm_per_unit = width_mm / Frame::WIDTH_UNITS;
        self.build_support();
        self
    }

    pub fn with_paper(mut self, p: crate::paper::Paper) -> Self {
        self.linen = None;
        self.paper = Some(p);
        self.build_support();
        let cap = p.absorbent.clamp(0.0, 1.0) * p.porosity * p.caliper_um() / COAT_UM;
        self.absorb.fill(cap);
        self.absorb_any = cap > 0.0;
        self.gloss.fill(0.05);
        self
    }

    pub(crate) fn micro_um(&self, i: usize) -> f32 {
        let paint = crate::lerp(2.0, 0.1, self.gloss[i].clamp(0.0, 1.0));
        match self.micro.get(i) {
            Some(&m) => crate::lerp(m, paint, (self.film[i] * COAT_UM / m.max(1e-3)).min(1.0)),
            None => paint,
        }
    }

    pub(crate) fn give_mpa_per_um(&self, _i: usize) -> f32 {
        match self.paper { Some(p) => p.z_mpa / p.caliper_um().max(10.0), None => 10.0 }
    }

    pub fn with_linen(mut self, l: Linen) -> Self {
        self.linen = Some(l);
        if self.paper.take().is_some() {
            self.micro.clear();
            self.absorb.fill(0.0);
            self.absorb_any = false;
            self.gloss.fill(OIL_GROUND_GLOSS);
        }
        self.build_support();
        self
    }

    pub fn prime(&mut self, color: Rgb, hiding: f32, um: f32, stiff: f32, texture: f32, seed: u64) {
        self.prime_paint(&crate::Paint::new(color, hiding, stiff), um, texture, seed);
    }

    pub fn prime_paint(&mut self, paint: &crate::Paint, um: f32, texture: f32, seed: u64) {
        self.dry();
        let ((w, h), (ox, oy), px) = ((self.f.w, self.f.h), (self.f.x0, self.f.y0), self.px_mm());
        let add: Vec<f32> = (0..w * h).into_par_iter().map(|i| {
            let (x, y) = ((i % w + ox) as f32 * px, (i / w + oy) as f32 * px);
            let n = 0.65 * vnoise(x / 0.3, y / 0.3, seed) + 0.35 * vnoise(x / 0.9, y / 0.9, seed + 1) - 0.5;
            um * (1.0 + texture * 1.4 * n).max(0.0)
        }).collect();
        let sv = vec![paint.stiff; w * h];
        let t = self.settle((0, 0, w, h), &add, &sv);
        if self.engine >= crate::PIGMENT_MIXER && paint.spectral_films {
            self.px.par_iter_mut().zip(&t).for_each(|(p, &ti)| *p = paint.over(*p, ti / COAT_UM));
        } else {
            let pig = paint.pigment();
            self.px.par_iter_mut().zip(&t).for_each(|(p, &ti)| *p = pig.over(*p, ti / COAT_UM));
        }
        self.film.par_iter_mut().zip(&t).for_each(|(f, &ti)| *f += ti / COAT_UM);
        self.ground_um += um;
    }

    pub fn ground_um(&self) -> f32 { self.ground_um }
    pub fn frame(&self) -> Frame { self.f.whole() }
    pub fn window(&self) -> Frame { self.f }
    pub fn pixels(&self) -> &[Rgb] { &self.px }
    pub fn surface_um(&self) -> &[f32] { &self.height }
    pub fn width(&self) -> f32 { self.f.width() }
    pub fn height(&self) -> f32 { self.f.height() }
    #[inline] pub fn sample(&self, x: f32, y: f32) -> Rgb { self.px[self.f.index(x, y)] }

    pub fn kept_surface_um(&self) -> (usize, usize, Vec<f32>) {
        let (bw, (kx0, ky0, kx1, ky1)) = (self.f.w, self.keep);
        let v = (ky0..ky1).flat_map(|y| (kx0..kx1).map(move |x| self.height[y * bw + x])).collect();
        (kx1 - kx0, ky1 - ky0, v)
    }

    #[track_caller]
    pub(crate) fn check_mask(&self, m: &Mask) {
        let f = self.f.whole();
        assert!(m.f == f && m.data.len() == f.w * f.h, "mask {}x{} does not match canvas {}x{} (build masks with canvas.frame())", m.f.w, m.f.h, f.w, f.h);
    }

    pub fn apply(&mut self, g: impl Fn(f32, f32, Rgb) -> Rgb + Sync) {
        let f = self.f;
        self.px.par_chunks_mut(f.w).enumerate().for_each(|(y, row)| {
            let yu = f.uy(y);
            for (x, p) in row.iter_mut().enumerate() { *p = g(f.ux(x), yu, *p); }
        });
    }

    pub fn apply_masked(&mut self, m: &Mask, g: impl Fn(f32, f32, Rgb, f32) -> Rgb + Sync) {
        self.check_mask(m);
        let (f, w) = (self.f, self.f.w);
        self.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (yu, mi) = (f.uy(y), f.whole_index(y * w));
            let mrow = &m.data[mi..mi + w];
            for (x, p) in row.iter_mut().enumerate() {
                if mrow[x] > 0.0 { *p = g(f.ux(x), yu, *p, mrow[x]); }
            }
        });
    }

    pub fn glaze(&mut self, pigment: &Pigment, mask: Option<&Mask>, thickness: impl Fn(f32, f32) -> f32 + Sync) {
        if let Some(m) = mask { self.check_mask(m); }
        let (f, w, h) = (self.f, self.f.w, self.f.h);
        let th: Vec<f32> = (0..w * h).into_par_iter().map(|i| {
            let c = mask.map_or(1.0, |m| m.data[f.whole_index(i)]);
            if c <= 0.0 { return 0.0; }
            let t = thickness(f.ux(i % w), f.uy(i / w)).max(0.0) * c;
            if t.is_nan() || t <= 0.0 { return 0.0; }
            let um = t * COAT_UM * GLAZE_FILM;
            let formed = formed_film(um);
            if formed >= um { t } else { t * formed / um }
        }).collect();
        let add: Vec<f32> = th.iter().map(|t| t * COAT_UM * GLAZE_FILM).collect();
        let t = self.settle_film(&add, 0.05);
        self.px.par_iter_mut().enumerate().for_each(|(i, p)| {
            if add[i] > 0.0 { *p = pigment.over(*p, th[i] * t[i] / add[i]); }
        });
        self.film.par_iter_mut().zip(&t).for_each(|(f, &ti)| *f += ti / COAT_UM);
    }

    pub fn ground_finish(&mut self, absorbent: f32) {
        let a = absorbent.clamp(0.0, 1.0);
        self.absorb.fill(a * ABSORB_COATS);
        self.gloss.fill(crate::lerp(OIL_GROUND_GLOSS, 0.05, a));
        self.absorb_any = a > 0.0;
    }

    pub fn varnished(&mut self) {
        self.gloss.fill(1.0);
        self.absorb.fill(0.0);
        self.absorb_any = false;
    }

    pub fn relief(&mut self, strength: f32, gloss: f32) {
        self.dry();
        let ((w, h), surf, k) = ((self.f.w, self.f.h), &self.height, 0.5 / (self.px_mm() * 1000.0));
        let l = { let v = [-0.58f32, -0.58, 0.57]; let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / n, v[1] / n, v[2] / n] };
        let hv = [l[0], l[1], l[2] + 1.0];
        let hm = (hv[0] * hv[0] + hv[1] * hv[1] + hv[2] * hv[2]).sqrt();
        let flat_p = ((l[2] + 1.0) / hm).powf(60.0);
        self.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (ym, yp) = (y.saturating_sub(1) * w, (y + 1).min(h - 1) * w);
            let yw = y * w;
            for x in 0..w {
                let dx = (surf[yw + (x + 1).min(w - 1)] - surf[yw + x.saturating_sub(1)]) * k;
                let dy = (surf[yp + x] - surf[ym + x]) * k;
                let lim = 1.0 / (1.0 + (dx * dx + dy * dy).sqrt() / 1.2);
                let (dx, dy) = (dx * lim, dy * lim);
                let m = (dx * dx + dy * dy + 1.0).sqrt();
                let n = [-dx / m, -dy / m, 1.0 / m];
                let shade = 1.0 + strength * ((n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / l[2] - 1.0);
                let ndh = ((n[0] * hv[0] + n[1] * hv[1] + n[2] * hv[2]) / hm).max(0.0);
                let spec = (gloss * (ndh.powf(60.0) - flat_p).max(0.0)).min(gloss * 0.2);
                for c in 0..3 { row[x][c] = (row[x][c] * shade + spec).max(0.0); }
            }
        });
    }

    pub fn seen_lit(&self, azimuth: f32, elevation: f32, strength: f32) -> Vec<Rgb> {
        crate::prepared_optics::PreparedLighting::new(&self.wet_surface(), self.f.w, self.f.h, self.px_mm() * 1000.0)
            .lit(&self.seen(), &self.wet.vol, azimuth, elevation, strength)
    }

    pub fn prepare_optics(&self) -> crate::PreparedOptics { crate::PreparedOptics::capture(self) }

    pub fn save(&mut self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        self.dry();
        let (bw, (kx0, ky0, kx1, ky1), hazy) = (self.f.w, self.keep, self.engine >= 4);
        let ((w, h), (ox, oy)) = ((kx1 - kx0, ky1 - ky0), (self.f.x0 + kx0, self.f.y0 + ky0));
        let mut buf = vec![0u8; w * h * 3];
        buf.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let i = (y + ky0) * bw + x + kx0;
                let p = if hazy { haze(self.px[i], self.gloss[i]) } else { self.px[i] };
                let (gx, gy) = ((x + ox) as i64, (y + oy) as i64);
                for c in 0..3 {
                    let d = hash2(gx, gy, c as u64 * 7 + 1) - hash2(gx, gy, c as u64 * 7 + 2);
                    row[x * 3 + c] = (color::linear_to_srgb(p[c]) * 255.0 + d).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
        if let Some(dir) = path.as_ref().parent() { std::fs::create_dir_all(dir)?; }
        image::save_buffer(path.as_ref(), &buf, w as u32, h as u32, image::ColorType::Rgb8).map_err(std::io::Error::other)
    }
}

#[cfg(test)]
mod review_lighting_tests {
    use super::*;

    #[test]
    fn review_overhead_and_grazing_lights_are_exact() {
        let mut c = Canvas::new(300, 1.0, [0.8; 3]).with_size_mm(300.0);
        for y in 0..300 { for x in 200..205 { c.height[y * 300 + x] += 8000.0; } }
        let (over, graze, low) = (c.seen_lit(0.0, 90.0, 1.0), c.seen_lit(0.0, 0.0, 1.0), c.seen_lit(0.0, 30.0, 1.0));
        assert!(over.iter().chain(&graze).all(|p| p.iter().all(|v| v.is_finite())));
        let (behind, front, face) = (150 * 300 + 100, 150 * 300 + 250, 150 * 300 + 205);
        assert!((over[behind][0] - over[front][0]).abs() < 1e-4);
        assert!(graze[front][0] < low[front][0] * 0.6 && graze[face][0] > graze[front][0] * 1.5 && graze[behind][0] <= graze[front][0]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_liquid_film_levels_the_weave_under_it_from_engine_4() {
        let mut raised = crate::Style::oil().prepare(160, 1.0, 3).with_engine(4);
        let mut liquid = raised.clone().with_liquid_film_levels(true);
        let w = liquid.f.w;
        let band = |i: usize| (40..120).contains(&(i % w));
        liquid.wet.solv = vec![0.0; liquid.height.len()];
        for i in 0..liquid.height.len() {
            if band(i) { liquid.wet.solv[i] = 600.0; raised.height[i] += 600.0; }
        }
        let (l, r) = (liquid.wet_surface(), raised.wet_surface());
        let relief = |s: &[f32]| {
            let steps: Vec<f32> = (0..s.len()).filter(|&i| (50..109).contains(&(i % w))).map(|i| (s[i + 1] - s[i]).abs()).collect();
            steps.iter().sum::<f32>() / steps.len() as f32
        };
        assert!(relief(&r) > 0.0 && relief(&l) < 0.5 * relief(&r));
        crate::tests::image_tolerance::assert_fields_close((0..l.len()).filter(|&i| !band(i)).map(|i| l[i]), (0..r.len()).filter(|&i| !band(i)).map(|i| r[i]));
    }
}
