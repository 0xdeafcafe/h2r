//! Setup (`0x17ef10`): one link's frame before gather. In retail order:
//!
//! 1. The placement moved by the object matrix, when there is one.
//! 2. The overlap gate over the history (when the tag sets
//!    `max_overlapping` and the caller does not skip it), refusing at the
//!    count, then the history's slot written.
//! 3. The basis: turned to the caller's direction (`NO_RANDOM_ROTATION`,
//!    snapped to a compass direction with `SNAP_TO_AXIS`) or drawn round
//!    the surface's normal (the angle draw).
//! 4. The sequence (drawn when the caller names none) and the radius draw.
//! 5. The sprite's rectangle and extents, or the square ones.
//! 6. The residency refusal (not for a scenario decal).
//!
//! The caller then runs `frame_build` (`0x17d9a0`) on [`Frame::basis_in`]
//! and [`Frame::extents_in`], as retail's setup does last; setup has
//! already seeded [`Frame::normal_range`], which `frame_build` does not
//! touch. The placement's cluster is refused before setup, by `add_chain`
//! ([`Refusal::NoCluster`]).
//!
//! Every float follows the lifted body's instruction: SSE in its operand
//! order (`dest op src`, which decides a NaN's payload), x87 lengths and the
//! angle's cosine and sine on [`sim_core::det::X87`].

use crate::decals::{Decals, OverlapEntry};

use super::{
    Basis, Bitmap, DecalRng, DecalTag, DecalWorld, DrawCache, Fpu, Frame, LAYOUT_SPRITES, Placement, Refusal, above, below,
    equal, flags, tuning,
};

/// What `add_chain` passes setup for one link, besides the frame and the
/// draw cache.
#[derive(Clone, Copy, Debug)]
pub struct SetupArgs<'a> {
    /// The link's `deca` tag datum: [`DecalWorld::decal_tag`]'s key and the
    /// history's.
    pub tag: u32,
    pub placement: &'a Placement,
    /// The object matrix (`ecx`) the placement is moved by; `None` for the
    /// level.
    pub matrix: Option<&'a Basis>,
    /// The caller's direction, read only for a tag with
    /// [`flags::NO_RANDOM_ROTATION`].
    pub direction: [u32; 3],
    /// The radius's scale; 0 is 1.
    pub radius_scale: u32,
    /// A scenario decal: the residency refusal is skipped.
    pub scenario: bool,
    /// The caller's sequence; `None` (retail's `0xffff`) draws one.
    pub sequence: Option<u16>,
    /// The caller skips the overlap gate and the history.
    pub skip_overlap: bool,
}

/// `sprite_rect`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteRect {
    /// Left, right, top, bottom.
    pub rect: [u32; 4],
    pub extents: [u32; 4],
    pub image: i16,
}

/// `DECAL_SETUP` (`0x17ef10`). `Err` is the link's refusal: nothing past it
/// ran, though the draws and the history before it did.
pub fn setup<W: DecalWorld + ?Sized>(
    world: &W,
    decals: &mut Decals,
    rng: &mut DecalRng,
    fpu: &mut Fpu,
    args: &SetupArgs<'_>,
    frame: &mut Frame,
    cache: &mut DrawCache,
) -> Result<(), Refusal> {
    let Some(tag) = world.decal_tag(args.tag) else {
        return logging::gap!(Err(Refusal::Unresolved), "decal setup: tag {:#010x} does not resolve (0x17ef26 reads it)", args.tag);
    };
    let at = placed_at(fpu, args.placement.position, args.matrix);
    if tag.max_overlapping != 0 && !args.skip_overlap {
        overlap_gate(world, decals.history_mut(), fpu, &tag, args.tag, at)?;
    }
    basis(fpu, rng, &tag, args, frame, cache);
    let Some(bitmap) = world.bitmap(tag.bitmap) else {
        return logging::gap!(Err(Refusal::Unresolved), "decal setup: bitmap {:#010x} of tag {:#010x} does not resolve (0x17fa0a reads it)", tag.bitmap, args.tag);
    };
    frame.bitmap = tag.bitmap;
    frame.sequence = sequence(rng, bitmap, args.sequence, cache);
    frame.sprite = 0;
    frame.radius = radius(fpu, rng, &tag, args.radius_scale, cache);
    let sprite = if bitmap.layout == LAYOUT_SPRITES {
        sprite_rect(fpu, &tag, bitmap, frame.sequence as i16, 0, frame.radius)
    } else {
        None
    };
    match sprite {
        Some(s) => {
            frame.rect = s.rect;
            frame.extents_in = s.extents;
            frame.image = s.image;
            frame.sprite_found = true;
        }
        None => square(fpu, &tag, bitmap, frame)?,
    }
    if !args.scenario && !world.image_resident(frame.bitmap, frame.image) {
        return Err(Refusal::NotResident);
    }
    let n = frame.basis_in.up;
    frame.normal_range = [[n[0]; 2], [n[1]; 2], [n[2]; 2]];
    Ok(())
}

/// `0x17ef4b..0x17f01c`: the placement through the object matrix, its
/// scale first when that is not 1.
fn placed_at(fpu: &mut Fpu, p: [u32; 3], matrix: Option<&Basis>) -> [u32; 3] {
    let Some(m) = matrix else { return p };
    let s = &mut fpu.sse;
    let [mut x, mut y, mut z] = p;
    if !equal(s.ucomiss(m.scale, tuning::UNIT)) {
        x = s.mul(x, m.scale);
        y = s.mul(y, m.scale);
        z = s.mul(z, m.scale);
    }
    let row = |s: &mut sim_core::det::Fp, k: usize| {
        let a = s.mul(m.up[k], z);
        let b = s.mul(m.left[k], y);
        let a = s.add(a, b);
        let b = s.mul(m.forward[k], x);
        let a = s.add(a, b);
        s.add(a, m.position[k])
    };
    [row(&mut *s, 0), row(&mut *s, 1), row(&mut *s, 2)]
}

/// `[0x510c54]`'s game time in seconds, 0 when there is none.
fn now<W: DecalWorld + ?Sized>(world: &W, fpu: &mut Fpu) -> u32 {
    match world.time() {
        Some(t) if t.valid => t.seconds(fpu),
        _ => tuning::ZERO,
    }
}

/// `0x17f04a..0x17f304`: count the history's hits on this tag; refuse at
/// `max_overlapping`; else write the slot: the first empty or expired
/// entry, or the one with the least stamp (ties go to the later; an entry
/// stamped 0 gives way to every later one).
fn overlap_gate<W: DecalWorld + ?Sized>(
    world: &W,
    history: &mut [OverlapEntry],
    fpu: &mut Fpu,
    tag: &DecalTag,
    tag_id: u32,
    at: [u32; 3],
) -> Result<(), Refusal> {
    let clock = now(world, fpu);
    let s = &mut fpu.sse;
    let scale = if equal(s.ucomiss(tag.overlap_scale, tuning::ZERO)) { tuning::UNIT } else { tag.overlap_scale };
    let mut hits: u32 = 0;
    for e in history.iter() {
        if e.tag == 0 {
            continue;
        }
        if !equal(s.ucomiss(e.expiry, tuning::ZERO)) && !above(s.comiss(e.expiry, clock)) {
            continue;
        }
        if e.tag != tag_id {
            continue;
        }
        if !above(s.comiss(e.radius, tuning::ZERO)) {
            continue;
        }
        let reach = s.mul(tag.radius[1], scale);
        let dx = s.sub(e.position[0], at[0]);
        let mut dist = s.mul(dx, dx);
        let reach = s.add(reach, e.radius);
        let dz = s.sub(e.position[2], at[2]);
        let t = s.mul(dz, dz);
        dist = s.add(dist, t);
        let dy = s.sub(e.position[1], at[1]);
        let t = s.mul(dy, dy);
        dist = s.add(dist, t);
        let reach_sq = s.mul(reach, reach);
        if below(s.comiss(reach_sq, dist)) {
            continue;
        }
        hits += 1;
        if hits >= u32::from(tag.max_overlapping) {
            return Err(Refusal::Overlap);
        }
    }

    let mut slot = None;
    let mut least: u32 = 0;
    for (i, e) in history.iter().enumerate() {
        if e.tag == 0 {
            slot = Some(i);
            break;
        }
        if above(s.comiss(e.expiry, tuning::ZERO)) && above(s.comiss(clock, e.expiry)) {
            slot = Some(i);
            break;
        }
        if e.stamp <= least || least == 0 {
            slot = Some(i);
            least = e.stamp;
        }
    }
    let Some(slot) = slot else { return Ok(()) };
    let words = world.caller_words();
    let radius = fpu.sse.mul(tag.radius[1], scale);
    let mut entry = OverlapEntry { tag: tag_id, position: at, radius, hit: words.hit, site: words.site, expiry: tuning::ZERO, stamp: words.stamp };
    if !equal(fpu.sse.ucomiss(tag.lifetime[1], tuning::ZERO)) {
        // The clock is read again (`0x17f22f`, `0x17f2bd`), as retail does.
        let t = now(world, fpu);
        entry.expiry = fpu.sse.add(tag.lifetime[1], t);
    }
    history[slot] = entry;
    Ok(())
}

/// `0x17f304..0x17f9f4`: [`Frame::basis_in`]'s forward, left, up and
/// position. The angle's cosine and sine turn the two in-plane vectors:
/// forward is `b cos - a sin`, left `b sin + a cos`.
fn basis(fpu: &mut Fpu, rng: &mut DecalRng, tag: &DecalTag, args: &SetupArgs<'_>, frame: &mut Frame, cache: &mut DrawCache) {
    let n = [args.placement.plane[0], args.placement.plane[1], args.placement.plane[2]];
    let d = args.direction;
    let aligned = tag.flags & flags::NO_RANDOM_ROTATION != 0 && {
        let s = &mut fpu.sse;
        let a = s.mul(n[1], d[1]);
        let b = s.mul(n[2], d[2]);
        let a = s.add(a, b);
        let b = s.mul(d[0], n[0]);
        let dot = s.add(a, b);
        above(s.comiss(tuning::FACING, dot))
    };
    let (cos, sin, a, b) = if aligned {
        let (a, b) = if tag.flags & flags::SNAP_TO_AXIS != 0 {
            compass(fpu, args.placement.plane, d)
        } else {
            let s = &mut fpu.sse;
            let t = s.mul(n[1], d[2]);
            let u = s.mul(n[2], d[1]);
            let ax = s.sub(t, u);
            let t = s.mul(n[0], d[2]);
            let u = s.mul(d[0], n[2]);
            let ay = s.sub(u, t);
            let t = s.mul(n[0], d[1]);
            let u = s.mul(d[0], n[1]);
            let az = s.sub(t, u);
            let a = [ax, ay, az];
            (a, cross_normal(fpu, n, a))
        };
        (tuning::NEG_UNIT, tuning::ZERO, a, b)
    } else {
        if !cache.drawn {
            let x = &fpu.x87;
            let unit = rng.unit(x);
            cache.angle = x.store32(x.mul(unit, x.load32(tuning::TWO_PI)));
        }
        let x = &fpu.x87;
        let angle = x.load32(cache.angle);
        let cos = x.store32(x.cos(angle));
        let sin = x.store32(x.sin(angle));
        let a = perpendicular(fpu, n);
        (cos, sin, a, cross_normal(fpu, n, a))
    };
    let a = normalised(fpu, a);
    let b = normalised(fpu, b);
    let s = &mut fpu.sse;
    let bi = &mut frame.basis_in;
    bi.position = args.placement.position;
    for k in 0..3 {
        let t = s.mul(a[k], sin);
        let u = s.mul(b[k], cos);
        bi.forward[k] = s.sub(u, t);
    }
    bi.up = n;
    for k in 0..3 {
        let t = s.mul(a[k], cos);
        let u = s.mul(b[k], sin);
        bi.left[k] = s.add(u, t);
    }
}

/// `0x17f804`: `n x a`.
fn cross_normal(fpu: &mut Fpu, n: [u32; 3], a: [u32; 3]) -> [u32; 3] {
    let s = &mut fpu.sse;
    let t = s.mul(n[2], a[1]);
    let u = s.mul(n[1], a[2]);
    let bx = s.sub(u, t);
    let t = s.mul(n[0], a[2]);
    let u = s.mul(n[2], a[0]);
    let by = s.sub(u, t);
    let u = s.mul(n[0], a[1]);
    let t = s.mul(n[1], a[0]);
    let bz = s.sub(u, t);
    [bx, by, bz]
}

/// `0x17f855`, `0x17f8b4`: the length on the x87 (`z^2 + y^2`, then
/// `+ x^2`), stored; scaled by its inverse unless its magnitude is below
/// [`tuning::CLOSE`].
fn normalised(fpu: &mut Fpu, v: [u32; 3]) -> [u32; 3] {
    match inverse_length(fpu, [v[2], v[1], v[0]]) {
        Some(inv) => {
            let s = &mut fpu.sse;
            [s.mul(inv, v[0]), s.mul(inv, v[1]), s.mul(inv, v[2])]
        }
        None => v,
    }
}

/// The x87 length of three components summed in the given order
/// (`((a^2 + b^2) + c^2)`), stored to `f32`; `1 / length` on SSE, or `None`
/// when the unrounded magnitude is below [`tuning::CLOSE`].
fn inverse_length(fpu: &mut Fpu, order: [u32; 3]) -> Option<u32> {
    let x = &fpu.x87;
    let sq = |v: u32| x.mul(x.load32(v), x.load32(v));
    let sum = x.add(x.add(sq(order[0]), sq(order[1])), sq(order[2]));
    let len = x.sqrt(sum);
    let len32 = x.store32(len);
    let mag = x.abs(len);
    if above(x.compare(x.load32(tuning::CLOSE), mag, false)) {
        return None;
    }
    Some(fpu.sse.div(tuning::UNIT, len32))
}

/// `0x17f398..0x17f691`: the decal snapped to the compass direction of the
/// surface's own basis nearest the caller's direction turned into it. The
/// pick starts at [`tuning::COMPASS_START`] with [`tuning::FAR`], so with
/// every score unordered it keeps that entry.
fn compass(fpu: &mut Fpu, plane: [u32; 4], d: [u32; 3]) -> ([u32; 3], [u32; 3]) {
    let m = basis_from_plane(fpu, plane);
    let [mut dx, mut dy, mut dz] = d;
    let scaled = !equal(fpu.sse.ucomiss(m.scale, tuning::UNIT));
    let s = &mut fpu.sse;
    if scaled {
        let inv = s.div(tuning::UNIT, m.scale);
        dx = s.mul(inv, dx);
        dy = s.mul(inv, dy);
        dz = s.mul(inv, dz);
    }
    let t = s.mul(m.forward[1], dy);
    let along = s.mul(m.forward[2], dz);
    let along = s.add(along, t);
    let t = s.mul(m.forward[0], dx);
    let along = s.add(along, t);
    let t = s.mul(m.left[1], dy);
    let across = s.mul(m.left[2], dz);
    let across = s.add(across, t);
    let t = s.mul(m.left[0], dx);
    let across = s.add(across, t);

    let mut best = tuning::FAR;
    let mut pick = tuning::COMPASS_START;
    for (i, &(cx, cy)) in tuning::COMPASS.iter().enumerate() {
        let x = &fpu.x87;
        let fx = x.store32(x.int(i64::from(cx)));
        let iy = x.int(i64::from(cy));
        let fy = x.store32(iy);
        let sum = x.add(x.mul(iy, x.load32(fy)), x.mul(x.load32(fx), x.load32(fx)));
        let len = x.sqrt(sum);
        let len32 = x.store32(len);
        let mag = x.abs(len);
        let (ux, uy) = if above(x.compare(x.load32(tuning::CLOSE), mag, false)) {
            (fx, fy)
        } else {
            let s = &mut fpu.sse;
            let inv = s.div(tuning::UNIT, len32);
            let uy = s.mul(inv, fy);
            (s.mul(inv, fx), uy)
        };
        let s = &mut fpu.sse;
        let score = s.mul(across, uy);
        let t = s.mul(along, ux);
        let score = s.add(score, t);
        if above(s.comiss(best, score)) {
            best = score;
            pick = i;
        }
    }

    let (cx, cy) = tuning::COMPASS[pick];
    let fx = fpu.cvtsi2ss(i32::from(cx));
    let neg_fx = fpu.cvtsi2ss(-i32::from(cx));
    let s = &mut fpu.sse;
    let scaled = !equal(s.ucomiss(m.scale, tuning::UNIT));
    let fy = fpu.cvtsi2ss(i32::from(cy));
    let s = &mut fpu.sse;
    let (lx, ly, lz) = if scaled {
        (s.mul(m.scale, fx), s.mul(m.scale, fy), s.mul(m.scale, tuning::ZERO))
    } else {
        (fx, fy, tuning::ZERO)
    };
    let through = |s: &mut sim_core::det::Fp, k: usize, x: u32, y: u32, z: u32| {
        let a = s.mul(m.up[k], z);
        let b = s.mul(m.left[k], y);
        let a = s.add(a, b);
        let b = s.mul(m.forward[k], x);
        s.add(a, b)
    };
    let a = [through(&mut *s, 0, lx, ly, lz), through(&mut *s, 1, lx, ly, lz), through(&mut *s, 2, lx, ly, lz)];
    let scaled = !equal(s.ucomiss(m.scale, tuning::UNIT));
    let (mx, my, mz) = if scaled {
        (s.mul(m.scale, fy), s.mul(m.scale, neg_fx), s.mul(m.scale, tuning::ZERO))
    } else {
        (fy, neg_fx, tuning::ZERO)
    };
    let b = [through(&mut *s, 0, mx, my, mz), through(&mut *s, 1, mx, my, mz), through(&mut *s, 2, mx, my, mz)];
    (a, b)
}

/// `VECTOR_PERPENDICULAR` (`0x11d000`, inlined at `0x17f793`): a vector at
/// right angles to `n`, built on its smallest component.
pub fn perpendicular(fpu: &mut Fpu, n: [u32; 3]) -> [u32; 3] {
    let x = &fpu.x87;
    let ax = x.store32(x.abs(x.load32(n[0])));
    let ay = x.store32(x.abs(x.load32(n[1])));
    let az = x.store32(x.abs(x.load32(n[2])));
    let y_below_x = below(x.compare(x.load32(ay), x.load32(ax), false));
    let s = &mut fpu.sse;
    if !y_below_x && !below(s.comiss(az, ax)) {
        return [tuning::ZERO, n[2], s.sub(tuning::ZERO, n[1])];
    }
    if below(s.comiss(az, ay)) {
        [n[1], s.sub(tuning::ZERO, n[0]), tuning::ZERO]
    } else {
        [s.sub(tuning::ZERO, n[2]), tuning::ZERO, n[0]]
    }
}

/// `0x142390`: a plane's own basis: scale 1, forward the perpendicular
/// (normalised), left `n x forward`, up the normal, position `d n`.
pub fn basis_from_plane(fpu: &mut Fpu, plane: [u32; 4]) -> Basis {
    let n = [plane[0], plane[1], plane[2]];
    let d = plane[3];
    let mut p = perpendicular(fpu, n);
    if let Some(inv) = inverse_length(fpu, [p[1], p[0], p[2]]) {
        let s = &mut fpu.sse;
        p = [s.mul(inv, p[0]), s.mul(p[1], inv), s.mul(inv, p[2])];
    }
    let s = &mut fpu.sse;
    let position = [s.mul(d, n[0]), s.mul(n[1], d), s.mul(n[2], d)];
    let t = s.mul(n[1], p[0]);
    let u = s.mul(n[0], p[1]);
    let lz = s.sub(u, t);
    let t = s.mul(n[0], p[2]);
    let u = s.mul(n[2], p[0]);
    let ly = s.sub(u, t);
    let u = s.mul(n[1], p[2]);
    let t = s.mul(n[2], p[1]);
    let lx = s.sub(u, t);
    Basis { scale: tuning::UNIT, forward: p, left: [lx, ly, lz], up: n, position }
}

/// `0x17fa1d..0x17fa94`: the caller's sequence, or the cache's (drawn when
/// the cache is not), held to the bitmap's; 0 for a bitmap with none.
fn sequence(rng: &mut DecalRng, bitmap: &Bitmap, forced: Option<u16>, cache: &mut DrawCache) -> u16 {
    let count = bitmap.sequences.len() as i32;
    if count <= 0 {
        return 0;
    }
    if let Some(s) = forced {
        return s;
    }
    if !cache.drawn {
        let top = (count as u16).wrapping_sub(1) as i16 as i32;
        let word = rng.next_word() as i32;
        cache.sequence = ((word.wrapping_mul(top) as u32) >> 16) as u16 as i16 as i32;
    }
    let s = cache.sequence;
    if s < 0 { 0 } else { s.min(count - 1) as u16 }
}

/// `0x17fa94..0x17fb13`: `((hi - lo) * fraction + lo) * scale`, the
/// fraction the cache's (drawn when the cache is not), the scale 1 for 0.
fn radius(fpu: &mut Fpu, rng: &mut DecalRng, tag: &DecalTag, scale: u32, cache: &mut DrawCache) -> u32 {
    let scale = if equal(fpu.sse.ucomiss(scale, tuning::ZERO)) { tuning::UNIT } else { scale };
    if !cache.drawn {
        let x = &fpu.x87;
        let unit = rng.unit(x);
        cache.radius = x.store32(unit);
    }
    let s = &mut fpu.sse;
    let r = s.sub(tag.radius[1], tag.radius[0]);
    let r = s.mul(r, cache.radius);
    let r = s.add(r, tag.radius[0]);
    s.mul(r, scale)
}

/// `0x17fb96..0x17fc2c`: the whole texture, extents `r` across and `r`
/// times the image's aspect (height over width, with
/// [`flags::PRESERVE_ASPECT`]) down. The image is the frame's, which no one
/// has set on this path: image 0.
fn square(fpu: &mut Fpu, tag: &DecalTag, bitmap: &Bitmap, frame: &mut Frame) -> Result<(), Refusal> {
    let mut aspect = tuning::UNIT;
    if tag.flags & flags::PRESERVE_ASPECT != 0 {
        let Some(image) = usize::try_from(frame.image).ok().and_then(|i| bitmap.images.get(i)) else {
            return logging::gap!(Err(Refusal::Unresolved), "decal setup: image {} is past bitmap {:#010x}'s images (0x17fbaf reads past them)", frame.image, frame.bitmap);
        };
        let h = fpu.cvtsi2ss(i32::from(image.height));
        let w = fpu.cvtsi2ss(i32::from(image.width));
        aspect = fpu.sse.div(h, w);
    }
    let s = &mut fpu.sse;
    let r = frame.radius;
    let left = s.sub(tuning::ZERO, r);
    let ra = s.mul(r, aspect);
    let top = s.sub(tuning::ZERO, ra);
    let bottom = s.mul(r, aspect);
    frame.extents_in = [left, r, top, bottom];
    frame.rect = [tuning::ZERO, tuning::UNIT, tuning::ZERO, tuning::UNIT];
    Ok(())
}

/// `0x17cb00`: a sprite's texture rectangle and its extents for a decal of
/// `radius`, its registration point at the centre. `None` past the
/// bitmap's sequences, the sequence's sprites or the bitmap's images.
pub fn sprite_rect(fpu: &mut Fpu, tag: &DecalTag, bitmap: &Bitmap, sequence: i16, sprite: i16, radius: u32) -> Option<SpriteRect> {
    if tag.bitmap == u32::MAX {
        return None;
    }
    let seq = usize::try_from(sequence).ok().and_then(|i| bitmap.sequences.get(i))?;
    let sp = *usize::try_from(sprite).ok().and_then(|i| seq.sprites.get(i))?;
    let image = *usize::try_from(sp.image).ok().and_then(|i| bitmap.images.get(i))?;
    let [left, right, top, bottom] = sp.rect;
    let [reg_x, reg_y] = sp.registration;
    let mut k = tuning::UNIT;
    if tag.flags & flags::PRESERVE_ASPECT != 0 {
        let s = &mut fpu.sse;
        let across = s.sub(right, left);
        let down = s.sub(bottom, top);
        let q = s.div(across, down);
        let h = fpu.cvtsi2ss(i32::from(image.height));
        let w = fpu.cvtsi2ss(i32::from(image.width));
        let hw = fpu.sse.div(h, w);
        k = fpu.sse.mul(q, hw);
    }
    let sc = fpu.sse.div(radius, tag.maximum_sprite_extent);
    let w = fpu.cvtsi2ss(i32::from(image.width));
    let w = fpu.sse.mul(w, sc);
    let h = fpu.cvtsi2ss(i32::from(image.height));
    let s = &mut fpu.sse;
    let h = s.mul(h, sc);
    let h = s.mul(h, k);
    let e0 = s.sub(tuning::ZERO, reg_x);
    let e0 = s.mul(e0, w);
    let e1 = s.sub(right, reg_x);
    let e1 = s.sub(e1, left);
    let e1 = s.mul(e1, w);
    let e2 = s.sub(tuning::ZERO, reg_y);
    let e2 = s.mul(e2, h);
    let e3 = s.sub(bottom, reg_y);
    let e3 = s.sub(e3, top);
    let e3 = s.mul(e3, h);
    Some(SpriteRect { rect: sp.rect, extents: [e0, e1, e2, e3], image: sp.image })
}
