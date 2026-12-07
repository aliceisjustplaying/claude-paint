//! Hand-time frames: downscaled PNGs written as hand time crosses intervals, resumable across checkpoints.

use paint::Canvas;
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::PathBuf;

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct Saved {
    identity: crate::replay_checkpoint::Identity,
    every: f64,
    width: u32,
    light: Option<(f32, f32)>,
    base: Option<f64>,
    next: f64,
    hand: f64,
    written: usize,
    ticks: usize,
    chunk: usize,
}

pub struct Recorder {
    every: f64,
    dir: PathBuf,
    width: u32,
    light: Option<(f32, f32)>,
    base: Option<f64>,
    next: f64,
    pub hand: f64,
    pub written: usize,
    pub ticks: usize,
    pub chunk: usize,
    index: Option<std::fs::File>,
    saved: Option<(usize, crate::replay_checkpoint::Identity)>,
    pub err: Option<String>,
}

thread_local! {
    static REC: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
pub enum Kind { Tick, Chunk, Final }

fn install_hook() {
    paint::tally::hand_hook::set(Some(Box::new(|c: &Canvas| observe(c, c.tally().clocked))));
}

fn frame_num(p: &std::path::Path) -> Option<usize> {
    (p.extension().is_some_and(|e| e == "png")).then(|| p.file_stem()?.to_str()?.parse().ok()).flatten()
}

pub fn start(every: f64, dir: PathBuf, width: u32, light: Option<(f32, f32)>, resume: Option<(usize, crate::replay_checkpoint::Identity)>) -> Result<(), String> {
    if !(every.is_finite() && every > 0.0) { return Err(format!("--frames-every {every}: want seconds > 0")); }
    if width < 16 { return Err(format!("--frame-width {width}: want at least 16 px")); }
    let rec = match resume {
        None => {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
                let p = entry.map_err(|e| e.to_string())?.path();
                if frame_num(&p).is_some() { std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?; }
            }
            let mut index = std::fs::File::create(dir.join("frames.tsv")).map_err(|e| e.to_string())?;
            writeln!(index, "file\thand_secs\tticks\tchunks_done\tkind").map_err(|e| e.to_string())?;
            std::fs::File::create(dir.join("frames.states")).map_err(|e| e.to_string())?;
            Recorder { every, dir, width, light, base: None, next: every, hand: 0.0, written: 0, ticks: 0, chunk: 0, index: Some(index), saved: None, err: None }
        }
        Some((done, identity)) => resumed(every, dir, width, light, done, &identity)?,
    };
    REC.with(|r| *r.borrow_mut() = Some(rec));
    install_hook();
    Ok(())
}

fn resumed(every: f64, dir: PathBuf, width: u32, light: Option<(f32, f32)>, done: usize, identity: &crate::replay_checkpoint::Identity) -> Result<Recorder, String> {
    let states = dir.join("frames.states");
    let file = std::fs::File::open(&states).map_err(|e| format!("{}: {e} (frames can't resume)", states.display()))?;
    let mut saved = None;
    for line in std::io::BufReader::new(file).lines() {
        let Ok(s) = serde_json::from_str::<Saved>(&line.map_err(|e| e.to_string())?) else { break };
        if s.chunk == done { saved = Some(s); break; }
    }
    let s = saved.ok_or_else(|| format!("{}: no frames state after chunk {done}; frames can't resume", states.display()))?;
    if &s.identity != identity {
        return Err("replay checkpoint: source, executable, width or engine environment differs; refusing resume".into());
    }
    if s.every != every || s.width != width || s.light != light {
        return Err("frames: --frames-every, --frame-width and the light must match the replay being resumed".into());
    }
    let tsv = dir.join("frames.tsv");
    let text = std::fs::read_to_string(&tsv).map_err(|e| format!("{}: {e}", tsv.display()))?;
    let kept: Vec<&str> = text.lines().take(s.written + 1).collect();
    if kept.len() != s.written + 1 {
        return Err(format!("{}: fewer frames than the state after chunk {done} records", tsv.display()));
    }
    for (i, row) in kept.iter().skip(1).enumerate() {
        let name = format!("{:05}.png", i + 1);
        if row.split('\t').next() != Some(name.as_str()) {
            return Err(format!("{}: fewer frames than the state after chunk {done} records", tsv.display()));
        }
        let path = dir.join(name);
        if !std::fs::metadata(&path).map_err(|e| format!("{}: {e} (frames can't resume)", path.display()))?.is_file() {
            return Err(format!("{}: frames can't resume", path.display()));
        }
    }
    replace(&tsv, &(kept.join("\n") + "\n"))?;
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if frame_num(&p).is_some_and(|n| n > s.written) {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    let lines: String = std::fs::read_to_string(&states).map_err(|e| e.to_string())?.lines()
        .take_while(|l| serde_json::from_str::<Saved>(l).is_ok_and(|x| x.chunk <= done))
        .map(|l| format!("{l}\n")).collect();
    replace(&states, &lines)?;
    let index = std::fs::OpenOptions::new().append(true).open(&tsv).map_err(|e| e.to_string())?;
    Ok(Recorder { every, dir, width, light, base: s.base, next: s.next, hand: s.hand, written: s.written, ticks: s.ticks, chunk: s.chunk, index: Some(index), saved: Some((done, identity.clone())), err: None })
}

pub fn retry(recorder: &mut Option<Recorder>) -> Result<(), String> {
    let Some(rec) = recorder.as_ref() else { return Ok(()) };
    let (base, next, hand, ticks) = (rec.base, rec.next, rec.hand, rec.ticks);
    start(rec.every, rec.dir.clone(), rec.width, rec.light, rec.saved.clone())?;
    let mut restored = stop().unwrap();
    (restored.base, restored.next, restored.hand, restored.ticks) = (base, next, hand, ticks);
    *recorder = Some(restored);
    Ok(())
}

pub fn stop() -> Option<Recorder> {
    paint::tally::hand_hook::set(None);
    REC.with(|r| r.borrow_mut().take())
}

pub fn with<R>(recorder: &mut Option<Recorder>, f: impl FnOnce() -> R) -> R {
    let previous = stop();
    REC.with(|r| *r.borrow_mut() = recorder.take());
    install_hook();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    *recorder = stop();
    REC.with(|r| *r.borrow_mut() = previous);
    if REC.with(|r| r.borrow().is_some()) { install_hook(); }
    match result { Ok(v) => v, Err(p) => std::panic::resume_unwind(p) }
}

pub fn begin(c: &Canvas) {
    REC.with(|r| { if let Some(rec) = r.borrow_mut().as_mut() { rec.base = Some(c.tally().secs); } });
}

pub fn after_verb(c: &Canvas) { observe(c, c.tally().secs); }

fn observe(c: &Canvas, secs: f64) {
    REC.with(|r| {
        let mut g = r.borrow_mut();
        let Some(rec) = g.as_mut() else { return };
        let Some(base) = rec.base else { return };
        let h = (secs - base).max(rec.hand);
        rec.hand = h;
        if h < rec.next { return; }
        let n = ((h - rec.next) / rec.every).floor() as usize + 1;
        rec.next += n as f64 * rec.every;
        rec.ticks += n;
        rec.write(c, n, Kind::Tick);
    });
}

pub fn chunk_end(c: Option<&Canvas>, n: usize, identity: &crate::replay_checkpoint::Identity) -> Result<(), String> {
    REC.with(|r| {
        let mut g = r.borrow_mut();
        let Some(rec) = g.as_mut() else { return Ok(()) };
        rec.chunk = n;
        if let Some(c) = c { rec.write(c, 0, Kind::Chunk); }
        if let Some(e) = rec.err.clone() { return Err(format!("frames: {e}")); }
        if let Err(e) = rec.save_state(identity) {
            rec.err = Some(e.clone());
            return Err(format!("frames: {e}"));
        }
        rec.saved = Some((n, identity.clone()));
        Ok(())
    })
}

fn replace(path: &std::path::Path, text: &str) -> Result<(), String> {
    crate::save::atomic_write(path, |f| f.write_all(text.as_bytes()).map_err(|e| e.to_string()))
}

pub fn finish(c: &Canvas) {
    REC.with(|r| { if let Some(rec) = r.borrow_mut().as_mut() { rec.write(c, 0, Kind::Final); } });
}

impl Recorder {
    fn save_state(&mut self, identity: &crate::replay_checkpoint::Identity) -> Result<(), String> {
        if let Some(ix) = self.index.as_mut() { ix.sync_data().map_err(|e| e.to_string())?; }
        let saved = Saved { identity: identity.clone(), every: self.every, width: self.width, light: self.light, base: self.base, next: self.next, hand: self.hand, written: self.written, ticks: self.ticks, chunk: self.chunk };
        let line = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
        let p = self.dir.join("frames.states");
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        writeln!(f, "{line}").and_then(|_| f.sync_data()).map_err(|e| format!("{}: {e}", p.display()))
    }

    fn write(&mut self, c: &Canvas, ticks: usize, kind: Kind) {
        if self.err.is_none() && let Err(e) = self.try_write(c, ticks, kind) { self.err = Some(e); }
    }

    fn try_write(&mut self, c: &Canvas, ticks: usize, kind: Kind) -> Result<(), String> {
        let f = c.window();
        let px = match self.light { Some((az, el)) => c.seen_lit(az, el, 1.0), None => c.seen() };
        let img = image::RgbImage::from_raw(f.w as u32, f.h as u32, crate::output::rgb8(&px, f.w)).ok_or("frame: bad buffer")?;
        let w = self.width.min(f.w as u32);
        let h = ((f.h as f64 * w as f64 / f.w as f64).round() as u32).max(1);
        let small = if w == f.w as u32 { img } else { crate::output::thumbnail(&img, w, h) };
        self.written += 1;
        let name = format!("{:05}.png", self.written);
        let p = self.dir.join(&name);
        small.save(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let kind = match kind { Kind::Tick => "tick", Kind::Chunk => "chunk", Kind::Final => "final" };
        if let Some(ix) = self.index.as_mut() {
            writeln!(ix, "{name}\t{:.1}\t{ticks}\t{}\t{kind}", self.hand, self.chunk).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
