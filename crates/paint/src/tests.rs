//! Characterization tests: conservation, drying, determinism, golden scene, drain physics.

#[path = "../tests/support/image_tolerance.rs"]
pub(crate) mod image_tolerance;

use crate::bristle::{Gesture, Held, Orient, Tool};
use crate::canvas::Canvas;
use crate::color::hex;
use crate::handling::Handling;
use crate::mask::Mask;
use crate::pigment::Pigment;
use crate::style::Style;
use crate::wet::Paint;

pub(crate) fn drawing_paper(width: usize) -> Canvas {
    static SMALL: std::sync::OnceLock<Canvas> = std::sync::OnceLock::new();
    static LARGE: std::sync::OnceLock<Canvas> = std::sync::OnceLock::new();
    let proto = match width { 160 => &SMALL, 600 => &LARGE, _ => panic!("unsupported test sheet width: {width}") };
    proto.get_or_init(|| Canvas::new_window(width, 1.0, [0.55; 3], None).with_size_mm(150.0).with_paper(crate::paper::Paper::drawing(4))).clone()
}

fn brush_volume(h: &Held) -> f64 { h.bristles.iter().map(|b| b.vol as f64).sum() }

#[test]
fn drag_conserves_paint() {
    for tool in [Tool::round_sable(3.0), Tool::hog_flat(12.0), Tool::filbert(9.0), Tool::fan(14.0), Tool::rigger(0.8), Tool::badger(20.0)] {
        let mut c = Canvas::new(400, 1.0, hex("#c8b89a")).with_linen(crate::surface::Linen::fine(3));
        let mut under = Held::new(Tool::filbert(20.0), 2);
        under.load(Paint::body(hex("#304060")), 1.0);
        c.drag(&mut under, &Gesture::new(vec![(300.0, 480.0), (700.0, 520.0)]).pressure(0.9, 0.9), None);
        let mut h = Held::new(tool.clone(), 5);
        h.load(Paint::body(hex("#d0c060")), 0.8);
        let before = c.wet_total() + brush_volume(&h);
        c.drag(&mut h, &Gesture::new(vec![(250.0, 450.0), (500.0, 540.0), (750.0, 470.0)]).pressure(0.8, 0.5).orient(Orient::Across), None);
        let after = c.wet_total() + brush_volume(&h);
        assert!((after - before).abs() <= before * 2e-3, "{:?}: {before} -> {after}", tool.kind);
    }
}

#[test]
fn a_stroke_reaches_its_end() {
    let rigger = Tool { point: 1.0, stiffness: 0.45, ..Tool::rigger(1.0) };
    let pointed = Tool { point: 1.0, stiffness: 0.5, ..Tool::round_sable(1.6) };
    for tool in [rigger, pointed, Tool::round_sable(3.0), Tool::filbert(6.0)] {
        let crop = crate::canvas::Crop { units: [400.0, 0.0, 600.0, 250.0], margin: 0.0 };
        let mut c = Canvas::new_window(2400, 4.0, hex("#c8b89a"), Some(crop)).with_linen(crate::surface::Linen::fine(3)).with_engine(crate::REACH_END);
        let mut h = Held::new(tool.clone(), 5);
        h.load(Paint::body(hex("#302820")), 0.6);
        let (x, y0, y1) = (500.0f32, 200.0f32, 80.0f32);
        c.drag(&mut h, &Gesture::new(vec![(x, y0), (x, (y0 + y1) * 0.5), (x, y1)]).pressure(0.8, 0.7).ramps(0.02, 0.0), None);
        let (w, s) = (c.f.w, c.f.scale);
        let band = ((x - 4.0) * s) as usize - c.f.x0..((x + 4.0) * s) as usize - c.f.x0;
        let at = |y: usize| band.clone().map(|x| c.wet.vol[y * w + x]).fold(0.0f32, f32::max);
        let body = at(((y0 + y1) * 0.5 * s) as usize);
        let top = (0..c.f.h).find(|&y| at(y) > 0.05 * body).unwrap();
        assert!(top as f32 - y1 * s <= 1.5, "{:?}", tool.kind);
    }
}

#[test]
fn dry_is_idempotent_and_clears_wet() {
    let mut c = Canvas::new(300, 1.0, hex("#c8b89a")).with_linen(crate::surface::Linen::fine(3));
    let mut h = Held::new(Tool::filbert(20.0), 2);
    h.load(Paint::body(hex("#304060")), 1.0);
    c.drag(&mut h, &Gesture::new(vec![(200.0, 500.0), (800.0, 500.0)]), None);
    assert!(c.wet_total() > 0.0);
    c.dry();
    assert_eq!(c.wet_total(), 0.0);
    let snap = (c.px.clone(), c.height.clone(), c.film.clone());
    c.dry();
    image_tolerance::assert_fields_close(c.px.iter().flatten().copied(), snap.0.iter().flatten().copied());
    image_tolerance::assert_fields_close(c.height.iter().copied(), snap.1);
    image_tolerance::assert_fields_close(c.film.iter().copied(), snap.2);
}

fn fixture() -> Canvas {
    let mut st = Style::oil();
    st.palette.engine = 2;
    let mut c = st.prepare(240, 1.5, 7);
    let (w, h) = (c.width(), c.height());
    let upper = Mask::from_fn(c.f, |_, y| if y < h * 0.5 { 1.0 } else { 0.0 });
    let pal = st.palette.only(&["lead white", "cobalt blue"]);
    c.work(&upper, &st.broad().piled(&pal, pal.pile(vec![(0, 0.75), (1, 0.25)]), 0.45).angle(|_, _| 0.0), 11);
    if let Some(b) = st.blend() { c.work(&upper, &b, 12); }
    c.dry();
    let lower = Mask::from_fn(c.f, |_, y| if y >= h * 0.5 { 1.0 } else { 0.0 });
    c.work(&lower, &Handling::new(Tool::hog_flat(8.0)).color(|_, _| hex("#4a4034")).paint(0.9, 0.9).load(0.8 * 0.9).coverage(3.0).clip(true), 13);
    for (i, tool) in [Tool::round_sable(2.0), Tool::fan(10.0), Tool::rigger(0.6)].into_iter().enumerate() {
        let mut held = Held::new(tool, 20 + i as u64);
        held.load(Paint::scumble(hex("#e0d8c0")), 0.8 * 0.6);
        let y = h * (0.55 + 0.1 * i as f32);
        c.drag(&mut held, &Gesture::new(vec![(w * 0.1, y), (w * 0.5, y - 20.0), (w * 0.9, y)]).pressure(0.7, 0.3), Some(&lower));
    }
    c.glaze(&Pigment::transparent(hex("#6a4c34")), Some(&lower), |_, _| 1.0);
    c.relief(0.3, 0.02);
    c
}

fn rendered(mut c: Canvas, tag: &str) -> image::RgbaImage {
    let path = std::env::temp_dir().join(format!("paint-fixture-{}-{tag}.png", std::process::id()));
    c.save(&path).unwrap();
    let img = image::open(&path).unwrap().to_rgba8();
    std::fs::remove_file(path).unwrap();
    img
}

fn in_pool<T: Send>(threads: usize, f: impl FnOnce() -> T + Send) -> T {
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(f)
}

fn four_thread_fixture() -> &'static image::RgbaImage {
    static IMAGE: std::sync::OnceLock<image::RgbaImage> = std::sync::OnceLock::new();
    IMAGE.get_or_init(|| in_pool(4, || rendered(fixture(), "four-threads")))
}

#[test]
fn fixture_is_deterministic_across_thread_counts() {
    image_tolerance::assert_close(&in_pool(1, || rendered(fixture(), "one-thread")), four_thread_fixture());
}

#[test]
fn fixture_matches_golden() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden_scene.png");
    let platform_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden_scene.platform");
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        fixture().save(path).unwrap();
        std::fs::write(platform_path, format!("{}-{}\n", std::env::consts::OS, std::env::consts::ARCH)).unwrap();
        return;
    }
    let want = image::open(path).expect("no golden: run with UPDATE_GOLDEN=1").to_rgba8();
    image_tolerance::assert_close(four_thread_fixture(), &want);
}

#[test]
fn ground_drain_physics_and_scattering_conservation() {
    use crate::bristle::{ground_drain, surface_oil, take_from};
    let fresh = [0.8, 0.6, 1.0, 0.0, 1.0, 0.7, 0.6, 0.0, 0.4, 0.0];
    let (mut hd, mut cap) = (fresh, 0.1);
    let t = ground_drain(&mut cap, 2.0, &mut hd);
    assert!((t - 1.9).abs() < 1e-5 && cap == 0.0 && (surface_oil(&hd) - 1.0).abs() < 1e-5 && hd[1] == fresh[1]);
    let mut cap = 1.0;
    let t = ground_drain(&mut cap, t, &mut hd);
    assert!((t - 1.68).abs() < 1e-5 && (hd[4] - 0.6).abs() < 1e-5 && (hd[7] - 1.0).abs() < 1e-5);
    assert_eq!(ground_drain(&mut cap, t, &mut hd), t);
    assert!(crate::drying::lean_of(true, &hd) == 1.0 && crate::drying::lean_of(false, &hd) == hd[1]);
    let (mut hd, mut cap) = (fresh, 0.16);
    ground_drain(&mut cap, 2.0, &mut hd);
    let got = take_from(&mut hd, 2.0 - 0.16, 0.4);
    assert!((got[4] - 1.0).abs() < 1e-5 && got[7] == 0.0);
    for t in [1e-7, 0.1, 1.0, 3.0] {
        for scatter in [0.01, 1.0, 8.0] {
            for capacity in [0.0, 0.05, 10.0] {
                let (mut hd, mut cap) = ([scatter, 0.5, 1.0, 0.0, 1.0, 0.7, 0.4, 0.0, 0.5, 0.0], capacity);
                let left = ground_drain(&mut cap, t, &mut hd);
                assert!((left * hd[0] - t * scatter).abs() <= t * scatter * 1e-6);
            }
        }
    }
    for engine in [5, 7] {
        let mut c = Canvas::new(2, 1.0, [0.8; 3]).with_engine(engine).with_drain(true);
        c.ground_finish(1.0);
        let paint = Paint { scatter: 1.0, oil: 1.0, packed: 0.7, floor: 0.4, oil_volume: 0.5, ..Paint::body([0.2, 0.3, 0.4]) };
        let (lat, hd) = (paint.latent(), paint.prop());
        let mut mass = 0.0;
        for v in [1.0, 0.2, 0.4] {
            let sf = c.surf();
            for i in 0..c.wet.vol.len() {
                unsafe {
                    if engine == 7 { crate::engine7::add::Film::of(&sf).add(i, v, &crate::engine7::add::Paint7::new(sf.lean, sf.drain, &lat, hd, 0.0)); }
                    else { sf.add(i, v, &lat, hd, 0.0); }
                }
            }
            mass += v * paint.scatter;
            assert!((c.wet.vol[0] * c.wet.hide[0][0] - mass).abs() < 1e-6);
        }
        c.wet.cover.fill(1.0);
        c.wet.dirty = Some((0, 0, c.f.w, c.f.h));
        let expected = Pigment::masstone(crate::mixer::decode(&lat), mass).over([0.8; 3], 1.0);
        let wet = c.look_px(0);
        c.dry();
        assert!((0..3).all(|k| (wet[k] - expected[k]).abs() < 1e-6 && (c.px[0][k] - expected[k]).abs() < 1e-6));
    }
}

#[test]
fn absorbent_ground_and_packed_baking() {
    let pal = crate::palette::Palette::tube_box();
    let run = |tube: &str, absorbent: f32, passes: usize| {
        let i = pal.tubes.iter().position(|t| t.name == tube).unwrap();
        let mut c = Canvas::new(300, 1.0, [0.8; 3]).with_drain(true);
        c.ground_finish(absorbent);
        for _ in 0..passes {
            let mut h = Held::new(Tool::filbert(60.0), 3);
            h.load(pal.pile(vec![(i, 1.0)]).laid(0.0), if passes > 1 { 1.0 } else { 0.4 });
            c.drag(&mut h, &Gesture::new(vec![(100.0, 500.0), (900.0, 500.0)]).pressure(0.9, 0.9), None);
        }
        let idx = c.f.index(500.0, 500.0);
        let hd = c.wet.hide[idx];
        c.dry();
        (hd, c.gloss[idx])
    };
    let (smalt, smalt_oil, prussian) = (run("smalt", 1.0, 1), run("smalt", 0.0, 1), run("Prussian blue", 1.0, 1));
    assert!(smalt.0[7] > 0.95 && prussian.0[7] > 0.95 && smalt.0[4] < 0.2 && smalt.1 < 0.1);
    assert!(prussian.1 > smalt.1 + 0.1 && (smalt.0[1] - smalt_oil.0[1]).abs() < 1e-5);
    let (thick, thick_oil) = (run("smalt", 1.0, 8), run("smalt", 0.0, 8));
    assert!(thick.0[7] < 0.7 && thick.1 > thick_oil.1 - 0.05);

    let mut c = Canvas::new(300, 1.0, hex("#c8b89a")).with_size_mm(80.0).with_linen(crate::surface::Linen::fine(3));
    let (w, h) = (c.f.w, c.f.h);
    let band = |x: usize| match x { 100..110 | 190..200 => Some((12.0f32, 0.0f32)), 110..120 | 180..190 => Some((20.0, 0.5)), 120..180 => Some((40.0, 1.0)), _ => None };
    let (mut add, mut fluid) = (vec![0.0f32; w * h], vec![1.0f32; w * h]);
    for y in 100..200 { for x in 0..w { if let Some((a, f)) = band(x) { (add[y * w + x], fluid[y * w + x]) = (a, f); } } }
    let (stiff, sets, h0) = (vec![0.0f32; w * h], vec![crate::surface::SET_TIME; w * h], c.height.clone());
    let t = c.settle_for((0, 0, w, h), &add, &stiff, &sets, true, Some(&fluid));
    let (mut lo, mut hi) = (f32::MAX, 0f32);
    for y in 100..200 {
        for x in 100..200 {
            let i = y * w + x;
            match band(x) {
                Some((a, f)) if f == 0.0 => assert!(t[i] == a && (c.height[i] - h0[i] - a).abs() < 1e-3),
                Some((a, f)) if f < 1.0 => assert!(t[i] >= a * (1.0 - f)),
                _ => (lo, hi) = (lo.min(t[i]), hi.max(t[i])),
            }
        }
    }
    assert!(hi - lo > 1.0);
    let (laid, kept): (f64, f64) = (add.iter().map(|&v| v as f64).sum(), t.iter().map(|&v| v as f64).sum());
    assert!(((kept - laid) / laid).abs() < 1e-5);
}
