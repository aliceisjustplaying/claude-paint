//! Wet paint sitting on top of the dry picture.

use crate::canvas::Canvas;
use crate::color::{Rgb, luminance};
use crate::pigment::{Pigment, hiding_of, scatter_for};

pub const LAT: usize = crate::mixer::LATENT_SIZE;
pub type Prop = [f32; 10];
pub const PACKED_OIL: f32 = 0.7;
pub const DRAINED_FLOOR: f32 = 0.6;
pub const OIL_VOLUME: f32 = 0.54;
const BEAD_ASPECT: f32 = 0.5;

#[derive(Clone, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
#[repr(C)]
pub struct Latent {
    #[cfg_attr(feature = "replay-effects", serde(with = "latent_array"))]
    pub color: [f32; LAT],
    pub parts: Vec<(usize, f32)>,
    #[cfg_attr(feature = "replay-effects", serde(skip))]
    pub(crate) layers: Vec<Layer>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "replay-effects", derive(serde::Serialize, serde::Deserialize))]
pub(crate) struct Layer { pub(crate) share: f32, pub(crate) lat: Latent, pub(crate) hide: Prop }

impl Default for Latent { fn default() -> Self { Self::from_color([0.0; LAT]) } }

#[cfg(feature = "replay-effects")]
mod latent_array {
    use super::LAT;
    use serde::{Deserializer, Serializer, de::{Error, SeqAccess, Visitor}, ser::SerializeTuple};

    pub fn serialize<S: Serializer>(color: &[f32; LAT], serializer: S) -> Result<S::Ok, S::Error> {
        let mut tuple = serializer.serialize_tuple(LAT)?;
        for value in color { tuple.serialize_element(value)?; }
        tuple.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; LAT], D::Error> {
        struct Array;
        impl<'de> Visitor<'de> for Array {
            type Value = [f32; LAT];
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{LAT} latent floats") }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut color = [0.0; LAT];
                for (i, value) in color.iter_mut().enumerate() {
                    *value = seq.next_element()?.ok_or_else(|| A::Error::invalid_length(i, &self))?;
                }
                Ok(color)
            }
        }
        deserializer.deserialize_tuple(LAT, Array)
    }
}

impl std::fmt::Debug for Latent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let width = if self.color[crate::mixer::LEGACY_LATENT_SIZE..].iter().all(|&c| c == 0.0) { crate::mixer::LEGACY_LATENT_SIZE } else { LAT };
        let color = &self.color[..width];
        if self.parts.is_empty() { color.fmt(f) } else { f.debug_tuple("Latent").field(&color).field(&self.parts).finish() }
    }
}

impl std::ops::Deref for Latent { type Target = [f32; LAT]; fn deref(&self) -> &Self::Target { &self.color } }
impl std::ops::DerefMut for Latent { fn deref_mut(&mut self) -> &mut Self::Target { &mut self.color } }

impl Latent {
    pub fn from_color(color: [f32; LAT]) -> Self { Self { color, parts: Vec::new(), layers: Vec::new() } }

    pub(crate) fn layers(&self, volume: f32, hide: Prop) -> Vec<Layer> {
        if self.layers.is_empty() { return vec![Layer { share: volume, lat: self.clone(), hide }]; }
        let scatter: f32 = self.layers.iter().map(|l| l.share * l.hide[0]).sum();
        let scale = if scatter > 0.0 { hide[0] / scatter } else { 1.0 };
        self.layers.iter().cloned().map(|mut l| { l.share *= volume; l.hide[0] *= scale; l }).collect()
    }

    pub(crate) fn from_layers(mut layers: Vec<Layer>) -> (f32, Self, Prop) {
        layers.retain(|l| l.share > 0.0);
        let (mut volume, mut lat, mut hide) = (0.0, Self::default(), [0.0; 10]);
        for layer in &layers { mix_into(&mut volume, &mut lat, &mut hide, layer.share, &layer.lat, layer.hide); }
        if layers.len() > 1 {
            for layer in &mut layers { layer.share /= volume; }
            lat.layers = layers;
        }
        (volume, lat, hide)
    }

    pub(crate) fn split_top(&self, volume: f32, hide: Prop, take: f32, drain: bool) -> (Vec<Layer>, Vec<Layer>) {
        let (mut below, mut top, mut left) = (self.layers(volume, hide), Vec::new(), take.min(volume).max(0.0));
        while left > 0.0 {
            let Some(mut layer) = below.pop() else { break };
            let amount = left.min(layer.share);
            left -= amount;
            let mut remaining = layer.hide;
            if drain { layer.hide = crate::bristle::take_from(&mut remaining, layer.share, amount); }
            if amount < layer.share {
                let mut rest = layer.clone();
                rest.hide = remaining;
                rest.share -= amount;
                below.push(rest);
            }
            layer.share = amount;
            top.push(layer);
        }
        top.reverse();
        (below, top)
    }

    pub(crate) fn concentrate(&mut self, factor: f32) {
        for c in &mut self.color { *c *= factor; }
        self.scale_parts(factor);
        for layer in &mut self.layers { layer.lat.concentrate(factor); layer.hide[0] *= factor; }
    }

    pub(crate) fn add_parts(&mut self, other: &Self, weight: f32) {
        for &(i, f) in &other.parts {
            if let Some(p) = self.parts.iter_mut().find(|p| p.0 == i) { p.1 += f * weight; }
            else { self.parts.push((i, f * weight)); }
        }
    }
    pub(crate) fn scale_parts(&mut self, weight: f32) { for p in &mut self.parts { p.1 *= weight; } }
    pub(crate) fn blend_parts(&mut self, other: &Self, weight: f32) {
        if !self.layers.is_empty() { self.layers = Vec::new(); }
        if self.parts.is_empty() && other.parts.is_empty() { return; }
        self.scale_parts(1.0 - weight);
        self.add_parts(other, weight);
        self.parts.retain(|p| p.1 > 0.0);
    }
}

#[derive(Clone, Debug)]
pub struct Paint {
    pub pigment_latent: Option<[f32; LAT]>,
    pub spectral_films: bool,
    pub volume_latent: bool,
    pub parts: Vec<(usize, f32)>,
    pub color: Rgb,
    pub scatter: f32,
    pub stiff: f32,
    pub drying: f32,
    pub thinner: f32,
    pub solvent: f32,
    pub oil: f32,
    pub packed: f32,
    pub floor: f32,
    pub oil_volume: f32,
}

impl Paint {
    pub fn prop(&self) -> Prop { [self.scatter, self.stiff, self.drying, self.solvent, self.oil, self.packed, self.floor, 0.0, self.oil_volume, 0.0] }
    pub fn km(color: Rgb, scatter: f32, stiff: f32) -> Self {
        Paint { pigment_latent: None, spectral_films: false, volume_latent: false, parts: Vec::new(), color, scatter, stiff, drying: 1.0, thinner: 0.0, solvent: 0.0, oil: 1.0, packed: PACKED_OIL, floor: DRAINED_FLOOR, oil_volume: OIL_VOLUME }
    }
    pub fn new(color: Rgb, hiding: f32, stiff: f32) -> Self { Self::km(color, scatter_for(luminance(color), hiding), stiff) }
    pub fn body(color: Rgb) -> Self { Self::new(color, 0.92, 1.0) }
    pub fn scumble(color: Rgb) -> Self { Self::new(color, 0.5, 0.6) }
    pub fn with_engine(mut self, engine: u32) -> Self { if self.pigment_latent.is_none() { self.volume_latent = engine >= crate::PIGMENT_MIXER; } self }
    pub fn with_hiding(self, hiding: f32) -> Self { Paint { scatter: scatter_for(luminance(self.color), hiding), ..self } }
    pub fn with_stiff(self, stiff: f32) -> Self { Paint { stiff, ..self } }
    pub fn with_drying(self, rate: f32) -> Self { Paint { drying: rate, ..self } }
    pub fn with_thinner(self, t: f32) -> Self { Paint { thinner: if t.is_nan() { 0.0 } else { t.clamp(0.0, 0.95) }, ..self } }
    pub fn thinner(&self) -> f32 { self.thinner }
    pub fn hiding(&self) -> f32 { hiding_of(luminance(self.color), self.scatter) }
    pub fn scatter(&self) -> f32 { self.scatter }
    pub fn pigment(&self) -> Pigment { Pigment::masstone(self.color, self.scatter) }
    pub fn latent(&self) -> Latent {
        Latent { color: self.pigment_latent.unwrap_or_else(|| if self.volume_latent { crate::mixer::encode9(&self.color) } else { crate::mixer::encode(&self.color) }), parts: self.parts.clone(), layers: Vec::new() }
    }
    pub fn over(&self, under: Rgb, coats: f32) -> Rgb {
        if self.spectral_films {
            return if self.volume_latent { crate::mixer::over9(&self.latent(), self.scatter, under, coats) } else { crate::mixer::over(&self.latent(), self.scatter, under, coats) };
        }
        self.pigment().over(under, coats)
    }
}

#[derive(Clone)]
pub(crate) struct Wet {
    pub(crate) vol: Vec<f32>,
    pub(crate) lat: Vec<Latent>,
    pub(crate) hide: Vec<Prop>,
    pub(crate) stroke: Vec<u32>,
    pub(crate) touched: Vec<u32>,
    pub(crate) floor: Vec<f32>,
    pub(crate) cover: Vec<f32>,
    pub(crate) current: u32,
    pub(crate) dirty: Option<(usize, usize, usize, usize)>,
    pub(crate) clock: crate::drying::Clock,
    pub(crate) solv: Vec<f32>,
    pub(crate) laid: Vec<f32>,
    pub(crate) laid_id: Vec<u32>,
}

impl Wet {
    pub fn new(n: usize) -> Self {
        Wet {
            vol: vec![0.0; n], lat: vec![Latent::default(); n],
            hide: vec![[0.0, 0.5, 1.0, 0.0, 1.0, PACKED_OIL, DRAINED_FLOOR, 0.0, OIL_VOLUME, 0.0]; n],
            stroke: vec![0; n], touched: vec![0; n], floor: vec![0.0; n], cover: vec![1.0; n],
            current: 0, dirty: None, clock: Default::default(), solv: Vec::new(), laid: Vec::new(), laid_id: Vec::new(),
        }
    }
    pub(crate) fn ensure_solvent(&mut self) {
        let n = self.vol.len();
        if self.solv.len() != n { self.solv = vec![0.0; n]; }
        if self.laid.len() != n { self.laid = vec![0.0; n]; self.laid_id = vec![0; n]; }
    }
    pub(crate) fn forget_laid(&mut self) { self.laid.fill(0.0); self.laid_id.fill(0); }
    pub(crate) fn has_solvent(&self, w: usize) -> bool {
        let Some((x0, y0, x1, y1)) = self.dirty else { return false };
        if self.solv.is_empty() { return false; }
        let (x1, h) = (x1.min(w), self.solv.len() / w.max(1));
        (y0..y1.min(h)).any(|y| self.solv[y * w + x0..y * w + x1].iter().any(|&s| s > 0.0))
    }
    pub fn touch(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
        self.dirty = Some(match self.dirty { None => (x0, y0, x1, y1), Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)) });
    }
}

#[inline]
pub fn mix_into(rv: &mut f32, rl: &mut Latent, rh: &mut Prop, v: f32, lat: &Latent, hide: Prop) {
    mix_into_n(rv, rl, rh, v, lat, hide, LAT);
}

#[inline]
pub(crate) fn mix_into_n(rv: &mut f32, rl: &mut Latent, rh: &mut Prop, v: f32, lat: &Latent, hide: Prop, lat_len: usize) {
    if v <= 0.0 { return; }
    let t = *rv + v;
    let a = v / t;
    for k in 0..lat_len { rl[k] += (lat[k] - rl[k]) * a; }
    rl.blend_parts(lat, a);
    for k in 0..rh.len() { rh[k] += (hide[k] - rh[k]) * a; }
    *rv = t;
}

pub(crate) fn over_share(pig: Pigment, under: Rgb, coats: f32, cover: f32) -> Rgb {
    if cover >= 1.0 { return pig.over(under, coats); }
    if cover.is_nan() || cover <= 0.0 { return under; }
    let o = pig.over(under, (coats / cover).min(1e4));
    [under[0] + (o[0] - under[0]) * cover, under[1] + (o[1] - under[1]) * cover, under[2] + (o[2] - under[2]) * cover]
}

pub(crate) fn over_latent(lat: &Latent, scatter: f32, under: Rgb, coats: f32, cover: f32, spectral: bool, volume_latent: bool) -> Rgb {
    if !spectral && lat.layers.is_empty() {
        let color = if volume_latent { crate::mixer::decode9(lat) } else { crate::mixer::decode(lat) };
        return over_share(Pigment::masstone(color, scatter), under, coats, cover);
    }
    if cover.is_nan() || cover <= 0.0 { return under; }
    let cover = cover.min(1.0);
    let over = if lat.layers.is_empty() {
        let t = (coats / cover).min(1e4);
        if volume_latent { crate::mixer::over9(lat, scatter, under, t) } else { crate::mixer::over(lat, scatter, under, t) }
    } else {
        let mean: f32 = lat.layers.iter().map(|l| l.share * l.hide[0]).sum();
        let scale = if mean > 0.0 { scatter / mean } else { 1.0 };
        lat.layers.iter().fold(under, |rgb, l| {
            let t = (coats * l.share / cover).min(1e4);
            if spectral {
                if volume_latent { crate::mixer::over9(&l.lat, l.hide[0] * scale, rgb, t) } else { crate::mixer::over(&l.lat, l.hide[0] * scale, rgb, t) }
            } else {
                let c = if volume_latent { crate::mixer::decode9(&l.lat) } else { crate::mixer::decode(&l.lat) };
                Pigment::masstone(c, l.hide[0] * scale).over(rgb, t)
            }
        })
    };
    std::array::from_fn(|k| under[k] + (over[k] - under[k]) * cover)
}

pub(crate) fn bead_cover(cover: f32, coats: f32, px_um: f32) -> f32 {
    if cover >= 1.0 || coats.is_nan() || coats <= 0.0 || px_um.is_nan() || px_um <= 0.0 { return cover; }
    cover.max(coats * crate::surface::COAT_UM / (BEAD_ASPECT * px_um)).min(1.0)
}

impl Canvas {
    pub(crate) fn look_px(&self, i: usize) -> Rgb {
        let v = self.wet.vol[i];
        if v < 1e-5 { return self.px[i]; }
        let cover = bead_cover(self.wet.cover[i], v, self.px_mm() * 1000.0);
        if self.spectral_films() {
            return self.backing.get(i).copied().unwrap_or_default().under(self.px[i]).over_wet(&self.wet.lat[i], self.wet.hide[i][0], v, cover).color;
        }
        over_latent(&self.wet.lat[i], self.wet.hide[i][0], self.px[i], v, cover, false, self.engine >= crate::PIGMENT_MIXER)
    }

    pub fn seen(&self) -> Vec<Rgb> {
        use rayon::prelude::*;
        if self.engine >= 4 {
            let px_um = self.px_mm() * 1000.0;
            return (0..self.px.len()).into_par_iter().map(|i| {
                if let Some(c) = self.sheet_seen(i) { return c; }
                let v = self.wet.vol[i];
                let cover = bead_cover(self.wet.cover[i], v, px_um);
                let gs = if cover > 0.0 { cover * crate::smoothstep(0.0, 0.1, v / cover) } else { 0.0 };
                crate::canvas::haze(self.look_px(i), crate::lerp(self.gloss[i], 1.0, gs))
            }).collect();
        }
        (0..self.px.len()).into_par_iter().map(|i| self.look_px(i)).collect()
    }

    pub fn under(&self, x: f32, y: f32, r: f32) -> Rgb {
        let (f, n) = (self.f, if r * self.f.scale < 1.5 { 0 } else { 2 });
        let (mut acc, mut k) = ([0.0f32; 3], 0.0f32);
        for j in -n..=n {
            for i in -n..=n {
                let (dx, dy) = (i as f32 * 0.5 * r, j as f32 * 0.5 * r);
                if n > 0 && dx * dx + dy * dy > r * r * 1.01 { continue; }
                let (px, py) = (x + dx, y + dy);
                if px < 0.0 || py < 0.0 || px >= f.width() || py >= f.height() || !f.holds(px, py) { continue; }
                let c = self.look_px(f.index(px, py));
                for q in 0..3 { acc[q] += c[q]; }
                k += 1.0;
            }
        }
        if k == 0.0 { self.look_px(f.index(x, y)) } else { [acc[0] / k, acc[1] / k, acc[2] / k] }
    }

    pub fn wet_um(&self, x: f32, y: f32) -> f32 { self.wet.vol[self.f.index(x, y)] * crate::surface::COAT_UM }
    pub fn wet_total(&self) -> f64 { self.wet.vol.iter().map(|&v| v as f64).sum::<f64>() / (self.f.scale as f64).powi(2) }
    pub fn solvent_um(&self, x: f32, y: f32) -> f32 { self.wet.solv.get(self.f.index(x, y)).copied().unwrap_or(0.0) }
    pub fn solvent_total(&self) -> f64 { self.wet.solv.iter().map(|&v| v as f64).sum::<f64>() / crate::surface::COAT_UM as f64 / (self.f.scale as f64).powi(2) }
}

#[cfg(test)]
mod latent_tests {
    use super::*;

    #[test]
    fn legacy_debug_keeps_twenty_one_lanes() {
        let mut lat = Latent::default();
        assert_eq!(format!("{lat:?}"), format!("{:?}", [0.0f32; crate::mixer::LEGACY_LATENT_SIZE]));
        lat.color[LAT - 1] = 1.0;
        assert_eq!(format!("{lat:?}"), format!("{:?}", lat.color));
    }

    #[cfg(feature = "replay-effects")]
    #[test]
    fn expanded_tuple_deserialization_is_safe_and_rejects_short_input() {
        use serde::de::value::{Error, SeqDeserializer};
        let color: [f32; LAT] = std::array::from_fn(|i| i as f32 * 0.01);
        assert_eq!(latent_array::deserialize(SeqDeserializer::<_, Error>::new(color.into_iter())).unwrap(), color);
        assert!(latent_array::deserialize(SeqDeserializer::<_, Error>::new([0.0f32; crate::mixer::LEGACY_LATENT_SIZE].into_iter())).is_err());
    }
}
