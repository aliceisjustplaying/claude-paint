//! Lua masks are immutable. Keep the newest ones dense for expressions and
//! pack flat stretches of older ones. A callback can sample any number of
//! packed masks per pixel without expanding them or churning the cache.
use paint::{Frame, Mask};
use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::mem::size_of;
use std::rc::{Rc, Weak};

pub(super) const HOT_BYTES: usize = 96 << 20;
const BLOCK: usize = 64;

#[derive(Clone)]
pub struct M(Rc<RefCell<Storage>>, OnceCell<f64>);

enum Storage {
    Dense(Rc<Mask>),
    Packed(Frame, Box<[Block]>, Box<[f32]>),
}

enum Block {
    Solid(f32),
    Pixels(u32),
}

fn packed_at(blocks: &[Block], pixels: &[f32], i: usize) -> f32 {
    match blocks[i / BLOCK] {
        Block::Solid(v) => v,
        Block::Pixels(start) => pixels[start as usize + i % BLOCK],
    }
}

impl Storage {
    fn pack(&mut self) {
        let Self::Dense(m) = self else { return };
        let mut blocks = Vec::with_capacity(m.data.len().div_ceil(BLOCK));
        let mut used = 0;
        // A bitwise comparison keeps signed zeroes and NaN payloads intact.
        for chunk in bytemuck::cast_slice::<f32, u32>(&m.data).chunks(BLOCK) {
            blocks.push(if chunk[1..] == chunk[..chunk.len() - 1] {
                Block::Solid(f32::from_bits(chunk[0]))
            } else {
                let Ok(offset) = u32::try_from(used) else { return };
                used += chunk.len();
                // Noisy masks can be nearly all detail. Keep those dense.
                if used > m.data.len() * 3 / 4 { return; }
                Block::Pixels(offset)
            });
        }
        let mut pixels = Vec::with_capacity(used);
        for (block, chunk) in blocks.iter().zip(m.data.chunks(BLOCK)) {
            if matches!(block, Block::Pixels(_)) {
                pixels.extend_from_slice(chunk);
            }
        }
        *self = Self::Packed(m.f, blocks.into_boxed_slice(), pixels.into_boxed_slice());
    }

    fn copy(&self) -> Mask {
        match self {
            Self::Dense(m) => (**m).clone(),
            Self::Packed(f, blocks, pixels) => {
                let len = f.w * f.h;
                let mut data = Vec::with_capacity(len);
                for block in blocks {
                    let n = BLOCK.min(len - data.len());
                    match *block {
                        Block::Solid(v) => data.resize(data.len() + n, v),
                        Block::Pixels(i) => data.extend_from_slice(&pixels[i as usize..][..n]),
                    }
                }
                Mask { f: *f, data }
            }
        }
    }
}

// The queue alone owns no masks or Lua state. Even while another session is
// using the same thread, existing readers keep their own Rc to the pixels.
#[derive(Default)]
struct Hot(VecDeque<(Weak<RefCell<Storage>>, usize)>);

thread_local! { static HOT: RefCell<Hot> = RefCell::default(); }

impl Hot {
    fn push(&mut self, m: &M, bytes: usize, limit: usize) {
        self.0.retain(|(weak, _)| weak.strong_count() != 0);
        self.0.push_back((Rc::downgrade(&m.0), bytes));
        self.trim(limit.max(bytes));
    }

    fn trim(&mut self, limit: usize) {
        let mut total: usize = self.0.iter().map(|(_, n)| n).sum();
        while total > limit {
            let (weak, n) = self.0.pop_front().unwrap();
            total -= n;
            if let Some(mask) = weak.upgrade() {
                mask.borrow_mut().pack();
            }
        }
    }
}

impl M {
    pub(super) fn new(m: Mask) -> Self {
        let len = m.data.len();
        let out = Self(Rc::new(RefCell::new(Storage::Dense(Rc::new(m)))), OnceCell::new());
        out.remember(len);
        out
    }

    fn remember(&self, len: usize) {
        let bytes = len * size_of::<f32>();
        if bytes >= 64 << 10 {
            HOT.with(|hot| hot.borrow_mut().push(self, bytes, HOT_BYTES));
        }
    }

    /// No active Lua calls while the server sleeps. Pack the newest masks too.
    pub(crate) fn rest_idle() {
        HOT.with(|hot| hot.borrow_mut().trim(0));
    }

    /// A whole-mask operation can reuse the expanded pixels next time.
    pub(super) fn read(&self) -> Rc<Mask> {
        let mut slot = self.0.borrow_mut();
        if let Storage::Dense(m) = &*slot { return m.clone(); }
        let m = Rc::new(slot.copy());
        *slot = Storage::Dense(m.clone());
        drop(slot);
        self.remember(m.data.len());
        m
    }

    /// Consuming operations need just their own output buffer.
    pub(crate) fn copy(&self) -> Mask {
        self.0.borrow().copy()
    }

    pub(super) fn sample(&self, x: f32, y: f32) -> f32 {
        match &*self.0.borrow() {
            Storage::Dense(m) => m.sample(x, y),
            Storage::Packed(f, blocks, pixels) => Mask::sample_with(*f, x, y, |i| packed_at(blocks, pixels, i)),
        }
    }

    // Listing globals calls tostring on every mask. Keep the same summation
    // order even for constant blocks and leave packed masks packed.
    pub(super) fn area(&self) -> f64 {
        *self.1.get_or_init(|| {
            let (f, sum) = match &*self.0.borrow() {
                Storage::Dense(m) => (m.f, m.data.iter().map(|&v| v as f64).sum::<f64>()),
                Storage::Packed(f, blocks, pixels) => {
                    let sum = (0..f.w * f.h).map(|i| packed_at(blocks, pixels, i) as f64).sum::<f64>();
                    (*f, sum)
                }
            };
            sum / (f.scale as f64 * f.scale as f64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of_val;

    #[test]
    fn packed_samples_and_odd_tail_match_dense_bits() {
        let mut mask = Mask::empty(Frame::new(133, 17, 0.75));
        mask.data[64..128].fill(0.25);
        mask.data[128..192].fill(-0.0);
        mask.data[193] = -0.0;
        mask.data[260] = f32::from_bits(1);
        mask.data[320..384].fill(f32::from_bits(0x7fc01234));
        *mask.data.last_mut().unwrap() = 0.85;
        let m = M::new(mask.clone());
        m.0.borrow_mut().pack();
        for y in -2..=25 {
            for x in -2..=181 {
                let (x, y) = (x as f32 + 0.17, y as f32 + 0.52);
                assert_eq!(m.sample(x, y).to_bits(), mask.sample(x, y).to_bits());
            }
        }
        let bytes = |v: &[f32]| v.iter().map(|p| p.to_bits()).collect::<Vec<_>>();
        assert_eq!(bytes(&m.copy().data), bytes(&mask.data));
        {
            let slot = m.0.borrow();
            let Storage::Packed(_, blocks, pixels) = &*slot else { panic!("sample or copy expanded the mask") };
            assert!(size_of_val(&**blocks) + size_of_val(&**pixels) < mask.data.len() * size_of::<f32>() / 4);
        }
        let read = m.read();
        assert_eq!(read.f, mask.f);
        assert_eq!(bytes(&read.data), bytes(&mask.data));
        assert!(Rc::ptr_eq(&read, &m.read()));
    }

    #[test]
    fn weak_queue_retains_neither_garbage_nor_redundant_noisy_copies() {
        let f = Frame::new(65, 20, 1.0);
        let mut hot = Hot::default();
        let a = M::new(Mask::full(f));
        let b = M::new(Mask::empty(f));
        let mut noisy = Mask::empty(f);
        for (i, p) in noisy.data.iter_mut().enumerate() { *p = i as f32; }
        let noise = M::new(noisy);
        let original = noise.read();
        hot.push(&noise, 1, 1);
        hot.push(&a, 1, 1);
        assert!(Rc::ptr_eq(&original, &noise.read()));
        let held = a.read();
        hot.push(&b, 1, 1);
        assert!(matches!(*a.0.borrow(), Storage::Packed(..)));
        assert_eq!(held.data, a.read().data);
        let weak = Rc::downgrade(&b.0);
        drop(b);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn idle_releases_even_the_last_dense_mask() {
        let m = M::new(Mask::full(Frame::new(128, 128, 1.0)));
        assert!(matches!(*m.0.borrow(), Storage::Dense(..)));
        M::rest_idle();
        assert!(matches!(*m.0.borrow(), Storage::Packed(..)));
        assert_eq!(m.read().data, vec![1.0; 128 * 128]);
    }

    #[test]
    fn collection_follows_the_active_session() {
        use crate::session::{Session, box_for};
        let mut painting = Session::with_box(16, box_for(None).unwrap()).unwrap();
        let mut scratch = Session::with_box(16, box_for(None).unwrap()).unwrap();
        for session in [&mut painting, &mut scratch] {
            session.run("x=1").unwrap();
            crate::api::GC.with(|g| assert!(g.borrow().0.as_ref() == Some(&session.lua.weak())));
        }
        drop(scratch);
        painting.run("x=2").unwrap();
        crate::api::GC.with(|g| assert!(g.borrow().0.as_ref() == Some(&painting.lua.weak())));
    }

    #[test]
    fn packed_lua_mask_survives_another_session_and_nested_callbacks() {
        let lua = mlua::Lua::new();
        let m = M::new(Mask::full(Frame::new(63, 17, 1.0)));
        lua.globals().set("m", m.clone()).unwrap();
        m.0.borrow_mut().pack();
        let other = mlua::Lua::new();
        other.globals().set("m", m.clone()).unwrap();
        other.load("m = nil").exec().unwrap();
        other.gc_collect().unwrap();
        drop(other);
        lua.load(r#"
            local n = m:map(function(v) return v - 0.25 * m:at(1,2) end)
            assert(n:at(0,0) == 0.75)
            assert((m-n):at(1,1) == 0.25)
            assert(m:times(function(x,y) return n:at(x,y) end):at(2,2) == 0.75)
            assert(m:area() == 63 * 17)
            assert(tostring(m) == 'mask(1071 sq units)')
        "#).exec().unwrap();
        assert!(matches!(*m.0.borrow(), Storage::Packed(..)));
    }
}
