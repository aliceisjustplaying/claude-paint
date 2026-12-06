//! Engine 7's hoisted paint laying over `Surf::add_prepared` / `Surf::lay_prepared`.

use crate::bristle::{Surf, fluid_of};
use crate::wet::{Latent, Prop};

#[derive(Clone, Copy)]
pub(crate) struct Film {
    surf: Surf,
}

#[derive(Clone)]
pub(crate) struct Paint7<'a> {
    pub(crate) parts: &'a Latent,
    pub(crate) hide: Prop,
    pub(crate) keep: f32,
    pub(crate) cure: f32,
}

impl<'a> Paint7<'a> {
    #[inline(always)]
    pub(crate) fn new(lean: bool, drain: bool, lat: &'a Latent, hide: Prop, cure: f32) -> Paint7<'a> {
        let (keep, hide) = if lean && hide[3] > 0.0 {
            let mut h = hide;
            h[3] = 0.0;
            (1.0 - hide[3].clamp(0.0, 0.95), h)
        } else {
            (1.0, hide)
        };
        let hide = if drain { fluid_of(hide) } else { hide };
        Paint7 { parts: lat, hide, keep, cure }
    }
}

impl Film {
    #[inline(always)]
    pub(crate) fn of(sf: &Surf) -> Film { Film { surf: *sf } }

    #[inline(always)]
    pub(crate) unsafe fn lay(&self, i: usize, v: f32, p: &Paint7, skim: f32) {
        unsafe { self.surf.lay_prepared(i, v, p.keep, p.parts, p.hide, p.cure, skim) }
    }

    #[inline(always)]
    pub(crate) unsafe fn add(&self, i: usize, v: f32, p: &Paint7) {
        unsafe { self.surf.add_prepared(i, v * p.keep, p.parts, p.hide, p.cure) }
    }
}
