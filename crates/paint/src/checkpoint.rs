//! Saving and restoring the complete state of a canvas, so a painting can
//! resume after a stage instead of repainting it (see `paintings::run`).
//!
//! The state is everything later painting depends on: the frame (and crop
//! window), the dry picture (color, surface relief, film), the support
//! (linen, physical size), the wet layer (volume, pigment mix, scattering,
//! stiffness and drying rate, dirty box), the stroke counter and the
//! per-pixel ids of the last stroke to lay or touch paint there (`wait`
//! reads them to tell which films were worked), the clock and the drying
//! state (see `drying`), and the pencil drawing if there is one. Not stored, because nothing later reads them: the
//! film floors of past strokes and the brushes' contact surface (derived
//! from the relief and rebuilt on demand). Restoring is exact: a resumed run
//! paints bit-for-bit what an uninterrupted one does.
//!
//! Format: little-endian binary, `MAGIC`, then a free-form UTF-8 header
//! (length-prefixed; the caller's key=value lines), then the canvas. If you
//! add state to `Canvas` or `Wet`, add it here and bump `MAGIC`.
//!
//! The reader also accepts version 7 (`PAINTCK7`), the engine-1 layout before
//! edition numbers: it ends after the hand-time ledger, without an engine word.
//! Engine-1 writes retain base layout 8 inside the current envelope.
//! New writes use version 19 (`PAINTC19`): after the header, three u64 words
//! identify the pigment mixer, the base layout below and whether tube
//! parts follow (0 or 1). This identity is independent of the engine number.
//! Older files containing wet paint are refused because their latent vectors
//! cannot be decoded by this mixer. Empty older files can still be read.
//! Versions 7–18 store seven latent floats per pixel, not the current width.
//! Retained wet layers use version 20. A retained spectral dry backing uses
//! version 21: a wet-layer presence flag, those layers if present, then
//! 38 reflectances, three residuals and three cached RGB values per pixel.
//! A canvas painted with engine 9's material revision 1 or later
//! (`Canvas::with_material`, `crate::skin`) is version 22 (`PAINTC22`): the
//! header, the version it would otherwise be (19, 20 or 21, one u64), that
//! version's bytes after its header, then the skin section, the file's last:
//! a `SKIN` mark and the section's own version (1, `SKIN_V`), the material
//! revision, the clock minute of the last tick (f64), and each buffer
//! pixel's baked films top down (a count, then ten f32 per film:
//! thickness, front depth, unexpanded skin, membrane force, bulk moved,
//! birth minute, front rate, stiffness, binder share, measured slope). A
//! reader that
//! doesn't know version 22 refuses the file instead of loading the
//! picture as the old material.
//!
//! The base format is version 8 (`MAGIC` is `PAINTCK8`) for engines 1 and 2 and
//! version 9 (`PAINTCK9`) for engine 3, or version 10 for a raw canvas
//! (below). Version 9 is version 8's bytes after the magic, then the
//! thinner's section: the solvent in the open film, one f32 (µm) per buffer
//! pixel, row major, as the file's last 4 × pixels bytes (`crate::thinner`;
//! that it comes last is part of version 9; version 10 adds its section
//! after it). An engine-3 canvas saved as version 8 (by the easel before the
//! thinner, af49348) is refused, naming that version: it has no solvent
//! section, and this easel doesn't convert old saves. Version 11
//! (`PAINTC11`) is engine 4's and later: version 9 with two more properties
//! (solvent and oil) to each pixel of wet paint and, after the engine version and before
//! the solvent (still last), the surface's gloss and the ground's remaining
//! absorbency, one f32 each per pixel. An older engine retains its base
//! layout inside the current envelope. Version 12 combines version 11 with the raw canvas's
//! soak section after the solvent. After the header the
//! writer stores, in order: the frame and crop window, the scale and mm per
//! unit, the linen (if any), the surface generation, the stroke counter and
//! dirty box, then per pixel the color, relief, film, wet volume, pigment
//! mix, hiding and the ids of the last stroke to lay and to touch paint;
//! the clock with its tacky box and each pixel's drying state; the ground
//! thickness (for craquelure fitted to the ground); each wet pixel's paint
//! coverage (pointed-tip marks); the drawing (`graphite::Drawing`), if any:
//! every cell of the deposit (coverage, flake reflectance, lift, fixed
//! floor, film when drawn; with a pastel stick's pastel, flag 3, the
//! reflectance in color, the pastel in the tooth, loose and bound, and the
//! non-pastel coverage and its fixed floor; flag 2 lacks those last two) and
//! the whole-canvas guide with its fixed floor;
//! and hand time (`tally`): the slice setting and the complete ledger, with
//! the part already on the clock, so a resumed hand-timed painting keeps
//! aging its passes and owes the time it owed; and the engine version it is
//! painted with (`crate::ENGINE`).
//!
//! A raw canvas (`crate::soak`, engine 3) is version 10 (`PAINTC10`):
//! version 9's bytes after the magic, then its soak section, which is the
//! file's last: a `SOAK` mark and the section's own version (1, `SOAK_V`),
//! the fabric (name, colour, pore volume, warp bias), the clock and seed the
//! cloth was set up with, and the weave per buffer pixel, row major. The
//! dry cloth's absorption isn't stored: it follows from the fabric's colour.
//! Every other canvas writes version 8 or 9 as before, so a reader that
//! doesn't know version 10 refuses a raw canvas instead of loading it
//! without its cloth. A section of any other version is refused too.
//!
//! A canvas with the drain switch on (`Canvas::with_drain`, engine 4's
//! materials and later) is version 14 (`PAINTC14`): version 11's bytes after
//! the magic, then, after the solvent, the drain section: a `DRAN` mark and
//! the section's own version (1, `DRAIN_V`), a word saying whether a soak
//! section follows (1: a raw canvas, whose soak section then ends the file
//! as in version 12; 0: the drain section is the file's last), and the rest
//! of each buffer pixel's wet paint (`crate::wet::Prop`'s last five: its
//! packed oil, drained floor, the share of the film packed on an absorbent
//! ground, its tube paint's oil by volume and its wax), five f32 each, row
//! major. The section is there exactly when the switch is on, and so says
//! it is: a canvas without it is written as before, and a reader that
//! doesn't know version 14 refuses a draining canvas instead of loading it
//! without its packing. (Version 13 is left to the paper's section.)
//! A canvas on a sheet of paper (`crate::paper`) is version 13
//! (`PAINTC13`): version 11's bytes after the magic, then the paper's
//! section, which is the file's last: a `PAPR` mark and the section's own
//! version (1, `PAPER_V`), the sheet's make (grammage, fiber length, width
//! and thickness, coarseness, porosity, flocs and their size, pressing,
//! calendering, absorbency and z modulus, one f32 each), its seed, its felt
//! and laid wires (each a 0/1 flag, then its numbers), and the pores' mean
//! depth per buffer pixel (`Canvas::micro`). The section is there exactly
//! when the canvas has paper, whatever its engine: a canvas without paper
//! is written as before, and a reader that doesn't know version 13 refuses
//! a sheet instead of loading it as linen. A sheet of paper is engine 4's
//! or later (its pores take oil as an absorbent ground does) and never a
//! raw canvas.
//!
//! A canvas with a sheet of paper laid on the picture (`crate::sheet`, a
//! mask) is version 15 (`PAINTC15`): the bytes of the version it would
//! otherwise be (11, 12 or 13: its soak or paper section, if any, told by
//! its mark), then the sheet's section, which is the file's last: a `SHET`
//! mark and the section's own version (1, `SHEET_V`), its caliper, pore
//! depth and tone (five f32), where it lies (one f32 per buffer pixel, 0 or
//! 1), and the pastel caught on it (coverage, then color, per pixel). It is
//! there exactly when a sheet lies on the picture: every other canvas is
//! written as before, and a reader that doesn't know version 15 refuses the
//! file instead of loading the picture without its mask. (The easel lifts
//! a sheet within the chunk that laid it, so its chunk checkpoints never
//! hold one.)

use crate::canvas::{Canvas, Frame};
use crate::surface::Linen;
use crate::wet::LAT;
use std::io::{self, Read, Write};
use sha2::{Digest, Sha256};

/// Hash only the bytes accepted by the file, including partial writes.
/// Avoid reading a multi-GiB cache entry back to compute its checksum.
pub struct CheckedFile<'a>(&'a mut std::fs::File, Sha256);

impl<'a> CheckedFile<'a> {
    pub fn new(file: &'a mut std::fs::File) -> Self { Self(file, Sha256::new()) }
    pub fn digest(self) -> [u8; 32] { self.1.finalize().into() }
}

impl Write for CheckedFile<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.0.write(buf)?;
        self.1.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.0.flush() }
}


const MAGIC: &[u8; 8] = b"PAINTCK8";
const MAGIC7: &[u8; 8] = b"PAINTCK7";
/// Engine 3, with the thinner's section (`crate::thinner`).
const MAGIC9: &[u8; 8] = b"PAINTCK9";
/// A raw canvas: version 9, then its soak section (`crate::soak`).
const MAGIC10: &[u8; 8] = b"PAINTC10";
/// Engine 4 material properties, gloss and absorbency.
const MAGIC11: &[u8; 8] = b"PAINTC11";
/// Engine 4 materials followed by the raw canvas's soak section.
const MAGIC12: &[u8; 8] = b"PAINTC12";
/// Version 11 with the drain section (`Canvas::with_drain`), and a raw
/// canvas's soak section after it if there is one.
const MAGIC14: &[u8; 8] = b"PAINTC14";
const MAGIC16: &[u8; 8] = b"PAINTC16";
const MAGIC17: &[u8; 8] = b"PAINTC17";
const MAGIC18: &[u8; 8] = b"PAINTC18";
const MAGIC19: &[u8; 8] = b"PAINTC19";
const MAGIC20: &[u8; 8] = b"PAINTC20";
const MAGIC21: &[u8; 8] = b"PAINTC21";
const MAGIC22: &[u8; 8] = b"PAINTC22";
const HISTORICAL_LAT: usize = 7;
/// Version 11 followed by the paper's section (`crate::paper`).
const MAGIC13: &[u8; 8] = b"PAINTC13";
/// Marks the paper's section ("PAPR"), and its version.
const PAPER_MARK: u64 = 0x52504150;
const PAPER_V: u64 = 1;
/// Version 11, 12 or 13 followed by the sheet's section (`crate::sheet`).
const MAGIC15: &[u8; 8] = b"PAINTC15";
/// Marks the sheet's section ("SHET"), and its version.
const SHEET_MARK: u64 = 0x54454853;
const SHEET_V: u64 = 1;
/// Marks the soak section ("SOAK"), and its version.
const SOAK_MARK: u64 = 0x4b414f53;
const SOAK_V: u64 = 1;
/// Marks the drain section ("DRAN"), and its version.
const DRAIN_MARK: u64 = 0x4e415244;
const DRAIN_V: u64 = 1;
/// Marks the skin section ("SKIN"), and its version.
const SKIN_MARK: u64 = 0x4e494b53;
const SKIN_V: u64 = 1;
/// Why an engine-3 PAINTCK8 file can't be read.
const OLD_ENGINE3: &str = "an engine-3 canvas saved before the thinner (format PAINTCK8, by the easel at af49348): this easel saves engine 3 as PAINTCK9 and doesn't convert old saves; open it with that version (git af49348) or replay its log";

fn put_u64(w: &mut impl Write, v: u64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}
fn put_f32(w: &mut impl Write, v: f32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}
fn get_u64(r: &mut impl Read) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}
fn get_f32(r: &mut impl Read) -> io::Result<f32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(f32::from_le_bytes(b))
}

/// The checkpoint writer batches writes across fields, including short
/// per-layer and per-pixel records. No buffer allocation per record.
fn put_all(w: &mut impl Write, v: impl Iterator<Item = f32>) -> io::Result<()> {
    for x in v {
        put_f32(w, x)?;
    }
    Ok(())
}

fn put_slice(w: &mut impl Write, values: &[f32]) -> io::Result<()> {
    #[cfg(target_endian = "little")]
    { w.write_all(bytemuck::cast_slice(values)) }
    #[cfg(target_endian = "big")]
    { put_all(w, values.iter().copied()) }
}

fn put_parts(w: &mut impl Write, parts: &[(usize, f32)]) -> io::Result<()> {
    put_u64(w, parts.len() as u64)?;
    for &(i, amount) in parts {
        put_u64(w, i as u64)?;
        put_f32(w, amount)?;
    }
    Ok(())
}

fn get_parts(r: &mut impl Read, layer: bool) -> io::Result<Vec<(usize, f32)>> {
    let label = if layer { "layer pigment" } else { "pigment" };
    let invalid = |field: &str| bad(&format!("checkpoint {label}{field} is invalid"));
    let count = usize::try_from(get_u64(r)?).map_err(|_| invalid(" count"))?;
    if layer && count > 1 << 20 { return Err(invalid(" count")); }
    // Reserve an ordinary recipe exactly. Never trust a file to set a large capacity.
    let mut parts = Vec::with_capacity(count.min(128));
    for _ in 0..count {
        let i = usize::try_from(get_u64(r)?).map_err(|_| invalid(""))?;
        let amount = get_f32(r)?;
        if !amount.is_finite() || amount < 0.0 || parts.iter().any(|&(id, _)| id == i) {
            return Err(invalid(" list"));
        }
        parts.push((i, amount));
    }
    Ok(parts)
}

/// Decode complete records into their final buffers. A temporary plane
/// of six floats per pixel would add 132 MiB for a square 2400px canvas.
fn records<const N: usize>(r: &mut impl Read, mut n: usize, mut accept: impl FnMut([f32; N])) -> io::Result<()> {
    const { assert!(N > 0 && N <= 16384); }
    let mut buf = [[0u8; 4]; 16384];
    while n > 0 {
        let count = n.min(buf.len() / N);
        let batch = &mut buf[..count * N];
        r.read_exact(batch.as_flattened_mut())?;
        for record in batch.as_chunks::<N>().0 {
            accept(record.map(f32::from_le_bytes));
        }
        n -= count;
    }
    Ok(())
}

fn collect_records<const N: usize, T>(r: &mut impl Read, n: usize, decode: impl Fn([f32; N]) -> T) -> io::Result<Vec<T>> {
    let mut out = Vec::with_capacity(n);
    records(r, n, |a| out.push(decode(a)))?;
    Ok(out)
}

fn get_all(r: &mut impl Read, n: usize) -> io::Result<Vec<f32>> {
    collect_records(r, n, |[x]| x)
}

fn get_array<const N: usize>(r: &mut impl Read) -> io::Result<[f32; N]> {
    let mut bytes = [[0; 4]; N];
    r.read_exact(bytes.as_flattened_mut())?;
    Ok(bytes.map(f32::from_le_bytes))
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn write_soak(w: &mut impl Write, s: &crate::soak::Soak) -> io::Result<()> {
    let name = s.fabric.name.as_bytes();
    // (a fabric the reader would refuse is an error here, not a save that
    // can't be opened)
    if !s.fabric.is_valid() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the raw canvas's fabric is invalid: {:?}", s.fabric)));
    }
    put_u64(w, SOAK_MARK)?;
    put_u64(w, SOAK_V)?;
    put_u64(w, name.len() as u64)?;
    w.write_all(name)?;
    let f = &s.fabric;
    for v in [f.color[0], f.color[1], f.color[2], f.cap_um, f.warp_bias] {
        put_f32(w, v)?;
    }
    put_u64(w, s.t0.to_bits())?;
    put_u64(w, s.seed)?;
    put_slice(w, &s.weave)
}

fn read_soak(r: &mut impl Read, n: usize) -> io::Result<crate::soak::Soak> {
    if get_u64(r)? != SOAK_MARK {
        return Err(bad("checkpoint soak mark is wrong"));
    }
    read_soak_body(r, n)
}

/// The soak section after its mark.
fn read_soak_body(r: &mut impl Read, n: usize) -> io::Result<crate::soak::Soak> {
    match get_u64(r)? {
        SOAK_V => {}
        v => return Err(bad(&format!("checkpoint soak section is version {v}; this easel reads version {SOAK_V} only"))),
    }
    let len = get_u64(r)?;
    if len > crate::soak::NAME_MAX as u64 {
        return Err(bad("checkpoint fabric name is invalid"));
    }
    let mut name = vec![0u8; len as usize];
    r.read_exact(&mut name)?;
    let name = String::from_utf8(name).map_err(|_| bad("checkpoint fabric name is not UTF-8"))?;
    let mut v = [0.0f32; 5];
    for x in v.iter_mut() {
        *x = get_f32(r)?;
    }
    let t0 = f64::from_bits(get_u64(r)?);
    let seed = get_u64(r)?;
    let weave = get_all(r, n)?;
    // (a corrupt file is an error here, not a panic or NaN pixels later)
    // a cloth of the caller's own keeps its name, spelt as it was; its
    // numbers come from the file, as a named one's do
    let fabric = crate::soak::Fabric { name: name.into(), color: [v[0], v[1], v[2]], cap_um: v[3], warp_bias: v[4] };
    let amp = crate::soak::WEAVE_AMP;
    if !(fabric.is_valid() && t0.is_finite() && weave.iter().all(|&q| (1.0 - amp..=1.0 + amp).contains(&q))) {
        return Err(bad("checkpoint soak is invalid"));
    }
    Ok(crate::soak::Soak::new(fabric, t0, seed, weave))
}

fn write_paper(w: &mut impl Write, p: &crate::paper::Paper, micro: &[f32]) -> io::Result<()> {
    put_u64(w, PAPER_MARK)?;
    put_u64(w, PAPER_V)?;
    for v in [p.grammage, p.fiber_mm, p.fiber_um, p.thick_um, p.coarseness, p.porosity, p.floc, p.floc_mm, p.press, p.calender, p.absorbent, p.z_mpa] {
        put_f32(w, v)?;
    }
    put_u64(w, p.seed)?;
    match p.felt {
        None => put_u64(w, 0)?,
        Some(f) => {
            put_u64(w, 1)?;
            put_f32(w, f.cell_mm)?;
            put_f32(w, f.depth_um)?;
        }
    }
    match p.laid {
        None => put_u64(w, 0)?,
        Some(l) => {
            put_u64(w, 1)?;
            put_f32(w, l.per_cm)?;
            put_f32(w, l.chain_mm)?;
            put_f32(w, l.deficit)?;
        }
    }
    put_slice(w, micro)
}

fn read_paper(r: &mut impl Read, n: usize) -> io::Result<(crate::paper::Paper, Vec<f32>)> {
    if get_u64(r)? != PAPER_MARK {
        return Err(bad("checkpoint paper mark is wrong"));
    }
    read_paper_body(r, n)
}

/// The paper's section after its mark.
fn read_paper_body(r: &mut impl Read, n: usize) -> io::Result<(crate::paper::Paper, Vec<f32>)> {
    use crate::paper::{Felt, Laid, Paper};
    match get_u64(r)? {
        PAPER_V => {}
        v => return Err(bad(&format!("checkpoint paper section is version {v}; this easel reads version {PAPER_V} only"))),
    }
    let mut v = [0.0f32; 12];
    for x in v.iter_mut() {
        *x = get_f32(r)?;
    }
    let seed = get_u64(r)?;
    let felt = match get_u64(r)? {
        0 => None,
        1 => Some(Felt { cell_mm: get_f32(r)?, depth_um: get_f32(r)? }),
        _ => return Err(bad("checkpoint paper felt flag is invalid")),
    };
    let laid = match get_u64(r)? {
        0 => None,
        1 => Some(Laid { per_cm: get_f32(r)?, chain_mm: get_f32(r)?, deficit: get_f32(r)? }),
        _ => return Err(bad("checkpoint paper laid flag is invalid")),
    };
    let micro = get_all(r, n)?;
    // (a corrupt file is an error here, not a panic or NaN pixels later)
    let felt_ok = felt.is_none_or(|f| f.cell_mm.is_finite() && f.depth_um.is_finite());
    let laid_ok = laid.is_none_or(|l| [l.per_cm, l.chain_mm, l.deficit].iter().all(|x| x.is_finite()));
    if !(v.iter().all(|x| x.is_finite()) && felt_ok && laid_ok && micro.iter().all(|x| x.is_finite() && *x >= 0.0)) {
        return Err(bad("checkpoint paper is invalid"));
    }
    let p = Paper {
        grammage: v[0], fiber_mm: v[1], fiber_um: v[2], thick_um: v[3], coarseness: v[4], porosity: v[5],
        floc: v[6], floc_mm: v[7], press: v[8], calender: v[9], absorbent: v[10], z_mpa: v[11], felt, laid, seed,
    };
    Ok((p, micro))
}

fn write_sheet(w: &mut impl Write, s: &crate::sheet::Sheet) -> io::Result<()> {
    put_u64(w, SHEET_MARK)?;
    put_u64(w, SHEET_V)?;
    for v in [s.caliper_um, s.micro_um, s.tone[0], s.tone[1], s.tone[2]] {
        put_f32(w, v)?;
    }
    put_all(w, s.over.iter().map(|&o| if o { 1.0 } else { 0.0 }))?;
    put_slice(w, &s.a)?;
    put_slice(w, s.r.as_flattened())
}

/// The sheet's section after its mark.
fn read_sheet_body(r: &mut impl Read, n: usize) -> io::Result<crate::sheet::Sheet> {
    match get_u64(r)? {
        SHEET_V => {}
        v => return Err(bad(&format!("checkpoint sheet section is version {v}; this easel reads version {SHEET_V} only"))),
    }
    let mut v = [0.0f32; 5];
    for x in v.iter_mut() {
        *x = get_f32(r)?;
    }
    let over = get_all(r, n)?;
    if !over.iter().all(|&o| o == 0.0 || o == 1.0) {
        return Err(bad("checkpoint sheet mask is invalid"));
    }
    let over: Vec<bool> = over.into_iter().map(|o| o > 0.5).collect();
    let a = get_all(r, n)?;
    let r = collect_records::<3, _>(r, n, std::convert::identity)?;
    if !v.iter().chain(&a).chain(r.as_flattened()).all(|x| x.is_finite()) {
        return Err(bad("checkpoint sheet is invalid"));
    }
    Ok(crate::sheet::Sheet { over, caliper_um: v[0], micro_um: v[1], tone: [v[2], v[3], v[4]], a, r })
}

/// Read just the header of a checkpoint (to validate it before loading).
pub fn read_header(r: &mut impl Read) -> io::Result<String> {
    read_magic_header(r).map(|(_, h)| h)
}

/// The format version (7–12 or 14) and the header. An engine-3 canvas in a
/// PAINTCK8 file whose header says so (`engine=3`, as an easel save's
/// does) is refused here, before anything else is read.
fn read_magic_header(r: &mut impl Read) -> io::Result<(u32, String)> {
    let mut m = [0u8; 8];
    r.read_exact(&mut m)?;
    let version = match &m {
        m if m == MAGIC7 => 7,
        m if m == MAGIC => 8,
        m if m == MAGIC9 => 9,
        m if m == MAGIC10 => 10,
        m if m == MAGIC11 => 11,
        m if m == MAGIC12 => 12,
        m if m == MAGIC14 => 14,
        m if m == MAGIC16 => 16,
        m if m == MAGIC17 => 17,
        m if m == MAGIC18 => 18,
        m if m == MAGIC19 => 19,
        m if m == MAGIC20 => 20,
        m if m == MAGIC21 => 21,
        m if m == MAGIC22 => 22,
        m if m == MAGIC13 => 13,
        m if m == MAGIC15 => 15,
        _ => return Err(bad("not a canvas checkpoint (or an older format)")),
    };
    let n = get_u64(r)? as usize;
    if n > 1 << 20 {
        return Err(bad("checkpoint header too long"));
    }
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

impl Canvas {
    /// Write the complete canvas state (dries nothing: wet paint stays wet)
    /// after `header`.
    pub fn write_state(&self, w: &mut impl Write, header: &str) -> io::Result<()> {
        let mut buffer = io::BufWriter::with_capacity(1 << 16, w);
        let w = &mut buffer;
        let (layers, pigments) = match &self.wet.lat {
            crate::wet::Pigments::Blank(_) => (false, false),
            crate::wet::Pigments::Pixels(p) => {
                let layers = p.iter().any(|l| !l.layers.is_empty());
                (layers, layers || p.iter().any(|l| !l.parts.is_empty()))
            }
        };
        let backing = self.spectral_films() && !self.backing.is_empty();
        // (a raw canvas is engine 3's: version 10 holds version 9's bytes)
        if self.soak.is_some() && self.engine < 3 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a raw canvas is engine 3's: this one is set to an older engine"));
        }
        // (the drain switch: version 14 holds version 11's bytes)
        if self.drain && self.engine < 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the drain switch drains engine 4's oil: this canvas is set to an older engine"));
        }
        // (a sheet of paper: version 13 holds version 11's bytes)
        if self.paper.is_some() && (self.engine < 4 || self.soak.is_some() || self.micro.len() != self.f.w * self.f.h) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a sheet of paper is engine 4's or later, on no raw cloth, with its pores laid (`with_paper`)"));
        }
        // (a sheet laid on the picture: version 15 holds version 11's bytes and on)
        if self.sheet.is_some() && self.engine < 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a sheet laid on the picture is engine 4's or later"));
        }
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
        let material = self.material >= 1;
        w.write_all(if material { MAGIC22 } else if backing { MAGIC21 } else if layers { MAGIC20 } else { MAGIC19 })?;
        put_u64(w, header.len() as u64)?;
        w.write_all(header.as_bytes())?;
        if material {
            put_u64(w, if backing { 21 } else if layers { 20 } else { 19 })?;
        }
        put_u64(w, if self.spectral_films() { crate::mixer::film_identity() } else if self.engine >= crate::PIGMENT_MIXER { crate::mixer::identity9() } else { crate::mixer::identity() })?;
        put_u64(w, version)?;
        put_u64(w, u64::from(pigments))?;
        let f = self.f;
        for v in [f.w, f.h, f.x0, f.y0, f.full_w, f.full_h, self.keep.0, self.keep.1, self.keep.2, self.keep.3] {
            put_u64(w, v as u64)?;
        }
        put_f32(w, f.scale)?;
        put_f32(w, self.mm_per_unit)?;
        match self.linen {
            None => put_u64(w, 0)?,
            Some(l) => {
                put_u64(w, 1)?;
                for v in [l.warp_per_cm, l.weft_per_cm, l.crown_um, l.slubs] {
                    put_f32(w, v)?;
                }
                put_u64(w, l.seed)?;
            }
        }
        put_u64(w, self.surf_gen)?;
        let wt = &self.wet;
        put_u64(w, wt.current as u64)?;
        match wt.dirty {
            None => put_u64(w, 0)?,
            Some((a, b, c, d)) => {
                put_u64(w, 1)?;
                for v in [a, b, c, d] {
                    put_u64(w, v as u64)?;
                }
            }
        }
        put_slice(w, self.px.as_flattened())?;
        put_slice(w, &self.height)?;
        put_slice(w, &self.film)?;
        put_slice(w, &wt.vol)?;
        let width = if self.engine >= crate::PIGMENT_MIXER { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        // Move whole pigment vectors into the stream, with no padding
        // or unused lanes from the extended mixer in older engines.
        match &wt.lat {
            crate::wet::Pigments::Blank(n) => {
                io::copy(&mut io::repeat(0).take((n * width * 4) as u64), w)?;
            }
            crate::wet::Pigments::Pixels(p) => {
                for pixel in p { put_slice(w, &pixel.color[..width])?; }
            }
        }
        if version >= 11 {
            // (engine 4's five properties: the pigment's packing, `Prop`'s
            // last five, is the drain section's, version 14; without it, it
            // reads back as paint naming no tubes)
            put_all(w, wt.hide.iter().flat_map(|h| [h[0], h[1], h[2], h[3], h[4]]))?;
        } else {
            // (three properties, as before engine 4: its paint is a tube's in oil)
            put_all(w, wt.hide.iter().flat_map(|h| [h[0], h[1], h[2]]))?;
        }
        put_slice(w, bytemuck::cast_slice(&wt.stroke))?;
        put_slice(w, bytemuck::cast_slice(&wt.touched))?;
        let ck = &wt.clock;
        put_u64(w, ck.now.to_bits())?;
        put_u64(w, ck.mark as u64)?;
        match ck.tacky {
            None => put_u64(w, 0)?,
            Some((a, b, c, d)) => {
                put_u64(w, 1)?;
                for v in [a, b, c, d] {
                    put_u64(w, v as u64)?;
                }
            }
        }
        put_u64(w, u64::from(!ck.px.is_empty()))?;
        if !ck.px.is_empty() {
            put_all(w, ck.px.iter().flat_map(|p| [p.cure, p.lev, p.seen, p.sub, p.srate, p.th]))?;
        }
        put_f32(w, self.ground_um)?;
        put_slice(w, &wt.cover)?;
        match &self.drawing {
            None => put_u64(w, 0)?,
            Some(d) => {
                // 1: graphite and chalk; 3: with pastel, its colored cells,
                // what lies in the tooth and non-pastel coverage (graphite.rs)
                put_u64(w, d.layout())?;
                put_all(w, d.to_f32s())?;
            }
        }
        // hand time (version 7)
        match self.hand_slice {
            None => put_u64(w, 0)?,
            Some(m) => {
                put_u64(w, 1)?;
                put_f32(w, m)?;
            }
        }
        for v in self.tally.to_words() {
            put_u64(w, v)?;
        }
        put_u64(w, self.engine_word())?;
        // engine 4's section (versions 11 and 12): gloss and absorbency per pixel
        if version >= 11 {
            put_slice(w, &self.gloss)?;
            put_slice(w, &self.absorb)?;
        }
        // the thinner's section (version 9), last: the solvent per pixel
        if self.engine >= 3 {
            let n = self.f.w * self.f.h;
            if self.wet.solv.len() == n {
                put_slice(w, &self.wet.solv)?;
            } else {
                put_all(w, std::iter::repeat_n(0.0f32, n))?;
            }
        }
        // the drain section (version 14): whether a soak section follows,
        // and the pigment's packing per pixel
        if matches!(version, 14 | 16 | 17) {
            put_u64(w, DRAIN_MARK)?;
            put_u64(w, DRAIN_V)?;
            put_u64(w, u64::from(self.soak.is_some()))?;
            put_all(w, wt.hide.iter().flat_map(|h| [h[5], h[6], h[7], h[8], h[9]]))?;
        }
        // a raw canvas's soak section (version 10), last
        if let Some(s) = &self.soak {
            write_soak(w, s)?;
        }
        // a sheet of paper's section (version 13), last
        if let Some(p) = &self.paper {
            write_paper(w, p, &self.micro)?;
        }
        // a sheet laid on the picture (version 15), last
        if let Some(s) = &self.sheet {
            write_sheet(w, s)?;
        }
        if pigments {
            for pixel in self.wet.lat.iter() {
                put_parts(w, &pixel.parts)?;
            }
        }
        if backing {
            put_u64(w, u64::from(layers))?;
        }
        if layers {
            for pixel in self.wet.lat.iter() {
                put_u64(w, pixel.layers.len() as u64)?;
                for layer in &pixel.layers {
                    put_f32(w, layer.share)?;
                    put_slice(w, &layer.lat.color)?;
                    put_slice(w, &layer.hide)?;
                    put_parts(w, &layer.lat.parts)?;
                }
            }
        }
        if backing {
            for pixel in self.backing_pixels() {
                put_slice(w, &pixel.reflectance)?;
                put_slice(w, &pixel.residual)?;
                put_slice(w, &pixel.color)?;
            }
        }
        if material {
            put_u64(w, SKIN_MARK)?;
            put_u64(w, SKIN_V)?;
            put_u64(w, u64::from(self.material))?;
            w.write_all(&self.skin.ticked.to_le_bytes())?;
            for i in 0..self.f.w * self.f.h {
                put_u64(w, self.skin.column(i).count() as u64)?;
                put_all(w, self.skin.column(i).flat_map(|p| [p.h, p.s, p.x, p.n, p.w, p.born, p.v0, p.stiff, p.binder, p.slope]))?;
            }
        }
        buffer.into_inner().map(|_| ()).map_err(|e| e.into_error())
    }

    /// Read a canvas written by `write_state`; returns it and the header.
    pub fn read_state(r: &mut impl Read) -> io::Result<(Canvas, String)> {
        let (version, header) = read_magic_header(r)?;
        let material = version == 22;
        let version = if material {
            match get_u64(r)? {
                v @ 19..=21 => v as u32,
                _ => return Err(bad("checkpoint material base format is invalid")),
            }
        } else {
            version
        };
        let mut layers = version == 20;
        let spectral_backing = version == 21;
        let own_mixer = version >= 19;
        let identity = if own_mixer { get_u64(r)? } else { 0 };
        if own_mixer && identity != crate::mixer::identity() && identity != crate::mixer::identity9() && identity != crate::mixer::film_identity() {
            return Err(bad("checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build"));
        }
        let mut pigments = version == 18;
        let version = if pigments || own_mixer {
            let version = get_u64(r)?;
            if !(8..=17).contains(&version) { return Err(bad("checkpoint base format is invalid")); }
            if own_mixer {
                pigments = match get_u64(r)? {
                    0 => false,
                    1 => true,
                    _ => return Err(bad("checkpoint pigment flag is invalid")),
                };
            }
            version as u32
        } else { version };
        let mut u = [0usize; 10];
        for v in u.iter_mut() {
            *v = usize::try_from(get_u64(r)?).map_err(|_| bad("checkpoint frame is invalid"))?;
        }
        let [w, h, x0, y0, full_w, full_h, k0, k1, k2, k3] = u;
        let scale = get_f32(r)?;
        let mm_per_unit = get_f32(r)?;
        let linen = match get_u64(r)? {
            0 => None,
            _ => {
                let (a, b, c, d) = (get_f32(r)?, get_f32(r)?, get_f32(r)?, get_f32(r)?);
                Some(Linen { warp_per_cm: a, weft_per_cm: b, crown_um: c, slubs: d, seed: get_u64(r)? })
            }
        };
        let surf_gen = get_u64(r)?;
        let current = get_u64(r)? as u32;
        let dirty = match get_u64(r)? {
            0 => None,
            _ => {
                let mut d = [0usize; 4];
                for v in d.iter_mut() {
                    *v = usize::try_from(get_u64(r)?).map_err(|_| bad("checkpoint dirty box is invalid"))?;
                }
                Some((d[0], d[1], d[2], d[3]))
            }
        };
        // geometry is checked before anything is allocated or indexed: a
        // corrupt file is an error here, not a panic later
        let fits = |o: usize, n: usize, full: usize| o.checked_add(n).is_some_and(|e| e <= full);
        let n = w.checked_mul(h).filter(|&n| n > 0 && n <= 1 << 30);
        let Some(n) = n.filter(|_| fits(x0, w, full_w) && fits(y0, h, full_h)) else {
            return Err(bad("checkpoint frame is invalid"));
        };
        if !(k0 < k2 && k2 <= w && k1 < k3 && k3 <= h) {
            return Err(bad("checkpoint crop bounds are invalid"));
        }
        if let Some((a, b, c, d)) = dirty
            && !(a <= c && c <= w && b <= d && d <= h)
        {
            return Err(bad("checkpoint dirty box is invalid"));
        }
        if !(scale.is_finite() && scale > 0.0 && mm_per_unit.is_finite() && mm_per_unit > 0.0) {
            return Err(bad("checkpoint scale is invalid"));
        }
        if let Some(l) = linen
            && ![l.warp_per_cm, l.weft_per_cm, l.crown_um, l.slubs].iter().all(|v| v.is_finite())
        {
            return Err(bad("checkpoint linen is invalid"));
        }
        let f = Frame { w, h, scale, x0, y0, full_w, full_h };
        // a 1-pixel canvas, then every field replaced
        let mut c = Canvas::new_window(1, 1.0, [0.0; 3], None);
        c.f = f;
        c.keep = (k0, k1, k2, k3);
        c.mm_per_unit = mm_per_unit;
        c.linen = linen;
        c.surf_gen = surf_gen;
        c.base = None;
        c.px = collect_records(r, n, std::convert::identity)?;
        c.height = get_all(r, n)?;
        c.film = get_all(r, n)?;
        // every per-pixel field is read below (the floor is not stored), so none is
        // allocated twice: a 2400 px canvas's latents alone are close to a gigabyte
        let mut wet = crate::wet::Wet::new(0);
        wet.floor = vec![0.0; n];
        wet.vol = get_all(r, n)?;
        use crate::wet::{Latent, Pigments};
        wet.lat = Pigments::Blank(n);
        if !own_mixer {
            records::<HISTORICAL_LAT>(r, n, |_| {})?;
        } else {
            // A blank checkpoint need not allocate a dense recipe array.
            // Negative zero is data too. Start storing at the first set bit.
            let (mut index, mut pixels) = (0, Vec::new());
            let mut accept = |color: [f32; LAT]| {
                if !pixels.is_empty() || color.iter().any(|x| x.to_bits() != 0) {
                    if pixels.is_empty() {
                        pixels.reserve_exact(n);
                        pixels.resize(index, Latent::default());
                    }
                    pixels.push(Latent::from_color(color));
                }
                index += 1;
            };
            if identity == crate::mixer::identity() {
                records::<{ crate::mixer::LEGACY_LATENT_SIZE }>(r, n, |old| {
                    let mut color = [0.0; LAT];
                    color[..old.len()].copy_from_slice(&old);
                    accept(color);
                })?;
            } else {
                records(r, n, accept)?;
            }
            if !pixels.is_empty() { wet.lat = Pigments::Pixels(pixels); }
        }
        // (the pigment's packing is the drain section's, version 14; else
        // paint naming no tubes')
        let (p, f, q) = (crate::wet::PACKED_OIL, crate::wet::DRAINED_FLOOR, crate::wet::OIL_VOLUME);
        wet.hide = if version >= 11 {
            collect_records(r, n, |[a, b, c, d, e]| [a, b, c, d, e, p, f, 0.0, q, 0.0])?
        } else {
            // (before engine 4: a tube paint's oil)
            collect_records(r, n, |[a, b, c]| [a, b, c, 0.0, 1.0, p, f, 0.0, q, 0.0])?
        };
        wet.stroke = collect_records(r, n, |[x]| x.to_bits())?;
        wet.touched = collect_records(r, n, |[x]| x.to_bits())?;
        wet.current = current;
        wet.dirty = dirty;
        let now = f64::from_bits(get_u64(r)?);
        let mark = get_u64(r)? as u32;
        let tacky = match get_u64(r)? {
            0 => None,
            _ => {
                let mut d = [0usize; 4];
                for v in d.iter_mut() {
                    *v = usize::try_from(get_u64(r)?).map_err(|_| bad("checkpoint tacky box is invalid"))?;
                }
                if !(d[0] <= d[2] && d[2] <= w && d[1] <= d[3] && d[3] <= h) {
                    return Err(bad("checkpoint tacky box is invalid"));
                }
                Some((d[0], d[1], d[2], d[3]))
            }
        };
        if !now.is_finite() {
            return Err(bad("checkpoint clock is invalid"));
        }
        let px = match get_u64(r)? {
            0 => Vec::new(),
            _ => collect_records(r, n, |[cure, lev, seen, sub, srate, th]| crate::drying::Px { cure, lev, seen, sub, srate, th })?,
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
        for v in words.iter_mut() {
            *v = get_u64(r)?;
        }
        c.tally = crate::tally::Tally::from_words(words).ok_or_else(|| bad("checkpoint hand-time ledger is invalid"))?;
        c.engine = if version == 7 {
            1
        } else {
            c.restore_engine(get_u64(r)?).ok_or_else(|| bad("checkpoint engine version is invalid"))?
        };
        if c.drawing.as_ref().is_some_and(|d| (d.layout() == 4) != c.drawing_optics) {
            return Err(bad("checkpoint drawing optics do not match its layout"));
        }
        if own_mixer && identity != if c.spectral_films() { crate::mixer::film_identity() } else if c.engine >= crate::PIGMENT_MIXER { crate::mixer::identity9() } else { crate::mixer::identity() } {
            return Err(bad("checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build"));
        }
        if version >= 11 {
            if c.engine < 4 {
                return Err(bad("checkpoint material format holds a canvas of an engine before 4"));
            }
            c.gloss = get_all(r, n)?;
            c.absorb = get_all(r, n)?;
            if !c.gloss.iter().chain(&c.absorb).all(|v| v.is_finite() && *v >= 0.0) {
                return Err(bad("checkpoint gloss or absorbency is invalid"));
            }
        } else {
            if c.engine >= 4 {
                return Err(bad("an engine-4 canvas in an older format: this easel saves engine 4 and later as PAINTC11, PAINTC12 or PAINTC14"));
            }
            // (an older engine's canvas: an oil ground's gloss, nothing absorbent)
            c.gloss = vec![crate::canvas::OIL_GROUND_GLOSS; n];
            c.absorb = vec![0.0; n];
        }
        c.absorb_any = c.absorb.iter().any(|&a| a > 0.0);
        match (version >= 9, c.engine >= 3) {
            (false, true) => return Err(bad(OLD_ENGINE3)),
            (true, false) => return Err(bad(&format!("checkpoint version {version} holds an engine-1 or engine-2 canvas"))),
            (true, true) => {
                let s = get_all(r, n)?;
                if !s.iter().all(|v| v.is_finite() && *v >= 0.0) {
                    return Err(bad("checkpoint solvent is invalid"));
                }
                // (an engine-3 canvas's buffers, as `surf` allocates them)
                c.wet.solv = s;
                c.wet.ensure_solvent();
            }
            (false, false) => {}
        }
        // the drain section (version 14): the switch, the pigment's packing
        // per pixel, and whether a soak section follows
        let raw = match version {
            10 | 12 => true,
            14 | 16 | 17 => {
                if get_u64(r)? != DRAIN_MARK {
                    return Err(bad("checkpoint drain mark is wrong"));
                }
                match get_u64(r)? {
                    DRAIN_V => {}
                    v => return Err(bad(&format!("checkpoint drain section is version {v}; this easel reads version {DRAIN_V} only"))),
                }
                let raw = match get_u64(r)? {
                    0 => false,
                    1 => true,
                    _ => return Err(bad("checkpoint drain section's soak flag is invalid")),
                };
                let mut paints = c.wet.hide.iter_mut();
                let mut valid = true;
                records::<5>(r, n, |k| {
                    valid &= k.iter().all(|v| v.is_finite());
                    paints.next().unwrap()[5..].copy_from_slice(&k);
                })?;
                if !valid { return Err(bad("checkpoint paint packing is invalid")); }
                c.drain = true;
                if !raw && version == 14 && !pigments && !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 {
                    return Err(bad("checkpoint has trailing data"));
                }
                raw
            }
            _ => false,
        };
        // raw formats go on with the soak section, which ends the file
        if raw {
            if !c.f.is_whole() {
                return Err(bad("checkpoint soak is on a crop render"));
            }
            c.soak = Some(Box::new(read_soak(r, n)?));
            if version != 17 && !pigments && !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 {
                return Err(bad("checkpoint has trailing data"));
            }
        }
        // a sheet of paper's section, which ends the file
        if matches!(version, 13 | 16) {
            let (p, micro) = read_paper(r, n)?;
            c.paper = Some(p);
            c.micro = micro;
            if !pigments && !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 {
                return Err(bad("checkpoint has trailing data"));
            }
        }
        // a sheet on the picture: the soak or paper section if any, each by
        // its mark, then the sheet's, which ends the file
        if matches!(version, 15 | 17) {
            let mut mark = get_u64(r)?;
            if mark == SOAK_MARK {
                if !c.f.is_whole() {
                    return Err(bad("checkpoint soak is on a crop render"));
                }
                c.soak = Some(Box::new(read_soak_body(r, n)?));
                mark = get_u64(r)?;
            } else if mark == PAPER_MARK {
                let (p, micro) = read_paper_body(r, n)?;
                c.paper = Some(p);
                c.micro = micro;
                mark = get_u64(r)?;
            }
            if mark != SHEET_MARK {
                return Err(bad("checkpoint sheet mark is wrong"));
            }
            c.sheet = Some(read_sheet_body(r, n)?);
            if !pigments && !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 {
                return Err(bad("checkpoint has trailing data"));
            }
        }
        if version == 7 && !pigments && !material && r.read(&mut [0u8; 1])? != 0 {
            return Err(bad("version-7 checkpoint has trailing data"));
        }
        if pigments {
            for pixel in c.wet.lat.pixels_mut() {
                pixel.parts = get_parts(r, false)?;
            }
            if !layers && !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 {
                return Err(bad("checkpoint has trailing data"));
            }
        }
        if spectral_backing {
            layers = match get_u64(r)? {
                0 => false,
                1 => true,
                _ => return Err(bad("checkpoint spectral backing layer flag is invalid")),
            };
        }
        if layers {
            if c.engine < crate::PIGMENT_MIXER || !pigments { return Err(bad("checkpoint layers need engine 9 pigment storage")); }
            for pixel in c.wet.lat.pixels_mut() {
                let count = get_u64(r)?;
                if count > 1 << 20 { return Err(bad("checkpoint layer count is invalid")); }
                if count == 0 { continue; }
                let mut films = Vec::with_capacity(count.min(16) as usize);
                for _ in 0..count {
                    let share = get_f32(r)?;
                    let color: [f32; LAT] = get_array(r)?;
                    let hide: crate::wet::Prop = get_array(r)?;
                    if !share.is_finite() || share <= 0.0 || !color.iter().chain(&hide).all(|x| x.is_finite()) { return Err(bad("checkpoint layer is invalid")); }
                    let mut lat = crate::wet::Latent::from_color(color);
                    lat.parts = get_parts(r, true)?;
                    films.push(crate::wet::Layer { share, lat, hide });
                }
                pixel.layers = films.into_boxed_slice();
                let sum: f32 = pixel.layers.iter().map(|l| l.share).sum();
                if (sum - 1.0).abs() > 1e-4 { return Err(bad("checkpoint layer shares are invalid")); }
            }
            if !spectral_backing && !material && r.read(&mut [0u8; 1])? != 0 { return Err(bad("checkpoint has trailing data")); }
        }
        if spectral_backing {
            if !c.spectral_films() {
                return Err(bad("checkpoint spectral backing requires spectral film optics"));
            }
            c.backing.resize(c.f.h, crate::mixer::BackingRow::new(c.f.w));
            for row in &mut c.backing {
                for x in 0..c.f.w {
                    let values = get_array::<{ crate::spectral::N + 6 }>(r)?;
                    let (spectrum, color) = values.split_at(crate::spectral::N + 3);
                    // Minus zero is distinct in a checkpoint.
                    if color == [-1.0; 3] && spectrum.iter().all(|v| v.to_bits() == 0) { continue; }
                    if !values.iter().all(|v| v.is_finite()) {
                        return Err(bad("checkpoint spectral backing is invalid"));
                    }
                    let b = row.at_mut(x);
                    b.reflectance.copy_from_slice(&spectrum[..crate::spectral::N]);
                    b.residual.copy_from_slice(&spectrum[crate::spectral::N..]);
                    b.color.copy_from_slice(color);
                }
            }
            if !material && r.read(&mut [0u8; 1])? != 0 { return Err(bad("checkpoint has trailing data")); }
        }
        if material {
            if get_u64(r)? != SKIN_MARK || get_u64(r)? != SKIN_V {
                return Err(bad("checkpoint skin section is invalid"));
            }
            let rev = u32::try_from(get_u64(r)?).map_err(|_| bad("checkpoint material revision is invalid"))?;
            if rev < 1 || rev > crate::skin::MATERIAL || c.engine < crate::PIGMENT_MIXER {
                return Err(bad("checkpoint material revision is not one this build paints with"));
            }
            c.material = rev;
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            let ticked = f64::from_le_bytes(b);
            if !ticked.is_finite() {
                return Err(bad("checkpoint skin clock is invalid"));
            }
            c.skin = crate::skin::Film::from_columns(n, ticked, |column| {
                let count = usize::try_from(get_u64(r)?).map_err(|_| bad("checkpoint skin count is invalid"))?;
                if count > 1 << 16 {
                    return Err(bad("checkpoint skin count is invalid"));
                }
                for _ in 0..count {
                    let v = get_array::<10>(r)?;
                    if !v.iter().all(|x| x.is_finite()) {
                        return Err(bad("checkpoint skin film is invalid"));
                    }
                    let [h, s, x, n, w, born, v0, stiff, binder, slope] = v;
                    column.push(crate::skin::Packet { h, s, x, n, w, born, v0, stiff, binder, slope, below: u32::MAX });
                }
                Ok(())
            })?;
            if r.read(&mut [0u8; 1])? != 0 { return Err(bad("checkpoint has trailing data")); }
        }
        if !own_mixer {
            if c.wet.vol.iter().any(|&v| v > 0.0) {
                return Err(bad("checkpoint contains wet paint in an obsolete pigment representation; reopen it with the original engine build and export the painting, or replay its log with this build"));
            }
            c.wet.lat = Pigments::Blank(n);
        }
        Ok((c, header))
    }

    /// Pack a temporary rollback image. This private stream is paired with
    /// its Aside in this process. Spill the transient arrays ahead of the
    /// normal checkpoint so they share its compression and lifetime.
    pub fn pack(&self, w: &mut impl Write) -> io::Result<Aside> {
        fn spill<T: bytemuck::Pod>(w: &mut impl Write, v: &[T]) -> io::Result<usize> {
            w.write_all(bytemuck::cast_slice(v))?;
            Ok(v.len())
        }
        let wet = &self.wet;
        let aside = Aside {
            floor: spill(w, &wet.floor)?,
            solv: spill(w, &wet.solv)?,
            laid: spill(w, &wet.laid)?,
            laid_id: spill(w, &wet.laid_id)?,
            hide: (!self.drain).then(|| spill(w, &wet.hide)).transpose()?,
            receptive: self.receptive.as_ref().map(|v| spill(w, v)).transpose()?,
            micro: spill(w, &self.micro)?,
            absorb_any: self.absorb_any,
            ground_um: self.ground_um,
            hand_slice: self.hand_slice,
            film_pass: self.film_pass,
            drawing: self.drawing.clone(),
            soak: self.soak.clone(),
            paper: self.paper,
            sheet: self.sheet.clone(),
        };
        self.write_state(w, "")?;
        Ok(aside)
    }

    /// The canvas `pack` wrote to `r` and kept `aside`, bit for bit. The
    /// brushes' contact level is not kept: it is rebuilt from the relief
    /// to the same bits (`engine7::contact_cache`).
    pub fn unpack(r: &mut impl Read, aside: Aside) -> io::Result<Canvas> {
        fn load<T: bytemuck::Pod>(r: &mut impl Read, n: usize) -> io::Result<Vec<T>> {
            let mut v = vec![T::zeroed(); n];
            r.read_exact(bytemuck::cast_slice_mut(&mut v))?;
            Ok(v)
        }
        let floor = load(r, aside.floor)?;
        let solv = load(r, aside.solv)?;
        let laid = load(r, aside.laid)?;
        let laid_id = load(r, aside.laid_id)?;
        let hide = aside.hide.map(|n| load(r, n)).transpose()?;
        let receptive = aside.receptive.map(|n| load(r, n)).transpose()?;
        let micro = load(r, aside.micro)?;
        let (mut c, _) = Canvas::read_state(r)?;
        c.absorb_any = aside.absorb_any;
        c.ground_um = aside.ground_um;
        c.hand_slice = aside.hand_slice;
        c.film_pass = aside.film_pass;
        c.receptive = receptive;
        c.wet.floor = floor;
        c.wet.solv = solv;
        c.wet.laid = laid;
        c.wet.laid_id = laid_id;
        if let Some(hide) = hide {
            c.wet.hide = hide;
        }
        c.drawing = aside.drawing;
        c.soak = aside.soak;
        c.paper = aside.paper;
        c.micro = micro;
        c.sheet = aside.sheet;
        Ok(c)
    }
}

/// The array lengths come from the live canvas, never from the file.
/// Keep the exact properties that checkpoint readers sanitize.
pub struct Aside {
    absorb_any: bool,
    ground_um: f32,
    hand_slice: Option<f32>,
    film_pass: Option<(f32, u32)>,
    receptive: Option<usize>,
    floor: usize,
    solv: usize,
    laid: usize,
    laid_id: usize,
    hide: Option<usize>,
    drawing: Option<Box<crate::graphite::Drawing>>,
    soak: Option<Box<crate::soak::Soak>>,
    paper: Option<crate::paper::Paper>,
    micro: usize,
    sheet: Option<crate::sheet::Sheet>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn set(b: &mut [u8], pos: usize, v: u64) {
        b[pos..pos + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn load(b: Vec<u8>) -> io::Result<Canvas> {
        Canvas::read_state(&mut Cursor::new(b)).map(|(c, _)| c)
    }

    fn base_format(b: &[u8]) -> u64 {
        assert_eq!(&b[..8], MAGIC19);
        let header = u64::from_le_bytes(b[8..16].try_into().unwrap()) as usize;
        assert_eq!(u64::from_le_bytes(b[16 + header..24 + header].try_into().unwrap()), crate::mixer::identity());
        u64::from_le_bytes(b[24 + header..32 + header].try_into().unwrap())
    }

    fn set_base_format(b: &mut [u8], version: u64) {
        base_format(b);
        let header = u64::from_le_bytes(b[8..16].try_into().unwrap()) as usize;
        set(b, 24 + header, version);
    }

    #[test]
    fn a_different_mixer_identity_is_refused_before_reading_latents() {
        let c = Canvas::new_window(2, 1.0, [0.1; 3], None);
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "").unwrap();
        assert!(load(bytes.clone()).is_ok());
        for identity in [1, crate::mixer::identity() ^ 1] {
            set(&mut bytes, 16, identity);
            let error = load(bytes.clone()).err().unwrap();
            assert!(error.to_string().contains("obsolete pigment representation"));
        }
    }

    #[test]
    fn checkpoint_switches_reject_unknown_bits_and_incompatible_engines() {
        for v in crate::SUPPORTED_ENGINES {
            let mut canvas = Canvas::new_window(1, 1.0, [0.0; 3], None).with_engine(v);
            for bit in 32..64 {
                let word = v as u64 | 1 << bit;
                let allowed = match bit {
                    33 | 34 => v == 5,
                    35..=39 => v >= 7,
                    40 => v >= 4,
                    41 | 42 => true,
                    _ => false,
                };
                assert_eq!(canvas.restore_engine(word), allowed.then_some(v), "engine {v}, bit {bit}");
                if allowed { assert_eq!(canvas.engine_word(), word); }
            }
        }
    }

    #[test]
    fn blank_pixels_need_no_recipes_until_first_write() {
        use crate::wet::Pigments;
        let mut c = Canvas::new_window(19, 1.0, [0.3; 3], None).with_engine(9);
        let mut blank = Vec::new();
        c.write_state(&mut blank, "").unwrap();
        assert!(matches!(load(blank.clone()).unwrap().wet.lat, Pigments::Blank(361)));
        c.wet.lat[360].color[LAT - 1] = -0.0;
        let mut marked = Vec::new();
        c.write_state(&mut marked, "").unwrap();
        assert_ne!(blank, marked);
        assert_eq!(load(marked).unwrap().wet.lat[360].color[LAT - 1].to_bits(), (-0.0f32).to_bits());
        c.wet.lat[360].color[LAT - 1] = 0.0;
        let mut clear = Vec::new();
        c.write_state(&mut clear, "").unwrap();
        assert!(clear == blank);
    }

    #[test]
    fn temporary_snapshot_preserves_transient_planes() {
        let mut c = Canvas::new_window(5, 1.0, [0.0; 3], None).with_engine(9);
        c.wet.ensure_solvent();
        c.wet.floor[4] = 0.3;
        c.wet.laid[7] = 1.0;
        c.wet.laid_id[7] = 8;
        c.wet.solv[9] = 0.1;
        c.wet.hide[1][9] = 0.25;
        c.receptive = Some(vec![0.6; 25]);
        c.micro = vec![-0.0; 25];
        let mut packed = vec![];
        let aside = c.pack(&mut packed).unwrap();
        let restored = Canvas::unpack(&mut packed.as_slice(), aside).unwrap();
        assert_eq!(restored.wet.floor, c.wet.floor);
        assert_eq!(restored.wet.laid, c.wet.laid);
        assert_eq!(restored.wet.laid_id, c.wet.laid_id);
        assert_eq!(restored.wet.solv, c.wet.solv);
        assert_eq!(restored.wet.hide, c.wet.hide);
        assert_eq!(restored.receptive, c.receptive);
        assert_eq!(restored.micro[2].to_bits(), (-0.0f32).to_bits());
    }

    #[test]
    fn sparse_backing_preserves_the_dense_checkpoint_including_negative_zero() {
        let mut c = Canvas::new_window(49, 1.0, [0.2; 3], None).with_engine(9).with_glaze_film(true);
        c.backing.resize(c.f.h, crate::mixer::BackingRow::new(c.f.w));
        c.backing[0].at_mut(0).reflectance[0] = -0.0;
        c.backing[1].at_mut(23).residual[2] = 0.25;
        c.backing[48].at_mut(48).color = [0.3; 3];
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "").unwrap();
        let (restored, _) = Canvas::read_state(&mut bytes.as_slice()).unwrap();
        assert_eq!(restored.backing[0].get(0).reflectance[0].to_bits(), (-0.0f32).to_bits());
        assert_eq!(restored.backing[1].get(23).residual[2], 0.25);
        assert_eq!(restored.backing[48].get(48).color, [0.3; 3]);
        let mut again = Vec::new();
        restored.write_state(&mut again, "").unwrap();
        assert!(bytes == again);
    }

    #[test]
    fn legacy_checkpoints_and_dumps_keep_twenty_one_lanes() {
        for engine in (1..=8).filter(|&engine| crate::supported_engine(engine)) {
            let mut canvas = Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(engine);
            let color = crate::mixer::encode(&[0.2, 0.4, 0.6]);
            canvas.wet.vol[0] = 1.0;
            canvas.wet.lat[0] = crate::wet::Latent::from_color(color);
            let mut bytes = Vec::new();
            canvas.write_state(&mut bytes, "").unwrap();
            canvas.wet.lat[0].color[crate::mixer::LEGACY_LATENT_SIZE..].fill(1.0);
            let mut with_extra = Vec::new();
            canvas.write_state(&mut with_extra, "").unwrap();
            assert_eq!(with_extra, bytes);
            let restored = load(bytes.clone()).unwrap();
            assert_eq!(restored.wet.lat[0].color, color);
            let mut again = Vec::new();
            restored.write_state(&mut again, "").unwrap();
            assert_eq!(again, bytes);
            let fields = restored.state_fields();
            let lat = fields.iter().find(|f| f.name == "wet.lat").unwrap();
            assert_eq!(lat.shape, [2, 2, crate::mixer::LEGACY_LATENT_SIZE]);
            assert_eq!(lat.values.le_bytes().len(), 4 * 4 * crate::mixer::LEGACY_LATENT_SIZE);
        }
    }

    #[test]
    fn old_engine_nine_identity_is_rejected_without_a_payload() {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(crate::mixer::identity().to_le_bytes());
        hash.update(b"extensive-pigment-and-residual/volume-strength/v1");
        hash.update(b"opacity-constrained-rgb-tube-proxies/v2");
        hash.update(b"physical-volume-ks/dark-calibration/v1");
        hash.update(include_bytes!("mixer/calibrated.bin"));
        hash.update(include_bytes!("mixer/calibrated-densities.bin"));
        let old: u64 = u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap());
        let mut film = Sha256::new();
        film.update(old.to_le_bytes());
        film.update(b"film25um/spectral-dry/transmitted-residual/v1");
        let old_film = u64::from_le_bytes(film.finalize()[..8].try_into().unwrap());
        for identity in [old, old_film] {
            let mut bytes = MAGIC19.to_vec();
            put_u64(&mut bytes, 0).unwrap();
            put_u64(&mut bytes, identity).unwrap();
            let error = load(bytes).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("obsolete pigment representation"));
        }
    }

    /// A canvas with the drain switch is written as version 14: version 11's
    /// bytes, then the drain section, so it keeps the switch and all ten
    /// properties of its wet paint, and is rewritten as it was read; the
    /// same canvas without the switch is version 11 as before. The section
    /// is refused with a wrong mark or version, a soak flag other than 0 or
    /// 1, a non-finite packing or data after it, and the switch is refused
    /// on a canvas before engine 4.
    #[test]
    fn the_drain_switch_has_its_own_format() {
        let canvas = |drain: bool| {
            let mut c = Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(5).with_drain(drain);
            c.absorb.iter_mut().for_each(|a| *a = 0.3);
            c.wet.vol[0] = 1.5;
            c.wet.hide[0] = [0.7, 0.6, 1.2, 0.4, 0.5, 0.45, 0.3, 0.25, 0.6, 0.2];
            let mut b = Vec::new();
            c.write_state(&mut b, "").unwrap();
            b
        };
        let (off, on) = (canvas(false), canvas(true));
        assert_eq!((base_format(&off), base_format(&on)), (11, 14));
        assert!(on[40..off.len()] == off[40..], "version 11's payload, then the drain section");
        let n = 4;
        assert_eq!(on.len(), off.len() + 24 + n * 5 * 4);
        let d = load(on.clone()).unwrap();
        assert!(d.drain && d.absorb_any && d.wet.hide[0] == [0.7, 0.6, 1.2, 0.4, 0.5, 0.45, 0.3, 0.25, 0.6, 0.2]);
        let mut again = Vec::new();
        d.write_state(&mut again, "").unwrap();
        assert!(again == on, "rewritten as it was read");
        assert!(!load(off.clone()).unwrap().drain);
        let at = off.len();
        for (pos, v) in [(at, 0u64), (at + 8, 2), (at + 16, 2)] {
            let mut b = on.clone();
            set(&mut b, pos, v);
            assert!(load(b).is_err(), "byte {pos} = {v}");
        }
        let mut b = on.clone();
        b[at + 24..at + 28].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(load(b).is_err(), "a NaN packing");
        let mut b = on.clone();
        b.push(0);
        assert!(load(b).is_err(), "trailing data");
        let c = Canvas::new_window(2, 1.0, [0.1; 3], None).with_engine(3).with_drain(true);
        assert!(c.write_state(&mut Vec::new(), "").is_err());
    }

    #[test]
    fn drained_paper_keeps_both_sections() {
        let mut c = Canvas::new_window(32, 1.0, [0.5; 3], None)
            .with_paper(crate::paper::Paper::drawing(2))
            .with_drain(true);
        c.wet.vol[0] = 1.5;
        c.wet.hide[0] = [0.7, 0.6, 1.2, 0.4, 0.5, 0.45, 0.3, 0.25, 0.6, 0.2];
        let mut bytes = Vec::new();
        c.write_state(&mut bytes, "").unwrap();
        assert_eq!(base_format(&bytes), 16);
        let d = load(bytes.clone()).unwrap();
        assert!(d.drain && d.paper == c.paper && d.micro == c.micro && d.wet.hide == c.wet.hide);
        let mut again = Vec::new();
        d.write_state(&mut again, "").unwrap();
        assert_eq!(again, bytes);
        bytes.push(0);
        assert!(load(bytes).is_err());
    }

    #[test]
    fn drained_masking_sheets_keep_each_support() {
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
                let mut bytes = Vec::new();
                c.write_state(&mut bytes, "").unwrap();
                assert_eq!(base_format(&bytes), if drain { 17 } else { 15 });
                let r = load(bytes.clone()).unwrap();
                assert_eq!(r.drain, drain);
                assert_eq!(r.is_raw(), c.is_raw());
                assert_eq!(r.paper, c.paper);
                assert_eq!(r.micro, c.micro);
                assert_eq!(r.sheet, c.sheet);
                assert_eq!(r.pixels(), c.pixels());
                if drain {
                    assert_eq!(r.wet.hide, c.wet.hide);
                }
                let mut again = Vec::new();
                r.write_state(&mut again, "").unwrap();
                assert_eq!(again, bytes);
                assert!(load(bytes[..bytes.len() - 1].to_vec()).is_err());
                bytes.push(0);
                assert!(load(bytes).is_err());
            }
        }
    }

    fn rejected(b: Vec<u8>, what: &str) {
        match load(b) {
            Ok(_) => panic!("{what}: accepted"),
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{what}: {e}"),
        }
    }

    /// A sheet of paper is written as version 13 and comes back bit for
    /// bit (the sheet's make, its pores, its surface, matte face and
    /// absorbency), and goes on taking a ground as it would have; without
    /// the sheet (linen put in its place) the canvas is version 11 again.
    /// The section is refused when it is cut short, followed by more, or
    /// carries a wrong mark or a NaN, and a sheet is no engine-3 canvas.
    #[test]
    fn a_sheet_of_paper_survives_a_checkpoint() {
        use crate::paper::{Laid, Paper};
        let p = Paper { laid: Some(Laid { per_cm: 9.0, chain_mm: 24.0, deficit: 0.2 }), ..Paper::drawing(2) };
        let mut c = Canvas::new_window(240, 1.5, [0.5; 3], None).with_size_mm(120.0).with_paper(p);
        let mut b = Vec::new();
        c.write_state(&mut b, "").unwrap();
        assert_eq!(base_format(&b), 13);
        let mut d = load(b.clone()).unwrap();
        assert!(d.paper == c.paper && d.micro == c.micro && d.height == c.height && d.absorb == c.absorb && d.gloss == c.gloss && d.absorb_any);
        let mut again = Vec::new();
        d.write_state(&mut again, "").unwrap();
        assert!(again == b, "rewritten as it was read");
        for k in [&mut c, &mut d] {
            k.prime([0.8, 0.78, 0.7], 0.6, 40.0, 0.3, 0.4, 5);
            k.ground_finish(0.5);
        }
        assert!(d.pixels() == c.pixels() && d.height == c.height && d.absorb == c.absorb);
        let mut linen = Vec::new();
        c.clone().with_linen(Linen::fine(1)).write_state(&mut linen, "").unwrap();
        assert_eq!(base_format(&linen), 11);
        let mut cut = b.clone();
        cut.pop();
        assert_eq!(load(cut).err().unwrap().kind(), io::ErrorKind::UnexpectedEof);
        let mut trailing = b.clone();
        trailing.push(0);
        rejected(trailing, "trailing byte");
        let n = c.f.w * c.f.h;
        // (the section: mark, version, 12 numbers, seed, felt, laid, then the pores)
        let section = b.len() - (8 + 8 + 12 * 4 + 8 + (8 + 2 * 4) + (8 + 3 * 4) + 4 * n);
        let mut mark = b.clone();
        set(&mut mark, section, 0);
        rejected(mark, "paper mark");
        let mut nan = b.clone();
        let last = nan.len() - 4;
        nan[last..].copy_from_slice(&f32::NAN.to_le_bytes());
        rejected(nan, "a NaN pore");
        let mut no_section = b[..section].to_vec();
        set_base_format(&mut no_section, 11);
        assert!(load(no_section.clone()).is_ok());
        set_base_format(&mut no_section, 13);
        assert_eq!(load(no_section).err().unwrap().kind(), io::ErrorKind::UnexpectedEof);
        let e = c.clone().with_engine(3).write_state(&mut Vec::new(), "").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    /// A sheet of paper with stick pastel in its tooth survives a
    /// checkpoint bit for bit (the paper, its micro-roughness, the loose and
    /// bound pastel), and goes on taking pastel as it would have; a drawing
    /// with stick pastel is flag 3, and a corrupt one is refused.
    #[test]
    fn paper_and_stick_pastel_survive_a_checkpoint() {
        use crate::pastel::{Pose, Stick, StrokePoint};
        let mut c = Canvas::new_window(240, 1.5, [0.5; 3], None).with_size_mm(120.0).with_paper(crate::paper::Paper::drawing(2));
        let mut st = Stick::round([0.7, 0.2, 0.1], 0.8, 12.0);
        let pose = Pose { force: 2.0, alt: 1.0, az: 0.8, roll: 0.0 };
        let line = |y: f32| [StrokePoint { x: 100.0, y, pose, speed: 60.0 }, StrokePoint { x: 900.0, y, pose, speed: 60.0 }];
        c.stick_stroke(&mut st, &line(200.0));
        c.fix_pastel(None, 0.15);
        c.stick_stroke(&mut st, &line(260.0));
        let d = c.drawing.as_ref().unwrap();
        assert!(d.layout() == 3 && d.cells.iter().any(|c| c.loose > 0.0) && d.cells.iter().any(|c| c.bound > 0.0));
        let mut b = Vec::new();
        c.write_state(&mut b, "").unwrap();
        let (mut r, _) = Canvas::read_state(&mut Cursor::new(b.clone())).unwrap();
        assert!(r.pixels() == c.pixels() && r.height == c.height && r.micro == c.micro && r.paper == c.paper);
        let mut again = Vec::new();
        r.write_state(&mut again, "").unwrap();
        assert!(again == b, "rewritten as it was read");
        let mut st2 = st.clone();
        c.stick_stroke(&mut st, &line(300.0));
        r.stick_stroke(&mut st2, &line(300.0));
        assert!(r.pixels() == c.pixels() && st == st2);
        // a negative volume in the tooth is refused
        c.drawing.as_mut().unwrap().cells[7].loose = -1.0;
        let mut bad = Vec::new();
        c.write_state(&mut bad, "").unwrap();
        assert_eq!(Canvas::read_state(&mut Cursor::new(bad)).err().unwrap().kind(), io::ErrorKind::InvalidData);
    }

    /// Pastel dusted off a fixed layer, on a drawing without separate
    /// optics (a log from before `--@ drawing-optics`), can keep a rounding
    /// residue of loose pastel just below zero; the checkpoint reads back as
    /// it was written and goes on as the painting would have.
    #[test]
    fn dusted_pastel_survives_a_checkpoint() {
        use crate::pastel::{Pose, Stick, StrokePoint};
        let mut c = crate::tests::drawing_paper(160);
        let mut st = Stick::round([0.85, 0.55, 0.6], 0.8, 12.0);
        let pose = Pose { force: 2.5, alt: 1.0, az: 0.8, roll: 0.0 };
        let line = |y: f32| [StrokePoint { x: 100.0, y, pose, speed: 60.0 }, StrokePoint { x: 900.0, y, pose, speed: 60.0 }];
        c.stick_stroke(&mut st, &line(300.0));
        c.fix_pastel(None, 0.15);
        c.stick_stroke(&mut st, &line(320.0));
        c.dust_pastel(20.0, 10.0, &[(100.0, 310.0), (900.0, 310.0)], &mut 0.0, 5.0);
        assert!(c.drawing.as_ref().unwrap().cells.iter().any(|c| c.loose < 0.0), "the brush left a residue below zero");
        let bytes = |c: &Canvas| {
            let mut b = Vec::new();
            c.write_state(&mut b, "").unwrap();
            b
        };
        let b = bytes(&c);
        let (mut r, _) = Canvas::read_state(&mut Cursor::new(b.clone())).unwrap();
        assert!(bytes(&r) == b, "rewritten as it was read");
        let mut st2 = st.clone();
        c.stick_stroke(&mut st, &line(340.0));
        r.stick_stroke(&mut st2, &line(340.0));
        assert!(bytes(&r) == bytes(&c) && st == st2);
    }

    /// A sheet of paper (version 13), and one with a sheet laid on it
    /// (version 15), carry the recorded quarter tiles and adaptive sweep in
    /// their engine word, as every other version does.
    #[test]
    fn a_sheet_of_paper_keeps_the_recorded_settings_in_its_engine_word() {
        let c = Canvas::new_window(60, 1.5, [0.5; 3], None).with_engine(5).with_size_mm(120.0).with_paper(crate::paper::Paper::drawing(2)).with_quarter_tiles(true).with_adaptive_sweep(true);
        let mut b = Vec::new();
        c.write_state(&mut b, "").unwrap();
        assert_eq!(base_format(&b), 13);
        let r = load(b.clone()).unwrap();
        assert!(r.quarter_tiles() && r.adaptive_sweep() && r.paper == c.paper);
        let mut again = Vec::new();
        r.write_state(&mut again, "").unwrap();
        assert_eq!(again, b);
        // and with a sheet laid on the picture (version 15)
        let mut c = c;
        let m = crate::mask::Mask::from_fn(c.frame(), |x, _| if x < 500.0 { 1.0 } else { 0.0 });
        c.lay_sheet(&m, 100.0, 5.0, [0.8, 0.78, 0.7]).unwrap();
        let mut b = Vec::new();
        c.write_state(&mut b, "").unwrap();
        assert_eq!(base_format(&b), 15);
        let r = load(b.clone()).unwrap();
        assert!(r.quarter_tiles() && r.adaptive_sweep() && r.sheet == c.sheet);
        let mut again = Vec::new();
        r.write_state(&mut again, "").unwrap();
        assert_eq!(again, b);
    }

    /// A sheet of paper laid on the picture survives a checkpoint, with the
    /// pastel caught on it: version 15, read back as written, on paper and
    /// on linen alike; none laid (or lifted), none written, and the file is
    /// what it was. A mask that isn't 0 or 1, or a wrong mark, is refused.
    #[test]
    fn a_laid_sheet_survives_a_checkpoint() {
        use crate::pastel::{Pose, Stick, StrokePoint};
        let mut c = Canvas::new_window(240, 1.5, [0.5; 3], None).with_size_mm(120.0).with_paper(crate::paper::Paper::drawing(2));
        let bytes = |c: &Canvas| {
            let mut b = Vec::new();
            c.write_state(&mut b, "").unwrap();
            b
        };
        let bare = bytes(&c);
        assert_eq!(base_format(&bare), 13);
        assert!(load(bare.clone()).unwrap().sheet.is_none());
        let m = crate::mask::Mask::from_fn(c.frame(), |x, _| if x < 500.0 { 1.0 } else { 0.0 });
        c.lay_sheet(&m, 100.0, 5.0, [0.8, 0.78, 0.7]).unwrap();
        let mut st = Stick::round([0.7, 0.2, 0.1], 0.8, 12.0);
        let pose = Pose { force: 2.0, alt: 1.0, az: 0.8, roll: 0.0 };
        c.stick_stroke(&mut st, &[StrokePoint { x: 100.0, y: 300.0, pose, speed: 60.0 }, StrokePoint { x: 900.0, y: 300.0, pose, speed: 60.0 }]);
        assert!(c.sheet.as_ref().unwrap().a.iter().any(|&a| a > 0.0), "the stroke caught on the sheet");
        let b = bytes(&c);
        assert_eq!(base_format(&b), 15);
        let r = load(b.clone()).unwrap();
        assert!(r.sheet.is_some() && r.sheet == c.sheet && r.paper == c.paper && r.micro == c.micro && r.pixels() == c.pixels());
        assert!(bytes(&r) == b, "rewritten as it was read");
        // on linen: version 11's bytes, then the sheet
        let mut linen = Canvas::new_window(240, 1.5, [0.5; 3], None).with_size_mm(120.0);
        linen.lay_sheet(&m, 100.0, 5.0, [0.8, 0.78, 0.7]).unwrap();
        let lb = bytes(&linen);
        assert_eq!(base_format(&lb), 15);
        assert!(load(lb).unwrap().sheet == linen.sheet);
        let n = c.f.w * c.f.h;
        // (the section: mark, version, five numbers, the mask, its coverage and colors)
        let section = b.len() - (8 + 8 + 5 * 4 + 4 * n + 4 * n + 12 * n);
        let mut mark = b.clone();
        set(&mut mark, section, 0);
        rejected(mark, "sheet mark");
        let mut half = b.clone();
        let at = section + 8 + 8 + 5 * 4;
        half[at..at + 4].copy_from_slice(&0.5f32.to_le_bytes());
        rejected(half, "a mask of 0.5");
        assert!(c.lift_sheet());
        assert_eq!(base_format(&bytes(&c)), 13);
    }
}
