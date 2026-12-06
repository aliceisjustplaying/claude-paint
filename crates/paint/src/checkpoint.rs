//! Binary canvas checkpoints (`PAINTCK7`..`PAINTC22`): exact state persistence.

use crate::canvas::{Canvas, Frame};
use crate::surface::Linen;
use crate::wet::LAT;
use std::io::{self, BufWriter, Read, Write};

const MAGIC19: &[u8; 8] = b"PAINTC19";
const MAGIC20: &[u8; 8] = b"PAINTC20";
const MAGIC21: &[u8; 8] = b"PAINTC21";
const MAGIC22: &[u8; 8] = b"PAINTC22";
const HISTORICAL_LAT: usize = 7;

const PAPER_MARK: u64 = 0x52504150;
const SHEET_MARK: u64 = 0x54454853;
const SOAK_MARK: u64 = 0x4b414f53;
const DRAIN_MARK: u64 = 0x4e415244;
const SKIN_MARK: u64 = 0x4e494b53;
const SECTION_V: u64 = 1;

const QUARTER_TILES: u64 = 1 << 33;
const ADAPTIVE_SWEEP: u64 = 1 << 34;
const KNIFE_SKIM: u64 = 1 << 35;
const GLAZE_FILM: u64 = 1 << 36;
const BLEND_FEATHER: u64 = 1 << 37;
const BRUSH_SKIM: u64 = 1 << 38;
const RAG_LIFT: u64 = 1 << 39;
const LIQUID_FILM_LEVELS: u64 = 1 << 40;
const SEALED_DRAWING_GUIDE: u64 = 1 << 41;
const DRAWING_OPTICS: u64 = 1 << 42;
const ALL_FLAGS: u64 = QUARTER_TILES | ADAPTIVE_SWEEP | KNIFE_SKIM | GLAZE_FILM | BLEND_FEATHER | BRUSH_SKIM | RAG_LIFT | LIQUID_FILM_LEVELS | SEALED_DRAWING_GUIDE | DRAWING_OPTICS;

const OLD_ENGINE3: &str = "an engine-3 canvas saved before the thinner (format PAINTCK8, by the easel at af49348): this easel saves engine 3 as PAINTCK9 and doesn't convert old saves; open it with that version (git af49348) or replay its log";

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[inline]
fn put_u64(w: &mut impl Write, v: u64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

#[inline]
fn put_f32(w: &mut impl Write, v: f32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

#[inline]
fn get_u64(r: &mut impl Read) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

#[inline]
fn get_f32(r: &mut impl Read) -> io::Result<f32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(f32::from_le_bytes(b))
}

#[inline]
fn get_usize(r: &mut impl Read, msg: &str) -> io::Result<usize> {
    usize::try_from(get_u64(r)?).map_err(|_| bad(msg))
}

/// Bulk write an `f32` slice (zero-copy on little-endian hosts).
fn put_f32_slice(w: &mut impl Write, s: &[f32]) -> io::Result<()> {
    #[cfg(target_endian = "little")]
    {
        let bytes = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u8>(), std::mem::size_of_val(s)) };
        w.write_all(bytes)
    }
    #[cfg(not(target_endian = "little"))]
    {
        for &x in s { put_f32(w, x)?; }
        Ok(())
    }
}

/// Write an iterator of `f32` directly into a buffered writer (no per-call heap buffer).
fn put_all(w: &mut impl Write, v: impl Iterator<Item = f32>) -> io::Result<()> {
    for x in v { w.write_all(&x.to_le_bytes())?; }
    Ok(())
}

/// Read `n` little-endian `f32` values directly into a `Vec<f32>`.
fn get_all(r: &mut impl Read, n: usize) -> io::Result<Vec<f32>> {
    let mut v = vec![0.0f32; n];
    #[cfg(target_endian = "little")]
    {
        let bytes = unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<u8>(), n * 4) };
        r.read_exact(bytes)?;
    }
    #[cfg(not(target_endian = "little"))]
    {
        for x in &mut v { *x = get_f32(r)?; }
    }
    Ok(v)
}

fn get_f32_arr<const K: usize>(r: &mut impl Read) -> io::Result<[f32; K]> {
    let mut out = [0.0f32; K];
    #[cfg(target_endian = "little")]
    {
        let bytes = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), K * 4) };
        r.read_exact(bytes)?;
    }
    #[cfg(not(target_endian = "little"))]
    {
        for x in &mut out { *x = get_f32(r)?; }
    }
    Ok(out)
}

fn get_into(r: &mut impl Read, n: usize, mut put: impl FnMut(f32)) -> io::Result<()> {
    let mut buf = [0u8; 1 << 16];
    let mut left = n * 4;
    while left > 0 {
        let take = left.min(buf.len());
        r.read_exact(&mut buf[..take])?;
        for b in buf[..take].as_chunks::<4>().0 { put(f32::from_le_bytes(*b)); }
        left -= take;
    }
    Ok(())
}

fn check_section_version(r: &mut impl Read, name: &str) -> io::Result<()> {
    match get_u64(r)? {
        SECTION_V => Ok(()),
        v => Err(bad(&format!("checkpoint {name} section is version {v}; this easel reads version {SECTION_V} only"))),
    }
}

fn put_parts(w: &mut impl Write, parts: &[(usize, f32)]) -> io::Result<()> {
    put_u64(w, parts.len() as u64)?;
    for &(i, amount) in parts {
        put_u64(w, i as u64)?;
        put_f32(w, amount)?;
    }
    Ok(())
}

fn get_parts(r: &mut impl Read, count: usize, what: &str) -> io::Result<Vec<(usize, f32)>> {
    let mut parts = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let i = get_usize(r, what)?;
        let amount = get_f32(r)?;
        if !amount.is_finite() || amount < 0.0 || parts.iter().any(|p: &(usize, f32)| p.0 == i) {
            return Err(bad(&format!("{what} list is invalid")));
        }
        parts.push((i, amount));
    }
    Ok(parts)
}

fn write_soak(w: &mut impl Write, s: &crate::soak::Soak) -> io::Result<()> {
    if !s.fabric.is_valid() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the raw canvas's fabric is invalid: {:?}", s.fabric)));
    }
    let name = s.fabric.name.as_bytes();
    put_u64(w, SOAK_MARK)?;
    put_u64(w, SECTION_V)?;
    put_u64(w, name.len() as u64)?;
    w.write_all(name)?;
    let f = &s.fabric;
    put_f32_slice(w, &[f.color[0], f.color[1], f.color[2], f.cap_um, f.warp_bias])?;
    put_u64(w, s.t0.to_bits())?;
    put_u64(w, s.seed)?;
    put_f32_slice(w, &s.weave)
}

fn read_soak_body(r: &mut impl Read, n: usize) -> io::Result<crate::soak::Soak> {
    check_section_version(r, "soak")?;
    let len = get_u64(r)?;
    if len > crate::soak::NAME_MAX as u64 { return Err(bad("checkpoint fabric name is invalid")); }
    let mut name = vec![0u8; len as usize];
    r.read_exact(&mut name)?;
    let name = String::from_utf8(name).map_err(|_| bad("checkpoint fabric name is not UTF-8"))?;
    let v = get_f32_arr::<5>(r)?;
    let (t0, seed) = (f64::from_bits(get_u64(r)?), get_u64(r)?);
    let weave = get_all(r, n)?;
    let fabric = crate::soak::Fabric { name: name.into(), color: [v[0], v[1], v[2]], cap_um: v[3], warp_bias: v[4] };
    let amp = crate::soak::WEAVE_AMP;
    if !(fabric.is_valid() && t0.is_finite() && weave.iter().all(|&q| (1.0 - amp..=1.0 + amp).contains(&q))) {
        return Err(bad("checkpoint soak is invalid"));
    }
    Ok(crate::soak::Soak::new(fabric, t0, seed, weave))
}

fn write_paper(w: &mut impl Write, p: &crate::paper::Paper, micro: &[f32]) -> io::Result<()> {
    put_u64(w, PAPER_MARK)?;
    put_u64(w, SECTION_V)?;
    put_f32_slice(w, &[p.grammage, p.fiber_mm, p.fiber_um, p.thick_um, p.coarseness, p.porosity, p.floc, p.floc_mm, p.press, p.calender, p.absorbent, p.z_mpa])?;
    put_u64(w, p.seed)?;
    match p.felt {
        None => put_u64(w, 0)?,
        Some(f) => { put_u64(w, 1)?; put_f32_slice(w, &[f.cell_mm, f.depth_um])?; }
    }
    match p.laid {
        None => put_u64(w, 0)?,
        Some(l) => { put_u64(w, 1)?; put_f32_slice(w, &[l.per_cm, l.chain_mm, l.deficit])?; }
    }
    put_f32_slice(w, micro)
}

fn read_paper_body(r: &mut impl Read, n: usize) -> io::Result<(crate::paper::Paper, Vec<f32>)> {
    use crate::paper::{Felt, Laid, Paper};
    check_section_version(r, "paper")?;
    let v = get_f32_arr::<12>(r)?;
    let seed = get_u64(r)?;
    let felt = match get_u64(r)? {
        0 => None,
        1 => { let [cell_mm, depth_um] = get_f32_arr(r)?; Some(Felt { cell_mm, depth_um }) }
        _ => return Err(bad("checkpoint paper felt flag is invalid")),
    };
    let laid = match get_u64(r)? {
        0 => None,
        1 => { let [per_cm, chain_mm, deficit] = get_f32_arr(r)?; Some(Laid { per_cm, chain_mm, deficit }) }
        _ => return Err(bad("checkpoint paper laid flag is invalid")),
    };
    let micro = get_all(r, n)?;
    let ok = v.iter().all(|x| x.is_finite())
        && felt.is_none_or(|f| f.cell_mm.is_finite() && f.depth_um.is_finite())
        && laid.is_none_or(|l| [l.per_cm, l.chain_mm, l.deficit].iter().all(|x| x.is_finite()))
        && micro.iter().all(|x| x.is_finite() && *x >= 0.0);
    if !ok { return Err(bad("checkpoint paper is invalid")); }
    let p = Paper {
        grammage: v[0], fiber_mm: v[1], fiber_um: v[2], thick_um: v[3], coarseness: v[4], porosity: v[5],
        floc: v[6], floc_mm: v[7], press: v[8], calender: v[9], absorbent: v[10], z_mpa: v[11], felt, laid, seed,
    };
    Ok((p, micro))
}

fn write_sheet(w: &mut impl Write, s: &crate::sheet::Sheet) -> io::Result<()> {
    put_u64(w, SHEET_MARK)?;
    put_u64(w, SECTION_V)?;
    put_f32_slice(w, &[s.caliper_um, s.micro_um, s.tone[0], s.tone[1], s.tone[2]])?;
    put_all(w, s.over.iter().map(|&o| if o { 1.0 } else { 0.0 }))?;
    put_f32_slice(w, &s.a)?;
    put_all(w, s.r.iter().flat_map(|c| *c))
}

fn read_sheet_body(r: &mut impl Read, n: usize) -> io::Result<crate::sheet::Sheet> {
    check_section_version(r, "sheet")?;
    let v = get_f32_arr::<5>(r)?;
    let over = get_all(r, n)?;
    if !over.iter().all(|&o| o == 0.0 || o == 1.0) { return Err(bad("checkpoint sheet mask is invalid")); }
    let a = get_all(r, n)?;
    let rgb = get_all(r, n * 3)?;
    if !v.iter().chain(&a).chain(&rgb).all(|x| x.is_finite()) { return Err(bad("checkpoint sheet is invalid")); }
    Ok(crate::sheet::Sheet {
        over: over.into_iter().map(|o| o > 0.5).collect(),
        caliper_um: v[0], micro_um: v[1], tone: [v[2], v[3], v[4]],
        a, r: rgb.as_chunks::<3>().0.to_vec(),
    })
}

fn parse_magic(m: &[u8; 8]) -> Option<u32> {
    match m {
        b"PAINTCK7" => Some(7),
        b"PAINTCK8" => Some(8),
        b"PAINTCK9" => Some(9),
        [b'P', b'A', b'I', b'N', b'T', b'C', d1 @ b'1'..=b'2', d0 @ b'0'..=b'9'] => {
            let v = (d1 - b'0') as u32 * 10 + (d0 - b'0') as u32;
            (10..=22).contains(&v).then_some(v)
        }
        _ => None,
    }
}

/// Decoded checkpoint envelope (replaces scattered version/flag state).
struct Format {
    base: u32,
    own_mixer: bool,
    identity: u64,
    pigments: bool,
    layers: bool,
    spectral_backing: bool,
    material: bool,
}

impl Format {
    fn read(r: &mut impl Read, magic_version: u32) -> io::Result<Self> {
        let material = magic_version == 22;
        let version = if material {
            match get_u64(r)? {
                v @ 19..=21 => v as u32,
                _ => return Err(bad("checkpoint material base format is invalid")),
            }
        } else { magic_version };
        let own_mixer = version >= 19;
        let identity = if own_mixer { get_u64(r)? } else { 0 };
        if own_mixer && ![crate::mixer::identity(), crate::mixer::identity9(), crate::mixer::film_identity()].contains(&identity) {
            return Err(bad("checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build"));
        }
        let mut pigments = version == 18;
        let base = if pigments || own_mixer {
            let v = get_u64(r)?;
            if !(8..=17).contains(&v) { return Err(bad("checkpoint base format is invalid")); }
            if own_mixer {
                pigments = match get_u64(r)? {
                    0 => false,
                    1 => true,
                    _ => return Err(bad("checkpoint pigment flag is invalid")),
                };
            }
            v as u32
        } else { version };
        Ok(Self { base, own_mixer, identity, pigments, layers: version == 20, spectral_backing: version == 21, material })
    }
}

/// Read just the header of a checkpoint (to validate it before loading).
pub fn read_header(r: &mut impl Read) -> io::Result<String> {
    read_magic_header(r).map(|(_, h)| h)
}

fn read_magic_header(r: &mut impl Read) -> io::Result<(u32, String)> {
    let mut m = [0u8; 8];
    r.read_exact(&mut m)?;
    let version = parse_magic(&m).ok_or_else(|| bad("not a canvas checkpoint (or an older format)"))?;
    let n = get_u64(r)? as usize;
    if n > 1 << 20 { return Err(bad("checkpoint header too long")); }
    let mut h = vec![0u8; n];
    r.read_exact(&mut h)?;
    let head = String::from_utf8(h).map_err(|_| bad("checkpoint header is not UTF-8"))?;
    if version == 7 && head.lines().filter_map(|l| l.strip_prefix("engine=")).any(|v| v.trim() != "1") {
        return Err(bad("PAINTCK7 is an engine-1 checkpoint"));
    }
    if version == 8 && head.lines().filter_map(|l| l.strip_prefix("engine=")).any(|v| v.trim().parse::<u32>().is_ok_and(|e| e >= 3)) {
        return Err(bad(OLD_ENGINE3));
    }
    Ok((version, head))
}

fn expected_identity(c: &Canvas) -> u64 {
    if c.spectral_films() { crate::mixer::film_identity() }
    else if c.engine >= crate::PIGMENT_MIXER { crate::mixer::identity9() }
    else { crate::mixer::identity() }
}

impl Canvas {
    fn encode_engine_word(&self) -> u64 {
        let mut w = self.engine as u64;
        for (bit, on) in [
            (DRAWING_OPTICS, self.drawing_optics), (SEALED_DRAWING_GUIDE, self.sealed_drawing_guide),
            (LIQUID_FILM_LEVELS, self.liquid_film_levels), (QUARTER_TILES, self.quarter_tiles),
            (ADAPTIVE_SWEEP, self.adaptive_sweep), (GLAZE_FILM, self.glaze_film),
            (RAG_LIFT, self.rag_lift), (KNIFE_SKIM, self.knife_skim),
            (BLEND_FEATHER, self.blend_feather), (BRUSH_SKIM, self.brush_skim),
        ] {
            if on { w |= bit; }
        }
        w
    }

    fn decode_engine_word(&mut self, word: u64) -> io::Result<()> {
        self.quarter_tiles = word & QUARTER_TILES != 0;
        self.adaptive_sweep = word & ADAPTIVE_SWEEP != 0;
        self.glaze_film = word & GLAZE_FILM != 0;
        self.rag_lift = word & RAG_LIFT != 0;
        self.knife_skim = word & KNIFE_SKIM != 0;
        self.blend_feather = word & BLEND_FEATHER != 0;
        self.brush_skim = word & BRUSH_SKIM != 0;
        self.liquid_film_levels = word & LIQUID_FILM_LEVELS != 0;
        self.sealed_drawing_guide = word & SEALED_DRAWING_GUIDE != 0;
        self.drawing_optics = word & DRAWING_OPTICS != 0;
        let v = u32::try_from(word & !ALL_FLAGS).map_err(|_| bad("checkpoint engine version is invalid"))?;
        let e7 = matches!(v, crate::engine7::ENGINE | crate::REACH_END | crate::PIGMENT_MIXER);
        let valid = crate::supported_engine(v)
            && (!self.liquid_film_levels || v >= 4)
            && (!(self.quarter_tiles || self.adaptive_sweep) || v == 5)
            && (!(self.glaze_film || self.rag_lift || self.knife_skim || self.blend_feather || self.brush_skim) || e7);
        if !valid { return Err(bad("checkpoint engine version is invalid")); }
        self.engine = v;
        Ok(())
    }

    /// Write the complete canvas state (dries nothing) after `header`.
    pub fn write_state(&self, w: &mut impl Write, header: &str) -> io::Result<()> {
        let mut bw = BufWriter::with_capacity(1 << 16, w);
        self.write_state_buf(&mut bw, header)?;
        bw.flush()
    }

    fn write_state_buf(&self, w: &mut impl Write, header: &str) -> io::Result<()> {
        if self.soak.is_some() && self.engine < 3 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a raw canvas is engine 3's: this one is set to an older engine"));
        }
        if self.drain && self.engine < 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the drain switch drains engine 4's oil: this canvas is set to an older engine"));
        }
        if self.paper.is_some() && (self.engine < 4 || self.soak.is_some() || self.micro.len() != self.f.w * self.f.h) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a sheet of paper is engine 4's or later, on no raw cloth, with its pores laid (`with_paper`)"));
        }
        if self.sheet.is_some() && self.engine < 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a sheet laid on the picture is engine 4's or later"));
        }
        let layers = self.wet.lat.iter().any(|p| !p.layers.is_empty());
        let pigments = layers || self.wet.lat.iter().any(|p| !p.parts.is_empty());
        let backing = self.spectral_films() && !self.backing.is_empty();
        let material = self.material >= 1;
        let version = match (self.engine, self.soak.is_some()) {
            _ if self.drain && self.sheet.is_some() => 17,
            _ if self.sheet.is_some() => 15,
            _ if self.drain && self.paper.is_some() => 16,
            _ if self.drain => 14,
            _ if self.paper.is_some() => 13,
            (3, true) => 10,
            (3, false) => 9,
            (4.., true) => 12,
            (4.., false) => 11,
            _ => 8,
        };
        w.write_all(if material { MAGIC22 } else if backing { MAGIC21 } else if layers { MAGIC20 } else { MAGIC19 })?;
        put_u64(w, header.len() as u64)?;
        w.write_all(header.as_bytes())?;
        if material { put_u64(w, if backing { 21 } else if layers { 20 } else { 19 })?; }
        put_u64(w, expected_identity(self))?;
        put_u64(w, version)?;
        put_u64(w, u64::from(pigments))?;

        let f = self.f;
        for v in [f.w, f.h, f.x0, f.y0, f.full_w, f.full_h, self.keep.0, self.keep.1, self.keep.2, self.keep.3] {
            put_u64(w, v as u64)?;
        }
        put_f32_slice(w, &[f.scale, self.mm_per_unit])?;
        match self.linen {
            None => put_u64(w, 0)?,
            Some(l) => {
                put_u64(w, 1)?;
                put_f32_slice(w, &[l.warp_per_cm, l.weft_per_cm, l.crown_um, l.slubs])?;
                put_u64(w, l.seed)?;
            }
        }
        put_u64(w, self.surf_gen)?;
        let wt = &self.wet;
        put_u64(w, wt.current as u64)?;
        match wt.dirty {
            None => put_u64(w, 0)?,
            Some((a, b, c, d)) => { put_u64(w, 1)?; for v in [a, b, c, d] { put_u64(w, v as u64)?; } }
        }
        put_all(w, self.px.iter().flat_map(|p| *p))?;
        put_f32_slice(w, &self.height)?;
        put_f32_slice(w, &self.film)?;
        put_f32_slice(w, &wt.vol)?;
        let width = if self.engine >= crate::PIGMENT_MIXER { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        for l in &wt.lat { put_f32_slice(w, &l.color[..width])?; }
        let hide_n = if version >= 11 { 5 } else { 3 };
        for h in &wt.hide { put_f32_slice(w, &h[..hide_n])?; }
        put_all(w, wt.stroke.iter().map(|&v| f32::from_bits(v)))?;
        put_all(w, wt.touched.iter().map(|&v| f32::from_bits(v)))?;

        let ck = &wt.clock;
        put_u64(w, ck.now.to_bits())?;
        put_u64(w, ck.mark as u64)?;
        match ck.tacky {
            None => put_u64(w, 0)?,
            Some((a, b, c, d)) => { put_u64(w, 1)?; for v in [a, b, c, d] { put_u64(w, v as u64)?; } }
        }
        put_u64(w, u64::from(!ck.px.is_empty()))?;
        for p in &ck.px { put_f32_slice(w, &[p.cure, p.lev, p.seen, p.sub, p.srate, p.th])?; }
        put_f32(w, self.ground_um)?;
        put_f32_slice(w, &wt.cover)?;
        match &self.drawing {
            None => put_u64(w, 0)?,
            Some(d) => { put_u64(w, d.layout())?; put_all(w, d.to_f32s())?; }
        }
        match self.hand_slice {
            None => put_u64(w, 0)?,
            Some(m) => { put_u64(w, 1)?; put_f32(w, m)?; }
        }
        for v in self.tally.to_words() { put_u64(w, v)?; }
        put_u64(w, self.encode_engine_word())?;
        if version >= 11 {
            put_f32_slice(w, &self.gloss)?;
            put_f32_slice(w, &self.absorb)?;
        }
        if self.engine >= 3 {
            let n = self.f.w * self.f.h;
            if wt.solv.len() == n { put_f32_slice(w, &wt.solv)?; }
            else { put_all(w, std::iter::repeat_n(0.0f32, n))?; }
        }
        if matches!(version, 14 | 16 | 17) {
            put_u64(w, DRAIN_MARK)?;
            put_u64(w, SECTION_V)?;
            put_u64(w, u64::from(self.soak.is_some()))?;
            for h in &wt.hide { put_f32_slice(w, &h[5..])?; }
        }
        if let Some(s) = &self.soak { write_soak(w, s)?; }
        if let Some(p) = &self.paper { write_paper(w, p, &self.micro)?; }
        if let Some(s) = &self.sheet { write_sheet(w, s)?; }
        if pigments {
            for pixel in &wt.lat { put_parts(w, &pixel.parts)?; }
        }
        if backing { put_u64(w, u64::from(layers))?; }
        if layers {
            for pixel in &wt.lat {
                put_u64(w, pixel.layers.len() as u64)?;
                for layer in &pixel.layers {
                    put_f32(w, layer.share)?;
                    put_f32_slice(w, &layer.lat.color)?;
                    put_f32_slice(w, &layer.hide)?;
                    put_parts(w, &layer.lat.parts)?;
                }
            }
        }
        if backing {
            for b in &self.backing {
                put_f32_slice(w, &b.reflectance)?;
                put_f32_slice(w, &b.residual)?;
                put_f32_slice(w, &b.color)?;
            }
        }
        if material {
            put_u64(w, SKIN_MARK)?;
            put_u64(w, SECTION_V)?;
            put_u64(w, u64::from(self.material))?;
            w.write_all(&self.skin.ticked.to_le_bytes())?;
            for i in 0..self.f.w * self.f.h {
                put_u64(w, self.skin.column(i).count() as u64)?;
                for p in self.skin.column(i) {
                    put_f32_slice(w, &[p.h, p.s, p.x, p.n, p.w, p.born, p.v0, p.stiff, p.binder, p.slope])?;
                }
            }
        }
        Ok(())
    }

    /// Read a canvas written by `write_state`; returns it and the header.
    pub fn read_state(r: &mut impl Read) -> io::Result<(Canvas, String)> {
        let (magic_version, header) = read_magic_header(r)?;
        let mut fmt = Format::read(r, magic_version)?;
        let version = fmt.base;

        let mut u = [0usize; 10];
        for v in &mut u { *v = get_usize(r, "checkpoint frame is invalid")?; }
        let [w, h, x0, y0, full_w, full_h, k0, k1, k2, k3] = u;
        let [scale, mm_per_unit] = get_f32_arr(r)?;
        let linen = match get_u64(r)? {
            0 => None,
            _ => {
                let [a, b, c, d] = get_f32_arr(r)?;
                Some(Linen { warp_per_cm: a, weft_per_cm: b, crown_um: c, slubs: d, seed: get_u64(r)? })
            }
        };
        let surf_gen = get_u64(r)?;
        let current = get_u64(r)? as u32;
        let dirty = match get_u64(r)? {
            0 => None,
            _ => {
                let mut d = [0usize; 4];
                for v in &mut d { *v = get_usize(r, "checkpoint dirty box is invalid")?; }
                Some((d[0], d[1], d[2], d[3]))
            }
        };
        let fits = |o: usize, n: usize, full: usize| o.checked_add(n).is_some_and(|e| e <= full);
        let n = w.checked_mul(h).filter(|&n| n > 0 && n <= 1 << 30 && fits(x0, w, full_w) && fits(y0, h, full_h))
            .ok_or_else(|| bad("checkpoint frame is invalid"))?;
        if !(k0 < k2 && k2 <= w && k1 < k3 && k3 <= h) { return Err(bad("checkpoint crop bounds are invalid")); }
        if dirty.is_some_and(|(a, b, c, d)| !(a <= c && c <= w && b <= d && d <= h)) { return Err(bad("checkpoint dirty box is invalid")); }
        if !(scale.is_finite() && scale > 0.0 && mm_per_unit.is_finite() && mm_per_unit > 0.0) { return Err(bad("checkpoint scale is invalid")); }
        if linen.is_some_and(|l| ![l.warp_per_cm, l.weft_per_cm, l.crown_um, l.slubs].iter().all(|v| v.is_finite())) {
            return Err(bad("checkpoint linen is invalid"));
        }

        let mut c = Canvas::new_window(1, 1.0, [0.0; 3], None);
        c.f = Frame { w, h, scale, x0, y0, full_w, full_h };
        c.keep = (k0, k1, k2, k3);
        c.mm_per_unit = mm_per_unit;
        c.linen = linen;
        c.surf_gen = surf_gen;
        c.base = None;
        c.px = get_all(r, n * 3)?.as_chunks::<3>().0.to_vec();
        c.height = get_all(r, n)?;
        c.film = get_all(r, n)?;

        let mut wet = crate::wet::Wet::new(0);
        wet.floor = vec![0.0; n];
        wet.vol = get_all(r, n)?;
        let width = if !fmt.own_mixer { HISTORICAL_LAT } else if fmt.identity == crate::mixer::identity() { crate::mixer::LEGACY_LATENT_SIZE } else { LAT };
        if fmt.own_mixer {
            let mut lat = Vec::with_capacity(n);
            let (mut color, mut k) = ([0.0; LAT], 0);
            get_into(r, n * width, |x| {
                color[k] = x;
                k += 1;
                if k == width {
                    lat.push(crate::wet::Latent::from_color(color));
                    (color, k) = ([0.0; LAT], 0);
                }
            })?;
            wet.lat = lat;
        } else {
            get_into(r, n * width, |_| {})?;
            wet.lat = vec![crate::wet::Latent::default(); n];
        }
        let (p, f, q) = (crate::wet::PACKED_OIL, crate::wet::DRAINED_FLOOR, crate::wet::OIL_VOLUME);
        wet.hide = if version >= 11 {
            get_all(r, n * 5)?.as_chunks::<5>().0.iter().map(|h| [h[0], h[1], h[2], h[3], h[4], p, f, 0.0, q, 0.0]).collect()
        } else {
            get_all(r, n * 3)?.as_chunks::<3>().0.iter().map(|h| [h[0], h[1], h[2], 0.0, 1.0, p, f, 0.0, q, 0.0]).collect()
        };
        wet.stroke = get_all(r, n)?.into_iter().map(f32::to_bits).collect();
        wet.touched = get_all(r, n)?.into_iter().map(f32::to_bits).collect();
        wet.current = current;
        wet.dirty = dirty;

        let now = f64::from_bits(get_u64(r)?);
        let mark = get_u64(r)? as u32;
        let tacky = match get_u64(r)? {
            0 => None,
            _ => {
                let mut d = [0usize; 4];
                for v in &mut d { *v = get_usize(r, "checkpoint tacky box is invalid")?; }
                if !(d[0] <= d[2] && d[2] <= w && d[1] <= d[3] && d[3] <= h) { return Err(bad("checkpoint tacky box is invalid")); }
                Some((d[0], d[1], d[2], d[3]))
            }
        };
        if !now.is_finite() { return Err(bad("checkpoint clock is invalid")); }
        let px = match get_u64(r)? {
            0 => Vec::new(),
            _ => get_all(r, n * 6)?.as_chunks::<6>().0.iter().map(|q| crate::drying::Px { cure: q[0], lev: q[1], seen: q[2], sub: q[3], srate: q[4], th: q[5] }).collect(),
        };
        wet.clock = crate::drying::Clock { now, px, mark, tacky };
        let ground_um = get_f32(r)?;
        c.ground_um = if ground_um.is_finite() { ground_um.max(0.0) } else { 0.0 };
        wet.cover = get_all(r, n)?;
        c.wet = wet;

        c.drawing = match get_u64(r)? {
            0 => None,
            v @ (1 | 2 | 3 | 4) => {
                let whole = full_w.checked_mul(full_h).filter(|&m| m <= 1 << 31).ok_or_else(|| bad("checkpoint frame is invalid"))?;
                let d = crate::graphite::Drawing::from_f32s(n, whole, v, |k| get_all(r, k))?;
                Some(Box::new(d.ok_or_else(|| bad("checkpoint drawing is invalid"))?))
            }
            _ => return Err(bad("checkpoint drawing flag is invalid")),
        };
        c.hand_slice = match get_u64(r)? {
            0 => None,
            1 => Some(get_f32(r)?).filter(|m| m.is_finite() && *m > 0.0),
            _ => return Err(bad("checkpoint hand time flag is invalid")),
        };
        let mut words = [0u64; 9];
        for v in &mut words { *v = get_u64(r)?; }
        c.tally = crate::tally::Tally::from_words(words).ok_or_else(|| bad("checkpoint hand-time ledger is invalid"))?;
        if version == 7 { c.engine = 1; } else { c.decode_engine_word(get_u64(r)?)?; }
        if c.drawing.as_ref().is_some_and(|d| (d.layout() == 4) != c.drawing_optics) {
            return Err(bad("checkpoint drawing optics do not match its layout"));
        }
        if fmt.own_mixer && fmt.identity != expected_identity(&c) {
            return Err(bad("checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build"));
        }
        if version >= 11 {
            if c.engine < 4 { return Err(bad("checkpoint material format holds a canvas of an engine before 4")); }
            c.gloss = get_all(r, n)?;
            c.absorb = get_all(r, n)?;
            if !c.gloss.iter().chain(&c.absorb).all(|v| v.is_finite() && *v >= 0.0) {
                return Err(bad("checkpoint gloss or absorbency is invalid"));
            }
        } else {
            if c.engine >= 4 {
                return Err(bad("an engine-4 canvas in an older format: this easel saves engine 4 and later as PAINTC11, PAINTC12 or PAINTC14"));
            }
            c.gloss = vec![crate::canvas::OIL_GROUND_GLOSS; n];
            c.absorb = vec![0.0; n];
        }
        c.absorb_any = c.absorb.iter().any(|&a| a > 0.0);
        match (version >= 9, c.engine >= 3) {
            (false, true) => return Err(bad(OLD_ENGINE3)),
            (true, false) => return Err(bad(&format!("checkpoint version {version} holds an engine-1 or engine-2 canvas"))),
            (true, true) => {
                let s = get_all(r, n)?;
                if !s.iter().all(|v| v.is_finite() && *v >= 0.0) { return Err(bad("checkpoint solvent is invalid")); }
                c.wet.ensure_solvent();
                c.wet.solv = s;
            }
            (false, false) => {}
        }

        let raw = match version {
            10 | 12 => true,
            14 | 16 | 17 => {
                if get_u64(r)? != DRAIN_MARK { return Err(bad("checkpoint drain mark is wrong")); }
                check_section_version(r, "drain")?;
                let raw = match get_u64(r)? {
                    0 => false,
                    1 => true,
                    _ => return Err(bad("checkpoint drain section's soak flag is invalid")),
                };
                let pack = get_all(r, n * 5)?;
                if !pack.iter().all(|v| v.is_finite()) { return Err(bad("checkpoint paint packing is invalid")); }
                for (h, k) in c.wet.hide.iter_mut().zip(pack.as_chunks::<5>().0) { h[5..].copy_from_slice(k); }
                c.drain = true;
                raw
            }
            _ => false,
        };
        if raw {
            if !c.f.is_whole() { return Err(bad("checkpoint soak is on a crop render")); }
            if get_u64(r)? != SOAK_MARK { return Err(bad("checkpoint soak mark is wrong")); }
            c.soak = Some(Box::new(read_soak_body(r, n)?));
        }
        if matches!(version, 13 | 16) {
            if get_u64(r)? != PAPER_MARK { return Err(bad("checkpoint paper mark is wrong")); }
            let (p, micro) = read_paper_body(r, n)?;
            (c.paper, c.micro) = (Some(p), micro);
        }
        if matches!(version, 15 | 17) {
            let mut mark = get_u64(r)?;
            if mark == SOAK_MARK {
                if !c.f.is_whole() { return Err(bad("checkpoint soak is on a crop render")); }
                c.soak = Some(Box::new(read_soak_body(r, n)?));
                mark = get_u64(r)?;
            } else if mark == PAPER_MARK {
                let (p, micro) = read_paper_body(r, n)?;
                (c.paper, c.micro) = (Some(p), micro);
                mark = get_u64(r)?;
            }
            if mark != SHEET_MARK { return Err(bad("checkpoint sheet mark is wrong")); }
            c.sheet = Some(read_sheet_body(r, n)?);
        }
        if fmt.pigments {
            for pixel in &mut c.wet.lat {
                let count = get_usize(r, "checkpoint pigment count is invalid")?;
                pixel.parts = get_parts(r, count, "checkpoint pigment")?;
            }
        }
        if fmt.spectral_backing {
            fmt.layers = match get_u64(r)? {
                0 => false,
                1 => true,
                _ => return Err(bad("checkpoint spectral backing layer flag is invalid")),
            };
        }
        if fmt.layers {
            if c.engine < crate::PIGMENT_MIXER || !fmt.pigments { return Err(bad("checkpoint layers need engine 9 pigment storage")); }
            for pixel in &mut c.wet.lat {
                let count = get_u64(r)?;
                if count > 1 << 20 { return Err(bad("checkpoint layer count is invalid")); }
                for _ in 0..count {
                    let share = get_f32(r)?;
                    let color = get_f32_arr::<LAT>(r)?;
                    let hide = get_f32_arr::<10>(r)?;
                    if !share.is_finite() || share <= 0.0 || !color.iter().chain(&hide).all(|x| x.is_finite()) {
                        return Err(bad("checkpoint layer is invalid"));
                    }
                    let mut lat = crate::wet::Latent::from_color(color);
                    let parts = get_u64(r)?;
                    if parts > 1 << 20 { return Err(bad("checkpoint layer pigment count is invalid")); }
                    lat.parts = get_parts(r, parts as usize, "checkpoint layer pigment")?;
                    pixel.layers.push(crate::wet::Layer { share, lat, hide });
                }
                let sum: f32 = pixel.layers.iter().map(|l| l.share).sum();
                if count > 0 && (sum - 1.0).abs() > 1e-4 { return Err(bad("checkpoint layer shares are invalid")); }
            }
        }
        if fmt.spectral_backing {
            if !c.spectral_films() { return Err(bad("checkpoint spectral backing requires spectral film optics")); }
            c.backing.reserve_exact(n);
            for _ in 0..n {
                let raw = get_f32_arr::<{ crate::spectral::N + 6 }>(r)?;
                if !raw.iter().all(|x| x.is_finite()) { return Err(bad("checkpoint spectral backing is invalid")); }
                let mut b = crate::mixer::Backing::default();
                b.reflectance.copy_from_slice(&raw[..crate::spectral::N]);
                b.residual.copy_from_slice(&raw[crate::spectral::N..crate::spectral::N + 3]);
                b.color.copy_from_slice(&raw[crate::spectral::N + 3..]);
                c.backing.push(b);
            }
        }
        if fmt.material {
            if get_u64(r)? != SKIN_MARK || get_u64(r)? != SECTION_V { return Err(bad("checkpoint skin section is invalid")); }
            let rev = u32::try_from(get_u64(r)?).map_err(|_| bad("checkpoint material revision is invalid"))?;
            if rev < 1 || rev > crate::skin::MATERIAL || c.engine < crate::PIGMENT_MIXER {
                return Err(bad("checkpoint material revision is not one this build paints with"));
            }
            c.material = rev;
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            let ticked = f64::from_le_bytes(b);
            if !ticked.is_finite() { return Err(bad("checkpoint skin clock is invalid")); }
            let mut columns = Vec::with_capacity(n);
            for _ in 0..n {
                let count = get_usize(r, "checkpoint skin count is invalid")?;
                if count > 1 << 16 { return Err(bad("checkpoint skin count is invalid")); }
                let mut col = Vec::with_capacity(count);
                for _ in 0..count {
                    let [h, s, x, n, w, born, v0, stiff, binder, slope] = get_f32_arr(r)?;
                    if ![h, s, x, n, w, born, v0, stiff, binder, slope].iter().all(|v| v.is_finite()) {
                        return Err(bad("checkpoint skin film is invalid"));
                    }
                    col.push(crate::skin::Packet { h, s, x, n, w, born, v0, stiff, binder, slope, below: u32::MAX });
                }
                columns.push(col);
            }
            c.skin = crate::skin::Film::from_columns(columns, ticked);
        }
        // Single unified trailing-data check for all formats that enforce exact EOF.
        let check_eof = version == 7 || matches!(version, 10 | 12 | 13 | 14 | 15 | 16 | 17)
            || fmt.pigments || fmt.layers || fmt.spectral_backing || fmt.material;
        if check_eof && r.read(&mut [0u8; 1])? != 0 {
            return Err(bad(if version == 7 { "version-7 checkpoint has trailing data" } else { "checkpoint has trailing data" }));
        }
        if !fmt.own_mixer {
            if c.wet.vol.iter().any(|&v| v > 0.0) {
                return Err(bad("checkpoint contains wet paint in an obsolete pigment representation; reopen it with the original engine build and export the painting, or replay its log with this build"));
            }
            c.wet.lat.fill(crate::wet::Latent::default());
        }
        Ok((c, header))
    }

    pub fn pack(&self, w: &mut impl Write) -> io::Result<Aside> {
        self.write_state(w, "")?;
        let wet = &self.wet;
        Ok(Aside {
            absorb_any: self.absorb_any,
            ground_um: self.ground_um,
            hand_slice: self.hand_slice,
            film_pass: self.film_pass,
            receptive: self.receptive.clone(),
            floor: wet.floor.clone(),
            solv: wet.solv.clone(),
            laid: wet.laid.clone(),
            laid_id: wet.laid_id.clone(),
            hide: (!self.drain).then(|| wet.hide.clone()),
            drawing: self.drawing.clone(),
            soak: self.soak.clone(),
            paper: self.paper,
            micro: self.micro.clone(),
            sheet: self.sheet.clone(),
        })
    }

    pub fn unpack(r: &mut impl Read, aside: Aside) -> io::Result<Canvas> {
        let (mut c, _) = Canvas::read_state(r)?;
        c.absorb_any = aside.absorb_any;
        c.ground_um = aside.ground_um;
        c.hand_slice = aside.hand_slice;
        c.film_pass = aside.film_pass;
        c.receptive = aside.receptive;
        c.wet.floor = aside.floor;
        c.wet.solv = aside.solv;
        c.wet.laid = aside.laid;
        c.wet.laid_id = aside.laid_id;
        if let Some(hide) = aside.hide { c.wet.hide = hide; }
        c.drawing = aside.drawing;
        c.soak = aside.soak;
        c.paper = aside.paper;
        c.micro = aside.micro;
        c.sheet = aside.sheet;
        Ok(c)
    }
}

pub struct Aside {
    absorb_any: bool,
    ground_um: f32,
    hand_slice: Option<f32>,
    film_pass: Option<(f32, u32)>,
    receptive: Option<Vec<f32>>,
    floor: Vec<f32>,
    solv: Vec<f32>,
    laid: Vec<f32>,
    laid_id: Vec<u32>,
    hide: Option<Vec<crate::wet::Prop>>,
    drawing: Option<Box<crate::graphite::Drawing>>,
    soak: Option<Box<crate::soak::Soak>>,
    paper: Option<crate::paper::Paper>,
    micro: Vec<f32>,
    sheet: Option<crate::sheet::Sheet>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn set(b: &mut [u8], pos: usize, v: u64) {
        b[pos..pos + 8].copy_from_slice(&v.to_le_bytes());
    }
    fn dump(c: &Canvas) -> Vec<u8> {
        let mut b = Vec::new();
        c.write_state(&mut b, "").unwrap();
        b
    }
    fn load(b: Vec<u8>) -> io::Result<Canvas> {
        Canvas::read_state(&mut Cursor::new(b)).map(|(c, _)| c)
    }
    fn base_format(b: &[u8]) -> u64 {
        assert_eq!(&b[..8], MAGIC19);
        let h = u64::from_le_bytes(b[8..16].try_into().unwrap()) as usize;
        assert_eq!(u64::from_le_bytes(b[16 + h..24 + h].try_into().unwrap()), crate::mixer::identity());
        u64::from_le_bytes(b[24 + h..32 + h].try_into().unwrap())
    }

    #[test]
    fn mixer_identity_and_legacy_lane_width() {
        let c = Canvas::new_window(2, 1.0, [0.1; 3], None);
        let mut bytes = dump(&c);
        assert!(load(bytes.clone()).is_ok());
        for identity in [1, crate::mixer::identity() ^ 1] {
            set(&mut bytes, 16, identity);
            assert!(load(bytes.clone()).err().unwrap().to_string().contains("obsolete pigment representation"));
        }
        for engine in (1..=8).filter(|&e| crate::supported_engine(e)) {
            let mut canvas = Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(engine);
            let color = crate::mixer::encode(&[0.2, 0.4, 0.6]);
            canvas.wet.vol[0] = 1.0;
            canvas.wet.lat[0] = crate::wet::Latent::from_color(color);
            let b = dump(&canvas);
            canvas.wet.lat[0].color[crate::mixer::LEGACY_LATENT_SIZE..].fill(1.0);
            assert_eq!(dump(&canvas), b);
            let restored = load(b.clone()).unwrap();
            assert_eq!(restored.wet.lat[0].color, color);
            assert_eq!(dump(&restored), b);
            let lat = restored.state_fields().into_iter().find(|f| f.name == "wet.lat").unwrap();
            assert_eq!(lat.shape, [2, 2, crate::mixer::LEGACY_LATENT_SIZE]);
        }
    }

    #[test]
    fn drain_paper_and_sheet_sections_roundtrip_and_validate() {
        let mut c = Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(5).with_drain(true);
        c.absorb.fill(0.3);
        c.wet.vol[0] = 1.5;
        c.wet.hide[0] = [0.7, 0.6, 1.2, 0.4, 0.5, 0.45, 0.3, 0.25, 0.6, 0.2];
        let on = dump(&c);
        let off = dump(&c.clone().with_drain(false));
        assert_eq!((base_format(&off), base_format(&on)), (11, 14));
        assert_eq!(on.len(), off.len() + 24 + 4 * 5 * 4);
        assert_eq!(dump(&load(on.clone()).unwrap()), on);
        for (pos, v) in [(off.len(), 0u64), (off.len() + 8, 2), (off.len() + 16, 2)] {
            let mut b = on.clone();
            set(&mut b, pos, v);
            assert!(load(b).is_err());
        }
        assert!(Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(3).with_drain(true).write_state(&mut Vec::new(), "").is_err());

        for drain in [false, true] {
            for support in 0..3 {
                let mut c = Canvas::new_window(32, 1.0, [0.5; 3], None).with_size_mm(8.0).with_drain(drain);
                match support {
                    1 => c = c.with_paper(crate::paper::Paper::drawing(2)),
                    2 => c.raw_canvas(crate::soak::Fabric::cotton_duck(), 2),
                    _ => {}
                }
                c.wet.hide[0] = [0.7, 0.6, 1.2, 0.4, 0.5, 0.45, 0.3, 0.25, 0.6, 0.2];
                let m = crate::mask::Mask::from_fn(c.frame(), |x, _| if x < 500.0 { 1.0 } else { 0.0 });
                c.lay_sheet(&m, 100.0, 5.0, [0.8, 0.78, 0.7]).unwrap();
                c.sheet_catch(&[(0, 2.0)], [0.7, 0.2, 0.1]);
                let mut b = dump(&c);
                assert_eq!(base_format(&b), if drain { 17 } else { 15 });
                let r = load(b.clone()).unwrap();
                assert_eq!((r.drain, r.is_raw(), r.paper, &r.sheet), (drain, c.is_raw(), c.paper, &c.sheet));
                assert_eq!(dump(&r), b);
                assert!(load(b[..b.len() - 1].to_vec()).is_err());
                b.push(0);
                assert!(load(b).is_err());
            }
        }
    }

    #[test]
    fn paper_and_pastel_survive_checkpoints() {
        use crate::paper::{Laid, Paper};
        use crate::pastel::{Pose, Stick, StrokePoint};
        let p = Paper { laid: Some(Laid { per_cm: 9.0, chain_mm: 24.0, deficit: 0.2 }), ..Paper::drawing(2) };
        let mut c = Canvas::new_window(120, 1.5, [0.5; 3], None).with_engine(5).with_size_mm(120.0).with_paper(p).with_quarter_tiles(true).with_adaptive_sweep(true);
        let mut st = Stick::round([0.7, 0.2, 0.1], 0.8, 12.0);
        let pose = Pose { force: 2.0, alt: 1.0, az: 0.8, roll: 0.0 };
        let line = |y: f32| [StrokePoint { x: 100.0, y, pose, speed: 60.0 }, StrokePoint { x: 900.0, y, pose, speed: 60.0 }];
        c.stick_stroke(&mut st, &line(200.0));
        c.fix_pastel(None, 0.15);
        c.stick_stroke(&mut st, &line(260.0));
        let b = dump(&c);
        assert_eq!(base_format(&b), 13);
        let mut r = load(b.clone()).unwrap();
        assert!(r.quarter_tiles() && r.adaptive_sweep() && r.paper == c.paper && r.micro == c.micro);
        assert_eq!(dump(&r), b);
        let mut st2 = st.clone();
        c.stick_stroke(&mut st, &line(300.0));
        r.stick_stroke(&mut st2, &line(300.0));
        assert!(r.pixels() == c.pixels() && st == st2);
        c.drawing.as_mut().unwrap().cells[7].loose = -1.0;
        assert_eq!(load(dump(&c)).err().unwrap().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn dusted_pastel_survives_a_checkpoint() {
        use crate::pastel::{Pose, Stick, StrokePoint};
        let mut c = crate::tests::drawing_paper(160);
        let mut st = Stick::round([0.85, 0.55, 0.6], 0.8, 12.0);
        let pose = Pose { force: 2.5, alt: 1.0, az: 0.8, roll: 0.0 };
        c.stick_stroke(&mut st, &[StrokePoint { x: 100.0, y: 300.0, pose, speed: 60.0 }, StrokePoint { x: 900.0, y: 300.0, pose, speed: 60.0 }]);
        c.fix_pastel(None, 0.15);
        c.stick_stroke(&mut st, &[StrokePoint { x: 100.0, y: 320.0, pose, speed: 60.0 }, StrokePoint { x: 900.0, y: 320.0, pose, speed: 60.0 }]);
        c.dust_pastel(20.0, 10.0, &[(100.0, 310.0), (900.0, 310.0)], &mut 0.0, 5.0);
        assert!(c.drawing.as_ref().unwrap().cells.iter().any(|c| c.loose < 0.0));
        let b = dump(&c);
        assert_eq!(dump(&load(b.clone()).unwrap()), b);
    }
}
