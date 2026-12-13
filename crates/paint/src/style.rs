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
    pub color: Rgb, pub hiding: f32, pub paint: Option<crate::Paint>,
    pub um: f32, pub stiff: f32, pub apply: Apply, pub absorbent: f32,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub name: &'static str, pub width_mm: f32, pub linen: Linen, pub raw: Rgb, pub ground: Vec<Ground>,
    pub broad: Tool, pub body: Tool, pub detail: Tool, pub line: Tool, pub blender: Option<Tool>,
    pub blend_passes: usize, pub blend_pressure: f32, pub palette: Palette,
    pub body_medium: f32, pub thin_medium: f32, pub mix_jitter: f32, pub relief: (f32, f32),
}

impl Style {
    pub const GLAZE_FILM: f32 = 0.3;
    pub const SCUMBLE_FILM: f32 = 0.2;

    pub fn oil() -> Self { Style::oil_with(Palette::cobalt_box()) }

    pub fn oil_with(palette: Palette) -> Self {
        let g = |c, um, stiff, apply| Ground { paint: None, color: hex(c), hiding: 0.8, um, stiff, apply, absorbent: 0.0 };
        Style {
            name: "oil", width_mm: 440.0,
            linen: Linen { warp_per_cm: 15.0, weft_per_cm: 13.0, ..Linen::fine(1) },
            raw: hex("#a8966f"),
            ground: vec![
                g("#9a5a36", 110.0, 0.25, Apply::Knife { texture: 0.35 }),
                g("#b08457", 70.0, 0.3, Apply::Knife { texture: 0.3 }),
                g("#a9785a", 60.0, 0.35, Apply::Brush),
            ],
            broad: Tool { lay: 0.55, push: 0.03, ragged: 0.4, ..Tool::filbert(22.0) },
            body: Tool { lay: 0.7, push: 0.06, ..Tool::filbert(9.0) },
            detail: Tool::round_sable(2.2), line: Tool::rigger(0.6),
            blender: Some(Tool { pickup: 0.15, run: 45.0, ..Tool::badger(40.0) }),
            blend_passes: 3, blend_pressure: 0.5, palette,
            body_medium: 0.2, thin_medium: 0.45, mix_jitter: 0.06, relief: (0.06, 0.006),
        }
    }

    pub fn prepare(&self, width_px: usize, aspect: f32, seed: u64) -> Canvas { self.prepare_cached_on(width_px, aspect, seed, None) }
    pub fn prepare_cached(&self, width_px: usize, aspect: f32, seed: u64, directory: &std::path::Path, build: &str) -> Canvas { self.prepare_cached_on(width_px, aspect, seed, Some((directory, build))) }

    fn prepare_cached_on(&self, width_px: usize, aspect: f32, seed: u64, cache: Option<(&std::path::Path, &str)>) -> Canvas {
        let crop = Canvas::current_crop();
        let cache = cache.filter(|_| self.ground.iter().any(|g| g.um > 0.0 && matches!(g.apply, Apply::Brush))).map(|(dir, build)| {
            let (f, keep) = Canvas::layout(width_px, aspect, crop);
            let mut key = Sha256::new();
            let hf = |key: &mut Sha256, fs: &[f32]| for &f in fs { key.update(f.to_bits().to_le_bytes()); };
            key.update(b"prepared ground 1\0");
            key.update(build.as_bytes());
            key.update(self.palette.name.as_bytes());
            for n in [f.w, f.h, f.x0, f.y0, f.full_w, f.full_h, keep.0, keep.1, keep.2, keep.3] { key.update((n as u64).to_le_bytes()); }
            key.update(seed.to_le_bytes());
            key.update(self.palette.engine.to_le_bytes());
            key.update(self.palette.engine.min(3).to_le_bytes());
            if self.palette.adaptive_sweep { key.update(b"adaptive-sweep"); }
            hf(&mut key, &[f.scale, self.width_mm / crate::Frame::WIDTH_UNITS, self.raw[0], self.raw[1], self.raw[2], self.linen.warp_per_cm, self.linen.weft_per_cm, self.linen.crown_um, self.linen.slubs]);
            key.update((self.ground.len() as u64).to_le_bytes());
            for g in &self.ground {
                hf(&mut key, &[g.color[0], g.color[1], g.color[2], g.hiding, g.um, g.stiff, g.absorbent]);
                if self.palette.engine >= crate::PIGMENT_MIXER {
                    key.update([g.paint.is_some() as u8]);
                    if let Some(paint) = &g.paint {
                        key.update([paint.spectral_films as u8]);
                        hf(&mut key, &[paint.scatter, paint.stiff]);
                        hf(&mut key, &paint.latent().color);
                    }
                }
                let (kind, texture) = match g.apply { Apply::Knife { texture } => (0u8, texture), Apply::Roller => (1, 0.0), Apply::Brush => (2, 0.0) };
                key.update([kind]);
                key.update(texture.to_bits().to_le_bytes());
            }
            let key = format!("{:x}", key.finalize());
            (dir.join(build).join(format!("{key}.ckpt")), key)
        });
        if let Some((path, key)) = &cache && let Some(cached) = read_ground(path, key) {
            return cached.with_drain(false).with_palette_switches(&self.palette);
        }
        let c = Canvas::new_window(width_px, aspect, self.raw, crop)
            .with_engine(self.palette.engine).with_adaptive_sweep(self.palette.adaptive_sweep)
            .with_size_mm(self.width_mm).with_linen(Linen { seed, ..self.linen });
        let mut c = self.ground_on(c, seed);
        if let Some((path, key)) = cache {
            c.drain = c.engine >= 4;
            let _ = write_ground(&path, &key, &c);
            c.drain = false;
        }
        c.with_palette_switches(&self.palette)
    }

    pub fn prepare_paper(&self, width_px: usize, aspect: f32, seed: u64, paper: crate::paper::Paper) -> Canvas {
        let c = Canvas::new(width_px, aspect, self.raw).with_engine(self.palette.engine).with_adaptive_sweep(self.palette.adaptive_sweep).with_size_mm(self.width_mm).with_paper(paper);
        self.ground_on(c, seed).with_palette_switches(&self.palette)
    }

    fn ground_on(&self, mut c: Canvas, seed: u64) -> Canvas {
        let (engine, active) = (c.engine, if c.engine >= crate::PIGMENT_MIXER { c.engine } else { c.engine.min(3) });
        c.engine = active;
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
                    c.engine = active;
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
    pub fn scumble(&self) -> Handling<'_> { Handling::new(self.body.clone()).scrub(3).length(10.0, 20.0).orient(Orient::Across) }
}

fn brush_ground(c: &mut Canvas, g: &Ground, s: u64) {
    let (all, hog, col) = (Mask::from_fn(c.frame(), |_, _| 1.0), Tool { lay: 1.2, ragged: 0.2, ..Tool::hog_flat(40.0) }, g.color);
    let turn = move |x: f32, y: f32| 1.4 * (crate::surface::vnoise(x / 90.0, y / 90.0, s ^ 0x9e37) - 0.5);
    let spread = Handling::new(Tool { push: 0.15, ..hog.clone() }).color(move |_, _| col).paint(g.hiding, g.stiff).angle(turn).angle_jitter(0.15).cross(0.5).curve(0.04, 0.3).drift(0.25, 300.0).tail(0.1).broken(0.1).swell(0.12).length(100.0, 250.0).coverage(3.5).fill(true).pressure(0.8, 0.95).dips(1, (g.um / BRUSHED_UM_AT_FULL).powf(1.0 / BRUSHED_EXP).min(1.0), 0.3).jitter(0.004, 0.002).shake(0.15);
    c.work(&all, &spread, s);
    let lay_off = Handling::new(Tool { push: 0.03, ..hog }).blender().angle(turn).angle_jitter(0.12).cross(0.15).curve(0.06, 0.4).drift(0.3, 250.0).tail(0.2).broken(0.3).swell(0.25).length(120.0, 380.0).coverage(3.5).pressure(0.35, 0.55).dips(2, 0.0, 0.8).shake(0.3);
    c.work(&all, &lay_off, s + 7);
    c.dry();
}

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write, Seek, SeekFrom};
use std::path::Path;

fn read_ground(path: &Path, key: &str) -> Option<Canvas> {
    let mut input = io::BufReader::with_capacity(1 << 20, File::open(path).ok()?);
    let mut checksum = [0; 32];
    input.read_exact(&mut checksum).ok()?;
    let mut hash = Sha256::new();
    io::copy(&mut input, &mut hash).ok()?;
    if hash.finalize().as_slice() != checksum { return None; }
    input.seek(SeekFrom::Start(32)).ok()?;
    // The original cache held an uncompressed checkpoint. The
    // checksum above always covers the bytes exactly as stored.
    let plain = |mut r: &mut dyn Read| {
        let (canvas, header) = Canvas::read_state(&mut r).ok()?;
        (header == key && r.read(&mut [0]).ok()? == 0).then_some(canvas)
    };
    if io::BufRead::fill_buf(&mut input).ok()?.starts_with(b"PAINT") {
        plain(&mut input)
    } else {
        let decoder = zstd::stream::read::Decoder::with_buffer(input).ok()?;
        plain(&mut io::BufReader::with_capacity(1 << 16, decoder))
    }
}

fn write_ground(path: &Path, key: &str, canvas: &Canvas) -> io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = path.with_extension(format!("{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    fs::create_dir_all(path.parent().unwrap())?;
    let mut file = File::create_new(&temp)?;
    let saved = (|| {
        file.seek(SeekFrom::Start(32))?;
        let mut out = zstd::stream::write::Encoder::new(crate::checkpoint::CheckedFile::new(&mut file), 1)?;
        canvas.write_state(&mut out, key)?;
        let sum = out.finish()?.digest();
        file.rewind()?;
        file.write_all(&sum)?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if saved.is_err() { let _ = fs::remove_file(temp); }
    saved
}

#[cfg(test)]
mod ground_optics_tests {
    use super::*;

    #[test]
    fn streamed_ground_keeps_checkpoint_bytes_and_rejects_bad_entries() {
        let directory = std::env::temp_dir().join(format!("paint-ground-stream-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let path = directory.join("ground.ckpt");
        // Engine 3 ends with a whole canvas of zero solvent.
        let canvas = Canvas::new_window(128, 1.0, [0.4; 3], None).with_engine(3);
        let mut body = Vec::new();
        canvas.write_state(&mut body, "key").unwrap();
        write_ground(&path, "key", &canvas).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..32], Sha256::digest(&bytes[32..]).as_slice());
        assert!(bytes.len() < body.len() / 2);
        assert!(zstd::stream::decode_all(&bytes[32..]).unwrap() == body);
        assert!(read_ground(&path, "key").is_some());
        fs::write(&path, [Sha256::digest(&body).as_slice(), &body].concat()).unwrap();
        assert!(read_ground(&path, "key").is_some());
        assert!(read_ground(&path, "other").is_none());

        let mut corrupted = bytes;
        corrupted[0] ^= 1;
        fs::write(&path, corrupted).unwrap();
        assert!(read_ground(&path, "key").is_none());
        fs::write(&path, b"short").unwrap();
        assert!(read_ground(&path, "key").is_none());

        // An unsuccessful rename leaves the existing entry alone and
        // removes the temporary file created alongside it.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(write_ground(&path, "key", &canvas).is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn grounds_keep_paint_thickness_and_backing_optics() {
        let mut palette = Palette::new("ground optics", crate::palette::catalog());
        (palette.engine, palette.glaze_film) = (crate::PIGMENT_MIXER, true);
        let pile = palette.pile(vec![(palette.tubes.iter().position(|t| t.name == "Prussian blue").unwrap(), 1.0)]);
        let (paint, under) = (pile.paint(0.0), [0.85; 3]);
        let mut direct = Canvas::new(8, 1.0, under).with_engine(crate::PIGMENT_MIXER);
        direct.prime_paint(&paint, 100.0, 0.0, 7);
        let expected = paint.over(under, 100.0 / crate::COAT_UM);
        for &px in direct.pixels() { assert!((0..3).all(|k| (px[k] - expected[k]).abs() < 2e-6)); }
    }
}
