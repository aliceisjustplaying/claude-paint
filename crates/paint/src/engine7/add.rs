//! Shared paint deposition. Prepare the source once for all pixels of a
//! contact. Keep the layered and absorbent cases in the same path for all engines.
use crate::bristle::{Surf, fluid_of, ground_draw, ground_drain, restore_buried, skim_top};
use crate::wet::{Latent, Prop};

pub(crate) struct Film<'a>(&'a Surf);

/// Paint ready to lay: the source's color and properties with the solvent
/// that evaporates as it is laid (engine 4's lean film) already taken out,
/// and with the drain switch broken up and fluid (`bristle::fluid_of`), as
/// `Surf::add` lays it.
#[derive(Clone)]
pub(crate) struct Paint7<'a> {
    parts: &'a Latent,
    hide: Prop,
    /// Share of the laid volume left once the solvent is gone.
    keep: f32,
    cure: f32,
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
        Paint7 {
            parts: lat,
            hide,
            keep,
            cure,
        }
    }
}

impl<'a> Film<'a> {
    pub(crate) fn of(sf: &'a Surf) -> Self { Self(sf) }

    /// `add`, for paint a brush lays from its load (`Surf::lay`): with
    /// `skim` > 0 it mixes with only the top `skim` coats of the wet paint
    /// at `i`, the rest lying buried under it.
    ///
    /// # Safety
    /// As `add`.
    #[inline(always)]
    pub(crate) unsafe fn lay(&self, i: usize, v: f32, p: &Paint7, skim: f32) {
        if self.0.drain && v <= 0.0 {
            return;
        }
        unsafe {
            // The entire film is within reach. No paint to bury and restore.
            if skim <= 0.0 || (v > 0.0 && *self.0.vol.add(i) <= skim) {
                return self.add(i, v, p);
            }
            if self.0.layers && *self.0.vol.add(i) > skim {
                return self.0.lay_layers(i, v * p.keep, p.parts, p.hide, p.cure, skim);
            }
            let buried = (*self.0.vol.add(i) - skim).max(0.0);
            let below = (self.0.drain && buried > 0.0).then(|| skim_top(&mut *self.0.hide.add(i), *self.0.vol.add(i), buried));
            *self.0.vol.add(i) -= buried;
            self.add(i, v, p);
            *self.0.vol.add(i) += buried;
            if let Some(below) = below {
                restore_buried(&mut *self.0.hide.add(i), &below, buried / *self.0.vol.add(i));
            }
        }
    }

    /// Lay `v` coats of `p` at pixel `i`, as engine 5's `Surf::add` does.
    ///
    /// # Safety
    /// `i` indexes every non-null buffer, and no other thread touches pixel
    /// `i` meanwhile.
    #[inline(always)]
    pub(crate) unsafe fn add(&self, i: usize, v: f32, p: &Paint7) {
        if v <= 0.0 {
            return;
        }
        let v = v * p.keep;
        unsafe {
            let vol = &mut *self.0.vol.add(i);
            let t = *vol + v;
            let a = v / t;
            let l = &mut *self.0.lat.add(i);
            let hd = &mut *self.0.hide.add(i);
            crate::wet::blend(l, hd, p.parts, p.hide, a);
            if self.0.cure_now && !self.0.dry.is_null() {
                // (a film too thin for `wait` to count is bare: no cure)
                let d = &mut *self.0.dry.add(i);
                d.cure = if t < 1e-5 { 0.0 } else { d.cure + (p.cure - d.cure) * a };
            }
            *vol = t;
            if self.0.absorb.is_null() {
                return;
            }
            // (the ground's draw, or with the drain switch its drain, as
            // `Surf::add` has them)
            let cap = &mut *self.0.absorb.add(i);
            let scatter = hd[0];
            *vol = if self.0.drain { ground_drain(cap, t, hd) } else { ground_draw(cap, v, t, hd) };
            // Saturated ground or paint already at its oil floor leaves
            // scattering unchanged. Avoid walking every pigment to scale by 1.
            if self.0.volume_latent && scatter > 0.0 && (hd[0] != scatter || !scatter.is_finite()) {
                l.concentrate(hd[0] / scatter);
            }
        }
    }
}
