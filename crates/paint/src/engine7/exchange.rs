//! Engine 7's paint exchange between one bristle and the canvas.

use super::Rect;
use super::add::{Film, Paint7};
use super::window::{self, COVER, CURE, HIDE0, Hit, LAT0, PACK, SOLV, VOL, Window};
use crate::bristle::{Bounds, Bristle, Clip, GHOST_TOUCH, Surf, Tool, WET_REACH, capsule_cover, fine_cover, grow, mix_cure};
use crate::smoothstep;
use crate::surface::COAT_UM;
use crate::wet::{LAT, Latent, Prop, mix_into_n};

#[inline(always)]
fn floor(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

#[inline(always)]
fn ramp(e0: f32, inv: f32, x: f32) -> f32 {
    let t = ((x - e0) * inv).max(0.0).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn add_parts_vec(dst: &mut Vec<(usize, f32)>, src: &[(usize, f32)], weight: f32) {
    for &(i, f) in src {
        match dst.iter_mut().find(|p| p.0 == i) {
            Some(p) => p.1 += f * weight,
            None => dst.push((i, f * weight)),
        }
    }
}

#[inline(always)]
unsafe fn packed(sf: &Surf, i: usize, hd: &Prop, cure: f32, picked: Option<&Latent>, lat_len: usize) -> [f32; PACK] {
    unsafe {
        let l = picked.unwrap_or(&*sf.lat.add(i));
        let mut p = [0.0f32; PACK];
        p[VOL] = 1.0;
        p[LAT0..LAT0 + lat_len].copy_from_slice(&l.color[..lat_len]);
        p[HIDE0..HIDE0 + hd.len()].copy_from_slice(hd);
        p[CURE] = cure;
        p
    }
}

#[inline(always)]
fn accumulate(acc: &mut [f32; PACK], p: &[f32; PACK], v: f32, lat_len: usize) {
    acc[VOL] += p[VOL] * v;
    for k in LAT0..LAT0 + lat_len { acc[k] += p[k] * v; }
    for k in HIDE0..PACK { acc[k] += p[k] * v; }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) unsafe fn exchange(
    sf: Surf,
    br: &mut Bristle,
    tool: &Tool,
    a: (f32, f32),
    b: (f32, f32),
    rb: f32,
    reach: f32,
    full: f32,
    dep: Option<f32>,
    excl: f32,
    clip: Option<Clip<'_>>,
    id: u32,
    wts: &mut Vec<f32>,
    bounds: &mut Bounds,
    lim: Rect,
) {
    if ((b.0 - a.0).abs() + 2.0 * rb + 4.0) * ((b.1 - a.1).abs() + 2.0 * rb + 4.0) > window::CAPACITY as f32 {
        unsafe { crate::bristle::exchange(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, wts, bounds, lim) };
        return;
    }
    if window::with(|w| unsafe { contact(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, bounds, lim, w) }).is_none() {
        unsafe { crate::bristle::exchange(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, wts, bounds, lim) };
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) unsafe fn exchange_with(
    sf: Surf,
    br: &mut Bristle,
    tool: &Tool,
    a: (f32, f32),
    b: (f32, f32),
    rb: f32,
    reach: f32,
    full: f32,
    dep: Option<f32>,
    excl: f32,
    clip: Option<Clip<'_>>,
    id: u32,
    wts: &mut Vec<f32>,
    bounds: &mut Bounds,
    lim: Rect,
    win: &mut Window,
) {
    if ((b.0 - a.0).abs() + 2.0 * rb + 4.0) * ((b.1 - a.1).abs() + 2.0 * rb + 4.0) > window::CAPACITY as f32
        || unsafe { contact(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, bounds, lim, win) }.is_none()
    {
        unsafe { crate::bristle::exchange(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, wts, bounds, lim) };
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn contact(
    sf: Surf,
    br: &mut Bristle,
    tool: &Tool,
    a: (f32, f32),
    b: (f32, f32),
    rb: f32,
    reach: f32,
    full: f32,
    dep: Option<f32>,
    excl: f32,
    clip: Option<Clip<'_>>,
    id: u32,
    bounds: &mut Bounds,
    lim: Rect,
    win: &mut Window,
) -> Option<()> {
    unsafe {
        let sf = &sf;
        let lat_len = if sf.volume_latent { LAT } else { crate::mixer::LEGACY_LATENT_SIZE };
        let (w, h) = (sf.fw, sf.fh);
        let (ox, oy, bw_buf) = (sf.ox, sf.oy, sf.w);
        let s = sf.scale;
        let px_area = 1.0 / (s * s);
        let cx0 = (floor(a.0.min(b.0) - rb - 1.0).max(0.0)) as usize;
        let cy0 = (floor(a.1.min(b.1) - rb - 1.0).max(0.0)) as usize;
        let cx1 = ((-floor(-(a.0.max(b.0) + rb + 1.0))).max(0.0) as usize).min(w);
        let cy1 = ((-floor(-(a.1.max(b.1) + rb + 1.0))).max(0.0) as usize).min(h);
        if cx1 <= cx0 || cy1 <= cy0 { return Some(()); }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let seg2 = dx * dx + dy * dy;
        let seg = seg2.sqrt();
        let fine = tool.point > 0.0 && dep.is_none();
        let ps = (br.hide[1] * (1.0 - br.hide[3]).powi(2)).clamp(0.0, 1.0);
        let stiffen = ((ps - 0.4) / 0.6).clamp(0.0, 1.0);
        let hair = if fine || dep.is_some() { rb } else { (tool.hair_radius() * s).min(rb) };
        let push_k = tool.push * (seg / (2.0 * hair)).clamp(0.0, 1.0) * (hair / rb);
        let off = if dep.is_some() {
            rb + 1.0
        } else if sf.clump && stiffen > 0.0 && !fine && br.rx.abs() > 0.7 {
            (2.0 * tool.hair_radius() * s * (1.0 + 4.0 * stiffen * stiffen)).max(2.0 * hair).min(3.0)
        } else {
            2.0 * hair
        };
        let pad = off as usize + 3;
        let (ex0, ey0, ex1, ey1) = (cx0.max(lim.0), cy0.max(lim.1), cx1.min(lim.2), cy1.min(lim.3));
        if ex1 > ex0 && ey1 > ey0 && ((ex1 + pad).min(lim.2) - ex0.saturating_sub(pad).max(lim.0)) * ((ey1 + pad).min(lim.3) - ey0.saturating_sub(pad).max(lim.1)) > window::CAPACITY {
            return None;
        }
        let (x0, y0, x1, y1) = (cx0.max(ox), cy0.max(oy), cx1.min(ox + sf.w), cy1.min(oy + sf.h));
        let windowed = (x0, y0, x1, y1) != (cx0, cy0, cx1, cy1);
        if x1 <= x0 || y1 <= y0 {
            let travel = (seg / s).max(rb / s * 0.5);
            let l = if br.solvent > 0.0 { br.vol + br.solvent } else { br.vol };
            let left = match dep {
                None => l * (1.0 - (1.0 - (-travel / tool.run).exp()) * GHOST_TOUCH),
                Some(v) => (l - v.min(l * 0.5) * GHOST_TOUCH).max(0.0),
            };
            if br.solvent > 0.0 {
                let f = if l > 0.0 { left / l } else { 0.0 };
                br.vol *= f;
                br.solvent *= f;
            } else {
                br.vol = left;
            }
            return Some(());
        }
        debug_assert!(x0 >= lim.0 && y0 >= lim.1 && x1 <= lim.2 && y1 <= lim.3, "bristle contact ({x0},{y0},{x1},{y1}) outside {lim:?}");
        let (x0, y0, x1, y1) = (x0.max(lim.0), y0.max(lim.1), x1.min(lim.2), y1.min(lim.3));
        if x1 <= x0 || y1 <= y0 { return Some(()); }
        let (mx, my) = if seg > 1e-4 { (dx / seg, dy / seg) } else { (0.0, 0.0) };
        let (nx, ny) = (-my, mx);
        let liquid = if br.solvent > 0.0 { br.vol + br.solvent } else { br.vol };
        let phi = if br.solvent > 0.0 { br.solvent / liquid } else { 0.0 };
        let pass_film = sf.film.filter(|_| !sf.laid.is_null());
        let thinned = phi > 0.0 && !sf.laid.is_null();
        let capped = thinned || pass_film.is_some();
        let cap = pass_film.map_or(f32::INFINITY, |f| f.0).min(if thinned { crate::thinner::stroke_limit_um(phi) / COAT_UM } else { f32::INFINITY });
        let wet = smoothstep(0.1, 0.8, liquid / full);
        let wick = if tool.point > 0.0 { tool.point * smoothstep(0.02, 0.25, liquid / full) } else { 0.0 }.max(WET_REACH * wet);
        let th = 1.0 - reach.max(wick) * 1.6;

        let spread = dep.is_none();
        let (lx, ly) = (ox.max(lim.0), oy.max(lim.1));
        let (hx, hy) = (w.min(ox + sf.w).min(lim.2), h.min(oy + sf.h).min(lim.3));
        let interior = (x0.saturating_sub(pad).max(lx), y0.saturating_sub(pad).max(ly), (x1 + pad).min(hx), (y1 + pad).min(hy));
        win.begin((x0, y0, x1, y1), interior);
        let (lx, ly, hx, hy) = (interior.0 as isize, interior.1 as isize, interior.2 as isize, interior.3 as isize);
        let mut throw = [[(0isize, 0isize, 0.0f32); 4]; 2];
        for (t, sgn) in throw.iter_mut().zip([1.0f32, -1.0]) {
            let (ddx, ddy) = ((nx * sgn * 0.75 + mx * 0.45) * off, (ny * sgn * 0.75 + my * 0.45) * off);
            if spread {
                let (fgx, fgy) = (floor(ddx), floor(ddy));
                let (fx, fy) = (ddx - fgx, ddy - fgy);
                let (bx, by) = (fgx as isize, fgy as isize);
                *t = [(bx, by, (1.0 - fx) * (1.0 - fy)), (bx + 1, by, fx * (1.0 - fy)), (bx, by + 1, (1.0 - fx) * fy), (bx + 1, by + 1, fx * fy)];
            } else {
                t[0] = (floor(0.5 + ddx) as isize, floor(0.5 + ddy) as isize, 1.0);
            }
        }
        let n_to = if spread { 4 } else { 1 };

        // pass 1: contact weights into window
        let r_out = rb + 0.5;
        let r_out2 = r_out * r_out;
        let (cov_e0, cov_inv) = if dep.is_some() { (0.0, 1.0 / rb) } else { (rb * 0.5, 1.0 / (r_out - rb * 0.5)) };
        let give = 0.15 + 0.45 * (1.0 - tool.stiffness).clamp(0.0, 1.0);
        let (s_e0, s_inv) = (th - give, 1.0 / (0.2 + give));
        let inv_seg2 = if seg2 > 1e-8 { 1.0 / seg2 } else { 0.0 };
        let dry = !sf.dry.is_null();
        let (mut sum_cov, mut sum_w, mut sum_tack, mut sum_fence, mut sum_r) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = (y - oy) * bw_buf;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = if fine {
                    fine_cover(a, b, rb, px, py)
                } else {
                    let t = (((px - a.0) * dx + (py - a.1) * dy) * inv_seg2).max(0.0).min(1.0);
                    let (qx, qy) = (a.0 + dx * t - px, a.1 + dy * t - py);
                    let d2 = qx * qx + qy * qy;
                    if d2 > r_out2 { continue; }
                    1.0 - ramp(cov_e0, cov_inv, d2.sqrt())
                };
                if cov <= 0.0 { continue; }
                sum_cov += cov;
                let i = row + x - ox;
                let v = *sf.vol.add(i);
                let surf = (*sf.base.add(i) + 0.35 * v).min(1.5);
                let wt = match clip {
                    None => cov * ramp(s_e0, s_inv, surf),
                    Some(Clip::Mask(m)) => cov * ramp(s_e0, s_inv, surf) * m.data[y * w + x],
                    Some(c @ Clip::Fence { .. }) => {
                        let (k, lift) = c.at(y * w + x);
                        let wt = cov * ramp(s_e0 + lift, s_inv, surf) * k;
                        sum_fence += wt * k * k;
                        wt
                    }
                };
                sum_w += wt;
                let mut fl = 1.0;
                if dry {
                    let p = *sf.dry.add(i);
                    let (f, tack) = crate::drying::feel(v, p.cure, p.sub);
                    fl = f;
                    sum_tack += wt * tack;
                }
                if wt > 0.0 {
                    win.hits.push(Hit { i, x: x as u32, y: y as u32, fl });
                    win.weights.push(wt);
                    sum_r += wt * sf.takes(i);
                }
            }
        }
        if sum_w <= 1e-6 { return Some(()); }
        let tack = sum_tack / sum_w;

        let travel = (seg / s).max(rb / s * 0.5);
        let touch = (sum_w / sum_cov.max(1e-6)).min(1.0);
        let dep_total = match dep {
            None => liquid * (1.0 - (-travel / tool.run).exp()) * touch,
            Some(v) => v.min(liquid * 0.5) * touch,
        };
        let dep_total = if matches!(clip, Some(Clip::Fence { .. })) { dep_total * (sum_fence / sum_w).min(1.0) } else { dep_total };
        let dep_total = if tack > 0.0 {
            let g = crate::drying::grab(tack) * crate::drying::stick(b.0, b.1, rb, br.seed, tack);
            let d = match dep {
                None => liquid * (1.0 - (-travel * g / tool.run).exp()) * touch,
                Some(_) => dep_total * g,
            };
            d.min(liquid * 0.9)
        } else {
            dep_total
        };
        let dep_total = if sf.clump && dep.is_none() && !fine && stiffen > 0.0 {
            let clump_u = tool.hair_radius() * (1.0 + 4.0 * stiffen * stiffen);
            let bands = (tool.width / (2.0 * clump_u)).clamp(2.0, 48.0);
            let u = (br.rx.clamp(-1.0, 1.0) + 1.0) * 0.5 * bands;
            let b0 = floor(u);
            let f = u - b0;
            let h0 = crate::rng::hash2(b0 as i64, id as i64, 0x51C0);
            let h1 = crate::rng::hash2(b0 as i64 + 1, id as i64, 0x51C0);
            let band = h0 + (h1 - h0) * smoothstep(0.0, 1.0, f);
            (dep_total * (1.0 + 0.6 * stiffen * (2.0 * band - 1.0))).min(liquid * 0.95)
        } else {
            dep_total
        };
        let kept = if sf.receptive.is_null() { 1.0 } else { (sum_r / sum_w).min(1.0) };
        let share = if windowed { sum_cov / capsule_cover(a, b, rb, fine, (cx0, cy0, cx1, cy1)).max(1e-6) } else { 1.0 };
        let dep_per_w = dep_total * share.min(1.0) / sum_w / px_area;
        let spent = (1.0 - liquid / full).clamp(0.0, 1.0);
        let pickup = tool.pickup * (0.35 + 0.65 * spent * spent.sqrt());

        let film = Film::of(sf);
        let laying = Paint7::new(sf.lean, sf.drain, &br.lat, br.hide, br.cure);
        let mut got = [0.0f32; PACK];
        let mut got_parts: Vec<(usize, f32)> = Vec::new();
        let mut got_s = 0.0f32;
        let mut laid_liq = 0.0f32;
        let hits = std::mem::take(&mut win.hits);
        let weights = std::mem::take(&mut win.weights);

        for (&Hit { i, x, y, fl }, &wt) in hits.iter().zip(&weights) {
            let takes = sf.takes(i);
            let v = *sf.vol.add(i);
            if *sf.touched.add(i) != id {
                *sf.touched.add(i) = id;
                *sf.floor.add(i) = v * (1.0 - tool.pickup * fl);
            }
            if v > 1e-6 {
                let own = if *sf.stroke.add(i) == id { 0.15 } else { 1.0 };
                let tk = (v * pickup * wt * own * fl).min((v - *sf.floor.add(i)).max(0.0));
                if tk > 0.0 {
                    let cure = if dry { (*sf.dry.add(i)).cure } else { 0.0 };
                    if !sf.solv.is_null() {
                        let sv = &mut *sf.solv.add(i);
                        if *sv > 0.0 {
                            let ts = (*sv * tk / v).min(*sv);
                            *sv -= ts;
                            sf.film_give(i, ts / COAT_UM);
                            got_s += ts / COAT_UM * px_area;
                        }
                    }
                    let (hp, picked) = sf.take_with_lat(i, tk);
                    accumulate(&mut got, &packed(sf, i, &hp, cure, picked.as_ref(), lat_len), tk * px_area, lat_len);
                    let src_parts = &picked.as_ref().unwrap_or(&*sf.lat.add(i)).parts;
                    if !src_parts.is_empty() { add_parts_vec(&mut got_parts, src_parts, tk * px_area); }
                }
            }
            if dep_per_w > 0.0 && !capped && phi <= 0.0 {
                let cv = &mut *sf.cover.add(i);
                *cv = if fine { ((if *sf.vol.add(i) < 1e-6 { 0.0 } else { *cv }) + wt * excl).min(1.0) } else { 1.0 };
                film.lay(i, dep_per_w * wt * takes, &laying, sf.skim);
                *sf.stroke.add(i) = id;
            } else if dep_per_w > 0.0 {
                let mut d = dep_per_w * wt * takes;
                if let Some((_, from)) = pass_film {
                    d *= crate::bristle::film_lay(sf, i, from, cap * clip.map_or(1.0, |c| c.at(y as usize * w + x as usize).0), id, d);
                } else if capped {
                    let used = if *sf.laid_id.add(i) == id { *sf.laid.add(i) } else { 0.0 };
                    d = d.min((cap - used).max(0.0));
                    *sf.laid_id.add(i) = id;
                    *sf.laid.add(i) = used + d;
                }
                if d > 0.0 {
                    let cv = &mut *sf.cover.add(i);
                    *cv = if fine { ((if *sf.vol.add(i) < 1e-6 { 0.0 } else { *cv }) + wt * excl).min(1.0) } else { 1.0 };
                    film.lay(i, d * (1.0 - phi), &laying, sf.skim);
                    if !sf.solv.is_null() { *sf.solv.add(i) += d * phi * COAT_UM; }
                    *sf.stroke.add(i) = id;
                    laid_liq += d * px_area;
                }
            }
            if push_k <= 0.0 { continue; }
            let v = *sf.vol.add(i);
            let m = v * push_k * wt * fl;
            if m <= 1e-6 { continue; }
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let to = &throw[((px - a.0) * nx + (py - a.1) * ny < 0.0) as usize][..n_to];
            let sol_um = if sf.solv.is_null() { 0.0 } else { *sf.solv.add(i) };
            let cure = if dry { (*sf.dry.add(i)).cure } else { 0.0 };
            let (src_solv, src_cover) = (if sol_um > 0.0 && v > 0.0 { sol_um / v } else { 0.0 }, if fine { *sf.cover.add(i) / v.max(1e-9) } else { 0.0 });
            let mut moves = [(0usize, 0usize, 0usize, 0.0f32); 4];
            let mut n_moves = 0;
            let mut out_m = 0.0f32;
            for &(ddx, ddy, sh) in to {
                let (tx, ty) = (x as isize + ddx, y as isize + ddy);
                if sh <= 0.0 || (ddx == 0 && ddy == 0) || tx < lx || ty < ly || tx >= hx || ty >= hy { continue; }
                let (tx, ty) = (tx as usize, ty as usize);
                let j = (ty - oy) * bw_buf + tx - ox;
                let c = win.cell(tx, ty, j, || clip.map_or(1.0, |c| c.at(ty * w + tx).0) * sf.takes(j));
                let mut mm = m * sh * c.k;
                if let Some((_, from)) = pass_film.filter(|_| mm > 0.0) {
                    mm *= crate::bristle::film_lay(sf, j, from, cap * c.k, id, mm * (1.0 + src_solv / COAT_UM));
                } else if capped && mm > 0.0 {
                    let ms = src_solv / COAT_UM * mm;
                    let used = if *sf.laid_id.add(j) == id { *sf.laid.add(j) } else { 0.0 };
                    let room = (cap - used).max(0.0);
                    let f = if mm + ms > room { room / (mm + ms) } else { 1.0 };
                    *sf.laid_id.add(j) = id;
                    *sf.laid.add(j) = used + (mm + ms) * f;
                    mm *= f;
                }
                if mm <= 0.0 { continue; }
                moves[n_moves] = (tx, ty, j, mm);
                n_moves += 1;
                out_m += mm;
            }
            if out_m > 0.0 {
                if sol_um > 0.0 {
                    let left = (sol_um - src_solv * out_m).max(0.0);
                    *sf.solv.add(i) = left;
                    sf.film_give(i, (sol_um - left) / COAT_UM);
                }
                let (hp, picked) = sf.take_with_lat(i, out_m);
                let mut src = packed(sf, i, &hp, cure, picked.as_ref(), lat_len);
                src[COVER] = src_cover;
                src[SOLV] = src_solv;
                let src_parts = &picked.as_ref().unwrap_or(&*sf.lat.add(i)).parts;
                for &(tx, ty, j, mm) in &moves[..n_moves] {
                    let cell = win.cell(tx, ty, j, || unreachable!("plough cell started before landing"));
                    accumulate(&mut cell.a, &src, mm, lat_len);
                    if !src_parts.is_empty() { add_parts_vec(&mut cell.parts, src_parts, mm); }
                }
            }
        }
        win.hits = hits;
        win.weights = weights;

        let mut lat = Latent::default();
        for c in win.hit_cells() {
            let m = c.a[VOL];
            if m <= 0.0 { continue; }
            let j = c.j;
            let inv = 1.0 / m;
            if !inv.is_finite() { continue; }
            if !c.parts.is_empty() || !lat.parts.is_empty() {
                lat.parts.clone_from(&c.parts);
                lat.scale_parts(inv);
            }
            for k in 0..lat_len { lat[k] = c.a[LAT0 + k] * inv; }
            let mut hide: Prop = [0.0; 10];
            for k in 0..hide.len() { hide[k] = c.a[HIDE0 + k] * inv; }
            if c.a[SOLV] > 0.0 { *sf.solv.add(j) += c.a[SOLV]; }
            let cj = &mut *sf.cover.add(j);
            *cj = if fine { ((if *sf.vol.add(j) < 1e-6 { 0.0 } else { *cj }) + c.a[COVER]).min(1.0) } else { 1.0 };
            film.add(j, m, &Paint7::new(sf.lean, sf.drain, &lat, hide, c.a[CURE] * inv));
        }
        if phi > 0.0 || pass_film.is_some() {
            let gone = (laid_liq + dep_total * (1.0 - share.min(1.0))).min(liquid);
            br.vol = (br.vol - gone * (1.0 - phi)).max(0.0);
            br.solvent = (br.solvent - gone * phi).max(0.0);
        } else {
            br.vol = (br.vol - dep_total * kept * (1.0 - phi)).max(0.0);
        }
        br.solvent += got_s;
        let got_v = got[VOL];
        if got_v > 0.0 {
            let mut got_l = Latent::default();
            if !got_parts.is_empty() {
                got_l.parts = got_parts;
                got_l.scale_parts(1.0 / got_v);
            }
            for k in 0..lat_len { got_l[k] = got[LAT0 + k] / got_v; }
            let mut got_h: Prop = [0.0; 10];
            for k in 0..got_h.len() { got_h[k] = got[HIDE0 + k] / got_v; }
            br.cure = mix_cure(br.cure, br.vol, got[CURE] / got_v, got_v);
            mix_into_n(&mut br.vol, &mut br.lat, &mut br.hide, got_v, &got_l, got_h, lat_len);
        }
        let pad = (off + 2.0) as usize;
        grow(bounds, x0.saturating_sub(pad).max(ox), y0.saturating_sub(pad).max(oy), (x1 + pad).min(ox + sf.w), (y1 + pad).min(oy + sf.h));
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use crate::bristle::{Gesture, Held, Tool};
    use crate::canvas::Canvas;
    use crate::color::hex;
    use crate::mask::Mask;
    use crate::surface::COAT_UM;
    use crate::wet::{LAT, Paint};

    /// 400 px across 150 mm: r40's pitch (900 mm at 2400 px).
    fn canvas(engine: u32) -> Canvas {
        Canvas::new(400, 1.25, hex("#e8e0d0")).with_size_mm(150.0).with_engine(engine)
    }

    /// A wet film of `coats` of `paint` over the units rectangle `r`.
    fn film(c: &mut Canvas, r: (f32, f32, f32, f32), paint: Paint, coats: f32) {
        let (w, s) = (c.f.w, c.f.scale);
        let (lat, prop) = (paint.latent(), paint.prop());
        for y in (r.1 * s) as usize..((r.3 * s) as usize).min(c.f.h) {
            for x in (r.0 * s) as usize..((r.2 * s) as usize).min(w) {
                let i = y * w + x;
                c.wet.vol[i] = coats;
                c.wet.lat[i] = lat.clone();
                c.wet.hide[i] = prop;
            }
        }
        c.wet.dirty = Some((0, 0, c.f.w, c.f.h));
    }

    /// Paint, each pigment and solvent on the canvas and in the brush,
    /// in the brush's units (units² × coats).
    fn totals(c: &Canvas, held: &Held) -> (f64, [f64; LAT], f64) {
        let pa = 1.0 / (c.f.scale as f64 * c.f.scale as f64);
        let (mut v, mut p, mut s) = (0.0f64, [0.0f64; LAT], 0.0f64);
        for i in 0..c.wet.vol.len() {
            let vi = c.wet.vol[i] as f64 * pa;
            v += vi;
            for k in 0..LAT {
                p[k] += c.wet.lat[i][k] as f64 * vi;
            }
            s += c.wet.solv.get(i).copied().unwrap_or(0.0) as f64 / COAT_UM as f64 * pa;
        }
        for b in &held.bristles {
            v += b.vol as f64;
            for k in 0..LAT {
                p[k] += b.lat[k] as f64 * b.vol as f64;
            }
            s += b.solvent as f64;
        }
        (v, p, s)
    }

    fn assert_conserved(before: (f64, [f64; LAT], f64), after: (f64, [f64; LAT], f64), what: &str) {
        let rel = |a: f64, b: f64| (a - b).abs() / a.abs().max(b.abs()).max(1e-9);
        assert!(rel(before.0, after.0) < 2e-4, "{what}: paint {} -> {}", before.0, after.0);
        for k in 0..LAT {
            assert!((before.1[k] - after.1[k]).abs() < 2e-4 * before.0.max(1e-9), "{what}: pigment {k} {} -> {}", before.1[k], after.1[k]);
        }
        assert!(rel(before.2, after.2) < 2e-4 || (before.2 - after.2).abs() < 1e-9, "{what}: solvent {} -> {}", before.2, after.2);
    }

    fn assert_non_negative(c: &Canvas, held: &Held, what: &str) {
        assert!(c.wet.vol.iter().all(|&v| v >= -1e-7 && v.is_finite()), "{what}: canvas paint below zero");
        assert!(c.wet.solv.iter().all(|&v| v >= -1e-5 && v.is_finite()), "{what}: canvas solvent below zero");
        assert!(held.bristles.iter().all(|b| b.vol >= 0.0 && b.solvent >= 0.0 && b.vol.is_finite()), "{what}: brush below zero");
    }

    /// One fixture: a canvas set up by `setup`, a brush, and its strokes,
    /// painted with `engine`. Checks conservation and non-negativity of
    /// every stroke in engine 7.
    fn paint(engine: u32, setup: &dyn Fn(&mut Canvas), mut held: Held, strokes: &[Gesture], clip: Option<&dyn Fn(&Canvas) -> Mask>) -> (Canvas, Held) {
        let mut c = canvas(engine);
        setup(&mut c);
        held = held.with_engine(engine);
        let mask = clip.map(|f| f(&c));
        for g in strokes {
            let before = totals(&c, &held);
            c.drag(&mut held, g, mask.as_ref());
            if engine == 7 {
                // (an absorbent ground takes oil out of the paint, in engine 5
                // as in 7: nothing to conserve there)
                if !c.absorb_any {
                    assert_conserved(before, totals(&c, &held), "engine 7 stroke");
                }
                assert_non_negative(&c, &held, "engine 7 stroke");
            }
        }
        (c, held)
    }

    /// How far apart two paintings' wet films are: the paint moved between
    /// them over the paint there (L1).
    fn film_gap(a: &Canvas, b: &Canvas) -> f32 {
        let d: f64 = a.wet.vol.iter().zip(&b.wet.vol).map(|(x, y)| (x - y).abs() as f64).sum();
        let t: f64 = a.wet.vol.iter().map(|x| x.abs() as f64).sum();
        (d / t.max(1e-12)) as f32
    }

    fn brush_vol(h: &Held) -> f32 {
        h.bristles.iter().map(|b| b.vol).sum()
    }

    const RED: &str = "#b8321e";

    const BLUE: &str = "#203c8c";

    /// Engine 5 and 7 on the same fixture: both paintings, and how far
    /// apart their films and brushes are.
    fn both(setup: &dyn Fn(&mut Canvas), held: impl Fn() -> Held, strokes: &[Gesture], clip: Option<&dyn Fn(&Canvas) -> Mask>) -> ((Canvas, Held), (Canvas, Held)) {
        let five = paint(5, setup, held(), strokes, clip);
        let seven = paint(7, setup, held(), strokes, clip);
        (five, seven)
    }

    /// With the drain switch, on an absorbent ground (paint laid fluid, the
    /// ground draining the film as its pigment packs, paint lifted and
    /// ploughed from the top down): engine 7 lays, lifts, ploughs and drains
    /// as engine 5 does, and the switch is on in both (the ground fills, a
    /// packed layer grows).
    #[test]
    fn the_drain_switch_drains_as_in_engine_5() {
        let setup = |c: &mut Canvas| {
            *c = canvas(c.engine()).with_drain(true);
            c.ground_finish(0.7);
            film(c, (0.0, 0.0, 500.0, 800.0), Paint { oil: 1.3, ..Paint::body(hex(RED)) }, 0.8);
        };
        let strokes: Vec<Gesture> = (0..4).map(|k| Gesture::new(vec![(150.0, 200.0 + 90.0 * k as f32), (450.0, 230.0 + 90.0 * k as f32), (850.0, 190.0 + 90.0 * k as f32)])).collect();
        let held = || {
            let mut h = Held::new(Tool::filbert(60.0), 12);
            h.load(Paint::body(hex(BLUE)), 1.0);
            h
        };
        let ((c5, h5), (c7, h7)) = both(&setup, held, &strokes, None);
        // the film's oil and packed paint (coats·px), and what the ground took
        let sums = |c: &Canvas| {
            let (mut oil, mut packed) = (0.0f64, 0.0f64);
            for (v, hd) in c.wet.vol.iter().zip(&c.wet.hide) {
                oil += (*v * hd[4]) as f64;
                packed += (*v * hd[7]) as f64;
            }
            (oil, packed, c.absorb.iter().map(|&a| a as f64).sum::<f64>())
        };
        let (s5, s7) = (sums(&c5), sums(&c7));
        let mut fresh = canvas(7).with_drain(true);
        fresh.ground_finish(0.7);
        let full: f64 = fresh.absorb.iter().map(|&a| a as f64).sum();
        eprintln!("drain: oil, packed, ground left: engine 5 {s5:?}, engine 7 {s7:?} of {full}; film gap {}, brush {} vs {}", film_gap(&c5, &c7), brush_vol(&h5), brush_vol(&h7));
        assert!(c7.drain() && s7.1 > 0.0 && s7.2 < 0.99 * full, "engine 7 drained nothing");
        let rel = |a: f64, b: f64| (a - b).abs() / a.abs().max(1e-9);
        assert!(rel(s5.0, s7.0) < 0.02 && rel(s5.1, s7.1) < 0.05 && rel(full - s5.2, full - s7.2) < 0.05, "{s5:?} vs {s7:?}");
        assert!(film_gap(&c5, &c7) < 0.05);
        assert!((brush_vol(&h5) - brush_vol(&h7)).abs() < 0.05 * brush_vol(&h5));
        let pk = |h: &Held| h.bristles.iter().map(|b| b.hide[7]).fold(0.0f32, f32::max);
        assert_eq!((pk(&h5), pk(&h7)), (0.0, 0.0), "paint taken up is broken up and fluid");
    }
}
