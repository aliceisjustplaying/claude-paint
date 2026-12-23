//! A live painting session: deterministic Lua state, chunk log, rollback snapshots, and `--@` log headers.

use crate::api::{self, Studio};
use mlua::{Function, Lua, StdLib, Table, Value};
use paint::{Canvas, Held, Palette, Style};
use std::alloc::Layout;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const MARK: &str = "--@ chunk";
pub const BOX_MARK: &str = "--@ box";
pub const ENGINE_MARK: &str = "--@ engine";
pub const KNIFE_SKIM_MARK: &str = "--@ knife-skim";
pub const SKETCH_MARK: &str = "--@ sketch";
pub const TILES_MARK: &str = "--@ work-tiles";
pub const LIMBS_MARK: &str = "--@ limbs-join-nearest";
pub const RELOAD_FINITE_MARK: &str = "--@ reload-finite";
pub const CARRIED_PAINT_MARK: &str = "--@ palette-carried-paint";
pub const GLAZE_FILM_MARK: &str = "--@ glaze-film";
pub const LIQUID_FILM_LEVELS_MARK: &str = "--@ liquid-film-levels";
pub const SEALED_DRAWING_GUIDE_MARK: &str = "--@ sealed-drawing-guide";
pub const DRAWING_OPTICS_MARK: &str = "--@ drawing-optics";
pub const FULL_PALETTE_MARK: &str = "--@ full-palette-refuses";
pub const BLEND_MARK: &str = "--@ blend-at-masks";
pub const BLEND_FEATHER_MARK: &str = "--@ blend-feather";
pub const BRUSH_SKIM_MARK: &str = "--@ brush-skim";
pub const RAG_LIFT_MARK: &str = "--@ rag-lift";
pub const PASTEL_HEAP_MARK: &str = "--@ pastel-current-heap";
pub const CALLS_AGREE_MARK: &str = "--@ calls-agree";
pub const DRAIN_MARK: &str = "--@ drain";
pub const PAPER_MARK: &str = "--@ paper";
pub const MATERIAL_MARK: &str = "--@ material";
pub const SKETCH_WIDTH: usize = crate::LIVE_WIDTH / 4;
pub const CHUNK_LIMIT: Duration = Duration::from_secs(600);
pub const WIDTH_MARK: &str = "--@ width";
pub const LEGACY_WIDTH: usize = crate::LIVE_WIDTH;
pub const WIDTHS: [usize; 2] = [2400, 4800];
const HOOK_EVERY: u32 = 200_000;

type FlagSpec = (&'static str, fn(&Palette) -> bool, fn(&mut Palette, bool));
const PALETTE_FLAGS: &[FlagSpec] = &[
    (KNIFE_SKIM_MARK, |p| p.knife_skim, |p, v| p.knife_skim = v),
    (CARRIED_PAINT_MARK, |p| p.carried_paint, |p, v| p.carried_paint = v),
    (LIMBS_MARK, |p| p.limbs_join_nearest, |p, v| p.limbs_join_nearest = v),
    (RELOAD_FINITE_MARK, |p| p.reload_finite, |p, v| p.reload_finite = v),
    (BLEND_FEATHER_MARK, |p| p.blend_feather, |p, v| p.blend_feather = v),
    (BRUSH_SKIM_MARK, |p| p.brush_skim, |p, v| p.brush_skim = v),
    (BLEND_MARK, |p| p.blend_at_masks, |p, v| p.blend_at_masks = v),
    (GLAZE_FILM_MARK, |p| p.glaze_film, |p, v| p.glaze_film = v),
    (LIQUID_FILM_LEVELS_MARK, |p| p.liquid_film_levels, |p, v| p.liquid_film_levels = v),
    (SEALED_DRAWING_GUIDE_MARK, |p| p.sealed_drawing_guide, |p, v| p.sealed_drawing_guide = v),
    (DRAWING_OPTICS_MARK, |p| p.drawing_optics, |p, v| p.drawing_optics = v),
    (RAG_LIFT_MARK, |p| p.rag_lift, |p, v| p.rag_lift = v),
    (FULL_PALETTE_MARK, |p| p.full_palette_refuses, |p, v| p.full_palette_refuses = v),
    (PASTEL_HEAP_MARK, |p| p.pastel_current_heap, |p, v| p.pastel_current_heap = v),
    (CALLS_AGREE_MARK, |p| p.calls_agree, |p, v| p.calls_agree = v),
];

pub fn canonical_tables(engine: u32) -> bool { engine >= 3 }

pub fn chunk_limit_for(width: usize) -> Duration {
    if width > LEGACY_WIDTH { CHUNK_LIMIT * (width * width).div_ceil(LEGACY_WIDTH * LEGACY_WIDTH) as u32 } else { CHUNK_LIMIT }
}

/// Live chunk progress, read by `status` while a chunk executes.
pub struct Progress {
    lines: AtomicUsize, line: AtomicUsize,
    marks0: AtomicU64, marks: AtomicU64,
    clock0: AtomicU64, clock: AtomicU64,
    kept: AtomicUsize,
}

pub static PROGRESS: Progress = Progress {
    lines: AtomicUsize::new(0), line: AtomicUsize::new(0),
    marks0: AtomicU64::new(0), marks: AtomicU64::new(0),
    clock0: AtomicU64::new(0), clock: AtomicU64::new(0),
    kept: AtomicUsize::new(0),
};

impl Progress {
    fn reset(&self, lines: usize, marks: u64, clock: u64) {
        self.lines.store(lines, Ordering::Relaxed);
        self.line.store(0, Ordering::Relaxed);
        self.marks0.store(marks, Ordering::Relaxed);
        self.marks.store(marks, Ordering::Relaxed);
        self.clock0.store(clock, Ordering::Relaxed);
        self.clock.store(clock, Ordering::Relaxed);
    }
    fn begin(&self, lines: usize, st: &Studio) {
        let marks = st.canvas.as_ref().map_or(0, |c| { let t = c.tally(); t.strokes + t.touches });
        self.reset(lines, marks, st.clock.to_bits());
    }
    pub fn clear(&self) { self.reset(0, 0, 0); self.kept.store(0, Ordering::Relaxed); }
    pub fn keep(&self, n: usize) { self.kept.store(n, Ordering::Release); }
    pub fn kept(&self) -> usize { self.kept.load(Ordering::Acquire) }
    pub fn verb(&self, st: &Studio) {
        if let Some(c) = st.canvas.as_ref() { let t = c.tally(); self.marks.store(t.strokes + t.touches, Ordering::Relaxed); }
        self.clock.store(st.clock.to_bits(), Ordering::Relaxed);
    }
    pub fn report(&self, elapsed: Duration) -> String {
        let ran = minutes_seconds(elapsed.as_secs_f64());
        let kept = self.kept();
        if kept > 0 { return format!("the chunk is in the log (chunk {kept}); the easel is finishing its reply, running for {ran}"); }
        let (line, lines) = (self.line.load(Ordering::Relaxed), self.lines.load(Ordering::Relaxed));
        if lines == 0 { return format!("painting a chunk: starting, running for {ran}"); }
        let marks = self.marks.load(Ordering::Relaxed).saturating_sub(self.marks0.load(Ordering::Relaxed));
        let clock = f64::from_bits(self.clock.load(Ordering::Relaxed));
        let spent = (clock - f64::from_bits(self.clock0.load(Ordering::Relaxed))).max(0.0) * 60.0;
        let at = if line > 0 { format!("at line {line} of {lines}") } else { format!("{lines} lines") };
        format!("painting a chunk ({at}): {marks} strokes and touches so far, {} on the painting's clock (now {}), running for {ran}", minutes_seconds(spent), crate::time::time_of_day(clock))
    }
}

fn minutes_seconds(secs: f64) -> String {
    let s = secs.round() as u64;
    if s < 60 { format!("{s} s") } else { format!("{} min {} s", s / 60, s % 60) }
}

pub struct Chunk { pub src: String, pub mark_effects: u64 }

struct CanvasSnapshot { file: std::fs::File, aside: paint::checkpoint::Aside }

impl CanvasSnapshot {
    fn take(canvas: &Canvas) -> std::io::Result<Self> {
        let t0 = Instant::now();
        let mut packer = zstd::stream::write::Encoder::new(tempfile::tempfile()?, 1)?;
        packer.multithread(rayon::current_num_threads() as u32)?;
        let aside = canvas.pack(&mut packer)?;
        let file = packer.finish()?;
        eprintln!("canvas put aside: {} bytes, {:.2}s", file.metadata()?.len(), t0.elapsed().as_secs_f64());
        Ok(Self { file, aside })
    }
    fn restore(mut self) -> std::io::Result<Canvas> {
        use std::io::Seek;
        let t0 = Instant::now();
        self.file.rewind()?;
        let c = Canvas::unpack(&mut zstd::stream::read::Decoder::new(&self.file)?, self.aside)?;
        eprintln!("canvas put back: {:.2}s", t0.elapsed().as_secs_f64());
        Ok(c)
    }
}

/// Only mutable access pays for a rollback file. There is deliberately
/// no DerefMut. Every edit, including a palette trip, goes through try_mut.
#[derive(Default)]
pub(crate) struct LiveCanvas {
    current: Option<Canvas>,
    rollback: Rollback,
    // A display job may keep a reference to its own immutable revision.
    optics: std::cell::OnceCell<std::sync::Arc<paint::PreparedOptics>>,
}

#[derive(Default)]
enum Rollback {
    #[default]
    Idle,
    Armed(Rc<Cell<Option<Instant>>>),
    Saved(Box<CanvasSnapshot>),
    Failed(String),
}

impl std::ops::Deref for LiveCanvas {
    type Target = Option<Canvas>;
    fn deref(&self) -> &Self::Target { &self.current }
}

impl LiveCanvas {
    pub(crate) fn install(&mut self, value: Option<Canvas>) {
        assert!(matches!(self.rollback, Rollback::Idle), "replacing a live canvas during a transaction");
        self.optics.take();
        self.current = value;
    }

    #[cfg(test)]
    pub(crate) fn cached(&self) -> Option<&paint::PreparedOptics> {
        self.optics.get().map(|o| o.as_ref())
    }

    /// Cache at most one 2400² frame, retaining 24 B/px plus optional gallery light.
    /// Keep the gallery light (12 B/px) only when it fits that same budget.
    pub(crate) fn optics(&self, gallery: bool) -> std::sync::Arc<paint::PreparedOptics> {
        const BYTES: usize = crate::LIVE_WIDTH * crate::LIVE_WIDTH * 24;
        let c = self.current.as_ref().expect("optics require a live canvas");
        let n = c.pixels().len();
        if n > BYTES / 24 { return std::sync::Arc::new(c.prepare_optics()); }
        self.optics.get_or_init(|| {
            let o = c.prepare_optics();
            std::sync::Arc::new(if gallery && n <= BYTES / 36 { o.with_light(crate::GALLERY_LIGHT) } else { o })
        }).clone()
    }

    pub(crate) fn try_mut(&mut self) -> mlua::Result<Option<&mut Canvas>> {
        self.optics.take();
        if let Rollback::Armed(deadline) = &self.rollback {
            let start = Instant::now();
            let saved = CanvasSnapshot::take(self.current.as_ref().unwrap());
            // Snapshot I/O was outside the painter's time budget before.
            deadline.set(deadline.get().map(|end| end + start.elapsed()));
            self.rollback = match saved {
                Ok(snapshot) => Rollback::Saved(Box::new(snapshot)),
                Err(e) => Rollback::Failed(format!("the canvas couldn't be put aside before the chunk: {e}")),
            };
        }
        if let Rollback::Failed(e) = &self.rollback {
            return Err(mlua::Error::runtime(e.clone()));
        }
        Ok(self.current.as_mut())
    }

    // The pass callback needs the rest of the studio while it works on the canvas.
    pub(crate) fn take_for_pass(&mut self) -> mlua::Result<Canvas> {
        self.edit()?;
        Ok(self.current.take().unwrap())
    }
    pub(crate) fn put_after_pass(&mut self, c: Canvas) {
        debug_assert!(self.current.is_none());
        self.current = Some(c);
    }
    pub(crate) fn edit(&mut self) -> mlua::Result<&mut Canvas> {
        self.try_mut()?.ok_or_else(api::no_canvas)
    }
}

struct Snap {
    recording_ground: u64, had_canvas: bool, style: Option<Rc<Style>>,
    setup: Option<String>, canvas_src: Option<String>, seed: u64, clock: f64, clock0: f64,
    hand: crate::time::Hand, board: crate::board::Board, view: Option<crate::world::ViewU>,
    heap: Table,
    brushes: Vec<(Rc<RefCell<Held>>, Held)>,
    knives: Vec<(Rc<RefCell<paint::Knife>>, paint::Knife)>,
    rags: Vec<(Rc<RefCell<paint::rag::Rag>>, paint::rag::Rag)>,
}

struct DeadlineGuard<'a>(&'a Cell<Option<Instant>>);
impl<'a> DeadlineGuard<'a> {
    fn set(cell: &'a Cell<Option<Instant>>, deadline: Option<Instant>, limit_min: u64) -> Self {
        cell.set(deadline);
        api::set_deadline(deadline, limit_min);
        Self(cell)
    }
}
impl Drop for DeadlineGuard<'_> {
    fn drop(&mut self) {
        self.0.set(None);
        api::set_deadline(None, 0);
    }
}

pub struct Session {
    pub lua: ManuallyDrop<Lua>,
    state: *mut mlua::ffi::lua_State,
    pub st: Rc<RefCell<Studio>>,
    pub log: Vec<Chunk>,
    replay: bool,
    deadline: Rc<Cell<Option<Instant>>>,
    pub chunk_limit: Duration,
    heap: Option<(Function, Function)>,
    prelude: Option<(Function, Table, Function, Function)>,
    pub stale: bool,
    pub unrestored: bool,
    globals: BTreeMap<String, (Value, usize)>,
    own: BTreeMap<String, Value>,
    pub chunks_before: usize,
    resting: Option<CanvasSnapshot>,
    _serials: Box<Serials>,
}

#[derive(Debug)]
pub struct Ran { pub out: String, pub secs: f64 }

impl Session {
    #[cfg(test)]
    pub fn new(width: usize) -> mlua::Result<Self> { Self::with_box(width, Palette::tube_box()) }

    pub fn with_box(width: usize, tubes: Palette) -> mlua::Result<Self> {
        if !hash_seed_fixed() {
            return Err(mlua::Error::runtime("this Lua was built with a random hash seed, so `pairs` order would differ between runs and replays would not be exact; build with CFLAGS=\"-Dluai_makeseed()=0x5eedu\" (see .cargo/config.toml)"));
        }
        let (lua, state, serials) = fixed_lua(StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8)?;
        for k in ["dofile", "loadfile", "require", "collectgarbage"] { lua.globals().raw_set(k, Value::Nil)?; }
        unsafe {
            mlua::ffi::luaL_requiref(state, c"debug".as_ptr(), mlua::ffi::luaopen_debug, 1);
            mlua::ffi::lua_pop(state, 1);
        }
        let dbg: Table = lua.globals().get("debug")?;
        lua.globals().raw_set("debug", Value::Nil)?;
        let canon = canonical_tables(tubes.engine);
        let probe = if canon { layout_probe(&lua)? } else { None };
        let (snap_f, restore_f): (Function, Function) = lua.load(include_str!("heap.lua")).set_name("heap.lua").call((dbg.clone(), canon, probe))?;
        let id = serials.id_fn(&lua)?;
        let (getmt, getinfo): (Function, Function) = (dbg.get("getmetatable")?, dbg.get("getinfo")?);
        let fail = lua.create_function(|_, ()| Err::<(), _>(mlua::Error::runtime("")))?;
        let prelude: (Function, Table, Function, Function) = lua.load(include_str!("prelude.lua")).set_name("prelude.lua").call((id, getmt, getinfo, fail, canon))?;
        let st = Rc::new(RefCell::new(Studio::new(width, tubes)));
        api::install(&lua, st.clone())?;
        let deadline = Rc::new(Cell::new(None::<Instant>));
        let (d, limit_min) = (deadline.clone(), chunk_limit_for(width).as_secs() / 60);
        lua.set_hook(mlua::HookTriggers::new().every_nth_instruction(HOOK_EVERY), move |lua, _| match d.get() {
            Some(t) if Instant::now() > t => Err(mlua::Error::runtime(format!("the chunk ran longer than {limit_min} minutes and was stopped; nothing it did was kept"))),
            Some(_) => {
                let mut line = None;
                for level in 0..200 {
                    let Some(found) = lua.inspect_stack(level, |f| {
                        f.source().source.is_some_and(|s| s.trim_start_matches(['=', '@']).starts_with("chunk ")).then(|| f.current_line()).flatten()
                    }) else { break };
                    line = found.or(line);
                }
                if let Some(l) = line { PROGRESS.line.store(l, Ordering::Relaxed); }
                Ok(mlua::VmState::Continue)
            }
            None => Ok(mlua::VmState::Continue),
        })?;
        let mut s = Session {
            lua: ManuallyDrop::new(lua), state, st, log: Vec::new(), replay: false,
            deadline, chunk_limit: chunk_limit_for(width), heap: Some((snap_f, restore_f)), prelude: Some(prelude),
            stale: false, unrestored: false, globals: BTreeMap::new(), own: BTreeMap::new(), chunks_before: 0, resting: None, _serials: serials,
        };
        s.reset_globals()?;
        Ok(s)
    }

    fn reset_globals(&mut self) -> mlua::Result<()> {
        self.own = global_values(&self.lua)?;
        self.globals = self.own.iter().map(|(k, v)| (k.clone(), (v.clone(), 0))).collect();
        Ok(())
    }

    #[cfg(test)]
    pub fn replay(width: usize) -> mlua::Result<Self> { Self::replay_with(width, Palette::tube_box()) }

    pub fn replay_with(width: usize, tubes: Palette) -> mlua::Result<Self> {
        let mut s = Self::with_box(width, tubes)?;
        s.replay = true;
        Ok(s)
    }

    pub fn tube_box(&self) -> Palette { (*self.st.borrow().tubes).clone() }
    pub fn with_paper(mut self, on: bool) -> mlua::Result<Self> { self.set_paper(on)?; Ok(self) }
    pub fn set_replaying(&mut self, on: bool) { self.replay = on; }

    pub fn set_paper(&mut self, on: bool) -> mlua::Result<()> {
        debug_assert!(self.log.is_empty());
        let was = self.st.borrow().paper;
        match (was, on) {
            (false, true) => {
                self.st.borrow_mut().paper = true;
                api::install_paper(&self.lua, self.st.clone())?;
                self.reset_globals()
            }
            (true, false) => Err(mlua::Error::runtime("the paper-and-pastel switch, once on, stays on")),
            _ => Ok(()),
        }
    }

    fn snap(&mut self) -> mlua::Result<Snap> {
        let (snap_f, _) = self.heap.as_ref().unwrap();
        let strings = self.lua.load("return getmetatable('')").eval::<Value>().ok();
        let skip = self.prelude.as_ref().unwrap().1.clone();
        let heap = self._serials.with_mode(AllocMode::Snapshotting, || snap_f.call::<Table>((skip, self.lua.globals(), strings)))?;
        let mut s = self.st.borrow_mut();
        let brushes = s.live_brushes().into_iter().map(|b| { let h = b.borrow().clone(); (b, h) }).collect();
        let knives = s.live_knives().into_iter().map(|k| { let h = k.borrow().clone(); (k, h) }).collect();
        let rags = s.live_rags().into_iter().map(|r| { let v = r.borrow().clone(); (r, v) }).collect();
        Ok(Snap { recording_ground: s.recording_ground, had_canvas: s.canvas.is_some(), style: s.style.clone(), setup: s.setup.clone(), canvas_src: s.canvas_src.clone(), seed: s.seed, clock: s.clock, clock0: s.clock0, hand: s.hand.clone(), board: s.board.clone(), view: s.view.clone(), heap, brushes, knives, rags })
    }

    fn restore(&mut self, snap: Snap, backup: Rollback) -> mlua::Result<usize> {
        let (_, restore_f) = self.heap.as_ref().unwrap();
        let mismatches = self._serials.with_mode(AllocMode::Restoring, || restore_f.call::<usize>(snap.heap.clone()))?;
        for (b, h) in &snap.brushes { *b.borrow_mut() = h.clone(); }
        for (k, h) in &snap.knives { *k.borrow_mut() = h.clone(); }
        for (r, v) in &snap.rags { *r.borrow_mut() = v.clone(); }
        let mut s = self.st.borrow_mut();
        if !snap.had_canvas {
            s.canvas.install(None);
        } else if let Rollback::Saved(saved) = backup {
            s.canvas.install(None);
            s.canvas.install(Some(saved.restore().map_err(|e| mlua::Error::runtime(format!("the canvas couldn't be restored: {e}")))?));
        }
        (s.style, s.setup, s.canvas_src, s.recording_ground, s.seed, s.clock, s.clock0, s.hand, s.board, s.view) =
            (snap.style, snap.setup, snap.canvas_src, snap.recording_ground, snap.seed, snap.clock, snap.clock0, snap.hand, snap.board, snap.view);
        Ok(mismatches)
    }

    pub fn rebuild(&mut self) -> Result<(), String> { self.rebuild_with_progress(|_, _| {}) }

    pub fn rebuild_with_progress(&mut self, mut progress: impl FnMut(usize, usize)) -> Result<(), String> {
        progress(0, self.log.len());
        let (width, tubes, paper) = { let s = self.st.borrow(); (s.width, (*s.tubes).clone(), s.paper) };
        let mut fresh = Session::replay_with(width, tubes).and_then(|s| s.with_paper(paper)).map_err(|e| e.to_string())?;
        fresh.chunk_limit = self.chunk_limit;
        for (i, c) in self.log.iter().enumerate() {
            fresh.run(&c.src).map_err(|e| format!("rebuilding from the log failed at chunk {}: {e}", i + 1))?;
            progress(i + 1, self.log.len());
        }
        fresh.replay = self.replay;
        *self = fresh;
        Ok(())
    }

    pub fn run(&mut self, src: &str) -> Result<Ran, String> {
        let src = src.trim_end().to_string();
        if src.lines().any(|l| l.trim_start().starts_with(MARK)) {
            return Err(format!("a chunk can't contain a line starting with {MARK:?} (it separates chunks in the log)"));
        }
        if src.trim().is_empty() { return Err("empty chunk".into()); }
        if self.stale { self.rebuild()?; }
        self.wake().map_err(|e| format!("the canvas couldn't be brought back: {e}"))?;
        let trace = (!self.replay).then(crate::replay_checkpoint::mark);
        api::begin_chunk(&self.lua);
        let mut snap = (!self.replay).then(|| self.snap().map_err(|e| e.to_string())).transpose()?;
        let n = (self.chunks_before + self.log.len()) as u64 + 1;
        self.prelude.as_ref().unwrap().0.call::<()>(()).map_err(|e| e.to_string())?;
        let had_canvas = {
            let mut st = self.st.borrow_mut();
            st.begin(n);
            st.live = !self.replay;
            if !self.replay { PROGRESS.begin(src.lines().count(), &st); }
            st.canvas.is_some()
        };
        let t0 = Instant::now();
        let chunk = self.lua.load(src.as_str()).set_name(format!("chunk {n}")).set_mode(mlua::chunk::ChunkMode::Text);
        let (check, guard) = { let p = self.prelude.as_ref().unwrap(); (p.2.clone(), p.3.clone()) };
        let deadline = (!self.replay).then(|| t0 + self.chunk_limit);
        let limit_min = self.chunk_limit.as_secs() / 60;
        let dl_guard = DeadlineGuard::set(&self.deadline, deadline, limit_min);
        if !self.replay && had_canvas {
            self.st.borrow_mut().canvas.rollback = Rollback::Armed(self.deadline.clone());
        }
        self._serials.capped.set(false);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            guard.call::<()>(chunk.into_function()?)?;
            check.call::<()>(())?;
            if self.st.borrow().canvas.as_ref().is_some_and(|c| c.has_sheet()) {
                return Err(mlua::Error::runtime("the chunk ended with a sheet laid on the picture: lift it (lift_sheet()) in the chunk that laid it"));
            }
            crate::time::flush(&self.st, true);
            crate::replay_checkpoint::check()?;
            self.next_globals(n as usize)
        }));
        let backup = std::mem::take(&mut self.st.borrow_mut().canvas.rollback);
        drop(dl_guard);
        let secs = t0.elapsed().as_secs_f64();
        let feedback = crate::replay_checkpoint::effect(&self.st, "drying feedback", || {
            crate::pass_feedback::finish(&mut self.st.borrow_mut());
            Ok(())
        });
        let out = self.st.borrow().out.clone();
        let (mut fail, globals) = match r {
            Ok(Ok(g)) => (None, Some(g)),
            Ok(Err(e)) => (Some(clean_error(&e.to_string())), None),
            Err(p) => (Some(format!("engine panic: {}", panic_text(&p))), None),
        };
        if let Rollback::Failed(e) = &backup { fail.get_or_insert_with(|| e.clone()); }
        if let Err(e) = feedback { fail.get_or_insert_with(|| clean_error(&e.to_string())); }
        let globals = if self._serials.capped.get() { None } else { globals };
        if fail.is_none() && self._serials.capped.get() {
            fail = Some(format!("the chunk asked for more memory than a painting may hold ({} GiB), so nothing it did was kept", LUA_MAX_BYTES >> 30));
        }
        if let Some(e) = fail.as_mut() && let Some(snap) = snap.take() {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.restore(snap, backup))) {
                Ok(Ok(mismatches)) => self.stale = mismatches > 0,
                r => {
                    (self.stale, self.unrestored) = (true, true);
                    let why = match r { Ok(Err(e)) => e.to_string(), Err(p) => format!("engine panic: {}", panic_text(&p)), Ok(Ok(_)) => unreachable!() };
                    e.push_str(&format!("\n(the easel couldn't put back what the chunk did ({why}), so it rebuilds the painting from its log before it paints again)"));
                }
            }
        }
        if let Some(g) = globals { self.globals = g; }
        drop(snap);
        let _gc_dl = DeadlineGuard::set(&self.deadline, deadline, limit_min);
        let _ = self.lua.gc_collect();
        drop(_gc_dl);
        if let Some(e) = fail {
            if let Some(mark) = trace { crate::replay_checkpoint::rollback(mark); }
            return Err(format!("{out}{e}"));
        }
        let mark_effects = { let st = self.st.borrow(); st.mark_effects + u64::from(!had_canvas && st.canvas.is_some()) };
        self.log.push(Chunk { src, mark_effects });
        Ok(Ran { out, secs })
    }

    pub fn canvas(&self) -> Option<std::cell::Ref<'_, Canvas>> {
        std::cell::Ref::filter_map(self.st.borrow(), |s| s.canvas.as_ref()).ok()
    }

    pub fn rest(&mut self) -> std::io::Result<()> {
        if self.resting.is_some() { return Ok(()); }
        let mut st = self.st.borrow_mut();
        let Some(c) = st.canvas.as_ref() else { return Ok(()) };
        self.resting = Some(CanvasSnapshot::take(c)?);
        st.canvas.install(None);
        // Release freed canvas pages before allocating the other workspace.
        // SAFETY: mi_collect only purges free blocks on the calling heap.
        unsafe { libmimalloc_sys::mi_collect(true) };
        Ok(())
    }

    pub fn wake(&mut self) -> std::io::Result<()> {
        let Some(snap) = self.resting.take() else { return Ok(()) };
        match snap.restore() {
            Ok(c) => { self.st.borrow_mut().canvas.install(Some(c)); Ok(()) }
            Err(e) => { self.stale = true; Err(e) }
        }
    }

    pub fn program(&self, name: &str) -> String {
        let st = self.st.borrow();
        let t = &st.tubes;
        let mut s = format!("-- easel session {name:?}: a painting replayed chunk by chunk.\n-- Each {MARK:?} line starts one chunk as it was run at the easel.\n");
        if paint::palette::default_box() != Some(t.name) { let _ = writeln!(s, "{BOX_MARK} {}", t.name); }
        if t.engine != 1 { let _ = writeln!(s, "{ENGINE_MARK} {}", t.engine); }
        if t.quarter_tiles { let _ = writeln!(s, "{TILES_MARK} quarter"); }
        if t.adaptive_sweep { let _ = writeln!(s, "--@ adaptive-sweep"); }
        for &(mark, get, _) in PALETTE_FLAGS { if get(t) { let _ = writeln!(s, "{mark}"); } }
        if st.width == SKETCH_WIDTH { let _ = writeln!(s, "{SKETCH_MARK}"); }
        if st.width != LEGACY_WIDTH && WIDTHS.contains(&st.width) { let _ = writeln!(s, "{WIDTH_MARK} {}", st.width); }
        if t.drain { let _ = writeln!(s, "{DRAIN_MARK}"); }
        if st.paper { let _ = writeln!(s, "{PAPER_MARK}"); }
        if t.material != 0 { let _ = writeln!(s, "{MATERIAL_MARK} {}", t.material); }
        for (i, c) in self.log.iter().enumerate() { let _ = writeln!(s, "\n{MARK} {}\n{}", i + 1, c.src); }
        s
    }

    fn next_globals(&self, n: usize) -> mlua::Result<BTreeMap<String, (Value, usize)>> {
        global_values(&self.lua)?.into_iter().map(|(k, v)| {
            let chunk = match self.globals.get(&k) {
                Some((old, c)) if same(old, &v) => *c,
                _ if self.own.get(&k).is_some_and(|o| same(o, &v)) => 0,
                _ => n,
            };
            Ok((k, (v, chunk)))
        }).collect()
    }

    pub fn globals(&self) -> String {
        let mut g: Vec<_> = self.globals.iter().filter(|(k, (_, c))| *c > 0 && is_name(k)).collect();
        g.sort_by_key(|(k, (_, c))| (*c, *k));
        let st = self.st.borrow();
        let mut s = String::new();
        for (k, (v, c)) in g { let _ = writeln!(s, "{c}\t{k}\t{}", describe_with_board(v, &st.board)); }
        s
    }

    pub fn mask(&self, name: &str) -> Result<std::sync::Arc<paint::Mask>, String> {
        if let Some((Value::UserData(u), c)) = self.globals.get(name) && *c > 0 && let Ok(m) = u.borrow::<api::M>() {
            return Ok(std::sync::Arc::new(m.copy()));
        }
        Err(format!("look --mask {name}: no global mask with that name"))
    }

    pub fn held(&self, name: &str) -> Result<(paint::Paint, f32, f32), String> {
        if let Some((Value::UserData(u), c)) = self.globals.get(name) && *c > 0 {
            if let Ok(k) = u.borrow::<api::KnifeU>() {
                let k = k.k.borrow();
                return k.paint().map(|p| (p, k.width, k.fullness().clamp(0.0, 1.0)))
                    .ok_or_else(|| format!("look --hold {name}: the knife is clean; load it first (k:load(pile))"));
            }
            if let Ok(p) = u.borrow::<api::PileU>() {
                let st = self.st.borrow();
                let mut board = st.board.clone();
                let _ = board.visit(p.heap, 0.0);
                let mut projected = p.clone();
                if let Some(h) = board.heap(p.heap).filter(|h| h.changed) {
                    projected.mix = st.tubes.pile(h.fractions());
                    (projected.mix.solvent, projected.mix.oil_rate, projected.medium) = (h.solvent, h.oil_rate, h.medium);
                    projected.thinner = projected.thinner.map(|_| h.thinner);
                }
                return Ok((projected.paint(), 30.0, 1.0));
            }
        }
        let mut names: Vec<&str> = self.globals.iter()
            .filter(|(k, (v, c))| *c > 0 && is_name(k) && matches!(v, Value::UserData(u) if u.borrow::<api::KnifeU>().is_ok() || u.borrow::<api::PileU>().is_ok()))
            .map(|(k, _)| k.as_str()).collect();
        names.sort();
        Err(format!("look --hold {name}: no global of that name holds a knife or a pile ({})", if names.is_empty() { "there is none yet".into() } else { names.join(", ") }))
    }

    pub fn held_stick(&self, name: &str) -> Result<(paint::pastel::Stick, f32), String> {
        let mut parts = name.split('.');
        let mut v: Value = self.lua.globals().raw_get(parts.next().unwrap_or("")).map_err(|e| e.to_string())?;
        for p in parts { v = match v { Value::Table(t) => t.raw_get(p).map_err(|e| e.to_string())?, _ => Value::Nil }; }
        match v {
            Value::Table(t) if t.raw_get::<Option<String>>("kind").ok().flatten().as_deref() == Some("stick") =>
                Ok((crate::api::draw_pencil::stick_of(&t).map_err(|e| e.to_string())?, t.raw_get::<Option<f32>>("turned").ok().flatten().unwrap_or(0.0))),
            _ => Err(format!("look --hold {name}: that holds no pastel stick")),
        }
    }

    pub fn status(&self) -> String {
        let s = self.st.borrow();
        let pal = match s.board.live().len() {
            0 => String::new(),
            n => format!(" · palette {n}/{}", crate::board::LIVE),
        };
        format!("{} chunks · {}px · {}{pal}", self.log.len(), s.width, s.setup.as_deref().unwrap_or("no canvas yet"))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        (self.heap, self.prelude) = (None, None);
        self.globals.clear();
        self.own.clear();
        let _ = self.lua.gc_collect();
        unsafe { ManuallyDrop::drop(&mut self.lua); mlua::ffi::lua_close(self.state); }
    }
}

fn global_values(lua: &Lua) -> mlua::Result<BTreeMap<String, Value>> {
    let mut m = BTreeMap::new();
    lua.globals().for_each(|k: Value, v: Value| { if let Value::String(k) = k { m.insert(k.to_string_lossy(), v); } Ok(()) })?;
    Ok(m)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.to_bits() == y.to_bits(),
        (Value::Integer(_), Value::Number(_)) | (Value::Number(_), Value::Integer(_)) => false,
        _ => a == b,
    }
}

fn is_name(k: &str) -> bool {
    let mut c = k.chars();
    c.next().is_some_and(|f| f == '_' || f.is_ascii_alphabetic()) && c.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn describe_with_board(v: &Value, board: &crate::board::Board) -> String {
    let base = describe(v);
    if let Value::UserData(u) = v && let Ok(p) = u.borrow::<api::PileU>() && let Some(h) = board.heap(p.heap) {
        return if h.scraped {
            format!("{base} [scraped]")
        } else {
            format!("{base} [on palette as {:?}]", crate::board::label(h))
        };
    }
    base
}

fn describe(v: &Value) -> String {
    match v {
        Value::Nil => "nil".into(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => format!("number {i}"),
        Value::Number(x) => format!("number {x}"),
        Value::String(s) => {
            let t = s.to_string_lossy();
            let n = t.chars().count();
            if n <= 60 { format!("string {t:?}") } else { format!("string {:?}… ({n} characters)", t.chars().take(40).collect::<String>()) }
        }
        Value::Table(t) => {
            let mut n = 0;
            let _ = t.for_each(|_: Value, _: Value| { n += 1; Ok(()) });
            format!("table with {n} {}", if n == 1 { "entry" } else { "entries" })
        }
        Value::Function(f) => {
            let i = f.info();
            match (i.what, i.source.as_deref().map(|s| s.trim_start_matches(['=', '@'])), i.line_defined) {
                ("C", ..) => "function (the easel's)".into(),
                (_, Some(src), Some(line)) if src.starts_with("chunk ") => format!("function ({src}, line {line})"),
                _ => "function".into(),
            }
        }
        Value::UserData(u) => u.metatable().and_then(|m| m.get::<Value>("__tostring")).ok()
            .and_then(|f| match f { Value::Function(f) => f.call::<String>(u.clone()).ok(), _ => None })
            .unwrap_or_else(|| {
                let t = u.type_name().map(|t| t.to_string_lossy()).unwrap_or_else(|_| "userdata".into());
                t.strip_suffix('U').unwrap_or(&t).to_lowercase()
            }),
        o => o.type_name().into(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AllocMode { Normal, Snapshotting, Restoring }

pub struct Serials {
    next: Cell<i64>, used: Cell<usize>, cap: Cell<usize>, held: Cell<usize>,
    mode: Cell<AllocMode>, capped: Cell<bool>,
    inner: RefCell<BTreeMap<usize, (i64, usize)>>,
}

const HDR: usize = 16;
const LUA_MAX_BYTES: usize = 2 << 30;
const PLAIN: i64 = 0;
const AT_START: i64 = 1;
const LISTED: i64 = 2;
const SNAP: i64 = 4;

fn layout(size: usize) -> Layout { unsafe { Layout::from_size_align_unchecked(size + HDR, HDR) } }

unsafe extern "C" fn counting_alloc(ud: *mut c_void, ptr: *mut c_void, osize: usize, nsize: usize) -> *mut c_void {
    use mlua::ffi::{LUA_TFUNCTION, LUA_TTABLE, LUA_TTHREAD, LUA_TUSERDATA};
    unsafe {
        let h = &*(ud as *const Serials);
        if ptr.is_null() {
            if nsize == 0 { return std::ptr::null_mut(); }
            if nsize.saturating_add(HDR) > h.room() { h.capped.set(true); return std::ptr::null_mut(); }
            let b = std::alloc::alloc(layout(nsize));
            if b.is_null() { return b as *mut c_void; }
            let snap = if h.mode.get() == AllocMode::Snapshotting { SNAP } else { 0 };
            h.adjust(0, nsize + HDR, snap != 0);
            let kind = match osize as i32 { LUA_TTABLE | LUA_TFUNCTION => AT_START, LUA_TUSERDATA | LUA_TTHREAD => LISTED, _ => PLAIN };
            let n = if kind != PLAIN { let n = h.next.get(); h.next.set(n + 1); n } else { 0 };
            let hd = b as *mut i64;
            (*hd, *hd.add(1)) = (n, kind | snap);
            let p = b.add(HDR);
            if kind == LISTED { h.inner.borrow_mut().insert(p as usize, (n, nsize)); }
            return p as *mut c_void;
        }
        let b = (ptr as *mut u8).sub(HDR);
        let kind = *(b as *const i64).add(1);
        if nsize == 0 {
            if kind & !SNAP == LISTED { h.inner.borrow_mut().remove(&(ptr as usize)); }
            std::alloc::dealloc(b, layout(osize));
            h.adjust(osize + HDR, 0, kind & SNAP != 0);
            return std::ptr::null_mut();
        }
        if nsize > osize && nsize - osize > h.room() { h.capped.set(true); return std::ptr::null_mut(); }
        let nb = std::alloc::realloc(b, layout(osize), nsize + HDR);
        if nb.is_null() { return nb as *mut c_void; }
        h.adjust(osize, nsize, kind & SNAP != 0);
        nb.add(HDR) as *mut c_void
    }
}

impl Serials {
    fn adjust(&self, sub: usize, add: usize, is_snap: bool) {
        self.used.set(self.used.get().saturating_sub(sub) + add);
        if is_snap { self.held.set(self.held.get().saturating_sub(sub) + add); }
    }
    fn with_mode<T>(&self, mode: AllocMode, f: impl FnOnce() -> T) -> T {
        self.mode.set(mode);
        let r = f();
        self.mode.set(AllocMode::Normal);
        r
    }
    fn room(&self) -> usize {
        if self.mode.get() != AllocMode::Normal { usize::MAX } else { self.cap.get().saturating_sub(self.used.get().saturating_sub(self.held.get())) }
    }
    fn id_fn(&self, lua: &Lua) -> mlua::Result<Function> {
        let me = self as *const Serials;
        lua.create_function(move |_, v: Value| {
            let p = v.to_pointer() as usize;
            Ok(match &v {
                Value::Function(f) if f.info().what == "C" && f.info().num_upvalues == 0 => None,
                Value::Table(_) | Value::Function(_) => Some(unsafe { *((p - HDR) as *const i64) }),
                Value::UserData(_) | Value::Thread(_) => unsafe { &*me }.inner.borrow().range(..=p).next_back().filter(|(a, (_, len))| p < *a + *len).map(|(_, (n, _))| *n),
                _ => None,
            })
        })
    }
}

fn fixed_lua(libs: StdLib) -> mlua::Result<(Lua, *mut mlua::ffi::lua_State, Box<Serials>)> {
    use mlua::ffi;
    let serials = Box::new(Serials { next: Cell::new(1), inner: RefCell::new(BTreeMap::new()), used: Cell::new(0), cap: Cell::new(LUA_MAX_BYTES), held: Cell::new(0), mode: Cell::new(AllocMode::Normal), capped: Cell::new(false) });
    unsafe {
        let state = ffi::lua_newstate(counting_alloc, &*serials as *const Serials as *mut c_void, ffi::luaL_makeseed_(std::ptr::null_mut()));
        if state.is_null() { return Err(mlua::Error::runtime("could not create a Lua state")); }
        ffi::luaL_requiref(state, c"_G".as_ptr(), ffi::luaopen_base, 1);
        ffi::lua_pop(state, 1);
        let lua = Lua::get_or_init_from_ptr(state).clone();
        lua.load_std_libs(libs)?;
        Ok((lua, state, serials))
    }
}

fn with_temp_lua<T>(f: impl FnOnce(&Lua) -> mlua::Result<T>) -> mlua::Result<T> {
    let (lua, state, _s) = fixed_lua(StdLib::NONE)?;
    let r = f(&lua);
    drop(lua);
    unsafe { mlua::ffi::lua_close(state) };
    r
}

#[repr(C)]
struct TableHead { next: *const c_void, tt: u8, marked: u8, flags: u8, lsizenode: u8, asize: u32, array: *const u32 }

fn table_layout(t: &Table) -> (u32, u32) {
    unsafe { let h = &*(t.to_pointer() as *const TableHead); (h.asize, if h.asize > 0 && !h.array.is_null() { *h.array } else { 0 }) }
}

fn table_layout_reads_right() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| with_temp_lua(|lua| {
        let t: Table = lua.load("return {1, 2, 3, 4, 5, 6, 7, 8}").eval()?;
        let (before, n, after, empty) = (table_layout(&t), t.raw_len(), table_layout(&t), table_layout(&lua.create_table()?));
        Ok((before, n, after, empty) == ((8, 4), 8, (8, 8), (0, 0)))
    }).unwrap_or(false))
}

fn layout_probe(lua: &Lua) -> mlua::Result<Option<Function>> {
    if !table_layout_reads_right() { return Ok(None); }
    Ok(Some(lua.create_function(|_, t: Table| Ok(table_layout(&t)))?))
}

pub fn hash_probe() -> String {
    with_temp_lua(|lua| {
        let t = lua.create_table()?;
        for i in 0..32 { t.set(format!("k{}", i * 7919), i)?; }
        let mut o = String::new();
        for kv in t.pairs::<String, i64>() { let _ = write!(o, "{},", kv?.1); }
        Ok(o)
    }).unwrap_or_default()
}

const HASH_PROBE: &str = "31,24,5,8,28,22,12,6,19,26,4,20,1,3,30,11,0,15,14,10,9,17,7,27,2,18,13,21,16,29,23,25,";

fn hash_seed_fixed() -> bool {
    static FIXED: OnceLock<bool> = OnceLock::new();
    *FIXED.get_or_init(|| hash_probe() == HASH_PROBE)
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>().cloned().or(p.downcast_ref::<&str>().map(ToString::to_string)).unwrap_or_default()
}

fn clean_error(e: &str) -> String {
    let mut lines = e.lines();
    let msg = lines.by_ref().take_while(|l| !l.trim_start().starts_with("stack traceback")).collect::<Vec<_>>().join("\n");
    unaddressed(&located(&msg, lines.map(str::trim)).unwrap_or(msg))
}

fn located<'a>(msg: &str, mut frames: impl Iterator<Item = &'a str>) -> Option<String> {
    let (kind, name) = frames.next()?.strip_prefix("[C]: in ")?.split_once(' ')?;
    let name = name.strip_prefix('\'')?.strip_suffix('\'')?;
    let line = frames.find_map(|f| f.strip_prefix("[string \"chunk ")?.split_once("\"]:")?.1.split_once(':').map(|l| l.0.to_string()));
    let at = line.map_or_else(|| name.to_string(), |l| format!("{name} at line {l}"));
    let msg = msg.strip_prefix("runtime error: ").unwrap_or(msg);
    let converted = |m: &str| -> Option<String> {
        let (from, to) = m.strip_prefix("error converting Lua ")?.split_once(" to ")?;
        let want = match to.split(' ').next()? {
            "f32" | "f64" => "a number",
            "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize" => "a whole number",
            "table" | "Table" => "a table",
            "String" | "string" | "BorrowedStr" => "text",
            "bool" | "boolean" => "true or false",
            "function" | "Function" => "a function",
            o => o,
        };
        Some(format!("want {want}, got {from}"))
    };
    if let Some(rest) = msg.strip_prefix("bad argument #") {
        let n: usize = rest[..rest.find(|c: char| !c.is_ascii_digit())?].parse().ok()?;
        let n = if kind == "method" && n > 1 { n - 1 } else { n };
        let cause = rest.split_once(": ")?.1;
        return Some(format!("{at}: argument {n}: {}", converted(cause).unwrap_or_else(|| cause.to_string())));
    }
    if let Some(c) = converted(msg) { return Some(format!("{at}: {c}")); }
    let number = msg.split_once(": ").map_or(msg, |m| if m.0.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { m.1 } else { msg });
    (msg.starts_with("points: ") || msg.starts_with("the curve: ") || number.starts_with("want a number, got ")).then(|| format!("{at}: {msg}"))
}

fn unaddressed(e: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(e.len()), e);
    while let Some(i) = rest.find(": 0x") {
        let hex = rest[i + 4..].bytes().take_while(u8::is_ascii_hexdigit).count();
        out.push_str(&rest[..i + 2]);
        if hex >= 8 { out.push_str("(hidden)"); rest = &rest[i + 4 + hex..]; } else { rest = &rest[i + 2..]; }
    }
    out.push_str(rest);
    out
}

fn head_lines(text: &str) -> impl Iterator<Item = &str> { text.lines().map(str::trim).take_while(|l| !l.starts_with(MARK)) }
fn head_has(text: &str, mark: &str) -> bool { head_lines(text).any(|l| l == mark) }

fn head_single<T>(text: &str, mark: &str, parse: impl Fn(&str) -> Option<T>, bad: impl Fn(&str) -> String, dup: &str) -> Result<Option<T>, String> {
    let mut found = None;
    for l in head_lines(text) {
        if let Some(rest) = l.strip_prefix(mark) {
            let v = rest.strip_prefix(' ').and_then(|r| parse(r.trim())).ok_or_else(|| bad(l))?;
            if found.is_some() { return Err(dup.into()); }
            found = Some(v);
        }
    }
    Ok(found)
}

pub fn logged_box(text: &str) -> Result<Option<String>, String> {
    head_single(text, BOX_MARK, |s| (!s.is_empty()).then(|| s.to_string()),
        |l| format!("the log's line {l:?} names no box ({BOX_MARK} <name>)"),
        &format!("the log names its box twice ({BOX_MARK} lines)"))
}

pub fn logged_engine(text: &str) -> Result<u32, String> {
    Ok(head_single(text, ENGINE_MARK, |s| s.parse::<u32>().ok().filter(|&v| paint::supported_engine(v)),
        |l| format!("the log's line {l:?} names no engine this easel has ({ENGINE_MARK} <1 to {}, {}, {}, {} or {}>)", paint::ENGINE, paint::engine7::ENGINE, paint::REACH_END, paint::PIGMENT_MIXER, paint::MEASURED_MIXER),
        &format!("the log names its engine twice ({ENGINE_MARK} lines)"))?.unwrap_or(1))
}

pub fn logged_material(text: &str) -> Result<u32, String> {
    Ok(head_single(text, MATERIAL_MARK, |s| s.parse::<u32>().ok().filter(|&v| (1..=paint::skin::MATERIAL).contains(&v)),
        |l| format!("the log's line {l:?} names no material this easel has ({MATERIAL_MARK} <1 to {}>)", paint::skin::MATERIAL),
        &format!("the log names its material twice ({MATERIAL_MARK} lines)"))?.unwrap_or(0))
}

pub fn logged_width(text: &str) -> Result<usize, String> {
    Ok(head_single(text, WIDTH_MARK, |s| s.parse::<usize>().ok().filter(|v| WIDTHS.contains(v)),
        |l| format!("the log's line {l:?} names no width this easel paints at ({WIDTH_MARK} <{}>)", WIDTHS.map(|w| w.to_string()).join("|")),
        &format!("the log names its width twice ({WIDTH_MARK} lines)"))?.unwrap_or(LEGACY_WIDTH))
}

pub fn logged_sketch(text: &str) -> bool { head_has(text, SKETCH_MARK) }
pub fn logged_paper(text: &str) -> bool { head_has(text, PAPER_MARK) }
pub fn logged_drain(text: &str) -> bool { head_has(text, DRAIN_MARK) }

pub fn logged_quarter_tiles(text: &str) -> Result<bool, String> {
    let found = head_single(text, TILES_MARK, |s| (s == "quarter").then_some(()),
        |l| format!("the log's line {l:?} names no work tiles this easel has, or names them twice ({TILES_MARK} quarter, at most once)"),
        &format!("the log's line \"{TILES_MARK} quarter\" names no work tiles this easel has, or names them twice ({TILES_MARK} quarter, at most once)"))?.is_some();
    if found && logged_engine(text)? != 5 {
        return Err(format!("the log asks for quarter work tiles ({TILES_MARK} quarter), but only engine 5 paints with them"));
    }
    Ok(found)
}

pub(crate) fn exe_sibling(name: &str) -> Result<Option<(String, String)>, String> {
    let Some(f) = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).and_then(|e| e.parent().map(|d| d.join(name))).filter(|f| f.exists()) else { return Ok(None) };
    Ok(Some((std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?, f.display().to_string())))
}

pub fn configured_box() -> Result<Option<(String, String)>, String> {
    if let Some(name) = crate::studio::box_name() { return Ok(Some((name.into(), "the studio setting".into()))); }
    let from_file = match exe_sibling("box")? {
        Some((text, path)) => {
            let name = text.trim();
            if name.is_empty() || name.contains('\n') { return Err(format!("{path} holds one line, the name of a box (it holds {text:?})")); }
            Some((name.to_string(), path))
        }
        None => None,
    };
    let from_env = std::env::var("EASEL_BOX").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).map(|v| (v, "EASEL_BOX".into()));
    match (from_file, from_env) {
        (Some(f), Some(e)) if f.0 != e.0 => Err(format!("{} says box {:?} but EASEL_BOX says {:?}: set one, or both the same", f.1, f.0, e.0)),
        (Some(f), _) => Ok(Some(f)),
        (None, e) => Ok(e),
    }
}

pub fn find_box(name: &str) -> Result<Palette, String> {
    if let Some(own) = crate::studio::box_name() && name != own { return Err("this studio paints from its own box only; nothing ran".into()); }
    Palette::named_box(name).ok_or_else(|| format!("this easel has no box {name:?} (its boxes: {})", Palette::box_names().iter().map(|b| format!("{b:?}")).collect::<Vec<_>>().join(", ")))
}

pub fn box_for(log: Option<&str>) -> Result<Palette, String> {
    let configured = configured_box()?;
    let Some(text) = log else {
        let mut b = find_box(configured.as_ref().map_or(Palette::fallback_box(), |c| c.0.as_str()))?;
        (b.engine, b.drain) = (paint::MEASURED_MIXER, true);
        for &(_, _, set) in PALETTE_FLAGS { set(&mut b, true); }
        return Ok(b);
    };
    let (engine, material, adaptive_sweep, drain) = (logged_engine(text)?, logged_material(text)?, head_has(text, "--@ adaptive-sweep"), logged_drain(text));
    if material != 0 && engine < paint::PIGMENT_MIXER { return Err(format!("the log's {MATERIAL_MARK} line (engine 9's material revision) requires engine 9 or later; this log names engine {engine}; nothing ran")); }
    for (on, mark, label) in [(logged_paper(text), PAPER_MARK, "paper-and-pastel"), (drain, DRAIN_MARK, "drain")] {
        if on && engine < 5 { return Err(format!("the log's {mark} line (the {label} switch) is engine 5's and later's; this log names engine {engine}; nothing ran")); }
    }
    if adaptive_sweep && engine != 5 { return Err("the log's adaptive sweep switch requires engine 5".into()); }
    let logged = logged_box(text)?;
    let name = logged.as_deref().unwrap_or(paint::palette::DEFAULT_BOX);
    if let Some((c, from)) = &configured && c != name {
        if crate::studio::painter() { return Err("the log wasn't painted from this studio's box; nothing ran".into()); }
        let log_says = match &logged {
            Some(n) => format!("the log was painted from the box {n:?} (its {BOX_MARK} line)"),
            None => format!("the log names no box, so it was painted from the default box {name:?}"),
        };
        return Err(format!("{log_says}, but {from} says {c:?}: a painting is replayed with the box it was painted from; nothing ran"));
    }
    let mut b = find_box(name)?;
    (b.engine, b.quarter_tiles, b.adaptive_sweep, b.drain, b.material) = (engine, logged_quarter_tiles(text)?, adaptive_sweep, drain, material);
    for &(mark, _, set) in PALETTE_FLAGS { set(&mut b, head_has(text, mark)); }
    let e789 = paint::engine7::active(engine);
    for (on, label, mark) in [(b.knife_skim, "knife skim", KNIFE_SKIM_MARK), (b.glaze_film, "glaze film", GLAZE_FILM_MARK), (b.rag_lift, "rag lift", RAG_LIFT_MARK)] {
        if on && !e789 { return Err(format!("the log's {label} switch ({mark}) requires engine 7 or later")); }
    }
    for (on, mark) in [(b.blend_feather, BLEND_FEATHER_MARK), (b.brush_skim, BRUSH_SKIM_MARK)] {
        if on && !e789 { return Err(format!("the log's switch {mark:?} requires engine 7 or later")); }
    }
    if b.liquid_film_levels && engine < 4 { return Err(format!("the log's liquid film leveling switch ({LIQUID_FILM_LEVELS_MARK}) requires engine 4 or later")); }
    Ok(b)
}

pub fn parse_program(text: &str) -> Vec<String> {
    let (mut chunks, mut cur) = (Vec::new(), None::<String>);
    for l in text.lines() {
        if l.trim_start().starts_with(MARK) {
            if let Some(c) = cur.take() { chunks.push(c); }
            cur = Some(String::new());
        } else if let Some(c) = cur.as_mut() {
            c.push_str(l); c.push('\n');
        }
    }
    if let Some(c) = cur { chunks.push(c); }
    chunks.into_iter().map(|c| c.trim_end().to_string()).filter(|c| !c.trim().is_empty()).collect()
}

pub fn root() -> PathBuf {
    if let Some(r) = crate::studio::root() { return r.to_path_buf(); }
    let resolve = |r: PathBuf| r.canonicalize().unwrap_or(r);
    if let Some(r) = std::env::var_os("EASEL_ROOT").filter(|r| !r.is_empty()) { return resolve(PathBuf::from(r)); }
    if let Ok(cwd) = std::env::current_dir() && let Some(r) = cwd.ancestors().find(|d| d.join("crates/easel/Cargo.toml").is_file()) {
        return resolve(r.to_path_buf());
    }
    resolve(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

#[cfg(test)]
#[path = "../../paint/tests/support/image_tolerance.rs"]
mod image_tolerance;

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: &str = r#"canvas{size=440, aspect=1.5, linen=15, seed=2, ground={{pile={{"lead white", 3}, {"red earth", 1}}, um=110, apply="knife"}, {pile={{"lead white", 5}, {"yellow ochre", 1}}, um=60, apply="brush"}}}"#;
    const KNIFE_CANVAS: &str = r#"canvas{size=440, aspect=1.25, linen=15, seed=7, ground={{pile={{"lead white", 3}, {"yellow ochre", 1}}, um=120, apply="knife"}}}"#;

    fn as_engine(text: &str, engine: u32) -> String {
        text.replace(&format!("{ENGINE_MARK} {}", paint::MEASURED_MIXER), &format!("--@ engine {engine}")).replace(&format!("{MATERIAL_MARK} {}\n", paint::skin::MATERIAL), "")
    }
    fn state_bytes(s: &Session) -> Vec<u8> { let mut b = Vec::new(); s.canvas().unwrap().write_state(&mut b, "").unwrap(); b }
    fn replay_log(w: usize, log: &str) -> Session {
        let mut s = Session::replay_with(w, box_for(Some(log)).unwrap()).unwrap().with_paper(logged_paper(log)).unwrap();
        for c in parse_program(log) { s.run(&c).unwrap(); }
        s
    }

    #[test]
    fn rollback_is_deferred_until_the_first_edit() {
        let mut live = LiveCanvas::default();
        live.install(Some(Canvas::new_window(8, 1.0, [0.5; 3], None)));
        let old = live.optics(true);
        assert!(old.prepared_light(crate::GALLERY_LIGHT).is_some());
        assert!(std::sync::Arc::ptr_eq(&old, &live.optics(false)));
        live.rollback = Rollback::Armed(Rc::new(Cell::new(None)));
        assert_eq!(live.as_ref().unwrap().frame().w, 8);
        assert!(matches!(live.rollback, Rollback::Armed(_)));
        live.edit().unwrap();
        assert!(live.cached().is_none());
        let Rollback::Saved(first) = &live.rollback else { panic!("missing backup") };
        let ptr = std::ptr::from_ref(first.as_ref());
        live.edit().unwrap();
        assert!(matches!(&live.rollback, Rollback::Saved(saved) if std::ptr::eq(ptr, saved.as_ref())));
        live.rollback = Rollback::Failed("write error".into());
        assert!(live.try_mut().is_err());
        assert!(live.edit().is_err());
    }

    #[test]
    fn a_rollback_from_the_packed_canvas_leaves_the_same_bits() {
        let head: Vec<String> = Session::new(96).unwrap().program("p").lines().take_while(|l| !l.starts_with(MARK)).map(ToString::to_string).collect();
        let chunks = [
            "canvas{size=440, aspect=1.5, linen=15, seed=2, ground={{pile={{\"lead white\", 3}, {\"red earth\", 1}}, um=60, apply=\"knife\"}}}",
            "b = brush(\"flat\", 24)\nb:load(pile{{\"raw umber\", 1}}, 0.8)\nb:stroke({{100, 200}, {900, 200}})\nwait(30)",
            "work(rect(100, 100, 800, 500), {hand=\"body\", pile=pile{{\"bone black\", 1}, {\"lead white\", 0.3}}, coverage=1, fill=true, seed=5})\nwait(5)",
        ];
        let failing = "b:load(pile{{\"lead white\", 1}}, 0.9)\nb:stroke({{100, 400}, {900, 380}})\nif knife then k = knife{width=8} k:load(pile{{\"vermilion\", 1}}) k:scrape({{300, 300}, {600, 320}}, {pressure=1, angle=0}) end\nwait(60)\nif rag then r = rag() r:wipe({{150, 150}, {850, 160}}) end\nerror('rollback')";
        let after = "b:load(pile{{\"vermilion\", 1}, {\"lead white\", 2}}, 0.7)\nb:stroke({{120, 300}, {880, 330}})\nwait(20)";
        for engine in [1, 4, 5, paint::engine7::ENGINE, paint::PIGMENT_MIXER, paint::MEASURED_MIXER] {
            let log: String = head.iter().filter(|l| {
                let l = l.trim();
                l.starts_with(BOX_MARK) || (engine >= 5 && l == DRAIN_MARK) || (engine >= 7 && !l.starts_with(ENGINE_MARK) && l != PAPER_MARK)
            }).map(|l| format!("{l}\n")).chain([format!("{ENGINE_MARK} {engine}\n")]).collect();
            let tubes = box_for(Some(&log)).unwrap();
            let (mut failed, mut clean) = (Session::with_box(96, tubes.clone()).unwrap(), Session::with_box(96, tubes).unwrap());
            for chunk in chunks { failed.run(chunk).unwrap(); clean.run(chunk).unwrap(); }
            assert!(failed.run(failing).unwrap_err().contains("rollback"));
            assert!(!failed.stale && !failed.unrestored && state_bytes(&failed) == state_bytes(&clean));
            failed.run(after).unwrap(); clean.run(after).unwrap();
            assert_eq!((state_bytes(&failed), failed.program("p")), (state_bytes(&clean), clean.program("p")));
        }
    }

    #[test]
    fn a_subnormal_blend_stays_finite_through_a_scrape_and_wait() {
        let log = "--@ box every\n--@ engine 8\n--@ knife-skim\n--@ limbs-join-nearest\n--@ blend-feather\n--@ brush-skim\n--@ blend-at-masks\n--@ glaze-film\n--@ liquid-film-levels\n--@ rag-lift\n--@ full-palette-refuses\n--@ drain\n";
        let mut s = Session::replay_with(320, box_for(Some(log)).unwrap()).unwrap();
        s.run(r#"canvas{size=700,aspect=4/3,linen={16,14},ground={{pile={{"lead white",1}},um=70,apply="knife"}}} p=pile{{"lead white",1}} m=rect(580,270,130,200) work(m,{hand="body",pile=p,tool={kind="filbert",width=8,lay=2.5},coverage=2.5,fill=true,clip=m})"#).unwrap();
        for chunk in ["soft=m*mask(function(x,y) return x<640 and 1 or 1e-40 end)\nblend(soft,{angle=0,seed=1})", "k=knife{width=8}\nk:scrape({{644,350},{644,390}},{pressure=1,angle=0})", "wait(1)"] {
            s.run(chunk).unwrap();
            for f in s.canvas().unwrap().state_fields() {
                if let paint::state_dump::Values::F32(v) = f.values { assert!(v.iter().all(|x| x.is_finite()), "{} after {chunk}", f.name); }
            }
        }
    }

    #[test]
    fn engine_2_logs_replay_as_before() {
        let text = std::fs::read_to_string(format!("{}/tests/engine2/drying_sheet.lua", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let s = replay_log(320, &text);
        assert_eq!((s.canvas().unwrap().engine(), s.program("painting")), (2, text));
        for mode in ["normal", "gallery", "relief"] {
            let v = crate::look::View::parse(&["--mode".into(), mode.into(), "--size".into(), "320".into()]).unwrap();
            let (_, _, png) = crate::look::render(&s.canvas().unwrap(), &v).unwrap();
            let expected = image::open(format!("{}/tests/engine2/drying_sheet_{mode}.png", env!("CARGO_MANIFEST_DIR"))).unwrap().to_rgba8();
            image_tolerance::assert_close(&image::load_from_memory(&png).unwrap().to_rgba8(), &expected);
        }
    }

    #[test]
    fn new_paintings_record_the_knife_skim_and_older_logs_replay_without_it() {
        let mut live = Session::with_box(160, box_for(None).unwrap()).unwrap();
        live.run(KNIFE_CANVAS).unwrap();
        let c = live.canvas().unwrap();
        assert!(c.knife_skim() && c.blend_feather() && c.brush_skim() && c.rag_lift() && c.glaze_film() && c.liquid_film_levels() && c.material() == 0);
        let text = live.program("p");
        for (log, skims) in [(text.clone(), true), (text.replace(&format!("{KNIFE_SKIM_MARK}\n"), ""), false), (as_engine(&text, 7), true), (as_engine(&text, paint::PIGMENT_MIXER), true)] {
            let replay = replay_log(160, &log);
            assert_eq!((replay.canvas().unwrap().knife_skim(), replay.program("p")), (skims, log.clone()));
            let restored = Canvas::read_state(&mut &state_bytes(&replay)[..]).unwrap().0;
            assert_eq!((restored.engine(), restored.knife_skim()), (logged_engine(&log).unwrap(), skims));
        }
        assert!(box_for(Some(&text.replace(&format!("{ENGINE_MARK} {}", paint::MEASURED_MIXER), "--@ engine 5"))).is_err());
        let mat_log = text.replacen(&format!("\n\n{MARK} 1\n"), &format!("\n{MATERIAL_MARK} {}\n\n{MARK} 1\n", paint::skin::MATERIAL), 1);
        assert_eq!((replay_log(160, &mat_log).canvas().unwrap().material(), &state_bytes(&replay_log(160, &mat_log))[..8]), (paint::skin::MATERIAL, &b"PAINTC22"[..]));
    }

    #[test]
    fn memory_cap_and_snapshot_credit() {
        let mut s = Session::new(128).unwrap();
        s.run(CANVAS).unwrap();
        assert!(s.run("x = string.rep('x', 8 * 1024 * 1024 * 1024)").unwrap_err().contains("memory"));
        assert!(s.run("ok = pcall(string.rep, 'x', 8 * 1024 * 1024 * 1024)").unwrap_err().contains("memory"));
        assert!(!s.globals.contains_key("ok") && s.log.len() == 1);
        s.run("t = {} for i = 1, 20000 do t[i] = {i} end").unwrap();
        let snap = s.snap().unwrap();
        let taken = s._serials.held.get();
        assert!(taken > 0);
        s.lua.gc_collect().unwrap();
        assert!(s._serials.held.get() < taken);
        drop(snap);
        s.lua.gc_collect().unwrap();
        assert_eq!(s._serials.held.get(), 0);
    }
}
