//! `easel check` off the request thread, plus `client_gone` socket detection.

use crate::session::Session;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const HOOK_EVERY: u32 = 1_000_000;
const STOPPED: &str = "check stopped";

#[repr(C)]
struct PollFd { fd: i32, events: i16, revents: i16 }
#[cfg(target_os = "linux")]
type NFds = u64;
#[cfg(not(target_os = "linux"))]
type NFds = u32;
unsafe extern "C" { fn poll(fds: *mut PollFd, n: NFds, timeout: i32) -> i32; }
const POLLOUT: i16 = 0x4;
const POLLERR: i16 = 0x8;
const POLLHUP: i16 = 0x10;
const POLLNVAL: i16 = 0x20;

pub fn client_gone(conn: &UnixStream) -> bool {
    let mut p = PollFd { fd: conn.as_raw_fd(), events: POLLOUT, revents: 0 };
    if unsafe { poll(&mut p, 1, 0) } < 0 { return false; }
    if p.revents & (POLLERR | POLLNVAL) != 0 { return true; }
    if cfg!(target_os = "linux") { p.revents & POLLHUP != 0 } else { p.revents & POLLHUP != 0 && p.revents & POLLOUT == 0 }
}

pub struct Input {
    pub width: usize,
    pub paper: bool,
    pub tubes: paint::Palette,
    pub chunks: Vec<String>,
    pub live: Option<(Vec<u32>, Vec<u32>)>,
}

pub struct Job { stop: Arc<AtomicBool> }

impl Job {
    pub fn stop(&self) { self.stop.store(true, Ordering::Relaxed); }
}

pub fn start(conn: UnixStream, input: Input) -> Result<Job, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let job = Job { stop: stop.clone() };
    std::thread::Builder::new().name("check".into()).stack_size(64 << 20).spawn(move || {
        let t0 = Instant::now();
        let n = input.chunks.len();
        let r = replay(&conn, &input, &stop);
        let gone = client_gone(&conn);
        let (reply, how) = match &r {
            Ok(true) => (format!("ok\nreplay matches the live canvas within tolerance ({n} chunks, {:.1}s)\n", t0.elapsed().as_secs_f64()), "ok"),
            Ok(false) => ("err\nreplay DIFFERS from the live canvas beyond tolerance; the log is the painting, so close and reopen to continue from it\n".to_string(), "err"),
            Err(e) => (
                format!("err\n{e}\n"),
                if gone { "abandoned (the client went away)" } else if stop.load(Ordering::Relaxed) { "stopped (a newer check, or close)" } else { "err" },
            ),
        };
        if !gone { let mut conn = conn; let _ = conn.write_all(reply.as_bytes()); }
        eprintln!("check {:.2}s {how}", t0.elapsed().as_secs_f64());
    }).map_err(|e| format!("could not start the check: {e}"))?;
    Ok(job)
}

fn replay(conn: &UnixStream, input: &Input, stop: &Arc<AtomicBool>) -> Result<bool, String> {
    let give_up = |stop: &AtomicBool, conn: &UnixStream| stop.load(Ordering::Relaxed) || client_gone(conn);
    let mut fresh = Session::replay_with(input.width, input.tubes.clone()).and_then(|s| s.with_paper(input.paper)).map_err(|e| e.to_string())?;
    {
        let (stop, conn) = (stop.clone(), conn.try_clone().map_err(|e| e.to_string())?);
        fresh.lua.set_hook(mlua::HookTriggers::new().every_nth_instruction(HOOK_EVERY), move |_, _| {
            if give_up(&stop, &conn) { Err(mlua::Error::runtime(STOPPED)) } else { Ok(mlua::VmState::Continue) }
        }).map_err(|e| e.to_string())?;
    }
    for (i, c) in input.chunks.iter().enumerate() {
        if give_up(stop, conn) { return Err(format!("{STOPPED} before chunk {} of {}", i + 1, input.chunks.len())); }
        fresh.run(c).map_err(|e| if give_up(stop, conn) { format!("{STOPPED} in chunk {} of {}", i + 1, input.chunks.len()) } else { format!("replay failed at chunk {}: {e}", i + 1) })?;
    }
    Ok(match (&input.live, fresh.canvas()) {
        (Some((seen, surface)), Some(b)) => matches(seen, surface, &b.seen(), b.surface_um()),
        (None, None) => true,
        _ => false,
    })
}

fn matches(seen: &[u32], surface: &[u32], replay_seen: &[paint::Rgb], replay_surface: &[f32]) -> bool {
    if seen.len() != replay_seen.len() * 3 || surface.len() != replay_surface.len() || replay_seen.len() != replay_surface.len() {
        return false;
    }
    let ch = |v: f32| (paint::color::linear_to_srgb(v) * 255.0).round() as u8;
    seen.iter().zip(replay_seen.iter().flatten()).all(|(&a, &b)| {
        let a = f32::from_bits(a);
        a.is_finite() && b.is_finite() && ch(a).abs_diff(ch(b)) <= 2
    }) && surface.iter().zip(replay_surface).all(|(&a, &b)| {
        let a = f32::from_bits(a);
        a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-6 + 1e-5 * a.abs()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(u: u8) -> f32 { paint::color::srgb_to_linear(f32::from(u) / 255.0) }
    fn bits(v: &[paint::Rgb]) -> Vec<u32> { v.iter().flat_map(|p| p.map(f32::to_bits)).collect() }
    fn bits_f(v: &[f32]) -> Vec<u32> { v.iter().map(|x| x.to_bits()).collect() }

    #[test]
    fn color_surface_nonfinite_and_count_tolerances() {
        let live = bits(&[[lin(100); 3]; 4]);
        let surf = bits_f(&[50.0; 4]);
        for lvl in 98..=102 { assert!(matches(&live, &surf, &[[lin(lvl); 3]; 4], &[50.0; 4])); }
        assert!(matches(&bits(&[[0.0; 3]]), &bits_f(&[0.0]), &[[0.0001; 3]], &[0.0]));
        let one = bits(&[[lin(100); 3]]);
        for ch in 0..3 {
            for lvl in [97, 103] {
                let mut r = [[lin(100); 3]];
                r[0][ch] = lin(lvl);
                assert!(!matches(&one, &bits_f(&[0.0]), &r, &[0.0]));
            }
        }
        let col = [[lin(100); 3]];
        for (a, b, ok) in [(0.0, 1e-6, true), (0.0, 1.1e-6, false), (100.0, 100.0009, true), (100.0, 100.002, false), (-100.0, -100.0009, true)] {
            assert_eq!(matches(&one, &bits_f(&[a]), &col, &[b]), ok);
        }
        let s0 = bits_f(&[0.0]);
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!matches(&bits(&[[v; 3]]), &s0, &[[v; 3]], &[0.0]));
            assert!(!matches(&one, &s0, &[[v; 3]], &[0.0]));
            assert!(!matches(&one, &bits_f(&[v]), &col, &[v]));
        }
        assert!(!matches(&one[..2], &s0, &col, &[0.0]));
        assert!(!matches(&one, &s0, &col.repeat(2), &[0.0]));
        assert!(!matches(&one, &s0, &col, &[0.0, 0.0]));
        assert!(!matches(&one, &[], &col, &[0.0]));
    }
}
