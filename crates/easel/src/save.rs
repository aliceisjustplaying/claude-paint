//! Live-session save (`live.ckpt`) plus shared atomic-file and executable-digest helpers.

use crate::session::{BOX_MARK, DRAIN_MARK, ENGINE_MARK, PAPER_MARK, Session};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: &str = "easel save 1";

pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut w = Fnv1a::new();
    w.write_all(bytes).expect("hashing bytes");
    w.finish()
}

pub struct Fnv1a(u64);
impl Fnv1a {
    pub fn new() -> Self { Self(0xcbf29ce484222325) }
    pub fn finish(&self) -> u64 { self.0 }
}
impl Write for Fnv1a {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for &b in bytes { self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3); }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

fn exe_digests() -> Result<&'static (String, u64), String> {
    static DIGESTS: OnceLock<Result<(String, u64), String>> = OnceLock::new();
    DIGESTS.get_or_init(|| {
        let exe = std::env::current_exe().map_err(|e| format!("current executable: {e}"))?;
        let mut f = File::open(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
        let (mut sha, mut fnv, mut buf) = (Sha256::new(), Fnv1a::new(), [0u8; 64 << 10]);
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", exe.display()))?;
            if n == 0 { break; }
            sha.update(&buf[..n]);
            let _ = fnv.write_all(&buf[..n]);
        }
        Ok((hex_bytes(&sha.finalize()), fnv.finish()))
    }).as_ref().map_err(Clone::clone)
}

#[cfg(feature = "state-store")]
pub fn executable_sha256() -> Result<String, String> { Ok(exe_digests()?.0.clone()) }
pub fn executable_fnv1a() -> Result<u64, String> { Ok(exe_digests()?.1) }

pub fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes { use std::fmt::Write; let _ = write!(out, "{b:02x}"); }
    out
}

/// Create an exclusive temporary sibling file next to `path` for atomic rename.
#[cfg(feature = "render-snapshot")]
pub(crate) fn stage(dir: &std::path::Path, prefix: &str, suffix: &str) -> std::io::Result<tempfile::NamedTempFile> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new().prefix(prefix).suffix(suffix)
        .permissions(std::fs::Permissions::from_mode(0o666)).tempfile_in(dir)
}

pub fn atomic_open(path: &Path) -> Result<(PathBuf, File), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let filename = path.file_name().ok_or_else(|| format!("{}: needs a filename", path.display()))?;
    for _ in 0..128 {
        let mut name = std::ffi::OsString::from(".");
        name.push(filename);
        name.push(format!(".{}.{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let part = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(f) => return Ok((part, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", part.display())),
        }
    }
    Err(format!("{}: couldn't create an exclusive temporary file", path.display()))
}

/// Write `path` atomically via a synced sibling temp file and rename.
pub fn atomic_write(path: &Path, f: impl FnOnce(&mut File) -> Result<(), String>) -> Result<(), String> {
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let (part, mut file) = atomic_open(path)?;
    let res = (|| -> Result<(), String> {
        f(&mut file)?;
        file.flush().and_then(|()| file.sync_all()).map_err(|e| format!("{}: {e}", part.display()))?;
        drop(file);
        std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
    })();
    if res.is_err() { let _ = std::fs::remove_file(&part); }
    res
}

fn header(s: &Session, program: &str) -> String {
    let st = s.st.borrow();
    let mut h = format!("{MAGIC}\n");
    let mut kv = |k: &str, v: String| { h.push_str(k); h.push('='); h.push_str(&v); h.push('\n'); };
    kv("log_fnv", format!("{:016x}", fnv1a(program.as_bytes())));
    kv("chunks", s.log.len().to_string());
    kv("box", st.tubes.name.to_string());
    kv("engine", st.tubes.engine.to_string());
    for (on, k, v) in [
        (st.tubes.carried_paint, "carried_paint", "1"),
        (st.tubes.limbs_join_nearest, "limbs", "nearest"),
        (st.tubes.blend_at_masks, "masks", "blend-at"),
        (st.tubes.reload_finite, "reload", "finite"),
        (st.tubes.pastel_current_heap, "pastel", "current-heap"),
        (st.tubes.calls_agree, "calls_agree", "1"),
        (st.tubes.drain, "drain", "1"),
        (st.paper, "paper", "1"),
    ] {
        if on { kv(k, v.into()); }
    }
    kv("width", st.width.to_string());
    kv("seed", st.seed.to_string());
    kv("chunk", st.chunk.to_string());
    kv("calls", st.calls.to_string());
    kv("clock", format!("{:016x}", st.clock.to_bits()));
    kv("clock0", format!("{:016x}", st.clock0.to_bits()));
    if let Some(setup) = &st.setup { kv("setup", setup.replace('\n', " ")); }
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

pub fn write(s: &Session, program: &str, path: &Path) -> Result<bool, String> {
    let st = s.st.borrow();
    let Some(c) = st.canvas.as_ref() else {
        let _ = std::fs::remove_file(path);
        return Ok(false);
    };
    let head = header(s, program);
    atomic_write(path, |f| {
        let mut w = BufWriter::with_capacity(1 << 20, f);
        c.write_state(&mut w, &head).and_then(|()| w.flush()).map_err(|e| format!("{}: {e}", path.display()))
    })?;
    Ok(true)
}

pub struct Restored {
    pub session: Session,
    pub chunks: usize,
    pub log_fnv: u64,
}

fn field<'a>(h: &'a BTreeMap<&str, &str>, k: &str) -> Result<&'a str, String> {
    h.get(k).copied().ok_or_else(|| format!("the save has no {k}= in its header"))
}
fn parse<T: std::str::FromStr>(h: &BTreeMap<&str, &str>, k: &str) -> Result<T, String> {
    let v = field(h, k)?;
    v.parse().map_err(|_| format!("the save's {k}={v:?} doesn't parse"))
}
fn hex64(h: &BTreeMap<&str, &str>, k: &str) -> Result<u64, String> {
    let v = field(h, k)?;
    u64::from_str_radix(v, 16).map_err(|_| format!("the save's {k}={v:?} isn't hex"))
}
fn flag1(h: &BTreeMap<&str, &str>, k: &str) -> Result<bool, String> {
    match h.get(k) {
        None => Ok(false),
        Some(&"1") => Ok(true),
        Some(v) => Err(format!("the save's {k}={v:?} isn't 1")),
    }
}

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

pub fn read_from(input: impl Read, path: &Path) -> Result<Restored, String> {
    let mut r = BufReader::with_capacity(1 << 20, input);
    let (canvas, head) = paint::Canvas::read_state(&mut r).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut extra = [0];
    if r.read(&mut extra).map_err(|e| format!("{}: {e}", path.display()))? != 0 {
        return Err(format!("{}: trailing data after the canvas", path.display()));
    }
    let mut lines = head.lines();
    if lines.next() != Some(MAGIC) {
        return Err(format!("{}: not an easel save (its header doesn't start {MAGIC:?})", path.display()));
    }
    let h: BTreeMap<&str, &str> = lines.filter_map(|l| l.split_once('=')).collect();
    let (bx, engine): (String, u32) = (field(&h, "box")?.into(), parse(&h, "engine")?);
    let (drain, paper) = (flag1(&h, "drain")?, flag1(&h, "paper")?);
    if drain != canvas.drain() {
        return Err(format!("{}: the save's header and its canvas disagree on the drain switch", path.display()));
    }
    let mut logged = String::new();
    if paint::palette::default_box() != Some(bx.as_str()) { logged.push_str(&format!("{BOX_MARK} {bx}\n")); }
    if engine != 1 { logged.push_str(&format!("{ENGINE_MARK} {engine}\n")); }
    if drain { logged.push_str(&format!("{DRAIN_MARK}\n")); }
    if paper { logged.push_str(&format!("{PAPER_MARK}\n")); }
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
        st.setup = h.get("setup").map(ToString::to_string);
        if h.contains_key("style") {
            let rel = field(&h, "relief")?;
            let bits = |v: &str| u32::from_str_radix(v, 16).map(f32::from_bits).map_err(|_| format!("the save's relief={rel:?} isn't two hex floats"));
            let (a, b) = rel.split_once(',').ok_or_else(|| format!("the save's relief={rel:?} isn't two hex floats"))?;
            st.style = Some(Rc::new(paint::Style { relief: (bits(a)?, bits(b)?), ..paint::Style::oil_with(tubes) }));
        }
        st.hand.piles.piles = field(&h, "piles")?.split(',').filter(|p| !p.is_empty()).map(|p| {
            let q = |i: usize| p.get(i * 8..i * 8 + 8).and_then(|v| u32::from_str_radix(v, 16).ok()).map(f32::from_bits);
            match (p.len(), q(0), q(1), q(2)) {
                (24, Some(a), Some(b), Some(c)) => Ok([a, b, c]),
                _ => Err(format!("the save's pile {p:?} isn't three hex floats")),
            }
        }).collect::<Result<_, _>>()?;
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
    fn streaming_canvas_digest_preserves_fnv_bytes() {
        assert_eq!(fnv1a(b"hello"), 0xa430d84680aabd0b);
        for engine in [1, 8, 9] {
            let c = paint::Canvas::new_window(16, 1.0, [0.8; 3], None).with_engine(engine);
            let mut bytes = Vec::new();
            c.write_state(&mut bytes, "").unwrap();
            let expected = bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            let mut hash = Fnv1a::new();
            c.write_state(&mut hash, "").unwrap();
            assert_eq!((hash.finish(), fnv1a(&bytes)), (expected, expected));
        }
    }
}
