//! Which mixer a paint, tool or canvas uses, and the calls that depend on it.

use super::*;

/// Engines 1–8 mix normalized legacy latents. Engine 9 and 10 mix extensive ones, each with its own tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize), serde(into = "u8", try_from = "u8"))]
#[repr(u8)]
pub enum Model { #[default] Legacy, Nine, Ten }

// One byte, 0 and 1 as the boolean this replaced, so engine-9 tool snapshots keep their format.
impl From<Model> for u8 { fn from(m: Model) -> u8 { m as u8 } }
impl TryFrom<u8> for Model {
    type Error = &'static str;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v { 0 => Ok(Self::Legacy), 1 => Ok(Self::Nine), 2 => Ok(Self::Ten), _ => Err("unknown pigment mixer") }
    }
}

impl Model {
    pub fn of(engine: u32) -> Self {
        if engine >= crate::MEASURED_MIXER { Self::Ten } else if engine >= crate::PIGMENT_MIXER { Self::Nine } else { Self::Legacy }
    }
    /// Whether latents hold pigment amounts over the full width.
    #[inline] pub fn extensive(self) -> bool { self != Self::Legacy }
    #[inline] pub fn latent_len(self) -> usize { match self { Self::Legacy => LEGACY_LATENT_SIZE, Self::Nine => NINE_LATENT_SIZE, Self::Ten => LATENT_SIZE } }

    pub fn encode(self, rgb: &Rgb) -> [f32; LATENT_SIZE] {
        match self { Self::Legacy => encode(rgb), Self::Nine => encode9(rgb), Self::Ten => rgb10::encode(*rgb) }
    }
    pub fn decode(self, lat: &[f32; LATENT_SIZE]) -> Rgb {
        if self == Self::Legacy { return decode(lat); }
        let lat = normalized9(lat);
        let base = film_to_rgb(&self.pigment(&lat));
        std::array::from_fn(|k| (base[k] + lat[PIGMENTS + k]).clamp(0.0, 1.0))
    }
    pub fn over(self, lat: &[f32; LATENT_SIZE], scatter: f32, under: Rgb, coats: f32) -> Rgb {
        if self == Self::Legacy { return over(lat, scatter, under, coats); }
        Backing::default().under(under).over(self, &normalized9(lat), scatter, coats, 1.0).color
    }
    /// K and S per 100 µm of tube paint.
    pub fn pigment(self, lat: &[f32; LATENT_SIZE]) -> SpectralPigment {
        static NINE: OnceLock<Tables> = OnceLock::new();
        static TEN: OnceLock<Tables> = OnceLock::new();
        static TINTS: OnceLock<[[Spectrum; 2]; TINTED_TUBES.len()]> = OnceLock::new();
        let (measured, researched) = match self {
            Self::Legacy => return pigment(lat),
            Self::Nine => NINE.get_or_init(|| (load_ks(CALIBRATED), load_ks(RESEARCHED))),
            Self::Ten => TEN.get_or_init(|| (load_ks(CALIBRATED10), load_ks(RESEARCHED10))),
        };
        let (mut k, mut s) = ([0.0; N], [0.0; N]);
        accum_ks(&mut k, &mut s, measured, &lat[..PIGMENTS], 1.0);
        accum_ks(&mut k, &mut s, researched, &lat[LEGACY_LATENT_SIZE..NINE_LATENT_SIZE], 1.0);
        if self == Self::Ten { accum_ks(&mut k, &mut s, TINTS.get_or_init(|| load_ks(TINTS10)), &lat[NINE_LATENT_SIZE..], 1.0); }
        SpectralPigment { k, s }
    }
    /// Mean scattering per coat.
    pub fn scattering(self, lat: &[f32; LATENT_SIZE]) -> f32 {
        self.pigment(lat).s.iter().sum::<f32>() / N as f32 * crate::COAT_UM / 100.0
    }
    /// The scattering per coat at which one coat of `lat` has the contrast ratio `hiding`.
    pub(super) fn scatter_for_hiding(self, lat: &[f32; LATENT_SIZE], hiding: f32) -> f32 {
        let start = self.scattering(lat);
        let (mut lo, mut hi) = (-9.0f32, 9.0f32);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            let s = start * mid.exp();
            let ratio = luminance(self.over(lat, s, [0.0; 3], 1.0)) / luminance(self.over(lat, s, [1.0; 3], 1.0)).max(1e-6);
            if ratio < hiding.clamp(1e-4, 0.9995) { lo = mid; } else { hi = mid; }
        }
        start * (0.5 * (lo + hi)).exp()
    }
    pub fn identity(self) -> u64 { match self { Self::Legacy => identity(), Self::Nine => identity9(), Self::Ten => identity10() } }
    /// The mixer that wrote a checkpoint with this (accepted) identity.
    pub(crate) fn with_identity(id: u64) -> Self {
        [Self::Legacy, Self::Ten].into_iter().find(|m| m.identity() == id || (*m == Self::Ten && m.film_identity() == id)).unwrap_or(Self::Nine)
    }
    pub fn film_identity(self) -> u64 { if self == Self::Ten { film_identity10() } else { film_identity() } }
}

type Tables = ([[Spectrum; 2]; PIGMENTS], [[Spectrum; 2]; researched::RESEARCHED_TUBES.len()]);
