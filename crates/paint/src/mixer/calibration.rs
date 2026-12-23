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

// Engine 10's measured claims (notes/pigment-mixer10.md).
#[test]
fn engine10_tables_and_color_only_tubes() {
    let lch = |c: Rgb| { let l = to_oklab(c); (l[1].hypot(l[2]), l[2].atan2(l[1]).to_degrees().rem_euclid(360.0)) };
    let mix = |m: Model, a: &str, b: &str, t: f32| {
        let (a, b) = (tube9(a).unwrap(), tube9(b).unwrap());
        lch(m.decode(&std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * t)))
    };
    // LBNL's cadmium yellow and cobalt films mix to green; engine 9 went through gray to purple.
    for t in [0.2, 0.35, 0.5] {
        let (chroma, hue) = mix(Model::Ten, "pale cadmium", "cobalt blue", t);
        assert!(chroma > 0.08 && (115.0..165.0).contains(&hue), "{t}: {chroma} {hue}");
        let (_, hue) = mix(Model::Ten, "cadmium yellow", "cobalt blue", t);
        assert!((100.0..150.0).contains(&hue), "{t}: {hue}");
    }
    // Carbon's thin films are warm: no blue-green cast.
    let thin = Model::Ten.over(&measured("BoneBlack").unwrap(), Model::Ten.scattering(&measured("BoneBlack").unwrap()), [0.85; 3], 0.4);
    assert!(thin[0] > thin[2], "{thin:?}");
    // Cobalt absorbs more at 600 nm than at 550, as LBNL measured (250 and 175 per mm); engine 9's fit had it reversed.
    let k = |m: Model, nm: usize| m.pigment(&measured("CobaltBlue").unwrap()).k[(nm - 380) / 10];
    assert!(k(Model::Nine, 600) < k(Model::Nine, 550) && k(Model::Ten, 600) > 1.2 * k(Model::Ten, 550));
    // A color-only tube shows its own color, keeps few pigments, and its hiding does not change what it mixes to.
    for c in [[0.8, 0.45, 0.02], [0.02, 0.05, 0.3], [0.002, 0.002, 0.002], [0.95, 0.95, 0.95], [0.0, 1.0, 0.0]] {
        let (thin, thick) = (encode_tube10(&c, 0.1), encode_tube10(&c, 0.9));
        assert!(thin.0 == thick.0 && thin.1 < thick.1);
        assert!(thin.0.iter().filter(|v| **v != 0.0).count() <= 8);
        let seen = Model::Ten.decode(&thin.0);
        assert!((0..3).all(|k| (seen[k] - c[k]).abs() < 1e-5), "{c:?} {seen:?}");
    }
    for c in [[f32::NAN, 0.5, 0.5], [f32::MAX; 3], [f32::MIN; 3], [f32::INFINITY, -1.0, 2.0]] {
        assert!(Model::Ten.encode(&c).iter().all(|v| v.is_finite()));
    }
    let black: Vec<f32> = [0.1, 0.3, 0.5, 0.9].iter().map(|&h| encode_tube10(&[0.0; 3], h).1).collect();
    assert!(black.windows(2).all(|w| w[0] < w[1]) && black[0] < 1.0, "{black:?}");
    // Hiding changes a film's opacity, not what a color-only tube mixes to, wet or dry.
    let piles: Vec<_> = [0.1, 0.9].iter().map(|&hiding| {
        let mut tubes: Vec<_> = crate::palette::catalog().into_iter().take(2).collect();
        for (t, (name, color)) in tubes.iter_mut().zip([("custom red", [0.5, 0.03, 0.02]), ("custom blue", [0.02, 0.05, 0.3])]) {
            (t.name, t.color, t.hiding) = (name, color, 0.5);
        }
        tubes[0].hiding = hiding;
        let mut pal = crate::Palette::new("custom", tubes);
        (pal.engine, pal.glaze_film) = (crate::MEASURED_MIXER, true);
        let parts = vec![(0, 0.5), (1, 0.5)];
        (pal.pile(parts.clone()), pal.dry_color(&parts))
    }).collect();
    assert!(piles[0].0.color == piles[1].0.color && piles[0].1 == piles[1].1 && piles[0].0.scatter < piles[1].0.scatter);
    // The tinted tubes: engine 10 alone has slots for them, and each shows its measured color (Otero 2017; ΔE in OKLab).
    let mut pal = crate::Palette::new("tinted", crate::palette::catalog());
    (pal.engine, pal.glaze_film) = (crate::MEASURED_MIXER, true);
    let at = |name: &str| pal.tubes.iter().position(|t| t.name == name).unwrap();
    for (name, seen) in [("barium yellow", "#f4e47c"), ("strontium yellow", "#fbf281"), ("zinc yellow", "#ffd300")] {
        let pile = pal.pile(vec![(at(name), 1.0)]);
        let (a, b) = (to_oklab(pile.color), to_oklab(crate::color::hex(seen)));
        assert!((0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt() < 0.03, "{name}");
        // Zinc yellow's measured color is outside sRGB, so its hex is already clipped.
        assert!(name == "zinc yellow" || (a[1] - b[1]).abs() < 0.01, "{name} is too green or too red: {a:?} {b:?}");
        assert_eq!(pile.pigment_latent[NINE_LATENT_SIZE..].iter().sum::<f32>(), 1.0);
    }
    // Zinc yellow tints white far more than its color alone suggests, and barium yellow stays the weakest to the eye.
    let tint = |name: &str| lch(pal.pile(vec![(at(name), 0.1), (at("lead white"), 0.9)]).color).0;
    assert!(tint("zinc yellow") > 1.5 * tint("barium yellow"));
    pal.engine = crate::PIGMENT_MIXER;
    assert!(pal.pile(vec![(at("zinc yellow"), 1.0)]).pigment_latent[NINE_LATENT_SIZE..].iter().all(|&v| v == 0.0));
}

// Stacked wet films keep engine 9's width in its files; engine 10's four extra amounts survive in its own.
#[test]
fn layered_checkpoints_keep_each_engines_width() {
    let sizes = [crate::PIGMENT_MIXER, crate::MEASURED_MIXER].map(|engine| {
        let width = Model::of(engine).latent_len();
        let mut c = crate::Canvas::new_window(4, 1.0, [0.8; 3], None).with_engine(engine).with_glaze_film(true);
        let mut lat = [0.0; LATENT_SIZE];
        lat[width - 1] = 1.0;
        let paint = crate::wet::Latent::from_color(lat);
        c.wet.vol.fill(0.5);
        c.wet.lat.fill(paint.clone());
        c.wet.lat.pixels_mut()[3].layers = [0.25, 0.75].map(|share| crate::wet::Layer { share, lat: paint.clone(), hide: [0.5; 10] }).into();
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "").unwrap();
        let back = crate::Canvas::read_state(&mut &bytes[..]).unwrap().0;
        assert!(back.wet.lat[3] == c.wet.lat[3]);
        let films = c.state_fields().into_iter().find(|f| f.name == "wet.layers.paint").unwrap();
        assert_eq!(films.shape, [2, 1 + width + 10]);
        bytes.len()
    });
    // 16 pixels and 2 films, four more floats each.
    assert_eq!(sizes[1] - sizes[0], (16 + 2) * 4 * 4);
}
