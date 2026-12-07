use crate::color::{Rgb, luminance, to_oklab};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub(super) fn encode(rgb: Rgb, hiding: f32) -> [f32; super::LATENT_SIZE] {
    static CACHE: OnceLock<Mutex<HashMap<[u32; 4], [f32; super::LATENT_SIZE]>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = [rgb[0].to_bits(), rgb[1].to_bits(), rgb[2].to_bits(), hiding.to_bits()];
    if let Some(&lat) = cache.lock().unwrap().get(&key) { return lat; }
    let mut vertices = [[0.0; super::LATENT_SIZE]; super::PIGMENTS];
    let means: [f32; super::PIGMENTS] = std::array::from_fn(|i| { vertices[i][i] = 1.0; super::scattering9(&vertices[i]) });
    let scatter = crate::pigment::scatter_for(luminance(rgb), hiding).clamp(
        means.iter().copied().fold(f32::INFINITY, f32::min),
        means.iter().copied().fold(0.0, f32::max),
    );
    let target = to_oklab(rgb);
    let error = |lat: &[f32; super::LATENT_SIZE]| {
        let c = to_oklab(super::decode9(lat));
        (0..3).map(|k| (c[k] - target[k]).powi(2)).sum::<f32>()
    };
    let mut candidates = Vec::new();
    for i in 0..super::PIGMENTS {
        for j in i + 1..super::PIGMENTS {
            if scatter < means[i].min(means[j]) || scatter > means[i].max(means[j]) || means[i] == means[j] { continue; }
            let t = (scatter - means[i]) / (means[j] - means[i]);
            let mut lat = [0.0; super::LATENT_SIZE];
            (lat[i], lat[j]) = (1.0 - t, t);
            candidates.push(lat);
        }
    }
    let mut best = *candidates.iter().min_by(|a, b| error(a).total_cmp(&error(b))).unwrap();
    let mut dist = error(&best);
    for _ in 0..4 {
        let start = best;
        for cand in &candidates {
            for t in [0.125, 0.25, 0.5, 1.0] {
                let lat = std::array::from_fn(|k| start[k] * (1.0 - t) + cand[k] * t);
                let d = error(&lat);
                if d < dist { (best, dist) = (lat, d); }
            }
        }
    }
    let base = super::decode9(&best);
    for k in 0..3 { best[super::PIGMENTS + k] = rgb[k] - base[k]; }
    let scatter = super::scattering9(&best);
    let (mut lo, mut hi) = (-9.0f32, 9.0f32);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        let s = scatter * mid.exp();
        let ratio = luminance(super::over9(&best, s, [0.0; 3], 1.0)) / luminance(super::over9(&best, s, [1.0; 3], 1.0)).max(1e-6);
        if ratio < hiding.clamp(1e-4, 0.9995) { lo = mid; } else { hi = mid; }
    }
    let amount = (0.5 * (lo + hi)).exp();
    best.iter_mut().for_each(|c| *c *= amount);
    cache.lock().unwrap().insert(key, best);
    best
}

#[cfg(test)]
mod tests {
    use crate::color::{luminance, to_oklab};

    #[test]
    fn proxy_hiding_controls_opacity_and_rebuilds_on_clone() {
        let mut pal = crate::Palette::new("opacity", crate::palette::catalog());
        (pal.engine, pal.glaze_film) = (crate::PIGMENT_MIXER, true);
        let at = |name| pal.tubes.iter().position(|t| t.name == name).unwrap();
        let ratio = |p: &crate::Paint, coats| luminance(p.over([0.01; 3], coats)) / luminance(p.over([0.85; 3], coats));
        let red = pal.pile(vec![(at("cadmium red"), 1.0)]).paint(0.0);
        let green = pal.pile(vec![(at("green earth"), 1.0)]).paint(0.0);
        assert!(ratio(&red, 4.0) > 0.8 && ratio(&green, 1.0) < 0.5);
        let (a, b) = (to_oklab(red.color), to_oklab(red.over([0.01; 3], 4.0)));
        assert!((0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt() < 0.05);
        let tube = pal.tubes[at("yellow ochre")].clone();
        let mut orig = crate::Palette::new("custom", vec![tube]);
        (orig.engine, orig.glaze_film) = (crate::PIGMENT_MIXER, true);
        let mut ratios = Vec::new();
        for hiding in [0.01, 0.99] {
            orig.tubes[0].hiding = hiding;
            let p = orig.clone().pile(vec![(0, 1.0)]).paint(0.0);
            ratios.push(ratio(&p, 1.0));
        }
        assert!(ratios[1] > ratios[0] + 0.5);
    }
}
