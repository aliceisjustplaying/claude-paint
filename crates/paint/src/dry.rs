//! Dry pigment optics (in air vs oil): pastel sticks and toned paper pulp.

use crate::color::Rgb;

pub fn refractive_index(name: &str) -> f32 {
    match name {
        "lead white" | "raw sienna" => 2.0,
        "zinc white" => 2.02,
        "cobalt blue" => 1.74,
        "ultramarine blue" | "ultramarine ash" | "smalt" | "pale smalt" => 1.5,
        "cerulean blue" => 1.84,
        "Prussian blue" | "Antwerp blue" => 1.56,
        "emerald green" => 1.75,
        "viridian" => 1.8,
        "chrome yellow" | "lemon chrome" => 2.4,
        "orange chrome" => 2.55,
        "barium yellow" => 1.96,
        "strontium yellow" => 1.97,
        "zinc yellow" => 1.87,
        "pale cadmium" | "cadmium yellow" | "deep cadmium" => 2.5,
        "cadmium red" => 2.6,
        "Naples yellow" => 2.15,
        "Indian yellow" | "bone black" | "bone brown" => 1.65,
        "yellow lake" => 1.55,
        "yellow ochre" | "brown ochre" | "raw umber" => 2.1,
        "Mars yellow" => 2.2,
        "red earth" | "Mars red" | "Indian red" => 2.7,
        "burnt sienna" | "Mars brown" | "Mars orange" => 2.3,
        "vermilion" | "orange vermilion" | "Chinese vermilion" => 3.0,
        "red lead" => 2.42,
        "rose madder" | "carmine lake" | "magenta" | "permanent alizarin" => 1.6,
        "cobalt violet" => 1.68,
        "vine black" => 1.9,
        _ => 1.9,
    }
}

fn mie_air(n: f32) -> (f32, f32) {
    const T: [(f32, f32, f32); 12] = [
        (1.50, 0.68, 700.0), (1.56, 0.71, 43.0), (1.65, 0.73, 9.0), (1.70, 0.80, 5.8),
        (1.74, 0.75, 3.9), (1.84, 0.82, 2.5), (2.00, 0.88, 1.9), (2.15, 0.91, 1.7),
        (2.30, 0.89, 1.6), (2.40, 1.04, 1.8), (2.45, 0.95, 1.5), (3.00, 1.03, 1.4),
    ];
    if n <= T[0].0 { return (T[0].1, T[0].2); }
    for w in T.windows(2) {
        if n <= w[1].0 {
            let u = (n - w[0].0) / (w[1].0 - w[0].0);
            return (w[0].1 + (w[1].1 - w[0].1) * u, (w[0].2.ln() + (w[1].2.ln() - w[0].2.ln()) * u).exp());
        }
    }
    (T[11].1, T[11].2)
}

pub fn carbon_ratio(name: &str) -> Option<f32> {
    match name {
        "bone black" | "bone brown" | "ivory black" => Some(9.0),
        "vine black" | "lamp black" => Some(2.4),
        _ => None,
    }
}

#[inline]
fn dry_s(n: f32, s_oil: f32, s_dry_white: f32, sigma_white: f32) -> f32 {
    if n < 0.0 { return -n * s_oil; }
    let (sigma, ratio) = mie_air(n);
    if n >= 1.9 { ratio * s_oil } else { s_dry_white * sigma / sigma_white }
}

pub fn dry_color(parts: &[(Rgb, f32, f32, f32)], s_oil_white: f32) -> Rgb {
    let total = parts.iter().map(|p| p.3).sum::<f32>().max(1e-9);
    let (sigma_w, r_w) = mie_air(2.0);
    let s_dry_w = r_w * s_oil_white;
    std::array::from_fn(|q| {
        let (mut k, mut s) = (0.0f32, 0.0f32);
        for &(m, s_oil, n, c) in parts {
            let r = m[q].clamp(1e-4, 0.9999);
            k += c / total * ((1.0 - r) * (1.0 - r) / (2.0 * r)) * s_oil;
            s += c / total * dry_s(n, s_oil, s_dry_w, sigma_w);
        }
        let ks = k / s.max(1e-9);
        1.0 + ks - (ks * ks + 2.0 * ks).sqrt()
    })
}

pub fn spectral_color(parts: &[(crate::spectral::SpectralPigment, f32, f32)], white: &crate::spectral::Spectrum) -> Rgb {
    let total = parts.iter().map(|p| p.2).sum::<f32>().max(1e-9);
    let (sigma_w, r_w) = mie_air(2.0);
    let reflectance = std::array::from_fn(|w| {
        let (mut k, mut s) = (0.0, 0.0);
        for (p, n, c) in parts {
            k += c / total * p.k[w];
            s += c / total * dry_s(*n, p.s[w], r_w * white[w], sigma_w);
        }
        crate::spectral::km(k / s.max(1e-9))
    });
    crate::spectral::to_rgb(&reflectance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_pigments_are_paler_by_their_index() {
        let (ultra, verm) = ([0.03f32, 0.04, 0.35], [0.62f32, 0.05, 0.03]);
        assert!(dry_color(&[(ultra, 0.3, 1.5, 1.0)], 1.0)[2] > ultra[2] + 0.2);
        assert!((dry_color(&[(verm, 1.0, 3.0, 1.0)], 1.0)[0] - verm[0]).abs() < 0.15);
    }
}
