//! Palettes: tube paints, period oil grinds, and palette mixing.

use crate::color::{Rgb, hex, luminance};
use crate::drying::drier;
use crate::pigment::{hiding_of, scatter_for};
use crate::rng::Rng;
use crate::wet::{DRAINED_FLOOR, OIL_VOLUME, PACKED_OIL, Paint};

#[derive(Clone, Debug)]
pub struct Tube {
    pub name: &'static str,
    pub pigment: &'static str,
    pub color: Rgb,
    pub hiding: f32,
    pub stiff: f32,
    pub strength: f32,
    pub drying: f32,
    pub drying_3: f32,
    pub oa: f32,
    pub density: f32,
    pub drain: f32,
}

impl Tube {
    fn engine3(self, rate: f32) -> Tube { Tube { drying_3: rate, ..self } }
}

fn tube(name: &'static str, pigment: &'static str, color: &str, hiding: f32, stiff: f32, strength: f32, drying: f32) -> Tube {
    let (oa, density, drain) = PIGMENT_OIL.iter().find(|p| p.0 == name).map_or((25.0, 3.0, 0.9), |p| (p.1, p.2, p.3));
    let color = crate::mixer::tube(name).map_or_else(|| hex(color), |lat| crate::mixer::decode(&lat));
    let strength = crate::mixer::tube_strength(name).unwrap_or(strength);
    Tube { name, pigment, color, hiding, stiff, strength, drying, drying_3: drying, oa, density, drain }
}

const PIGMENT_OIL: &[(&str, f32, f32, f32)] = &[
    ("lead white", 10.0, 6.81, 0.6), ("smalt", 25.0, 2.5, 0.15), ("pale smalt", 30.0, 2.5, 0.25), ("yellow ochre", 25.0, 2.8, 0.6),
    ("red earth", 18.0, 4.0, 0.7), ("vermilion", 10.0, 8.1, 0.5), ("raw umber", 35.0, 2.68, 0.8), ("bone black", 43.0, 2.64, 0.9),
    ("cobalt blue", 22.0, 4.2, 0.6), ("chrome yellow", 20.0, 6.0, 0.65), ("Prussian blue", 45.0, 1.78, 0.95), ("green earth", 50.0, 2.75, 0.6),
    ("Rinmann's green", 28.0, 5.5, 0.6), ("copper green", 25.0, 1.88, 0.3), ("zinc white", 18.0, 5.66, 0.85), ("lead-tin yellow", 20.0, 8.0, 0.5),
    ("Naples yellow", 25.0, 6.6, 0.5), ("lemon chrome", 24.0, 6.1, 0.85), ("pale cadmium", 24.0, 4.6, 0.85), ("deep cadmium", 20.0, 4.82, 0.6),
    ("cadmium yellow", 22.0, 4.82, 0.75), ("Indian yellow", 40.0, 1.7, 0.6), ("Mars yellow", 32.5, 4.0, 0.9), ("transparent oxide yellow", 48.0, 4.0, 0.95),
    ("brown ochre", 25.0, 3.0, 0.6), ("raw sienna", 46.0, 3.27, 0.9), ("orange chrome", 11.0, 6.9, 0.4), ("Mars orange", 42.0, 4.0, 0.9),
    ("red lead", 9.0, 8.8, 0.5), ("orange vermilion", 10.0, 8.1, 0.55), ("Chinese vermilion", 10.0, 8.1, 0.3), ("cadmium red", 20.0, 5.1, 0.9),
    ("Mars red", 27.0, 5.0, 0.92), ("Indian red", 20.0, 5.0, 0.75), ("rose madder", 70.0, 2.0, 0.92), ("permanent alizarin", 60.0, 1.5, 0.95),
    ("magenta", 70.0, 2.0, 0.9), ("burnt sienna", 28.0, 3.95, 0.8), ("Mars brown", 24.0, 4.5, 0.9), ("bone brown", 43.0, 2.6, 0.65),
    ("bitumen", 0.0, 1.1, 0.0), ("cerulean blue", 28.0, 4.7, 0.6), ("ultramarine blue", 35.0, 2.35, 0.6), ("ultramarine ash", 30.0, 2.6, 0.2),
    ("Antwerp blue", 55.0, 1.95, 0.92), ("viridian", 80.0, 3.2, 0.6), ("emerald green", 13.0, 3.26, 0.2), ("cobalt violet", 25.0, 3.8, 0.3),
    ("strontium yellow", 22.0, 3.7, 0.55), ("barium yellow", 18.0, 4.5, 0.75), ("zinc yellow", 26.0, 3.45, 0.75), ("carmine lake", 70.0, 2.0, 0.92),
    ("yellow lake", 50.0, 2.4, 0.8), ("vine black", 30.0, 1.4, 0.3),
];

struct BoxGrind { name: &'static str, tubes: &'static [(&'static str, f32)] }

const BOX_GRIND: &[BoxGrind] = &[
    BoxGrind { name: "tube box", tubes: &[
        ("lead white", 0.14), ("yellow ochre", 0.29), ("vermilion", 0.14), ("raw umber", 0.36), ("bone black", 0.41), ("cobalt blue", 0.21),
        ("chrome yellow", 0.25), ("Prussian blue", 0.42), ("green earth", 0.45), ("Naples yellow", 0.29), ("rose madder", 0.53),
    ] },
    BoxGrind { name: "inness", tubes: &[("red earth", 0.25), ("Antwerp blue", 0.43)] },
    BoxGrind { name: "sargent", tubes: &[
        ("zinc white", 0.187), ("lemon chrome", 0.359), ("chrome yellow", 0.359), ("cadmium yellow", 0.401), ("yellow ochre", 0.387), ("raw sienna", 0.706),
        ("burnt sienna", 0.60), ("bone black", 0.528), ("cobalt blue", 0.474), ("ultramarine blue", 0.301), ("viridian", 0.50), ("magenta", 0.50), ("bone brown", 0.47),
    ] },
    BoxGrind { name: "alma-tadema", tubes: &[("viridian", 0.50)] },
    BoxGrind { name: "impressionist", tubes: &[
        ("lead white", 0.13), ("zinc white", 0.19), ("yellow ochre", 0.43), ("raw sienna", 0.68), ("burnt sienna", 0.63), ("red earth", 0.45),
        ("vermilion", 0.22), ("red lead", 0.12), ("bone black", 0.55), ("vine black", 0.45), ("cobalt blue", 0.55), ("ultramarine blue", 0.34),
        ("Prussian blue", 0.50), ("cerulean blue", 0.50), ("viridian", 0.50), ("emerald green", 0.19), ("cobalt violet", 0.36), ("chrome yellow", 0.33),
        ("orange chrome", 0.30), ("pale cadmium", 0.40), ("cadmium yellow", 0.40), ("deep cadmium", 0.40), ("barium yellow", 0.34), ("strontium yellow", 0.34),
        ("zinc yellow", 0.34), ("Naples yellow", 0.22), ("Indian yellow", 0.50), ("yellow lake", 0.49), ("rose madder", 0.57), ("carmine lake", 0.50),
    ] },
    BoxGrind { name: "giverny", tubes: &[
        ("lead white", 0.13), ("zinc white", 0.19), ("yellow ochre", 0.43), ("vermilion", 0.22), ("cobalt blue", 0.55), ("ultramarine blue", 0.34),
        ("cobalt violet", 0.36), ("viridian", 0.50), ("pale cadmium", 0.40), ("cadmium yellow", 0.40), ("deep cadmium", 0.40), ("barium yellow", 0.34),
        ("zinc yellow", 0.34), ("rose madder", 0.57), ("carmine lake", 0.50),
    ] },
    BoxGrind { name: "hopper", tubes: &[("lead white", 0.13), ("yellow ochre", 0.39), ("red earth", 0.41), ("burnt sienna", 0.60), ("bone black", 0.53), ("cobalt blue", 0.47)] },
    BoxGrind { name: "tonn", tubes: &[("lead white", 0.15), ("cerulean blue", 0.28)] },
];

fn box_grind(box_name: &str) -> Option<&'static BoxGrind> {
    let name = match box_name { "friedrich" => "tube box", "seurat" => "impressionist", n => n };
    BOX_GRIND.iter().find(|b| b.name == name)
}

const MAX_PACKED: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period { Bladder, Tube19, Tube20, Modern }

pub fn period_of(box_name: &str) -> Period {
    match box_name {
        _ if Some(box_name) == default_box() => Period::Bladder,
        "friedrich" => Period::Bladder,
        "hopper" => Period::Tube20,
        "tonn" => Period::Modern,
        _ => Period::Tube19,
    }
}

fn every_source(name: &str) -> Option<&'static str> {
    let has = |t: &[(&str, f32)]| t.iter().any(|e| e.0 == name);
    if has(TUBE_OIL_19) { None }
    else if has(TUBE_OIL_BLADDER) { Some("friedrich") }
    else if has(TUBE_OIL_MODERN) { Some("tonn") }
    else if has(TUBE_OIL_20) { Some("hopper") }
    else { None }
}

fn tube_oil(box_name: &str, period: Period, name: &str, oa: f32) -> (f32, f32) {
    if box_name == "every" && let Some(b) = every_source(name) { return tube_oil(b, period_of(b), name, oa); }
    if let Some(w) = box_grind(box_name).and_then(|b| b.tubes.iter().find(|t| t.0 == name)).map(|t| t.1) { return (w, oa); }
    let table: &[(&str, f32)] = match period { Period::Bladder => TUBE_OIL_BLADDER, Period::Tube19 => TUBE_OIL_19, Period::Tube20 => TUBE_OIL_20, Period::Modern => TUBE_OIL_MODERN };
    let w = table.iter().find(|t| t.0 == name).map_or_else(|| 1.45 * oa / (100.0 + 1.45 * oa), |t| t.1);
    let oa = if matches!(period, Period::Tube20) { EXTENDED_20.iter().find(|t| t.0 == name).map_or(oa, |t| t.1) } else { oa };
    (w, oa)
}

pub fn tube_packing(t: &Tube, box_name: &str) -> (f32, f32, f32) {
    let (w, oa) = tube_oil(box_name, period_of(box_name), t.name, t.oa);
    let packed = (oa * (1.0 - w) / (100.0 * w)).min(MAX_PACKED);
    let r = w / (1.0 - w) * t.density / 0.93;
    (packed, t.drain * packed, r / (1.0 + r))
}

const TUBE_OIL_BLADDER: &[(&str, f32)] = &[
    ("lead white", 0.125), ("smalt", 0.23), ("pale smalt", 0.265), ("yellow ochre", 0.266), ("red earth", 0.25), ("vermilion", 0.107),
    ("raw umber", 0.337), ("bone black", 0.384), ("cobalt blue", 0.242), ("chrome yellow", 0.225), ("Prussian blue", 0.395), ("green earth", 0.42),
    ("Rinmann's green", 0.289), ("copper green", 0.266),
];

const TUBE_OIL_19: &[(&str, f32)] = &[
    ("lead white", 0.134), ("zinc white", 0.173), ("lemon chrome", 0.309), ("chrome yellow", 0.309), ("orange chrome", 0.175), ("barium yellow", 0.28),
    ("strontium yellow", 0.28), ("zinc yellow", 0.28), ("pale cadmium", 0.336), ("cadmium yellow", 0.336), ("deep cadmium", 0.336), ("Naples yellow", 0.145),
    ("Indian yellow", 0.44), ("yellow lake", 0.42), ("yellow ochre", 0.379), ("brown ochre", 0.379), ("raw sienna", 0.651), ("Mars yellow", 0.30),
    ("Mars orange", 0.32), ("Mars red", 0.25), ("Mars brown", 0.27), ("red lead", 0.095), ("vermilion", 0.187), ("orange vermilion", 0.187),
    ("Chinese vermilion", 0.187), ("cadmium red", 0.25), ("red earth", 0.41), ("Indian red", 0.25), ("rose madder", 0.507), ("carmine lake", 0.40),
    ("magenta", 0.45), ("burnt sienna", 0.59), ("raw umber", 0.49), ("bone brown", 0.498), ("bitumen", 0.559), ("bone black", 0.498),
    ("vine black", 0.40), ("cobalt blue", 0.404), ("cerulean blue", 0.45), ("ultramarine blue", 0.277), ("ultramarine ash", 0.35), ("Prussian blue", 0.428),
    ("Antwerp blue", 0.35), ("viridian", 0.351), ("emerald green", 0.15), ("cobalt violet", 0.30),
];

const TUBE_OIL_20: &[(&str, f32)] = &[
    ("lead white", 0.11), ("zinc white", 0.18), ("pale cadmium", 0.22), ("cadmium yellow", 0.22), ("deep cadmium", 0.20), ("yellow ochre", 0.30),
    ("red earth", 0.22), ("burnt sienna", 0.55), ("bone black", 0.47), ("cerulean blue", 0.40), ("cobalt blue", 0.60), ("ultramarine blue", 0.30), ("viridian", 0.50),
];
const EXTENDED_20: &[(&str, f32)] = &[("pale cadmium", 16.8), ("cadmium yellow", 16.0), ("deep cadmium", 15.2)];
const TUBE_OIL_MODERN: &[(&str, f32)] = &[
    ("lead white", 0.13), ("lead-tin yellow", 0.18), ("cadmium yellow", 0.20), ("yellow ochre", 0.28), ("transparent oxide yellow", 0.45), ("cadmium red", 0.20),
    ("permanent alizarin", 0.60), ("burnt sienna", 0.28), ("raw umber", 0.34), ("bone black", 0.44), ("ultramarine blue", 0.32), ("cerulean blue", 0.40),
    ("green earth", 0.38), ("cobalt violet", 0.25),
];

pub fn catalog() -> Vec<Tube> {
    vec![
        tube("lead white", "basic lead carbonate", "#efe9dc", 0.82, 0.8, 1.0, drier::LEAD_WHITE),
        tube("smalt", "cobalt potash glass, coarse", "#5a6e9e", 0.3, 0.55, 0.45, drier::SMALT),
        tube("pale smalt", "a paler grade of smalt", "#8d9bb8", 0.35, 0.55, 0.35, drier::SMALT),
        tube("yellow ochre", "hydrated iron oxide earth", "#b98a36", 0.8, 0.7, 0.8, drier::OCHRE),
        tube("red earth", "iron oxide earth", "#9c4a30", 0.85, 0.7, 0.9, drier::RED_EARTH),
        tube("vermilion", "mercuric sulfide", "#cf3a24", 0.9, 0.75, 1.0, drier::VERMILION),
        tube("raw umber", "iron and manganese oxide earth", "#5c4c3a", 0.8, 0.65, 0.9, drier::UMBER),
        tube("bone black", "charred bone (carbon, calcium phosphate)", "#1e1b19", 0.9, 0.7, 1.0, drier::BONE_BLACK).engine3(drier::engine3::BONE_BLACK),
        tube("cobalt blue", "cobalt aluminate", "#2f55a8", 0.55, 0.6, 1.0, drier::COBALT_BLUE).engine3(drier::engine3::COBALT_BLUE),
        tube("chrome yellow", "lead chromate", "#e8b21c", 0.9, 0.7, 1.0, drier::CHROME_YELLOW),
        tube("Prussian blue", "iron ferrocyanide", "#172440", 0.35, 0.45, 1.0, drier::PRUSSIAN_BLUE).engine3(drier::engine3::PRUSSIAN_BLUE),
        tube("green earth", "celadonite and glauconite clay", "#3a4843", 0.2, 0.35, 0.3, drier::OCHRE),
        tube("Rinmann's green", "cobalt-zinc oxide", "#5f8f76", 0.35, 0.5, 0.4, drier::COBALT_BLUE),
        tube("copper green", "verdigris ground in oil", "#3f7f6a", 0.25, 0.4, 1.0, drier::SMALT),
        tube("zinc white", "zinc oxide", "#f3f3ef", 0.6, 0.6, 1.0, drier::ZINC_WHITE),
        tube("lead-tin yellow", "lead-tin oxide", "#e3cc6a", 0.85, 0.75, 0.6, drier::LEAD_WHITE),
        tube("Naples yellow", "lead antimonate", "#e2b964", 0.85, 0.75, 0.6, drier::NAPLES_YELLOW),
        tube("lemon chrome", "pale lead chromate with lead sulfate", "#eed83c", 0.8, 0.7, 1.0, drier::CHROME_YELLOW),
        tube("pale cadmium", "cadmium sulfide, a pale grade", "#f0c63c", 0.85, 0.7, 1.1, drier::CADMIUM).engine3(drier::engine3::CADMIUM),
        tube("deep cadmium", "cadmium sulfide, a deep grade", "#e8861e", 0.9, 0.6, 1.2, drier::CADMIUM).engine3(drier::engine3::CADMIUM),
        tube("cadmium yellow", "cadmium sulfide", "#e8a51f", 0.85, 0.7, 1.1, drier::CADMIUM).engine3(drier::engine3::CADMIUM),
        tube("Indian yellow", "magnesium and calcium euxanthate", "#e1a11e", 0.15, 0.4, 0.8, drier::INDIAN_YELLOW),
        tube("Mars yellow", "synthetic iron oxide hydroxide", "#c4872b", 0.85, 0.7, 1.1, drier::MARS),
        tube("transparent oxide yellow", "transparent synthetic iron oxide", "#7a4a14", 0.2, 0.5, 0.9, drier::RED_EARTH),
        tube("brown ochre", "iron oxide earth, a darker grade", "#86592e", 0.8, 0.7, 0.8, drier::OCHRE),
        tube("raw sienna", "sienna earth, unroasted", "#9a6a2b", 0.4, 0.5, 0.7, drier::SIENNA),
        tube("orange chrome", "basic lead chromate", "#e0712a", 0.88, 0.75, 0.9, drier::CHROME_YELLOW),
        tube("Mars orange", "synthetic iron oxide, an orange grade", "#b8602a", 0.5, 0.7, 1.1, drier::MARS),
        tube("red lead", "lead tetroxide", "#e0542b", 0.85, 0.8, 1.0, drier::RED_LEAD),
        tube("orange vermilion", "mercuric sulfide, a yellower grade", "#dd4a22", 0.9, 0.75, 1.0, drier::VERMILION),
        tube("Chinese vermilion", "mercuric sulfide, a deeper grade", "#b8282e", 0.9, 0.75, 1.0, drier::VERMILION),
        tube("cadmium red", "cadmium sulfoselenide", "#c3321f", 0.9, 0.7, 1.1, drier::CADMIUM).engine3(drier::engine3::CADMIUM),
        tube("Mars red", "synthetic iron oxide", "#a33f2a", 0.9, 0.7, 1.2, drier::MARS),
        tube("Indian red", "nearly pure ferric oxide", "#7a3a33", 0.92, 0.7, 1.2, drier::RED_EARTH),
        tube("rose madder", "madder lake on alumina", "#8e2238", 0.1, 0.35, 0.9, drier::MADDER_LAKE).engine3(drier::engine3::ALIZARIN),
        tube("permanent alizarin", "a quinacridone", "#5e1624", 0.15, 0.45, 1.3, drier::MADDER_LAKE).engine3(drier::engine3::ALIZARIN),
        tube("magenta", "fuchsine (aniline) lake on alumina", "#8f1650", 0.1, 0.35, 1.5, drier::MADDER_LAKE),
        tube("burnt sienna", "roasted sienna earth", "#7c3f24", 0.45, 0.55, 0.9, drier::SIENNA).engine3(drier::engine3::BURNT_SIENNA),
        tube("Mars brown", "synthetic iron oxide, roasted", "#5a3a28", 0.85, 0.65, 1.0, drier::SIENNA),
        tube("bone brown", "bone roasted until brown", "#4b3527", 0.6, 0.6, 0.9, drier::BONE_BROWN),
        tube("bitumen", "asphaltum", "#2e2017", 0.12, 0.3, 0.7, drier::BITUMEN),
        tube("cerulean blue", "cobalt stannate", "#3f82b3", 0.8, 0.7, 0.6, drier::COBALT_BLUE),
        tube("ultramarine blue", "synthetic ultramarine", "#232a8c", 0.3, 0.5, 1.0, drier::ULTRAMARINE).engine3(drier::engine3::ULTRAMARINE),
        tube("ultramarine ash", "natural ultramarine, a pale last extraction", "#7d8aa8", 0.15, 0.5, 0.3, drier::ULTRAMARINE).engine3(drier::engine3::ULTRAMARINE),
        tube("Antwerp blue", "Prussian blue on an alumina base", "#26406c", 0.4, 0.45, 1.6, drier::ANTWERP_BLUE),
        tube("viridian", "hydrated chromium oxide", "#1c4a40", 0.3, 0.5, 1.0, drier::VIRIDIAN),
        tube("emerald green", "copper aceto-arsenite", "#23a57a", 0.6, 0.6, 1.0, drier::COPPER),
        tube("cobalt violet", "cobalt phosphate or arsenate", "#7e4c8e", 0.35, 0.55, 0.35, drier::COBALT_BLUE),
        tube("strontium yellow", "strontium chromate", "#f2df53", 0.55, 0.65, 0.8, drier::CHROMATE),
        tube("barium yellow", "barium chromate (lemon yellow)", "#efd75c", 0.45, 0.7, 0.9, drier::CHROMATE),
        tube("zinc yellow", "potassium zinc chromate", "#fcc400", 0.4, 0.6, 0.65, drier::ZINC_YELLOW),
        tube("carmine lake", "carminic acid (cochineal) on alumina", "#861c3c", 0.1, 0.3, 1.0, drier::MADDER_LAKE).engine3(drier::engine3::ALIZARIN),
        tube("yellow lake", "flavonoid dye (weld, quercitron) on alumina and chalk", "#9e7525", 0.08, 0.35, 0.5, drier::MADDER_LAKE).engine3(drier::engine3::ALIZARIN),
        tube("vine black", "charcoal of vine twigs", "#323538", 0.75, 0.45, 0.6, drier::LAMP_BLACK).engine3(drier::engine3::BONE_BLACK),
    ]
}

fn catalog_ref() -> &'static [Tube] {
    static CAT: std::sync::OnceLock<Vec<Tube>> = std::sync::OnceLock::new();
    CAT.get_or_init(catalog)
}

fn pick(names: &[&str]) -> Vec<Tube> {
    let all = catalog_ref();
    names.iter().map(|n| all.iter().find(|t| t.name == *n).unwrap_or_else(|| panic!("no tube {n:?} in the catalog")).clone()).collect()
}

#[derive(Clone, Debug)]
pub struct Mixture {
    pub pigment_latent: [f32; crate::mixer::LATENT_SIZE],
    pub spectral_films: bool,
    pub volume_latent: bool,
    pub parts: Vec<(usize, f32)>,
    pub color: Rgb,
    pub hiding: f32,
    pub scatter: f32,
    pub stiff: f32,
    pub drying: f32,
    pub solvent: f32,
    pub oil_rate: f32,
    pub packed: f32,
    pub floor: f32,
    pub oil_volume: f32,
    pub drain: bool,
    pub carried_paint: bool,
}

pub const DEFAULT_BOX: &str = "tube box";
pub fn default_box() -> Option<&'static str> { Some(DEFAULT_BOX) }

const TUBE_BOX: &[&str] = &[
    "lead white", "smalt", "pale smalt", "yellow ochre", "red earth", "vermilion", "raw umber", "bone black", "cobalt blue", "chrome yellow", "Prussian blue", "green earth", "Rinmann's green", "copper green",
];

const BOXES: &[(&str, &[&str])] = &[
    ("friedrich", &["lead white", "smalt", "pale smalt", "yellow ochre", "red earth", "vermilion", "raw umber", "bone black", "cobalt blue", "chrome yellow", "Prussian blue", "green earth", "Rinmann's green", "copper green", "Naples yellow", "rose madder"]),
    ("sargent", &["lead white", "zinc white", "lemon chrome", "chrome yellow", "cadmium yellow", "Indian yellow", "yellow ochre", "Mars yellow", "raw sienna", "Mars orange", "red lead", "vermilion", "cadmium red", "Mars red", "red earth", "rose madder", "magenta", "burnt sienna", "Mars brown", "bone brown", "bone black", "cerulean blue", "cobalt blue", "ultramarine blue", "ultramarine ash", "viridian", "emerald green", "cobalt violet"]),
    ("inness", &["lead white", "lemon chrome", "cadmium yellow", "yellow ochre", "raw sienna", "orange chrome", "red earth", "Indian red", "raw umber", "bitumen", "bone black", "cobalt blue", "Antwerp blue"]),
    ("alma-tadema", &["lead white", "Naples yellow", "pale cadmium", "deep cadmium", "yellow ochre", "brown ochre", "orange vermilion", "Chinese vermilion", "red earth", "rose madder", "burnt sienna", "raw umber", "bone black", "cobalt blue", "viridian"]),
    ("tonn", &["lead white", "lead-tin yellow", "cadmium yellow", "yellow ochre", "transparent oxide yellow", "cadmium red", "permanent alizarin", "burnt sienna", "raw umber", "bone black", "ultramarine blue", "cerulean blue", "green earth", "cobalt violet"]),
    ("hopper", &["lead white", "zinc white", "pale cadmium", "cadmium yellow", "deep cadmium", "yellow ochre", "red earth", "burnt sienna", "bone black", "cerulean blue", "cobalt blue", "ultramarine blue", "viridian"]),
    ("giverny", &["lead white", "zinc white", "cobalt blue", "ultramarine blue", "cobalt violet", "viridian", "pale cadmium", "cadmium yellow", "deep cadmium", "barium yellow", "zinc yellow", "vermilion", "rose madder", "carmine lake", "yellow ochre"]),
    ("impressionist", &["lead white", "zinc white", "cobalt blue", "ultramarine blue", "cerulean blue", "Prussian blue", "emerald green", "viridian", "chrome yellow", "orange chrome", "barium yellow", "strontium yellow", "zinc yellow", "pale cadmium", "cadmium yellow", "deep cadmium", "Naples yellow", "Indian yellow", "yellow lake", "yellow ochre", "red earth", "raw sienna", "burnt sienna", "vermilion", "red lead", "rose madder", "carmine lake", "cobalt violet", "bone black", "vine black"]),
    ("seurat", &["lead white", "chrome yellow", "cadmium yellow", "strontium yellow", "zinc yellow", "vermilion", "rose madder", "yellow ochre", "red earth", "bone black", "cobalt blue", "ultramarine blue", "viridian", "emerald green"]),
    ("cezanne", &["lead white", "chrome yellow", "vermilion", "rose madder", "yellow ochre", "red earth", "bone black", "cobalt blue", "ultramarine blue", "viridian", "emerald green"]),
];

pub struct Palette {
    pub name: &'static str,
    pub tubes: Vec<Tube>,
    pub engine: u32,
    pub drain: bool,
    pub quarter_tiles: bool,
    pub adaptive_sweep: bool,
    pub liquid_film_levels: bool,
    pub sealed_drawing_guide: bool,
    pub drawing_optics: bool,
    pub limbs_join_nearest: bool,
    pub carried_paint: bool,
    pub glaze_film: bool,
    pub rag_lift: bool,
    pub full_palette_refuses: bool,
    pub reload_finite: bool,
    pub blend_at_masks: bool,
    pub knife_skim: bool,
    pub blend_feather: bool,
    pub brush_skim: bool,
    pub pastel_current_heap: bool,
    pub calls_agree: bool,
    pub material: u32,
    lat: Vec<[f32; crate::mixer::LATENT_SIZE]>,
    lat9: Vec<[f32; crate::mixer::LATENT_SIZE]>,
    scat: Vec<f32>,
    strength9: Vec<f32>,
    pack: Vec<(f32, f32, f32)>,
    tube_sig: Vec<(&'static str, Rgb, f32, f32)>,
    stock: &'static str,
}

impl Clone for Palette {
    fn clone(&self) -> Self {
        if self.tubes.len() == self.tube_sig.len()
            && self.tubes.iter().zip(&self.tube_sig).all(|(t, &(n, c, h, s))| t.name == n && t.color == c && t.hiding == h && t.strength == s)
        {
            return Palette {
                name: self.name, tubes: self.tubes.clone(), lat: self.lat.clone(), lat9: self.lat9.clone(),
                scat: self.scat.clone(), strength9: self.strength9.clone(), pack: self.pack.clone(),
                tube_sig: self.tube_sig.clone(), stock: self.stock, ..*self
            };
        }
        self.with_tubes(self.tubes.clone())
    }
}

impl std::fmt::Debug for Palette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Palette").field("name", &self.name).field("tubes", &self.tubes.iter().map(|t| t.name).collect::<Vec<_>>()).finish()
    }
}

impl Palette {
    pub fn new(name: &'static str, tubes: Vec<Tube>) -> Self {
        let originals = catalog_ref();
        let lat = tubes.iter().map(|t| crate::mixer::tube(t.name).unwrap_or_else(|| crate::mixer::encode(&t.color))).collect();
        let lat9 = tubes.iter().map(|t| crate::mixer::tube(t.name).or_else(|| {
            originals.iter().find(|o| o.name == t.name && o.color == t.color && o.hiding == t.hiding).and_then(|_| crate::mixer::tube9(t.name))
        }).unwrap_or_else(|| crate::mixer::encode_tube9(&t.color, t.hiding))).collect();
        let scat = tubes.iter().map(|t| scatter_for(luminance(t.color), t.hiding)).collect();
        let strength9 = tubes.iter().map(|t| crate::mixer::tube_strength9(t.name).unwrap_or(t.strength)).collect();
        let pack = tubes.iter().map(|t| tube_packing(t, name)).collect();
        let tube_sig = tubes.iter().map(|t| (t.name, t.color, t.hiding, t.strength)).collect();
        Palette {
            name, tubes, engine: crate::ENGINE, quarter_tiles: false, adaptive_sweep: false, drain: false,
            liquid_film_levels: false, sealed_drawing_guide: false, drawing_optics: false, limbs_join_nearest: false,
            carried_paint: false, reload_finite: false, blend_at_masks: false, glaze_film: false, rag_lift: false,
            full_palette_refuses: false, knife_skim: false, blend_feather: false, brush_skim: false,
            pastel_current_heap: false, material: 0, calls_agree: false, lat, lat9, scat, strength9, pack, tube_sig, stock: name,
        }
    }

    fn with_tubes(&self, tubes: Vec<Tube>) -> Palette {
        let fresh = Palette::new(self.stock, tubes);
        Palette { name: self.name, tubes: fresh.tubes, lat: fresh.lat, lat9: fresh.lat9, scat: fresh.scat, strength9: fresh.strength9, pack: fresh.pack, tube_sig: fresh.tube_sig, stock: self.stock, ..*self }
    }

    pub fn only(&self, names: &[&str]) -> Palette {
        let tubes = names.iter().map(|n| self.tubes.iter().find(|t| t.name == *n).unwrap_or_else(|| panic!("no tube {n:?} in palette {}", self.name)).clone()).collect();
        self.with_tubes(tubes)
    }

    pub fn smalt_box() -> Self { Palette::new("smalt box", pick(&["lead white", "smalt", "pale smalt", "yellow ochre", "red earth", "vermilion", "raw umber", "bone black"])) }
    pub fn cobalt_box() -> Self {
        let mut t = Palette::smalt_box().tubes;
        t.retain(|t| t.name != "smalt");
        t.extend(pick(&["cobalt blue", "chrome yellow"]));
        Palette::new("cobalt box", t)
    }
    pub fn green_tubes() -> Vec<Tube> { pick(&["Prussian blue", "green earth"]) }
    pub fn smalt_box_greens() -> Self { Palette::smalt_box().with(Palette::green_tubes()).named("smalt box, greens") }
    pub fn cobalt_box_greens() -> Self {
        let mut t = Palette::green_tubes();
        t.extend(pick(&["Rinmann's green"]));
        Palette::cobalt_box().with(t).named("cobalt box, greens")
    }
    pub fn tube_box() -> Self { Palette::new(DEFAULT_BOX, pick(TUBE_BOX)) }
    pub fn named(self, name: &'static str) -> Palette { Palette { name, ..self } }
    pub fn copper_green() -> Tube { pick(&["copper green"]).remove(0) }

    pub fn box_names() -> Vec<&'static str> {
        std::iter::once(DEFAULT_BOX).chain(BOXES.iter().map(|b| b.0)).chain(std::iter::once("every")).collect()
    }
    pub fn fallback_box() -> &'static str { DEFAULT_BOX }

    pub fn named_box(name: &str) -> Option<Palette> {
        if name == DEFAULT_BOX { return Some(Palette::tube_box()); }
        if name == "every" { return Some(Palette::new("every", catalog_ref().to_vec())); }
        BOXES.iter().find(|b| b.0 == name).map(|b| Palette::new(b.0, pick(b.1)))
    }

    pub fn table(&self) -> String {
        let mut s = String::from("| tube | pigment | hiding | stiffness | tinting strength | drying |\n|---|---|---|---|---|---|\n");
        for t in &self.tubes {
            s.push_str(&format!("| {} | {} | {:?} | {:?} | {:?} | {:?} |\n", t.name, t.pigment, t.hiding, t.stiff, t.strength, self.drying_of(t)));
        }
        s
    }

    pub fn with(&self, extra: Vec<Tube>) -> Palette {
        let mut t = self.tubes.clone();
        t.extend(extra);
        self.with_tubes(t)
    }

    pub fn drying_of(&self, t: &Tube) -> f32 { if self.engine >= 3 { t.drying_3 } else { t.drying } }

    fn eval(&self, parts: &[(usize, f32)]) -> ([f32; crate::mixer::LATENT_SIZE], f32, f32) {
        let mut lat = [0.0f32; crate::mixer::LATENT_SIZE];
        let e9 = self.engine >= crate::PIGMENT_MIXER;
        let (tubes, lat_len) = if e9 { (&self.lat9, crate::mixer::LATENT_SIZE) } else { (&self.lat, crate::mixer::LEGACY_LATENT_SIZE) };
        let (mut wsum, mut sct, mut stf) = (0.0, 0.0, 0.0);
        for &(i, f) in parts {
            let w = f * if e9 { self.strength9[i] } else { self.tubes[i].strength };
            for k in 0..lat_len { lat[k] += tubes[i][k] * w; }
            wsum += w;
            sct += self.scat[i] * f;
            stf += self.tubes[i].stiff * f;
        }
        if !e9 { for v in &mut lat[..lat_len] { *v /= wsum.max(1e-9); } }
        if e9 && self.glaze_film { sct = crate::mixer::scattering9(&lat); }
        (lat, sct, stf)
    }

    pub fn pile(&self, parts: Vec<(usize, f32)>) -> Mixture {
        let (pigment_latent, scatter, stiff) = self.eval(&parts);
        let color = if self.engine >= crate::PIGMENT_MIXER { crate::mixer::decode9(&pigment_latent) } else { crate::mixer::decode(&pigment_latent) };
        let total: f32 = parts.iter().map(|p| p.1).sum();
        let drying = parts.iter().map(|&(i, f)| self.drying_of(&self.tubes[i]) * f).sum::<f32>() / total.max(1e-9);
        let (mut oil, mut packed, mut floor) = (0.0, 0.0, 0.0);
        for &(i, f) in &parts {
            let (p, fl, o) = self.pack[i];
            oil += f * o;
            packed += f * o * p;
            floor += f * o * fl;
        }
        let (packed, floor) = if oil > 1e-9 { (packed / oil, floor / oil) } else { (PACKED_OIL, DRAINED_FLOOR) };
        let oil_volume = if total > 1e-9 && oil > 1e-9 { oil / total } else { OIL_VOLUME };
        Mixture {
            pigment_latent, spectral_films: self.engine >= crate::PIGMENT_MIXER && self.glaze_film,
            volume_latent: self.engine >= crate::PIGMENT_MIXER, hiding: hiding_of(luminance(color), scatter),
            parts, color, scatter, stiff, drying, solvent: 0.0, oil_rate: 1.0, packed, floor, oil_volume,
            drain: self.drain, carried_paint: self.carried_paint,
        }
    }

    pub fn dry_color(&self, parts: &[(usize, f32)]) -> crate::Rgb {
        let idx = |name: &str| crate::dry::carbon_ratio(name).map_or_else(|| crate::dry::refractive_index(name), |r| -r);
        if self.engine >= crate::PIGMENT_MIXER {
            let originals = catalog_ref();
            let pigment = |i: usize| {
                let t = &self.tubes[i];
                crate::mixer::tube(t.name).or_else(|| {
                    originals.iter().find(|o| o.name == t.name && o.color == t.color && o.hiding == t.hiding).and_then(|_| crate::mixer::tube9(t.name))
                }).map_or_else(
                    || crate::spectral::SpectralPigment::masstone(t.color, self.scat[i]),
                    |lat| crate::mixer::pigment9(&lat).scaled(crate::COAT_UM / 100.0),
                )
            };
            let white = self.tubes.iter().position(|t| t.name == "lead white").map_or_else(
                || crate::mixer::pigment9(&crate::mixer::tube9("lead white").unwrap()).s.map(|s| s * crate::COAT_UM / 100.0),
                |i| pigment(i).s,
            );
            let list: Vec<_> = parts.iter().map(|&(i, f)| (pigment(i), idx(self.tubes[i].name), f)).collect();
            return crate::dry::spectral_color(&list, &white);
        }
        let white = self.tubes.iter().position(|t| t.name == "lead white").map_or_else(|| self.scat.iter().copied().fold(0.0, f32::max), |i| self.scat[i]);
        let list: Vec<_> = parts.iter().map(|&(i, f)| (self.tubes[i].color, self.scat[i], idx(self.tubes[i].name), f)).collect();
        crate::dry::dry_color(&list, white)
    }

    pub fn remix(&self, m: &Mixture, amount: f32, rng: &mut Rng) -> Mixture {
        if amount <= 0.0 || m.parts.len() < 2 { return m.clone(); }
        let mut parts: Vec<(usize, f32)> = m.parts.iter().map(|&(i, f)| (i, (f * (1.0 + rng.normal() * amount)).max(0.0))).collect();
        let s: f32 = parts.iter().map(|p| p.1).sum();
        parts.iter_mut().for_each(|p| p.1 /= s.max(1e-9));
        Mixture { solvent: m.solvent, oil_rate: m.oil_rate, ..self.pile(parts) }
    }

    pub fn recipe(&self, m: &Mixture) -> String {
        m.parts.iter().map(|&(i, f)| format!("{} {:.2}", self.tubes[i].name, f)).collect::<Vec<_>>().join(" + ")
    }
}

impl Mixture {
    pub fn effective_medium(&self, medium: f32) -> f32 {
        if self.drain { medium.max(self.floor.min(1.0) - 1.0) } else { medium }
    }

    pub fn paint(&self, medium: f32) -> Paint {
        let medium = self.effective_medium(medium);
        let k = (1.0 - medium).clamp(0.0, 1.5);
        let p = Paint::km(self.color, self.scatter * k.max(1e-3), (self.stiff * k * k).min(1.0));
        Paint {
            pigment_latent: Some(if self.volume_latent { self.pigment_latent.map(|v| v * k.max(1e-3)) } else { self.pigment_latent }),
            spectral_films: self.spectral_films, volume_latent: self.volume_latent,
            parts: if self.carried_paint { self.parts.iter().map(|&(i, f)| (i, f * if self.volume_latent { k.max(1e-3) } else { 1.0 })).collect() } else { Vec::new() },
            solvent: self.solvent, oil: if medium < 0.0 { (1.0 + medium).max(0.1) } else { 1.0 + 1.5 * medium },
            packed: self.packed, floor: self.floor, oil_volume: self.oil_volume, ..p
        }
    }

    pub fn laid(&self, medium: f32) -> Paint { self.paint(medium).with_drying(self.drying * self.oil_rate) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customized_researched_tubes_keep_their_rgb_dry_color() {
        for name in ["yellow ochre", "raw umber", "cadmium red"] {
            let orig = catalog().into_iter().find(|t| t.name == name).unwrap();
            for change_color in [false, true] {
                let mut tube = orig.clone();
                if change_color { tube.color = [0.02, 0.1, 0.3]; } else { tube.hiding *= 0.5; }
                let mut pal = Palette::new("custom dry", vec![tube.clone()]);
                pal.engine = crate::PIGMENT_MIXER;
                let pig = crate::spectral::SpectralPigment::masstone(tube.color, pal.scat[0]);
                let white = crate::mixer::pigment9(&crate::mixer::tube9("lead white").unwrap()).s.map(|s| s * crate::COAT_UM / 100.0);
                assert_eq!(pal.dry_color(&[(0, 1.0)]), crate::dry::spectral_color(&[(pig, crate::dry::refractive_index(name), 1.0)], &white));
            }
        }
    }

    #[test]
    fn tubes_boxes_packing_and_blotting() {
        let pack = |b: &str, name: &str| {
            let pal = Palette::named_box(b).unwrap();
            let i = pal.tubes.iter().position(|t| t.name == name).unwrap();
            (pal.pack[i].0, pal.pack[i].1)
        };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert_eq!((period_of(DEFAULT_BOX), period_of("hopper"), period_of("alma-tadema"), period_of("tonn")), (Period::Bladder, Period::Tube20, Period::Tube19, Period::Modern));
        assert!(near(pack(DEFAULT_BOX, "lead white"), (8.6 / 14.0, 0.6 * 8.6 / 14.0)));
        assert!(near(pack("hopper", "cobalt blue"), (22.0 * 0.53 / 47.0, 0.6 * 22.0 * 0.53 / 47.0)));
        assert!(near(pack("hopper", "cadmium yellow"), (16.0 * 0.78 / 22.0, 0.75 * 16.0 * 0.78 / 22.0)));
        assert!(near(pack("alma-tadema", "Naples yellow"), (MAX_PACKED, 0.5 * MAX_PACKED)));
        assert!(near(pack("tonn", "lead white"), (10.0 * 0.85 / 15.0, 0.6 * 10.0 * 0.85 / 15.0)));

        let seurat = Palette::named_box("seurat").unwrap();
        for (t, &p) in seurat.tubes.iter().zip(&seurat.pack) { assert_eq!(p, tube_packing(t, "impressionist")); }
        assert!(box_grind("cezanne").is_none());
        let every = Palette::named_box("every").unwrap();
        assert_eq!((every.tubes.len(), every_source("smalt"), every_source("permanent alizarin")), (54, Some("friedrich"), Some("tonn")));
        for t in &every.tubes {
            assert!([TUBE_OIL_19, TUBE_OIL_BLADDER, TUBE_OIL_MODERN, TUBE_OIL_20].iter().any(|tab| tab.iter().any(|e| e.0 == t.name)));
        }

        let own = Palette::named_box("impressionist").unwrap();
        let i = own.tubes.iter().position(|t| t.name == "cobalt blue").unwrap();
        let renamed = own.clone().named("a study");
        assert_eq!((renamed.only(&["cobalt blue"]).pack[0], renamed.with(vec![renamed.tubes[0].clone()]).pack[i]), (own.pack[i], own.pack[i]));

        let mut pal = Palette::named_box("sargent").unwrap();
        let at = |p: &Palette, n: &str| p.tubes.iter().position(|t| t.name == n).unwrap();
        let (w, s, z) = (at(&pal, "lead white"), at(&pal, "burnt sienna"), at(&pal, "zinc white"));
        let m = pal.pile(vec![(w, 0.5), (s, 0.5)]);
        let ((pw, fw, ow), (ps, fs, os)) = (pal.pack[w], pal.pack[s]);
        assert!((m.packed - (pw * ow + ps * os) / (ow + os)).abs() < 1e-5 && (m.floor - (fw * ow + fs * os) / (ow + os)).abs() < 1e-5);
        assert!((m.oil_volume - 0.5 * (ow + os)).abs() < 1e-6);
        for med in [-0.3, 0.0, 0.5] { assert_eq!((m.paint(med).packed, m.paint(med).floor), (m.packed, m.floor)); }
        pal.drain = true;
        assert!((pal.pile(vec![(z, 1.0)]).paint(-0.5).oil - pal.pack[z].1).abs() < 1e-6 && (pal.pile(vec![(w, 1.0)]).paint(-0.5).oil - 0.5).abs() < 1e-6);
        assert!(pal.with(vec![]).drain && pal.clone().drain && pal.only(&["zinc white"]).drain);
        pal.drain = false;
        assert!((pal.pile(vec![(z, 1.0)]).paint(-0.5).oil - 0.5).abs() < 1e-6);
    }
}
