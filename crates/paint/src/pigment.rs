//! Kubelka–Munk pigments (Curtis et al. 1997 §5.1).

use crate::color::Rgb;

#[inline]
pub fn ks_of(r: f32) -> f32 { let r = r.clamp(0.002, 0.995); (1.0 - r) * (1.0 - r) / (2.0 * r) }

pub fn hiding_of(r: f32, s: f32) -> f32 {
    let p = Pigment { k: [s * ks_of(r); 3], s: [s; 3] };
    (p.over([0.0; 3], 1.0)[0] / p.over([1.0; 3], 1.0)[0].max(1e-6)).clamp(0.0, 1.0)
}

pub fn scatter_for(r: f32, hiding: f32) -> f32 {
    let h = hiding.clamp(1e-4, 0.9995);
    let (mut lo, mut hi) = (-9.0f32, 9.0f32);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if hiding_of(r, mid.exp()) < h { lo = mid; } else { hi = mid; }
    }
    (0.5 * (lo + hi)).exp()
}

#[inline]
pub(crate) fn ks_from_appearance(rw: f32, rb: f32) -> (f32, f32) {
    let rw = rw.clamp(0.004, 0.996);
    let rb = rb.clamp(0.001, rw - 0.002);
    let a = 0.5 * (rw + (rb - rw + 1.0) / rb);
    let b = (a * a - 1.0).max(1e-8).sqrt();
    let z = (b * b - (a - rw) * (a - 1.0)) / (b * (1.0 - rw));
    let s = (0.5 * ((z + 1.0) / (z - 1.0).max(1e-8)).ln() / b).max(0.0);
    (s * (a - 1.0), s)
}

#[inline]
pub(crate) fn layer1(k: f32, s: f32, x: f32) -> (f32, f32) {
    if s < 1e-6 { return (0.0, (-k * x).exp()); }
    let a = 1.0 + k / s;
    let b = (a * a - 1.0).max(0.0).sqrt();
    if b < 1e-3 {
        let sx = s * x;
        return (sx / (1.0 + a * sx), 1.0 / (1.0 + a * sx));
    }
    let bsx = (b * s * x).min(40.0);
    if bsx < 1e-3 {
        let c = a * bsx + b;
        return (bsx / c, b / c);
    }
    let em = (-bsx).exp();
    let em2 = em * em;
    let (sh2, ch2) = (1.0 - em2, 1.0 + em2);
    let c2 = a * sh2 + b * ch2;
    (sh2 / c2, 2.0 * b * em / c2)
}

#[derive(Clone, Copy, Debug)]
pub struct Pigment { pub k: Rgb, pub s: Rgb }

impl Pigment {
    pub fn from_appearance(on_white: Rgb, on_black: Rgb) -> Self {
        let (mut k, mut s) = ([0.0; 3], [0.0; 3]);
        for i in 0..3 { (k[i], s[i]) = ks_from_appearance(on_white[i], on_black[i]); }
        Pigment { k, s }
    }
    pub fn masstone(r: Rgb, s: f32) -> Self {
        let s = s.max(1e-6);
        Pigment { k: [s * ks_of(r[0]), s * ks_of(r[1]), s * ks_of(r[2])], s: [s; 3] }
    }
    pub fn masstone_color(&self) -> Rgb {
        std::array::from_fn(|i| {
            if self.s[i] < 1e-9 { return 0.0; }
            let a = 1.0 + self.k[i] / self.s[i];
            a - (a * a - 1.0).max(0.0).sqrt()
        })
    }
    pub fn transparent(color: Rgb) -> Self { Self::with_hiding(color, 0.06) }
    pub fn varnish(color: Rgb) -> Self { Self::with_hiding(color, 0.004) }
    pub fn semi(color: Rgb) -> Self { Self::with_hiding(color, 0.45) }
    pub fn opaque(color: Rgb) -> Self { Self::with_hiding(color, 0.92) }
    pub fn with_hiding(color: Rgb, hiding: f32) -> Self { Self::from_appearance(color, color.map(|v| v * hiding)) }

    #[inline]
    pub fn layer(&self, x: f32) -> (Rgb, Rgb) {
        if x <= 0.0 { return ([0.0; 3], [1.0; 3]); }
        let (mut r, mut t) = ([0.0; 3], [1.0; 3]);
        for i in 0..3 { (r[i], t[i]) = layer1(self.k[i], self.s[i], x); }
        (r, t)
    }

    #[inline]
    pub fn over(&self, sub: Rgb, x: f32) -> Rgb {
        if x <= 0.0 { return sub; }
        let (r, t) = self.layer(x);
        std::array::from_fn(|i| r[i] + t[i] * t[i] * sub[i] / (1.0 - r[i] * sub[i]).max(1e-6))
    }
}
