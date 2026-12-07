use super::*;
use crate::color::to_oklab;

#[test]
fn measured_dark_and_13g_calibration() {
    let mut pal = crate::Palette::new("calibration", crate::palette::catalog());
    (pal.engine, pal.glaze_film) = (crate::PIGMENT_MIXER, true);
    let at = |name| pal.tubes.iter().position(|t| t.name == name).unwrap();
    let spectra = include_str!("../../../../scripts/pigment_data/revigo/revigo-aggregated-palette-spectral-data.txt");
    let ref_spec = std::array::from_fn(|w| outside(f32_at(REFERENCE, w * 4)));
    for (tube, id, sid, share) in [("ultramarine blue", "UltramarineBlue", "11E_ow", 0.901), ("emerald green", "EmeraldGreen", "10D_ow", 0.99), ("carmine lake", "Cochineal", "04E_ow", 0.895)] {
        let (v, b) = (share / measured_density9(id).unwrap(), (1.0 - share) / measured_density9("BoneBlack").unwrap());
        let pile = pal.pile(vec![(at(tube), v / (v + b)), (at("bone black"), b / (v + b))]);
        let m: Vec<f32> = spectra.lines().find(|l| l.starts_with(&format!("{sid}\t"))).unwrap()
            .split('\t').skip(1).map(|s| s.parse::<f32>().unwrap() / 100.0 - 0.04).collect();
        let target = to_oklab(to_rgb(&std::array::from_fn(|w| m[w.saturating_sub(2).min(30)])).map(|v| v.clamp(0.0, 1.0)));
        for actual in [pile.color, pile.paint(0.0).over(to_rgb(&ref_spec), 4.0)] {
            let a = to_oklab(actual);
            assert!((0..3).map(|k| (a[k] - target[k]).powi(2)).sum::<f32>().sqrt() < 0.03, "{sid}");
        }
    }
    let (masses, densities) = ([0.989, 0.011], [measured_density9("ZincWhite").unwrap(), measured_density9("PrussianBlue").unwrap()]);
    let vols = [masses[0] / densities[0], masses[1] / densities[1]];
    let tot = vols[0] + vols[1];
    let by_vol = pal.pile(vec![(at("zinc white"), vols[0] / tot), (at("Prussian blue"), vols[1] / tot)]).paint(0.0);
    let p = [pigment9(&measured("ZincWhite").unwrap()), pigment9(&measured("PrussianBlue").unwrap())];
    let mk: Spectrum = std::array::from_fn(|w| (0..2).map(|i| masses[i] * p[i].k[w] / densities[i]).sum::<f32>() / tot);
    let ms: Spectrum = std::array::from_fn(|w| (0..2).map(|i| masses[i] * p[i].s[w] / densities[i]).sum::<f32>() / tot);
    let back = from_rgb([0.85; 3]).map(inside);
    let expected = to_rgb(&std::array::from_fn(|w| outside(film(mk[w], ms[w], back[w])))).map(|v| v.clamp(0.0, 1.0));
    let actual = by_vol.over([0.85; 3], 4.0);
    assert!((0..3).all(|k| (actual[k] - expected[k]).abs() < 2e-6));
}
