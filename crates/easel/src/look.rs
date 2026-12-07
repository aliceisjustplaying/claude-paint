//! Bounded PNG looks of the canvas (whole, cropped, value, squint, edges, mirror, relief, grid, masks).

use image::ImageEncoder;
use paint::color::luminance;
use paint::{Canvas, Rgb};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct View {
    pub crop: Option<[f32; 4]>,
    pub value: bool,
    pub squint: bool,
    pub edges: bool,
    pub mirror: bool,
    pub size: Option<usize>,
    pub grid: Option<f32>,
    pub light: Option<(f32, f32)>,
    pub palette: bool,
    pub mask: Vec<String>,
    pub overlays: Vec<Arc<paint::Mask>>,
}

const LOOK_ARGS: &str = "--crop x0,y0,x1,y1 --mode value,squint,edges,mirror,relief,gallery --light azimuth,elevation --grid [step] --size N --mask name[,name] | --palette";
const RAKING: (f32, f32) = (135.0, 25.0);
const LOOK_SCALE: f32 = 2.4;
const INK: Rgb = [0.0, 0.0, 0.0];
const HARD: Rgb = [1.0, 0.26, 0.0];
const SOFT: Rgb = [0.03, 0.3, 1.0];
const HARD_PX: f32 = 1.0;
const SOFT_PX: f32 = 3.0;
const FAINT: f32 = 0.04;
const CLEAR: f32 = 0.25;

pub struct DisplayPreset {
    pub name: &'static str,
    pub folder: &'static str,
    pub light: (f32, f32),
}

pub const DISPLAY_PRESETS: [DisplayPreset; 2] = [
    DisplayPreset { name: "gallery", folder: ".gallery", light: crate::GALLERY_LIGHT },
    DisplayPreset { name: "relief", folder: ".relief", light: RAKING },
];

impl View {
    pub fn display_eligible(&self) -> bool {
        !(self.value || self.squint || self.edges || self.mirror || self.light.is_some() || self.palette || !self.mask.is_empty())
    }

    pub fn parse(args: &[String]) -> Result<View, String> {
        let mut v = View::default();
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            let mut next = || { i += 1; args.get(i).cloned().ok_or(format!("{a} needs a value")) };
            match a {
                "--crop" => {
                    let s = next()?;
                    let bad = || format!("--crop {s}: want four numeric canvas-unit coordinates x0,y0,x1,y1 (opposite corners, not width/height or pixels); example: --crop 100,100,200,200");
                    let p: Vec<f32> = s.split(',').map(|t| t.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| bad())?;
                    if p.len() != 4 || p.iter().any(|n| !n.is_finite()) { return Err(bad()); }
                    v.crop = Some([p[0].min(p[2]), p[1].min(p[3]), p[0].max(p[2]), p[1].max(p[3])]);
                }
                "--mode" => for m in next()?.split(',') {
                    match m.trim() {
                        "normal" | "" => {}
                        "value" | "gray" => v.value = true,
                        "squint" | "blur" => v.squint = true,
                        "edges" | "edge" => v.edges = true,
                        "mirror" => v.mirror = true,
                        "relief" | "raking" => v.light = Some(v.light.unwrap_or(RAKING)),
                        "gallery" => v.light = Some(v.light.unwrap_or(crate::GALLERY_LIGHT)),
                        o => return Err(format!("--mode {o}: normal, value, squint, edges, mirror, relief, gallery (comma-separated)")),
                    }
                },
                "--value" => v.value = true,
                "--squint" => v.squint = true,
                "--mirror" => v.mirror = true,
                "--light" => v.light = Some(crate::light_of(&next()?).map_err(|e| format!("--{e}"))?),
                "--size" => v.size = Some(next()?.parse().map_err(|_| "--size N (px)".to_string())?),
                "--grid" => {
                    v.grid = Some(0.0);
                    if let Some(s) = args.get(i + 1).and_then(|t| t.parse::<f32>().ok()) {
                        i += 1;
                        if s.is_nan() || s <= 0.0 { return Err("--grid step: want > 0 units".into()); }
                        v.grid = Some(s);
                    }
                }
                "--palette" => v.palette = true,
                "--mask" => for name in next()?.split(',') {
                    let name = name.trim();
                    if name.is_empty() { return Err("--mask needs a mask name (or several, comma-separated)".into()); }
                    v.mask.push(name.to_string());
                },
                o => return Err(format!("look: unknown argument {o:?} ({LOOK_ARGS})")),
            }
            i += 1;
        }
        if v.palette && (v.crop.is_some() || v.value || v.squint || v.edges || v.mirror || v.light.is_some() || v.size.is_some() || v.grid.is_some() || !v.mask.is_empty()) {
            return Err("look: --palette takes no other option".into());
        }
        if (v.value || v.edges) && v.light.is_none() { v.light = Some(crate::GALLERY_LIGHT); }
        Ok(v)
    }
}

#[derive(Clone, Copy)]
struct Map { s: f32, px0: f32, py0: f32, kx: f32, ky: f32, ow: usize, mirror: bool }

impl Map {
    fn to(&self, x: f32, y: f32) -> (f32, f32) {
        let ox = (x * self.s - self.px0) * self.kx;
        (if self.mirror { self.ow as f32 - ox } else { ox }, (y * self.s - self.py0) * self.ky)
    }
    fn from(&self, ox: f32, oy: f32) -> (f32, f32) {
        let ox = if self.mirror { self.ow as f32 - ox } else { ox };
        ((ox / self.kx + self.px0) / self.s, (oy / self.ky + self.py0) / self.s)
    }
}

struct Img { w: usize, h: usize, px: Vec<Rgb> }

impl Img {
    fn blend(&mut self, x: i64, y: i64, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 || a <= 0.0 { return; }
        let p = &mut self.px[y as usize * self.w + x as usize];
        let a = a.min(1.0);
        for q in 0..3 { p[q] += (c[q] - p[q]) * a; }
    }
    fn rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, c: Rgb, a: f32) {
        for y in y0..y1 { for x in x0..x1 { self.blend(x, y, c, a); } }
    }
    fn text(&mut self, x: i64, y: i64, s: &str, fs: i64, c: Rgb) -> i64 {
        let (w, h) = (s.chars().count() as i64 * 4 * fs + fs, 7 * fs);
        self.rect(x, y, x + w, y + h, INK, 0.62);
        for (i, ch) in s.chars().enumerate() {
            let g = glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..3 {
                    if bits & (4 >> col) != 0 {
                        let (gx, gy) = (x + fs + (i as i64 * 4 + col as i64) * fs, y + fs + row as i64 * fs);
                        self.rect(gx, gy, gx + fs, gy + fs, c, 1.0);
                    }
                }
            }
        }
        w
    }
}

/// 3x5 bitmap glyphs (3 bits per row, top to bottom).
const GLYPHS: &[(u8, [u8; 5])] = &[
    (b'0', [7,5,5,5,7]), (b'1', [2,6,2,2,7]), (b'2', [7,1,7,4,7]), (b'3', [7,1,3,1,7]), (b'4', [5,5,7,1,1]),
    (b'5', [7,4,7,1,7]), (b'6', [7,4,7,5,7]), (b'7', [7,1,1,2,2]), (b'8', [7,5,7,5,7]), (b'9', [7,5,7,1,7]),
    (b'-', [0,0,7,0,0]), (b'+', [0,2,7,2,0]), (b'.', [0,0,0,0,2]), (b',', [0,0,0,2,4]), (b':', [0,2,0,2,0]),
    (b';', [0,2,0,2,4]), (b'\'', [2,2,0,0,0]), (b'=', [0,7,0,7,0]), (b'/', [1,1,2,4,4]), (b'(', [1,2,2,2,1]),
    (b')', [4,2,2,2,4]), (b'#', [5,7,5,7,5]), (b'_', [0,0,0,0,7]), (b'?', [7,1,2,0,2]),
    (b'A', [2,5,7,5,5]), (b'B', [6,5,6,5,6]), (b'C', [3,4,4,4,3]), (b'D', [6,5,5,5,6]), (b'E', [7,4,6,4,7]),
    (b'F', [7,4,6,4,4]), (b'G', [3,4,5,5,3]), (b'H', [5,5,7,5,5]), (b'I', [7,2,2,2,7]), (b'J', [1,1,1,5,2]),
    (b'K', [5,5,6,5,5]), (b'L', [4,4,4,4,7]), (b'M', [5,7,7,5,5]), (b'N', [6,5,5,5,5]), (b'O', [2,5,5,5,2]),
    (b'P', [6,5,6,4,4]), (b'Q', [2,5,5,6,3]), (b'R', [6,5,6,5,5]), (b'S', [3,4,2,1,6]), (b'T', [7,2,2,2,2]),
    (b'U', [5,5,5,5,7]), (b'V', [5,5,5,5,2]), (b'W', [5,5,7,7,5]), (b'X', [5,5,2,5,5]), (b'Y', [5,5,2,2,2]),
    (b'Z', [7,1,2,4,7]),
];

fn glyph(c: char) -> [u8; 5] {
    let u = c.to_ascii_uppercase();
    if !u.is_ascii() { return [0; 5]; }
    GLYPHS.iter().find(|&&(k, _)| k == u as u8).map_or([0; 5], |&(_, g)| g)
}

fn nice_step(min: f32) -> f32 {
    let mut p = 10f32.powf(min.max(1e-3).log10().floor());
    loop {
        for m in [1.0, 2.0, 2.5, 5.0] {
            if m * p >= min { return m * p; }
        }
        p *= 10.0;
    }
}

fn fmt_units(v: f32) -> String {
    if (v - v.round()).abs() < 1e-3 { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
}

fn grid_line(img: &mut Img, x: i64, y: i64, a: f32) {
    if x < 0 || y < 0 || x >= img.w as i64 || y >= img.h as i64 { return; }
    let c = if luminance(img.px[y as usize * img.w + x as usize]) > 0.16 { [0.0, 0.01, 0.03] } else { [0.75, 0.92, 1.0] };
    img.blend(x, y, c, a);
}

fn draw_grid(img: &mut Img, m: &Map, step: f32, fs: i64) -> Result<(), String> {
    let ppu = m.s * m.kx;
    if step > 0.0 && step * m.s * m.kx.min(m.ky) < 1.0 {
        let min = 1.0 / (m.s * m.kx.min(m.ky));
        return Err(format!("--grid {step}: lines closer than a pixel of this look; want at least {min:.2} units"));
    }
    let major = if step > 0.0 { step } else { nice_step(90.0 / ppu) };
    let minor = [5.0, 4.0, 2.0].into_iter().map(|d| major / d).find(|s| s * ppu >= 14.0);
    let ((u0, v0), (u1, v1)) = (m.from(0.0, 0.0), m.from(img.w as f32, img.h as f32));
    let ((ua, ub), (va, vb)) = ((u0.min(u1), u0.max(u1)), (v0.min(v1), v0.max(v1)));
    let thick = if fs >= 3 { 2 } else { 1 };
    let mut lines = |st: f32, alpha: f32, w: i64| {
        let mut k = (ua / st).ceil() as i64;
        while k as f32 * st <= ub {
            let (ox, _) = m.to(k as f32 * st, 0.0);
            for dx in 0..w { for y in 0..img.h as i64 { grid_line(img, ox.floor() as i64 + dx, y, alpha); } }
            k += 1;
        }
        let mut k = (va / st).ceil() as i64;
        while k as f32 * st <= vb {
            let (_, oy) = m.to(0.0, k as f32 * st);
            for dy in 0..w { for x in 0..img.w as i64 { grid_line(img, x, oy.floor() as i64 + dy, alpha); } }
            k += 1;
        }
    };
    if let Some(mi) = minor { lines(mi, 0.2, 1); }
    lines(major, 0.55, thick);
    let lab: Rgb = [0.95, 0.95, 0.85];
    let mut xs: Vec<f32> = ((ua / major).ceil() as i64..).map(|k| k as f32 * major).take_while(|&u| u <= ub).collect();
    if m.mirror { xs.reverse(); }
    let mut last = -1000;
    for u in xs {
        let x = m.to(u, 0.0).0.round() as i64 + 3;
        if x > last && x < img.w as i64 - 2 * fs {
            last = x + img.text(x, 2, &fmt_units(u), fs, lab) + 4 * fs;
        }
    }
    let mut last = 7 * fs + 4;
    for k in ((va / major).ceil() as i64..).take_while(|&k| k as f32 * major <= vb) {
        let y = m.to(0.0, k as f32 * major).1.round() as i64 + 3;
        if y > last && y < img.h as i64 - 16 * fs {
            img.text(2, y, &fmt_units(k as f32 * major), fs, lab);
            last = y + 9 * fs;
        }
    }
    let legend = match minor {
        Some(mi) => format!("GRID {} / {} UNITS", fmt_units(major), fmt_units(mi)),
        None => format!("GRID {} UNITS", fmt_units(major)),
    };
    img.text(2, img.h as i64 - 7 * fs - 2, &legend, fs, lab);
    Ok(())
}

fn draw_masks(img: &mut Img, map: &Map, masks: &[Arc<paint::Mask>]) {
    let colors = [[1.0, 0.15, 0.65], [0.0, 0.85, 1.0], [0.85, 1.0, 0.1]];
    let (w, h) = (img.w, img.h);
    let mut alpha = Vec::new();
    for (i, mask) in masks.iter().enumerate() {
        let color = colors[i % colors.len()];
        let sample = |x: i64, y: i64| {
            let (u, v) = map.from(x as f32 + 0.5, y as f32 + 0.5);
            mask.sample(u, v).clamp(0.0, 1.0)
        };
        alpha.clear();
        alpha.reserve(w * h);
        for y in 0..h { for x in 0..w { alpha.push(sample(x as i64, y as i64)); } }
        let at = |xx: i64, yy: i64| {
            if xx >= 0 && yy >= 0 && xx < w as i64 && yy < h as i64 { alpha[yy as usize * w + xx as usize] }
            else { sample(xx, yy) }
        };
        for y in 0..h {
            for x in 0..w {
                let a = alpha[y * w + x];
                let (xi, yi) = (x as i64, y as i64);
                img.blend(xi, yi, color, 0.14 * a);
                let inside = a >= 0.5;
                if [(xi - 1, yi), (xi + 1, yi), (xi, yi - 1), (xi, yi + 1)].iter().any(|&(xx, yy)| (at(xx, yy) >= 0.5) != inside) {
                    img.blend(xi, yi, color, 0.9);
                }
            }
        }
    }
}

pub(crate) fn encode_png(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(rgb, w, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

pub(crate) fn label_rgb(im: &mut image::RgbImage, labels: &[(f32, f32, String)]) {
    let (w, h) = (im.width() as usize, im.height() as usize);
    let mut img = Img { w, h, px: im.pixels().map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]).collect() };
    let fs = ((w / 520) as i64).max(1);
    for (fx, fy, s) in labels {
        img.text((fx * w as f32) as i64 + 2, (fy * h as f32) as i64, s, fs, [0.96, 0.95, 0.9]);
    }
    for (dst, src) in im.pixels_mut().zip(&img.px) {
        for q in 0..3 { dst[q] = (src[q].clamp(0.0, 1.0) * 255.0).round() as u8; }
    }
}

pub fn look(c: &Canvas, v: &View, out: &Path) -> Result<(usize, usize), String> {
    let (w, h, png) = render(c, v)?;
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(out, png).map_err(|e| e.to_string())?;
    Ok((w, h))
}

pub fn companions(c: &Canvas, views: &[(View, PathBuf)]) {
    if !views.iter().any(|(v, _)| v.display_eligible()) { return; }
    let prepared = c.prepare_optics();
    for preset in DISPLAY_PRESETS {
        let seen = prepared.seen_lit(preset.light.0, preset.light.1, 1.0);
        for (v, out) in views.iter().filter(|(v, _)| v.display_eligible()) {
            let res = (|| -> Result<(), String> {
                let mut lit = v.clone();
                lit.light = Some(preset.light);
                let (_, _, png) = render_seen(c, &lit, Some(&seen))?;
                let dir = out.parent().unwrap_or_else(|| Path::new("")).join(preset.folder);
                let name = out.file_name().ok_or("display companion needs a PNG filename")?;
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                std::fs::write(dir.join(name), png).map_err(|e| e.to_string())
            })();
            if let Err(e) = res { eprintln!("warning: couldn't save {} companion for {}: {e}", preset.name, out.display()); }
        }
    }
}

pub fn render(c: &Canvas, v: &View) -> Result<(usize, usize, Vec<u8>), String> { render_seen(c, v, None) }

pub(crate) fn render_rgb(c: &Canvas, v: &View) -> Result<image::RgbImage, String> {
    let px = match v.light {
        Some((az, el)) => c.seen_lit(az, el, 1.0),
        None => c.seen(),
    };
    let (ow, oh, buf) = render_rgb_pixels(c.window(), v, &px, false)?;
    image::RgbImage::from_raw(ow as u32, oh as u32, buf).ok_or_else(|| "look: bad RGB buffer".into())
}

pub fn render_pair(c: &Canvas, v: &View, seen: &[Rgb]) -> Result<((usize, usize, Vec<u8>), (usize, usize, Vec<u8>)), String> {
    let mut v = v.clone();
    loop {
        let (a, b) = (render_seen(c, &v, Some(seen))?, render(c, &v)?);
        if (a.0, a.1) == (b.0, b.1) || v.crop.is_some() { return Ok((a, b)); }
        v.size = Some(a.0.max(a.1).min(b.0.max(b.1)));
    }
}

pub fn render_seen(c: &Canvas, v: &View, seen: Option<&[Rgb]>) -> Result<(usize, usize, Vec<u8>), String> {
    let own;
    let px: &[Rgb] = match seen {
        Some(px) => px,
        None => {
            own = match v.light {
                Some((az, el)) => c.seen_lit(az, el, 1.0),
                None => c.seen(),
            };
            &own
        }
    };
    render_pixels(c.window(), v, px)
}

fn crop_bounds(f: paint::Frame, v: &View) -> Result<(usize, usize, usize, usize), String> {
    let (wx0, wy0, wx1, wy1) = (f.x0, f.y0, f.x0 + f.w, f.y0 + f.h);
    match v.crop {
        None => Ok((wx0, wy0, wx1, wy1)),
        Some([a, b, cc, d]) => {
            let cl = |u: f32, lo: usize, hi: usize| ((u * f.scale).round().max(0.0) as usize).clamp(lo, hi);
            let r = (cl(a, wx0, wx1), cl(b, wy0, wy1), cl(cc, wx0, wx1), cl(d, wy0, wy1));
            if r.2 <= r.0 || r.3 <= r.1 { Err("--crop is empty or outside the canvas".into()) } else { Ok(r) }
        }
    }
}

pub fn crop_scale(f: paint::Frame, v: &View, w: usize, h: usize) -> Result<String, String> {
    if v.crop.is_none() { return Ok(String::new()); }
    let (x0, y0, x1, y1) = crop_bounds(f, v)?;
    Ok(format!("; scale {:.4} x {:.4} px/unit", w as f32 * f.scale / (x1 - x0) as f32, h as f32 * f.scale / (y1 - y0) as f32))
}

fn render_at_size(f: paint::Frame, v: &View, px: &[Rgb], bounds: (usize, usize, usize, usize), size: usize) -> Result<(usize, usize, Vec<u8>), String> {
    let (wx0, wy0) = (f.x0, f.y0);
    let (x0, y0, x1, y1) = bounds;
    let (cw, ch) = (x1 - x0, y1 - y0);
    let long = cw.max(ch);
    let (ow, oh, mut img): (usize, usize, Vec<Rgb>) = if long > size {
        let k = size as f32 / long as f32;
        let (ow, oh) = (((cw as f32 * k).round() as usize).max(1), ((ch as f32 * k).round() as usize).max(1));
        (ow, oh, crate::output::average_linear(px, f.w, [x0 - wx0, y0 - wy0, x1 - wx0, y1 - wy0], ow, oh))
    } else {
        (cw, ch, (0..cw * ch).map(|i| px[(y0 - wy0 + i / cw) * f.w + x0 - wx0 + i % cw]).collect())
    };
    if v.squint { img = blur_rgb(&img, ow, oh, (ow.max(oh) as f32 * 0.012).max(2.0)); }
    if v.value { for p in &mut img { *p = [luminance(*p); 3]; } }
    if v.edges { img = edges(&img, ow, oh); }
    if v.mirror { for row in img.chunks_mut(ow) { row.reverse(); } }
    let map = Map { s: f.scale, px0: x0 as f32, py0: y0 as f32, kx: ow as f32 / cw as f32, ky: oh as f32 / ch as f32, ow, mirror: v.mirror };
    let fs = if ow.max(oh) >= 1500 { 3 } else { 2 };
    let mut im = Img { w: ow, h: oh, px: img };
    draw_masks(&mut im, &map, &v.overlays);
    if let Some(step) = v.grid { draw_grid(&mut im, &map, step, fs)?; }
    Ok((ow, oh, crate::output::rgb8(&im.px, ow)))
}

fn initial_size(f: paint::Frame, v: &View, bounds: (usize, usize, usize, usize)) -> Result<usize, String> {
    let (cw, ch) = (bounds.2 - bounds.0, bounds.3 - bounds.1);
    let long = cw.max(ch);
    if long == 0 || cw == 0 || ch == 0 { return Err("look: canvas is empty".into()); }
    let shown = if f.scale > LOOK_SCALE { ((long as f32 * LOOK_SCALE / f.scale).round() as usize).max(1) } else { long };
    Ok(if v.crop.is_some() { shown.min(v.size.unwrap_or(1200).clamp(1, 1200)) } else { v.size.unwrap_or(1000).clamp(1, 1600) })
}

fn render_rgb_pixels(f: paint::Frame, v: &View, px: &[Rgb], budget: bool) -> Result<(usize, usize, Vec<u8>), String> {
    if f.w.checked_mul(f.h) != Some(px.len()) {
        return Err("look: optical pixels do not match the captured frame".into());
    }
    let bounds = crop_bounds(f, v)?;
    let mut size = initial_size(f, v, bounds)?;
    loop {
        let (ow, oh, buf) = render_at_size(f, v, px, bounds, size)?;
        if !budget || v.crop.is_some() { return Ok((ow, oh, buf)); }
        let png = encode_png(&buf, ow as u32, oh as u32)?;
        if png.len() <= 3_000_000 { return Ok((ow, oh, buf)); }
        size = (ow.max(oh) * 4 / 5).max(1);
    }
}

pub fn render_pixels(f: paint::Frame, v: &View, px: &[Rgb]) -> Result<(usize, usize, Vec<u8>), String> {
    if f.w.checked_mul(f.h) != Some(px.len()) {
        return Err("look: optical pixels do not match the captured frame".into());
    }
    let bounds = crop_bounds(f, v)?;
    let mut size = initial_size(f, v, bounds)?;
    loop {
        let (ow, oh, buf) = render_at_size(f, v, px, bounds, size)?;
        let png = encode_png(&buf, ow as u32, oh as u32)?;
        if v.crop.is_none() && png.len() > 3_000_000 {
            size = (ow.max(oh) * 4 / 5).max(1);
            continue;
        }
        return Ok((ow, oh, png));
    }
}

fn lightness(y: f32) -> f32 {
    let d = 6.0f32 / 29.0;
    1.16 * if y > d * d * d { y.cbrt() } else { y / (3.0 * d * d) + 4.0 / 29.0 } - 0.16
}

fn edges(img: &[Rgb], w: usize, h: usize) -> Vec<Rgb> {
    let l: Vec<f32> = img.iter().map(|p| lightness(luminance(*p))).collect();
    let (s1, s2) = (2f32.sqrt(), 12f32.sqrt());
    let (fine, coarse) = (blur_scalar(&l, w, h, 1.0), blur_scalar(&l, w, h, 5.0));
    let grad = |b: &[f32], x: usize, y: usize| {
        ((b[y * w + (x + 1).min(w - 1)] - b[y * w + x.saturating_sub(1)]) * 0.5,
         (b[(y + 1).min(h - 1) * w + x] - b[y.saturating_sub(1) * w + x]) * 0.5)
    };
    let g: Vec<(f32, f32)> = (0..w * h).map(|i| grad(&coarse, i % w, i / w)).collect();
    let f: Vec<f32> = (0..w * h).map(|i| { let (x, y) = grad(&fine, i % w, i / w); x.hypot(y) }).collect();
    let inside = |x: i64, y: i64| x >= 0 && y >= 0 && x < w as i64 && y < h as i64;
    let mag = |x: i64, y: i64| if inside(x, y) { let (gx, gy) = g[y as usize * w + x as usize]; gx.hypot(gy) } else { 0.0 };
    let bg: Vec<Rgb> = img.iter().map(|p| [luminance(*p) * 0.12; 3]).collect();
    let mut out = bg.clone();
    let mut strength = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (gx, gy) = g[y * w + x];
            let m = gx.hypot(gy);
            if m <= 0.0 { continue; }
            let dx = if gx.abs() >= 0.4142 * gy.abs() { gx.signum() as i64 } else { 0 };
            let dy = if gy.abs() >= 0.4142 * gx.abs() { gy.signum() as i64 } else { 0 };
            let (xi, yi) = (x as i64, y as i64);
            if m < mag(xi + dx, yi + dy) || m <= mag(xi - dx, yi - dy) { continue; }
            let sharpest = (-3..=3)
                .map(|k| ((xi as f32 + k as f32 * gx / m).round() as i64, (yi as f32 + k as f32 * gy / m).round() as i64))
                .filter(|&(u, v)| inside(u, v))
                .map(|(u, v)| f[v as usize * w + u as usize])
                .fold(0.0, f32::max);
            let r = sharpest / m;
            let width = if r > 1.0 { ((s2 * s2 - r * r * s1 * s1) / (r * r - 1.0)).max(0.0).sqrt() } else { f32::INFINITY };
            let wd = width.min(3.0 * s2);
            let step = m * (std::f32::consts::TAU * (wd * wd + s2 * s2)).sqrt();
            let a = ((step - FAINT) / (CLEAR - FAINT)).clamp(0.0, 1.0);
            if a <= 0.0 { continue; }
            let t = ((width - HARD_PX) / (SOFT_PX - HARD_PX)).clamp(0.0, 1.0);
            let c: Rgb = std::array::from_fn(|q| HARD[q] + (SOFT[q] - HARD[q]) * t);
            for py in y.saturating_sub(1)..(y + 2).min(h) {
                for px in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = py * w + px;
                    if a > strength[j] {
                        strength[j] = a;
                        out[j] = std::array::from_fn(|q| bg[j][q] + (c[q] - bg[j][q]) * a);
                    }
                }
            }
        }
    }
    out
}

/// Three O(w*h) sliding-window truncated box blurs ≈ Gaussian of sd `r`.
fn blur_rgb(img: &[Rgb], w: usize, h: usize, r: f32) -> Vec<Rgb> {
    let k = ((r * 0.6).round() as usize).max(1);
    let mut a = img.to_vec();
    let mut b = vec![[0.0; 3]; w * h];
    for _ in 0..3 {
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let out = &mut b[y * w..(y + 1) * w];
            let mut s = [0.0f64; 3];
            for i in 0..=k.min(w - 1) { for q in 0..3 { s[q] += row[i][q] as f64; } }
            for x in 0..w {
                let (lo, hi) = (x.saturating_sub(k), (x + k).min(w - 1));
                let inv = 1.0 / (hi - lo + 1) as f64;
                out[x] = [(s[0] * inv) as f32, (s[1] * inv) as f32, (s[2] * inv) as f32];
                if x + k + 1 < w { for q in 0..3 { s[q] += row[x + k + 1][q] as f64; } }
                if x >= k { for q in 0..3 { s[q] -= row[x - k][q] as f64; } }
            }
        }
        for x in 0..w {
            let mut s = [0.0f64; 3];
            for j in 0..=k.min(h - 1) { for q in 0..3 { s[q] += b[j * w + x][q] as f64; } }
            for y in 0..h {
                let (lo, hi) = (y.saturating_sub(k), (y + k).min(h - 1));
                let inv = 1.0 / (hi - lo + 1) as f64;
                a[y * w + x] = [(s[0] * inv) as f32, (s[1] * inv) as f32, (s[2] * inv) as f32];
                if y + k + 1 < h { for q in 0..3 { s[q] += b[(y + k + 1) * w + x][q] as f64; } }
                if y >= k { for q in 0..3 { s[q] -= b[(y - k) * w + x][q] as f64; } }
            }
        }
    }
    a
}

fn blur_scalar(img: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let k = ((r * 0.6).round() as usize).max(1);
    let mut a = img.to_vec();
    let mut b = vec![0.0f32; w * h];
    for _ in 0..3 {
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let out = &mut b[y * w..(y + 1) * w];
            let mut s: f64 = row[..=k.min(w - 1)].iter().map(|&v| v as f64).sum();
            for x in 0..w {
                let (lo, hi) = (x.saturating_sub(k), (x + k).min(w - 1));
                out[x] = (s / (hi - lo + 1) as f64) as f32;
                if x + k + 1 < w { s += row[x + k + 1] as f64; }
                if x >= k { s -= row[x - k] as f64; }
            }
        }
        for x in 0..w {
            let mut s: f64 = (0..=k.min(h - 1)).map(|j| b[j * w + x] as f64).sum();
            for y in 0..h {
                let (lo, hi) = (y.saturating_sub(k), (y + k).min(h - 1));
                a[y * w + x] = (s / (hi - lo + 1) as f64) as f32;
                if y + k + 1 < h { s += b[(y + k + 1) * w + x] as f64; }
                if y >= k { s -= b[(y - k) * w + x] as f64; }
            }
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(args: &[&str]) -> View {
        View::parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn crops_and_whole_views_bounds_scale_and_pixels() {
        for width in [600, 2400, 4800] {
            let f = paint::Frame::new(width, width / 5, width as f32 / 1000.0);
            let px = vec![[0.2, 0.3, 0.4]; f.w * f.h];
            let v = view(&["--crop", "0,0,1000,100"]);
            let (w, h, _) = render_pixels(f, &v, &px).unwrap();
            let expected = width.min(1200);
            assert_eq!((w, h), (expected, expected / 10));
            assert_eq!(crop_scale(f, &v, w, h).unwrap(), format!("; scale {:.4} x {:.4} px/unit", expected as f32 / 1000.0, expected as f32 / 1000.0));
            assert_eq!(render_pixels(f, &view(&["--crop", "0,0,1000,100", "--size", "300"]), &px).unwrap().0, 300);
            assert_eq!(render_pixels(f, &view(&["--crop", "0,0,1000,100", "--size", "9999"]), &px).unwrap().0, expected);
        }
        let f = paint::Frame::new(100, 60, 0.1);
        let px: Vec<Rgb> = (0..f.w * f.h).map(|i| [i as f32 / 6000.0, 0.2, 0.3]).collect();
        let (w, h, png) = render_pixels(f, &view(&["--crop", "100,100,300,300"]), &px).unwrap();
        assert_eq!((w, h), (20, 20));
        let expected: Vec<Rgb> = (10..30).flat_map(|y| px[y * 100 + 10..y * 100 + 30].iter().copied()).collect();
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgb8().as_raw(), &crate::output::rgb8(&expected, w));
        let f = paint::Frame::new(2400, 24, 2.4);
        let px = vec![[0.3; 3]; f.w * f.h];
        assert_eq!(render_pixels(f, &View::default(), &px).unwrap().0, 1000);
        assert_eq!(render_pixels(f, &view(&["--size", "2000"]), &px).unwrap().0, 1600);
        assert!(crop_scale(f, &View::default(), 1000, 10).unwrap().is_empty());
        assert!(render_pixels(paint::Frame::new(120, 2400, 2.4), &view(&["--crop", "100,0,200,100"]), &vec![[0.2; 3]; 120 * 2400]).is_err());
    }

    #[test]
    fn masks_overlay_fill_and_outlines_in_crop_and_mirror_coordinates() {
        let f = paint::Frame::new(100, 60, 0.1);
        let px = vec![[0.2; 3]; f.w * f.h];
        let mut v = view(&["--mask", "shape, soft"]);
        assert_eq!(v.mask, ["shape", "soft"]);
        v.overlays = vec![
            Arc::new(paint::Mask::from_fn(f, |x, y| if (200.0..400.0).contains(&x) && (100.0..300.0).contains(&y) { 1.0 } else { 0.0 })),
            Arc::new(paint::Mask::from_fn(f, |x, y| if (600.0..800.0).contains(&x) && (100.0..300.0).contains(&y) { 0.25 } else { 0.0 })),
        ];
        let decode = |v: &View| image::load_from_memory(&render_pixels(f, v, &px).unwrap().2).unwrap().to_rgb8();
        let (original, shown) = (decode(&View::default()), decode(&v));
        assert_eq!(shown.get_pixel(5, 5), original.get_pixel(5, 5));
        assert_ne!(shown.get_pixel(30, 20), original.get_pixel(30, 20));
        assert!(shown.get_pixel(20, 20)[0] > shown.get_pixel(30, 20)[0]);
        let mut mirrored = v.clone();
        mirrored.mirror = true;
        assert_eq!(decode(&mirrored), image::imageops::flip_horizontal(&shown));
        v.crop = Some([100.0, 0.0, 500.0, 400.0]);
        assert_eq!(decode(&v), image::imageops::crop_imm(&shown, 10, 0, 40, 40).to_image());
        assert!(View::parse(&["--mask".into(), "a,".into()]).is_err());
        assert!(View::parse(&["--palette".into(), "--mask".into(), "shape".into()]).is_err());
    }

    #[test]
    fn value_edges_companions_and_pair_budget() {
        assert!(View::default().display_eligible() && !view(&["--mask", "sky"]).display_eligible());
        for m in ["value", "gray", "edges", "value,squint"] {
            let v = view(&["--mode", m]);
            assert_eq!(v.light, Some(crate::GALLERY_LIGHT), "{m}");
            assert!(!v.display_eligible());
        }
        assert_eq!(view(&["--mode", "value,relief"]).light, Some(RAKING));
        let c = Canvas::new(300, 1.0, paint::hex("#b08a5a")).with_linen(paint::Linen::fine(3));
        let value = view(&["--mode", "value"]);
        let shown = render(&c, &value).unwrap().2;
        assert!(shown == render_pixels(c.window(), &value, &c.seen_lit(115.0, 55.0, 1.0)).unwrap().2);
        assert!(shown != render(&c, &View { value: true, ..View::default() }).unwrap().2);
        let im = image::load_from_memory(&shown).unwrap().to_rgb8();
        assert!(im.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));

        let edges_of = |y: fn(usize) -> f32| {
            let px: Vec<Rgb> = (0..200 * 60).map(|i| [y(i % 200); 3]).collect();
            let f = paint::Frame { w: 200, h: 60, scale: 1.0, x0: 0, y0: 0, full_w: 200, full_h: 60 };
            image::load_from_memory(&render_pixels(f, &view(&["--mode", "edges"]), &px).unwrap().2).unwrap().to_rgb8()
        };
        let peak = |im: &image::RgbImage| (0..im.width()).map(|x| im.get_pixel(x, 30).0).max_by_key(|p| p[0].abs_diff(p[2])).unwrap();
        let hard = peak(&edges_of(|x| if x < 100 { 0.05 } else { 0.6 }));
        assert!(hard[0] > 200 && hard[2] < 60);
        let soft = peak(&edges_of(|x| 0.05 + 0.55 * ((x as f32 - 70.0) / 60.0).clamp(0.0, 1.0)));
        assert!(soft[2] > 200 && soft[0] < 60);
        let line = edges_of(|x| if (99..102).contains(&x) { 0.05 } else { 0.6 });
        assert!(line.pixels().all(|p| p[2] <= p[0]) && peak(&line)[0] > 200);
        let faint = edges_of(|x| if x < 100 { 0.3 } else { 0.31 });
        assert!(faint.pixels().all(|p| p[0] == p[1] && p[1] == p[2] && p[0] < 110));

        let c = Canvas::new_window(1600, 1.25, [0.6; 3], None);
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let noise: Vec<Rgb> = (0..c.window().w * c.window().h).map(|_| [0, 1, 2].map(|_| {
            rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
            (rng >> 40) as f32 / (1u64 << 24) as f32
        })).collect();
        let (a, b) = render_pair(&c, &View { size: Some(1600), ..View::default() }, &noise).unwrap();
        assert_eq!((a.0, a.1), (b.0, b.1));
        assert!(a.0 < 1600 && a.2.len() <= 3_000_000);
    }
}
