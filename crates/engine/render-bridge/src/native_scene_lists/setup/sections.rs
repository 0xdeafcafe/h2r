//! Object sections, per-view permutation history, and palette reservation.

use super::staged::Staged;
use super::*;
use super::{lighting, palette, residency};

pub(super) const FIRST_PERSON_OWNER: u32 = 0x004c_1bd0;
pub(super) const FIRST_PERSON_COUNT: u32 = FIRST_PERSON_OWNER + 4;
pub(super) const FIRST_PERSON_MODELS: u32 = FIRST_PERSON_OWNER + 8;
pub(super) const FIRST_PERSON_STRIDE: u32 = 0xd0c;
pub(super) const MODEL_LIMIT: u32 = 5;
const POSE_OVERRIDE_LOCK: u32 = 0x0047_989c;
const SKY_OVERRIDE: u32 = 0x004b_9ee9;
const SKY_CLUSTER: u32 = 0x004b_9eec;
const VIEW_PLAYER: u32 = 0x004b_9ed8;
const PLAYER_WINDOWS: u32 = 0x004e_d284;
pub(in crate::native_scene_lists) const LOD_FRACTION_MAX: u32 = 0x0045_dc78;
const LOD_KEEP_COARSER: u32 = 0x0044_ae88;
const LOD_KEEP_FINER: u32 = 0x0045_dc5c;
const LOCAL_LOD_SCALE: u32 = 0x0044_ae90;
const OBJECT_LOD_SCALE: u32 = 0x0045_e384;
pub(in crate::native_scene_lists) const HIGHEST_LOD: u8 = 5;
const ABSENT: u8 = u8::MAX;
const REGION_LIMIT: usize = 16;

#[derive(Default)]
pub(super) struct Prepared {
    pub first_person: bool,
    pub effect_flags: u32,
    pub overlay: Option<Overlay>,
    pub variant_overlays: [Option<Overlay>; 2],
    pub function_overlay: Option<Overlay>,
    pub models: Vec<Model>,
}

pub(super) struct Overlay {
    pub attachment: u32,
    pub alpha: f32,
}

pub(super) struct Model {
    pub datum: u32,
    /// The slot's lighting owner: the object whose render-state cache
    /// record `lighting` points into.
    pub owner: u32,
    pub lighting: u32,
    pub palette: u32,
    pub selector: u16,
    pub node_count: u8,
    pub draw_flags: u32,
    pub sections: Vec<u8>,
    pub attributes: [u16; REGION_LIMIT],
}

pub(super) fn prepare(
    m: &mut Staged<'_>,
    scene: Scene<'_, '_, '_>,
    handle: u32,
    state: ObjectState,
) -> Result<Prepared> {
    prepare_with_own_body(m, scene, handle, state, None)
}

/// [`prepare`] for a first-person walk whose row `own_body` the VR own
/// body wrote (`viewmodels::own_body`): that row draws the regions the
/// object's permutations name, as its third-person object does.
pub(super) fn prepare_with_own_body(
    m: &mut Staged<'_>,
    scene: Scene<'_, '_, '_>,
    handle: u32,
    state: ObjectState,
    own_body: Option<u32>,
) -> Result<Prepared> {
    if suppressed(m, scene.objects, handle)? {
        return Ok(Prepared::default());
    }
    let slot = scene.objects.slot(m, handle)?;
    let body = scene.objects.body(m, handle)?;
    let first_person = !scene.retry && handle == scene.view.first_person_owner(m)?;
    let mut prepared = Prepared {
        first_person,
        ..Prepared::default()
    };
    let definition = kept::tag(m, scene.tags, m.u32(body)?)?;
    let hlmt = kept::u32(m, at(definition, 0x38)?)?;
    if hlmt == NONE {
        return Ok(prepared);
    }
    let hlmt = kept::tag(m, scene.tags, hlmt)?;
    let datum = kept::u32(m, at(hlmt, 4)?)?;
    let slots = if first_person {
        m.u16(FIRST_PERSON_COUNT)? as i16
    } else if datum != NONE {
        1
    } else {
        0
    };
    if slots <= 0 {
        return Ok(prepared);
    }
    let slots = slots as u32;
    if slots > MODEL_LIMIT {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::ModelSlots {
            slots,
            limit: MODEL_LIMIT,
        }));
    }
    if scene.kind == 0 && datum != NONE {
        // `0x0004bda5`..`0x0004bdb4`: a resident extra resource sets the
        // record's effect bit 6 (`0x0004bdb4`), which caps the model tier
        // at 4 (`0x0004be58`) and sets the record's draw flag. The frame
        // path takes the answer the sim published with the object
        // (`ObjectRecord::extra_resident`, the same lookup).
        // The native renderer holds a mounted model's PRT stream itself
        // (`tags::model::PrtGeometry`), so with mounted geometry the block
        // is resident whenever the model has one: the guest's cache, which
        // this path never fills, is not asked.
        let mounted_prt = scene.geometry.is_some() && kept::i32(m, at(kept::tag(m, scene.tags, datum)?, 0x74)?)? > 0;
        let resident = match scene.published {
            _ if mounted_prt => true,
            Some(published) => published
                .get(handle)
                .ok_or(Refusal::Lighting(LightingRefusal::Unpublished { object: handle }))?
                .extra_resident
                .ok_or(Refusal::ObjectModel(ObjectModelRefusal::ExtraResource { object: handle }))?,
            None => {
                let model = tag(m, scene.tags, datum)?;
                if m.i32(at(model, 0x74)?)? > 0 {
                    let extra = ptr(m, at(model, 0x78)?)?;
                    let resource = at(extra, 0x34)?;
                    // Mounted geometry has no guest queue to submit to: a
                    // lookup that needs a queue entry leaves the block not
                    // resident.
                    match residency::touch(m, resource, true) {
                        Err(Refusal::Residency) if scene.geometry.is_some() => false,
                        touched => touched?,
                    }
                } else {
                    false
                }
            }
        };
        if resident {
            prepared.effect_flags = 0x40;
        }
    }
    effects(m, scene, handle, hlmt, body, &mut prepared)?;
    if first_person {
        let player = m.u32(VIEW_PLAYER)?;
        if player != NONE {
            let offset = player.checked_mul(0x94).ok_or(Refusal::Layout)?;
            if m.u16(at(at(ptr(m, PLAYER_WINDOWS)?, offset)?, 0x42)?)? != u16::MAX {
                return Ok(prepared);
            }
        }
    }
    let selector = if m.u8(at(slot, 3)?)? == 6 {
        m.u16(at(body, 0x134)?)?
    } else {
        u16::MAX
    };
    // Hysteresis and the selected LOD are stored on the requested object.
    // A first-person slot can have a separate palette and lighting owner.
    let view = scene.view.index(m)?;
    // An unindexed presentation view still needs permutation scratch.
    // The original cache row is left intact by the overlay.
    let view = if scene.private && !(0..4).contains(&view) { 0 } else { view };
    // The frame path's overlay starts from the record's own bytes each
    // frame; its carry gives the record the LOD byte and permutation row
    // this object's last frame in the view left (retail's record keeps
    // them: `lod_carry`). The requested object is the slot's owner here:
    // a first-person walk is not the frame path's.
    if let Some(carry) = scene.carry
        && !first_person
        && (0..4).contains(&view)
    {
        let entry = lighting::cache(m, handle)?;
        carry.seed(m, handle, view, entry)?;
    }
    let root_model = if first_person {
        0
    } else {
        kept::tag(m, scene.tags, datum)?
    };
    let lod = if scene.private || first_person || object_lod::pose_independent(m, hlmt) {
        scene.lod
    } else {
        LodDetail::Retail
    };
    let initial = if first_person || m.u32(at(body, 4)?)? & (1 << 19) != 0 {
        HIGHEST_LOD
    } else {
        let old = if (0..4).contains(&view) {
            let entry = lighting::cache(m, handle)?;
            m.u8(at(entry, 0xbc + view as u32)?)?
        } else {
            ABSENT
        };
        choose_lod(m, scene.view, body, hlmt, state.distance, old, lod, prepared.effect_flags & 0x40 != 0)?
    };
    let mut current = initial;
    for i in 0..slots {
        let (model_datum, owner, pose, slot_flags) = if first_person {
            let row = at(FIRST_PERSON_MODELS, i * FIRST_PERSON_STRIDE)?;
            (
                m.u32(row)?,
                m.u32(at(row, 4)?)?,
                Some(at(row, 0xc)?),
                u32::from(m.u8(at(row, 8)?)? & 1) << 11,
            )
        } else {
            (datum, handle, None, 0)
        };
        let model = if first_person {
            tag(m, scene.tags, model_datum)?
        } else {
            root_model
        };
        let owner_body = scene.objects.body(m, owner)?;
        let definition = kept::tag(m, scene.tags, m.u32(owner_body)?)?;
        // The VR own body's row (`viewmodels::own_body`, the owner's own
        // render model) draws the regions the object's permutations name,
        // as its third-person object does. Retail's rows (arms, weapons,
        // `fp_body`) take permutation 0 of every region.
        let object_regions = first_person && own_body == Some(i);
        if let Some(mut selected) = prepare_model(
            m,
            scene,
            state,
            Slot {
                requested: handle,
                requested_body: body,
                hlmt,
                model,
                model_datum,
                owner,
                owner_body,
                definition,
                pose,
                initial,
                lod,
                view,
                single_slot: slots == 1,
                index: i,
                selector,
                object_regions,
                prt: prepared.effect_flags & 0x40 != 0,
            },
            &mut current,
        )? {
            selected.draw_flags = (prepared.effect_flags & 4) << 13
                | (prepared.effect_flags & 0x40) << 7
                | slot_flags;
            prepared.models.push(selected);
        }
    }
    Ok(prepared)
}

struct Slot {
    requested: u32,
    requested_body: u32,
    hlmt: u32,
    model: u32,
    model_datum: u32,
    owner: u32,
    owner_body: u32,
    definition: u32,
    pose: Option<u32>,
    initial: u8,
    lod: LodDetail,
    view: i32,
    single_slot: bool,
    index: u32,
    selector: u16,
    /// The regions take the object's permutations though the slot is a
    /// first-person row (the VR own body).
    object_regions: bool,
    /// The record's effect bit 6: the model's PRT block is resident, and
    /// the setup builds the object's PRT entry after its palette.
    prt: bool,
}

fn prepare_model(
    m: &mut Staged<'_>,
    scene: Scene<'_, '_, '_>,
    state: ObjectState,
    slot: Slot,
    current: &mut u8,
) -> Result<Option<Model>> {
    let Slot {
        requested,
        requested_body,
        hlmt,
        model,
        model_datum,
        owner,
        owner_body,
        definition,
        pose,
        initial,
        lod,
        view,
        single_slot,
        index,
        selector,
        object_regions,
        prt,
    } = slot;
    let node_maps = match scene.geometry {
        Some(geometry) => Some(geometry.node_maps(model_datum).ok_or(Refusal::ObjectModel(
            ObjectModelRefusal::NodeMaps { datum: model_datum },
        ))?),
        None => None,
    };
    let entry = lighting::cache(m, owner)?;
    let old = if (0..4).contains(&view) {
        m.u8(at(entry, 0xbc + view as u32)?)?
    } else {
        ABSENT
    };
    if old != ABSENT && old > 5 {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::SavedLod { old }));
    }
    let first_person = pose.is_some();
    // Permutation 0 of every region, or the object's own.
    let zero_permutations = first_person && !object_regions;
    // Retail's chooser never runs for an object with the cinematic LOD flag
    // (`object_cinematic_lod`, body flags bit 19, tested at `0x0004be0e`..
    // `0x0004be21`): its tier is 5, past the render's tier limit. The
    // display path's Highest keeps that tier for it.
    let cinematic = !first_person && m.u32(at(requested_body, 4)?)? & (1 << 19) != 0;
    let initial = if lod == LodDetail::Highest && !cinematic {
        finest_lod(m, scene.view, model, requested_body, zero_permutations)?
    } else {
        initial
    };
    let history = if first_person || !(0..4).contains(&view) {
        None
    } else {
        Some(at(entry, 0xc0 + 0x10 * view as u32)?)
    };
    let token = scene.frame & 0x3fff_ffff | (view as u32).wrapping_shl(30);
    let saved_palette = m.u32(at(entry, 0x4c)?)?;
    let reusable = !scene.private && (lod != LodDetail::Highest || old == initial)
        && old != ABSENT && saved_palette != NONE && m.u32(at(entry, 0x50)?)? == token;
    let write_lod = |m: &mut Staged<'_>, lod| -> Result<()> {
        if (0..4).contains(&view) {
            let cache = lighting::cache(m, requested)?;
            m.set_u8(at(cache, 0xbc + view as u32)?, lod)?;
        }
        Ok(())
    };
    let desired = if reusable { old } else if lod == LodDetail::Highest { initial } else { *current };
    *current = desired;
    let mut selected = pick(
        m,
        model,
        requested_body,
        desired,
        history,
        true,
        first_person,
        zero_permutations,
        node_maps,
    )?;
    let mut chosen = desired;
    if selected.complete {
        write_lod(m, chosen)?;
    } else if old != ABSENT {
        selected = pick(m, model, requested_body, old, history, false, first_person, zero_permutations, node_maps)?;
        if selected.complete {
            chosen = old;
            *current = chosen;
        }
    }
    if !selected.complete {
        write_lod(m, ABSENT)?;
        return Ok(None);
    }
    if index != 0 && chosen != initial {
        return Ok(None);
    }
    let attributes = if single_slot {
        attributes(m, hlmt, requested_body, selected.sections.len())?
    } else {
        [0; REGION_LIMIT]
    };
    let count = palette::size(m, model, chosen, &selected.sections)?;
    let palette = if !first_person && reusable && !selected.varied && chosen == initial {
        saved_palette
    } else {
        let Some(offset) = palette::reserve(m, count)? else {
            return Ok(None);
        };
        if !first_person && !selected.varied && chosen == initial {
            m.set_u32(at(entry, 0x50)?, token)?;
            m.set_u32(at(entry, 0x4c)?, offset)?;
        }
        if state.lock_pose
            && (m.u32(POSE_OVERRIDE_LOCK)? != 0
                || m.u8(SKY_OVERRIDE)? != 0 && m.u32(SKY_CLUSTER)? != NONE)
        {
            return Err(Refusal::Palette(PaletteRefusal::LockedPose));
        }
        let pose = if let Some(pose) = pose {
            let nodes = kept::u32(m, at(model, 0x48)?)?;
            if nodes > 64 {
                return Err(Refusal::Palette(PaletteRefusal::FirstPersonNodes { nodes }));
            }
            pose
        } else {
            let object_slot = scene.objects.slot(m, owner)?;
            palette::object_pose(
                m,
                scene.tags,
                scene.objects,
                owner,
                model,
                owner_body,
                object_slot,
                definition,
                hlmt,
                &selected.sections,
                scene.published,
            )?
        };
        palette::fill(m, model, chosen, &selected.sections, pose, offset, count, node_maps)?;
        // `0x0004b99b`..`0x0004b9ff`: with the PRT block resident the
        // object's PRT entry is built over the palette just filled; a pool
        // without room for its coefficients drops the model from the view
        // (`0x0004ba6f`), as a full palette does.
        if prt && !first_person && !prt_entry(m, owner, model, model_datum, chosen, offset, &selected.sections, node_maps)? {
            return Ok(None);
        }
        // A player can change the unit's colours without a colour function
        // on the tag. The private first-person record must follow that unit,
        // including when it reuses a previously published lighting record.
        let refresh_colours = first_person || kept::u8(m, at(definition, 0x1c)?)? & 1 != 0;
        lighting::refresh(
            m,
            owner,
            owner_body,
            refresh_colours,
            entry,
            scene.frame,
            state.pixels,
        )?;
        offset
    };
    let record_owner = m.u32(at(entry, 4)?)?;
    if record_owner != owner {
        return Err(Refusal::Lighting(LightingRefusal::RecordOwner {
            object: owner,
            owner: record_owner,
        }));
    }
    m.set_u32(at(entry, 0xc)?, scene.frame)?;
    Ok(Some(Model {
        datum: model_datum,
        owner,
        lighting: at(entry, 0x44)?,
        palette,
        selector,
        node_count: count as u8,
        draw_flags: 0,
        sections: selected.sections,
        attributes,
    }))
}

pub(super) fn suppressed(m: &dyn GuestMemory, objects: Pool, mut handle: u32) -> Result<bool> {
    for _ in 0..objects.end {
        let slot = objects.slot(m, handle)?;
        let body = ptr(m, at(slot, 8)?)?;
        if m.u8(at(slot, 2)?)? & 0x10 != 0 || m.u8(at(body, 4)?)? & 1 != 0 {
            return Ok(true);
        }
        handle = m.u32(at(body, 0x14)?)?;
        if handle == NONE {
            return Ok(false);
        }
    }
    Err(Refusal::Layout)
}

fn effects(
    m: &dyn GuestMemory,
    scene: Scene<'_, '_, '_>,
    handle: u32,
    hlmt: u32,
    body: u32,
    prepared: &mut Prepared,
) -> Result<()> {
    let flags = kept::u32(m, at(hlmt, 0x9c)?)?;
    let kind = m.u8(at(body, 0xaa)?)?;
    let alpha = if flags & 1 != 0 {
        prepared.effect_flags |= 6;
        Some(m.f32(0x0045_e0dc)?)
    } else if kind <= 1 {
        let alpha = m.f32(at(body, 0x2b0)?)?;
        if alpha > m.f32(DISTANCE_EPSILON)? {
            prepared.effect_flags |= 2;
            Some(alpha)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(alpha) = alpha {
        prepared.effect_flags |= if prepared.first_person {
            8
        } else {
            (flags & 4) << 1 | (flags & 2) << 3
        };
        prepared.overlay = Some(Overlay {
            attachment: m.u32(at(ptr(m, 0x0048_5a80)?, 0xd0)?)?,
            alpha,
        });
    }
    if scene.kind == 0 {
        if kept::i32(m, at(hlmt, 0x60)?)? > 0 {
            let row = kept::ptr(m, at(hlmt, 0x64)?)?;
            let (primary, secondary) = if prepared.first_person {
                (0x80, 0xec)
            } else {
                (0x88, 0xf4)
            };
            let strength = m.f32(at(body, 0xf0)?)?;
            let one = m.f32(ONE)?;
            let variants = [
                (m.f32(at(body, 0xf4)?)? > 0.0, primary, strength),
                (strength > one, secondary, one - strength),
            ];
            for (out, (active, field, alpha)) in prepared.variant_overlays.iter_mut().zip(variants)
            {
                if active {
                    let attachment = kept::u32(m, at(row, field)?)?;
                    if attachment != NONE {
                        *out = Some(Overlay { attachment, alpha });
                    }
                }
            }
        }
        let attachment = kept::u32(m, at(hlmt, 0xf4)?)?;
        if attachment != NONE {
            // `0x0004c043` calls `bab40(object, function, &value)` and
            // draws the overlay when it answers true with a value above
            // the epsilon. `bab40` asks the scripted override first (body
            // `+0xc0` bit 9, `0x0010aac0`), then the built-in names
            // (0 and `one` give 1.0, `zero` false: `0x000bac8e`), then the
            // export evaluator `0x000ba8c0`. The Rust evaluator
            // (`functions::value`) answers all three from the guest's
            // object tables; a false answer is a value of 0. Only a name
            // or state it declines is a named gap. The frame path takes
            // the answer the sim published for the object.
            let function = kept::u32(m, at(hlmt, 0xf8)?)?;
            let flags = m.u16(at(body, 0xc0)?)?;
            let value = overlay_value(function, flags, m.f32(ONE)?, |name| match scene.published {
                Some(published) => super::functions::published_value(published, handle, name),
                None => super::functions::value(m, handle, name),
            })
            .map_err(|_| {
                Refusal::ObjectModel(ObjectModelRefusal::FunctionOverlay {
                    attachment,
                    function,
                    flags,
                })
            })?;
            if value > m.f32(DISTANCE_EPSILON)? {
                let alpha = value;
                prepared.function_overlay = Some(Overlay { attachment, alpha });
            }
        }
    }
    Ok(())
}

/// `bab40`'s value of `function` (0 when it answers false) for the
/// overlay `0x0004c043`: a scripted override (`flags` bit 9) goes to
/// `evaluate` (it asks the script variable table, `0x0010aac0`), then the
/// built-in names answer from the image's `one`, and any other name goes
/// to `evaluate` (the export evaluator `0x000ba8c0`). `Err` is the reason
/// the evaluator declines.
pub(super) fn overlay_value(
    function: u32,
    flags: u16,
    one: f32,
    evaluate: impl FnOnce(u32) -> std::result::Result<f32, &'static str>,
) -> std::result::Result<f32, &'static str> {
    if flags & 0x200 == 0
        && let Some(answer) = builtin_function_value(function, one)
    {
        return Ok(answer.unwrap_or(0.0));
    }
    evaluate(function)
}

/// The `bab40` built-in names (`0x000baba1`..`0x000babbb`): `Some(Some(v))`
/// answers true with `v`, `Some(None)` answers false, `None` is a name the
/// export evaluator answers.
pub(super) fn builtin_function_value(function: u32, one: f32) -> Option<Option<f32>> {
    match function {
        0 | 0x0300_05a6 => Some(Some(one)),
        0x0400_05a7 => Some(None),
        _ => None,
    }
}

/// `0x0004bcc0` and `0x0004c450`. The cutoffs at `hlmt + 0x34` are camera
/// distances, farthest first.
fn choose_lod(
    m: &dyn GuestMemory,
    view: SceneView<'_>,
    body: u32,
    hlmt: u32,
    mut distance: f32,
    old: u8,
    lod: LodDetail,
    capped: bool,
) -> Result<u8> {
    if lod == LodDetail::Highest {
        return finest_allowed(m, view);
    }
    if m.u32(at(body, 4)?)? & (1 << 19) != 0 {
        return Ok(HIGHEST_LOD);
    }
    if view.force_full_lod(m)? != 0 {
        distance *= m.f32(LOCAL_LOD_SCALE)?;
    }
    if m.u8(at(body, 0x10a)?)? & 4 != 0 {
        distance *= m.f32(OBJECT_LOD_SCALE)?;
    }
    if let LodDetail::Scaled(scale) = lod
        && distance.is_finite()
    {
        distance = (distance / scale).clamp(-f32::MAX, f32::MAX);
    }
    let block = at(hlmt, 0x28)?;
    let mut thresholds = [0.0; 6];
    for (i, threshold) in thresholds.iter_mut().enumerate() {
        *threshold = kept::f32(m, at(block, 0xc + 4 * i as u32)?)?;
    }
    let mut upper = kept::f32(m, block)?;
    if !(thresholds[0] > 0.0
        && thresholds[5] == 0.0
        && thresholds[..5].windows(2).all(|pair| pair[0] >= pair[1]))
    {
        for (threshold, addr) in thresholds.iter_mut().zip([
            0x0045_dc00,
            0x0045_dc18,
            0x0045_dbfc,
            0x0045_dc10,
            0x0045_dc0c,
        ]) {
            *threshold = m.f32(addr)?;
        }
        thresholds[5] = 0.0;
        upper = 0.0;
    }
    let max_fraction = m.f32(LOD_FRACTION_MAX)?;
    let limit = view.lod_limit(m)?;
    if !(0..=5).contains(&limit)
        || max_fraction < 0.0
        || ![upper, distance, max_fraction]
            .into_iter()
            .chain(thresholds)
            .all(f32::is_finite)
    {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::LodInputs {
            limit,
            cap: max_fraction.to_bits(),
            distance: distance.to_bits(),
        }));
    }
    let (lod, fraction) = lod_fraction(distance, thresholds, upper, max_fraction);
    if !fraction.is_finite() {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::LodFraction {
            bits: fraction.to_bits(),
        }));
    }
    let lod = hysteresis(
        lod,
        fraction,
        old,
        m.f32(LOD_KEEP_COARSER)?,
        m.f32(LOD_KEEP_FINER)?,
    );
    // `0x0004be5f`: an object with a resident extra resource is capped at 4.
    Ok(lod.min(if capped { 4 } else { limit as u8 }))
}

fn lod_fraction(distance: f32, thresholds: [f32; 6], upper: f32, cap: f32) -> (u8, f32) {
    let lod = thresholds
        .iter()
        .position(|&cut| distance > cut || cut == 0.0)
        .unwrap_or(5);
    if lod == 0 && upper <= thresholds[0] {
        return (0, cap);
    }
    let previous = if lod == 0 { upper } else { thresholds[lod - 1] };
    let fraction = ((previous - distance) / (previous - thresholds[lod])).clamp(0.0, cap);
    (lod as u8, fraction)
}

fn hysteresis(lod: u8, fraction: f32, old: u8, coarser: f32, finer: f32) -> u8 {
    if old == lod + 1 && fraction < coarser || old.checked_add(1) == Some(lod) && fraction > finer {
        old
    } else {
        lod
    }
}

struct Selection {
    sections: Vec<u8>,
    complete: bool,
    varied: bool,
}

/// `zero_permutations`: permutation 0 of every region, as a first-person
/// row of retail's draws; else the object `body`'s own.
#[allow(clippy::too_many_arguments)]
fn pick(
    m: &mut Staged<'_>,
    model: u32,
    body: u32,
    lod: u8,
    history: Option<u32>,
    request: bool,
    first_person: bool,
    zero_permutations: bool,
    node_maps: Option<&[Vec<u8>]>,
) -> Result<Selection> {
    let (regions, current) = permutations(m, model, body, zero_permutations)?;
    let mut selection = Selection {
        sections: vec![ABSENT; current.len()],
        complete: true,
        varied: false,
    };
    // Touch every requested region before inspecting the previous permutations.
    for (i, &permutation) in current.iter().enumerate() {
        let region = at(regions, i as u32 * 16)?;
        if permutation == ABSENT || i32::from(permutation) >= kept::i32(m, at(region, 8)?)? {
            continue;
        }
        let section = section_index(m, region, permutation, lod)?;
        let section_addr = palette::section_addr(m, model, u32::from(section))?;
        let resident = match node_maps {
            Some(maps) => maps.get(usize::from(section)).is_some(),
            None => residency::touch(m, at(section_addr, 0x38)?, request)?,
        };
        if resident {
            selection.sections[i] = section;
        }
    }
    for (i, (&permutation, section)) in current.iter().zip(&mut selection.sections).enumerate() {
        if permutation == ABSENT {
            continue;
        }
        let historical = if first_person {
            None
        } else {
            Some(at(
                history.ok_or(Refusal::Lighting(LightingRefusal::History { body }))?,
                i as u32,
            )?)
        };
        if *section != ABSENT {
            if let Some(historical) = historical {
                m.set_u8(historical, permutation)?;
            }
            continue;
        }
        let previous = if let Some(historical) = historical {
            m.u8(historical)?
        } else {
            0
        };
        if previous == ABSENT {
            selection.varied = true;
            continue;
        }
        let region = at(regions, i as u32 * 16)?;
        let prior_section = section_index(m, region, previous, lod)?;
        let section_addr = palette::section_addr(m, model, u32::from(prior_section))?;
        // Mounted sections are resident by their node maps; the guest's
        // cache is not consulted for them.
        let resident = match node_maps {
            Some(maps) => maps.get(usize::from(prior_section)).is_some(),
            None => residency::touch(m, at(section_addr, 0x38)?, false)?,
        };
        if resident {
            *section = prior_section;
            selection.varied = true;
        } else {
            selection.complete = false;
        }
    }
    Ok(selection)
}

/// The finest tier retail draws: the render's tier limit (`[0x004ba01c]`,
/// written 4 for the default detail, 3 and 2 for the lower ones by
/// `0x0002c490`, `view_records::split_globals` here; the view record's
/// `lod_limit` on the frame path). Tier 5 is the cutscene tier; retail's
/// `0x0004bcc0` caps every pick at the limit, so Highest never goes past
/// it.
fn finest_allowed(m: &dyn GuestMemory, view: SceneView<'_>) -> Result<u8> {
    let limit = view.lod_limit(m)?;
    if !(0..=i32::from(HIGHEST_LOD)).contains(&limit) {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::LodInputs {
            limit,
            cap: 0,
            distance: 0,
        }));
    }
    Ok(limit as u8)
}

/// Each section and its blend group share one model tier. Choose the
/// finest authored tier that can draw every active region.
pub(in crate::native_scene_lists) fn finest_lod(
    m: &dyn GuestMemory,
    view: SceneView<'_>,
    model: u32,
    body: u32,
    first_person: bool,
) -> Result<u8> {
    let (regions, current) = permutations(m, model, body, first_person)?;
    let section_count = kept::u32(m, at(model, 0x24)?)?;
    for lod in (0..=finest_allowed(m, view)?).rev() {
        let mut complete = true;
        for (i, &permutation) in current.iter().enumerate() {
            let region = at(regions, i as u32 * 16)?;
            if permutation == ABSENT || i32::from(permutation) >= kept::i32(m, at(region, 8)?)? {
                continue;
            }
            if !section_index(m, region, permutation, lod)
                .is_ok_and(|section| u32::from(section) < section_count)
            {
                complete = false;
                break;
            }
        }
        if complete {
            return Ok(lod);
        }
    }
    Err(Refusal::ObjectModel(ObjectModelRefusal::NoTier {
        model,
        regions: current.len() as u32,
    }))
}

pub(in crate::native_scene_lists) fn permutations(
    m: &dyn GuestMemory,
    model: u32,
    body: u32,
    first_person: bool,
) -> Result<(u32, Vec<u8>)> {
    let count = kept::u32(m, at(model, 0x1c)?)? as usize;
    if count > REGION_LIMIT {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::RegionCount {
            count: count as u32,
            limit: REGION_LIMIT as u32,
        }));
    }
    if count == 0 {
        return Ok((0, Vec::new()));
    }
    let regions = kept::ptr(m, at(model, 0x20)?)?;
    let current = if first_person {
        vec![0; count]
    } else {
        let size = m.u16(at(body, 0x118)?)? as i16;
        let start = m.u16(at(body, 0x11a)?)? as i16;
        if start < 0 || size < 0 || count > size as usize / 10 {
            return Err(Refusal::ObjectModel(ObjectModelRefusal::PermutationBytes {
                size,
                start,
                count: count as u32,
            }));
        }
        m.bytes(at(body, start as u32)?, count)?
    };
    Ok((regions, current))
}

pub(in crate::native_scene_lists) fn section_index(
    m: &dyn GuestMemory,
    region: u32,
    permutation: u8,
    lod: u8,
) -> Result<u8> {
    let permutations = kept::i32(m, at(region, 8)?)?;
    if permutation > i8::MAX as u8 || i32::from(permutation) >= permutations {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::Permutation {
            permutation,
            count: permutations,
        }));
    }
    let row = at(kept::ptr(m, at(region, 0xc)?)?, u32::from(permutation) * 16)?;
    let section = kept::u16(m, at(row, 4 + 2 * u32::from(lod))?)?;
    if section >= u16::from(ABSENT) {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::Section {
            permutation,
            lod,
            section,
        }));
    }
    Ok(section as u8)
}

fn attributes(
    m: &dyn GuestMemory,
    hlmt: u32,
    body: u32,
    count: usize,
) -> Result<[u16; REGION_LIMIT]> {
    let mut attrs = [0; REGION_LIMIT];
    let index = m.u8(at(body, 0xb1)?)?;
    if index == ABSENT || count == 0 {
        return Ok(attrs);
    }
    if index > i8::MAX as u8
        || u32::from(index) >= kept::u32(m, at(hlmt, 0x50)?)?
        || count as u32 > kept::u32(m, at(hlmt, 0x70)?)?
    {
        return Err(Refusal::ObjectModel(ObjectModelRefusal::VariantIndex {
            index,
            count: kept::u32(m, at(hlmt, 0x50)?)?,
            regions: count as u32,
            limit: kept::u32(m, at(hlmt, 0x70)?)?,
        }));
    }
    let variant = at(kept::ptr(m, at(hlmt, 0x54)?)?, u32::from(index) * 0x38)?;
    for (i, attr) in attrs[..count].iter_mut().enumerate() {
        let region = kept::u8(m, at(variant, i as u32 + 4)?)?;
        if region == ABSENT {
            continue;
        }
        let regions = kept::u32(m, at(variant, 0x14)?)?;
        if region > i8::MAX as u8 || u32::from(region) >= regions {
            return Err(Refusal::ObjectModel(ObjectModelRefusal::VariantRegion {
                region,
                count: regions,
            }));
        }
        let row = at(kept::ptr(m, at(variant, 0x18)?)?, u32::from(region) * 20)?;
        *attr = kept::u16(m, at(row, 0x10)?)?;
    }
    Ok(attrs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// A model of two regions, the first with two permutations (sections
    /// 0 and 1 at every tier), the second one (section 2), and an object
    /// whose permutation bytes are 1 and none. A first-person row of
    /// retail's takes permutation 0 of every region; the own body's row
    /// takes the object's, as its third-person object draws.
    #[test]
    fn the_own_body_row_draws_the_objects_permutations_and_retails_rows_permutation_zero() {
        const MODEL: u32 = 0x1000;
        const REGIONS: u32 = 0x1100;
        const PERMUTATIONS: u32 = 0x1200;
        const SECTIONS: u32 = 0x1400;
        const BODY: u32 = 0x2000;
        let mut mem = FakeGuest::new();
        mem.map(MODEL, 0x100).map(REGIONS, 0x40).map(PERMUTATIONS, 0x60).map(SECTIONS, 3 * 0x5c).map(BODY, 0x200);
        mem.put_u32(MODEL + 0x1c, 2).put_u32(MODEL + 0x20, REGIONS).put_u32(MODEL + 0x24, 3).put_u32(MODEL + 0x28, SECTIONS);
        // Region 0: permutations 0 and 1; region 1: permutation 2.
        mem.put_u32(REGIONS + 8, 2).put_u32(REGIONS + 0xc, PERMUTATIONS);
        mem.put_u32(REGIONS + 16 + 8, 1).put_u32(REGIONS + 16 + 0xc, PERMUTATIONS + 32);
        for (row, section) in [(0u32, 0u16), (1, 1), (2, 2)] {
            for lod in 0..6 {
                mem.put_u16(PERMUTATIONS + row * 16 + 4 + 2 * lod, section);
            }
        }
        // The object's permutation bytes at body +0x150: 1, then none.
        mem.put_u16(BODY + 0x118, 20).put_u16(BODY + 0x11a, 0x150).put_u8(BODY + 0x150, 1).put_u8(BODY + 0x151, u8::MAX);
        let maps = vec![Vec::new(); 3];
        let mut scratch = Staged::new(&mem);
        let retail = pick(&mut scratch, MODEL, BODY, 4, None, true, true, true, Some(&maps)).unwrap();
        assert_eq!(retail.sections, vec![0, 2], "permutation 0 of each region");
        let own = pick(&mut scratch, MODEL, BODY, 4, None, true, true, false, Some(&maps)).unwrap();
        assert_eq!(own.sections, vec![1, ABSENT], "the object's permutations; none draws nothing");
        assert!(own.complete);
    }

    #[test]
    fn lod_order_uses_strict_thresholds_and_asymmetric_hysteresis() {
        let thresholds = [100.0, 80.0, 60.0, 40.0, 20.0, 0.0];
        assert_eq!(lod_fraction(101.0, thresholds, 0.0, 1.0), (0, 1.0));
        assert_eq!(lod_fraction(100.0, thresholds, 0.0, 1.0), (1, 0.0));
        assert_eq!(lod_fraction(70.0, thresholds, 0.0, 1.0), (2, 0.5));
        assert_eq!(hysteresis(2, 0.25, 3, 0.5, 0.75), 3);
        assert_eq!(hysteresis(2, 0.5, 3, 0.5, 0.75), 2);
        assert_eq!(hysteresis(2, 0.75, 1, 0.5, 0.75), 2);
        assert_eq!(hysteresis(2, 0.9, 1, 0.5, 0.75), 1);
        assert_eq!(hysteresis(2, 0.9, ABSENT, 0.5, 0.75), 2);
    }

    /// `0x0004be5f`: a resident extra resource caps the tier at 4, whatever
    /// the render's limit; without one the limit is the cap.
    #[test]
    fn resident_extra_resource_caps_the_tier_at_four() {
        const BODY: u32 = 0x1000;
        const HLMT: u32 = 0x2000;
        let mut mem = FakeGuest::new();
        mem.map(BODY, 0x200).map(HLMT, 0x100).map(0x004b_a000, 0x40);
        mem.map(0x0045_dc00, 0x100).map(0x0044_ae00, 0x100).map(0x0045_e300, 0x100);
        mem.put_u32(super::super::view::LOD_LIMIT, 5).put_f32(LOD_FRACTION_MAX, 1.0);
        for (i, cut) in [100.0f32, 80.0, 60.0, 40.0, 20.0, 0.0].into_iter().enumerate() {
            mem.put_f32(HLMT + 0x28 + 0xc + 4 * i as u32, cut);
        }
        let pick = |capped| choose_lod(&mem, SceneView::Guest, BODY, HLMT, 0.0, ABSENT, LodDetail::Retail, capped).unwrap();
        assert_eq!(pick(false), 5);
        assert_eq!(pick(true), 4);
    }
}

/// The x87 control word and MXCSR the object setup runs under.
const SETUP_FPU: engine::light_constants::Fpu = engine::light_constants::Fpu { mxcsr: 0x1f80, x87_control: 0x027f };

/// A mounted model's node maps as `0x00023600` reads the guest's: the
/// map's entry `which` of section `index`. A map shorter than that is
/// refused, as the guest would read past it.
struct MountedMaps<'a>(&'a [Vec<u8>]);

impl engine::render::prt::NodeMaps for MountedMaps<'_> {
    fn node(&self, _m: &dyn GuestMemory, _section: u32, index: u8, which: u32) -> std::result::Result<Option<u8>, engine::light_constants::Error> {
        let map = self.0.get(usize::from(index)).ok_or(engine::light_constants::Error::Data)?;
        map.get(which as usize).copied().map(Some).ok_or(engine::light_constants::Error::Data)
    }
}

/// `0x0004b9a4`..`0x0004b9f6`: the call of `0x00023690` (the PRT block
/// `[model +0x78]`, the chosen detail step, the object, its node block at
/// the palette's `offset`, the regions and their sections, the model
/// datum), ported in `engine::render::prt::build`. False when the pool
/// has no room for the coefficients. Without mounted node maps the
/// guest's are read: the palette's fill has found every section resident.
#[allow(clippy::too_many_arguments)]
fn prt_entry(
    m: &mut Staged<'_>, owner: u32, model: u32, model_datum: u32, step: u8, offset: u32,
    sections: &[u8], node_maps: Option<&[Vec<u8>]>,
) -> Result<bool> {
    use engine::render::prt::{Built, Call, GuestMaps, NodeMaps, POOL, build};
    let call = Call {
        prt: m.u32(at(model, 0x78)?)?,
        step: u32::from(step),
        object: owner,
        palette: POOL.wrapping_add(offset & 0x0fff_ffff),
        regions: sections.len() as u32,
        model: model_datum,
    };
    let mounted;
    let guest;
    let maps: &dyn NodeMaps = match node_maps {
        Some(maps) => {
            mounted = MountedMaps(maps);
            &mounted
        }
        None => {
            guest = GuestMaps(&|_| true);
            &guest
        }
    };
    match build(m, SETUP_FPU, &call, sections, maps) {
        Ok(Built::Made) => Ok(true),
        Ok(Built::PoolFull) => Ok(false),
        Err(_) => Err(Refusal::ObjectModel(ObjectModelRefusal::Prt { object: owner, model: model_datum })),
    }
}
