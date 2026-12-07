//! Atomic content-addressed painting state store (schema 1 single-object and schema 2 chunked checkpoints).

use crate::{save, session::Session};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_DISK_BYTES: u64 = 2 << 30;
const MAX_STATE_BYTES: u64 = 1 << 30;
const MAX_SOURCE_BYTES: u64 = 16 << 20;
const MAX_MANIFEST_BYTES: u64 = 16 << 10;
const CHECKPOINT_CHUNK_BYTES: u64 = 16 << 20;
const MAX_CHUNKED_STATE_BYTES: u64 = 64 << 30;
const MAX_CHECKPOINT_CHUNKS: usize = (MAX_CHUNKED_STATE_BYTES / CHECKPOINT_CHUNK_BYTES) as usize;
const MAX_CHUNKED_MANIFEST_BYTES: u64 = 512 << 10;
const RESERVE_BYTES: u64 = 64 << 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object { pub id: String, pub bytes: u64 }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkedCheckpoint { pub id: String, pub bytes: u64, pub chunks: Vec<Object> }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Checkpoint { Single(Object), Chunked(ChunkedCheckpoint) }

impl Checkpoint {
    fn id(&self) -> &str { match self { Self::Single(o) => &o.id, Self::Chunked(c) => &c.id } }
    fn objects(&self) -> &[Object] { match self { Self::Single(o) => std::slice::from_ref(o), Self::Chunked(c) => &c.chunks } }
    fn bytes(&self) -> u64 { match self { Self::Single(o) => o.bytes, Self::Chunked(c) => c.bytes } }

    fn validate(&self, schema: u32) -> io::Result<()> {
        match self {
            Self::Single(o) if schema == 1 && valid_id(&o.id) && o.bytes <= MAX_STATE_BYTES => Ok(()),
            Self::Chunked(c) if schema == 2 => {
                if !valid_id(&c.id) || c.bytes == 0 || c.bytes > MAX_CHUNKED_STATE_BYTES
                    || c.chunks.is_empty() || c.chunks.len() > MAX_CHECKPOINT_CHUNKS
                    || c.chunks.len() as u64 != c.bytes.div_ceil(CHECKPOINT_CHUNK_BYTES)
                { return Err(invalid("invalid chunked checkpoint budget or count")); }
                let mut total = 0u64;
                for (i, o) in c.chunks.iter().enumerate() {
                    let expected = if i + 1 == c.chunks.len() { c.bytes.checked_sub(total).ok_or_else(|| invalid("checkpoint length overflow"))? } else { CHECKPOINT_CHUNK_BYTES };
                    if !valid_id(&o.id) || o.bytes == 0 || o.bytes > CHECKPOINT_CHUNK_BYTES || o.bytes != expected {
                        return Err(invalid("invalid checkpoint chunk length"));
                    }
                    total = total.checked_add(o.bytes).ok_or_else(|| invalid("checkpoint length overflow"))?;
                }
                if total != c.bytes { return Err(invalid("checkpoint aggregate length mismatch")); }
                Ok(())
            }
            _ => Err(invalid("checkpoint does not match its revision schema")),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub parent: Option<String>,
    pub source: Object,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub chunks: usize,
    pub checkpoint: Option<Checkpoint>,
    pub state_schema: String,
    pub runtime_sha256: String,
    pub renderer: String,
    pub engine: u32,
    pub pigment_box: String,
    pub painting_width: usize,
    pub window: Option<[usize; 6]>,
    pub um_per_px_bits: Option<u32>,
    pub renderable: bool,
    pub finishable: bool,
    pub resumable: bool,
}

pub struct PaintingStore {
    dir: PathBuf,
    _writer: File,
    gate: File,
    pub current: Option<(String, Manifest)>,
    budget: u64,
    runtime: String,
    poisoned: bool,
}

pub struct ReadRevision {
    dir: PathBuf,
    _gate: File,
    pub id: String,
    pub manifest: Manifest,
    pub source: String,
}

struct GateGuard<'a>(&'a File);
impl<'a> GateGuard<'a> {
    fn lock(file: &'a File) -> io::Result<Self> { file.lock()?; Ok(Self(file)) }
}
impl Drop for GateGuard<'_> { fn drop(&mut self) { let _ = self.0.unlock(); } }

fn invalid(msg: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, msg.into()) }
fn valid_id(id: &str) -> bool { id.len() == 64 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }
fn object_path(dir: &Path, id: &str) -> PathBuf { dir.join("objects").join(format!("{id}.zst")) }
fn sync_dir(path: &Path) -> io::Result<()> { File::open(path)?.sync_all() }

fn digest(kind: &str, bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_bytes()); h.update([0]); h.update(bytes);
    format!("{:x}", h.finalize())
}

fn bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit { return Err(invalid("store metadata exceeds its byte budget")); }
    Ok(data)
}

fn root(dir: &Path) -> io::Result<Option<String>> {
    let bytes = bounded(&dir.join("CURRENT"), 65)?;
    if bytes == b"none\n" { return Ok(None); }
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid("invalid current revision"))?;
    let id = text.strip_suffix('\n').filter(|s| valid_id(s)).ok_or_else(|| invalid("invalid current revision"))?;
    Ok(Some(id.into()))
}

fn manifest(dir: &Path, id: &str) -> io::Result<Manifest> {
    if !valid_id(id) { return Err(invalid("invalid manifest ID")); }
    let bytes = bounded(&dir.join("revisions").join(format!("{id}.json")), MAX_CHUNKED_MANIFEST_BYTES)?;
    if digest("easel-revision/1", &bytes) != id { return Err(invalid("revision integrity check failed")); }
    let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
    let limit = match m.schema { 1 => MAX_MANIFEST_BYTES, 2 if m.engine >= 9 => MAX_CHUNKED_MANIFEST_BYTES, _ => return Err(invalid("unsupported revision schema")) };
    if bytes.len() as u64 > limit || m.state_schema != "easel-save-1" || m.renderer != "legacy-look-1" || m.resumable
        || !valid_id(&m.source_sha256) || !valid_id(&m.runtime_sha256)
        || m.parent.as_ref().is_some_and(|s| !valid_id(s))
        || !valid_id(&m.source.id) || m.source.bytes > MAX_SOURCE_BYTES || m.source_bytes != m.source.bytes
        || m.renderable != m.checkpoint.is_some() || m.finishable != m.renderable
        || m.window.is_some() != m.renderable || m.um_per_px_bits.is_some() != m.renderable
        || !(16..=9600).contains(&m.painting_width) || !paint::supported_engine(m.engine)
    { return Err(invalid("unsupported or inconsistent revision manifest")); }
    if let Some(c) = &m.checkpoint { c.validate(m.schema)?; }
    Ok(m)
}

fn verify_object(dir: &Path, object: &Object, kind: &str, limit: u64, collect: bool) -> io::Result<Vec<u8>> {
    if !valid_id(&object.id) || object.bytes > limit { return Err(invalid("invalid object ID or object budget")); }
    let mut reader = ObjectReader::new(dir, object, kind)?;
    let mut result = Vec::new();
    if collect { io::copy(&mut reader, &mut result)?; } else { io::copy(&mut reader, &mut io::sink())?; }
    Ok(result)
}

fn verify_source(dir: &Path, m: &Manifest) -> io::Result<String> {
    let source = verify_object(dir, &m.source, "easel-source/1", MAX_SOURCE_BYTES, true)?;
    let text = std::str::from_utf8(&source).map_err(|_| invalid("source isn't UTF-8"))?;
    if format!("{:x}", Sha256::digest(&source)) != m.source_sha256 || crate::session::parse_program(text).len() != m.chunks {
        return Err(invalid("source prefix integrity check failed"));
    }
    Ok(text.to_string())
}

fn verify_revision(dir: &Path, m: &Manifest) -> io::Result<String> {
    let source = verify_source(dir, m)?;
    if let Some(checkpoint) = &m.checkpoint {
        let mut reader = CheckpointReader::new(dir, checkpoint, m.schema)?;
        let header = paint::checkpoint::read_header(&mut reader)?;
        io::copy(&mut reader, &mut io::sink())?;
        let mut lines = header.lines();
        if lines.next() != Some("easel save 1") { return Err(invalid("checkpoint has no finishable save envelope")); }
        let fields: std::collections::BTreeMap<_, _> = lines.filter_map(|l| l.split_once('=')).collect();
        if fields.get("log_fnv").and_then(|v| u64::from_str_radix(v, 16).ok()) != Some(save::fnv1a(source.as_bytes()))
            || fields.get("chunks").and_then(|v| v.parse::<usize>().ok()) != Some(m.chunks)
            || fields.get("engine").and_then(|v| v.parse::<u32>().ok()) != Some(m.engine)
            || fields.get("box").copied() != Some(m.pigment_box.as_str())
            || fields.get("width").and_then(|v| v.parse::<usize>().ok()) != Some(m.painting_width)
        { return Err(invalid("checkpoint and accepted source do not agree")); }
    }
    Ok(source)
}

fn protect_output(dir: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if crate::normalized_path(path)?.starts_with(crate::normalized_path(dir)?) {
        return Err(invalid("output must be outside the painting store"));
    }
    let output = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for directory in [dir.to_path_buf(), dir.join("objects"), dir.join("revisions")] {
        for entry in std::fs::read_dir(directory)? {
            let meta = std::fs::metadata(entry?.path())?;
            if meta.is_file() && (meta.dev(), meta.ino()) == (output.dev(), output.ino()) {
                return Err(invalid("output aliases a painting store file"));
            }
        }
    }
    Ok(())
}

pub fn atomic_output(path: &Path, render: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    if image::ImageFormat::from_path(path).map_err(|e| e.to_string())? != image::ImageFormat::Png {
        return Err("committed-state output must be a PNG".into());
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut opened = None;
    for _ in 0..128 {
        let part = dir.join(format!(".pending-{}-{}.png", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(f) => { opened = Some((part, f)); break; }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let (part, file) = opened.ok_or("cannot create exclusive output staging file")?;
    let result = (|| {
        render(&part)?;
        file.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&part, path).map_err(|e| e.to_string())?;
        sync_dir(dir).map_err(|e| e.to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(part); }
    result
}

fn temp(dir: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let path = dir.join(format!(".pending-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(invalid("no exclusive temporary file available"))
}

struct HashCount { hash: Sha256, bytes: u64, limit: u64 }
impl HashCount {
    fn new(kind: &str, limit: u64) -> Self {
        let mut hash = Sha256::new();
        hash.update(kind.as_bytes()); hash.update([0]);
        Self { hash, bytes: 0, limit }
    }
    fn id(&self) -> String { format!("{:x}", self.hash.clone().finalize()) }
}
impl Write for HashCount {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes = self.bytes.checked_add(bytes.len() as u64).filter(|n| *n <= self.limit).ok_or_else(|| invalid("state exceeds the raw byte budget"))?;
        self.hash.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct ChunkCounter { aggregate: HashCount, chunk: HashCount, chunks: Vec<Object> }
impl ChunkCounter {
    fn new() -> Self { Self { aggregate: HashCount::new("easel-checkpoint/2", MAX_CHUNKED_STATE_BYTES), chunk: HashCount::new("easel-checkpoint-chunk/2", CHECKPOINT_CHUNK_BYTES), chunks: Vec::new() } }
    fn end_chunk(&mut self) {
        self.chunks.push(Object { id: self.chunk.id(), bytes: self.chunk.bytes });
        self.chunk = HashCount::new("easel-checkpoint-chunk/2", CHECKPOINT_CHUNK_BYTES);
    }
    fn finish(mut self) -> ChunkedCheckpoint {
        if self.chunk.bytes != 0 { self.end_chunk(); }
        ChunkedCheckpoint { id: self.aggregate.id(), bytes: self.aggregate.bytes, chunks: self.chunks }
    }
}
impl Write for ChunkCounter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min((CHECKPOINT_CHUNK_BYTES - self.chunk.bytes) as usize);
        self.aggregate.write_all(&bytes[..n])?;
        self.chunk.write_all(&bytes[..n])?;
        if self.chunk.bytes == CHECKPOINT_CHUNK_BYTES { self.end_chunk(); }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct ChunkWriter<'a> { buffer: Vec<u8>, write_chunk: &'a mut dyn FnMut(&[u8]) -> io::Result<()> }
impl<'a> ChunkWriter<'a> {
    fn new(write_chunk: &'a mut dyn FnMut(&[u8]) -> io::Result<()>) -> Self { Self { buffer: Vec::with_capacity(CHECKPOINT_CHUNK_BYTES as usize), write_chunk } }
    fn end_chunk(&mut self) -> io::Result<()> { (self.write_chunk)(&self.buffer)?; self.buffer.clear(); Ok(()) }
    fn finish(mut self) -> io::Result<()> { if !self.buffer.is_empty() { self.end_chunk()?; } Ok(()) }
}
impl Write for ChunkWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(CHECKPOINT_CHUNK_BYTES as usize - self.buffer.len());
        self.buffer.extend_from_slice(&bytes[..n]);
        if self.buffer.len() as u64 == CHECKPOINT_CHUNK_BYTES { self.end_chunk()?; }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct ObjectReader { decoder: zstd::stream::read::Decoder<'static, io::BufReader<File>>, hash: HashCount, object: Object, done: bool }
impl ObjectReader {
    fn new(dir: &Path, object: &Object, kind: &str) -> io::Result<Self> {
        let mut decoder = zstd::stream::read::Decoder::new(File::open(object_path(dir, &object.id))?)?;
        decoder.window_log_max(23)?;
        Ok(Self { decoder, hash: HashCount::new(kind, object.bytes), object: object.clone(), done: false })
    }
}
impl Read for ObjectReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() || self.done { return Ok(0); }
        let n = self.decoder.read(bytes)?;
        self.hash.write_all(&bytes[..n])?;
        if n == 0 {
            if self.hash.bytes != self.object.bytes || self.hash.id() != self.object.id { return Err(invalid("object integrity check failed")); }
            self.done = true;
        }
        Ok(n)
    }
}

struct CheckpointReader { dir: PathBuf, checkpoint: Checkpoint, next: usize, reader: Option<ObjectReader>, hash: Option<HashCount>, done: bool }
impl CheckpointReader {
    fn new(dir: &Path, checkpoint: &Checkpoint, schema: u32) -> io::Result<Self> {
        checkpoint.validate(schema)?;
        Ok(Self { dir: dir.into(), checkpoint: checkpoint.clone(), next: 0, reader: None, hash: (schema == 2).then(|| HashCount::new("easel-checkpoint/2", checkpoint.bytes())), done: false })
    }
}
impl Read for CheckpointReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() || self.done { return Ok(0); }
        loop {
            if let Some(reader) = &mut self.reader {
                let n = reader.read(bytes)?;
                if n != 0 {
                    if let Some(h) = &mut self.hash { h.write_all(&bytes[..n])?; }
                    return Ok(n);
                }
                self.reader = None;
            }
            let Some(object) = self.checkpoint.objects().get(self.next) else {
                if let Some(h) = &self.hash && (h.bytes != self.checkpoint.bytes() || h.id() != self.checkpoint.id()) {
                    return Err(invalid("checkpoint aggregate integrity check failed"));
                }
                self.done = true;
                return Ok(0);
            };
            let kind = match &self.checkpoint { Checkpoint::Single(_) => "easel-checkpoint/1", Checkpoint::Chunked(_) => "easel-checkpoint-chunk/2" };
            self.reader = Some(ObjectReader::new(&self.dir, object, kind)?);
            self.next += 1;
        }
    }
}

struct LimitedFile { file: File, remaining: u64 }
impl Write for LimitedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining { return Err(invalid("store disk budget exhausted")); }
        let n = self.file.write(bytes)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.file.flush() }
}

struct CheckedEncoder<'a> { encoder: zstd::stream::write::Encoder<'a, LimitedFile>, hash: HashCount }
impl Write for CheckedEncoder<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.encoder.write(bytes)?;
        self.hash.write_all(&bytes[..n])?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.encoder.flush() }
}

impl PaintingStore {
    pub fn runtime_identity() -> io::Result<String> { save::executable_sha256().map_err(io::Error::other) }

    pub fn budget(value: Option<&str>) -> io::Result<u64> {
        match value {
            None => Ok(DEFAULT_DISK_BYTES),
            Some(v) => v.parse::<u64>().ok().filter(|v| (1..=65536).contains(v)).map(|v| v << 20).ok_or_else(|| invalid("state disk budget must be 1–65536 MiB")),
        }
    }

    pub fn validate_source(&self, expected: &str) -> io::Result<()> {
        let (id, _) = self.current.as_ref().ok_or_else(|| invalid("no accepted source revision"))?;
        if root(&self.dir)?.as_ref() != Some(id) { return Err(invalid("current revision changed unexpectedly")); }
        let m = manifest(&self.dir, id)?;
        if m.source_sha256 != format!("{:x}", Sha256::digest(expected.as_bytes())) || m.source_bytes != expected.len() as u64 {
            return Err(invalid("source is not the committed revision's prefix"));
        }
        Ok(())
    }

    pub fn protect_output(&self, path: &Path) -> io::Result<()> { protect_output(&self.dir, path) }

    pub fn open(dir: PathBuf, budget: u64, runtime: String) -> io::Result<Self> {
        if !valid_id(&runtime) { return Err(invalid("runtime identity isn't SHA-256")); }
        let dir = crate::normalized_path(&dir)?;
        let existing = dir.ancestors().find(|p| p.exists()).ok_or_else(|| invalid("store has no existing ancestor"))?.to_path_buf();
        std::fs::create_dir_all(&dir)?;
        for name in ["objects", "revisions"] {
            let p = dir.join(name);
            std::fs::create_dir_all(&p)?;
            if std::fs::symlink_metadata(p)?.file_type().is_symlink() { return Err(invalid("store directories cannot be symlinks")); }
        }
        let writer = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("writer.lock"))?;
        writer.try_lock().map_err(|_| invalid("another writer owns the painting store"))?;
        let gate = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("readers.lock"))?;
        let _guard = GateGuard::lock(&gate)?;
        if !dir.join("CURRENT").exists() {
            if std::fs::read_dir(dir.join("objects"))?.next().is_some() || std::fs::read_dir(dir.join("revisions"))?.next().is_some() {
                return Err(invalid("painting store lost its current pointer; accepted objects will not be collected"));
            }
            let (pending, mut f) = temp(&dir)?;
            let res = (|| { f.write_all(b"none\n")?; f.sync_all()?; std::fs::rename(&pending, dir.join("CURRENT")) })();
            if res.is_err() { let _ = std::fs::remove_file(pending); }
            res?;
        }
        for anc in dir.ancestors() {
            sync_dir(anc)?;
            if anc == existing { break; }
        }
        let current = root(&dir)?.map(|id| manifest(&dir, &id).map(|m| (id, m))).transpose()?;
        if let Some((_, m)) = &current {
            verify_revision(&dir, m)?;
            if m.runtime_sha256 != runtime { return Err(invalid("recorded painter runtime differs; use the original runtime to continue")); }
        }
        drop(_guard);
        let store = Self { dir, _writer: writer, gate, current, budget, runtime, poisoned: false };
        {
            let _g = GateGuard::lock(&store.gate)?;
            store.prune()?;
            if store.disk_bytes()? > budget { return Err(invalid("painting store exceeds its disk budget")); }
        }
        Ok(store)
    }

    pub fn source(&self) -> io::Result<Option<String>> {
        self.current.as_ref().map(|(_, m)| verify_revision(&self.dir, m)).transpose()
    }

    pub fn publish(&mut self, session: &Session, source: &str) -> io::Result<()> {
        self.publish_observed(session, source, &mut |_| Ok(()))
    }

    fn publish_observed(&mut self, session: &Session, source: &str, step: &mut dyn FnMut(&str) -> io::Result<()>) -> io::Result<()> {
        if self.poisoned { return Err(invalid("store publication failed; reopen before retrying")); }
        if source.len() as u64 > MAX_SOURCE_BYTES { return Err(invalid("source exceeds its byte budget")); }
        if root(&self.dir)? != self.current.as_ref().map(|(id, _)| id.clone()) { return Err(invalid("current revision changed unexpectedly")); }
        // Verify only the previous source object here (not the entire previous checkpoint).
        if let Some((_, prev_m)) = &self.current && !source.starts_with(&verify_source(&self.dir, prev_m)?) {
            return Err(invalid("source would rewrite the accepted prefix"));
        }
        let source_object = Object { id: digest("easel-source/1", source.as_bytes()), bytes: source.len() as u64 };
        let schema = if session.st.borrow().tubes.engine >= 9 && !self.current.as_ref().is_some_and(|(_, m)| m.schema == 1 && m.source.id == source_object.id) { 2 } else { 1 };
        let (has_canvas, checkpoint) = if schema == 1 {
            let mut h = HashCount::new("easel-checkpoint/1", MAX_STATE_BYTES);
            let ok = save::write_to(session, source, &mut h)?;
            (ok, ok.then(|| Checkpoint::Single(Object { id: h.id(), bytes: h.bytes })))
        } else {
            let mut c = ChunkCounter::new();
            let ok = save::write_to(session, source, &mut c)?;
            (ok, ok.then(|| Checkpoint::Chunked(c.finish())))
        };
        if let Some(c) = &checkpoint { c.validate(schema)?; }
        if let Some((_, old)) = &self.current && old.source.id == source_object.id {
            if old.checkpoint.as_ref().map(Checkpoint::id) != checkpoint.as_ref().map(Checkpoint::id) { return Err(invalid("material changed without a journal transaction")); }
            return Ok(());
        }
        let st = session.st.borrow();
        let m = Manifest {
            schema, parent: self.current.as_ref().map(|(id, _)| id.clone()),
            source: source_object, source_sha256: format!("{:x}", Sha256::digest(source.as_bytes())), source_bytes: source.len() as u64,
            chunks: session.log.len(), checkpoint, state_schema: "easel-save-1".into(), runtime_sha256: self.runtime.clone(), renderer: "legacy-look-1".into(),
            engine: st.tubes.engine, pigment_box: st.tubes.name.into(), painting_width: st.width,
            window: st.canvas.as_ref().map(|c| { let f = c.window(); [f.w, f.h, f.x0, f.y0, f.full_w, f.full_h] }),
            um_per_px_bits: st.canvas.as_ref().map(|c| (c.px_mm() * 1000.0).to_bits()),
            renderable: has_canvas, finishable: has_canvas, resumable: false,
        };
        drop(st);
        let bytes = serde_json::to_vec(&m).map_err(|e| invalid(e.to_string()))?;
        if bytes.len() as u64 > if schema == 1 { MAX_MANIFEST_BYTES } else { MAX_CHUNKED_MANIFEST_BYTES } { return Err(invalid("manifest exceeds its byte budget")); }
        let mut required = zstd::zstd_safe::compress_bound(source.len()) as u64 + RESERVE_BYTES + if schema == 2 { bytes.len() as u64 } else { 0 };
        if let Some(c) = &m.checkpoint {
            for o in c.objects() {
                required = required.checked_add(zstd::zstd_safe::compress_bound(o.bytes as usize) as u64).ok_or_else(|| invalid("transaction byte budget overflow"))?;
            }
        }
        if self.disk_bytes()?.checked_add(required).is_none_or(|n| n > self.budget) { return Err(invalid("insufficient transaction space in the store disk budget")); }
        let result = (|| {
            self.write_object(&m.source, "easel-source/1", "source.synced", step, |w| w.write_all(source.as_bytes()))?;
            match &m.checkpoint {
                Some(Checkpoint::Single(o)) => self.write_object(o, "easel-checkpoint/1", "checkpoint.synced", step, |w| save::write_to(session, source, w).map(|_| ()))?,
                Some(Checkpoint::Chunked(c)) => self.write_chunks(c, step, |w| save::write_to(session, source, w).map(|_| ()))?,
                None => {}
            }
            sync_dir(&self.dir.join("objects"))?;
            step("objects.synced")?;
            let id = digest("easel-revision/1", &bytes);
            self.install(&self.dir.join("revisions").join(format!("{id}.json")), &bytes, "manifest.synced", step)?;
            sync_dir(&self.dir.join("revisions"))?;
            step("manifest.installed")?;
            let _guard = GateGuard::lock(&self.gate)?;
            if root(&self.dir)? != m.parent { return Err(invalid("current revision changed before publication")); }
            let (pending, mut f) = temp(&self.dir)?;
            let ptr = (|| {
                writeln!(f, "{id}")?; f.sync_all()?; step("pointer.synced")?;
                std::fs::rename(&pending, self.dir.join("CURRENT"))?;
                self.current = Some((id, m));
                step("pointer.installed")?;
                sync_dir(&self.dir)?;
                step("pointer.directory.synced")
            })();
            if ptr.is_err() { let _ = std::fs::remove_file(pending); }
            ptr?;
            if let Err(e) = self.prune() { eprintln!("state store: revision is committed but garbage collection was deferred: {e}"); }
            Ok(())
        })();
        if result.is_err() { self.poisoned = true; }
        result
    }

    fn write_chunks(&self, checkpoint: &ChunkedCheckpoint, step: &mut dyn FnMut(&str) -> io::Result<()>, write: impl FnOnce(&mut ChunkWriter<'_>) -> io::Result<()>) -> io::Result<()> {
        let mut next = 0;
        let mut write_chunk = |bytes: &[u8]| {
            let object = checkpoint.chunks.get(next).ok_or_else(|| invalid("state grew while its chunks were being written"))?;
            if object.bytes != bytes.len() as u64 || object.id != digest("easel-checkpoint-chunk/2", bytes) {
                return Err(invalid("state changed while its chunks were being written"));
            }
            self.write_object(object, "easel-checkpoint-chunk/2", "checkpoint.synced", step, |w| w.write_all(bytes))?;
            next += 1;
            Ok(())
        };
        let mut writer = ChunkWriter::new(&mut write_chunk);
        write(&mut writer)?;
        writer.finish()?;
        if next != checkpoint.chunks.len() { return Err(invalid("state shrank while its chunks were being written")); }
        Ok(())
    }

    fn write_object(&self, object: &Object, kind: &str, phase: &str, step: &mut dyn FnMut(&str) -> io::Result<()>, write: impl FnOnce(&mut CheckedEncoder<'_>) -> io::Result<()>) -> io::Result<()> {
        let path = object_path(&self.dir, &object.id);
        if path.exists() { verify_object(&self.dir, object, kind, object.bytes, false)?; return Ok(()); }
        let (pending, file) = temp(&self.dir.join("objects"))?;
        let result = (|| {
            let mut encoder = zstd::stream::write::Encoder::new(LimitedFile { file, remaining: zstd::zstd_safe::compress_bound(object.bytes as usize) as u64 }, 1)?;
            encoder.include_checksum(true)?;
            if object.bytes >= 1 << 20 { let _ = encoder.multithread(rayon::current_num_threads() as u32); }
            let mut writer = CheckedEncoder { encoder, hash: HashCount::new(kind, object.bytes) };
            write(&mut writer)?;
            if writer.hash.id() != object.id || writer.hash.bytes != object.bytes { return Err(invalid("state changed while its object was being written")); }
            let file = writer.encoder.finish()?.file;
            file.sync_all()?;
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o400))?;
            file.sync_all()?;
            step(phase)?;
            std::fs::rename(&pending, path)
        })();
        if result.is_err() { let _ = std::fs::remove_file(pending); }
        result
    }

    fn install(&self, path: &Path, bytes: &[u8], phase: &str, step: &mut dyn FnMut(&str) -> io::Result<()>) -> io::Result<()> {
        let (pending, mut file) = temp(path.parent().unwrap())?;
        let result = (|| {
            file.write_all(bytes)?; file.sync_all()?;
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o400))?;
            file.sync_all()?;
            step(phase)?;
            std::fs::rename(&pending, path)
        })();
        if result.is_err() { let _ = std::fs::remove_file(pending); }
        result
    }

    fn prune(&self) -> io::Result<()> {
        let (mut revisions, mut objects) = (BTreeSet::new(), BTreeSet::new());
        if let Some((id, m)) = &self.current {
            revisions.insert(format!("{id}.json"));
            let mut retained = vec![m.clone()];
            if let Some(parent) = &m.parent { revisions.insert(format!("{parent}.json")); retained.push(manifest(&self.dir, parent)?); }
            for m in retained {
                objects.insert(format!("{}.zst", m.source.id));
                if let Some(c) = m.checkpoint { for o in c.objects() { objects.insert(format!("{}.zst", o.id)); } }
            }
        }
        for (sub, retained, ext) in [("objects", objects, ".zst"), ("revisions", revisions, ".json")] {
            let dir = self.dir.join(sub);
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry.file_name().into_string().map_err(|_| invalid("unexpected store filename"))?;
                if !entry.file_type()?.is_file() { return Err(invalid("unexpected non-file in painting store")); }
                if name.starts_with(".pending-") || name.strip_suffix(ext).is_some_and(valid_id) && !retained.contains(&name) { std::fs::remove_file(entry.path())?; }
                else if !retained.contains(&name) { return Err(invalid("unexpected file in painting store")); }
            }
            sync_dir(&dir)?;
        }
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(|s| s.starts_with(".pending-")) && entry.file_type()?.is_file() { std::fs::remove_file(entry.path())?; }
        }
        sync_dir(&self.dir)
    }

    pub fn disk_bytes(&self) -> io::Result<u64> {
        let mut total = 0u64;
        for dir in [&self.dir, &self.dir.join("objects"), &self.dir.join("revisions")] {
            for entry in std::fs::read_dir(dir)? {
                let meta = entry?.metadata()?;
                if meta.is_file() { total = total.checked_add(meta.len()).ok_or_else(|| invalid("disk byte counter overflow"))?; }
            }
        }
        Ok(total)
    }
}

impl ReadRevision {
    pub fn protect_output(&self, path: &Path) -> io::Result<()> { protect_output(&self.dir, path) }
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        let gate = File::open(dir.join("readers.lock"))?;
        gate.lock_shared()?;
        let id = root(&dir)?.ok_or_else(|| invalid("painting store has no committed revision"))?;
        let manifest = manifest(&dir, &id)?;
        let source = verify_revision(&dir, &manifest)?;
        Ok(Self { dir, _gate: gate, id, manifest, source })
    }
    pub fn checkpoint(&self) -> io::Result<impl Read + '_> {
        let c = self.manifest.checkpoint.as_ref().ok_or_else(|| invalid("committed revision has no canvas yet"))?;
        CheckpointReader::new(&self.dir, c, self.manifest.schema)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_store(dir: &Path) -> PaintingStore { PaintingStore::open(dir.into(), DEFAULT_DISK_BYTES, "a".repeat(64)).unwrap() }
    fn session(engine: u32) -> Session {
        let mut s = Session::replay_with(16, crate::session::box_for(Some(&format!("--@ engine {engine}\n"))).unwrap()).unwrap();
        s.run(r#"canvas{size=100,aspect=1,linen=16,ground={{pile={{"lead white",1}},um=50,apply="knife"}}}"#).unwrap();
        s
    }
    fn specimen(w: &mut impl Write) -> io::Result<()> {
        for v in [17u8, 34] { let blk = [v; 65536]; for _ in 0..CHECKPOINT_CHUNK_BYTES / blk.len() as u64 { w.write_all(&blk)?; } }
        w.write_all(&[51; 13])
    }
    fn check_stream(dir: &Path, c: &ChunkedCheckpoint) -> io::Result<u64> {
        io::copy(&mut CheckpointReader::new(dir, &Checkpoint::Chunked(c.clone()), 2)?, &mut io::sink())
    }

    #[test]
    fn chunked_checkpoint_validates_counts_lengths_and_schema_limits() {
        let mut counter = ChunkCounter::new();
        let blk = [0u8; 65536];
        for _ in 0..MAX_STATE_BYTES / blk.len() as u64 { counter.write_all(&blk).unwrap(); }
        counter.write_all(b"beyond").unwrap();
        let c = counter.finish();
        assert_eq!((c.bytes, c.chunks.len(), c.chunks.last().unwrap().bytes), (MAX_STATE_BYTES + 6, 65, 6));
        Checkpoint::Chunked(c).validate(2).unwrap();

        let maximum = ChunkedCheckpoint { id: "b".repeat(64), bytes: MAX_CHUNKED_STATE_BYTES, chunks: vec![Object { id: "a".repeat(64), bytes: CHECKPOINT_CHUNK_BYTES }; MAX_CHECKPOINT_CHUNKS] };
        Checkpoint::Chunked(maximum.clone()).validate(2).unwrap();
        assert!(serde_json::to_vec(&maximum).unwrap().len() < MAX_CHUNKED_MANIFEST_BYTES as usize - 4096);
        for change in 0..7 {
            let mut bad = maximum.clone();
            match change { 0 => bad.bytes += 1, 1 => bad.chunks.push(bad.chunks[0].clone()), 2 => { bad.chunks.pop(); } 3 => bad.chunks[0].bytes -= 1, 4 => bad.chunks.last_mut().unwrap().bytes = 0, 5 => bad.chunks[0].id = "../escape".into(), _ => bad.bytes = 0 }
            assert!(Checkpoint::Chunked(bad).validate(2).is_err());
        }
        assert!(Checkpoint::Chunked(maximum).validate(1).is_err());
        assert!(Checkpoint::Single(Object { id: "c".repeat(64), bytes: MAX_STATE_BYTES }).validate(2).is_err());
    }

    #[test]
    fn chunked_checkpoint_stream_rejects_corruption_reordering_and_changed_writes() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        let mut counter = ChunkCounter::new();
        specimen(&mut counter).unwrap();
        let cp = counter.finish();
        let mut synced = 0;
        assert!(store.write_chunks(&cp, &mut |_| { synced += 1; if synced == 2 { Err(io::Error::other("injected")) } else { Ok(()) } }, |w| specimen(w)).is_err());
        drop(store);
        let store = open_store(dir.path());
        assert_eq!(std::fs::read_dir(dir.path().join("objects")).unwrap().count(), 0);
        store.write_chunks(&cp, &mut |_| Ok(()), |w| specimen(w)).unwrap();
        assert_eq!(check_stream(dir.path(), &cp).unwrap(), cp.bytes);
        let mut reordered = cp.clone(); reordered.chunks.swap(0, 1);
        assert!(check_stream(dir.path(), &reordered).is_err());
        let last = object_path(dir.path(), &cp.chunks.last().unwrap().id);
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&last, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&last, zstd::stream::encode_all(&[52u8; 13][..], 1).unwrap()).unwrap();
        assert!(check_stream(dir.path(), &cp).is_err());
    }

    #[test]
    fn store_preserves_schema_one_and_streams_schema_two_saves() {
        for engine in [8, 9] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = open_store(dir.path());
            let s = session(engine);
            let source = s.program("test");
            store.publish(&s, &source).unwrap();
            let id = store.current.as_ref().unwrap().0.clone();
            assert_eq!(store.current.as_ref().unwrap().1.schema, if engine == 8 { 1 } else { 2 });
            store.publish(&s, &source).unwrap();
            assert_eq!(store.current.as_ref().unwrap().0, id);
            drop(store);
            let rev = ReadRevision::open(dir.path().into()).unwrap();
            let restored = save::read_from(rev.checkpoint().unwrap(), dir.path()).unwrap();
            assert_eq!((restored.log_fnv, restored.chunks), (save::fnv1a(source.as_bytes()), s.log.len()));
            let out = tempfile::tempdir().unwrap();
            let png = out.path().join("state.png");
            crate::render_state(&[dir.path().display().to_string(), png.display().to_string(), "--mode".into(), "color".into(), "--look".into()]).unwrap();
            assert!(std::fs::read(png).unwrap().starts_with(b"\x89PNG"));
            #[cfg(feature = "render-snapshot")]
            {
                let view = out.path().join("state.view");
                crate::optical::export(&[dir.path().display().to_string(), view.display().to_string()]).unwrap();
                assert!(view.exists());
            }
        }
    }

    #[test]
    fn schema_one_engine_nine_and_atomic_publication() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open_store(dir.path());
        let mut s = session(9);
        let source = s.program("test");
        store.publish(&s, &source).unwrap();
        let mut legacy = store.current.as_ref().unwrap().1.clone();
        let mut raw = Vec::new();
        save::write_to(&s, &source, &mut raw).unwrap();
        let obj = Object { id: digest("easel-checkpoint/1", &raw), bytes: raw.len() as u64 };
        store.write_object(&obj, "easel-checkpoint/1", "checkpoint.synced", &mut |_| Ok(()), |w| w.write_all(&raw)).unwrap();
        legacy.schema = 1; legacy.checkpoint = Some(Checkpoint::Single(obj));
        let bytes = serde_json::to_vec(&legacy).unwrap();
        let id = digest("easel-revision/1", &bytes);
        store.install(&dir.path().join("revisions").join(format!("{id}.json")), &bytes, "manifest.synced", &mut |_| Ok(())).unwrap();
        std::fs::write(dir.path().join("CURRENT"), format!("{id}\n")).unwrap();
        drop(store);
        assert_eq!(ReadRevision::open(dir.path().into()).unwrap().manifest.schema, 1);
        let mut store = open_store(dir.path());
        store.publish(&s, &source).unwrap();
        assert_eq!(store.current.as_ref().unwrap().0, id);
        s.run("wait(1)").unwrap();
        store.publish(&s, &s.program("test")).unwrap();
        assert_eq!((store.current.as_ref().unwrap().1.schema, store.current.as_ref().unwrap().1.parent.as_deref()), (2, Some(id.as_str())));

        for phase in ["source.synced", "checkpoint.synced", "manifest.installed", "pointer.synced", "pointer.installed"] {
            let d = tempfile::tempdir().unwrap();
            let mut st = open_store(d.path());
            let mut ss = session(9);
            let old = ss.program("test");
            st.publish(&ss, &old).unwrap();
            ss.run("wait(1)").unwrap();
            let new = ss.program("test");
            assert!(st.publish_observed(&ss, &new, &mut |step| if step == phase { Err(io::Error::other("boom")) } else { Ok(()) }).is_err());
            drop(st);
            let st = open_store(d.path());
            let want = if phase == "pointer.installed" { &new } else { &old };
            assert_eq!(st.source().unwrap().as_ref(), Some(want));
        }
    }
}
