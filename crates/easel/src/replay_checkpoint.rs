//! Resumable replay and live-session checkpoints with effect-trace recording and playback.

use crate::api::S;
use crate::session::Session;
use bincode::Options;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const MAGIC: &[u8; 8] = b"EASLRP04";

#[derive(Serialize, Deserialize)]
struct State {
    seed: u64, calls: u64, chunk: u64, clock: f64, clock0: f64, rng: u64,
    hand: crate::time::Hand, board: crate::board::Board, out: String,
    brushes: Vec<paint::Held>, knives: Vec<paint::Knife>, rags: Vec<paint::rag::Rag>,
}

impl State {
    fn capture(st: &S) -> Self {
        let mut s = st.borrow_mut();
        Self {
            seed: s.seed, calls: s.calls, chunk: s.chunk, clock: s.clock, clock0: s.clock0,
            rng: s.rng.state(), hand: s.hand.clone(), board: s.board.clone(), out: s.out.clone(),
            brushes: s.live_brushes().iter().map(|b| b.borrow().clone()).collect(),
            knives: s.live_knives().iter().map(|b| b.borrow().clone()).collect(),
            rags: s.live_rags().iter().map(|b| b.borrow().clone()).collect(),
        }
    }
    fn apply(self, st: &S) -> Result<(), String> {
        let mut s = st.borrow_mut();
        let (brushes, knives, rags) = (s.live_brushes(), s.live_knives(), s.live_rags());
        if (brushes.len(), knives.len(), rags.len()) != (self.brushes.len(), self.knives.len(), self.rags.len()) {
            return Err("replay checkpoint: tool registry differs; refusing reconstruction".into());
        }
        for (b, v) in brushes.iter().zip(self.brushes) { *b.borrow_mut() = v.with_engine(s.tubes.engine); }
        for (b, v) in knives.iter().zip(self.knives) { *b.borrow_mut() = v; }
        for (b, v) in rags.iter().zip(self.rags) { *b.borrow_mut() = v; }
        s.seed = self.seed; s.calls = self.calls; s.chunk = self.chunk;
        s.clock = self.clock; s.clock0 = self.clock0; s.rng = paint::Rng::from_state(self.rng);
        s.hand = self.hand; s.board = self.board; s.out = self.out;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Event { tag: String, result_type: String, before: Option<[u8; 32]>, state: Option<State>, outcome: Outcome }

#[derive(Serialize, Deserialize)]
enum Outcome { Value(Vec<u8>), RuntimeError(String) }

#[derive(Default)]
struct Events { file: Option<RefCell<std::fs::File>>, len: usize, end: u64, cursor: u64 }

impl Events {
    fn len(&self) -> usize { self.len }
    fn push(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        if self.file.is_none() { self.file = Some(RefCell::new(tempfile::tempfile().map_err(|e| e.to_string())?)); }
        let file = self.file.as_mut().unwrap().get_mut();
        file.seek(SeekFrom::Start(self.end)).map_err(|e| e.to_string())?;
        file.write_all(&(bytes.len() as u64).to_le_bytes()).and_then(|_| file.write_all(&bytes)).map_err(|e| e.to_string())?;
        self.end = file.stream_position().map_err(|e| e.to_string())?;
        self.len += 1;
        Ok(())
    }
    fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.cursor == self.end { return Ok(None); }
        let file = self.file.as_mut().unwrap().get_mut();
        file.seek(SeekFrom::Start(self.cursor)).map_err(|e| e.to_string())?;
        let bytes = Self::read(file)?;
        self.cursor = file.stream_position().map_err(|e| e.to_string())?;
        Ok(Some(bytes))
    }
    fn read(file: &mut impl Read) -> Result<Vec<u8>, String> {
        let mut len = [0; 8];
        file.read_exact(&mut len).map_err(|e| e.to_string())?;
        let len = u64::from_le_bytes(len);
        if len > 4 << 30 { return Err("replay checkpoint: oversized effect event".into()); }
        let mut bytes = vec![0; len as usize];
        file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }
    fn truncate(&mut self, len: usize, end: u64, cursor: u64) -> Result<(), String> {
        if let Some(file) = &self.file { file.borrow_mut().set_len(end).map_err(|e| e.to_string())?; }
        (self.len, self.end, self.cursor) = (len, end, cursor);
        Ok(())
    }
}

impl Serialize for Events {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeSeq};
        let mut seq = s.serialize_seq(Some(self.len))?;
        if let Some(file) = &self.file {
            let mut f = file.borrow_mut();
            f.seek(SeekFrom::Start(0)).map_err(S::Error::custom)?;
            let mut r = BufReader::with_capacity(64 << 10, &mut *f);
            for _ in 0..self.len { seq.serialize_element(&Self::read(&mut r).map_err(S::Error::custom)?)?; }
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Events {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Events;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("replay effect events") }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Events, A::Error> {
                use serde::de::Error;
                let mut events = Events::default();
                while let Some(b) = seq.next_element::<Vec<u8>>()? { events.push(b).map_err(A::Error::custom)?; }
                Ok(events)
            }
        }
        d.deserialize_seq(V)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum TraceMode { #[default] Disabled, Recording, Playback, Nested }

#[derive(Default)]
struct Trace {
    mode: TraceMode,
    events: Events,
    at: usize,
    failure: Option<String>,
    brushes: Vec<Rc<RefCell<paint::Held>>>,
    knives: Vec<Rc<RefCell<paint::Knife>>>,
    rags: Vec<Rc<RefCell<paint::rag::Rag>>>,
}

thread_local! { static TRACE: RefCell<Trace> = RefCell::new(Trace::default()); }

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    bincode::serialize(value).map_err(|e| format!("replay checkpoint encoding: {e}"))
}
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    bincode::DefaultOptions::new().with_fixint_encoding().with_limit(4 << 30)
        .reject_trailing_bytes().deserialize(bytes).map_err(|e| format!("replay checkpoint decoding: {e}"))
}
fn failed(message: String) -> mlua::Error {
    TRACE.with(|t| { t.borrow_mut().failure.get_or_insert(message.clone()); });
    mlua::Error::runtime(message)
}

pub fn check() -> mlua::Result<()> {
    TRACE.with(|t| t.borrow().failure.as_ref().map_or(Ok(()), |e| Err(mlua::Error::runtime(e.clone()))))
}
pub fn chunk_end() {
    TRACE.with(|t| { let mut t = t.borrow_mut(); t.brushes.clear(); t.knives.clear(); t.rags.clear(); });
}
pub fn hold_tools(st: &S) {
    TRACE.with(|t| {
        let mut t = t.borrow_mut();
        if t.mode == TraceMode::Disabled { return; }
        let mut s = st.borrow_mut();
        t.brushes = s.live_brushes(); t.knives = s.live_knives(); t.rags = s.live_rags();
    });
}

pub struct Mark { events: usize, end: u64, cursor: u64, at: usize, failure: Option<String> }

pub fn mark() -> Mark {
    TRACE.with(|t| { let t = t.borrow(); Mark { events: t.events.len(), end: t.events.end, cursor: t.events.cursor, at: t.at, failure: t.failure.clone() } })
}
pub fn rollback(mark: Mark) {
    TRACE.with(|t| {
        let mut t = t.borrow_mut();
        let failure = t.events.truncate(mark.events, mark.end, mark.cursor).err();
        t.at = mark.at;
        t.failure = failure.or(mark.failure);
    });
}

pub fn effect<R: Serialize + DeserializeOwned>(st: &S, tag: &str, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> { invoke(Some(st), tag, f) }
pub fn read<R: Serialize + DeserializeOwned>(tag: &str, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> { invoke(None, tag, f) }

fn invoke<R: Serialize + DeserializeOwned>(st: Option<&S>, tag: &str, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> {
    let mode = TRACE.with(|t| t.borrow().mode);
    if matches!(mode, TraceMode::Disabled | TraceMode::Nested) { return f(); }
    check()?;
    let before = st.map(|s| encode(&State::capture(s)).map(|b| Sha256::digest(b).into())).transpose().map_err(failed)?;
    if mode == TraceMode::Playback {
        let event = TRACE.with(|t| -> Result<Event, String> {
            let mut t = t.borrow_mut();
            let bytes = t.events.next()?.ok_or_else(|| "replay checkpoint: exhausted effect trace".to_string())?;
            let raw = zstd::stream::decode_all(bytes.as_slice()).map_err(|e| format!("replay checkpoint trace: {e}"))?;
            let event: Event = decode(&raw)?;
            t.at += 1;
            Ok(event)
        }).map_err(failed)?;
        if event.tag != tag || event.result_type != std::any::type_name::<R>() || event.before != before {
            return Err(failed(format!("replay checkpoint: effect {} ({tag}) differs; refusing reconstruction", TRACE.with(|t| t.borrow().at))));
        }
        if let (Some(s), Some(state)) = (st, event.state) { state.apply(s).map_err(failed)?; }
        return match event.outcome {
            Outcome::Value(v) => decode(&v).map_err(failed),
            Outcome::RuntimeError(m) => Err(mlua::Error::RuntimeError(m)),
        };
    }
    struct Restore(TraceMode);
    impl Drop for Restore { fn drop(&mut self) { TRACE.with(|t| t.borrow_mut().mode = self.0); } }
    TRACE.with(|t| t.borrow_mut().mode = TraceMode::Nested);
    let _guard = Restore(mode);
    let value = f();
    drop(_guard);
    let outcome = match &value {
        Ok(v) => Outcome::Value(encode(v).map_err(failed)?),
        Err(mlua::Error::RuntimeError(m)) => Outcome::RuntimeError(m.clone()),
        Err(e) => { let _ = failed(format!("replay checkpoint: an engine effect failed ({tag}): {e}; refusing an incomplete trace")); return value; }
    };
    let event = Event { tag: tag.into(), result_type: std::any::type_name::<R>().into(), before, state: st.map(State::capture), outcome };
    let bytes = zstd::stream::encode_all(encode(&event).map_err(failed)?.as_slice(), 1).map_err(|e| failed(e.to_string()))?;
    TRACE.with(|t| t.borrow_mut().events.push(bytes)).map_err(failed)?;
    value
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(crate) struct Identity {
    build: [u8; 32],
    source: [u8; 32],
    width: usize,
    environment: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Identity {
    fn new(source: &str, width: usize) -> Result<Self, String> {
        use std::os::unix::ffi::OsStrExt;
        let hex = crate::save::executable_sha256()?;
        let mut build = [0u8; 32];
        for (i, b) in build.iter_mut().enumerate() { *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap(); }
        let mut env: Vec<_> = std::env::vars_os()
            .filter(|(k, _)| k.as_bytes().starts_with(b"PAINT_") || matches!(k.as_bytes(), b"EASEL_BOX" | b"EASEL_WIDTH"))
            .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec())).collect();
        env.sort();
        Ok(Self { build, source: Sha256::digest(source.as_bytes()).into(), width, environment: env })
    }
}

#[derive(Serialize, Deserialize)]
struct Saved { identity: Identity, done: usize, events: Events, state: State, digests: Option<Vec<String>> }

pub(crate) fn atomic(path: &Path, f: impl FnOnce(&mut std::fs::File) -> Result<(), String>) -> Result<(), String> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut opened = None;
    for serial in 0..128 {
        let mut part = path.as_os_str().to_os_string();
        part.push(format!(".{}-{serial}.part", std::process::id()));
        let part = PathBuf::from(part);
        match std::fs::OpenOptions::new().create_new(true).write(true).read(true).open(&part) {
            Ok(file) => { opened = Some((part, file)); break; }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", part.display())),
        }
    }
    let (part, mut file) = opened.ok_or_else(|| format!("{}: no exclusive temporary filename available", path.display()))?;
    let result = (|| {
        f(&mut file)?;
        file.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&part, path).map_err(|e| e.to_string())?;
        std::fs::File::open(dir).and_then(|f| f.sync_all()).map_err(|e| e.to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&part); }
    result.map_err(|e| format!("{}: {e}", path.display()))
}

struct HashWriter<W> { inner: W, hash: Sha256, written: u64 }
impl<W: Write> Write for HashWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hash.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> { self.inner.flush() }
}

fn write_checkpoint(path: &Path, s: &Session, identity: &Identity, done: usize, digests: &Option<Vec<String>>, elapsed: f64) -> Result<(), String> {
    let started = Instant::now();
    check().map_err(|e| e.to_string())?;
    let state = State::capture(&s.st);
    let mut bytes = 0u64;
    atomic(path, |f| {
        f.write_all(MAGIC).and_then(|_| f.write_all(&[0; 32])).map_err(|e| e.to_string())?;
        let mut hw = HashWriter { inner: &mut *f, hash: Sha256::new(), written: 0 };
        hw.write_all(&elapsed.to_le_bytes()).map_err(|e| e.to_string())?;
        {
            let mut writer = zstd::stream::write::Encoder::new(&mut hw, 1).map_err(|e| e.to_string())?;
            let _ = writer.multithread(rayon::current_num_threads() as u32);
            writer.write_all(&paint::mixer::film_identity().to_le_bytes()).map_err(|e| e.to_string())?;
            TRACE.with(|t| {
                #[derive(Serialize)]
                struct SavedRef<'a> { identity: &'a Identity, done: usize, events: &'a Events, state: &'a State, digests: &'a Option<Vec<String>> }
                bincode::serialize_into(&mut writer, &SavedRef { identity, done, events: &t.borrow().events, state: &state, digests }).map_err(|e| e.to_string())
            })?;
            bincode::serialize_into(&mut writer, &s.canvas().is_some()).map_err(|e| e.to_string())?;
            if let Some(c) = s.canvas() { c.write_state(&mut writer, "").map_err(|e| e.to_string())?; }
            writer.finish().map_err(|e| e.to_string())?;
        }
        bytes = 40 + hw.written;
        let digest: [u8; 32] = hw.hash.finalize().into();
        f.seek(SeekFrom::Start(8)).and_then(|_| f.write_all(&digest)).map_err(|e| e.to_string())
    })?;
    eprintln!("replay checkpoint {}: {done} chunks, {bytes} bytes, {:.3}s write", path.display(), started.elapsed().as_secs_f64());
    Ok(())
}

fn reconstruct(s: &mut Session, chunks: &[String], saved: &mut Saved, canvas: Option<paint::Canvas>, progress: &dyn Fn(usize, usize)) -> Result<(), String> {
    TRACE.with(|t| *t.borrow_mut() = Trace { mode: TraceMode::Playback, events: std::mem::take(&mut saved.events), ..Trace::default() });
    for (i, chunk) in chunks.iter().take(saved.done).enumerate() {
        s.run(chunk).map_err(|e| format!("replay checkpoint: prefix chunk {} failed: {e}", i + 1))?;
        progress(i + 1, chunks.len());
    }
    check().map_err(|e| e.to_string())?;
    let complete = TRACE.with(|t| { let t = t.borrow(); t.at == t.events.len() });
    if !complete || encode(&State::capture(&s.st))? != encode(&saved.state)? {
        return Err("replay checkpoint: incomplete or divergent reconstructed state".into());
    }
    if s.canvas().is_some() != canvas.is_some() { return Err("replay checkpoint: reconstructed canvas differs".into()); }
    s.st.borrow_mut().canvas = canvas;
    TRACE.with(|t| t.borrow_mut().mode = TraceMode::Recording);
    Ok(())
}

fn source_prefix(source: &str, done: usize) -> Result<String, String> {
    let chunks = crate::session::parse_program(source);
    if done == 0 || done > chunks.len() { return Err("replay checkpoint: invalid chunk cursor".into()); }
    let head: String = source.split_inclusive('\n').take_while(|l| !l.trim_start().starts_with(crate::session::MARK)).collect();
    let mut prefix = format!("{}\n", head.trim_end());
    for (i, chunk) in chunks.iter().take(done).enumerate() {
        prefix.push_str(&format!("\n{} {}\n{chunk}\n", crate::session::MARK, i + 1));
    }
    Ok(prefix)
}

pub struct Live { trace: Trace, identity: Result<Identity, String>, done: usize, written: Instant }

impl Live {
    pub fn new() -> Self {
        static ID: std::sync::OnceLock<Result<Identity, String>> = std::sync::OnceLock::new();
        Self { trace: Trace { mode: TraceMode::Recording, ..Trace::default() }, identity: ID.get_or_init(|| Identity::new("", 0)).clone(), done: 0, written: Instant::now() }
    }
    pub(crate) fn identity(&self, source: &str, width: usize) -> Result<Identity, String> {
        let mut id = self.identity.clone()?;
        id.source = Sha256::digest(source.as_bytes()).into();
        id.width = width;
        Ok(id)
    }
    pub fn with<R>(&mut self, f: impl FnOnce() -> R) -> R {
        struct Active<'a>(&'a mut Trace);
        impl Drop for Active<'_> { fn drop(&mut self) { TRACE.with(|t| std::mem::swap(&mut *t.borrow_mut(), self.0)); } }
        TRACE.with(|t| std::mem::swap(&mut *t.borrow_mut(), &mut self.trace));
        let _active = Active(&mut self.trace);
        f()
    }
    pub fn resume(&mut self, path: &Path, source: &str, width: usize, s: &mut Session, chunks: &[String], name: &str, progress: &dyn Fn(usize, usize)) -> Result<usize, String> {
        let started = Instant::now();
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound { format!("replay checkpoint {}: no checkpoint found; refusing resume", path.display()) }
            else { format!("replay checkpoint {}: {e}; refusing resume", path.display()) }
        })?;
        let (mut saved, canvas, elapsed) = load(path)?;
        if saved.done == 0 || saved.done > chunks.len() || !elapsed.is_finite() || elapsed < 0.0 {
            return Err("replay checkpoint: invalid chunk cursor or elapsed time".into());
        }
        if saved.identity != self.identity(&source_prefix(source, saved.done)?, width)? {
            return Err("replay checkpoint: source prefix, executable, width or engine environment differs; refusing resume".into());
        }
        self.with(|| -> Result<(), String> {
            reconstruct(s, chunks, &mut saved, canvas, progress)?;
            if <[u8; 32]>::from(Sha256::digest(s.program(name).as_bytes())) != saved.identity.source {
                return Err("replay checkpoint: reconstructed source prefix differs; refusing resume".into());
            }
            Ok(())
        })?;
        self.done = saved.done;
        self.written = Instant::now() - modified.elapsed().unwrap_or_default().min(Duration::from_secs(900));
        eprintln!("reconstructed {} chunks from {} in {:.3}s", saved.done, path.display(), started.elapsed().as_secs_f64());
        Ok(saved.done)
    }
    pub fn completed(&mut self, path: &Path, s: &Session, source: &str, width: usize) -> Result<(), String> {
        let done = s.log.len();
        if done == 0 || (self.done != 0 && done.saturating_sub(self.done) < 10 && self.written.elapsed() < Duration::from_secs(900)) { return Ok(()); }
        let id = self.identity(source, width)?;
        self.with(|| write_checkpoint(path, s, &id, done, &None, 0.0))?;
        self.done = done;
        self.written = Instant::now();
        Ok(())
    }
}

pub struct Batch {
    checkpoint: Option<PathBuf>, at: Option<Vec<usize>>, progress: PathBuf, identity: Option<Identity>,
    pub done: usize, total: usize, until: usize, minutes: Option<f64>,
    elapsed_before: f64, started: Instant, pub digests: Option<Vec<String>>,
}

impl Drop for Batch { fn drop(&mut self) { TRACE.with(|t| *t.borrow_mut() = Trace::default()); } }

impl Batch {
    pub fn open(args: &[String], source: &str, width: usize, s: &mut Session, chunks: &[String], out: &Path) -> Result<Self, String> {
        let checkpoint = crate::flag(args, "--replay-checkpoint").map(PathBuf::from);
        let required = args.iter().any(|a| a == "--require-replay-checkpoint");
        if required && checkpoint.is_none() { return Err("--require-replay-checkpoint requires --replay-checkpoint".into()); }
        let until = crate::flag(args, "--until-chunk").map(|n| n.parse::<usize>().map_err(|_| "--until-chunk needs a positive chunk number".to_string())).transpose()?.unwrap_or(chunks.len());
        if until == 0 || until > chunks.len() { return Err(format!("--until-chunk must be in 1..={}", chunks.len())); }
        let minutes = crate::flag(args, "--for-minutes").map(|v| v.parse::<f64>().map_err(|_| "--for-minutes needs a positive duration".to_string())).transpose()?;
        if minutes.is_some_and(|m| !m.is_finite() || m <= 0.0) { return Err("--for-minutes needs a positive finite duration".into()); }
        if checkpoint.is_none() && (until < chunks.len() || minutes.is_some()) { return Err("batch limits require --replay-checkpoint".into()); }
        let at = crate::flag(args, "--checkpoint-at").map(|v| v.split(',').map(|n| n.trim().parse::<usize>().ok().filter(|n| (1..=chunks.len()).contains(n)).ok_or_else(|| format!("--checkpoint-at needs chunk numbers in 1..={}, comma-separated", chunks.len()))).collect::<Result<Vec<_>, _>>()).transpose()?;
        if at.is_some() && checkpoint.is_none() { return Err("--checkpoint-at requires --replay-checkpoint".into()); }
        let progress = checkpoint.as_deref().unwrap_or(out).with_extension("replay-progress.json");
        let identity = (checkpoint.is_some() || crate::flag(args, "--frames-every").is_some()).then(|| Identity::new(source, width)).transpose()?;
        let mut batch = Self { checkpoint, at, progress, identity, done: 0, total: chunks.len(), until, minutes, elapsed_before: 0.0, started: Instant::now(), digests: crate::flag(args, "--state-digest").map(|_| Vec::new()) };
        if let Some(path) = batch.checkpoint.as_ref().filter(|p| required || p.exists()) {
            let (mut saved, canvas, elapsed_secs) = load(path)?;
            if saved.done == 0 || saved.done > chunks.len() || saved.done > until || !elapsed_secs.is_finite() || elapsed_secs < 0.0 {
                return Err("replay checkpoint: invalid chunk cursor or elapsed time".into());
            }
            if Some(&saved.identity) != batch.identity.as_ref() {
                let mut prefix = batch.identity.as_ref().unwrap().clone();
                prefix.source = Sha256::digest(source_prefix(source, saved.done)?.as_bytes()).into();
                if !required || saved.identity != prefix {
                    return Err("replay checkpoint: source, executable, width or engine environment differs; refusing resume".into());
                }
            }
            if saved.digests.is_some() != batch.digests.is_some() || saved.digests.as_ref().is_some_and(|d| d.len() != saved.done) {
                return Err("replay checkpoint: --state-digest must be kept consistently across batches".into());
            }
            reconstruct(s, chunks, &mut saved, canvas, &|_, _| {})?;
            (batch.done, batch.elapsed_before, batch.digests) = (saved.done, elapsed_secs, saved.digests);
            eprintln!("reconstructed {} chunks from {}", batch.done, path.display());
        } else if batch.checkpoint.is_some() {
            TRACE.with(|t| *t.borrow_mut() = Trace { mode: TraceMode::Recording, ..Trace::default() });
        }
        Ok(batch)
    }

    pub fn begin(&self) -> Result<(), String> {
        self.publish(if self.done == self.total { "complete" } else if self.stopped() { "paused" } else { "running" }, self.done.checked_add(1).filter(|n| *n <= self.total && !self.stopped()))
    }
    pub(crate) fn identity(&self) -> &Identity { self.identity.as_ref().unwrap() }
    fn elapsed(&self) -> f64 { self.elapsed_before + self.started.elapsed().as_secs_f64() }
    pub fn begin_chunk(&self, n: usize) -> Result<(), String> { self.publish("running", Some(n)) }
    pub fn stopped(&self) -> bool { self.done >= self.until || self.done == self.total }

    pub fn completed(&mut self, s: &Session, done: usize) -> Result<bool, String> {
        self.done = done;
        if let Some(path) = &self.checkpoint && self.at.as_ref().is_none_or(|at| at.contains(&done)) {
            write_checkpoint(path, s, self.identity.as_ref().unwrap(), done, &self.digests, self.elapsed())?;
        }
        let stop = done >= self.until || self.minutes.is_some_and(|m| self.started.elapsed().as_secs_f64() >= m * 60.0);
        self.publish(if done == self.total { "complete" } else if stop { "paused" } else { "running" }, (done < self.total && !stop).then_some(done + 1))?;
        Ok(stop)
    }

    fn publish(&self, status: &str, current_chunk: Option<usize>) -> Result<(), String> {
        let elapsed = self.elapsed();
        let rate = (elapsed > 0.0 && self.done > 0).then(|| self.done as f64 / elapsed);
        let eta = rate.map(|r| (self.total - self.done) as f64 / r);
        let value = serde_json::json!({ "version": 1, "status": status, "chunks_done": self.done, "chunks_total": self.total, "current_chunk": current_chunk, "elapsed_secs": elapsed, "chunks_per_second": rate, "eta_secs": eta });
        atomic(&self.progress, |f| serde_json::to_writer(f, &value).map_err(|e| e.to_string()))?;
        eprintln!("replay {status}: {}/{} chunks, current {}, {:.1}s elapsed, {} chunks/s, ETA {}s", self.done, self.total, current_chunk.map_or_else(|| "-".into(), |n| n.to_string()), elapsed, rate.map_or_else(|| "-".into(), |r| format!("{r:.4}")), eta.map_or_else(|| "-".into(), |e| format!("{e:.0}")));
        Ok(())
    }
}

fn hash_reader(reader: &mut impl Read) -> Result<[u8; 32], String> {
    let (mut hash, mut buf) = (Sha256::new(), [0; 64 << 10]);
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().into())
}

fn read_saved(reader: &mut impl Read, limit: u64) -> Result<Saved, String> {
    let opts = bincode::DefaultOptions::new().with_fixint_encoding().with_limit(limit);
    let identity = opts.deserialize_from(&mut *reader).map_err(|e| e.to_string())?;
    let done = opts.deserialize_from(&mut *reader).map_err(|e| e.to_string())?;
    let count: usize = opts.deserialize_from(&mut *reader).map_err(|e| e.to_string())?;
    let mut events = Events::default();
    for _ in 0..count { events.push(opts.deserialize_from(&mut *reader).map_err(|e| e.to_string())?)?; }
    let state = opts.deserialize_from(&mut *reader).map_err(|e| e.to_string())?;
    let digests = opts.deserialize_from(reader).map_err(|e| e.to_string())?;
    Ok(Saved { identity, done, events, state, digests })
}

fn load(path: &Path) -> Result<(Saved, Option<paint::Canvas>, f64), String> {
    (|| {
        let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let (mut magic, mut digest) = ([0; 8], [0; 32]);
        f.read_exact(&mut magic).and_then(|_| f.read_exact(&mut digest)).map_err(|e| e.to_string())?;
        if matches!(&magic, b"EASLRP01" | b"EASLRP02" | b"EASLRP03") { return Err("replay checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build".into()); }
        if &magic != MAGIC { return Err("not a resumable replay checkpoint (unsupported format)".into()); }
        if hash_reader(&mut f)? != digest { return Err("checkpoint checksum mismatch".into()); }
        f.seek(SeekFrom::Start(40)).map_err(|e| e.to_string())?;
        let mut elapsed = [0; 8];
        f.read_exact(&mut elapsed).map_err(|e| e.to_string())?;
        let mut reader = zstd::stream::read::Decoder::new(f).map_err(|e| e.to_string())?;
        let mut mixer = [0; 8];
        reader.read_exact(&mut mixer).map_err(|e| e.to_string())?;
        if u64::from_le_bytes(mixer) != paint::mixer::film_identity() {
            return Err("replay checkpoint uses an obsolete pigment representation; recreate the checkpoint with this build".into());
        }
        let saved = read_saved(&mut reader, 4 << 30)?;
        let has_canvas: bool = bincode::deserialize_from(&mut reader).map_err(|e| e.to_string())?;
        let (canvas, header) = if has_canvas { let (c, h) = paint::Canvas::read_state(&mut reader).map_err(|e| e.to_string())?; (Some(c), h) } else { (None, String::new()) };
        let mut extra = [0];
        if !header.is_empty() || reader.read(&mut extra).map_err(|e| e.to_string())? != 0 { return Err("trailing or unexpected checkpoint data".into()); }
        Ok((saved, canvas, f64::from_le_bytes(elapsed)))
    })().map_err(|e: String| format!("replay checkpoint {}: {e}; refusing resume", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "--@ box every\n--@ engine 8\n--@ knife-skim\n--@ brush-skim\n--@ blend-feather\n--@ blend-at-masks\n--@ glaze-film\n--@ liquid-film-levels\n--@ rag-lift\n--@ full-palette-refuses\n--@ drain\n--@ chunk 1\ncounter = 0\nlocal ok, e = pcall(function() drying(1,1) end)\nassert(not ok and tostring(e):find(\"no canvas\"))\n--@ chunk 2\ncanvas{size=400, aspect=1, linen=15, seed=37, ground={{pile={{\"lead white\",1}},um=20,apply=\"knife\"}}}\np = pile{{\"red earth\",1}}; b = brush{kind=\"round\",width=20}; alias = b\nlocal count = 0\nfunction mark(x) count = count + 1; counter = count; if alias:fullness() < 0.4 then alias:load(p,0.8) end; alias:stroke({{x,100},{x+130,500}}, {pressure=0.6}) end\nmark(100)\n--@ chunk 3\nmark(250); print(rand(), counter, drying(200,200))\n--@ chunk 4\nwait(83); r = rag{width=20}; r:dip(0.6)\n--@ chunk 5\nmark(450); r:wipe({{120,100},{240,400}}); print(r.damp, r.load); k = knife{width=20}; k:load(p,0.5); k:lay({{300,300},{400,400}}); h = pencil(\"2B\"); h:line({{100,600},{150,640},{200,620}}); guide = drawing_guide()\n--@ chunk 6\nwait(7); print(h.worn,guide:area()); mark(600); r:refold(); k:scrape({{300,300},{400,400}})\n--@ chunk 7\nmark(720); print(counter,rand(),drying(300,300))\n";

    fn session() -> Session { Session::replay_with(64, crate::session::box_for(Some(SOURCE)).unwrap()).unwrap() }
    fn args(dir: &Path, until: usize) -> Vec<String> { vec!["--replay-checkpoint".into(), dir.join("replay.ckpt").display().to_string(), "--until-chunk".into(), until.to_string()] }
    fn canvas(s: &Session) -> Vec<u8> { let mut b = Vec::new(); s.canvas().unwrap().write_state(&mut b, "").unwrap(); b }

    #[test]
    fn checkpoint_budget_is_per_record_not_per_history() {
        let limit = 64 << 10;
        let mut saved = Saved { identity: Identity { build: [1; 32], source: [2; 32], width: 64, environment: Vec::new() }, done: 20, events: Events::default(), state: State::capture(&session().st), digests: Some(vec!["kept".into()]) };
        for _ in 0..20 { saved.events.push(vec![7; 8 << 10]).unwrap(); }
        let mut bytes = encode(&saved).unwrap();
        assert!(bytes.len() > limit as usize);
        bytes.push(0);
        let mut r = bytes.as_slice();
        let restored = read_saved(&mut r, limit).unwrap();
        assert_eq!((&restored.identity, restored.done, &restored.digests, r), (&saved.identity, saved.done, &saved.digests, &[0u8][..]));
        assert_eq!(encode(&restored.events).unwrap(), encode(&saved.events).unwrap());
        saved.events = Events::default();
        saved.events.push(vec![0; limit as usize]).unwrap();
        assert!(read_saved(&mut encode(&saved).unwrap().as_slice(), limit).err().unwrap().contains("size limit"));
    }

    #[test]
    fn batch_identity_and_mismatch_and_progress() {
        let dir = tempfile::tempdir().unwrap();
        let chunks = crate::session::parse_program(SOURCE);
        for (a, want) in [(Vec::new(), false), (args(dir.path(), chunks.len()), true), (vec!["--frames-every".into(), "2".into(), "--frames-dir".into(), dir.path().join("f").display().to_string()], true)] {
            assert_eq!(Batch::open(&a, SOURCE, 64, &mut session(), &chunks, &dir.path().join("out.png")).unwrap().identity.is_some(), want);
        }
        let mut s = session();
        let mut batch = Batch::open(&args(dir.path(), 2), SOURCE, 64, &mut s, &chunks, &dir.path().join("out.png")).unwrap();
        let progress = dir.path().join("replay.replay-progress.json");
        batch.begin().unwrap();
        let read_p = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&progress).unwrap()).unwrap();
        assert_eq!(read_p()["chunks_done"], 0);
        for (i, c) in chunks.iter().take(2).enumerate() {
            batch.begin_chunk(i + 1).unwrap();
            assert_eq!(read_p()["current_chunk"], i + 1);
            s.run(c).unwrap();
            batch.completed(&s, i + 1).unwrap();
            assert_eq!(read_p()["chunks_done"], i + 1);
        }
        assert_eq!(read_p()["status"], "paused");
        drop(batch);
        assert!(Batch::open(&args(dir.path(), chunks.len()), &format!("{SOURCE}\n-- changed"), 64, &mut session(), &chunks, &dir.path().join("out.png")).err().unwrap().contains("differs; refusing resume"));
        let ck = dir.path().join("replay.ckpt");
        let mut bytes = std::fs::read(&ck).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&ck, bytes).unwrap();
        assert!(load(&ck).err().unwrap().contains("checksum mismatch"));
    }

    #[test]
    fn checkpoint_round_trip_and_live_resume_and_pastel() {
        let dir = tempfile::tempdir().unwrap();
        let chunks = crate::session::parse_program(SOURCE);
        let mut plain = session();
        for c in &chunks { plain.run(c).unwrap(); }
        let mut final_s = None;
        for until in [1, 3, 5, chunks.len()] {
            let mut s = session();
            let mut batch = Batch::open(&args(dir.path(), until), SOURCE, 64, &mut s, &chunks, &dir.path().join("out.png")).unwrap();
            for (i, c) in chunks.iter().enumerate().skip(batch.done) { s.run(c).unwrap(); if batch.completed(&s, i + 1).unwrap() { break; } }
            final_s = Some(s);
        }
        let s = final_s.unwrap();
        assert_eq!((canvas(&s), encode(&State::capture(&s.st)).unwrap(), s.lua.globals().get::<usize>("counter").unwrap()), (canvas(&plain), encode(&State::capture(&plain.st)).unwrap(), 5));

        let path = dir.path().join("live.ckpt");
        let (mut ls, mut live) = (session(), Live::new());
        for c in chunks.iter().take(3) { live.with(|| ls.run(c)).unwrap(); }
        live.written -= Duration::from_secs(900);
        live.completed(&path, &ls, &ls.program("live"), 64).unwrap();
        for c in chunks.iter().skip(3) { live.with(|| ls.run(c)).unwrap(); }
        let src = ls.program("live");
        let lchunks = crate::session::parse_program(&src);
        let (mut restored, mut resumed) = (session(), Live::new());
        assert_eq!(resumed.resume(&path, &src, 64, &mut restored, &lchunks, "live", &|_, _| {}).unwrap(), 3);
        for c in lchunks.iter().skip(3) { resumed.with(|| restored.run(c)).unwrap(); }
        assert_eq!((canvas(&restored), encode(&State::capture(&restored.st)).unwrap()), (canvas(&ls), encode(&State::capture(&ls.st)).unwrap()));
        assert_eq!(resumed.trace.mode, TraceMode::Recording);
    }

    #[test]
    fn trace_safety_atomic_collisions_and_obsolete_format() {
        let mut s = session();
        TRACE.with(|t| *t.borrow_mut() = Trace { mode: TraceMode::Playback, ..Trace::default() });
        assert!(s.run("pcall(function() wait(2) end)").err().unwrap().contains("exhausted effect trace"));
        TRACE.with(|t| *t.borrow_mut() = Trace::default());

        let mut live = Live::new();
        live.with(|| {
            read("kept", || Ok(1u32)).unwrap();
            let before = mark();
            read("discarded", || Ok(2u32)).unwrap();
            let _ = failed("discarded failure".into());
            rollback(before);
            check().unwrap();
            TRACE.with(|t| assert_eq!(t.borrow().events.len(), 1));
        });

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("progress.json");
        let part = |n| PathBuf::from(format!("{}.{}-{n}.part", target.display(), std::process::id()));
        std::fs::write(part(0), b"existing").unwrap();
        atomic(&target, |f| f.write_all(b"new").map_err(|e| e.to_string())).unwrap();
        assert_eq!((std::fs::read(part(0)).unwrap(), std::fs::read(&target).unwrap()), (b"existing".to_vec(), b"new".to_vec()));

        let ob = dir.path().join("ob.ck");
        for m in [b"EASLRP01", b"EASLRP02", b"EASLRP03"] {
            let mut b = m.to_vec(); b.extend_from_slice(&[0; 32]);
            std::fs::write(&ob, b).unwrap();
            assert!(load(&ob).err().unwrap().contains("obsolete pigment representation"));
        }

        let tools = dir.path().join("tools.ck");
        let mut ts = Session::new(64).unwrap();
        ts.run("b = brush{kind='round',width=2}").unwrap();
        write_checkpoint(&tools, &ts, &Identity::new("b = brush{kind='round',width=2}", 64).unwrap(), 1, &None, 0.0).unwrap();
        let (saved, c, _) = load(&tools).unwrap();
        assert!(c.is_none() && saved.state.brushes.len() == 1);
        let bytes = std::fs::read(&tools).unwrap();
        let mut payload = zstd::stream::decode_all(&bytes[48..]).unwrap();
        payload[..8].copy_from_slice(&(paint::mixer::identity() ^ 1).to_le_bytes());
        let mut changed = bytes[..48].to_vec();
        changed.extend(zstd::stream::encode_all(payload.as_slice(), 1).unwrap());
        let dig = Sha256::digest(&changed[40..]);
        changed[8..40].copy_from_slice(&dig);
        std::fs::write(&tools, changed).unwrap();
        assert!(load(&tools).err().unwrap().contains("obsolete pigment representation"));
    }

    #[test]
    fn effect_history_does_not_accumulate_in_memory() {
        const CHILD: &str = "EASEL_TEST_EFFECT_MEMORY";
        if std::env::var_os(CHILD).is_some() {
            let (mut live, mut rng, mut payload) = (Live::new(), paint::Rng::new(73), vec![0u8; 64 << 10]);
            live.with(|| {
                for _ in 0..1024 {
                    for b in payload.chunks_exact_mut(8) { b.copy_from_slice(&rng.next_u64().to_le_bytes()); }
                    read("memory", || Ok(payload.clone())).unwrap();
                }
            });
            assert_eq!(live.trace.events.len(), 1024);
            let out = std::process::Command::new(if cfg!(target_os = "macos") { "/bin/ps" } else { "ps" }).args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
            let rss: usize = std::str::from_utf8(&out.stdout).unwrap().trim().parse().unwrap();
            assert!(rss < 48 << 10, "RSS {rss} KiB");
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "replay_checkpoint::tests::effect_history_does_not_accumulate_in_memory", "--nocapture"]).env(CHILD, "1").output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}
