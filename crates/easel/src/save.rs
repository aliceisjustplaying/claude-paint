//! The save file a live session writes when it closes (`live.ckpt`, next to
//! `live.png`): the canvas (`Canvas::write_state`) with, in its header, the
//! studio fields the finishing verbs read. `easel finish` (replay build)
//! restores it into a fresh session and runs the finishing chunk there, so a
//! finished picture no longer needs a replay of the whole log.
//!
//! Saved: the canvas (paint's checkpoint, unchanged), and the fields of the
//! session's snapshot (`session::Snap`) other than the Lua heap, the brushes
//! and the world view: the seed, the clock and its start, the hand (the piles
//! on the palette), the `canvas{}` setup and the style's relief (`relief()`
//! reads it; the rest of the style is the box's oil style, which no finishing
//! verb reads); and the chunk and call counters. The header also names the
//! box and engine (and the drain switch, if on) and holds the log's FNV-1a hash and chunk count, so a save
//! is used only with the log it was written from.
//!
//! The header is plain `key=value` lines and holds no time or path: a replay
//! of the log closed in another folder writes the same bytes, which
//! `scripts/check_painting` compares.

use crate::session::Session;
use std::io::Write;

/// The first line of a save's header.
const MAGIC: &str = "easel save 1";

/// FNV-1a, 64 bit.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut writer = Fnv1a::new();
    writer.write_all(bytes).expect("hashing bytes");
    writer.finish()
}

pub struct Fnv1a(u64);

impl Fnv1a {
    pub fn new() -> Self { Self(0xcbf29ce484222325) }
    pub fn finish(&self) -> u64 { self.0 }
}

impl Write for Fnv1a {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        const PRIME: u64 = 0x100000001b3;
        // Empty pigment lanes and dry pixels produce long zero runs.
        // XOR with zero is an identity, so eight steps reduce exactly
        // to one multiply modulo 2^64, regardless of buffer alignment.
        let (words, tail) = bytes.as_chunks::<8>();
        let mut h = self.0;
        for word in words {
            if *word == [0; 8] {
                h = h.wrapping_mul(PRIME.wrapping_pow(8));
            } else {
                for &b in word { h = (h ^ b as u64).wrapping_mul(PRIME); }
            }
        }
        for &b in tail { h = (h ^ b as u64).wrapping_mul(PRIME); }
        self.0 = h;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// The header: the studio fields, then what ties the save to its log.
fn header(s: &Session, program: &str) -> String {
    let st = s.st.borrow();
    let mut h = format!("{MAGIC}\n");
    let mut kv = |k: &str, v: String| {
        h.push_str(k);
        h.push('=');
        h.push_str(&v);
        h.push('\n');
    };
    kv("log_fnv", format!("{:016x}", fnv1a(program.as_bytes())));
    kv("chunks", s.log.len().to_string());
    kv("box", st.tubes.name.to_string());
    kv("engine", st.tubes.engine.to_string());
    if st.tubes.carried_paint {
        kv("carried_paint", "1".to_string());
    }
    if st.tubes.limbs_join_nearest {
        kv("limbs", "nearest".to_string());
    }
    if st.tubes.blend_at_masks {
        kv("masks", "blend-at".to_string());
    }
    if st.tubes.reload_finite {
        kv("reload", "finite".to_string());
    }
    if st.tubes.pastel_current_heap {
        kv("pastel", "current-heap".to_string());
    }
    if st.tubes.calls_agree {
        kv("calls_agree", "1".to_string());
    }
    if st.tubes.drain {
        kv("drain", "1".to_string());
    }
    if st.paper {
        kv("paper", "1".to_string());
    }
    kv("width", st.width.to_string());
    kv("seed", st.seed.to_string());
    kv("chunk", st.chunk.to_string());
    kv("calls", st.calls.to_string());
    kv("clock", format!("{:016x}", st.clock.to_bits()));
    kv("clock0", format!("{:016x}", st.clock0.to_bits()));
    if let Some(setup) = &st.setup {
        kv("setup", setup.replace('\n', " "));
    }
    if let Some(sty) = &st.style {
        kv("style", sty.name.to_string());
        kv("relief", format!("{:08x},{:08x}", sty.relief.0.to_bits(), sty.relief.1.to_bits()));
    }
    let piles: Vec<String> = st.hand.piles.piles.iter().map(|p| format!("{:08x}{:08x}{:08x}", p[0].to_bits(), p[1].to_bits(), p[2].to_bits())).collect();
    kv("piles", piles.join(","));
    h
}

#[cfg(feature = "state-store")]
pub fn write_to(s: &Session, program: &str, writer: &mut impl Write) -> std::io::Result<bool> {
    let st = s.st.borrow();
    let Some(c) = st.canvas.as_ref() else { return Ok(false) };
    c.write_state(writer, &header(s, program))?;
    Ok(true)
}

/// Stage beside the destination so installation is atomic. Dropping the
/// temporary file before persist removes it, including on a short write.
pub(crate) fn stage(dir: &std::path::Path, prefix: &str, suffix: &str) -> std::io::Result<tempfile::NamedTempFile> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new().prefix(prefix).suffix(suffix)
        .permissions(std::fs::Permissions::from_mode(0o666)).tempfile_in(dir)
}

/// Write the session's save to `path` (through a temporary file, renamed into place). No
/// canvas yet: nothing is written and an old save there is removed.
pub fn write(s: &Session, program: &str, path: &std::path::Path) -> Result<bool, String> {
    let st = s.st.borrow();
    let Some(c) = st.canvas.as_ref() else {
        let _ = std::fs::remove_file(path);
        return Ok(false);
    };
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
    let save = || -> std::io::Result<()> {
        let mut part = stage(dir, ".save-", ".part")?;
        let mut out = std::io::BufWriter::with_capacity(1 << 20, part.as_file_mut());
        c.write_state(&mut out, &header(s, program))?;
        out.into_inner()?.sync_all()?;
        part.persist(path)?;
        Ok(())
    };
    save().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// A save read back: the session holding its state, and what ties it to its log.
pub struct Restored {
    pub session: Session,
    pub chunks: usize,
    pub log_fnv: u64,
}

fn field<'a>(h: &'a std::collections::BTreeMap<&str, &str>, k: &str) -> Result<&'a str, String> {
    h.get(k).copied().ok_or_else(|| format!("the save has no {k}= in its header"))
}

fn parse<T: std::str::FromStr>(h: &std::collections::BTreeMap<&str, &str>, k: &str) -> Result<T, String> {
    let v = field(h, k)?;
    v.parse().map_err(|_| format!("the save's {k}={v:?} doesn't parse"))
}

fn hex64(h: &std::collections::BTreeMap<&str, &str>, k: &str) -> Result<u64, String> {
    let v = field(h, k)?;
    u64::from_str_radix(v, 16).map_err(|_| format!("the save's {k}={v:?} isn't hex"))
}

/// Read a save into a fresh replay session: the canvas, and the studio fields as the live
/// session left them. Its next chunk runs as chunk `chunks + 1`, as it would at the end of
/// the log.
pub fn read(path: &std::path::Path) -> Result<Restored, String> {
    use std::io::{BufRead, BufReader};
    let error = |e| format!("{}: {e}", path.display());
    let mut f = BufReader::new(std::fs::File::open(path).map_err(error)?);
    let input: Box<dyn std::io::Read> = if path.extension().is_some_and(|e| e == "zst") {
        Box::new(zstd::stream::read::Decoder::with_buffer(f).map_err(error)?)
    } else if f.fill_buf().map_err(error)?.starts_with(&[0x1f, 0x8b]) {
        // --checkpoint-out accepts any name, even a raw save named *.gz.
        Box::new(flate2::bufread::MultiGzDecoder::new(f))
    } else {
        Box::new(f)
    };
    read_from(input, path)
}

pub fn read_from(input: impl std::io::Read, path: &std::path::Path) -> Result<Restored, String> {
    use crate::session::{BOX_MARK, DRAIN_MARK, ENGINE_MARK, PAPER_MARK};
    use std::rc::Rc;
    let mut r = std::io::BufReader::with_capacity(1 << 20, input);
    let (canvas, head) = paint::Canvas::read_state(&mut r).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut extra = [0];
    if std::io::Read::read(&mut r, &mut extra).map_err(|e| format!("{}: {e}", path.display()))? != 0 {
        return Err(format!("{}: trailing data after the canvas", path.display()));
    }
    let mut lines = head.lines();
    if lines.next() != Some(MAGIC) {
        return Err(format!("{}: not an easel save (its header doesn't start {MAGIC:?})", path.display()));
    }
    let h: std::collections::BTreeMap<&str, &str> = lines.filter_map(|l| l.split_once('=')).collect();
    // the box and engine as a log's head names them, so the box is found as a replay finds it
    let (bx, engine): (String, u32) = (field(&h, "box")?.to_string(), parse(&h, "engine")?);
    let mut logged = String::new();
    if paint::palette::default_box() != Some(bx.as_str()) {
        logged.push_str(&format!("{BOX_MARK} {bx}\n"));
    }
    if engine != 1 {
        logged.push_str(&format!("{ENGINE_MARK} {engine}\n"));
    }
    let drain = match h.get("drain") {
        None => false,
        Some(&"1") => true,
        Some(v) => return Err(format!("the save's drain={v:?} isn't 1")),
    };
    if drain != canvas.drain() {
        return Err(format!("{}: the save's header and its canvas disagree on the drain switch", path.display()));
    }
    if drain {
        logged.push_str(&format!("{DRAIN_MARK}\n"));
    }
    let paper = match h.get("paper") {
        None => false,
        Some(&"1") => true,
        Some(v) => return Err(format!("the save's paper={v:?} isn't 1")),
    };
    if paper {
        logged.push_str(&format!("{PAPER_MARK}\n"));
    }
    let mut tubes = crate::session::box_for(Some(&logged))?;
    tubes.quarter_tiles = canvas.quarter_tiles();
    tubes.adaptive_sweep = canvas.adaptive_sweep();
    tubes.glaze_film = canvas.glaze_film();
    tubes.material = canvas.material();
    tubes.liquid_film_levels = canvas.liquid_film_levels();
    tubes.sealed_drawing_guide = canvas.sealed_drawing_guide();
    tubes.drawing_optics = canvas.drawing_optics();
    tubes.rag_lift = canvas.rag_lift();
    tubes.knife_skim = canvas.knife_skim();
    tubes.blend_feather = canvas.blend_feather();
    tubes.brush_skim = canvas.brush_skim();
    tubes.carried_paint = h.get("carried_paint") == Some(&"1");
    tubes.limbs_join_nearest = h.get("limbs") == Some(&"nearest");
    tubes.blend_at_masks = h.get("masks") == Some(&"blend-at");
    tubes.reload_finite = h.get("reload") == Some(&"finite");
    tubes.pastel_current_heap = h.get("pastel") == Some(&"current-heap");
    tubes.calls_agree = h.get("calls_agree") == Some(&"1");
    let width: usize = parse(&h, "width")?;
    let mut s = Session::replay_with(width, tubes.clone()).and_then(|s| s.with_paper(paper)).map_err(|e| e.to_string())?;
    {
        let mut st = s.st.borrow_mut();
        st.seed = parse(&h, "seed")?;
        st.chunk = parse(&h, "chunk")?;
        st.calls = parse(&h, "calls")?;
        st.clock = f64::from_bits(hex64(&h, "clock")?);
        st.clock0 = f64::from_bits(hex64(&h, "clock0")?);
        st.setup = h.get("setup").map(|v| v.to_string());
        if h.contains_key("style") {
            let rel = field(&h, "relief")?;
            let bits = |v: &str| u32::from_str_radix(v, 16).map(f32::from_bits).map_err(|_| format!("the save's relief={rel:?} isn't two hex floats"));
            let (a, b) = rel.split_once(',').ok_or_else(|| format!("the save's relief={rel:?} isn't two hex floats"))?;
            st.style = Some(Rc::new(paint::Style { relief: (bits(a)?, bits(b)?), ..paint::Style::oil_with(tubes) }));
        }
        let piles = field(&h, "piles")?;
        st.hand.piles.piles = piles
            .split(',')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let q = |i: usize| p.get(i * 8..i * 8 + 8).and_then(|v| u32::from_str_radix(v, 16).ok()).map(f32::from_bits);
                match (p.len(), q(0), q(1), q(2)) {
                    (24, Some(a), Some(b), Some(c)) => Ok([a, b, c]),
                    _ => Err(format!("the save's pile {p:?} isn't three hex floats")),
                }
            })
            .collect::<Result<_, _>>()?;
        st.canvas.install(Some(canvas));
    }
    let chunks: usize = parse(&h, "chunks")?;
    s.chunks_before = chunks;
    Ok(Restored { session: s, chunks, log_fnv: hex64(&h, "log_fnv")? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_save_checks_the_trailer_and_preserves_the_log_hash() {
        let mut session = Session::new(32).unwrap();
        session.run(r#"canvas{size=400,aspect=1,linen=16,seed=3,ground={{pile={{"lead white",1}},um=80,apply="knife"}}}"#).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.ckpt.gz");
        let log = session.program("painting");
        assert!(write(&session, &log, &path).unwrap());
        let raw = std::fs::read(&path).unwrap();
        let expected = read(&path).unwrap().log_fnv;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&raw).unwrap();
        let compressed = encoder.finish().unwrap();
        std::fs::write(&path, &compressed).unwrap();
        assert_eq!(read(&path).unwrap().log_fnv, expected);
        std::fs::write(&path, &compressed[..compressed.len()-1]).unwrap();
        assert!(read(&path).is_err());
    }

    #[test]
    fn streaming_canvas_digest_preserves_fnv_bytes() {
        assert_eq!(fnv1a(b"hello"), 0xa430d84680aabd0b);
        for engine in [1, 8, 9] {
            let canvas = paint::Canvas::new_window(16, 1.0, [0.8; 3], None).with_engine(engine);
            let mut bytes = Vec::new();
            canvas.write_state(&mut bytes, "").unwrap();
            let expected = bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            let mut hash = Fnv1a::new();
            canvas.write_state(&mut hash, "").unwrap();
            assert_eq!(hash.finish(), expected);
            assert_eq!(fnv1a(&bytes), expected);
        }
    }
}
