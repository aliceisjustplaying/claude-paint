//! Style profiles: support, ground, tool kit, palette, and handling presets.

use crate::bristle::{Orient, Tool};
use crate::canvas::Canvas;
use crate::color::{Rgb, hex};
use crate::handling::Handling;
use crate::mask::Mask;
use crate::palette::Palette;
use crate::surface::Linen;
use rayon::prelude::*;

const BRUSHED_UM_AT_FULL: f32 = 364.0;
const BRUSHED_EXP: f32 = 1.24;

#[derive(Clone, Copy, Debug)]
pub enum Apply { Knife { texture: f32 }, Roller, Brush }

#[derive(Clone, Debug)]
pub struct Ground {
    pub color: Rgb,
    pub hiding: f32,
    pub paint: Option<crate::Paint>,
    pub um: f32,
    pub stiff: f32,
    pub apply: Apply,
    pub absorbent: f32,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub name: &'static str,
    pub width_mm: f32,
    pub linen: Linen,
    pub raw: Rgb,
    pub ground: Vec<Ground>,
    pub broad: Tool,
    pub body: Tool,
    pub detail: Tool,
    pub line: Tool,
    pub blender: Option<Tool>,
    pub blend_passes: usize,
    pub blend_pressure: f32,
    pub palette: Palette,
    pub body_medium: f32,
    pub thin_medium: f32,
    pub mix_jitter: f32,
    pub relief: (f32, f32),
}

impl Style {
    pub const GLAZE_FILM: f32 = 0.3;
    pub const SCUMBLE_FILM: f32 = 0.2;

    pub fn oil() -> Self { Style::oil_with(Palette::cobalt_box()) }

    pub fn oil_with(palette: Palette) -> Self {
        Style {
            name: "oil", width_mm: 440.0,
            linen: Linen { warp_per_cm: 15.0, weft_per_cm: 13.0, ..Linen::fine(1) },
            raw: hex("#a8966f"),
            ground: vec![
                Ground { paint: None, color: hex("#9a5a36"), hiding: 0.8, um: 110.0, stiff: 0.25, apply: Apply::Knife { texture: 0.35 }, absorbent: 0.0 },
                Ground { paint: None, color: hex("#b08457"), hiding: 0.8, um: 70.0, stiff: 0.3, apply: Apply::Knife { texture: 0.3 }, absorbent: 0.0 },
                Ground { paint: None, color: hex("#a9785a"), hiding: 0.8, um: 60.0, stiff: 0.35, apply: Apply::Brush, absorbent: 0.0 },
            ],
            broad: Tool { lay: 0.55, push: 0.03, ragged: 0.4, ..Tool::filbert(22.0) },
            body: Tool { lay: 0.7, push: 0.06, ..Tool::filbert(9.0) },
            detail: Tool::round_sable(2.2), line: Tool::rigger(0.6),
            blender: Some(Tool { pickup: 0.15, run: 45.0, ..Tool::badger(40.0) }),
            blend_passes: 3, blend_pressure: 0.5, palette,
            body_medium: 0.2, thin_medium: 0.45, mix_jitter: 0.06, relief: (0.06, 0.006),
        }
    }

    pub fn oil_red_ground() -> Self {
        Style {
            width_mm: 1714.0,
            linen: Linen { warp_per_cm: 12.0, weft_per_cm: 11.0, ..Linen::fine(1) },
            ground: vec![
                Ground { paint: None, color: hex("#b0583a"), hiding: 0.85, um: 110.0, stiff: 0.25, apply: Apply::Knife { texture: 0.35 }, absorbent: 0.0 },
                Ground { paint: None, color: hex("#c9ad8a"), hiding: 0.8, um: 70.0, stiff: 0.3, apply: Apply::Knife { texture: 0.3 }, absorbent: 0.0 },
                Ground { paint: None, color: hex("#d8c7ab"), hiding: 0.8, um: 30.0, stiff: 0.5, apply: Apply::Roller, absorbent: 0.0 },
            ],
            palette: Palette::smalt_box(), ..Self::oil()
        }
    }

    pub fn prepare(&self, width_px: usize, aspect: f32, seed: u64) -> Canvas { self.prepare_cached_on(Canvas::new(width_px, aspect, self.raw), seed, None) }
    pub fn prepare_window(&self, width_px: usize, aspect: f32, seed: u64, crop: Option<crate::canvas::Crop>) -> Canvas { self.prepare_cached_on(Canvas::new_window(width_px, aspect, self.raw, crop), seed, None) }
    pub fn prepare_cached(&self, width_px: usize, aspect: f32, seed: u64, directory: &std::path::Path, build: &str) -> Canvas { self.prepare_cached_on(Canvas::new(width_px, aspect, self.raw), seed, Some((directory, build))) }

    fn prepare_cached_on(&self, c: Canvas, seed: u64, cache: Option<(&std::path::Path, &str)>) -> Canvas {
        use sha2::{Digest, Sha256};
        let c = c.with_engine(self.palette.engine).with_adaptive_sweep(self.palette.adaptive_sweep).with_size_mm(self.width_mm).with_linen(Linen { seed, ..self.linen });
        let cache = cache.filter(|_| self.ground.iter().any(|g| g.um > 0.0 && matches!(g.apply, Apply::Brush))).map(|(dir, build)| {
            let mut key = Sha256::new();
            key.update(b"prepared ground 1\0");
            key.update(build.as_bytes());
            key.update(self.palette.name.as_bytes());
            for n in [c.f.w, c.f.h, c.f.x0, c.f.y0, c.f.full_w, c.f.full_h, c.keep.0, c.keep.1, c.keep.2, c.keep.3] { key.update((n as u64).to_le_bytes()); }
            key.update(seed.to_le_bytes());
            key.update(c.engine.to_le_bytes());
            key.update(c.engine.min(3).to_le_bytes());
            if c.adaptive_sweep { key.update(b"adaptive-sweep"); }
            for f in [c.f.scale, c.mm_per_unit, self.raw[0], self.raw[1], self.raw[2], self.linen.warp_per_cm, self.linen.weft_per_cm, self.linen.crown_um, self.linen.slubs] { key.update(f.to_bits().to_le_bytes()); }
            key.update((self.ground.len() as u64).to_le_bytes());
            for g in &self.ground {
                for f in [g.color[0], g.color[1], g.color[2], g.hiding, g.um, g.stiff, g.absorbent] { key.update(f.to_bits().to_le_bytes()); }
                if c.engine >= crate::PIGMENT_MIXER {
                    key.update([g.paint.is_some() as u8]);
                    if let Some(paint) = &g.paint {
                        key.update([paint.spectral_films as u8]);
                        key.update(paint.scatter.to_bits().to_le_bytes());
                        key.update(paint.stiff.to_bits().to_le_bytes());
                        for f in paint.latent().color { key.update(f.to_bits().to_le_bytes()); }
                    }
                }
                let (kind, texture) = match g.apply { Apply::Knife { texture } => (0u8, texture), Apply::Roller => (1, 0.0), Apply::Brush => (2, 0.0) };
                key.update([kind]);
                key.update(texture.to_bits().to_le_bytes());
            }
            let key = format!("{:x}", key.finalize());
            (dir.join(build).join(format!("{key}.ckpt")), key)
        });
        if let Some((path, key)) = &cache
            && let Ok(bytes) = std::fs::read(path)
            && bytes.len() >= 32
            && Sha256::digest(&bytes[32..]).as_slice() == &bytes[..32]
            && let Ok((cached, header)) = Canvas::read_state(&mut &bytes[32..])
            && header == *key
        {
            return cached.with_drain(false).with_palette_switches(&self.palette);
        }
        let mut c = self.ground_on(c, seed);
        if let Some((path, key)) = cache {
            let mut bytes = Vec::new();
            c.drain = c.engine >= 4;
            let written = c.write_state(&mut bytes, &key).is_ok();
            c.drain = false;
            if written {
                use std::io::Write;
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let temp = path.with_extension(format!("{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
                let saved = (|| -> std::io::Result<()> {
                    std::fs::create_dir_all(path.parent().unwrap())?;
                    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
                    file.write_all(&Sha256::digest(&bytes))?;
                    file.write_all(&bytes)?;
                    drop(file);
                    std::fs::rename(&temp, &path)
                })();
                if saved.is_err() { let _ = std::fs::remove_file(temp); }
            }
        }
        c.with_palette_switches(&self.palette)
    }

    pub fn prepare_paper(&self, width_px: usize, aspect: f32, seed: u64, paper: crate::paper::Paper) -> Canvas {
        let c = Canvas::new(width_px, aspect, self.raw).with_engine(self.palette.engine).with_adaptive_sweep(self.palette.adaptive_sweep).with_size_mm(self.width_mm).with_paper(paper);
        self.ground_on(c, seed).with_palette_switches(&self.palette)
    }

    fn ground_on(&self, mut c: Canvas, seed: u64) -> Canvas {
        let engine = c.engine;
        c.engine = if engine >= crate::PIGMENT_MIXER { engine } else { engine.min(3) };
        for (k, g) in self.ground.iter().enumerate() {
            if g.um <= 0.0 { continue; }
            let s = seed * 31 + k as u64;
            match g.apply {
                Apply::Knife { .. } | Apply::Roller => {
                    let texture = match g.apply { Apply::Knife { texture } => texture, _ => 0.8 };
                    match &g.paint {
                        Some(paint) if engine >= crate::PIGMENT_MIXER && paint.spectral_films => c.prime_paint(paint, g.um, texture, s),
                        _ => c.prime(g.color, g.hiding, g.um, g.stiff, texture, s),
                    }
                }
                Apply::Brush => {
                    let before = g.paint.as_ref().filter(|p| engine >= crate::PIGMENT_MIXER && p.spectral_films).map(|_| (c.px.clone(), c.film.clone()));
                    c.engine = engine.min(3);
                    brush_ground(&mut c, g, s);
                    c.engine = if engine >= crate::PIGMENT_MIXER { engine } else { engine.min(3) };
                    if let Some((px, film)) = before {
                        let paint = g.paint.as_ref().unwrap();
                        c.px.par_iter_mut().zip(&c.film).zip(px).zip(film).for_each(|(((p, &f), under), f0)| *p = paint.over(under, f - f0));
                    }
                    c.ground_um += g.um;
                }
            }
            c.ground_finish(g.absorbent);
        }
        c.engine = engine;
        c
    }

    pub fn broad(&self) -> Handling<'_> {
        Handling::new(self.broad.clone()).length(80.0, 220.0).coverage(2.5).mix_jitter(self.mix_jitter).pressure(0.55, 0.8).dips(2, 0.4, 0.5).angle_jitter(0.06).curve(0.06, 0.25).drift(0.22, 350.0).tail(0.15).broken(0.08).swell(0.18).ramps(0.12, 0.4)
    }
    pub fn body(&self) -> Handling<'_> {
        Handling::new(self.body.clone()).length(20.0, 60.0).coverage(2.5).mix_jitter(self.mix_jitter * 1.4).pressure(0.6, 0.9).dips(2, 0.56, 0.6).angle_jitter(0.12).curve(0.08, 0.3).drift(0.3, 150.0).tail(0.15).broken(0.1).swell(0.22)
    }
    pub fn detail(&self) -> Handling<'_> {
        Handling::new(self.detail.clone()).length(4.0, 14.0).coverage(3.0).mix_jitter(self.mix_jitter).pressure(0.7, 0.95).dips(3, 0.9 * 0.8, 0.8).clip(true).threshold(0.1).curve(0.04, 0.2).drift(0.1, 60.0).tail(0.1).broken(0.0).swell(0.2)
    }
    pub fn hatch(&self) -> Handling<'_> {
        Handling::new(Tool { width: self.detail.width * 1.2, ..self.detail.clone() }).length(5.0, 12.0).coverage(2.5).mix_jitter(self.mix_jitter).pressure(0.6, 0.9).dips(4, 0.7, 0.7).angle_jitter(0.1).curve(0.03, 0.1).drift(0.15, 40.0).tail(0.08).broken(0.0).swell(0.15).clump(0.5).ramps(0.05, 0.3)
    }
    pub fn glaze(&self) -> Handling<'_> {
        let soft = Tool { stiffness: 0.3, lay: 0.8, pickup: 0.08, ragged: 0.2, ..Tool::filbert(self.broad.width * 1.2) };
        Handling::new(soft).mix_jitter(self.mix_jitter * 0.5).length(120.0, 300.0).coverage(2.5).pressure(0.5, 0.7).dips(2, 0.35, 0.5).angle_jitter(0.05).curve(0.05, 0.25).drift(0.2, 350.0).tail(0.12).broken(0.06).swell(0.18).ramps(0.2, 0.4)
    }
    pub fn blend(&self) -> Option<Handling<'_>> {
        Some(Handling::new(self.blender.clone()?).length(120.0, 300.0).coverage(3.0).pressure(self.blend_pressure * 0.8, self.blend_pressure).dips(3, 0.0, 0.9).blender().angle_jitter(0.05).cross(0.2).curve(0.06, 0.3).drift(0.2, 300.0).broken(0.0).clip(true).sweep(std::f32::consts::FRAC_PI_2))
    }
    pub fn line_tool(&self, width: f32) -> Tool { Tool { width, length: width * 5.0, ..self.line.clone() } }
    pub fn scumble(&self) -> Handling<'_> { Handling::new(self.body.clone()).scrub(3).length(10.0, 20.0).orient(Orient::Across) }
}

fn brush_ground(c: &mut Canvas, g: &Ground, s: u64) {
    let all = Mask::from_fn(c.frame(), |_, _| 1.0);
    let hog = Tool { lay: 1.2, ragged: 0.2, ..Tool::hog_flat(40.0) };
    let col = g.color;
    let turn = move |x: f32, y: f32| 1.4 * (crate::surface::vnoise(x / 90.0, y / 90.0, s ^ 0x9e37) - 0.5);
    let spread = Handling::new(Tool { push: 0.15, ..hog.clone() }).color(move |_, _| col).paint(g.hiding, g.stiff).angle(turn).angle_jitter(0.15).cross(0.5).curve(0.04, 0.3).drift(0.25, 300.0).tail(0.1).broken(0.1).swell(0.12).length(100.0, 250.0).coverage(3.5).fill(true).pressure(0.8, 0.95).dips(1, (g.um / BRUSHED_UM_AT_FULL).powf(1.0 / BRUSHED_EXP).min(1.0), 0.3).jitter(0.004, 0.002).shake(0.15);
    c.work(&all, &spread, s);
    let lay_off = Handling::new(Tool { push: 0.03, ..hog }).blender().angle(turn).angle_jitter(0.12).cross(0.15).curve(0.06, 0.4).drift(0.3, 250.0).tail(0.2).broken(0.3).swell(0.25).length(120.0, 380.0).coverage(3.5).pressure(0.35, 0.55).dips(2, 0.0, 0.8).shake(0.3);
    c.work(&all, &lay_off, s + 7);
    c.dry();
}

#[cfg(test)]
mod ground_optics_tests {
    use super::*;

    #[test]
    fn cached_grounds_track_retained_paint_stiffness_only_from_engine_9() {
        let dir = std::env::temp_dir().join(format!("paint-ground-stiffness-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let mut palette = Palette::new("ground stiffness", crate::palette::catalog());
        palette.engine = crate::PIGMENT_MIXER;
        palette.glaze_film = true;
        let pile = palette.pile(vec![(palette.tubes.iter().position(|t| t.name == "lead white").unwrap(), 1.0)]);
        let paint = pile.paint(0.0);
        assert!(paint.spectral_films);
        for engine in [9, 1, 2, 3, 4, 5, 7, 8] {
            for (kind, apply) in [("knife", Apply::Knife { texture: 0.8 }), ("roller", Apply::Roller)] {
                let cache = dir.join(format!("{engine}-{kind}"));
                let mut style = Style::oil_with(palette.clone());
                style.palette.engine = engine;
                style.width_mm = 3.0;
                style.ground = vec![
                    Ground { color: pile.color, hiding: pile.hiding, paint: Some(paint.clone().with_stiff(0.0)), stiff: pile.stiff, um: 80.0, apply, absorbent: 0.0 },
                    Ground { color: pile.color, hiding: pile.hiding, paint: None, stiff: pile.stiff, um: 5.0, apply: Apply::Brush, absorbent: 0.0 },
                ];
                let soft = style.prepare_cached(8, 1.0, 7, &cache, "test");
                assert_eq!(std::fs::read_dir(cache.join("test")).unwrap().count(), 1);
                let hit = style.prepare_cached(8, 1.0, 7, &cache, "test");
                assert_eq!((hit.surface_um(), hit.pixels()), (soft.surface_um(), soft.pixels()));
                style.ground[0].paint = Some(paint.clone().with_stiff(1.0));
                let fresh = style.prepare(8, 1.0, 7);
                if engine >= crate::PIGMENT_MIXER { assert_ne!(fresh.surface_um(), soft.surface_um()); }
                else { assert_eq!((fresh.surface_um(), fresh.pixels()), (soft.surface_um(), soft.pixels())); }
                let cached = style.prepare_cached(8, 1.0, 7, &cache, "test");
                assert_eq!((cached.surface_um(), cached.pixels()), (fresh.surface_um(), fresh.pixels()));
                assert_eq!(std::fs::read_dir(cache.join("test")).unwrap().count(), if engine >= crate::PIGMENT_MIXER { 2 } else { 1 });
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn grounds_keep_the_same_paint_thickness_and_backing_optics() {
        let data = include_str!("../../../scripts/pigment_data/revigo/revigo-aggregated-palette-spectral-data.txt");
        let sample = |id: &str| {
            let values: Vec<f32> = data.lines().find(|l| l.split('\t').next() == Some(id)).unwrap().split('\t').skip(1).map(|v| v.parse::<f32>().unwrap() / 100.0).collect();
            crate::spectral::to_rgb(&std::array::from_fn(|w: usize| values[w.saturating_sub(2).min(30)] - 0.04)).map(|v| v.clamp(0.0, 1.0))
        };
        let mut palette = Palette::new("ground optics", crate::palette::catalog());
        palette.engine = crate::PIGMENT_MIXER;
        palette.glaze_film = true;
        for (name, backing) in [("Prussian blue", "13A_w"), ("lead white", "08A_b")] {
            let pile = palette.pile(vec![(palette.tubes.iter().position(|t| t.name == name).unwrap(), 1.0)]);
            let (paint, under) = (pile.paint(0.0), sample(backing));
            for um in [5.0, 25.0, 100.0, 400.0] {
                let mut direct = Canvas::new(8, 1.0, under).with_engine(crate::PIGMENT_MIXER);
                direct.prime_paint(&paint, um, 0.0, 7);
                for &pixel in direct.pixels() {
                    let expected = paint.over(under, um / crate::COAT_UM);
                    assert!((0..3).all(|k| (pixel[k] - expected[k]).abs() < 2e-6));
                }
                if name == "lead white" && um == 100.0 {
                    let (a, m) = (crate::color::to_oklab(direct.pixels()[32]), crate::color::to_oklab(sample("08A_ob")));
                    assert!((0..3).map(|k| (a[k] - m[k]).powi(2)).sum::<f32>().sqrt() < 0.0061);
                }
                for apply in [Apply::Knife { texture: 0.0 }, Apply::Roller, Apply::Brush] {
                    let mut style = Style::oil_with(palette.clone());
                    style.ground = vec![Ground { color: pile.color, hiding: pile.hiding, paint: Some(paint.clone()), stiff: pile.stiff, um, apply, absorbent: 0.0 }];
                    let canvas = style.prepare_cached_on(Canvas::new(8, 1.0, under), 7, None);
                    for (i, &pixel) in canvas.pixels().iter().enumerate() {
                        let expected = paint.over(under, canvas.film[i]);
                        assert!((0..3).all(|k| (pixel[k] - expected[k]).abs() < 2e-6));
                    }
                }
            }
        }
    }
}
