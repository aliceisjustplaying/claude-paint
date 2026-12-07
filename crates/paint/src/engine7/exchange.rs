//! Engine 7's paint exchange between one bristle and the canvas.

use super::Rect;
use super::add::{Film, Paint7};
use super::window::{self, COVER, CURE, HIDE0, Hit, LAT0, PACK, SOLV, VOL, Window};
use crate::bristle::{Bounds, Bristle, Clip, HitScratch, Surf, Tool, WET_REACH, capsule_cover, fine_cover, ghost_step, grow, mix_cure};
use crate::smoothstep;
use crate::surface::COAT_UM;
use crate::wet::{LAT, Latent, Prop, mix_into_n};

#[inline(always)] fn floor(x: f32) -> f32 { let t = x as i32 as f32; if t > x { t - 1.0 } else { t } }
#[inline(always)] fn ramp(e0: f32, inv: f32, x: f32) -> f32 { let t = ((x - e0) * inv).max(0.0).min(1.0); t * t * (3.0 - 2.0 * t) }

#[inline(always)]
fn add_parts_vec(dst: &mut Vec<(usize, f32)>, src: &[(usize, f32)], weight: f32) {
    for &(i, f) in src {
        if let Some(p) = dst.iter_mut().find(|p| p.0 == i) { p.1 += f * weight; } else { dst.push((i, f * weight)); }
    }
}

#[inline(always)]
fn accumulate_into(acc: &mut [f32; PACK], acc_mask: &mut u64, lat: &Latent, hd: &Prop, cure: f32, cover: f32, solv: f32, v: f32, lat_len: usize) {
    acc[VOL] += v;
    let mut m = lat.mask & ((1u64 << lat_len) - 1);
    let new_bits = m & !*acc_mask;
    *acc_mask |= m;
    while m != 0 {
        let k = m.trailing_zeros() as usize;
        let bit = 1u64 << k;
        m &= m - 1;
        if new_bits & bit != 0 {
            acc[LAT0 + k] = lat.color[k] * v;
        } else {
            acc[LAT0 + k] += lat.color[k] * v;
        }
    }
    for k in 0..10 { acc[HIDE0 + k] += hd[k] * v; }
    acc[CURE] += cure * v;
    acc[COVER] += cover * v;
    acc[SOLV] += solv * v;
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) unsafe fn exchange_with(sf: Surf, br: &mut Bristle, tool: &Tool, a: (f32, f32), b: (f32, f32), rb: f32, reach: f32, full: f32, dep: Option<f32>, excl: f32, clip: Option<Clip<'_>>, id: u32, wts: &mut HitScratch, bounds: &mut Bounds, lim: Rect, win: &mut Window) {
    if ((b.0 - a.0).abs() + 2.0 * rb + 4.0) * ((b.1 - a.1).abs() + 2.0 * rb + 4.0) > window::CAPACITY as f32
        || unsafe { contact(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, bounds, lim, win) }.is_none()
    {
        unsafe { crate::bristle::exchange(sf, br, tool, a, b, rb, reach, full, dep, excl, clip, id, wts, bounds, lim) };
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn contact(sf: Surf, br: &mut Bristle, tool: &Tool, a: (f32, f32), b: (f32, f32), rb: f32, reach: f32, full: f32, dep: Option<f32>, excl: f32, clip: Option<Clip<'_>>, id: u32, bounds: &mut Bounds, lim: Rect, win: &mut Window) -> Option<()> {
    unsafe {
        let sf = &sf;
        let (lat_len, (w, h), (ox, oy, bw_buf), s) = (if sf.volume_latent { LAT } else { crate::mixer::LEGACY_LATENT_SIZE }, (sf.fw, sf.fh), (sf.ox, sf.oy, sf.w), sf.scale);
        let px_area = 1.0 / (s * s);
        let (cx0, cy0) = ((floor(a.0.min(b.0) - rb - 1.0).max(0.0)) as usize, (floor(a.1.min(b.1) - rb - 1.0).max(0.0)) as usize);
        let (cx1, cy1) = (((-floor(-(a.0.max(b.0) + rb + 1.0))).max(0.0) as usize).min(w), ((-floor(-(a.1.max(b.1) + rb + 1.0))).max(0.0) as usize).min(h));
        if cx1 <= cx0 || cy1 <= cy0 { return Some(()); }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let seg2 = dx * dx + dy * dy;
        let (seg, fine) = (seg2.sqrt(), tool.point > 0.0 && dep.is_none());
        let stiffen = (((br.hide[1] * (1.0 - br.hide[3]).powi(2)).clamp(0.0, 1.0) - 0.4) / 0.6).clamp(0.0, 1.0);
        let hair = if fine || dep.is_some() { rb } else { (tool.hair_radius() * s).min(rb) };
        let push_k = tool.push * (seg / (2.0 * hair)).clamp(0.0, 1.0) * (hair / rb);
        let off = if dep.is_some() { rb + 1.0 }
            else if sf.clump && stiffen > 0.0 && !fine && br.rx.abs() > 0.7 { (2.0 * tool.hair_radius() * s * (1.0 + 4.0 * stiffen * stiffen)).max(2.0 * hair).min(3.0) }
            else { 2.0 * hair };
        let pad = off as usize + 3;
        let (ex0, ey0, ex1, ey1) = (cx0.max(lim.0), cy0.max(lim.1), cx1.min(lim.2), cy1.min(lim.3));
        if ex1 > ex0 && ey1 > ey0 && ((ex1 + pad).min(lim.2) - ex0.saturating_sub(pad).max(lim.0)) * ((ey1 + pad).min(lim.3) - ey0.saturating_sub(pad).max(lim.1)) > window::CAPACITY { return None; }
        let (x0, y0, x1, y1) = (cx0.max(ox), cy0.max(oy), cx1.min(ox + sf.w), cy1.min(oy + sf.h));
        let windowed = (x0, y0, x1, y1) != (cx0, cy0, cx1, cy1);
        if x1 <= x0 || y1 <= y0 { ghost_step(br, tool, seg, s, rb, dep); return Some(()); }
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
        let wick = (if tool.point > 0.0 { tool.point * smoothstep(0.02, 0.25, liquid / full) } else { 0.0 }).max(WET_REACH * smoothstep(0.1, 0.8, liquid / full));
        let (th, spread) = (1.0 - reach.max(wick) * 1.6, dep.is_none());
        let interior = (x0.saturating_sub(pad).max(ox.max(lim.0)), y0.saturating_sub(pad).max(oy.max(lim.1)), (x1 + pad).min(w.min(ox + sf.w).min(lim.2)), (y1 + pad).min(h.min(oy + sf.h).min(lim.3)));
        win.begin((x0, y0, x1, y1), interior);
        let (lx, ly, hx, hy) = (interior.0 as isize, interior.1 as isize, interior.2 as isize, interior.3 as isize);
        let mut throw = [[(0isize, 0isize, 0.0f32); 4]; 2];
        for (t, sgn) in throw.iter_mut().zip([1.0f32, -1.0]) {
            let (ddx, ddy) = ((nx * sgn * 0.75 + mx * 0.45) * off, (ny * sgn * 0.75 + my * 0.45) * off);
            if spread {
                let (fgx, fgy) = (floor(ddx), floor(ddy));
                let ((fx, fy), (bx, by)) = ((ddx - fgx, ddy - fgy), (fgx as isize, fgy as isize));
                *t = [(bx, by, (1.0 - fx) * (1.0 - fy)), (bx + 1, by, fx * (1.0 - fy)), (bx, by + 1, (1.0 - fx) * fy), (bx + 1, by + 1, fx * fy)];
            } else { t[0] = (floor(0.5 + ddx) as isize, floor(0.5 + ddy) as isize, 1.0); }
        }
        let (n_to, r_out, give) = (if spread { 4 } else { 1 }, rb + 0.5, 0.15 + 0.45 * (1.0 - tool.stiffness).clamp(0.0, 1.0));
        let (r_out2, r_in2, (cov_e0, cov_inv), (s_e0, s_inv), inv_seg2, dry, has_rec) = (r_out * r_out, if dep.is_some() { 0.0 } else { (rb * 0.5) * (rb * 0.5) }, if dep.is_some() { (0.0, 1.0 / rb) } else { (rb * 0.5, 1.0 / (r_out - rb * 0.5)) }, (th - give, 1.0 / (0.2 + give)), if seg2 > 1e-8 { 1.0 / seg2 } else { 0.0 }, !sf.dry.is_null(), !sf.receptive.is_null());
        let (mut sum_cov, mut sum_w, mut sum_tack, mut sum_fence, mut sum_r, dt_x) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, dx * inv_seg2);
        if clip.is_none() && !fine && !dry && !has_rec {
            for y in y0..y1 {
                let (py, row) = (y as f32 + 0.5, (y - oy) * bw_buf);
                let mut t_raw = ((x0 as f32 + 0.5 - a.0) * dx + (py - a.1) * dy) * inv_seg2;
                for x in x0..x1 {
                    let t = t_raw.clamp(0.0, 1.0);
                    t_raw += dt_x;
                    let (qx, qy) = (a.0 + dx * t - (x as f32 + 0.5), a.1 + dy * t - py);
                    let d2 = qx * qx + qy * qy;
                    if d2 > r_out2 { continue; }
                    let cov = if d2 <= r_in2 { 1.0 } else { 1.0 - ramp(cov_e0, cov_inv, d2.sqrt()) };
                    if cov <= 0.0 { continue; }
                    sum_cov += cov;
                    let i = row + x - ox;
                    let surf = (*sf.base.add(i) + 0.35 * *sf.vol.add(i)).min(1.5);
                    let wt = cov * ramp(s_e0, s_inv, surf);
                    sum_w += wt;
                    if wt > 0.0 { win.hits.push(Hit { i, x: x as u32, y: y as u32, fl: 1.0 }); win.weights.push(wt); }
                }
            }
            sum_r = sum_w;
        } else {
            for y in y0..y1 {
                let (py, row) = (y as f32 + 0.5, (y - oy) * bw_buf);
                let mut t_raw = ((x0 as f32 + 0.5 - a.0) * dx + (py - a.1) * dy) * inv_seg2;
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    let cov = if fine { fine_cover(a, b, rb, px, py) } else {
                        let t = t_raw.clamp(0.0, 1.0);
                        t_raw += dt_x;
                        let (qx, qy) = (a.0 + dx * t - px, a.1 + dy * t - py);
                        let d2 = qx * qx + qy * qy;
                        if d2 > r_out2 { continue; }
                        if d2 <= r_in2 { 1.0 } else { 1.0 - ramp(cov_e0, cov_inv, d2.sqrt()) }
                    };
                    if cov <= 0.0 { continue; }
                    sum_cov += cov;
                    let i = row + x - ox;
                    let v = *sf.vol.add(i);
                    let surf = (*sf.base.add(i) + 0.35 * v).min(1.5);
                    let wt = match clip {
                        None => cov * ramp(s_e0, s_inv, surf),
                        Some(Clip::Mask(m)) => cov * ramp(s_e0, s_inv, surf) * m.data[y * w + x],
                        Some(c @ Clip::Fence { .. }) => { let (k, lift) = c.at(y * w + x); let wt = cov * ramp(s_e0 + lift, s_inv, surf) * k; sum_fence += wt * k * k; wt }
                    };
                    sum_w += wt;
                    let fl = if dry { let p = *sf.dry.add(i); let (f, tack) = crate::drying::feel(v, p.cure, p.sub); sum_tack += wt * tack; f } else { 1.0 };
                    if wt > 0.0 { win.hits.push(Hit { i, x: x as u32, y: y as u32, fl }); win.weights.push(wt); sum_r += wt * sf.takes(i); }
                }
            }
        }
        if sum_w <= 1e-6 { return Some(()); }
        let (tack, travel, touch) = (sum_tack / sum_w, (seg / s).max(rb / s * 0.5), (sum_w / sum_cov.max(1e-6)).min(1.0));
        let mut dep_total = match dep { None => liquid * (1.0 - (-travel / tool.run).exp()) * touch, Some(v) => v.min(liquid * 0.5) * touch };
        if matches!(clip, Some(Clip::Fence { .. })) { dep_total *= (sum_fence / sum_w).min(1.0); }
        if tack > 0.0 {
            let g = crate::drying::grab(tack) * crate::drying::stick(b.0, b.1, rb, br.seed, tack);
            dep_total = match dep { None => liquid * (1.0 - (-travel * g / tool.run).exp()) * touch, Some(_) => dep_total * g }.min(liquid * 0.9);
        }
        if sf.clump && dep.is_none() && !fine && stiffen > 0.0 {
            let bands = (tool.width / (2.0 * tool.hair_radius() * (1.0 + 4.0 * stiffen * stiffen))).clamp(2.0, 48.0);
            let u = (br.rx.clamp(-1.0, 1.0) + 1.0) * 0.5 * bands;
            let b0 = floor(u);
            let h0 = crate::rng::hash2(b0 as i64, id as i64, 0x51C0);
            let band = h0 + (crate::rng::hash2(b0 as i64 + 1, id as i64, 0x51C0) - h0) * smoothstep(0.0, 1.0, u - b0);
            dep_total = (dep_total * (1.0 + 0.6 * stiffen * (2.0 * band - 1.0))).min(liquid * 0.95);
        }
        let kept = if sf.receptive.is_null() { 1.0 } else { (sum_r / sum_w).min(1.0) };
        let share = if windowed { sum_cov / capsule_cover(a, b, rb, fine, (cx0, cy0, cx1, cy1)).max(1e-6) } else { 1.0 };
        let dep_per_w = dep_total * share.min(1.0) / sum_w / px_area;
        let spent = (1.0 - liquid / full).clamp(0.0, 1.0);
        let (pickup, film, laying) = (tool.pickup * (0.35 + 0.65 * spent * spent.sqrt()), Film::of(sf), Paint7::new(sf.lean, sf.drain, &br.lat, br.hide, br.cure));
        let (mut got, mut got_mask, mut got_parts, mut got_s, mut laid_liq) = ([0.0f32; PACK], 0u64, Vec::new(), 0.0f32, 0.0f32);
        let (hits, weights) = (std::mem::take(&mut win.hits), std::mem::take(&mut win.weights));
        for (&Hit { i, x, y, fl }, &wt) in hits.iter().zip(&weights) {
            let (takes, v) = (sf.takes(i), *sf.vol.add(i));
            if *sf.touched.add(i) != id { *sf.touched.add(i) = id; *sf.floor.add(i) = v * (1.0 - tool.pickup * fl); }
            if v > 1e-6 {
                let tk = (v * pickup * wt * (if *sf.stroke.add(i) == id { 0.15 } else { 1.0 }) * fl).min((v - *sf.floor.add(i)).max(0.0));
                if tk > 0.0 {
                    let cure = if dry { (*sf.dry.add(i)).cure } else { 0.0 };
                    if !sf.solv.is_null() { let sv = &mut *sf.solv.add(i); if *sv > 0.0 { let ts = (*sv * tk / v).min(*sv); *sv -= ts; sf.film_give(i, ts / COAT_UM); got_s += ts / COAT_UM * px_area; } }
                    let (hp, picked) = sf.take_with_lat(i, tk);
                    let src_lat = picked.as_ref().unwrap_or(&*sf.lat.add(i));
                    accumulate_into(&mut got, &mut got_mask, src_lat, &hp, cure, 0.0, 0.0, tk * px_area, lat_len);
                    if !src_lat.parts.is_empty() { add_parts_vec(&mut got_parts, &src_lat.parts, tk * px_area); }
                }
            }
            if dep_per_w > 0.0 && !capped && phi <= 0.0 {
                let cv = &mut *sf.cover.add(i);
                *cv = if fine { ((if *sf.vol.add(i) < 1e-6 { 0.0 } else { *cv }) + wt * excl).min(1.0) } else { 1.0 };
                film.lay(i, dep_per_w * wt * takes, &laying, sf.skim);
                *sf.stroke.add(i) = id;
            } else if dep_per_w > 0.0 {
                let mut d = dep_per_w * wt * takes;
                if let Some((_, from)) = pass_film { d *= crate::bristle::film_lay(sf, i, from, cap * clip.map_or(1.0, |c| c.at(y as usize * w + x as usize).0), id, d); }
                else if capped {
                    let used = if *sf.laid_id.add(i) == id { *sf.laid.add(i) } else { 0.0 };
                    d = d.min((cap - used).max(0.0));
                    (*sf.laid_id.add(i), *sf.laid.add(i)) = (id, used + d);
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
            let (sol_um, cure) = (if sf.solv.is_null() { 0.0 } else { *sf.solv.add(i) }, if dry { (*sf.dry.add(i)).cure } else { 0.0 });
            let (src_solv, src_cover) = (if sol_um > 0.0 && v > 0.0 { sol_um / v } else { 0.0 }, if fine { *sf.cover.add(i) / v.max(1e-9) } else { 0.0 });
            let (mut moves, mut n_moves, mut out_m) = ([(0usize, 0usize, 0usize, 0.0f32); 4], 0, 0.0f32);
            for &(ddx, ddy, sh) in to {
                let (tx, ty) = (x as isize + ddx, y as isize + ddy);
                if sh <= 0.0 || (ddx == 0 && ddy == 0) || tx < lx || ty < ly || tx >= hx || ty >= hy { continue; }
                let (tx, ty) = (tx as usize, ty as usize);
                let j = (ty - oy) * bw_buf + tx - ox;
                let c = win.cell(tx, ty, j, || clip.map_or(1.0, |c| c.at(ty * w + tx).0) * sf.takes(j));
                let mut mm = m * sh * c.k;
                if let Some((_, from)) = pass_film.filter(|_| mm > 0.0) { mm *= crate::bristle::film_lay(sf, j, from, cap * c.k, id, mm * (1.0 + src_solv / COAT_UM)); }
                else if capped && mm > 0.0 {
                    let ms = src_solv / COAT_UM * mm;
                    let used = if *sf.laid_id.add(j) == id { *sf.laid.add(j) } else { 0.0 };
                    let room = (cap - used).max(0.0);
                    let f = if mm + ms > room { room / (mm + ms) } else { 1.0 };
                    (*sf.laid_id.add(j), *sf.laid.add(j)) = (id, used + (mm + ms) * f);
                    mm *= f;
                }
                if mm > 0.0 { moves[n_moves] = (tx, ty, j, mm); n_moves += 1; out_m += mm; }
            }
            if out_m > 0.0 {
                if sol_um > 0.0 { let left = (sol_um - src_solv * out_m).max(0.0); *sf.solv.add(i) = left; sf.film_give(i, (sol_um - left) / COAT_UM); }
                let (hp, picked) = sf.take_with_lat(i, out_m);
                let src_lat = picked.as_ref().unwrap_or(&*sf.lat.add(i));
                for &(tx, ty, j, mm) in &moves[..n_moves] {
                    let cell = win.cell(tx, ty, j, || unreachable!());
                    accumulate_into(&mut cell.a, &mut cell.mask, src_lat, &hp, cure, src_cover, src_solv, mm, lat_len);
                    if !src_lat.parts.is_empty() { add_parts_vec(&mut cell.parts, &src_lat.parts, mm); }
                }
            }
        }
        (win.hits, win.weights) = (hits, weights);

        if !win.is_empty() {
            let mut lat = Latent::default();
            for c in win.hit_cells() {
                let m = c.a[VOL];
                if m <= 0.0 { continue; }
                let (j, inv) = (c.j, 1.0 / m);
                if !inv.is_finite() { continue; }
                if !c.parts.is_empty() || !lat.parts.is_empty() { lat.parts.clone_from(&c.parts); lat.scale_parts(inv); }
                let mut stale = lat.mask & !c.mask;
                while stale != 0 { let k = stale.trailing_zeros() as usize; stale &= stale - 1; lat.color[k] = 0.0; }
                lat.mask = c.mask;
                let mut bits = c.mask;
                while bits != 0 { let k = bits.trailing_zeros() as usize; bits &= bits - 1; lat.color[k] = c.a[LAT0 + k] * inv; }
                let hide: Prop = std::array::from_fn(|k| c.a[HIDE0 + k] * inv);
                if c.a[SOLV] > 0.0 { *sf.solv.add(j) += c.a[SOLV]; }
                let cj = &mut *sf.cover.add(j);
                *cj = if fine { ((if *sf.vol.add(j) < 1e-6 { 0.0 } else { *cj }) + c.a[COVER]).min(1.0) } else { 1.0 };
                film.add(j, m, &Paint7::new(sf.lean, sf.drain, &lat, hide, c.a[CURE] * inv));
            }
        }
        if phi > 0.0 || pass_film.is_some() {
            let gone = (laid_liq + dep_total * (1.0 - share.min(1.0))).min(liquid);
            br.vol = (br.vol - gone * (1.0 - phi)).max(0.0);
            br.solvent = (br.solvent - gone * phi).max(0.0);
        } else { br.vol = (br.vol - dep_total * kept * (1.0 - phi)).max(0.0); }
        br.solvent += got_s;
        let got_v = got[VOL];
        if got_v > 0.0 {
            let inv = 1.0 / got_v;
            let mut got_l = Latent::default();
            if !got_parts.is_empty() { got_l.parts = got_parts; got_l.scale_parts(inv); }
            got_l.mask = got_mask;
            let mut bits = got_mask;
            while bits != 0 { let k = bits.trailing_zeros() as usize; bits &= bits - 1; got_l.color[k] = got[LAT0 + k] * inv; }
            let got_h: Prop = std::array::from_fn(|k| got[HIDE0 + k] * inv);
            br.cure = mix_cure(br.cure, br.vol, got[CURE] * inv, got_v);
            mix_into_n(&mut br.vol, &mut br.lat, &mut br.hide, got_v, &got_l, got_h, lat_len);
        }
        let pad = (off + 2.0) as usize;
        grow(bounds, x0.saturating_sub(pad).max(ox), y0.saturating_sub(pad).max(oy), (x1 + pad).min(ox + sf.w), (y1 + pad).min(oy + sf.h));
        Some(())
    }
}
