//! easel: a live Lua painting session over the claude-paint engine.

mod api;
mod board;
mod check;
mod depth;
mod display;
mod draw_edges;
mod draw_outline;
mod finish;
mod form;
mod frames;
mod ground_cache;
mod legacy;
mod live_frames;
mod look;
#[cfg(feature = "render-snapshot")]
mod optical;
mod output;
#[cfg(feature = "state-store")]
mod painting_store;
mod palette_look;
mod pass_feedback;
mod replay_checkpoint;
mod save;
mod session;
mod state_dump;
mod studio;
mod time;
mod world;

use paint::Canvas;
use save::fnv1a;
use session::{Session, parse_program, root};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const LIVE_WIDTH: usize = 2400;
const PAINTING: &str = "painting";
const MAX_REQUEST: usize = 64 << 20;
const LOCK_ON_STDIN: &str = "EASEL_LOCK_ON_STDIN";
const STARTING: &str = "the easel is starting; retry in a moment";
const REBUILDING: &str = "the easel is rebuilding from the log; retry after it finishes";
const HOLD_HALF: f32 = 120.0;
pub const GALLERY_LIGHT: (f32, f32) = (115.0, 55.0);

const PAINTER_USAGE: &str = "easel: a live painting session (see notes/easel_guide.md)

  easel open          start or reattach; replays paintings/lua/painting.lua if it exists
  easel do '<lua>'  |  easel do -f chunk.lua  |  easel do - (stdin)     [--look] also looks afterwards
  easel look [--crop x0,y0,x1,y1] [--mode value,squint,edges,mirror,relief,gallery] [--light az,el] [--grid [step]] [--size 1000] [--mask name[,name]]
             [--survey]   the whole canvas at full detail, in tiles
             [--compare <earlier look png>]   that look beside this one
             [--ref <picture>]   the motif (a photo or study in the studio) beside the canvas, same view
             [--hold <knife or pile> --at x,y]   (speculative) the loaded knife held up to the canvas there
             [--hold <stick> --at x,y [--pose force,alt,azimuth[,roll] | --side direction]]   with paper and pastel: where a pastel stick held there would touch
  easel look --palette   the palette board: every heap knifed out thick and smeared thin across a black stripe
  easel probe --at x,y | --crop x0,y0,x1,y1   the paint there: color and value (sRGB 0-255), in gallery light too, and its drying
  easel log           the painting so far (= paintings/lua/painting.lua)
  easel status        chunks, width, canvas
  easel globals       the painting's globals, one a line: chunk that last set it, name, what it holds
  easel save [path] [--light az,el | --gallery]   the canvas as a PNG inside the studio (default out/easel/painting/painting.png), lit on its relief if asked
  easel frames on|off save a look after every chunk
  easel close         end the session (the log stays)
  easel note '<text>' | easel note - (stdin)    append a dated entry to notes/journal.md
  easel tubes [--markdown]   the tubes in the box (--markdown: as a table)";

const DEVELOPER_USAGE: &str = "easel: a live painting session (see notes/easel_guide.md)

  easel open <name>    start or reattach; replays paintings/lua/<name>.lua if it exists
                      (a new session named sketch... is a sketch, 600px)
  easel do '<lua>'  |  easel do -f chunk.lua  |  easel do - (stdin)     [--look] also looks afterwards
  easel look [--crop x0,y0,x1,y1] [--mode value,squint,edges,mirror,relief,gallery] [--light az,el] [--grid [step]] [--size 1000] [--mask name[,name]]
             [--survey]   the whole canvas at full detail, in tiles
             [--compare <earlier look png>]   that look beside this one
             [--ref <picture>]   the motif (a photo or study in the studio) beside the canvas, same view
             [--hold <knife or pile> --at x,y]   (speculative) the loaded knife held up to the canvas there
             [--hold <stick> --at x,y [--pose force,alt,azimuth[,roll] | --side direction]]   with paper and pastel: where a pastel stick held there would touch
  easel look --palette   the palette board: every heap knifed out thick and smeared thin across a black stripe
  easel probe --at x,y | --crop x0,y0,x1,y1   the paint there: color and value (sRGB 0-255), in gallery light too, and its drying
  easel log           the session so far (= paintings/lua/<name>.lua)
  easel status        chunks, width, canvas
  easel globals       the painting's globals, one a line: chunk that last set it, name, what it holds
  easel save [path] [--light az,el | --gallery]   the canvas as a PNG inside the studio (default out/easel/<name>/<name>.png), lit on its relief if asked
  easel frames on|off save a look after every chunk
  easel check         replay the log from scratch and compare with the live canvas
  easel close         end the session (the log stays)
  easel note '<text>' | easel note - (stdin)    append a dated entry to notes/journal.md
  easel run <file.lua> [--out path.png] [--light az,el | --gallery] [--look] [--state-digest digests.txt]
                      replay at its width and write the PNG
      [--checkpoint-out path.ckpt]   export the final finishable state after success
      [--frames-every <s> --frames-dir <dir> [--frame-width 1000]]   and a frame per <s> of hand time
      [--width <px>]   replay narrower, a preview for development (not the painting)
  easel finish <save> <out.png> [--log painting.lua] [--coats C] [--no-varnish] [--no-cracks] [--relief]
                      finish a closed session's save (out/easel/<name>/live.ckpt) without a replay
  easel render-checkpoint <save.ckpt[.zst]> <out.png> [--mode color|gallery|relief] [--look] [--log painting.lua]
                      render saved state without replay or aging (default gallery; --look uses look sizing)
  easel tubes [--markdown]   the tubes in the box a new painting takes (--markdown: as a table)

  A new painting takes its box from a file `box` next to this executable, else EASEL_BOX,
  else the default tube box; its log names the box (a line \"--@ box <name>\"), and every
  replay of the log uses that box.

  A new painting is 2400 px wide, or the width in a file `width` next to this executable,
  else EASEL_WIDTH (2400 or 4800); a log
  painted at another width names it (a line \"--@ width <px>\"), and every replay uses it.

  -s <name> (or EASEL_SESSION) picks the session; default: the last opened.";

const RUN_USAGE: &str = "run <file.lua> [--out path.png] [--light az,el | --gallery] [--look] [--checkpoint-out path.ckpt] [--state-digest digests.txt] [--replay-checkpoint replay.ckpt [--require-replay-checkpoint] [--checkpoint-at N,M,...] [--until-chunk N] [--for-minutes M]] [--frames-every <s> --frames-dir <dir> [--frame-width 1000]] [--width <px>] (replays at the width it was painted at, 2400px or the width its head names, a sketch 600px, unless --width: a smaller preview for development, not the painting)";
const RENDER_CHECKPOINT_USAGE: &str = "render-checkpoint <save.ckpt[.zst]> <out.png> [--mode color|gallery|relief] [--look] [--log painting.lua]";
const FINISH_USAGE: &str = "finish <save file> <out.png> [--log painting.lua] [--coats C] [--no-varnish] [--no-cracks] [--relief]\n       finish --print-chunk [--coats C] [--no-varnish] [--no-cracks] [--relief]";

fn width_for(name: &str, log: Option<&str>) -> Result<usize, String> {
    match log {
        Some(text) if session::logged_sketch(text) => Ok(session::SKETCH_WIDTH),
        Some(text) => session::logged_width(text),
        None if name.starts_with("sketch") => Ok(session::SKETCH_WIDTH),
        None => configured_width(),
    }
}

fn configured_width() -> Result<usize, String> {
    let file = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).and_then(|e| e.parent().map(|d| d.join("width")));
    let from_file = match file {
        Some(f) if f.exists() => Some((std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?, f.display().to_string())),
        _ => None,
    };
    let parse = |v: &str, from: &str| {
        v.trim().parse::<usize>().ok().filter(|w| session::WIDTHS.contains(w))
            .ok_or_else(|| format!("{from} says width {:?}: want one of {:?}", v.trim(), session::WIDTHS))
    };
    let f = from_file.as_ref().map(|(t, p)| parse(t, p)).transpose()?;
    let env = std::env::var("EASEL_WIDTH").ok();
    let e = env.as_deref().filter(|v| !v.trim().is_empty()).map(|v| parse(v, "EASEL_WIDTH")).transpose()?;
    match (f, e) {
        (Some(a), Some(b)) if a != b => Err(format!("the width file says {a} but EASEL_WIDTH says {b}: set one, or both the same")),
        (Some(w), _) | (None, Some(w)) => Ok(w),
        (None, None) => Ok(LIVE_WIDTH),
    }
}

fn main() -> ExitCode {
    if let Err(e) = studio::load() { eprintln!("{e}"); return ExitCode::FAILURE; }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let name = match take_session(&mut args) { Ok(n) => n, Err(e) => { eprintln!("{e}"); return ExitCode::FAILURE; } };
    let Some(cmd) = args.first().cloned() else { print_usage(); return ExitCode::SUCCESS; };
    let rest = &args[1..];
    let r = match cmd.as_str() {
        "open" => open(rest),
        "serve" => serve(rest),
        "run" => run(rest),
        "render-checkpoint" => render_checkpoint(rest),
        #[cfg(feature = "state-store")]
        "render-state" => render_state(rest),
        #[cfg(feature = "render-snapshot")]
        "snapshot-state" => optical::export(rest),
        #[cfg(feature = "render-snapshot")]
        "render-snapshot" => optical::render(rest),
        #[cfg(feature = "render-snapshot")]
        "snapshot-companions" => optical::companions(rest),
        "finish" => finish_cmd(rest),
        "note" => note(rest, name),
        "lock-journal" => lock_journal(),
        "tubes" => tubes(rest),
        "hash-probe" => { println!("{}", session::hash_probe()); Ok(()) }
        "help" | "-h" | "--help" => { print_usage(); Ok(()) }
        "do" | "look" | "probe" | "log" | "status" | "globals" | "save" | "frames" | "close" | "check" => client(&cmd, rest, name),
        o => Err(format!("easel: no command {o:?}\n\n{}", usage())),
    };
    match r { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("{e}"); ExitCode::FAILURE } }
}

fn print_usage() {
    println!("{}", usage());
    if studio::painter() { return; }
    #[cfg(feature = "state-store")]
    println!("\n  run … --state-store DIR [--state-budget-mib N]   publish each successful chunk\n  render-state DIR out.png [--mode color|gallery|relief] [--look]   open the committed revision\n  EASEL_STATE_SESSION=<name> opts that live painting into per-chunk state publication");
    #[cfg(feature = "render-snapshot")]
    println!("\n  snapshot-state DIR out.view   export compact optics of the committed revision\n  render-snapshot out.view out.png [--mode color|gallery|relief] [--light az,el,strength] [--crop x0,y0,x1,y1]\n  snapshot-companions out.view CACHE [--gallery-light az,el,strength] [--relief-light az,el,strength] [--crop x0,y0,x1,y1] [--cache-budget-mib N]");
}

fn usage() -> &'static str { if studio::painter() { PAINTER_USAGE } else { DEVELOPER_USAGE } }

fn take_session(args: &mut Vec<String>) -> Result<Option<String>, String> {
    if studio::painter() {
        if let Some(a) = args.iter().find(|a| *a == "-s" || *a == "--session" || a.starts_with("--session=")) {
            return Err(format!("easel: no option {a:?}: this studio has one painting, there are no sessions to pick\n\n{}", usage()));
        }
        return Ok(Some(PAINTING.to_string()));
    }
    let mut name: Option<String> = std::env::var("EASEL_SESSION").ok();
    if let Some(i) = args.iter().position(|a| a == "-s" || a == "--session") && i + 1 < args.len() {
        name = Some(args.remove(i + 1));
        args.remove(i);
    }
    Ok(name)
}

fn session_dir(name: &str) -> PathBuf { root().join("out/easel").join(name) }
fn log_path(name: &str) -> PathBuf { root().join("paintings/lua").join(format!("{name}.lua")) }
fn witness_path(name: &str) -> PathBuf { session_dir(name).join("committed.lua") }
fn lock_path(name: &str) -> PathBuf { session_dir(name).join("lock") }
fn journal_path() -> PathBuf { root().join("notes/journal.md") }
fn journal_lock_path() -> PathBuf { root().join("out/easel/journal.lock") }
fn scratch_name(name: &str) -> String { if name == "painting" { "scratch".into() } else { format!("{name}-scratch") } }
fn flag(args: &[String], f: &str) -> Option<String> { args.iter().position(|a| a == f).and_then(|i| args.get(i + 1).cloned()) }

fn sock_path(name: &str) -> PathBuf {
    let dir = session_dir(name);
    let p = dir.join("sock");
    if p.as_os_str().len() < 100 { return p; }
    let file = format!("{:016x}.sock", fnv1a(dir.as_os_str().as_encoded_bytes()));
    let Some(uid) = dir.ancestors().find_map(|a| std::fs::metadata(a).ok()).map(|m| std::os::unix::fs::MetadataExt::uid(&m)) else { return p };
    for base in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        let private = base.join(format!("easel-{uid}"));
        let s = private.join(&file);
        if s.as_os_str().len() < 100 && private_dir(&private, uid) { return s; }
    }
    p
}

fn private_dir(dir: &Path, uid: u32) -> bool {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0)
}

fn valid_name(n: &str) -> Result<(), String> {
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("session name {n:?}: letters, digits, _ and - only"));
    }
    Ok(())
}

fn tubes(args: &[String]) -> Result<(), String> {
    let md = match args {
        [] => false,
        [a] if a == "--markdown" => true,
        _ => return Err("tubes [--markdown]".into()),
    };
    let b = session::box_for(None)?;
    if md { print!("{}", b.table()); } else { for t in &b.tubes { println!("{}", t.name); } }
    Ok(())
}

fn journal_entry(clock: f64, text: &str) -> String {
    let mut lines = text.trim_end().lines();
    let mut s = format!("- {}: {}\n", time::time_of_day(clock), lines.next().unwrap_or("").trim_end());
    for l in lines {
        if l.trim().is_empty() { s.push('\n'); } else { s.push_str("  "); s.push_str(l.trim_end()); s.push('\n'); }
    }
    s
}

fn note(args: &[String], name: Option<String>) -> Result<(), String> {
    let text = match args.first().map(|s| s.as_str()) {
        Some("-") => { let mut b = String::new(); std::io::stdin().read_to_string(&mut b).map_err(|e| e.to_string())?; b }
        Some(_) => args.join(" "),
        None => return Err("note: give text".into()),
    };
    let (ok, body) = request(&current(name)?, "note", &[], text.as_bytes())?;
    if !ok { return Err(body); }
    print!("{body}");
    Ok(())
}

fn lock_journal() -> Result<(), String> {
    use std::os::{fd::AsFd, unix::fs::MetadataExt};
    let p = journal_lock_path();
    let f = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?);
    let (held, want) = (f.metadata().map_err(|e| e.to_string())?, std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?);
    if (held.dev(), held.ino()) != (want.dev(), want.ino()) { return Err(format!("lock-journal: stdin isn't {}", p.display())); }
    f.lock().map_err(|e| format!("{}: {e}", p.display()))
}

fn append_note(clock: f64, text: &str) -> Result<String, String> {
    if text.trim().is_empty() { return Err("note: empty".into()); }
    let p = journal_path();
    let dir = p.parent().unwrap();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = journal_lock_path();
    std::fs::create_dir_all(lock.parent().unwrap()).map_err(|e| e.to_string())?;
    let held = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    held.lock().map_err(|e| format!("{}: {e}", lock.display()))?;
    let real = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
    let mut journal = match std::fs::read(&real) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    if journal.last().is_some_and(|&b| b != b'\n') { journal.push(b'\n'); }
    journal.extend_from_slice(journal_entry(clock, text).as_bytes());
    use std::os::unix::fs::PermissionsExt;
    let mut pending = tempfile::Builder::new().prefix(".journal.pending-").permissions(std::fs::Permissions::from_mode(0o666)).tempfile_in(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let staged = pending.path().to_path_buf();
    if let Ok(m) = std::fs::metadata(&real) { pending.as_file().set_permissions(m.permissions()).map_err(|e| format!("{}: {e}", staged.display()))?; }
    pending.write_all(&journal).and_then(|_| pending.as_file().sync_all()).map_err(|e| format!("{}: {e}", staged.display()))?;
    pending.persist(&real).map_err(|e| format!("{}: {}", p.display(), e.error))?;
    std::fs::File::open(real.parent().unwrap_or(dir)).and_then(|d| d.sync_all()).map_err(|e| e.to_string())?;
    Ok(format!("noted in {}\n", p.display()))
}

// ---------------------------------------------------------------- protocol & client

fn send_request(s: &mut impl Write, head: &[u8], payload: &[u8]) -> std::io::Result<()> {
    let mut buf = format!("{}\n", head.len() + payload.len()).into_bytes();
    buf.extend_from_slice(head);
    buf.extend_from_slice(payload);
    s.write_all(&buf)?;
    s.flush()
}

fn read_request(s: &mut impl Read) -> Result<Vec<u8>, String> {
    let mut len = Vec::new();
    let mut b = [0u8; 1];
    loop {
        if s.read(&mut b).map_err(|e| format!("the client didn't send its request within 60 s ({e})"))? == 0 {
            return Err("the client closed before sending a request".into());
        }
        if b[0] == b'\n' { break; }
        if !b[0].is_ascii_digit() || len.len() >= 20 {
            return Err("the request has no length line: the easel client and server are different versions; close and reopen the easel".into());
        }
        len.push(b[0]);
    }
    let n: usize = std::str::from_utf8(&len).ok().and_then(|t| t.parse().ok()).ok_or("the request's length line is empty")?;
    if n > MAX_REQUEST { return Err(format!("a request of {n} bytes is more than the easel reads ({MAX_REQUEST})")); }
    let mut req = vec![0u8; n];
    s.read_exact(&mut req).map_err(|e| format!("the client didn't send its whole request within 60 s ({e})"))?;
    Ok(req)
}

fn request(name: &str, cmd: &str, args: &[String], payload: &[u8]) -> Result<(bool, String), String> {
    let not_running = || if studio::painter() { "no painting open: easel open".to_string() } else { format!("no easel session {name:?} running: easel open {name}") };
    let mut s = UnixStream::connect(sock_path(name)).map_err(|_| not_running())?;
    let mut head = cmd.to_string();
    for a in args { head.push('\t'); head.push_str(&a.replace(['\t', '\n'], " ")); }
    head.push('\n');
    send_request(&mut s, head.as_bytes(), payload).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    if resp.is_empty() { return Err(format!("the easel closed without answering {cmd:?}")); }
    let (status, body) = resp.split_once('\n').unwrap_or((&resp, ""));
    Ok((status == "ok", body.to_string()))
}

fn current(name: Option<String>) -> Result<String, String> {
    if let Some(n) = name { return Ok(n); }
    std::fs::read_to_string(root().join("out/easel/current")).map(|s| s.trim().to_string()).map_err(|_| "no session: easel open <name> first (or pass -s <name>)".to_string())
}

fn client(cmd: &str, args: &[String], name: Option<String>) -> Result<(), String> {
    let name = current(name)?;
    let mut args = args.to_vec();
    let mut payload = Vec::new();
    if cmd == "do" {
        let look = args.iter().position(|a| a == "--look").map(|i| args.remove(i)).is_some();
        let target: Vec<String> = args.iter().filter(|a| *a == "--scratch" || *a == "--new").cloned().collect();
        args.retain(|a| a != "--scratch" && a != "--new");
        payload = match args.first().map(|s| s.as_str()) {
            Some("-f") => std::fs::read(args.get(1).ok_or("do -f <file>")?).map_err(|e| e.to_string())?,
            Some("-") => { let mut b = Vec::new(); std::io::stdin().read_to_end(&mut b).map_err(|e| e.to_string())?; b }
            Some(src) => src.as_bytes().to_vec(),
            None => return Err("do: give a chunk: easel do '<lua>' | -f file.lua | - (stdin)".into()),
        };
        args = if look { vec!["--look".into()] } else { vec![] };
        args.extend(target);
    }
    let (ok, body) = request(&name, cmd, &args, &payload)?;
    if ok { print!("{body}"); Ok(()) } else { Err(body.trim_end().to_string()) }
}

fn open_name(args: &[String]) -> Result<String, String> {
    if studio::painter() {
        if let Some(a) = args.first() { return Err(format!("open: this studio has one painting; easel open takes no name or option (got {a:?})")); }
        return Ok(PAINTING.to_string());
    }
    let name = args.first().filter(|a| !a.starts_with('-')).ok_or("open <name>")?.clone();
    valid_name(&name)?;
    if args.len() != 1 { return Err("open: no width option (a log replays at its own width; a file `width` beside the easel, or EASEL_WIDTH, sets a new painting's)".into()); }
    Ok(name)
}

fn set_current(name: &str) -> Result<(), String> {
    if !studio::painter() { std::fs::write(root().join("out/easel/current"), name).map_err(|e| e.to_string())?; }
    Ok(())
}

fn try_lock(name: &str) -> Result<Option<std::fs::File>, String> {
    let p = lock_path(name);
    let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", p.display())),
    }
}

fn replaying(status: &str) -> bool { status.starts_with("rebuilding from the log (") || status.starts_with(STARTING) }

fn show_startup_progress(log: &str, shown: &mut usize) -> Result<bool, String> {
    if log.len() < *shown { *shown = 0; }
    let Some(end) = log[*shown..].rfind('\n').map(|i| *shown + i + 1) else { return Ok(false) };
    for line in log[*shown..end].lines() {
        if line.starts_with("warning: replay checkpoint") { eprintln!("{line}"); }
        else if line.starts_with("resuming ") || line.starts_with("resumed ") || line.starts_with("reconstructed ") || line.starts_with("warning") { println!("{line}"); }
    }
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    *shown = end;
    Ok(true)
}

fn open(args: &[String]) -> Result<(), String> {
    let name = open_name(args)?;
    let dir = session_dir(&name);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if let Ok((ok, st)) = request(&name, "status", &[], &[]) && !replaying(&st) {
        if !ok { return Err(st); }
        set_current(&name)?;
        print!("reattached to {name:?}: {st}");
        return Ok(());
    }
    let (mut started, mut shown, mut last_progress) = (false, 0usize, Instant::now());
    let width = std::fs::read_to_string(log_path(&name)).ok().and_then(|t| session::logged_width(&t).ok()).unwrap_or(LIVE_WIDTH);
    let stall = (session::chunk_limit_for(width) + Duration::from_secs(600)).max(Duration::from_secs(1800));
    loop {
        if let Some(lock) = try_lock(&name)? {
            if started {
                if let Ok(log) = std::fs::read_to_string(dir.join("server.log")) && log.contains("easel: fatal") { return Err(log); }
                return Err(format!("the session's server stopped without saying why; see {}", dir.join("server.log").display()));
            }
            let _ = std::fs::remove_file(sock_path(&name));
            let log = std::fs::File::create(dir.join("server.log")).map_err(|e| e.to_string())?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            use std::os::unix::process::CommandExt;
            std::process::Command::new(exe)
                .args(["serve", &name])
                .env(LOCK_ON_STDIN, "1")
                .stdin(lock)
                .stdout(log.try_clone().map_err(|e| e.to_string())?)
                .stderr(log)
                .process_group(0)
                .spawn()
                .map_err(|e| format!("could not start the session: {e}"))?;
            (started, shown) = (true, 0);
        }
        std::thread::sleep(Duration::from_millis(100));
        let log = std::fs::read_to_string(dir.join("server.log")).unwrap_or_default();
        if show_startup_progress(&log, &mut shown)? { last_progress = Instant::now(); }
        if let Ok((ok, st)) = request(&name, "status", &[], &[]) && !replaying(&st) {
            if !ok { return Err(st); }
            show_startup_progress(&std::fs::read_to_string(dir.join("server.log")).unwrap_or_default(), &mut shown)?;
            set_current(&name)?;
            print!("easel {name:?} open: {st}");
            return Ok(());
        }
        if started && log.contains("easel: fatal") { return Err(log); }
        if last_progress.elapsed() > stall {
            return Err(format!("session made no replay progress for {} minutes; see {}", stall.as_secs() / 60, dir.join("server.log").display()));
        }
    }
}

fn serve_lock(name: &str) -> Result<std::fs::File, String> {
    let on_stdin = std::env::var_os(LOCK_ON_STDIN).is_some();
    // SAFETY: read and removed before starting any thread
    unsafe { std::env::remove_var(LOCK_ON_STDIN) };
    let lock = if on_stdin {
        use std::os::{fd::AsFd, unix::fs::MetadataExt};
        let f = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?);
        let (held, want) = (f.metadata().map_err(|e| e.to_string())?, std::fs::metadata(lock_path(name)).map_err(|e| e.to_string())?);
        if (held.dev(), held.ino()) != (want.dev(), want.ino()) { return Err(format!("{LOCK_ON_STDIN} is set but stdin isn't {}", lock_path(name).display())); }
        f.try_lock().map_err(|e| format!("{}: {e}", lock_path(name).display()))?;
        f
    } else {
        std::fs::create_dir_all(session_dir(name)).map_err(|e| e.to_string())?;
        loop {
            if let Some(f) = try_lock(name)? { break f; }
            let (tx, rx) = std::sync::mpsc::channel();
            let owner = name.to_string();
            std::thread::spawn(move || { let _ = tx.send(request(&owner, "status", &[], &[])); });
            let response = rx.recv_timeout(Duration::from_millis(250));
            if let Some(f) = try_lock(name)? { break f; }
            if !matches!(response, Ok(Err(_))) {
                let pid = std::fs::read_to_string(lock_path(name)).unwrap_or_default();
                return Err(format!("another easel serves session {name:?} (pid {}); nothing ran", pid.trim()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let mut f = &lock;
    let _ = f.set_len(0).and_then(|_| writeln!(f, "{}", std::process::id()));
    Ok(lock)
}

// ---------------------------------------------------------------- server

struct Server {
    name: String,
    build: u64,
    s: Session,
    frames: bool,
    replay: replay_checkpoint::Live,
    hand_frames: Option<frames::Recorder>,
    written: Option<String>,
    replayed: usize,
    scratch: Option<Box<Server>>,
    display: Option<std::rc::Rc<display::Pool>>,
    #[cfg(feature = "state-store")]
    committed: Option<painting_store::PaintingStore>,
    #[cfg(feature = "state-store")]
    state_failed: bool,
}

type Waiting = Vec<(UnixStream, Vec<u8>)>;

fn replay_status(done: &AtomicUsize, total: &AtomicUsize) -> Result<String, String> {
    match total.load(Ordering::Acquire) {
        usize::MAX => Err(STARTING.into()),
        n => Ok(format!("rebuilding from the log ({} of {n} chunks)", done.load(Ordering::Acquire))),
    }
}

fn serving_status<R>(listener: &UnixListener, status: impl Fn() -> Result<String, String> + Sync, refusal: Option<&str>, work: impl FnOnce() -> R) -> Result<(R, Waiting), String> {
    let done = AtomicBool::new(false);
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::Release); } }
    struct Reader<'a> { conn: &'a mut UnixStream, until: Instant, done: Option<&'a AtomicBool> }
    impl Read for Reader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let rem = self.until.saturating_duration_since(Instant::now());
            if rem.is_zero() || self.done.is_some_and(|d| d.load(Ordering::Acquire)) {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "request deadline reached"));
            }
            self.conn.set_read_timeout(Some(rem))?;
            self.conn.read(buf)
        }
    }
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let result: Result<_, String> = std::thread::scope(|scope| {
        let worker = scope.spawn(|| -> Result<Waiting, String> {
            let mut kept = Vec::new();
            while !done.load(Ordering::Acquire) {
                let mut conn = match listener.accept() {
                    Ok((c, _)) => c,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => { std::thread::park_timeout(Duration::from_millis(5)); continue; }
                    Err(e) => return Err(e.to_string()),
                };
                conn.set_nonblocking(false).map_err(|e| e.to_string())?;
                let _ = conn.set_write_timeout(Some(Duration::from_millis(100)));
                let wait = if refusal.is_some() { Duration::from_millis(100) } else { Duration::from_secs(10) };
                let mut reader = Reader { conn: &mut conn, until: Instant::now() + wait, done: refusal.is_some().then_some(&done) };
                let req = match read_request(&mut reader) {
                    Ok(req) => req,
                    Err(e) => { let _ = conn.write_all(format!("err\n{e}\n").as_bytes()); continue; }
                };
                let head = req.split(|b| *b == b'\n').next().unwrap_or_default();
                let reply = if head.split(|b| *b == b'\t').next() == Some(b"status".as_slice()) {
                    match status() { Ok(s) => format!("ok\n{s}\n"), Err(e) => format!("err\n{e}\n") }
                } else if let Some(r) = refusal {
                    format!("err\n{r}\n")
                } else {
                    let _ = conn.set_read_timeout(None);
                    let _ = conn.set_write_timeout(None);
                    kept.push((conn, req));
                    continue;
                };
                let _ = conn.write_all(reply.as_bytes());
            }
            Ok(kept)
        });
        let stop = Stop(&done);
        let r = work();
        drop(stop);
        worker.thread().unpark();
        Ok((r, worker.join().map_err(|_| "the status listener panicked".to_string())??))
    });
    let blocking = listener.set_nonblocking(false).map_err(|e| e.to_string());
    let r = result?;
    blocking?;
    Ok(r)
}

fn serve(args: &[String]) -> Result<(), String> {
    studio::serving();
    let name = args.first().ok_or("serve <name>")?.clone();
    valid_name(&name)?;
    if studio::painter() && name != PAINTING { return Err(format!("easel: fatal: this studio has one painting, {PAINTING:?}")); }
    if args.len() != 1 { return Err("easel: fatal: no width option (a log replays at its own width; a file `width` beside the easel, or EASEL_WIDTH, sets a new painting's)".into()); }
    let _lock = serve_lock(&name).map_err(|e| format!("easel: fatal: {e}"))?;
    let sock = sock_path(&name);
    let _ = std::fs::remove_file(&sock);
    let l = UnixListener::bind(&sock).map_err(|e| format!("easel: fatal: bind {}: {e}", sock.display()))?;
    let (done, total) = (AtomicUsize::new(0), AtomicUsize::new(usize::MAX));
    let resumed = serving_status(&l, || replay_status(&done, &total), None, || {
        Server::resume(name.clone(), &|k, n| { total.store(n, Ordering::Release); done.store(k, Ordering::Release); })
    });
    let (mut srv, waiting) = match resumed {
        Ok((Ok(srv), waiting)) => (srv, waiting),
        Ok((Err(e), waiting)) => {
            let _ = std::fs::remove_file(&sock);
            for (mut conn, _) in waiting { let _ = conn.write_all(format!("err\n{e}\n").as_bytes()); }
            return Err(format!("easel: fatal: {e}"));
        }
        Err(e) => { let _ = std::fs::remove_file(&sock); return Err(format!("easel: fatal: {e}")); }
    };
    let _ = std::io::stdout().flush();
    let mut checking: Option<check::Job> = None;
    let mut pending = std::collections::VecDeque::from(waiting);

    loop {
        let (mut conn, req) = match pending.pop_front() {
            Some(p) => p,
            None => {
                let Ok((mut conn, _)) = l.accept() else { continue };
                let _ = conn.set_read_timeout(Some(Duration::from_secs(60)));
                match read_request(&mut conn) {
                    Ok(r) => { let _ = conn.set_read_timeout(None); (conn, r) }
                    Err(e) => {
                        let _ = conn.write_all(format!("err\nthe easel couldn't read the request: {e}\n").as_bytes());
                        eprintln!("request dropped: {e}");
                        continue;
                    }
                }
            }
        };
        let text = String::from_utf8_lossy(&req).to_string();
        let (head, payload) = text.split_once('\n').unwrap_or((&text, ""));
        let mut parts = head.split('\t').map(|s| s.to_string());
        let cmd = parts.next().unwrap_or_default();
        let args: Vec<String> = parts.collect();
        if check::client_gone(&conn) { eprintln!("{cmd} skipped: the client went away before it ran"); continue; }
        if cmd == "check" {
            if let Some(j) = checking.take() { j.stop(); }
            match srv.check_input().and_then(|input| check::start(conn.try_clone().map_err(|e| e.to_string())?, input)) {
                Ok(j) => checking = Some(j),
                Err(e) => { let _ = conn.write_all(format!("err\n{e}\n").as_bytes()); eprintln!("check 0.00s err"); }
            }
        } else {
            let t0 = Instant::now();
            let r = if cmd == "do" {
                session::PROGRESS.clear();
                let (name, written) = (srv.name.clone(), srv.written.clone().unwrap_or_default());
                let status = || {
                    if session::PROGRESS.kept() == 0 { validate_log(&name, &written)?; }
                    Ok(session::PROGRESS.report(t0.elapsed()))
                };
                match serving_status(&l, status, None, || srv.handle(&cmd, &args, payload)) {
                    Ok((r, waiting)) => { pending.extend(waiting); r }
                    Err(e) => Err(e),
                }
            } else {
                srv.handle(&cmd, &args, payload)
            };
            let reply = match &r { Ok(b) => format!("ok\n{b}"), Err(e) => format!("err\n{e}\n") };
            let _ = conn.write_all(reply.as_bytes());
            eprintln!("{cmd} {:.2}s {}", t0.elapsed().as_secs_f64(), if r.is_ok() { "ok" } else { "err" });
            #[cfg(feature = "state-store")]
            if srv.state_failed {
                let _ = std::fs::remove_file(&sock);
                return Err("easel: fatal: state publication or journal export failed; reopen and inspect the accepted chunk count before retrying".into());
            }
            if cmd == "close" && r.is_ok() {
                if let Some(j) = checking.take() { j.stop(); }
                for (mut c, _) in pending.drain(..) { let _ = c.write_all(b"err\nthe easel closed before this request ran\n"); }
                let _ = std::fs::remove_file(&sock);
                break;
            }
        }
        if let Some(sc) = srv.scratch.as_mut() && sc.s.stale && let Err(e) = sc.rebuild(&|_, _| {}) {
            eprintln!("warning: the scratch canvas couldn't be rebuilt ({e}); it is put away");
            srv.scratch = None;
        }
        if srv.s.stale {
            drop(conn);
            let t0 = Instant::now();
            eprintln!("rebuilding from the log ({} chunks)", srv.s.log.len());
            let (done, total) = (AtomicUsize::new(0), AtomicUsize::new(srv.s.log.len()));
            let (name, written) = (srv.name.clone(), srv.written.clone().ok_or("session integrity: uninitialized log")?);
            let status = || validate_log(&name, &written).and_then(|()| replay_status(&done, &total));
            if let Err(e) = serving_status(&l, status, Some(REBUILDING), || srv.rebuild(&|k, _| done.store(k, Ordering::Release))).and_then(|(r, _)| r) {
                let _ = std::fs::remove_file(&sock);
                return Err(format!("easel: fatal: {e}"));
            }
            eprintln!("rebuilt {:.2}s", t0.elapsed().as_secs_f64());
        }
    }
    Ok(())
}

#[cfg(feature = "state-store")]
fn export_journal(path: &Path, source: &str) -> Result<(), String> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    file.write_all(source.as_bytes()).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
    std::fs::File::open(dir).and_then(|f| f.sync_all()).map_err(|e| e.to_string())
}

fn put_aside(name: &str) -> Result<Option<PathBuf>, String> {
    let lp = log_path(name);
    if !lp.exists() { let _ = std::fs::remove_file(witness_path(name)); return Ok(None); }
    let to = (1..).map(|n| log_path(&format!("{name}-{n}"))).find(|p| !p.exists()).unwrap();
    std::fs::rename(&lp, &to).map_err(|e| format!("{}: {e}", lp.display()))?;
    let _ = std::fs::remove_file(witness_path(name));
    Ok(Some(to))
}

fn recover_publication(name: &str) -> Result<Option<String>, String> {
    let (lp, wp) = (log_path(name), witness_path(name));
    let pending = wp.with_extension("pending");
    let (Ok(log), Ok(next)) = (std::fs::read(&lp), std::fs::read(&pending)) else { return Ok(None) };
    let witness = std::fs::read(&wp).ok();
    if witness.as_deref() == Some(log.as_slice()) { return Ok(None); }
    let sync_dir = |p: &Path| std::fs::File::open(p.parent().unwrap()).and_then(|d| d.sync_all()).map_err(|e| format!("{}: {e}", p.display()));
    if next == log {
        std::fs::rename(&pending, &wp).map_err(|e| format!("{}: {e}", wp.display()))?;
        sync_dir(&wp)?;
        return Ok(Some("warning: saving the last chunk was interrupted after the log held all of it; the chunk is kept".into()));
    }
    if !next.starts_with(&log) || witness.as_ref().is_some_and(|w| !log.starts_with(w)) { return Ok(None); }
    match &witness {
        Some(w) => {
            let f = std::fs::OpenOptions::new().write(true).open(&lp).map_err(|e| format!("{}: {e}", lp.display()))?;
            f.set_len(w.len() as u64).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", lp.display()))?;
        }
        None => std::fs::remove_file(&lp).map_err(|e| format!("{}: {e}", lp.display()))?,
    }
    std::fs::remove_file(&pending).map_err(|e| format!("{}: {e}", pending.display()))?;
    sync_dir(&lp)?;
    Ok(Some("warning: saving the last chunk was interrupted before the log held all of it; the painting goes on from the chunk before it".into()))
}

fn validate_log(name: &str, expected: &str) -> Result<(), String> {
    for p in [log_path(name), witness_path(name)] {
        let actual = std::fs::read(&p).map_err(|e| format!("session integrity: {} can't be read ({e}). The easel goes on only from the log it wrote; nothing ran.", p.display()))?;
        if actual != expected.as_bytes() {
            return Err(format!("session integrity: {} differs from the log the session wrote. The easel goes on only from the log it wrote; nothing ran.", p.display()));
        }
    }
    Ok(())
}

fn canvas_point(c: &Canvas, (x, y): (f32, f32)) -> Option<(f32, f32)> {
    let (w, h, half) = (c.width(), c.height(), 0.5 / c.window().scale);
    (x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 && x <= w + half && y <= h + half).then(|| (x.min(w), y.min(h)))
}

fn hold_look(s: &Session, name: &str, at: (f32, f32), v: &look::View) -> Result<(usize, usize, Vec<u8>, [f32; 4]), String> {
    if v.size.is_some() || v.grid.is_some() || v.mirror || v.edges || v.palette {
        return Err("look --hold takes --at, --crop, --mask, --mode value, squint, relief or gallery and --light, nothing else".into());
    }
    let (paint, blade, full) = s.held(name)?;
    let c = s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
    let (wu, hu) = (c.width(), c.height());
    let at = canvas_point(&c, at).ok_or_else(|| format!("look --hold: --at {},{} is not on the canvas ({wu} x {hu} units)", at.0, at.1))?;
    let crop = v.crop.unwrap_or([(at.0 - HOLD_HALF).max(0.0), (at.1 - HOLD_HALF).max(0.0), (at.0 + HOLD_HALF).min(wu), (at.1 + HOLD_HALF).min(hu)]);
    if !(crop[0] <= at.0 && at.0 <= crop[2] && crop[1] <= at.1 && at.1 <= crop[3]) {
        return Err(format!("look --hold: --at {},{} lies outside the --crop", at.0, at.1));
    }
    let seen_as = |crop: [f32; 4]| look::View { crop: Some(crop), value: v.value, squint: v.squint, light: v.light, ..look::View::default() };
    let mut pv = seen_as(crop);
    pv.overlays = v.overlays.clone();
    let mut passage = look::render_rgb(&c, &pv)?;
    let f = c.frame();
    let (len, wide) = (2.0 * blade, blade + 12.0);
    let board_h = wide + 20.0;
    let mut board = Canvas::new(f.full_w.max(16), 1000.0 / board_h, paint::hex("#9aa0a6"))
        .with_size_mm(1000.0 * c.mm_per_unit()).with_engine(c.engine()).with_drain(c.drain())
        .with_glaze_film(c.engine() >= paint::PIGMENT_MIXER && c.glaze_film());
    let mut knife = paint::Knife::new(blade).with_engine(c.engine());
    knife.load(paint, full);
    let cy = board_h / 2.0;
    board.knife(&mut knife, &[(10.0, cy), (50.0 + len, cy)], (0.15, 0.1), None, true, 0.25);
    let blade_img = look::render_rgb(&board, &seen_as([30.0, cy - wide / 2.0, 30.0 + len, cy + wide / 2.0]))?;
    let px = |u: f32, lo: usize, hi: usize| ((u * f.scale).round().max(0.0) as usize).clamp(lo, hi) as i64;
    let ((x0, x1), (y0, y1)) = ((px(crop[0], f.x0, f.x0 + f.w), px(crop[2], f.x0, f.x0 + f.w)), (px(crop[1], f.y0, f.y0 + f.h), px(crop[3], f.y0, f.y0 + f.h)));
    let (kx, ky) = (passage.width() as f32 / (x1 - x0) as f32, passage.height() as f32 / (y1 - y0) as f32);
    let shown = |n: i64| if f.scale > 2.4 { ((n as f32 * 2.4 / f.scale).round() as u32).max(1) } else { n as u32 };
    let ratio = passage.width().max(passage.height()) as f32 / shown((x1 - x0).max(y1 - y0)) as f32;
    let blade_img = if ratio < 1.0 {
        image::imageops::resize(&blade_img, (blade_img.width() as f32 * ratio).round().max(1.0) as u32, (blade_img.height() as f32 * ratio).round().max(1.0) as u32, image::imageops::FilterType::Lanczos3)
    } else { blade_img };
    let x = (((at.0 * f.scale).round() as i64 - x0) as f32 * kx).round() as i64;
    let y = (((at.1 * f.scale).round() as i64 - y0) as f32 * ky).round() as i64 - blade_img.height() as i64 / 2;
    image::imageops::overlay(&mut passage, &blade_img, x, y);
    let (w, h) = (passage.width(), passage.height());
    Ok((w as usize, h as usize, look::encode_png(passage.as_raw(), w, h)?, crop))
}

fn stick_hold_look(s: &Session, name: &str, at: (f32, f32), pose: [f32; 4], v: &look::View) -> Result<(usize, usize, Vec<u8>, String), String> {
    if v.size.is_some() || v.grid.is_some() || v.mirror || v.edges || v.palette {
        return Err("look --hold takes --at, --pose or --side, --crop, --mask, --mode value, squint, relief or gallery and --light, nothing else".into());
    }
    let (stick, turned) = s.held_stick(name)?;
    let c = s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
    let (wu, hu) = (c.width(), c.height());
    let at = canvas_point(&c, at).ok_or_else(|| format!("look --hold: --at {},{} is not on the canvas ({wu} x {hu} units)", at.0, at.1))?;
    let crop = v.crop.unwrap_or([(at.0 - 60.0).max(0.0), (at.1 - 60.0).max(0.0), (at.0 + 60.0).min(wu), (at.1 + 60.0).min(hu)]);
    if !(crop[0] <= at.0 && at.0 <= crop[2] && crop[1] <= at.1 && at.1 <= crop[3]) {
        return Err(format!("look --hold: --at {},{} lies outside the --crop", at.0, at.1));
    }
    let seen_as = look::View { crop: Some(crop), value: v.value, squint: v.squint, light: v.light, overlays: v.overlays.clone(), ..look::View::default() };
    let mut img = look::render_rgb(&c, &seen_as)?;
    let p = paint::pastel::Pose { force: pose[0], alt: pose[1].to_radians(), az: pose[2].to_radians(), roll: (turned + pose[3]).to_radians() };
    let cells = c.stick_contact(&stick, at.0, at.1, p);
    let f = c.window();
    let px = |u: f32, lo: usize, hi: usize| ((u * f.scale).round().max(0.0) as usize).clamp(lo, hi);
    let ((cx0, cx1), (cy0, cy1)) = ((px(crop[0], f.x0, f.x0 + f.w), px(crop[2], f.x0, f.x0 + f.w)), (px(crop[1], f.y0, f.y0 + f.h), px(crop[3], f.y0, f.y0 + f.h)));
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    let (kx, ky) = (iw as f32 / (cx1 - cx0) as f32, ih as f32 / (cy1 - cy0) as f32);
    let mut overlay = vec![0u8; iw * ih];
    let col = stick.color.map(|v| (paint::color::linear_to_srgb(v) * 255.0).round() as f32);
    let (mut touch, mut bed) = (0usize, 0usize);
    for &(i, k) in &cells {
        let (x, y) = (i % f.w + f.x0, i / f.w + f.y0);
        if x < cx0 || y < cy0 || x >= cx1 || y >= cy1 { continue; }
        match k { 2 => touch += 1, 1 => bed += 1, _ => {} }
        let (x0, x1) = (((x - cx0) as f32 * kx).floor() as usize, (((x + 1 - cx0) as f32 * kx).ceil() as usize).min(iw));
        let (y0, y1) = (((y - cy0) as f32 * ky).floor() as usize, (((y + 1 - cy0) as f32 * ky).ceil() as usize).min(ih));
        for yy in y0..y1 { for xx in x0..x1 { overlay[yy * iw + xx] = overlay[yy * iw + xx].max(k + 1); } }
    }
    for (q, k) in img.pixels_mut().zip(overlay) {
        let (share, to) = match k { 3 => (1.0, col), 2 => (0.45, col), 1 => (0.22, [20.0; 3]), _ => continue };
        for ch in 0..3 { q[ch] = (q[ch] as f32 * (1.0 - share) + to[ch] * share).round() as u8; }
    }
    let mm2 = c.px_mm() * c.px_mm();
    let note = format!("touching {:.1} mm², crumbs settle over {:.1} mm² more", touch as f32 * mm2, bed as f32 * mm2);
    Ok((iw, ih, look::encode_png(img.as_raw(), img.width(), img.height())?, note))
}

fn new_look(dir: &Path, png: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let number = |name: &str| name.strip_prefix("look-")?.strip_suffix(".png")?.parse::<u64>().ok();
    let mut n = std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(|e| number(&e.ok()?.file_name().to_string_lossy())).max().unwrap_or(0);
    for preset in look::DISPLAY_PRESETS {
        if let Ok(entries) = std::fs::read_dir(dir.join(preset.folder)) {
            n = n.max(entries.filter_map(|e| number(&e.ok()?.file_name().to_string_lossy())).max().unwrap_or(0));
        }
    }
    loop {
        n = n.checked_add(1).ok_or_else(|| format!("{}: no look number above look-{n}.png is left", dir.display()))?;
        let p = dir.join(format!("look-{n:04}.png"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(png).and_then(|_| f.sync_all()) {
                    let _ = std::fs::remove_file(&p);
                    return Err(format!("{}: {e}", p.display()));
                }
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
}

impl Server {
    fn witness(&self) -> PathBuf { witness_path(&self.name) }

    fn validate(&self) -> Result<(), String> {
        #[cfg(feature = "state-store")]
        if let Some(store) = &self.committed {
            if self.state_failed { return Err("session integrity: state publication requires a restart".into()); }
            store.validate_source(self.written.as_deref().ok_or("session integrity: uninitialized log")?).map_err(|e| format!("state integrity: {e}"))?;
        }
        validate_log(&self.name, self.written.as_deref().ok_or("session integrity: uninitialized log")?)
    }

    fn resume(name: String, progress: &dyn Fn(usize, usize)) -> Result<Self, String> {
        let display = if display::enabled() { Some(std::rc::Rc::new(display::Pool::configured()?)) } else { None };
        Self::resume_as(name, None, display, progress)
    }

    fn resume_as(name: String, like: Option<&Session>, display: Option<std::rc::Rc<display::Pool>>, progress: &dyn Fn(usize, usize)) -> Result<Self, String> {
        let lp = log_path(&name);
        #[cfg(feature = "state-store")]
        let committed = if like.is_none() && std::env::var("EASEL_STATE_SESSION").ok().as_deref() == Some(name.as_str()) {
            let budget = painting_store::PaintingStore::budget(std::env::var("EASEL_STATE_DISK_MIB").ok().as_deref()).map_err(|e| e.to_string())?;
            Some(painting_store::PaintingStore::open(session_dir(&name).join("state"), budget, painting_store::PaintingStore::runtime_identity().map_err(|e| e.to_string())?).map_err(|e| format!("state store: {e}"))?)
        } else { None };
        #[cfg(feature = "state-store")]
        if let Some(source) = committed.as_ref().map(|s| s.source()).transpose().map_err(|e| e.to_string())?.flatten() {
            for path in [&lp, &witness_path(&name)] {
                match std::fs::read(path) {
                    Ok(bytes) if !source.as_bytes().starts_with(&bytes) => return Err(format!("state integrity: {} is not an export of the accepted source", path.display())),
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
                export_journal(path, &source)?;
            }
        }
        if let Some(note) = recover_publication(&name)? { eprintln!("{note}"); }
        let text = if lp.exists() || witness_path(&name).exists() { Some(std::fs::read_to_string(&lp).map_err(|e| format!("session integrity: {e}"))?) } else { None };
        if let Some(t) = &text { validate_log(&name, t)?; }
        let (tubes, width) = match (like, &text) {
            (Some(l), None) => ((*l.st.borrow().tubes).clone(), l.st.borrow().width),
            _ => (session::box_for(text.as_deref())?, width_for(&name, text.as_deref())?),
        };
        #[cfg(feature = "state-store")]
        if committed.is_some() && width > LIVE_WIDTH {
            return Err(format!("EASEL_STATE_SESSION keeps paintings of {LIVE_WIDTH} px; this one is {width} px"));
        }
        #[cfg(feature = "state-store")]
        let width = committed.as_ref().and_then(|s| s.current.as_ref()).map(|(_, m)| m.painting_width).unwrap_or(width);
        let build = save::executable_fnv1a().map_err(|e| format!("read build identity: {e}"))?;
        let frames = like.is_none() && name != "scratch" && !name.ends_with("-scratch") && !name.starts_with("sketch");
        let mut srv = Self {
            name, build, s: Session::with_box(width, tubes).map_err(|e| e.to_string())?, frames,
            replay: replay_checkpoint::Live::new(), hand_frames: None, written: None, replayed: 0, scratch: None, display,
            #[cfg(feature = "state-store")] committed,
            #[cfg(feature = "state-store")] state_failed: false,
        };
        let paper = match &text { Some(t) => session::logged_paper(t), None => like.is_none_or(|s| s.st.borrow().paper) };
        srv.s.set_paper(paper).map_err(|e| e.to_string())?;
        if let Some(text) = text {
            srv.written = Some(text.clone());
            srv.replay_log(&text, progress)?;
            #[cfg(feature = "state-store")]
            if let Some(store) = &mut srv.committed { store.publish(&srv.s, &text).map_err(|e| format!("state integrity: {e}"))?; }
        } else {
            srv.start_hand_frames(None)?;
            srv.save_log()?;
        }
        Ok(srv)
    }

    fn rebuild(&mut self, progress: &dyn Fn(usize, usize)) -> Result<(), String> {
        self.validate()?;
        let text = self.written.clone().ok_or("session integrity: uninitialized log")?;
        let (width, paper) = { let st = self.s.st.borrow(); (st.width, st.paper) };
        let mut fresh = Session::with_box(width, self.s.tube_box()).and_then(|s| s.with_paper(paper)).map_err(|e| e.to_string())?;
        fresh.chunk_limit = self.s.chunk_limit;
        self.s = fresh;
        self.replay = replay_checkpoint::Live::new();
        self.replay_log(&text, progress)
    }

    fn replay_log(&mut self, text: &str, progress: &dyn Fn(usize, usize)) -> Result<(), String> {
        let chunks = parse_program(text);
        let width = self.s.st.borrow().width;
        progress(0, chunks.len());
        self.s.set_replaying(true);
        let checkpoint = session_dir(&self.name).join("replay.ckpt");
        let done = if chunks.is_empty() {
            self.start_hand_frames(None)?;
            0
        } else {
            let done = self.replay.resume(&checkpoint, text, width, &mut self.s, &chunks, &self.name, progress)?;
            self.start_hand_frames(Some(done))?;
            done
        };
        for (i, chunk) in chunks.iter().enumerate().skip(done) {
            let t0 = Instant::now();
            eprintln!("resuming chunk {}/{}", i + 1, chunks.len());
            self.run_chunk(chunk).map_err(|e| format!("session integrity: replay failed at chunk {}: {e}; refusing partial session", i + 1))?;
            if let Err(e) = self.record_replay() { eprintln!("warning: chunk committed, replay checkpoint/frames not saved: {e}"); }
            eprintln!("resumed chunk {}/{} {:.2}s", i + 1, chunks.len(), t0.elapsed().as_secs_f64());
            progress(i + 1, chunks.len());
        }
        self.s.set_replaying(false);
        self.replayed = chunks.len();
        if self.s.program(&self.name) != text { return Err("session integrity: noncanonical or incomplete log; refusing replay".into()); }
        if let Err(e) = self.save_painting_effects() { eprintln!("warning: painting effects: {e}"); }
        println!("resumed {} chunks from {}", self.s.log.len(), log_path(&self.name).display());
        Ok(())
    }

    fn save_log(&mut self) -> Result<String, String> {
        let p = log_path(&self.name);
        let text = self.s.program(&self.name);
        let changed = self.written.as_deref() != Some(text.as_str());
        #[cfg(feature = "state-store")]
        if self.committed.is_some() {
            if self.written.is_some() { self.validate()?; }
            if let Err(e) = self.committed.as_mut().unwrap().publish(&self.s, &text) {
                self.state_failed = true;
                return Err(format!("state publication failed: {e}; reopen and inspect the accepted chunk count before retrying"));
            }
            self.written = Some(text.clone());
            for path in [p, self.witness()] {
                if let Err(e) = export_journal(&path, &text) {
                    self.state_failed = true;
                    eprintln!("state store: chunk is committed but journal export needs recovery: {e}");
                }
            }
            if changed {
                self.record_frame();
                if let Err(e) = self.record_replay() { eprintln!("warning: chunk committed, replay checkpoint/frames not saved: {e}"); }
            }
            if let Err(e) = self.save_painting_effects() { eprintln!("warning: painting effects: {e}"); }
            return Ok(String::new());
        }
        let previous = self.written.as_deref().unwrap_or("");
        if self.written.is_some() { self.validate()?; }
        let suffix = text.strip_prefix(previous).ok_or("session integrity: log would rewrite history")?;
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(session_dir(&self.name)).map_err(|e| e.to_string())?;
        let mut opts = std::fs::OpenOptions::new();
        opts.append(true);
        if self.written.is_none() { opts.create_new(true); }
        let pending = self.witness().with_extension("pending");
        let mut appended = None;
        let published = std::fs::File::create(&pending).and_then(|mut w| w.write_all(text.as_bytes()).and_then(|_| w.sync_all())).and_then(|_| {
            let f = appended.insert(opts.open(&p)?);
            f.write_all(suffix.as_bytes()).and_then(|_| f.sync_all())?;
            std::fs::rename(&pending, self.witness())
        });
        if let Err(e) = published {
            let undone = match appended {
                None => Ok(()),
                Some(_) if self.written.is_none() => std::fs::remove_file(&p),
                Some(f) => f.set_len(previous.len() as u64).and_then(|_| f.sync_all()),
            };
            if undone.is_ok() && std::fs::metadata(&pending).is_ok_and(|m| m.is_file()) { let _ = std::fs::remove_file(&pending); }
            if !changed { return Err(format!("session integrity: {e}")); }
            self.s.log.pop();
            self.s.stale = true;
            return Err(match undone {
                Ok(()) => format!("the chunk ran, but the easel couldn't write it to the log ({e}), so it isn't kept: the painting goes on from the chunk before it; the easel rebuilds the painting from its log now; status reports the rebuild's progress and other commands must retry after it"),
                Err(u) => format!("the chunk ran, but the easel couldn't write it to the log ({e}) or take it back out ({u}): reopen the painting, which goes on from the last chunk the log holds whole"),
            });
        }
        self.written = Some(text);
        if changed {
            self.record_frame();
            if let Err(e) = self.record_replay() { eprintln!("warning: chunk committed, replay checkpoint/frames not saved: {e}"); }
        }
        if let Err(e) = self.save_painting_effects() { eprintln!("warning: painting effects: {e}"); }
        Ok(String::new())
    }

    fn save_painting_effects(&self) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let source = self.written.as_deref().ok_or("session integrity: uninitialized log")?;
        let evidence = serde_json::json!({
            "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
            "mark_effects": self.s.log.iter().map(|c| c.mark_effects).collect::<Vec<_>>(),
        });
        let bytes = serde_json::to_vec(&evidence).map_err(|e| e.to_string())?;
        save::atomic_write(&session_dir(&self.name).join("painting-effects.json"), |f| f.write_all(&bytes).map_err(|e| e.to_string()))
    }

    fn start_hand_frames(&mut self, done: Option<usize>) -> Result<(), String> {
        let resume = done.map(|n| self.replay.identity(&self.s.program(&self.name), self.s.st.borrow().width).map(|id| (n, id))).transpose()?;
        frames::start(60.0, session_dir(&self.name).join("hand-frames"), 1000, Some(GALLERY_LIGHT), resume)?;
        self.hand_frames = frames::stop();
        Ok(())
    }

    fn run_chunk(&mut self, src: &str) -> Result<session::Ran, String> {
        let r = frames::with(&mut self.hand_frames, || self.replay.with(|| self.s.run(src)));
        if r.is_err() { self.start_hand_frames((!self.s.log.is_empty()).then_some(self.s.log.len()))?; }
        r
    }

    fn record_replay(&mut self) -> Result<(), String> {
        let n = self.s.log.len();
        if n == 0 { return Ok(()); }
        let width = self.s.st.borrow().width;
        let source = self.s.program(&self.name);
        let id = self.replay.identity(&source, width)?;
        frames::with(&mut self.hand_frames, || frames::chunk_end(self.s.canvas().as_deref(), n, &id))?;
        self.replay.completed(&session_dir(&self.name).join("replay.ckpt"), &self.s, &source, width)
    }

    fn record_frame(&self) {
        if !self.frames { return; }
        let n = self.s.log.len();
        session::PROGRESS.keep(n);
        let st = self.s.st.borrow();
        let Some(c) = st.canvas.as_ref() else { return };
        if let Err(e) = live_frames::write(c, st.recording_ground, &session_dir(&self.name).join("frames"), n) {
            eprintln!("timelapse: chunk {n} committed, frame not saved: {e}");
        }
    }

    fn save_live(&self) -> Result<String, String> {
        let dir = session_dir(&self.name);
        let (png, txt, ckpt) = (dir.join("live.png"), dir.join("live.txt"), dir.join("live.ckpt"));
        let _ = std::fs::remove_file(&txt);
        let Some(c) = self.s.canvas() else {
            let _ = std::fs::remove_file(&png);
            let _ = std::fs::remove_file(&ckpt);
            return Ok(String::new());
        };
        deliver(&c, &png)?;
        drop(c);
        if let Err(e) = save::write(&self.s, &self.s.program(&self.name), &ckpt) {
            let _ = std::fs::remove_file(&ckpt);
            return Err(format!("the save file couldn't be written: {e}"));
        }
        std::fs::write(&txt, format!("chunks {}\nreplayed {}\nbuild {:016x}\nplatform {}-{}\n", self.s.log.len(), self.replayed, self.build, std::env::consts::OS, std::env::consts::ARCH))
            .map_err(|e| format!("{}: {e}", txt.display()))?;
        Ok(format!("the live canvas is in {}\n", png.display()))
    }

    fn view(&self, args: &[String]) -> Result<look::View, String> {
        let mut v = look::View::parse(args)?;
        v.overlays = v.mask.iter().map(|name| self.s.mask(name)).collect::<Result<_, _>>()?;
        Ok(v)
    }

    fn look(&mut self, args: &[String], path: Option<PathBuf>) -> Result<String, String> {
        if args.iter().any(|a| a == "--palette") {
            look::View::parse(args)?;
            let t0 = Instant::now();
            let png = { let st = self.s.st.borrow(); palette_look::render(&st.board, &st.tubes)? };
            let p = new_look(&session_dir(&self.name), &png.2)?;
            return Ok(format!("{} ({}x{}, {:.2}s)\n", p.display(), png.0, png.1, t0.elapsed().as_secs_f64()));
        }
        let (mut survey, mut compare, mut rest) = (false, None::<PathBuf>, Vec::new());
        let (mut hold, mut at, mut reference, mut pose, mut side) = (None::<String>, None::<String>, None::<PathBuf>, None::<String>, None::<String>);
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--hold" => { hold = Some(args.get(i + 1).ok_or("--hold needs a knife or a pile: the name of a global that holds one")?.clone()); i += 1; }
                "--at" => { at = Some(args.get(i + 1).ok_or("--at needs a point on the canvas: x,y in units")?.clone()); i += 1; }
                "--pose" => { pose = Some(args.get(i + 1).ok_or("--pose needs force,alt,azimuth[,roll] (N, degrees)")?.clone()); i += 1; }
                "--side" => { side = Some(args.get(i + 1).ok_or("--side needs the stroke's direction in degrees")?.clone()); i += 1; }
                "--survey" => survey = true,
                "--compare" => { compare = Some(PathBuf::from(args.get(i + 1).filter(|a| !a.starts_with("--")).ok_or("--compare needs the path of an image in this studio")?)); i += 1; }
                "--ref" => { reference = Some(PathBuf::from(args.get(i + 1).ok_or("--ref needs a picture of the motif (a file in the studio)")?)); i += 1; }
                a => rest.push(a.to_string()),
            }
            i += 1;
        }
        if survey && compare.is_some() { return Err("look: --survey and --compare are two looks; ask for one".into()); }
        let sticks = self.s.st.borrow().paper;
        if (pose.is_some() || side.is_some()) && !sticks {
            return Err(format!("look: --pose and --side hold a pastel stick, which needs the paper-and-pastel switch; this painting doesn't have it (its log's head has no {:?} line)", session::PAPER_MARK));
        }
        if (pose.is_some() || side.is_some()) && hold.is_none() {
            return Err("look: --pose and --side hold a pastel stick: they go with --hold <stick> --at x,y".into());
        }
        if let Some(r) = reference {
            if survey || compare.is_some() || hold.is_some() || at.is_some() { return Err("look: --ref is a look of its own: no --survey, --compare or --hold".into()); }
            return self.reference(&rest, &r);
        }
        if hold.is_some() || at.is_some() {
            let (Some(pile), Some(at)) = (hold, at) else { return Err("look: --hold <knife or pile> and --at x,y go together".into()) };
            if survey || compare.is_some() { return Err("look: --hold is a look of its own: no --survey or --compare".into()); }
            let p: Vec<f32> = at.split(',').map(|t| t.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("--at {at}: want x,y in units"))?;
            if p.len() != 2 { return Err(format!("--at {at}: want x,y in units")); }
            let v = self.view(&rest)?;
            let t0 = Instant::now();
            if sticks && self.s.held_stick(&pile).is_ok() {
                let nums = |t: &str| t.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<Vec<_>, _>>().map_err(|_| format!("{t}: want numbers separated by commas"));
                let ps = match (&pose, &side) {
                    (Some(_), Some(_)) => return Err("look --hold: --pose or --side, not both".into()),
                    (Some(t), None) => {
                        let n = nums(t)?;
                        if !(3..=4).contains(&n.len()) { return Err("--pose force,alt,azimuth[,roll]: newtons and degrees".into()); }
                        [n[0], n[1], n[2], n.get(3).copied().unwrap_or(0.0)]
                    }
                    (None, Some(t)) => {
                        let n = nums(t)?;
                        if n.len() != 1 { return Err("--side: the stroke's direction, degrees".into()); }
                        [2.0, 0.0, n[0] + 90.0, 0.0]
                    }
                    (None, None) => [1.5, 60.0, 45.0, 0.0],
                };
                if !(0.0..=20.0).contains(&ps[0]) || !(0.0..=90.0).contains(&ps[1]) { return Err("--pose: force 0 to 20 N, alt 0 to 90 degrees".into()); }
                if !(ps[2].is_finite() && ps[3].is_finite()) { return Err("--pose, --side: the azimuth, direction and roll are numbers (degrees)".into()); }
                let (w, h, png, note) = stick_hold_look(&self.s, &pile, (p[0], p[1]), ps, &v)?;
                let path = new_look(&session_dir(&self.name), &png)?;
                return Ok(format!("{} ({w}x{h}, {:.2}s): {pile} held at {},{}: {note}\n", path.display(), t0.elapsed().as_secs_f64(), p[0], p[1]));
            }
            if pose.is_some() || side.is_some() { return Err(format!("look --hold {pile}: --pose and --side hold a pastel stick, not a knife or a pile")); }
            let (w, h, png, crop) = hold_look(&self.s, &pile, (p[0], p[1]), &v)?;
            let path = new_look(&session_dir(&self.name), &png)?;
            let c = self.s.canvas().unwrap();
            let scale = look::crop_scale(c.window(), &look::View { crop: Some(crop), ..v }, w, h)?;
            return Ok(format!("{} ({w}x{h}, {:.2}s): {pile} held up to the canvas at {},{}{scale}\n", path.display(), t0.elapsed().as_secs_f64(), p[0], p[1]));
        }
        if survey { return self.survey(&rest); }
        if let Some(prev) = compare { return self.compare(&rest, &prev); }
        let v = self.view(&rest)?;
        let t0 = Instant::now();
        let c = self.s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
        if let Some(pool) = &self.display && v.display_eligible() {
            let mut reply = None;
            pool.submit(|| {
                let optics = c.prepare_optics();
                let (w, h, png) = look::render_pixels(optics.frame(), &v, optics.color())?;
                let path = match path {
                    Some(p) => {
                        if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
                        std::fs::write(&p, &png).map_err(|e| e.to_string())?;
                        p
                    }
                    None => display::new_look(&session_dir(&self.name), &png)?,
                };
                let scale = look::crop_scale(optics.frame(), &v, w, h)?;
                let publication = display::Publication::new(vec![(v, path.clone())])?;
                reply = Some(format!("{} ({w}x{h}, {:.2}s){scale}\n", path.display(), t0.elapsed().as_secs_f64()));
                Ok(Box::new(move |cancel| publication.render(optics, cancel)))
            })?;
            return Ok(reply.unwrap());
        }
        let (w, h, path) = match path {
            Some(p) => { let (w, h) = look::look(&c, &v, &p)?; (w, h, p) }
            None => { let (w, h, png) = look::render(&c, &v)?; (w, h, new_look(&session_dir(&self.name), &png)?) }
        };
        let scale = look::crop_scale(c.window(), &v, w, h)?;
        let reply = format!("{} ({w}x{h}, {:.2}s){scale}\n", path.display(), t0.elapsed().as_secs_f64());
        look::companions(&c, &[(v, path)]);
        Ok(reply)
    }

    fn survey(&mut self, args: &[String]) -> Result<String, String> {
        if args.iter().any(|a| a == "--crop" || a == "--size") {
            return Err("look --survey covers the whole canvas at full detail: no --crop or --size".into());
        }
        let c = self.s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
        let view = self.view(args)?;
        let (wu, hu) = (c.width(), c.height());
        let (cols, rows) = ((wu / 500.0).ceil().max(1.0) as usize, (hu / 500.0).ceil().max(1.0) as usize);
        let (tw, th) = (wu / cols as f32, hu / rows as f32);
        let render = |seen: &[paint::Rgb], stable: bool| -> Result<_, String> {
            let mut out = format!("survey: {rows} rows x {cols} columns of {tw:.0} x {th:.0} units, at full detail\n");
            let mut views = Vec::new();
            for r in 0..rows {
                for k in 0..cols {
                    let crop = format!("{},{},{},{}", k as f32 * tw, r as f32 * th, (k + 1) as f32 * tw, (r + 1) as f32 * th);
                    let mut v = view.clone();
                    v.crop = Some([k as f32 * tw, r as f32 * th, (k + 1) as f32 * tw, (r + 1) as f32 * th]);
                    let (w, h, png) = look::render_pixels(c.window(), &v, seen)?;
                    let p = if stable { display::new_look(&session_dir(&self.name), &png)? } else { new_look(&session_dir(&self.name), &png)? };
                    out += &format!("{} ({w}x{h}): row {} column {} ({crop})\n", p.display(), r + 1, k + 1);
                    views.push((v, p));
                }
            }
            Ok((out, views))
        };
        if let Some(pool) = &self.display && view.display_eligible() {
            let mut reply = None;
            pool.submit(|| {
                let optics = c.prepare_optics();
                let (out, views) = render(optics.color(), true)?;
                let publication = display::Publication::new(views)?;
                reply = Some(out);
                Ok(Box::new(move |cancel| publication.render(optics, cancel)))
            })?;
            return Ok(reply.unwrap());
        }
        let seen = match view.light { Some((az, el)) => c.seen_lit(az, el, 1.0), None => c.seen() };
        let (out, views) = render(&seen, false)?;
        drop(seen);
        look::companions(&c, &views);
        Ok(out)
    }

    fn probe(&self, args: &[String]) -> Result<String, String> {
        let numbers = |s: &str, n: usize| {
            let p: Vec<f32> = s.split(',').map(|t| t.trim().parse::<f32>()).collect::<Result<_, _>>().ok()?;
            (p.len() == n && p.iter().all(|v| v.is_finite())).then_some(p)
        };
        let (place, [x0, y0, x1, y1]) = match args {
            [a, s] if a == "--at" => {
                let p = numbers(s, 2).ok_or(format!("probe: --at {s}: want x,y in canvas units"))?;
                (format!("at {},{}", p[0], p[1]), [p[0], p[1], p[0], p[1]])
            }
            [a, s] if a == "--crop" => {
                let p = numbers(s, 4).ok_or(format!("probe: --crop {s}: want x0,y0,x1,y1 in canvas units (opposite corners)"))?;
                (format!("over {},{},{},{}", p[0], p[1], p[2], p[3]), [p[0].min(p[2]), p[1].min(p[3]), p[0].max(p[2]), p[1].max(p[3])])
            }
            _ => return Err("probe: want --at x,y or --crop x0,y0,x1,y1 (canvas units)".into()),
        };
        let c = self.s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
        let f = c.window();
        let (w, h) = (c.width(), c.height());
        if canvas_point(&c, (x0, y0)).is_none() || canvas_point(&c, (x1, y1)).is_none() {
            let round = |v: f32| (v * 100.0).round() / 100.0;
            return Err(format!("probe: {place} is outside the canvas (0,0 to {},{})", round(w), round(h)));
        }
        let span = |a: f32, b: f32, lo: usize, n: usize| {
            let i = ((a * f.scale).floor() as usize).saturating_sub(lo).min(n - 1);
            (i, ((b * f.scale).ceil() as usize).saturating_sub(lo).clamp(i + 1, n))
        };
        let ((px0, px1), (py0, py1)) = (span(x0, x1, f.x0, f.w), span(y0, y1, f.y0, f.h));
        let (sums, counts) = c.probe_region([px0, py0, px1, py1], GALLERY_LIGHT.0, GALLERY_LIGHT.1, 1.0);
        let n = (px1 - px0) * (py1 - py0);
        let level = |v: f64| (paint::color::linear_to_srgb(v as f32) * 255.0).round().clamp(0.0, 255.0) as u8;
        let color = |sum: [f64; 3]| {
            let rgb = sum.map(|v| v / n as f64);
            let value = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
            format!("{},{},{} · value {}", level(rgb[0]), level(rgb[1]), level(rgb[2]), level(value))
        };
        let names = ["open", "setting", "tacky", "dry"];
        let drying = if n == 1 {
            names[counts.iter().position(|&k| k == 1).unwrap()].to_string()
        } else {
            names.iter().zip(counts).filter(|(_, k)| *k > 0).map(|(s, k)| format!("{s} {}%", (100.0 * k as f64 / n as f64).round())).collect::<Vec<_>>().join(", ")
        };
        let what = if n == 1 { place } else { format!("{place}, averaged over {} x {} pixels", px1 - px0, py1 - py0) };
        Ok(format!("{what}\ncolor {}\nin gallery light {}\ndrying: {drying}\n", color(sums[0]), color(sums[1])))
    }

    fn compare(&mut self, args: &[String], prev: &Path) -> Result<String, String> {
        let mut a = args.to_vec();
        if !a.iter().any(|x| x == "--size" || x == "--crop") { a.extend(["--size".into(), "800".into()]); }
        let v = self.view(&a)?;
        let c = self.s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
        let now = look::render_rgb(&c, &v)?;
        let studio = root().canonicalize().map_err(|e| e.to_string())?;
        let prev = if prev.is_absolute() { prev.to_path_buf() } else { studio.join(prev) };
        let real = prev.canonicalize().map_err(|e| format!("--compare {}: {e}", prev.display()))?;
        if !real.starts_with(&studio) { return Err(format!("--compare {}: compare takes an image in this studio ({})", prev.display(), studio.display())); }
        let before = image::open(&real).map_err(|e| format!("--compare {}: {e}", prev.display()))?.to_rgb8();
        let h = now.height();
        let bw = ((before.width() as f64 * h as f64 / before.height() as f64).round() as u32).max(1);
        let total_w = bw.checked_add(12).and_then(|w| w.checked_add(now.width()));
        if total_w.is_none_or(|w| w > 16384 || u64::from(w) * u64::from(h) > 32_000_000) {
            return Err("--compare: the combined picture is too large".into());
        }
        let before = image::imageops::resize(&before, bw, h, image::imageops::FilterType::Lanczos3);
        let mut both = image::RgbImage::from_pixel(bw + 12 + now.width(), h, image::Rgb([24, 24, 28]));
        image::imageops::replace(&mut both, &before, 0, 0);
        image::imageops::replace(&mut both, &now, (bw + 12) as i64, 0);
        let bytes = look::encode_png(both.as_raw(), both.width(), h)?;
        let p = new_look(&session_dir(&self.name), &bytes)?;
        let scale = look::crop_scale(c.window(), &v, now.width() as usize, h as usize)?;
        Ok(format!("{} ({}x{}): left {}, right now{scale}\n", p.display(), both.width(), h, prev.display()))
    }

    fn reference(&mut self, args: &[String], pic: &Path) -> Result<String, String> {
        let mut a = args.to_vec();
        if !a.iter().any(|x| x == "--size" || x == "--crop") { a.extend(["--size".into(), "800".into()]); }
        let v = self.view(&a)?;
        if v.palette { return Err("look: --ref sets the motif beside the canvas, not the palette".into()); }
        let studio = root().canonicalize().map_err(|e| e.to_string())?;
        let pic = if pic.is_absolute() { pic.to_path_buf() } else { studio.join(pic) };
        let real = pic.canonicalize().map_err(|e| format!("--ref {}: {e}", pic.display()))?;
        if !real.starts_with(&studio) { return Err(format!("--ref {}: the motif is a picture in this studio ({})", pic.display(), studio.display())); }
        use image::ImageDecoder;
        let im = (|| -> image::ImageResult<image::RgbImage> {
            let mut dec = image::ImageReader::open(&real)?.into_decoder()?;
            let orient = dec.orientation()?;
            let mut im = image::DynamicImage::from_decoder(dec)?;
            im.apply_orientation(orient);
            Ok(im.into_rgb8())
        })().map_err(|e| format!("--ref {}: {e}", pic.display()))?;
        let c = self.s.canvas().ok_or("no canvas yet: the first chunk is canvas{...}")?;
        let (f, whole) = (c.window(), c.frame());
        let (iw, ih) = (im.width() as f32, im.height() as f32);
        let k = (iw / whole.w as f32).min(ih / whole.h as f32);
        let (ox, oy) = (0.5 * (iw - k * whole.w as f32), 0.5 * (ih - k * whole.h as f32));
        let lin: [f32; 256] = std::array::from_fn(|b| paint::color::srgb_to_linear(b as f32 / 255.0));
        let at = |x: f32, y: f32| -> [f32; 3] {
            let (x, y) = ((x - 0.5).clamp(0.0, iw - 1.0), (y - 0.5).clamp(0.0, ih - 1.0));
            let (x0, y0) = (x.floor() as u32, y.floor() as u32);
            let (x1, y1) = ((x0 + 1).min(im.width() - 1), (y0 + 1).min(im.height() - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let p = |xx: u32, yy: u32| im.get_pixel(xx, yy).0.map(|b| lin[b as usize]);
            let (a, b, cc, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
            [0, 1, 2].map(|q| (a[q] * (1.0 - fx) + b[q] * fx) * (1.0 - fy) + (cc[q] * (1.0 - fx) + d[q] * fx) * fy)
        };
        let motif: Vec<[f32; 3]> = (0..f.w * f.h).map(|i| at(ox + ((i % f.w + f.x0) as f32 + 0.5) * k, oy + ((i / f.w + f.y0) as f32 + 0.5) * k)).collect();
        let ((_, _, left), (w, h, right)) = look::render_pair(&c, &v, &motif)?;
        let scale = look::crop_scale(f, &v, w, h)?;
        drop(c);
        let (l, r) = (image::load_from_memory(&left).map_err(|e| e.to_string())?.to_rgb8(), image::load_from_memory(&right).map_err(|e| e.to_string())?.to_rgb8());
        let h = l.height().max(r.height());
        let mut both = image::RgbImage::from_pixel(l.width() + 12 + r.width(), h, image::Rgb([24, 24, 28]));
        image::imageops::replace(&mut both, &l, 0, 0);
        image::imageops::replace(&mut both, &r, (l.width() + 12) as i64, 0);
        let p = new_look(&session_dir(&self.name), &look::encode_png(both.as_raw(), both.width(), h)?)?;
        Ok(format!("{} ({}x{}): left the motif ({}), right the canvas{scale}\n", p.display(), both.width(), h, pic.display()))
    }

    fn ready(&self) -> Result<(), String> {
        self.validate()?;
        if self.written.as_deref() != Some(self.s.program(&self.name).as_str()) {
            return Err("session integrity: uncommitted state; restart required".into());
        }
        Ok(())
    }

    fn check_input(&mut self) -> Result<check::Input, String> {
        self.ready()?;
        self.s.wake().map_err(|e| format!("the painting couldn't be brought back: {e}"))?;
        Ok(check::Input {
            width: self.s.st.borrow().width,
            paper: self.s.st.borrow().paper,
            tubes: self.s.tube_box(),
            chunks: self.s.log.iter().map(|c| c.src.clone()).collect(),
            live: self.s.canvas().map(|a| (a.seen().iter().flat_map(|p| p.map(f32::to_bits)).collect(), a.surface_um().iter().map(|x| x.to_bits()).collect())),
        })
    }

    fn handle(&mut self, cmd: &str, args: &[String], payload: &str) -> Result<String, String> {
        let scratch = args.iter().any(|a| a == "--scratch");
        let new = args.iter().any(|a| a == "--new");
        let args: Vec<String> = args.iter().filter(|a| *a != "--scratch" && *a != "--new").cloned().collect();
        if new && !(scratch && cmd == "do") { return Err("--new starts a fresh scratch canvas: do --scratch --new".into()); }
        if !scratch {
            if let Some(sc) = self.scratch.as_mut() { sc.s.rest().map_err(|e| format!("the scratch canvas couldn't be put aside: {e}"))?; }
            self.s.wake().map_err(|e| format!("the painting couldn't be brought back: {e}"))?;
            return self.serve_cmd(cmd, &args, payload);
        }
        if !matches!(cmd, "do" | "look" | "probe" | "status" | "log" | "globals" | "save") {
            return Err(format!("{cmd} is the painting's: it takes no --scratch"));
        }
        self.ready()?;
        self.s.rest().map_err(|e| format!("the painting couldn't be put aside: {e}"))?;
        let mut out = String::new();
        if self.scratch.is_none() && !new { out += &self.resume_scratch(); }
        if new || (self.scratch.is_none() && cmd == "do") { out += &self.new_scratch().map_err(|e| format!("{out}{e}"))?; }
        let sc = self.scratch.as_mut().ok_or_else(|| format!("{out}there is no scratch canvas yet: the first chunk painted on it sets it up beside the painting"))?;
        if let Err(e) = sc.ready() {
            self.scratch = None;
            return Err(format!("{out}{e}\n(the scratch canvas is put away; the next chunk painted on it starts a fresh one)"));
        }
        sc.s.wake().map_err(|e| format!("{out}the scratch canvas couldn't be brought back: {e}"))?;
        out += &sc.serve_cmd(cmd, &args, payload).map_err(|e| format!("{out}{e}"))?;
        Ok(out)
    }

    fn run_own(&mut self, src: &str) -> Result<(), String> {
        self.ready()?;
        self.run_chunk(src)?;
        self.save_log()?;
        Ok(())
    }

    fn resume_scratch(&mut self) -> String {
        let name = scratch_name(&self.name);
        if !(log_path(&name).exists() || witness_path(&name).exists()) { return String::new(); }
        match Server::resume_as(name.clone(), Some(&self.s), self.display.clone(), &|_, _| {}) {
            Ok(sc) => { self.scratch = Some(Box::new(sc)); String::new() }
            Err(e) => {
                eprintln!("warning: the scratch canvas couldn't be reopened ({e}); it is put aside");
                match put_aside(&name) {
                    Ok(_) => "(the scratch canvas couldn't be reopened, so it is put aside)\n".into(),
                    Err(e) => format!("(the scratch canvas couldn't be reopened, nor put aside: {e})\n"),
                }
            }
        }
    }

    fn new_scratch(&mut self) -> Result<String, String> {
        let src = self.s.st.borrow().canvas_src.clone().ok_or("the scratch canvas is set up as a copy of the painting's canvas, and the painting has none yet: its first chunk is canvas{...}")?;
        let name = scratch_name(&self.name);
        self.scratch = None;
        let aside = put_aside(&name)?;
        let mut sc = Server::resume_as(name, Some(&self.s), self.display.clone(), &|_, _| {})?;
        sc.run_own(&src)?;
        self.scratch = Some(Box::new(sc));
        Ok(match aside {
            Some(p) => format!("a fresh scratch canvas (the last one's log is {})\n", p.strip_prefix(root()).unwrap_or(&p).display()),
            None => "a scratch canvas beside the painting, set up as the painting's canvas was\n".into(),
        })
    }

    fn serve_cmd(&mut self, cmd: &str, args: &[String], payload: &str) -> Result<String, String> {
        self.ready()?;
        match cmd {
            "note" => append_note(self.s.st.borrow().clock, payload),
            "status" => Ok(format!("{}\n", self.s.status())),
            "globals" => Ok(self.s.globals()),
            "do" => match self.run_chunk(payload) {
                Ok(ran) => {
                    let mut out = self.save_log()?;
                    let n = self.s.log.len();
                    session::PROGRESS.keep(n);
                    out.push_str(&ran.out);
                    out.push_str(&format!("{}\nok · chunk {n} ({:.2} s to compute)\n", time::time_of_day(self.s.st.borrow().clock), ran.secs));
                    if args.iter().any(|a| a == "--look") {
                        match self.look(&[], None) { Ok(l) => out.push_str(&l), Err(e) => out.push_str(&format!("(no look: {e})\n")) }
                    }
                    Ok(out)
                }
                Err(e) if self.s.unrestored => Err(format!("{e}\n(the chunk failed and is not in the log; status reports the rebuild's progress and other commands must retry after it)")),
                Err(e) if self.s.stale => Err(format!("{e}\n(the chunk failed and changed nothing. It had changed tables from earlier chunks, and though what they hold is back, how they are laid out (which decides the order `pairs` walks them in, from engine 3 only the length `#` finds in a table with holes) can't be put back, so the easel now rebuilds the painting from its log, as a reopen does; status reports progress and other commands must retry after that)")),
                Err(e) => Err(format!("{e}\n(the chunk failed and changed nothing)")),
            },
            "look" => self.look(args, None),
            "probe" => self.probe(args),
            "log" => Ok(self.s.program(&self.name)),
            "save" => {
                let (path, light) = save_args(args)?;
                let p = match path {
                    Some(p) if !p.is_absolute() => root().join(p),
                    Some(p) => p,
                    None => session_dir(&self.name).join(format!("{}.png", self.name)),
                };
                #[cfg(feature = "state-store")]
                if let Some(store) = &self.committed {
                    store.protect_output(&p).map_err(|e| e.to_string())?;
                    if same_file(&log_path(&self.name), &p)? || same_file(&self.witness(), &p)? {
                        return Err("save output must differ from the painting's journal exports".into());
                    }
                }
                let p = in_studio_png(&p)?;
                use std::os::unix::fs::MetadataExt;
                if std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.nlink() > 1) {
                    return Err("save: that picture has hard links: save to a new file in this studio".into());
                }
                let c = self.s.canvas().ok_or("no canvas yet")?;
                #[cfg(feature = "state-store")]
                if self.committed.is_some() { painting_store::atomic_output(&p, |part| deliver_lit(&c, part, light))?; } else { deliver_lit(&c, &p, light)?; }
                #[cfg(not(feature = "state-store"))]
                deliver_lit(&c, &p, light)?;
                Ok(format!("{}\n", p.display()))
            }
            "frames" => {
                self.frames = match args.first().map(|s| s.as_str()) {
                    Some("on") | None => true,
                    Some("off") => false,
                    _ => return Err("frames on|off".into()),
                };
                Ok(format!("frames {} ({})\n", if self.frames { "on" } else { "off" }, session_dir(&self.name).join("frames").display()))
            }
            "close" => {
                let note = self.save_log()?;
                let live = self.save_live()?;
                if let Some(pool) = &self.display { pool.flush()?; }
                if self.hand_frames.as_ref().is_some_and(|r| r.err.is_some()) {
                    frames::retry(&mut self.hand_frames)?;
                    if self.hand_frames.as_ref().is_some_and(|r| r.chunk != self.s.log.len()) {
                        let id = self.replay.identity(&self.s.program(&self.name), self.s.st.borrow().width)?;
                        frames::with(&mut self.hand_frames, || frames::chunk_end(self.s.canvas().as_deref(), self.s.log.len(), &id))?;
                    }
                }
                frames::with(&mut self.hand_frames, || { if let Some(c) = self.s.canvas() { frames::finish(&c); } });
                if let Some(e) = self.hand_frames.as_ref().and_then(|r| r.err.as_ref()) { return Err(format!("final hand-time frame not saved: {e}")); }
                Ok(format!("{note}{live}closed; the session is in {}\n", log_path(&self.name).display()))
            }
            o => Err(format!("unknown command {o:?}")),
        }
    }
}

// ---------------------------------------------------------------- replay & CLI tools

pub(crate) fn light_of(s: &str) -> Result<(f32, f32), String> {
    let p: Vec<f32> = s.split(',').map(|t| t.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("light {s}: want azimuth,elevation in degrees"))?;
    if p.len() != 2 || !p[0].is_finite() || !(0.0..=90.0).contains(&p[1]) {
        return Err(format!("light {s}: want azimuth,elevation in degrees (elevation 0 to 90)"));
    }
    Ok((p[0], p[1]))
}

fn save_args(args: &[String]) -> Result<(Option<PathBuf>, Option<(f32, f32)>), String> {
    if args.iter().any(|a| a == "--gallery") && args.iter().any(|a| a == "--light") {
        return Err("save: --light and --gallery are two lights; give one".into());
    }
    let (mut path, mut light, mut i) = (None, None, 0);
    while i < args.len() {
        match args[i].as_str() {
            "--light" => { light = Some(light_of(args.get(i + 1).ok_or("--light needs azimuth,elevation")?)?); i += 1; }
            "--gallery" => light = Some(GALLERY_LIGHT),
            a if !a.starts_with('-') && path.is_none() => path = Some(PathBuf::from(a)),
            o => return Err(format!("save [path] [--light az,el | --gallery]: unknown {o:?}")),
        }
        i += 1;
    }
    Ok((path, light))
}

fn in_studio_png(path: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    let refuse = |why: &str| Err(format!("save {}: {why}", path.display()));
    if path.extension().and_then(|e| e.to_str()).is_none_or(|e| !e.eq_ignore_ascii_case("png")) {
        return refuse("a picture is saved as a .png");
    }
    let studio = root().canonicalize().map_err(|e| format!("save: the studio {}: {e}", root().display()))?;
    let p = if path.is_absolute() { path.to_path_buf() } else { studio.join(path) };
    let mut base = p.parent().ok_or("save: no folder")?.to_path_buf();
    let mut tail = Vec::new();
    while !base.exists() {
        tail.push(base.file_name().ok_or_else(|| format!("save {}: no folder of it exists", path.display()))?.to_os_string());
        base = base.parent().ok_or("save: no folder")?.to_path_buf();
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) && !tail.is_empty() { return refuse("`..` in a folder that doesn't exist yet"); }
    let mut out = base.canonicalize().map_err(|e| format!("save {}: {e}", path.display()))?;
    if !out.starts_with(&studio) { return Err(format!("save {}: a picture is saved in this studio ({})", path.display(), studio.display())); }
    for n in tail.into_iter().rev() { out.push(n); }
    let out = out.join(p.file_name().ok_or("save: no file name")?);
    if std::fs::symlink_metadata(&out).is_ok_and(|m| m.file_type().is_symlink()) { return refuse("that is a link: save to a picture in this studio"); }
    Ok(out)
}

fn deliver(c: &Canvas, out: &Path) -> Result<(), String> { deliver_lit(c, out, None) }

fn deliver_lit(c: &Canvas, out: &Path, light: Option<(f32, f32)>) -> Result<(), String> {
    let f = c.window();
    let px = match light { Some((az, el)) => c.seen_lit(az, el, 1.0), None => c.seen() };
    let buf = output::rgb8_exact(&px, f.w);
    if let Some(d) = out.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    image::save_buffer(out, &buf, f.w as u32, f.h as u32, image::ColorType::Rgb8).map_err(|e| format!("{}: {e}", out.display()))
}

fn normalized_path(path: &Path) -> std::io::Result<PathBuf> {
    let mut pending: std::collections::VecDeque<_> = std::path::absolute(path)?.components().map(|c| c.as_os_str().to_os_string()).collect();
    let (mut resolved, mut links) = (PathBuf::new(), 0);
    while let Some(part) = pending.pop_front() {
        if part == "/" { resolved = PathBuf::from("/"); }
        else if part == ".." { resolved.pop(); }
        else if part != "." {
            resolved.push(part);
            match std::fs::read_link(&resolved) {
                Ok(target) => {
                    links += 1;
                    if links > 40 { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many symbolic links in output path")); }
                    resolved.pop();
                    for c in target.components().rev() { pending.push_front(c.as_os_str().to_os_string()); }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidInput) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(resolved)
}

fn same_file(a: &Path, b: &Path) -> Result<bool, String> {
    use std::os::unix::fs::MetadataExt;
    let resolve = |p: &Path| normalized_path(p).map_err(|e| format!("{}: {e}", p.display()));
    Ok(resolve(a)? == resolve(b)? || matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino())))
}

fn preflight_run(args: &[String], file: &Path, out: &Path, chunks: usize) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let checkpoint = flag(args, "--replay-checkpoint").map(PathBuf::from);
    if args.iter().any(|a| a == "--require-replay-checkpoint") && checkpoint.is_none() {
        return Err("--require-replay-checkpoint requires --replay-checkpoint".into());
    }
    let progress = checkpoint.as_deref().unwrap_or(out).with_extension("replay-progress.json");
    let mut outputs = vec![("source", file.to_path_buf()), ("--out", out.to_path_buf()), ("replay progress", progress)];
    if args.iter().any(|a| a == "--look") { outputs.push(("--look", out.with_extension("look.png"))); }
    for option in ["--checkpoint-out", "--replay-checkpoint", "--state-digest", "--dump-surface"] {
        if let Some(p) = flag(args, option) { outputs.push((option, PathBuf::from(p))); }
    }
    let resolve = |p: &Path| normalized_path(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut dirs: Vec<(&str, PathBuf)> = Vec::new();
    for option in ["--frames-dir", "--dump-state"] {
        let Some(p) = flag(args, option) else { continue };
        let dir = PathBuf::from(p);
        let resolved = resolve(&dir)?;
        for (name, path) in &outputs {
            let path = resolve(path)?;
            if path.starts_with(&resolved) || resolved.starts_with(&path) { return Err(format!("{name} must be outside {option}")); }
        }
        for (other, path) in &dirs {
            if resolved.starts_with(path) || path.starts_with(&resolved) { return Err(format!("{option} must be separate from {other}")); }
        }
        dirs.push((option, resolved.clone()));
        let mut generated = if option == "--frames-dir" { vec![dir.join("frames.tsv"), dir.join("frames.states")] }
            else { (1..=chunks).map(|n| dir.join(format!("chunk-{n:03}.state"))).chain([dir.join("final.ckpt")]).collect() };
        match std::fs::read_dir(&dir) {
            Ok(entries) => for entry in entries {
                let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
                for (name, output) in &outputs { if same_file(output, &path)? { return Err(format!("{name} must not alias an output in {option}")); } }
                if option == "--frames-dir" && path.extension().is_some_and(|e| e == "png") && path.file_stem().and_then(|n| n.to_str()).is_some_and(|n| n.parse::<usize>().is_ok()) {
                    generated.push(path);
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
        if option == "--frames-dir" {
            for path in &generated {
                let target = resolve(path)?;
                if target.parent() == Some(resolved.as_path()) && target.extension().is_some_and(|e| e == "png") && target.file_stem().and_then(|n| n.to_str()).is_some_and(|n| n.parse::<usize>().is_ok()) && target != resolved.join(path.file_name().unwrap()) {
                    return Err(format!("{option} must differ from source, progress and outputs"));
                }
            }
        }
        outputs.extend(generated.into_iter().map(|p| (option, p)));
    }
    let (mut paths, mut files) = (std::collections::BTreeSet::<PathBuf>::new(), std::collections::BTreeSet::new());
    for (name, path) in outputs {
        let resolved = resolve(&path)?;
        if resolved.ancestors().any(|p| paths.contains(p)) || paths.range(resolved.clone()..).next().is_some_and(|p| p.starts_with(&resolved)) || std::fs::metadata(&path).is_ok_and(|m| !files.insert((m.dev(), m.ino()))) {
            return Err(format!("{name} must differ from source, progress and outputs"));
        }
        paths.insert(resolved);
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let file = args.first().filter(|a| !a.starts_with('-')).ok_or(RUN_USAGE)?;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            #[cfg(feature = "state-store")]
            "--state-store" | "--state-budget-mib" if i + 1 < args.len() => i += 2,
            "--out" | "--dump-surface" | "--dump-state" | "--checkpoint-out" | "--frames-every" | "--frames-dir" | "--frame-width" | "--state-digest" | "--width" | "--light" | "--replay-checkpoint" | "--checkpoint-at" | "--until-chunk" | "--for-minutes" if i + 1 < args.len() => i += 2,
            "--look" | "--gallery" | "--require-replay-checkpoint" => i += 1,
            o => return Err(format!("run: unknown argument {o:?} ({RUN_USAGE})")),
        }
    }
    if flag(args, "--replay-checkpoint").is_some() && args.iter().any(|a| matches!(a.as_str(), "--state-store" | "--dump-state")) {
        return Err("--replay-checkpoint cannot resume a state store or per-chunk state dumps".into());
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("easel".into());
    let width = match flag(args, "--width") {
        None => width_for(&stem, Some(&text))?,
        Some(w) => w.parse::<usize>().ok().filter(|w| (16..=LIVE_WIDTH * 4).contains(w)).ok_or_else(|| format!("--width {w}: want px, 16 to {}", LIVE_WIDTH * 4))?,
    };
    let out = flag(args, "--out").map(PathBuf::from).unwrap_or_else(|| root().join("out/lua").join(format!("{stem}.png")));
    let chunks = parse_program(&text);
    if chunks.is_empty() { return Err(format!("{file}: no chunks (each starts with a line \"{}\")", session::MARK)); }
    preflight_run(args, Path::new(file), &out, chunks.len())?;
    #[cfg(feature = "state-store")]
    if flag(args, "--state-store").is_some() && width > LIVE_WIDTH {
        return Err(format!("--state-store keeps paintings of {LIVE_WIDTH} px; {file} is {width} px"));
    }
    #[cfg(feature = "state-store")]
    let mut store = match flag(args, "--state-store") {
        Some(dir) => {
            let path = PathBuf::from(dir);
            let resolved = normalized_path(&path).map_err(|e| e.to_string())?;
            let mut outputs = vec![PathBuf::from(file), out.clone()];
            for opt in ["--state-digest", "--dump-surface", "--checkpoint-out"] { if let Some(p) = flag(args, opt) { outputs.push(PathBuf::from(p)); } }
            if args.iter().any(|a| a == "--look") { outputs.push(out.with_extension("look.png")); }
            for p in outputs { if normalized_path(&p).map_err(|e| e.to_string())?.starts_with(&resolved) { return Err("source and outputs must be outside the painting store".into()); } }
            for opt in ["--dump-state", "--frames-dir"] {
                if let Some(p) = flag(args, opt) {
                    let p = normalized_path(Path::new(&p)).map_err(|e| e.to_string())?;
                    if p.starts_with(&resolved) || resolved.starts_with(&p) { return Err(format!("{opt} must be separate from the painting store")); }
                }
            }
            let budget = painting_store::PaintingStore::budget(flag(args, "--state-budget-mib").as_deref()).map_err(|e| e.to_string())?;
            let s = painting_store::PaintingStore::open(path, budget, painting_store::PaintingStore::runtime_identity().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            if s.current.is_some() { return Err("run --state-store needs an empty store; render-state opens its committed revision without replay".into()); }
            Some(s)
        }
        None if flag(args, "--state-budget-mib").is_some() => return Err("--state-budget-mib needs --state-store".into()),
        None => None,
    };
    let tubes = session::box_for(Some(&text)).map_err(|e| format!("{file}: {e}"))?;
    if args.iter().any(|a| a == "--gallery") && args.iter().any(|a| a == "--light") {
        return Err(format!("run: --light and --gallery are two lights; give one ({RUN_USAGE})"));
    }
    let light = if args.iter().any(|a| a == "--gallery") { Some(GALLERY_LIGHT) } else { flag(args, "--light").map(|l| light_of(&l)).transpose()? };
    let frames_cfg = match (flag(args, "--frames-every"), flag(args, "--frames-dir")) {
        (None, None) => None,
        (Some(e), Some(d)) => {
            let every: f64 = e.parse().map_err(|_| format!("--frames-every {e}: want seconds of hand time"))?;
            let fw = flag(args, "--frame-width").map(|w| w.parse::<u32>().map_err(|_| format!("--frame-width {w}: want px"))).transpose()?.unwrap_or(1000);
            Some((every, PathBuf::from(d), fw))
        }
        _ => return Err(format!("run: --frames-every and --frames-dir go together ({RUN_USAGE})")),
    };
    let mut s = Session::replay_with(width, tubes).and_then(|s| s.with_paper(session::logged_paper(&text))).map_err(|e| e.to_string())?;
    let mut batch = replay_checkpoint::Batch::open(args, &text, width, &mut s, &chunks, &out)?;
    if let Some((every, dir, fw)) = frames_cfg.clone() {
        frames::start(every, dir, fw, light, (batch.done > 0).then(|| (batch.done, batch.identity().clone())))?;
    }
    batch.begin()?;
    let frames_on = frames_cfg.is_some();
    let mut digests = flag(args, "--state-digest").map(|p| std::fs::File::create(&p).map_err(|e| format!("{p}: {e}"))).transpose()?;
    if let (Some(file), Some(rows)) = (&mut digests, &batch.digests) {
        for row in rows { file.write_all(row.as_bytes()).map_err(|e| e.to_string())?; }
    }
    let t0 = Instant::now();
    for (i, c) in chunks.iter().enumerate().skip(batch.done) {
        if batch.stopped() { break; }
        batch.begin_chunk(i + 1)?;
        let r = s.run(c).map_err(|e| format!("chunk {} failed:\n{e}", i + 1))?;
        #[cfg(feature = "state-store")]
        if let Some(store) = &mut store { store.publish(&s, &s.program(&stem)).map_err(|e| format!("state publication after chunk {} failed: {e}", i + 1))?; }
        print!("{}", r.out);
        eprintln!("  chunk {:>3}  {:>7.2}s", i + 1, r.secs);
        if paint::engine7::stats() { eprintln!("E7CHUNK\t{}\t{:.6}", i + 1, r.secs); }
        if let Some(f) = digests.as_mut() {
            let line = state_digest_line(&s, i + 1, r.secs);
            f.write_all(line.as_bytes()).map_err(|e| format!("--state-digest: {e}"))?;
            batch.digests.as_mut().unwrap().push(line);
        }
        if let Some(d) = flag(args, "--dump-state") { state_dump::write_chunk(&s, i + 1, Path::new(&d))?; }
        if frames_on { frames::chunk_end(s.canvas().as_deref(), i + 1, batch.identity())?; }
        if batch.completed(&s, i + 1)? { break; }
    }
    if batch.done < chunks.len() { return Ok(()); }
    let paint_secs = t0.elapsed().as_secs_f64();
    if let Some(d) = flag(args, "--dump-state") { state_dump::write_save(&s, &text, Path::new(&d))?; }
    let c = s.canvas().ok_or("the program never made a canvas")?.clone();
    if frames_on {
        frames::finish(&c);
        let rec = frames::stop().ok_or("frames: the recorder went away")?;
        if let Some(e) = rec.err { return Err(format!("frames: {e}")); }
        eprintln!("frames: {} written ({} hand-time intervals of {}s crossed, {} chunks) over {:.1} min of hand time → {}", rec.written, rec.ticks, flag(args, "--frames-every").unwrap_or_default(), chunks.len(), rec.hand / 60.0, flag(args, "--frames-dir").unwrap_or_default());
    }
    deliver_lit(&c, &out, light)?;
    eprintln!("wrote {} ({} chunks, painted in {paint_secs:.1}s, total {:.1}s)", out.display(), chunks.len(), t0.elapsed().as_secs_f64());
    if let Some(p) = flag(args, "--dump-surface") {
        let (w, h, v) = c.kept_surface_um();
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(&p, bytes).map_err(|e| format!("{p}: {e}"))?;
        eprintln!("surface {w}x{h} µm → {p}");
    }
    if args.iter().any(|a| a == "--look") {
        let jpg = out.with_extension("look.png");
        let (w, h) = look::look(&c, &look::View::default(), &jpg)?;
        println!("{} ({w}x{h})", jpg.display());
    }
    drop(c);
    if let Some(p) = flag(args, "--checkpoint-out") {
        let path = Path::new(&p);
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) { std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?; }
        if !save::write(&s, &text, path)? { return Err("the program never made a canvas".into()); }
        eprintln!("checkpoint → {p} (finishable, not a resumable Lua session)");
    }
    Ok(())
}

fn check_save_outputs(cmd: &str, save: &str, out: &str, log: Option<&str>) -> Result<(), String> {
    if same_file(Path::new(save), Path::new(out))? || log.is_some_and(|l| same_file(Path::new(l), Path::new(out)).unwrap_or(true)) {
        return Err(format!("{cmd} output must differ from the save and source log"));
    }
    Ok(())
}

fn render_checkpoint(args: &[String]) -> Result<(), String> { render_checkpoint_from(args, |p| save::read(p)) }

fn render_checkpoint_from(args: &[String], read: impl FnOnce(&Path) -> Result<save::Restored, String>) -> Result<(), String> {
    let (mut files, mut mode, mut log, mut bounded, mut i) = (Vec::new(), "gallery".to_string(), None::<String>, false, 0);
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => { mode = args[i + 1].clone(); i += 1; }
            "--log" if i + 1 < args.len() => { log = Some(args[i + 1].clone()); i += 1; }
            "--look" => bounded = true,
            a if !a.starts_with('-') => files.push(a.to_string()),
            o => return Err(format!("render-checkpoint: unknown argument {o:?}\n{RENDER_CHECKPOINT_USAGE}")),
        }
        i += 1;
    }
    let [checkpoint, out] = files.as_slice() else { return Err(RENDER_CHECKPOINT_USAGE.into()) };
    check_save_outputs("render-checkpoint", checkpoint, out, log.as_deref())?;
    let light = match mode.as_str() {
        "color" | "normal" => None,
        "gallery" => Some(GALLERY_LIGHT),
        "relief" => Some(look::DISPLAY_PRESETS[1].light),
        o => return Err(format!("--mode {o}: color, gallery, relief")),
    };
    let t0 = Instant::now();
    let r = read(Path::new(checkpoint))?;
    if let Some(l) = log {
        let text = std::fs::read_to_string(&l).map_err(|e| format!("{l}: {e}"))?;
        if fnv1a(text.as_bytes()) != r.log_fnv || parse_program(&text).len() != r.chunks {
            return Err(format!("{checkpoint} is not a save of {l} (chunk count or text differs)"));
        }
    }
    let c = r.session.canvas().ok_or("the save holds no canvas")?;
    if bounded { look::look(&c, &look::View { light, ..Default::default() }, Path::new(out))?; } else { deliver_lit(&c, Path::new(out), light)?; }
    eprintln!("wrote {out} ({} saved chunks, {mode}, no replay, {:.2}s)", r.chunks, t0.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(feature = "state-store")]
fn render_state(args: &[String]) -> Result<(), String> {
    let Some(dir) = args.first().filter(|s| !s.starts_with('-')) else { return Err("render-state <store directory> <out.png> [--mode color|gallery|relief] [--look]".into()) };
    let Some(out) = args.get(1).filter(|s| !s.starts_with('-')) else { return Err("render-state needs an output PNG".into()) };
    let resolved = normalized_path(Path::new(dir)).map_err(|e| e.to_string())?;
    if normalized_path(Path::new(out)).map_err(|e| e.to_string())?.starts_with(resolved) { return Err("render-state output must be outside the store".into()); }
    let revision = painting_store::ReadRevision::open(PathBuf::from(dir)).map_err(|e| format!("state integrity: {e}"))?;
    revision.protect_output(Path::new(out)).map_err(|e| e.to_string())?;
    for pair in args[2..].windows(2) {
        if pair[0] == "--log" && same_file(Path::new(&pair[1]), Path::new(out))? { return Err("render-state output must differ from the source log".into()); }
    }
    let mut render = vec![dir.clone()];
    render.extend_from_slice(&args[1..]);
    painting_store::atomic_output(Path::new(out), |part| {
        render[1] = part.to_string_lossy().into_owned();
        render_checkpoint_from(&render, |path| save::read_from(revision.checkpoint().map_err(|e| e.to_string())?, path))
    })?;
    eprintln!("committed revision {} ({} source bytes)", revision.id, revision.source.len());
    Ok(())
}

fn finish_cmd(args: &[String]) -> Result<(), String> {
    let (mut coats, mut varnish, mut cracks, mut relief) = ("0.4".to_string(), true, true, false);
    let (mut print_chunk, mut log, mut files, mut i) = (false, None::<String>, Vec::new(), 0);
    while i < args.len() {
        match args[i].as_str() {
            "--coats" if i + 1 < args.len() => { coats = args[i + 1].clone(); i += 1; }
            "--log" if i + 1 < args.len() => { log = Some(args[i + 1].clone()); i += 1; }
            "--no-varnish" => varnish = false,
            "--no-cracks" => cracks = false,
            "--relief" => relief = true,
            "--print-chunk" => print_chunk = true,
            a if !a.starts_with('-') => files.push(a.to_string()),
            o => return Err(format!("finish: unknown argument {o:?}\n{FINISH_USAGE}")),
        }
        i += 1;
    }
    if coats.is_empty() || !coats.chars().all(|c| c.is_ascii_digit() || c == '.') || coats.matches('.').count() > 1 || coats == "." {
        return Err(format!("--coats takes a number, not '{coats}'"));
    }
    let chunk = finish::chunk(&coats, varnish, cracks, relief);
    if print_chunk {
        if !files.is_empty() { return Err(FINISH_USAGE.into()); }
        println!("{chunk}");
        return Ok(());
    }
    let [save, out] = files.as_slice() else { return Err(FINISH_USAGE.into()) };
    check_save_outputs("finish", save, out, log.as_deref())?;
    let t0 = Instant::now();
    let r = save::read(Path::new(save))?;
    if let Some(l) = &log {
        let text = std::fs::read_to_string(l).map_err(|e| format!("{l}: {e}"))?;
        let n = parse_program(&text).len();
        if fnv1a(text.as_bytes()) != r.log_fnv || n != r.chunks {
            return Err(format!("{save} is not a save of {l} ({} chunks in the save, {n} in the log, or the text differs)", r.chunks));
        }
    }
    let restored = t0.elapsed().as_secs_f64();
    let mut s = r.session;
    let mut finish_secs = 0.0;
    if !chunk.is_empty() {
        let ran = s.run(&chunk).map_err(|e| format!("the finishing chunk failed:\n{e}"))?;
        print!("{}", ran.out);
        finish_secs = ran.secs;
    }
    let c = s.canvas().ok_or("the save holds no canvas")?;
    deliver(&c, Path::new(out))?;
    eprintln!("wrote {out} (restored {} chunks in {restored:.1}s, finished in {:.1}s, total {:.1}s)", r.chunks, finish_secs, t0.elapsed().as_secs_f64());
    Ok(())
}

/// Fixed golden-compatible digest format (`--state-digest`).
fn state_digest_line(s: &Session, n: usize, secs: f64) -> String {
    let mut st = s.st.borrow_mut();
    let canvas = match st.canvas.as_ref() {
        Some(c) => { let mut h = save::Fnv1a::new(); c.write_state(&mut h, "").expect("checkpoint hashing"); h.finish() }
        None => 0,
    };
    let brushes: Vec<String> = st.live_brushes().iter().map(|b| format!("{:?}", b.borrow())).collect();
    let rags: Vec<String> = st.live_rags().iter().map(|r| format!("{:?}", r.borrow())).collect();
    let brushes_h = fnv1a(brushes.iter().chain(&rags).cloned().collect::<Vec<_>>().join("\n").as_bytes());
    let studio = format!("seed={} clock={:?} clock0={:?} chunk={} calls={} setup={:?} piles={:?} rng={:?}", st.seed, st.clock, st.clock0, st.chunk, st.calls, st.setup, st.hand.piles, st.rng);
    let studio_h = fnv1a(studio.as_bytes());
    let knives: Vec<String> = st.live_knives().iter().map(|k| format!("{:?}", k.borrow())).collect();
    let knives_s = if knives.is_empty() { String::new() } else { format!(" knives={:016x} nknives={}", fnv1a(knives.join("\n").as_bytes()), knives.len()) };
    format!("chunk {n} secs={secs:.3} canvas={canvas:016x} brushes={brushes_h:016x} nbrushes={} studio={studio_h:016x}{knives_s}\n", brushes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jpeg_motif_can_be_read() {
        let im = image::RgbImage::from_fn(16, 12, |x, y| image::Rgb([(x * 16) as u8, (y * 20) as u8, 128]));
        let mut jpg = Vec::new();
        im.write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
        assert_eq!(image::load_from_memory(&jpg).unwrap().to_rgb8().dimensions(), (16, 12));
    }

    #[test]
    fn probe_region_matches_full_frame_lighting_and_stages() {
        let mut s = Session::new(400).unwrap();
        s.run(r#"canvas{size=300, aspect=1.25, linen=15, seed=7, ground={{pile={{"lead white",1}},um=120,apply="knife"}}}; p=pile{{"Prussian blue",1}}; k=knife{width=40}; k:load(p,0.9); k:lay({{100,100},{260,200}},{pressure={0.3,0.4}})"#).unwrap();
        let c = s.canvas().unwrap();
        let (plain, lit, stages) = (c.seen(), c.seen_lit(GALLERY_LIGHT.0, GALLERY_LIGHT.1, 1.0), c.stages());
        let w = c.window().w;
        for rect in [[50, 40, 51, 41], [40, 35, 110, 95]] {
            let (sums, counts) = c.probe_region(rect, GALLERY_LIGHT.0, GALLERY_LIGHT.1, 1.0);
            let (mut esums, mut ecounts) = ([[0.0f64; 3]; 2], [0usize; 4]);
            for y in rect[1]..rect[3] {
                for x in rect[0]..rect[2] {
                    let i = y * w + x;
                    for q in 0..3 { esums[0][q] += plain[i][q] as f64; esums[1][q] += lit[i][q] as f64; }
                    ecounts[stages[i] as usize] += 1;
                }
            }
            assert_eq!(counts, ecounts);
            for k in 0..2 { for q in 0..3 { assert!((sums[k][q] - esums[k][q]).abs() < 1e-4, "{rect:?} {k} {q}"); } }
        }
    }

    #[test]
    fn palette_and_held_knife_previews_keep_the_paintings_film_optics() {
        for (engine, film) in [(8, false), (8, true), (9, false), (9, true)] {
            let mut tubes = paint::Palette::new("preview study", paint::palette::catalog());
            (tubes.engine, tubes.glaze_film, tubes.drain) = (engine, film, true);
            let blue = tubes.tubes.iter().position(|t| t.name == "Prussian blue").unwrap();
            let paint = tubes.pile(vec![(blue, 1.0)]).laid(0.8);
            let mut s = Session::replay_with(1000, tubes).unwrap();
            s.run(r#"canvas{size=440, aspect=1, linen=15, seed=7, ground={{pile={{"lead white",1}},um=120,apply="knife"}}}; p=pile{{"Prussian blue",1},medium=0.8}; k=knife{width=30}; k:load(p,0.55)"#).unwrap();
            let before = (state_digest_line(&s, 1, 0.0), s.program("t"), s.st.borrow().clock);
            let held = s.held("k").unwrap().0;
            let spectral = engine >= paint::PIGMENT_MIXER && film;
            assert_eq!(held.spectral_films, spectral);
            for (a, b) in held.over([1.0; 3], 0.05).into_iter().zip(paint.over([1.0; 3], 0.05)) { assert!((a - b).abs() < 2e-6); }
            let mut board = Canvas::new(1600, 1000.0 / 230.0, paint::hex("#d6d1c7")).with_size_mm(420.0).with_engine(engine).with_drain(true).with_glaze_film(spectral);
            for _ in 0..3 {
                let mut knife = paint::Knife::new(34.0).with_engine(engine);
                knife.load(paint::Paint::body(paint::hex("#0d0c0c")), 1.0);
                board.knife(&mut knife, &[(100.0, 140.0), (240.0, 140.0)], (0.3, 0.3), Some(std::f32::consts::FRAC_PI_2), true, 0.0);
            }
            board.dry();
            let mut knife = paint::Knife::new(46.0);
            knife.load(paint.clone(), 1.0);
            board.knife(&mut knife, &[(40.0, 70.0), (70.0, 76.0)], (0.12, 0.08), None, true, 0.25);
            let mut smear = paint::Knife::new(30.0);
            smear.load(paint.clone(), 0.55);
            board.knife(&mut smear, &[(120.0, 60.0), (165.0, 130.0), (215.0, 205.0)], (0.35, 1.0), None, true, 0.05);
            let expected = look::render_rgb(&board, &look::View { light: Some(GALLERY_LIGHT), ..Default::default() }).unwrap();
            let actual = image::load_from_memory(&{ let st = s.st.borrow(); palette_look::render(&st.board, &st.tubes).unwrap().2 }).unwrap().to_rgb8();
            assert!(image::imageops::crop_imm(&actual, 100, 40, 140, 160).to_image() == image::imageops::crop_imm(&expected, 100, 40, 140, 160).to_image());
            let c = s.canvas().unwrap();
            let mut blade = Canvas::new(1000, 1000.0 / 62.0, paint::hex("#9aa0a6")).with_size_mm(1000.0 * c.mm_per_unit()).with_engine(engine).with_drain(true).with_glaze_film(spectral);
            drop(c);
            let mut knife = paint::Knife::new(30.0);
            knife.load(paint, 0.55);
            blade.knife(&mut knife, &[(10.0, 31.0), (110.0, 31.0)], (0.15, 0.1), None, true, 0.25);
            let expected = look::render_rgb(&blade, &look::View { crop: Some([30.0, 10.0, 90.0, 52.0]), ..Default::default() }).unwrap();
            let actual = image::load_from_memory(&hold_look(&s, "k", (500.0, 500.0), &look::View::default()).unwrap().2).unwrap().to_rgb8();
            assert!(image::imageops::crop_imm(&actual, 120, 99, 60, 42).to_image() == expected);
            assert_eq!(before, (state_digest_line(&s, 1, 0.0), s.program("t"), s.st.borrow().clock));
        }
    }

    #[test]
    fn held_stick_contact_gating_and_scaled_masks() {
        let mut s = Session::new(1000).unwrap().with_paper(true).unwrap();
        s.run(r#"canvas{size=200, aspect=1.25, seed=3, paper={grammage=200}}"#).unwrap();
        s.run(r#"P = {glow = pastel(pile{{"vermilion", 1}}, {kind="soft"})}"#).unwrap();
        let before = (state_digest_line(&s, 2, 0.0), s.program("t"), s.st.borrow().clock);
        let plain = look::View::default();
        let at = (500.0, 400.0);
        let (stick, turned) = s.held_stick("P.glow").unwrap();
        assert_eq!(turned, 0.0);
        let (w, h, png, note) = stick_hold_look(&s, "P.glow", at, [1.5, 60.0, 45.0, 0.0], &plain).unwrap();
        let bare = look::render_rgb(&s.canvas().unwrap(), &look::View { crop: Some([at.0 - 60.0, at.1 - 60.0, at.0 + 60.0, at.1 + 60.0]), ..Default::default() }).unwrap();
        assert_eq!((w, h), (bare.width() as usize, bare.height() as usize));
        let held = image::load_from_memory(&png).unwrap().to_rgb8();
        assert!(held.pixels().zip(bare.pixels()).any(|(a, b)| a[0] as i32 - a[2] as i32 > b[0] as i32 - b[2] as i32 + 40));
        let touch = |n: &str| n.strip_prefix("touching ").and_then(|t| t.split(' ').next()).and_then(|t| t.parse::<f32>().ok()).unwrap();
        let bed = |n: &str| n.split("settle over ").nth(1).and_then(|t| t.split(' ').next()).and_then(|t| t.parse::<f32>().ok()).unwrap();
        let (.., flat) = stick_hold_look(&s, "P.glow", at, [2.0, 0.0, 135.0, 0.0], &plain).unwrap();
        assert!(touch(&flat) > touch(&note) && bed(&flat) > 3.0 * bed(&note));
        assert_eq!(before, (state_digest_line(&s, 2, 0.0), s.program("t"), s.st.borrow().clock));
        assert_eq!(s.held_stick("P.glow").unwrap().0, stick);
        assert!(s.held_stick("nope").unwrap_err().contains("holds no pastel stick"));
        assert!(stick_hold_look(&s, "P.glow", (1400.0, 400.0), [1.5, 60.0, 45.0, 0.0], &plain).unwrap_err().contains("not on the canvas"));
        let edges = look::View::parse(&["--mode".into(), "edges".into()]).unwrap();
        assert!(stick_hold_look(&s, "P.glow", at, [1.5, 60.0, 45.0, 0.0], &edges).is_err());

        for paper in [false, true] {
            let mut server = Server {
                name: "test".into(), build: 0, s: Session::new(160).unwrap().with_paper(paper).unwrap(),
                frames: false, written: None, replayed: 0, scratch: None, display: None,
                replay: replay_checkpoint::Live::new(), hand_frames: None,
                #[cfg(feature = "state-store")] committed: None,
                #[cfg(feature = "state-store")] state_failed: false,
            };
            for f in ["--pose", "--side"] {
                let e = server.look(&["--ref", "missing.jpg", f, "garbage"].map(String::from), None).unwrap_err();
                assert!(e.contains(if paper { "go with --hold" } else { "paper-and-pastel switch" }), "{e}");
            }
        }
    }
}
