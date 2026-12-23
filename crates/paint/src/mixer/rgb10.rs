//! Engine 10's latent for a paint known only by its color (notes/pigment-mixer10.md).
//!
//! The color gives the smoothest reflectance curve that shows it. Its scattering follows its lightness, anchored on
//! measured lead white. Absorption is then what makes a 100 µm film show that curve, and at most `MOST` table
//! pigments stand in for the pair, with an RGB residual for what they miss.

use super::*;
use std::collections::HashMap;
use std::sync::Mutex;

const TUBES: usize = researched::RESEARCHED_TUBES.len();
const COUNT: usize = PIGMENTS + TUBES;
const MOST: usize = 5;
/// Mean scattering per 100 µm and luminance of measured lead white, and the exponent fitted on measured mixtures.
const WHITE_SCATTER: f64 = 6.27;
const WHITE_LUMINANCE: f64 = 0.872;
const EXPONENT: f64 = 0.4;
const FLAT: f64 = 0.03;

fn slot(p: usize) -> usize { if p < PIGMENTS { p } else { p - PIGMENTS + LEGACY_LATENT_SIZE } }

fn solve<const D: usize>(mut a: [[f64; D]; D], mut b: [f64; D]) -> [f64; D] {
    for i in 0..D {
        let p = (i..D).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs())).unwrap();
        a.swap(i, p);
        b.swap(i, p);
        for r in i + 1..D {
            let f = a[r][i] / a[i][i];
            for c in i..D { a[r][c] -= f * a[i][c]; }
            b[r] -= f * b[i];
        }
    }
    for i in (0..D).rev() {
        for c in i + 1..D { b[i] -= a[i][c] * b[c]; }
        b[i] /= a[i][i];
    }
    b
}

/// The reflectance (1 + tanh z) / 2 of least curvature in z that shows `rgb`.
fn reflectance(rgb: [f64; 3]) -> [f64; N] {
    static SETUP: OnceLock<([[f64; N]; 3], [[f64; N]; N])> = OnceLock::new();
    let (show, curvature) = SETUP.get_or_init(|| {
        let mut show = [[0.0; N]; 3];
        for w in 0..N {
            let c = crate::spectral::rgb_weights(w);
            for k in 0..3 { show[k][w] = c[k]; }
        }
        let mut h = [[0.0; N]; N];
        for i in 0..N - 2 {
            for (a, x) in [1.0, -2.0, 1.0].iter().enumerate() {
                for (b, y) in [1.0, -2.0, 1.0].iter().enumerate() { h[i + a][i + b] += x * y; }
            }
        }
        // A slight pull to flat, for the ends of the spectrum that the color hardly sees.
        for i in 0..N - 1 {
            h[i][i] += FLAT;
            h[i + 1][i + 1] += FLAT;
            h[i][i + 1] -= FLAT;
            h[i + 1][i] -= FLAT;
        }
        (show, h)
    });
    let y = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).clamp(0.01, 0.9);
    let mut z = [(2.0 * y - 1.0).atanh(); N];
    let seen = |z: &[f64; N]| z.map(|v| (v.tanh() + 1.0) / 2.0);
    // Penalized Gauss-Newton: the color's weight grows until the curve shows it.
    for weight in [1e3, 1e4, 1e5, 1e6] {
        for _ in 0..12 {
            let r = seen(&z);
            let mut a = [[0.0; N]; N];
            let mut b = [0.0; N];
            for i in 0..N {
                for j in 0..N { a[i][j] = curvature[i][j]; b[i] -= curvature[i][j] * z[j]; }
                a[i][i] += 1e-6;
            }
            for k in 0..3 {
                let miss = rgb[k] - (0..N).map(|w| show[k][w] * r[w]).sum::<f64>();
                let slope: [f64; N] = std::array::from_fn(|w| show[k][w] * 2.0 * r[w] * (1.0 - r[w]));
                for i in 0..N {
                    b[i] += weight * slope[i] * miss;
                    for j in 0..N { a[i][j] += weight * slope[i] * slope[j]; }
                }
            }
            let step = solve(a, b);
            let most = step.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let scale = (1.5 / most.max(1e-12)).min(1.0);
            for w in 0..N { z[w] = (z[w] + step[w] * scale).clamp(-9.0, 9.0); }
            if most < 1e-7 { break; }
        }
    }
    seen(&z)
}

/// Least-squares nonnegative amounts of the pigments in `use_`, by coordinate descent on the normal equations.
fn amounts(gram: &[[f64; COUNT]], dot: &[f64; COUNT], use_: &[usize]) -> [f64; COUNT] {
    let mut x = [0.0; COUNT];
    for _ in 0..4000 {
        let mut moved = 0.0f64;
        for &i in use_ {
            let g: f64 = use_.iter().map(|&j| gram[i][j] * x[j]).sum();
            let next = (x[i] + (dot[i] - g) / gram[i][i]).max(0.0);
            moved = moved.max((next - x[i]).abs() / (next + 1e-3));
            x[i] = next;
        }
        if moved < 1e-7 { break; }
    }
    x
}

pub(super) fn encode(rgb: Rgb) -> [f32; LATENT_SIZE] {
    let rgb = rgb.map(|v| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) });
    static CACHE: OnceLock<Mutex<HashMap<[u32; 3], [f32; LATENT_SIZE]>>> = OnceLock::new();
    let (cache, key) = (CACHE.get_or_init(Default::default), rgb.map(f32::to_bits));
    if let Some(&lat) = cache.lock().unwrap().get(&key) { return lat; }
    let shown = rgb.map(|v| (v as f64).clamp(2e-3, 0.93));
    let luminance = (0.2126 * shown[0] + 0.7152 * shown[1] + 0.0722 * shown[2]).max(1e-3);
    let scatter = WHITE_SCATTER * (luminance / WHITE_LUMINANCE).powf(EXPONENT);
    let (curve, backing) = (reflectance(shown), reference_spectrum());
    let absorb: [f64; N] = std::array::from_fn(|w| {
        let target = inside(curve[w].min(0.955) as f32);
        let (mut lo, mut hi) = (-14.0f64, 9.0f64);
        for _ in 0..34 {
            let mid = 0.5 * (lo + hi);
            if film(mid.exp() as f32, scatter as f32, backing[w]) > target { lo = mid; } else { hi = mid; }
        }
        (0.5 * (lo + hi)).exp()
    });
    static BASIS: OnceLock<Vec<SpectralPigment>> = OnceLock::new();
    let basis = BASIS.get_or_init(|| (0..COUNT).map(|p| {
        let mut one = [0.0; LATENT_SIZE];
        one[slot(p)] = 1.0;
        Model::Ten.pigment(&one)
    }).collect());
    // Misses count relative to the film's own absorption and scattering.
    let (gk, gs) = (absorb.map(|k| 1.0 / (k + 0.15 * scatter + 0.05)), 0.7 / scatter);
    let row = |p: usize, w: usize| [basis[p].k[w] as f64 * gk[w], basis[p].s[w] as f64 * gs];
    let mut gram = vec![[0.0; COUNT]; COUNT];
    let mut dot = [0.0; COUNT];
    for i in 0..COUNT {
        for w in 0..N {
            let a = row(i, w);
            dot[i] += a[0] * absorb[w] * gk[w] + a[1] * scatter * gs;
            for j in 0..=i { let b = row(j, w); gram[i][j] += a[0] * b[0] + a[1] * b[1]; }
        }
    }
    for i in 0..COUNT { for j in i + 1..COUNT { gram[i][j] = gram[j][i]; } }
    let mut use_: Vec<usize> = (0..COUNT).collect();
    let x = loop {
        let x = amounts(&gram, &dot, &use_);
        use_.retain(|&p| x[p] > 0.0);
        if use_.len() <= MOST { break x; }
        let share = |p: usize| x[p] * (0..N).map(|w| (basis[p].k[w] + basis[p].s[w]) as f64).sum::<f64>();
        let least = *use_.iter().min_by(|&&a, &&b| share(a).total_cmp(&share(b))).unwrap();
        use_.retain(|&p| p != least);
    };
    let mut lat = [0.0; LATENT_SIZE];
    for &p in &use_ { lat[slot(p)] = x[p] as f32; }
    let (total, base) = (x.iter().sum::<f64>() as f32, Model::Ten.decode(&lat));
    for k in 0..3 { lat[PIGMENTS + k] = (rgb[k] - base[k]) * total; }
    let mut cache = cache.lock().unwrap();
    if cache.len() >= 1 << 16 { cache.clear(); }
    cache.insert(key, lat);
    lat
}
