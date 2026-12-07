//! Pigment mixing (Sochorová & Jamriška 2021) with measured Revigo and researched K/S tables.
//! Regenerate tables with `uv run --script scripts/build_pigment_tables.py`.

use crate::color::{Rgb, linear_to_srgb};
use crate::spectral::{N, Spectrum, SpectralPigment, from_rgb, to_rgb};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

mod proxy;
mod researched;
#[cfg(test)]
mod calibration;

pub const LEGACY_LATENT_SIZE: usize = 21;
pub const LATENT_SIZE: usize = LEGACY_LATENT_SIZE + researched::RESEARCHED_TUBES.len();
const PRIMARIES: usize = 5;
const PIGMENTS: usize = 18;
const INVERSE_SIZE: usize = 33;
const INVERSE: &[u8; INVERSE_SIZE * INVERSE_SIZE * INVERSE_SIZE * 2 * (PRIMARIES - 1)] = include_bytes!("mixer/inverse.bin");
const COEFFICIENT_BYTES: usize = PIGMENTS * 2 * N * 4;
const MEASURED: &[u8; COEFFICIENT_BYTES + PIGMENTS * 4] = include_bytes!("mixer/measured.bin");
const CALIBRATED: &[u8; COEFFICIENT_BYTES + PIGMENTS * 4] = include_bytes!("mixer/calibrated.bin");
const DENSITIES: &[u8; PIGMENTS * 4] = include_bytes!("mixer/calibrated-densities.bin");
const RESEARCHED: &[u8; researched::RESEARCHED_TUBES.len() * 2 * N * 4] = include_bytes!("mixer/researched.bin");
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
        h.update((LATENT_SIZE as u64).to_le_bytes());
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

pub fn decode9(lat: &[f32; LATENT_SIZE]) -> Rgb {
    let lat = normalized9(lat);
    let base = film_to_rgb(&pigment9(&lat));
    std::array::from_fn(|k| (base[k] + lat[PIGMENTS + k]).clamp(0.0, 1.0))
}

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

pub fn pigment9(lat: &[f32; LATENT_SIZE]) -> SpectralPigment {
    static COEFFS: OnceLock<[[Spectrum; 2]; PIGMENTS]> = OnceLock::new();
    static EXTRA: OnceLock<[[Spectrum; 2]; researched::RESEARCHED_TUBES.len()]> = OnceLock::new();
    let (mut k, mut s) = ([0.0; N], [0.0; N]);
    accum_ks(&mut k, &mut s, COEFFS.get_or_init(|| load_ks(CALIBRATED)), &lat[..PIGMENTS], 1.0);
    accum_ks(&mut k, &mut s, EXTRA.get_or_init(|| load_ks(RESEARCHED)), &lat[LEGACY_LATENT_SIZE..], 1.0);
    SpectralPigment { k, s }
}

pub fn scattering9(lat: &[f32; LATENT_SIZE]) -> f32 {
    pigment9(lat).s.iter().sum::<f32>() / N as f32 * crate::COAT_UM / 100.0
}

pub fn over9(lat: &[f32; LATENT_SIZE], scatter: f32, under: Rgb, coats: f32) -> Rgb {
    Backing::default().under(under).over(&normalized9(lat), scatter, coats, 1.0).color
}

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

impl Backing {
    pub fn under(self, color: Rgb) -> Self {
        if self.color == color { self } else { Self { reflectance: from_rgb(color), residual: [0.0; 3], color } }
    }

    pub fn over(mut self, lat: &[f32; LATENT_SIZE], scatter: f32, coats: f32, cover: f32) -> Self {
        if coats <= 0.0 || scatter <= 0.0 || cover.is_nan() || cover <= 0.0 { return self; }
        let cover = cover.min(1.0);
        let p = pigment9(lat);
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
                    let (sh, ch) = (bsx.sinh(), bsx.cosh());
                    let c = a * sh + b * ch;
                    (sh / c, b / c)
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

    pub fn over_wet(self, lat: &crate::wet::Latent, scatter: f32, coats: f32, cover: f32) -> Self {
        if lat.layers.is_empty() { return self.over(&normalized9(lat), scatter, coats, cover); }
        if coats <= 0.0 || scatter <= 0.0 || cover.is_nan() || cover <= 0.0 { return self; }
        let cover = cover.min(1.0);
        let mean: f32 = lat.layers.iter().map(|l| l.share * l.hide[0]).sum();
        let scale = if mean > 0.0 { scatter / mean } else { 1.0 };
        let mut over = lat.layers.iter().fold(self, |b, l| {
            b.over(&normalized9(&l.lat), l.hide[0] * scale, (coats * l.share / cover).min(1e4), 1.0)
        });
        if cover < 1.0 {
            for w in 0..N { over.reflectance[w] = self.reflectance[w] + cover * (over.reflectance[w] - self.reflectance[w]); }
            for k in 0..3 { over.residual[k] = self.residual[k] + cover * (over.residual[k] - self.residual[k]); }
            over.color = std::array::from_fn(|k| self.color[k] + (over.color[k] - self.color[k]) * cover);
        }
        over
    }
}

pub fn scattering(lat: &[f32; LATENT_SIZE]) -> f32 {
    pigment(lat).s.iter().sum::<f32>() / N as f32 * crate::COAT_UM / 100.0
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
    use crate::color::{hex, to_oklab};

    fn pal9(glaze_film: bool) -> crate::Palette {
        let mut p = crate::Palette::new("study", crate::palette::catalog());
        p.engine = crate::PIGMENT_MIXER;
        p.glaze_film = glaze_film;
        p
    }
    fn idx(p: &crate::Palette, name: &str) -> usize { p.tubes.iter().position(|t| t.name == name).unwrap() }
    fn oklab_dist(a: Rgb, b: Rgb) -> f32 {
        let (a, b) = (to_oklab(a), to_oklab(b));
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
    }
    fn close3(a: Rgb, b: Rgb) -> bool { (0..3).all(|k| (a[k] - b[k]).abs() < 2e-6) }

    #[test]
    fn splitting_measured_films_and_retained_backing() {
        let pal = pal9(true);
        let (yellow, white) = (idx(&pal, "chrome yellow"), idx(&pal, "lead white"));
        for (parts, under, total) in [(vec![(yellow, 1.0)], [0.85; 3], 0.2), (vec![(yellow, 0.05), (white, 0.95)], [0.5; 3], 1.0)] {
            let paint = pal.pile(parts).paint(0.0);
            let expected = paint.over(under, total);
            for n in [1, 4, 100] {
                let mut c = crate::Canvas::new_window(4, 1.0, under, None).with_engine(crate::PIGMENT_MIXER).with_glaze_film(true);
                for coat in 0..n {
                    c.wet.vol.fill(total / n as f32);
                    c.wet.lat.fill(paint.latent());
                    c.wet.hide.fill(paint.prop());
                    c.wet.dirty = Some((0, 0, c.f.w, c.f.h));
                    let wet = c.look_px(0);
                    c.dry();
                    assert_eq!(wet, c.px[0]);
                    if coat == n / 2 {
                        let mut bytes = Vec::new();
                        c.write_state(&mut bytes, "repeated film").unwrap();
                        let (restored, _) = crate::Canvas::read_state(&mut &bytes[..]).unwrap();
                        let mut rebuilt = Vec::new();
                        restored.write_state(&mut rebuilt, "repeated film").unwrap();
                        assert_eq!(bytes, rebuilt);
                        c = restored;
                    }
                }
                assert!(oklab_dist(c.px[0], expected) < 2e-6);
                if n == 4 {
                    let mut lat = paint.latent();
                    lat.layers = (0..4).map(|_| crate::wet::Layer { share: 0.25, lat: paint.latent(), hide: paint.prop() }).collect();
                    c.wet.vol.fill(total);
                    c.wet.lat.fill(lat);
                    c.wet.hide.fill(paint.prop());
                    c.wet.dirty = Some((0, 0, c.f.w, c.f.h));
                    let mut bytes = Vec::new();
                    c.write_state(&mut bytes, "retained").unwrap();
                    assert_eq!(&bytes[..8], b"PAINTC21");
                    let (mut restored, _) = crate::Canvas::read_state(&mut &bytes[..]).unwrap();
                    let wet = restored.look_px(0);
                    restored.dry();
                    assert_eq!(wet, restored.px[0]);
                    assert!(oklab_dist(restored.px[0], paint.over(under, total * 2.0)) < 2e-6);
                }
            }
        }
        for name in ["green earth", "magenta"] {
            let paint = pal.pile(vec![(idx(&pal, name), 1.0)]).paint(0.8);
            let actual = Backing::default().under([0.8; 3]).over_wet(&paint.latent(), paint.scatter, 0.5, 1.0).color;
            assert!(close3(actual, paint.over([0.8; 3], 0.5)));
        }
    }

    #[test]
    fn researched_and_measured_tubes_optics_and_transport() {
        let pal = pal9(true);
        for (i, name) in researched::RESEARCHED_TUBES.iter().enumerate() {
            assert!(tube(name).is_none());
            let lat = tube9(name).unwrap();
            assert_eq!(lat[LEGACY_LATENT_SIZE + i], 1.0);
            assert_eq!(tube_strength9(name), Some(1.0));
            let p = pigment9(&lat);
            for (ks, actual) in [p.k, p.s].iter().enumerate() {
                for (w, &v) in actual.iter().enumerate() {
                    assert_eq!(v.to_bits(), f32_at(RESEARCHED, ((i * 2 + ks) * N + w) * 4).to_bits());
                }
            }
            assert!(super::pigment(&lat).k.iter().chain(&super::pigment(&lat).s).all(|&c| c == 0.0));
        }
        let a = pal.pile(vec![(idx(&pal, "yellow ochre"), 1.0)]).paint(0.6);
        let b = pal.pile(vec![(idx(&pal, "vermilion"), 1.0)]).paint(0.0);
        let pure = pal.pile(vec![(idx(&pal, "yellow ochre"), 1.0)]).paint(0.0);
        assert!(close3(a.over([0.8; 3], 1.0), pure.over([0.8; 3], 0.4)));
        let expected: [f32; LATENT_SIZE] = std::array::from_fn(|k| (a.latent()[k] + 3.0 * b.latent()[k]) / 4.0);
        let mut knife = crate::Knife::new(200.0);
        knife.load(a.clone(), 0.1);
        knife.load(b.clone(), 0.3);
        let mut c = crate::Canvas::new_window(16, 1.0, [0.3; 3], None).with_engine(crate::PIGMENT_MIXER).with_glaze_film(true);
        c.knife(&mut knife, &[(300.0, 500.0), (700.0, 500.0)], (0.5, 0.5), Some(0.0), true, 0.0);
        assert!(c.wet_total() > 0.0);
        for (i, lat) in c.wet.lat.iter().enumerate().filter(|(i, _)| c.wet.vol[*i] > 0.0) {
            assert!((0..LATENT_SIZE).all(|k| (lat[k] - expected[k]).abs() < 2e-6), "px {i}");
        }
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "ext").unwrap();
        let (restored, _) = crate::Canvas::read_state(&mut &bytes[..]).unwrap();
        assert_eq!(restored.seen(), c.seen());
        // Legacy isolation
        let legacy = encode(&hex("#365b7e"));
        let mut ext = legacy;
        ext[LEGACY_LATENT_SIZE..].fill(2.0);
        assert_eq!(decode(&legacy), decode(&ext));
        assert_eq!(over(&legacy, 0.7, [0.8; 3], 0.3), over(&ext, 0.7, [0.8; 3], 0.3));
    }

    #[test]
    fn previews_partial_coverage_and_film_limits() {
        for rg in [0.0, 0.2, 0.9, 1.0] {
            assert_eq!(film(0.0, 0.0, rg), rg);
            assert!((film(0.3, 0.0, rg) - rg * (-0.6f32).exp()).abs() < 2e-6);
            assert!((film(20.0, 40.0, rg) - crate::spectral::km(0.5)).abs() < 2e-6);
        }
        for (engine, glaze_film, spectral) in [(8, false, false), (8, true, false), (9, false, false), (9, true, true)] {
            let mut pal = crate::Palette::new("preview", crate::palette::catalog());
            (pal.engine, pal.glaze_film) = (engine, glaze_film);
            let paint = pal.pile(vec![(idx(&pal, "Prussian blue"), 1.0)]).laid(0.8);
            let mut c = crate::Canvas::new(4, 1.0, [0.85; 3]).with_engine(engine).with_glaze_film(glaze_film);
            assert_eq!(c.spectral_films(), spectral);
            c.wet.vol.fill(0.48);
            c.wet.lat.fill(paint.latent());
            c.wet.hide.fill(paint.prop());
            c.wet.dirty = Some((0, 0, 4, 4));
            let preview = paint.over([0.85; 3], 0.48);
            assert!(close3(preview, c.look_px(0)));
            c.dry();
            assert!(close3(preview, c.px[0]));
        }
        let pal = pal9(true);
        let paint = pal.pile(vec![(idx(&pal, "Prussian blue"), 1.0)]).paint(0.8);
        let mut c = crate::Canvas::new(4, 1.0, [0.8; 3]).with_engine(crate::PIGMENT_MIXER).with_glaze_film(true);
        c.wet.vol.fill(0.15);
        c.wet.lat.fill(paint.latent());
        c.wet.hide.fill(paint.prop());
        c.wet.cover.fill(0.2);
        c.wet.dirty = Some((0, 0, 4, 4));
        let exp = paint.over([0.8; 3], 0.15 / 0.2).map(|v| 0.8 + 0.2 * (v - 0.8));
        assert!(close3(c.look_px(0), exp));
        let mut state = Vec::new();
        c.write_state(&mut state, "").unwrap();
        state[16..24].copy_from_slice(&identity().to_le_bytes());
        assert!(crate::Canvas::read_state(&mut &state[..]).is_err());
        c.dry();
        assert!(close3(c.px[0], exp));
    }

    #[test]
    fn dry_colors_roundtrip_and_palette_tints() {
        let mut pal = pal9(false);
        let white = idx(&pal, "lead white");
        for name in ["Prussian blue", "lead white", "bone black"] {
            let i = idx(&pal, name);
            let dry = pal.dry_color(&[(i, 1.0)]);
            pal.tubes[i].color = [0.5; 3];
            assert_eq!(pal.dry_color(&[(i, 1.0)]), dry);
        }
        let pal = crate::Palette::new("trace", crate::palette::catalog());
        for (i, t) in pal.tubes.iter().enumerate().filter(|(_, t)| tube(t.name).is_none()) {
            let pure = pal.dry_color(&[(i, 1.0)]);
            let trace = pal.dry_color(&[(i, 1.0 - 1e-6), (white, 1e-6)]);
            assert!(oklab_dist(pure, trace) < 1e-4, "{}", t.name);
        }
        for r in [0.0, 0.25, 0.5, 1.0] {
            for g in [0.0, 0.5, 1.0] {
                for b in [0.0, 0.5, 1.0] {
                    assert!(close3([r, g, b], decode(&encode(&[r, g, b]))));
                }
            }
        }
        let green = lerp(&hex("#172440"), &hex("#e8b21c"), 0.8 / (0.8 + 3.0 * 0.2));
        let [_, a, b] = to_oklab(green);
        assert!((110.0..170.0).contains(&b.atan2(a).to_degrees()) && a.hypot(b) > 0.05);
        let tb = crate::Palette::tube_box();
        for f in [0.2, 0.5, 0.8] {
            let [_, a, b] = to_oklab(tb.pile(vec![(idx(&tb, "lead white"), 1.0 - f), (idx(&tb, "bone black"), f)]).color);
            assert!(a.hypot(b) < 0.01 && b >= 0.0);
        }
        let white_rgb = pal.tubes[white].color;
        for t in &pal.tubes {
            assert!(oklab_dist(white_rgb, lerp(&white_rgb, &t.color, 0.01)) <= 0.33, "{}", t.name);
        }
    }
}
