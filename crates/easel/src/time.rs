//! Hand clock and automatic paint aging across painting verbs.

use crate::api::{S, Studio};
use paint::tally::Piles;

pub const SLICE_MIN: f32 = 15.0;
pub const GRAIN_MIN: f64 = 1.0;
pub const START_MIN: f64 = 9.0 * 60.0;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Hand { pub piles: Piles }

pub enum Verb { Marks, Pass, Query, Wait }

thread_local! {
    static DRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub trait EffectValue: serde::Serialize + serde::de::DeserializeOwned {}
impl<T: serde::Serialize + serde::de::DeserializeOwned> EffectValue for T {}

pub fn verb_dry<R: EffectValue>(st: &S, kind: Verb, f: impl FnOnce(&mut Studio) -> mlua::Result<R>) -> mlua::Result<R> {
    struct Restore(bool);
    impl Drop for Restore { fn drop(&mut self) { DRY.with(|d| d.set(self.0)); } }
    let _r = Restore(DRY.with(|d| d.replace(true)));
    verb(st, kind, f)
}

pub fn verb<R: EffectValue>(st: &S, kind: Verb, f: impl FnOnce(&mut Studio) -> mlua::Result<R>) -> mlua::Result<R> {
    let marks = matches!(kind, Verb::Marks | Verb::Pass);
    let result = unmarked_verb(st, kind, f);
    if marks && result.is_ok() { st.borrow_mut().mark_effects += 1; }
    result
}

pub fn unmarked_verb<R: EffectValue>(st: &S, kind: Verb, f: impl FnOnce(&mut Studio) -> mlua::Result<R>) -> mlua::Result<R> {
    let tag = match kind { Verb::Marks => "marks", Verb::Pass => "pass", Verb::Query => "query", Verb::Wait => "wait" };
    crate::replay_checkpoint::effect(st, tag, || verb_inner(st, kind, f))
}

pub fn read<R: EffectValue>(tag: &str, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> {
    crate::replay_checkpoint::read(tag, f)
}

fn verb_inner<R>(st: &S, kind: Verb, f: impl FnOnce(&mut Studio) -> mlua::Result<R>) -> mlua::Result<R> {
    if matches!(kind, Verb::Query | Verb::Wait) { flush(st, true); }
    if matches!(kind, Verb::Marks | Verb::Pass) && !DRY.with(|d| d.get()) && st.borrow().canvas.as_ref().is_some_and(|c| c.has_sheet()) {
        return Err(mlua::Error::runtime("a sheet of paper lies on the picture: only pastel, the finger, a dry brush (b:dust), a puff (blow), a tap (tap), the eraser and fixative are modeled with one down; lift it first (lift_sheet())"));
    }
    let r = {
        let mut g = st.borrow_mut();
        let r = f(&mut g)?;
        if let (Verb::Wait, Some(c)) = (&kind, g.canvas.as_ref()) { g.clock = c.clock() - g.clock0; }
        r
    };
    match kind {
        Verb::Marks => flush(st, false),
        Verb::Pass | Verb::Wait => flush(st, true),
        Verb::Query => {}
    }
    let s = st.borrow();
    if let Some(c) = s.canvas.as_ref() { crate::frames::after_verb(c); }
    if s.live { crate::session::PROGRESS.verb(&s); }
    Ok(r)
}

pub(crate) fn flush(st: &S, force: bool) {
    let _ = crate::replay_checkpoint::effect(st, if force { "flush" } else { "grain" }, || {
        let mut g = st.borrow_mut();
        let s = &mut *g;
        if let Some(c) = s.canvas.as_mut() && (force || c.hand_owed_secs() / 60.0 >= GRAIN_MIN) {
            c.clock_hand_min();
            s.clock = c.clock() - s.clock0;
        }
        Ok(())
    });
}

pub fn start(c: &mut paint::Canvas) {
    c.set_hand_time(Some(SLICE_MIN));
    crate::frames::begin(c);
}

pub fn trip(st: &S, color: paint::Rgb) {
    let mut g = st.borrow_mut();
    let s = &mut *g;
    if let Some(c) = s.canvas.as_mut() { s.hand.piles.trip(c.tally_mut(), color); }
}

pub fn knife(st: &S, color: paint::Rgb) {
    let mut g = st.borrow_mut();
    let s = &mut *g;
    if let Some(c) = s.canvas.as_mut() { s.hand.piles.knife(c.tally_mut(), color); }
}

pub fn time_of_day(clock: f64) -> String {
    let t = START_MIN + clock.max(0.0);
    let (day, m) = ((t / 1440.0).floor() as u64 + 1, (t % 1440.0).floor() as u64);
    format!("day {day}, {:02}:{:02}", m / 60, m % 60)
}
