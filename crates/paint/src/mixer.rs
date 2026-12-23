//! Pigment mixing (Sochorová & Jamriška 2021) with measured Revigo and researched K/S tables.
//! Regenerate tables with `uv run --script scripts/build_pigment_tables.py`, engine 10's with `scripts/build_engine10_tables.py`.

use crate::color::{Rgb, linear_to_srgb, luminance};
use crate::spectral::{N, Spectrum, SpectralPigment, from_rgb, to_rgb};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

mod model;
mod proxy;
mod researched;
mod rgb10;
pub use model::Model;
#[cfg(test)]
mod calibration;

pub const LEGACY_LATENT_SIZE: usize = 21;
/// Engine 9's latent. Engine 10's adds one amount for each tube in `TINTED_TUBES`.
pub const NINE_LATENT_SIZE: usize = LEGACY_LATENT_SIZE + researched::RESEARCHED_TUBES.len();
pub const LATENT_SIZE: usize = NINE_LATENT_SIZE + TINTED_TUBES.len();
/// Tubes engine 9 knew only by color whose K and S engine 10 has from measurements (`tints10.bin`).
pub const TINTED_TUBES: [&str; 4] = ["barium yellow", "strontium yellow", "zinc yellow", "Indian yellow"];
const PRIMARIES: usize = 5;
const PIGMENTS: usize = 18;
const INVERSE_SIZE: usize = 33;
const INVERSE: &[u8; INVERSE_SIZE * INVERSE_SIZE * INVERSE_SIZE * 2 * (PRIMARIES - 1)] = include_bytes!("mixer/inverse.bin");
const COEFFICIENT_BYTES: usize = PIGMENTS * 2 * N * 4;
const MEASURED: &[u8; COEFFICIENT_BYTES + PIGMENTS * 4] = include_bytes!("mixer/measured.bin");
const CALIBRATED: &[u8; COEFFICIENT_BYTES + PIGMENTS * 4] = include_bytes!("mixer/calibrated.bin");
const DENSITIES: &[u8; PIGMENTS * 4] = include_bytes!("mixer/calibrated-densities.bin");
const RESEARCHED: &[u8; researched::RESEARCHED_TUBES.len() * 2 * N * 4] = include_bytes!("mixer/researched.bin");
const CALIBRATED10: &[u8; COEFFICIENT_BYTES] = include_bytes!("mixer/calibrated10.bin");
const RESEARCHED10: &[u8; researched::RESEARCHED_TUBES.len() * 2 * N * 4] = include_bytes!("mixer/researched10.bin");
const TINTS10: &[u8; TINTED_TUBES.len() * 2 * N * 4] = include_bytes!("mixer/tints10.bin");
const REFERENCE: &[u8; N * 4] = include_bytes!("mixer/reference.bin");
const NAMES: [&str; PIGMENTS] = [
    "CobaltBlue", "ChromeYellowOtero", "Eosin", "BoneBlack", "ZincWhite",
    "BariumSulphate", "CalciumCarbonate", "ChromeYellow", "Cochineal", "EmeraldGreen",
    "Eosin1Wax", "Eosin2PbWax", "LeadWhite", "Minium", "PrussianBlue", "UltramarineBlue",
    "Vermillion", "ViridianGreen",
];

#[inline]
fn f32_at(bytes: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn load_ks<const M: usize>(bytes: &[u8]) -> [[Spectrum; 2]; M] {
    std::array::from_fn(|p| std::array::from_fn(|ks| std::array::from_fn(|w| f32_at(bytes, ((p * 2 + ks) * N + w) * 4))))
}

pub fn measured(name: &str) -> Option<[f32; LATENT_SIZE]> {
    let i = NAMES.iter().position(|&n| n == name)?;
    let mut lat = [0.0; LATENT_SIZE];
    lat[i] = 1.0;
    Some(lat)
}

fn tube_pigment(name: &str) -> Option<&'static str> {
    Some(match name {
        "lead white" => "LeadWhite",
        "zinc white" => "ZincWhite",
        "bone black" => "BoneBlack",
        "cobalt blue" => "CobaltBlue",
        "ultramarine blue" => "UltramarineBlue",
        "Prussian blue" => "PrussianBlue",
        "vermilion" | "orange vermilion" | "Chinese vermilion" => "Vermillion",
        "chrome yellow" => "ChromeYellow",
        "lemon chrome" => "ChromeYellowOtero",
        "viridian" => "ViridianGreen",
        "emerald green" => "EmeraldGreen",
        "red lead" => "Minium",
        "carmine lake" => "Cochineal",
        _ => return None,
    })
}

pub fn tube(name: &str) -> Option<[f32; LATENT_SIZE]> { measured(tube_pigment(name)?) }

pub fn tube9(name: &str) -> Option<[f32; LATENT_SIZE]> {
    if let Some(lat) = tube(name) { return Some(lat); }
    let i = researched::RESEARCHED_TUBES.iter().position(|&n| n == name)?;
    let mut lat = [0.0; LATENT_SIZE];
    lat[LEGACY_LATENT_SIZE + i] = 1.0;
    Some(lat)
}

pub fn tube_strength(name: &str) -> Option<f32> {
    let pig = tube_pigment(name)?;
    let p = NAMES.iter().position(|&n| n == pig)?;
    Some(f32_at(MEASURED, COEFFICIENT_BYTES + p * 4))
}

pub fn identity() -> u64 {
    static ID: OnceLock<u64> = OnceLock::new();
    *ID.get_or_init(|| {
        let mut h = Sha256::new();
        h.update(b"Stillwet mixer/latent21/km-linear/measured-ks/finite100um/reference07A/constant-weights/additive-linear-rgb/v5");
        h.update(MEASURED);
        h.update(REFERENCE);
        h.update(INVERSE);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    })
}

pub fn identity9() -> u64 {
    static ID9: OnceLock<u64> = OnceLock::new();
    *ID9.get_or_init(|| {
        let mut h = Sha256::new();
        h.update(identity().to_le_bytes());
        h.update(b"extensive-pigment-and-residual/volume-strength/unit-measured-tubes/v2");
        h.update(b"opacity-constrained-rgb-tube-proxies/joint-earth-tints/catalog-inputs/v4");
        h.update(b"physical-volume-ks/dark-calibration/retained-backing/v2");
        h.update(CALIBRATED);
        h.update(DENSITIES);
        h.update(b"independent-researched-ks/legacy18-residual3-extension/tuple-f32/v1");
        h.update((NINE_LATENT_SIZE as u64).to_le_bytes());
        for name in researched::RESEARCHED_TUBES {
            h.update((name.len() as u64).to_le_bytes());
            h.update(name.as_bytes());
        }
        h.update(RESEARCHED);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    })
}

pub fn film_identity() -> u64 {
    static FILM_ID: OnceLock<u64> = OnceLock::new();
    *FILM_ID.get_or_init(|| {
        let mut h = Sha256::new();
        h.update(identity9().to_le_bytes());
        h.update(b"film25um/spectral-backing/transmitted-residual/v2");
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    })
}

pub fn identity10() -> u64 {
    static ID10: OnceLock<u64> = OnceLock::new();
    *ID10.get_or_init(|| {
        let mut h = Sha256::new();
        h.update(identity9().to_le_bytes());
        h.update(b"smooth-measured-ks/lbnl-cadmiums/lightness-scatter-rgb-tubes/v1");
        h.update(CALIBRATED10);
        h.update(RESEARCHED10);
        h.update(TINTS10);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    })
}

/// Covers engine 9's film tables too, so it also stands for every mixer in this build.
pub fn film_identity10() -> u64 {
    static FILM_ID10: OnceLock<u64> = OnceLock::new();
    *FILM_ID10.get_or_init(|| {
        let mut h = Sha256::new();
        h.update(identity10().to_le_bytes());
        h.update(film_identity().to_le_bytes());
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    })
}

pub fn encode(rgb: &Rgb) -> [f32; LATENT_SIZE] {
    let c = inverse(rgb.map(linear_to_srgb));
    let mut lat = [0.0; LATENT_SIZE];
    lat[..PRIMARIES].copy_from_slice(&[c[0], c[1], c[2], c[3], (1.0 - c.iter().sum::<f32>()).max(0.0)]);
    let base = pigment_rgb(&lat);
    for k in 0..3 { lat[PIGMENTS + k] = rgb[k] - base[k]; }
    lat
}

pub fn encode9(rgb: &Rgb) -> [f32; LATENT_SIZE] {
    let mut lat = encode(rgb);
    lat[PIGMENTS..].fill(0.0);
    let base = decode9(&lat);
    for k in 0..3 { lat[PIGMENTS + k] = rgb[k] - base[k]; }
    lat
}

/// Engine 10: the latent and scattering per coat of a tube in `TINTED_TUBES`.
pub fn tinted_tube10(name: &str, hiding: f32) -> Option<([f32; LATENT_SIZE], f32)> {
    let mut lat = [0.0; LATENT_SIZE];
    lat[NINE_LATENT_SIZE + TINTED_TUBES.iter().position(|&n| n == name)?] = 1.0;
    Some((lat, Model::Ten.scatter_for_hiding(&lat, hiding)))
}

/// Engine 10: a color-only tube's latent and its scattering per coat, which its hiding sets apart from its strength.
pub fn encode_tube10(rgb: &Rgb, hiding: f32) -> ([f32; LATENT_SIZE], f32) {
    // A contrast ratio needs some light off the paint: pure black takes a near black's scattering.
    let lit = rgb.map(|v| v.max(2e-3));
    (rgb10::encode(*rgb), Model::Ten.scatter_for_hiding(&rgb10::encode(lit), hiding))
}

pub fn encode_tube9(rgb: &Rgb, hiding: f32) -> [f32; LATENT_SIZE] { proxy::encode(*rgb, hiding) }

pub fn tube_strength9(name: &str) -> Option<f32> {
    if researched::RESEARCHED_TUBES.contains(&name) && tube_pigment(name).is_none() { return Some(1.0); }
    let pig = tube_pigment(name)?;
    let p = NAMES.iter().position(|&n| n == pig)?;
    Some(f32_at(CALIBRATED, COEFFICIENT_BYTES + p * 4))
}

pub fn measured_density9(name: &str) -> Option<f32> {
    let p = NAMES.iter().position(|&n| n == name)?;
    Some(f32_at(DENSITIES, p * 4))
}

fn normalized9(lat: &[f32; LATENT_SIZE]) -> [f32; LATENT_SIZE] {
    let total: f32 = lat[..PIGMENTS].iter().chain(&lat[LEGACY_LATENT_SIZE..]).map(|c| c.max(0.0)).sum();
    if total <= 0.0 { [0.0; LATENT_SIZE] } else { lat.map(|c| c / total) }
}

fn reference_spectrum() -> &'static Spectrum {
    static REF: OnceLock<Spectrum> = OnceLock::new();
    REF.get_or_init(|| std::array::from_fn(|w| f32_at(REFERENCE, w * 4)))
}

fn film_to_rgb(p: &SpectralPigment) -> Rgb {
    let rg = reference_spectrum();
    let r = std::array::from_fn(|w| outside(film(p.k[w], p.s[w], rg[w])));
    to_rgb(&r).map(|v| v.clamp(0.0, 1.0))
}

pub fn decode9(lat: &[f32; LATENT_SIZE]) -> Rgb { Model::Nine.decode(lat) }

fn accum_ks(k: &mut Spectrum, s: &mut Spectrum, table: &[[Spectrum; 2]], weights: &[f32], inv_tot: f32) {
    for (p, coeff) in table.iter().enumerate() {
        let c = weights[p].max(0.0) * inv_tot;
        if c == 0.0 { continue; }
        for w in 0..N {
            k[w] += c * coeff[0][w];
            s[w] += c * coeff[1][w];
        }
    }
}

pub fn pigment9(lat: &[f32; LATENT_SIZE]) -> SpectralPigment { Model::Nine.pigment(lat) }

pub fn scattering9(lat: &[f32; LATENT_SIZE]) -> f32 { Model::Nine.scattering(lat) }

pub fn over9(lat: &[f32; LATENT_SIZE], scatter: f32, under: Rgb, coats: f32) -> Rgb { Model::Nine.over(lat, scatter, under, coats) }

pub fn decode(lat: &[f32; LATENT_SIZE]) -> Rgb {
    let base = pigment_rgb(lat);
    std::array::from_fn(|k| (base[k] + lat[PIGMENTS + k]).clamp(0.0, 1.0))
}

pub fn lerp(a: &Rgb, b: &Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 { return *a; }
    if t == 1.0 { return *b; }
    let (a, b) = (encode(a), encode(b));
    decode(&std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t))
}

fn pigment_rgb(lat: &[f32; LATENT_SIZE]) -> Rgb { film_to_rgb(&pigment(lat)) }

/// The latent's two-constant coefficients, per 100 µm of tube paint.
pub fn pigment(lat: &[f32; LATENT_SIZE]) -> SpectralPigment {
    static COEFFS: OnceLock<[[Spectrum; 2]; PIGMENTS]> = OnceLock::new();
    let (mut k, mut s) = ([0.0; N], [0.0; N]);
    let total = lat[..PIGMENTS].iter().map(|c| c.max(0.0)).sum::<f32>().max(1e-12);
    accum_ks(&mut k, &mut s, COEFFS.get_or_init(|| load_ks(MEASURED)), &lat[..PIGMENTS], 1.0 / total);
    SpectralPigment { k, s }
}

#[inline]
fn outside(r: f32) -> f32 { (1.0 - 0.04) * (1.0 - 0.49) * r / (1.0 - 0.49 * r) }

#[inline]
fn inside(r: f32) -> f32 { r / ((1.0 - 0.04) * (1.0 - 0.49) + 0.49 * r) }

#[derive(Clone, Copy)]
pub(crate) struct Backing {
    pub reflectance: Spectrum,
    pub residual: Rgb,
    pub color: Rgb,
}

impl Default for Backing {
    fn default() -> Self { Self { reflectance: [0.0; N], residual: [0.0; 3], color: [-1.0; 3] } }
}

// A small baked passage should not allocate a full spectral image. Each
// group fits in 4 KiB at 38 wavelengths. Rows are independent for Rayon.
const GROUP: usize = 23;
#[derive(Clone)]
pub(crate) struct BackingRow(Vec<Option<Box<[Backing; GROUP]>>>);

impl BackingRow {
    pub fn new(width: usize) -> Self { Self(vec![None; width.div_ceil(GROUP)]) }
    pub fn get(&self, x: usize) -> Backing {
        self.0[x / GROUP].as_ref().map_or_else(Backing::default, |p| p[x % GROUP])
    }
    pub fn at_mut(&mut self, x: usize) -> &mut Backing {
        let page = self.0[x / GROUP].get_or_insert_with(|| Box::new([Backing::default(); GROUP]));
        &mut page[x % GROUP]
    }
}

impl crate::Canvas {
    pub(crate) fn backing_pixels(&self) -> impl Iterator<Item = Backing> {
        self.backing.iter().flat_map(|row| (0..self.f.w).map(|x| row.get(x)))
    }
}

impl Backing {
    pub fn under(self, color: Rgb) -> Self {
        if self.color == color { self } else { Self { reflectance: from_rgb(color), residual: [0.0; 3], color } }
    }

    pub fn over(mut self, model: Model, lat: &[f32; LATENT_SIZE], scatter: f32, coats: f32, cover: f32) -> Self {
        if coats <= 0.0 || scatter <= 0.0 || cover.is_nan() || cover <= 0.0 { return self; }
        let cover = cover.min(1.0);
        let p = model.pigment(lat);
        let mean_s = p.s.iter().sum::<f32>() / N as f32;
        let x = (coats / cover).min(1e4) * scatter / mean_s.max(1e-12);
        let mut transmission = [0.0; N];
        let reflectance = std::array::from_fn(|w| {
            let sub = self.reflectance[w] as f64;
            let sub = sub / ((1.0 - 0.04) * (1.0 - 0.49) + 0.49 * sub);
            let (k, s, x) = (p.k[w] as f64, p.s[w] as f64, x as f64);
            let (r, t) = if s < 1e-6 {
                (0.0, (-k * x).exp())
            } else {
                let a = 1.0 + k / s;
                let b = (a * a - 1.0).max(0.0).sqrt();
                if b < 1e-3 {
                    let sx = s * x;
                    (sx / (1.0 + a * sx), 1.0 / (1.0 + a * sx))
                } else {
                    let bsx = (b * s * x).min(40.0);
                    let em = (-bsx).exp();
                    let em2 = em * em;
                    let (sh2, ch2) = (1.0 - em2, 1.0 + em2);
                    let c2 = a * sh2 + b * ch2;
                    (sh2 / c2, 2.0 * b * em / c2)
                }
            };
            transmission[w] = (t * t) as f32;
            let r = r + t * t * sub / (1.0 - r * sub).max(1e-6);
            ((1.0 - 0.04) * (1.0 - 0.49) * r / (1.0 - 0.49 * r)) as f32
        });
        let transmitted = to_rgb(&transmission);
        let residual: Rgb = std::array::from_fn(|k| self.residual[k] + (1.0 - transmitted[k]).clamp(0.0, 1.0) * (lat[PIGMENTS + k] - self.residual[k]));
        let rgb = to_rgb(&reflectance);
        self.color = std::array::from_fn(|k| self.color[k] + ((rgb[k] + residual[k]).clamp(0.0, 1.0) - self.color[k]) * cover);
        for w in 0..N { self.reflectance[w] = if cover == 1.0 { reflectance[w] } else { self.reflectance[w] + cover * (reflectance[w] - self.reflectance[w]) }; }
        for k in 0..3 { self.residual[k] = if cover == 1.0 { residual[k] } else { self.residual[k] + cover * (residual[k] - self.residual[k]) }; }
        self
    }

    pub fn over_wet(self, model: Model, lat: &crate::wet::Latent, scatter: f32, coats: f32, cover: f32) -> Self {
        if lat.layers.is_empty() { return self.over(model, &normalized9(lat), scatter, coats, cover); }
        if coats <= 0.0 || scatter <= 0.0 || cover.is_nan() || cover <= 0.0 { return self; }
        let cover = cover.min(1.0);
        let mean: f32 = lat.layers.iter().map(|l| l.share * l.hide[0]).sum();
        let scale = if mean > 0.0 { scatter / mean } else { 1.0 };
        let mut over = lat.layers.iter().fold(self, |b, l| {
            b.over(model, &normalized9(&l.lat), l.hide[0] * scale, (coats * l.share / cover).min(1e4), 1.0)
        });
        if cover < 1.0 {
            for w in 0..N { over.reflectance[w] = self.reflectance[w] + cover * (over.reflectance[w] - self.reflectance[w]); }
            for k in 0..3 { over.residual[k] = self.residual[k] + cover * (over.residual[k] - self.residual[k]); }
            over.color = std::array::from_fn(|k| self.color[k] + (over.color[k] - self.color[k]) * cover);
        }
        over
    }
}

pub fn over(lat: &[f32; LATENT_SIZE], scatter: f32, under: Rgb, coats: f32) -> Rgb {
    if coats <= 0.0 || scatter <= 0.0 { return under; }
    let p = pigment(lat);
    let mean_s = p.s.iter().sum::<f32>() / N as f32;
    let x = coats * scatter / mean_s.max(1e-12);
    let sub = from_rgb(under).map(inside);
    let mut transmission = [0.0; N];
    let reflectance = std::array::from_fn(|w| {
        let (r, t) = crate::pigment::layer1(p.k[w], p.s[w], x);
        transmission[w] = t * t;
        outside(r + t * t * sub[w] / (1.0 - r * sub[w]).max(1e-6))
    });
    let (rgb, transmitted) = (to_rgb(&reflectance), to_rgb(&transmission));
    std::array::from_fn(|k| (rgb[k] + lat[PIGMENTS + k] * (1.0 - transmitted[k]).clamp(0.0, 1.0)).clamp(0.0, 1.0))
}

fn film(k: f32, s: f32, rg: f32) -> f32 {
    let tau2 = k * (k + 2.0 * s);
    let tau = tau2.sqrt();
    if tau < 1e-3 {
        let u = 1.0 - tau2 / 3.0;
        return (rg + (s * (1.0 - rg) - rg * k) * u) / (1.0 + (k + s * (1.0 - rg)) * u);
    }
    let (r, e) = (s / (k + s + tau), (-2.0 * tau).exp());
    let (a, b) = (1.0 - rg * r, r - rg);
    (r * a - b * e) / (a - r * b * e)
}

fn inverse(at: [f32; 3]) -> [f32; PRIMARIES - 1] {
    let p = at.map(|v| v.clamp(0.0, 1.0) * (INVERSE_SIZE - 1) as f32);
    let lo = p.map(|v| (v as usize).min(INVERSE_SIZE - 2));
    let t: [f32; 3] = std::array::from_fn(|k| p[k] - lo[k] as f32);
    let mut out = [0.0; PRIMARIES - 1];
    for corner in 0..8 {
        let (mut weight, mut index) = (1.0, 0);
        for k in 0..3 {
            let bit = (corner >> k) & 1;
            weight *= if bit == 0 { 1.0 - t[k] } else { t[k] };
            index = index * INVERSE_SIZE + lo[k] + bit;
        }
        for (ch, val) in out.iter_mut().enumerate() {
            let off = (index * (PRIMARIES - 1) + ch) * 2;
            *val += weight * u16::from_le_bytes(INVERSE[off..off + 2].try_into().unwrap()) as f32 / 65535.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::hex;

    #[test]
    fn mixer_films_roundtrip_and_researched_tubes() {
        let mut pal = crate::Palette::new("study", crate::palette::catalog());
        (pal.engine, pal.glaze_film) = (crate::PIGMENT_MIXER, true);
        let idx = |name: &str| pal.tubes.iter().position(|t| t.name == name).unwrap();
        let paint = pal.pile(vec![(idx("chrome yellow"), 1.0)]).paint(0.0);
        let expected = paint.over([0.85; 3], 0.2);
        let mut c = crate::Canvas::new_window(4, 1.0, [0.85; 3], None).with_engine(crate::PIGMENT_MIXER).with_glaze_film(true);
        for _ in 0..4 {
            c.wet.vol.fill(0.05); c.wet.lat.fill(paint.latent()); c.wet.hide.fill(paint.prop()); c.wet.dirty = Some((0, 0, 4, 4));
            let wet = c.look_px(0);
            c.dry();
            assert_eq!(wet, c.px[0]);
        }
        assert!((0..3).all(|k| (c.px[0][k] - expected[k]).abs() < 2e-5));
        for name in researched::RESEARCHED_TUBES {
            assert!(tube(name).is_none() && tube9(name).is_some());
        }
        let legacy = encode(&hex("#365b7e"));
        let mut ext = legacy; ext[LEGACY_LATENT_SIZE..].fill(2.0);
        assert_eq!(decode(&legacy), decode(&ext));
        for rg in [0.0, 0.5, 1.0] {
            assert_eq!(film(0.0, 0.0, rg), rg);
            assert!((film(0.3, 0.0, rg) - rg * (-0.6f32).exp()).abs() < 2e-6);
        }
    }
}
