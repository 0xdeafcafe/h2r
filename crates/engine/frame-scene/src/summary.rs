//! A scene's summary hash: what `render.scene` and `render.capture`
//! report, so two runs can say whether they extracted the same frame.
//! FNV-1a over the content, in order: the tick, the cut, and every view's
//! key, camera, clusters, world state, remainder, auxiliary depth,
//! instances (key, definition, model, nodes, sphere, lighting, defaults),
//! parts (slot, key, layer, flags, subparts, rows), native parts (owner,
//! model, section, part, flags, rows), lights (handle,
//! definition, flags, candidate inputs and constants, guest selection,
//! additional casters, steps, gathered groups), object
//! shadows (identity, groups), layer draws (layer, flags, remainder,
//! material inputs, items with their owner, model, rows and lighting) and
//! decorator draws (`crate::decorator::summary_words`), and the late passes
//! (fog, water and post: `crate::late::summary_words`), then the overlay
//! when it has items (`crate::overlay::summary_words`). A group hashes its
//! layer, site, projection, remainder and entries (slot, record, owner,
//! model, stream, pose with its rows, binding).
//! Floats by their
//! bits. Not the map epoch, the present number or the stamp: they count
//! this process, not the frame.

use crate::light::{Light, LightConstants, LightVolume};
use crate::light_group::{LightGroup, LightPose};
use crate::object::{Defaults, Lighting};
use crate::scene::FrameScene;

struct Fnv(u64);

impl Fnv {
    fn word(&mut self, w: u32) {
        for b in w.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn float(&mut self, f: f32) {
        self.word(f.to_bits());
    }
    fn floats(&mut self, f: &[f32]) {
        for &x in f {
            self.float(x);
        }
    }
}

/// The summary hash of `scene`.
pub fn summary_hash(scene: &FrameScene) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.word(scene.id.tick);
    h.word(u32::from(scene.cut.0));
    h.word(scene.views.len() as u32);
    for (vi, v) in scene.views.iter().enumerate() {
        h.word(v.key.kind as u32);
        h.word(u32::from(v.key.player));
        h.word(u32::from(v.key.view));
        h.word(u32::from(v.cut));
        let c = &v.camera;
        h.floats(&c.position);
        h.floats(&c.forward);
        h.floats(&c.up);
        h.floats(&[c.fov, c.near, c.far]);
        for x in c.viewport {
            h.word(x as u16 as u32);
        }
        let clusters = scene.clusters_of(v);
        h.word(clusters.len() as u32);
        for &c in clusters {
            h.word(u32::from(c));
        }
        h.word(u32::from(v.world.texaccum));
        h.word(v.remainder);
        match &v.aux_depth {
            Some(a) => {
                h.word(if a.at_hand { 2 } else { 1 });
                h.float(a.scale);
                for r in a.rows.iter().chain(&a.rest_rows) {
                    h.floats(r);
                }
                h.floats(&a.clip);
                h.floats(&a.rest_clip);
            }
            None => h.word(0),
        }
        match &v.structure_parameters {
            Some(p) => {
                h.word(1);
                for w in p.bump_env.iter().chain(&p.constants).flatten().chain(&p.scratch) {
                    h.word(*w);
                }
                h.word(p.fog_colour);
            }
            None => h.word(0),
        }
        for (_, caster) in scene
            .nearby_casters
            .iter()
            .filter(|(view, _)| *view as usize == vi)
        {
            h.word(caster.handle);
            h.word(caster.definition);
            h.floats(&caster.sphere.0);
            h.float(caster.sphere.1);
            h.floats(&caster.towards_light);
            h.float(caster.strength);
            h.word(caster.nodes.len() as u32);
            for n in &caster.nodes {
                h.floats(bytemuck::cast_ref::<_, [f32; 13]>(n));
            }
        }
        let instances = scene.instances_of(v);
        h.word(instances.len() as u32);
        for i in instances {
            h.word(i.key.0);
            h.word(i.definition);
            h.word(i.model);
            let nodes = scene.nodes_of(i);
            h.word(nodes.len() as u32);
            for n in nodes {
                h.floats(bytemuck::cast_ref::<_, [f32; 13]>(n));
            }
            h.floats(&i.sphere.0);
            h.float(i.sphere.1);
            lighting(&mut h, i.lighting.as_ref());
            defaults(&mut h, i.defaults.as_ref());
            h.word(u32::from(i.teleported));
            let parts = scene.parts_of(i);
            h.word(parts.len() as u32);
            for p in parts {
                h.word(p.slot);
                h.word(u32::from(p.key.record));
                h.word(p.key.shader);
                h.word(u32::from(p.key.section));
                h.word(u32::from(p.key.part));
                h.word(p.key.implementation as u32);
                h.word(u32::from(p.layer));
                h.word(u32::from(p.flags.0));
                match &p.subparts {
                    Some(sp) => {
                        h.word(1);
                        h.word(u32::from(sp.first));
                        h.word(u32::from(sp.count));
                        // At least one word, as a part of no subparts has.
                        for n in 0..sp.visible.len().max(1) {
                            let w = sp.visible.get(n).copied().unwrap_or(0);
                            h.word(w as u32);
                            h.word((w >> 32) as u32);
                        }
                    }
                    None => h.word(0),
                }
                let rows = scene.rows_of(p);
                h.word(rows.len() as u32);
                for r in rows {
                    h.floats(r);
                }
            }
        }
        for part in scene.native_parts.iter().filter(|p| p.view == v.key) {
            h.word(0x4e415456); // NATV, absent on views without native draws
            h.word(part.owner.0);
            h.word(part.model);
            h.word(u32::from(part.section));
            h.word(u32::from(part.part));
            h.word(u32::from(part.flags.0));
            let rows = scene.rows_of_native(part);
            h.word(rows.len() as u32);
            for row in rows {
                h.floats(row);
            }
        }
        let lights = scene.lights_of(v);
        h.word(lights.len() as u32);
        for (k, l) in lights.iter().enumerate() {
            h.word(l.handle);
            h.word(l.definition);
            h.word(l.flags);
            h.word(l.definition_flags);
            h.word(u32::from(l.additional_casters));
            light_inputs(&mut h, l);
            let steps = scene.steps_of(l);
            h.word(steps.len() as u32);
            for s in steps {
                h.word(u32::from(s.layer));
                h.word(s.stencil.map_or(u32::MAX, u32::from));
                h.word(match s.target {
                    crate::light::LightTarget::ShadowMap => 0x100,
                    crate::light::LightTarget::View => 0x200,
                    crate::light::LightTarget::Target(n) => u32::from(n),
                });
                h.word(u32::from(s.draws));
            }
            light_groups(&mut h, scene, scene.groups_of(v.lights.start + k as u32));
        }
        let shadows = scene.object_shadows_of(vi as u32);
        h.word(shadows.len() as u32);
        for o in shadows {
            h.word(o.identity[0]);
            h.word(o.identity[1]);
            h.word(u32::from(o.creature));
            h.word(o.weight_bits.unwrap_or(0));
            h.word(u32::from(o.weight_bits.is_some()));
            if let Some(filter) = &o.filter {
                h.word(1);
                h.word(filter.signs[0]);
                h.word(filter.signs[1]);
                h.word(filter.size[0]);
                h.word(filter.size[1]);
                for word in filter.combiner {
                    h.word(word);
                }
                h.word(filter.draws.len() as u32);
                for draw in &filter.draws {
                    h.word(draw.source);
                    h.word(draw.dest);
                    h.word(draw.spread);
                }
                if let Some((source, dest)) = filter.copy {
                    h.word(1);
                    h.word(source);
                    h.word(dest);
                } else {
                    h.word(0);
                }
            } else {
                h.word(0);
            }
            light_groups(&mut h, scene, scene.shadow_groups_of(o));
        }
        let passes = scene.layers_of(v);
        h.word(passes.len() as u32);
        for p in passes {
            h.word(u32::from(p.layer));
            h.word(u32::from(p.stencil_off));
            h.word(u32::from(p.texaccum));
            h.word(p.remainder);
            inputs(&mut h, &p.inputs);
            let items = scene.items_of(p);
            h.word(items.len() as u32);
            for i in items {
                h.word(i.slot);
                h.word(u32::from(i.key.record));
                h.word(i.key.shader);
                h.word(u32::from(i.key.section));
                h.word(u32::from(i.key.part));
                h.word(i.key.implementation as u32);
                owner(&mut h, i.owner);
                h.word(i.model);
                let rows = slice_rows(scene, &i.rows);
                h.word(rows.len() as u32);
                for r in rows {
                    h.floats(r);
                }
                lighting(&mut h, i.lighting.as_ref());
                h.word(u32::from(i.flags.0));
                match &i.subparts {
                    Some(s) => {
                        h.word(1);
                        h.word(u32::from(s.first));
                        h.word(u32::from(s.count));
                        // At least one word, as a part of no subparts has.
                        for n in 0..s.visible.len().max(1) {
                            let w = s.visible.get(n).copied().unwrap_or(0);
                            h.word(w as u32);
                            h.word((w >> 32) as u32);
                        }
                    }
                    None => h.word(0),
                }
                h.word(i.refusal.map_or(0, |r| 1 + r as u32));
                match &i.prt {
                    Some(p) => {
                        h.word(1);
                        h.word(u32::from(p.kind) | u32::from(p.stride) << 8);
                        h.word(p.data);
                        h.word(p.constants.len() as u32);
                        for c in &p.constants {
                            h.floats(c);
                        }
                    }
                    None => h.word(0),
                }
            }
        }
        crate::decorator::summary_words(scene, v, &mut |w| h.word(w));
        crate::decal::summary_words(scene, v, &mut |w| h.word(w));
        crate::effect::summary_words(&v.effects, &mut |w| h.word(w));
        crate::late::summary_words(scene, v, &mut |w| h.word(w));
    }
    crate::overlay::summary_words(&scene.overlay, &mut |w| h.word(w));
    h.0
}

fn light_inputs(h: &mut Fnv, light: &Light) {
    h.word(u32::from(light.guest_selected));
    optional(h, light.guest_weight, |h, v| h.float(v));
    let Some(c) = &light.candidate else {
        h.word(0);
        return;
    };
    h.word(1);
    for v in [
        &c.position,
        &c.forward,
        &c.up,
        &c.colour_a,
        &c.colour_b,
        &c.bounds.0,
    ] {
        h.floats(v);
    }
    h.float(c.intensity);
    h.float(c.bounds.1);
    h.float(c.weight);
    optional(h, c.priority, |h, v| h.float(v));
    h.word(u32::from(c.definition_kind));
    optional(h, c.view_eligible, |h, v| h.word(u32::from(v)));
    optional(h, c.volume.as_ref(), |h, volume| {
        h.word(u32::from(volume.kind()));
        match volume {
            LightVolume::Sphere { origin, radius } => {
                h.floats(origin);
                h.float(*radius);
            }
            LightVolume::Projected {
                origin,
                axis,
                near,
                far,
                far_extent,
                ..
            } => {
                h.floats(origin);
                h.floats(axis);
                h.floats(&[*near, *far]);
                h.floats(far_extent);
            }
        }
    });
    optional(h, c.owner, |h, v| h.word(v.0));
    optional(h, c.gel_bitmap, Fnv::word);
    optional(h, c.gel_shader, Fnv::word);
    optional(h, c.constants.as_ref(), |h, variants| {
        light_constants(h, &variants.unshadowed);
        light_constants(h, &variants.shadowed);
        optional(h, variants.projection.as_ref(), |h, projection| {
            for &word in projection.rows.iter().flatten() {
                h.word(word);
            }
            h.word(u32::from(projection.mode));
            for size in projection.size {
                h.word(size as u32);
            }
        });
    });
}

fn optional<T>(h: &mut Fnv, value: Option<T>, hash: impl FnOnce(&mut Fnv, T)) {
    h.word(u32::from(value.is_some()));
    if let Some(value) = value {
        hash(h, value);
    }
}

fn light_constants(h: &mut Fnv, c: &LightConstants) {
    for &word in c.frame.iter().chain(&c.colour_a).chain(&c.colour_b) {
        h.word(word);
    }
    for word in [
        c.flags,
        c.mode,
        c.definition_flags,
        u32::from(c.definition_8a),
        u32::from(c.definition_80),
        c.falloff_0,
        u32::from(c.animated_gel),
    ] {
        h.word(word);
    }
    optional(h, c.gel, Fnv::word);
}

fn light_groups(h: &mut Fnv, scene: &FrameScene, groups: &[LightGroup]) {
    h.word(groups.len() as u32);
    for g in groups {
        h.word(u32::from(g.layer));
        h.word(g.site as u32);
        match &g.projection {
            Some(p) => {
                h.word(1);
                for w in p.iter().flatten() {
                    h.word(*w);
                }
            }
            None => h.word(0),
        }
        match &g.pass {
            Some(p) => {
                h.word(1);
                for w in [
                    p.target,
                    p.size[0],
                    p.size[1],
                    p.flags,
                    p.clip_control,
                    p.raster,
                    p.offset_enable,
                    p.offset_constant,
                    p.offset_slope,
                    p.stencil_mode,
                    p.shadow_function,
                ] {
                    h.word(w);
                }
            }
            None => h.word(0),
        }
        h.word(g.remainder);
        let entries = scene.entries_of(g);
        h.word(entries.len() as u32);
        for e in entries {
            h.word(u32::from(e.slot));
            h.word(u32::from(e.record));
            owner(h, e.owner);
            h.word(e.model);
            let st = &e.stream;
            for w in [
                u32::from(st.section),
                u32::from(st.part),
                u32::from(st.vertex_class),
                st.first_index,
                st.index_count,
            ] {
                h.word(w);
            }
            h.word(st.topology as u32);
            match &e.pose {
                LightPose::World => h.word(0),
                LightPose::Placement(p) => h.word(0x1_0000 | u32::from(*p)),
                LightPose::Rows(_) => {
                    let rows = scene.pose_rows(e);
                    h.word(0x2_0000 | rows.len() as u32);
                    for r in rows {
                        h.floats(r);
                    }
                }
            }
            let b = &e.binding;
            for w in [
                b.shader,
                u32::from(b.selector),
                u32::from(b.variant),
                u32::from(b.implementation),
            ] {
                h.word(w);
            }
            // A plain entry hashes as it always has.
            if !e.state.plain() {
                h.word(
                    0x3_0000
                        | u32::from(e.state.aux_depth)
                        | u32::from(e.state.fade) << 1
                        | u32::from(e.state.shader_flag) << 2
                        | u32::from(e.state.structure) << 3
                        | u32::from(e.state.uncopied) << 4,
                );
            }
            if let Some(spans) = &e.subparts {
                h.word(0x4_0000 | spans.len() as u32);
                for s in spans {
                    h.word(s.start);
                    h.word(s.end);
                }
            }
        }
    }
}

fn owner(h: &mut Fnv, o: crate::layer::LayerOwner) {
    match o {
        crate::layer::LayerOwner::Cluster(c) => h.word(0x1_0000 | u32::from(c)),
        crate::layer::LayerOwner::Placement(c) => h.word(0x2_0000 | u32::from(c)),
        crate::layer::LayerOwner::Object(k) => {
            h.word(0x3_0000);
            h.word(k.0);
        }
    }
}

fn slice_rows<'a>(scene: &'a FrameScene, r: &std::ops::Range<u32>) -> &'a [crate::scene::Row] {
    scene
        .rows
        .get(r.start as usize..r.end as usize)
        .unwrap_or(&[])
}

fn lighting(h: &mut Fnv, l: Option<&Lighting>) {
    let Some(l) = l else {
        h.word(0);
        return;
    };
    h.word(1);
    for &w in &l.words {
        h.word(w);
    }
    match l.root {
        Some(r) => {
            h.word(1);
            h.word(r);
        }
        None => h.word(0),
    }
}

/// A layer draw's material inputs: the time's bits, then each given
/// input after its mask.
fn inputs(h: &mut Fnv, i: &crate::layer::LayerInputs) {
    match i.time {
        Some(t) => {
            let bits = t.to_bits();
            h.word(1);
            h.word(bits as u32);
            h.word((bits >> 32) as u32);
        }
        None => h.word(0),
    }
    for mask in [i.scalars_given, i.vectors_given] {
        h.word(mask as u32);
        h.word((mask >> 32) as u32);
    }
    for (n, &w) in i.scalars.iter().enumerate() {
        if i.scalars_given >> n & 1 != 0 {
            h.word(w);
        }
    }
    for (n, v) in i.vectors.iter().enumerate() {
        if i.vectors_given >> n & 1 != 0 {
            for &w in v {
                h.word(w);
            }
        }
    }
    h.word(u32::from(i.ints_given));
    for (n, &w) in i.ints.iter().enumerate() {
        if i.ints_given >> n & 1 != 0 {
            h.word(w);
        }
    }
    defaults(h, i.defaults.as_ref());
}

fn defaults(h: &mut Fnv, d: Option<&Defaults>) {
    let Some(d) = d else {
        h.word(0);
        return;
    };
    h.word(1);
    for w in d.vector.into_iter().chain(d.colour) {
        h.word(w);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::builder::{InstanceInput, SceneBuilder};
    use crate::node::NodeMatrix;
    use crate::object::ItemKey;
    use crate::scene::{InstanceKey, SceneId, Stamp, ViewKey, ViewKind};
    use crate::test_camera::camera;

    fn scene(frame: u64, x: f32) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId {
            map_epoch: frame,
            frame,
            tick: 7,
        });
        b.open_view(
            ViewKey {
                kind: ViewKind::Game,
                player: 0,
                view: 0,
            },
            camera(),
        )
        .unwrap();
        let nodes = [NodeMatrix {
            position: [x, 0.0, 0.0],
            ..NodeMatrix::IDENTITY
        }];
        let i = b
            .push_instance(InstanceInput {
                key: InstanceKey(9),
                definition: 1,
                model: 2,
                nodes: &nodes,
                sphere: ([0.0; 3], 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap();
        let key = ItemKey {
            record: 1,
            shader: 2,
            section: 0,
            part: 0,
            implementation: 1,
        };
        b.push_part(i, 3, key, 3, &[[1.0, 2.0, 3.0, 4.0]]).unwrap();
        b.seal(Stamp {
            published: Some(timeline::host_clock::Instant::now()),
            ticks_run: 1,
            ..Stamp::default()
        })
        .unwrap()
    }

    #[test]
    fn the_hash_follows_the_content_not_the_process() {
        assert_eq!(
            summary_hash(&scene(1, 0.0)),
            summary_hash(&scene(5, 0.0)),
            "epoch, frame and stamp do not count"
        );
        assert_ne!(
            summary_hash(&scene(1, 0.0)),
            summary_hash(&scene(1, 0.5)),
            "a node moved"
        );
        assert_ne!(
            summary_hash(&scene(1, 0.0)),
            summary_hash(&scene(1, -0.0)),
            "floats by their bits"
        );
    }

    #[test]
    fn a_lights_steps_count_in_the_hash() {
        use crate::light::{LightStep, LightTarget, SceneLight};
        let with = |stencil| {
            let mut s = (*scene(1, 0.0)).clone();
            s.light_steps.push(LightStep {
                layer: 12,
                stencil,
                target: LightTarget::View,
                draws: true,
            });
            s.lights.push(SceneLight {
                handle: 4,
                definition: 5,
                flags: 0,
                definition_flags: 0,
                additional_casters: false,
                steps: 0..1,
                guest_selected: true,
                ..Default::default()
            });
            s.views[0].lights = 0..1;
            summary_hash(&s)
        };
        assert_ne!(with(Some(0)), summary_hash(&scene(1, 0.0)), "a light");
        assert_ne!(with(Some(0)), with(None), "its stencil change");
    }

    #[test]
    fn a_layer_draws_material_inputs_count_in_the_hash() {
        use crate::layer::{LayerInputs, LayerPass};
        let with = |inputs: LayerInputs| {
            let mut s = (*scene(1, 0.0)).clone();
            s.layer_passes.push(LayerPass {
                layer: 5,
                stencil_off: false,
                texaccum: false,
                items: 0..0,
                remainder: 0,
                inputs,
            });
            s.views[0].layers = 0..1;
            summary_hash(&s)
        };
        let none = with(LayerInputs::default());
        assert_ne!(
            with(LayerInputs {
                time: Some(1.5),
                ..LayerInputs::default()
            }),
            none,
            "the render time"
        );
        let mut given = LayerInputs::default();
        given.set_scalar(12, 1.0f32.to_bits());
        assert_ne!(with(given), none, "a given scalar");
        let mut hidden = LayerInputs::default();
        hidden.scalars[12] = 1.0f32.to_bits();
        assert_eq!(with(hidden), none, "a word not given does not count");
    }

    #[test]
    fn a_lights_groups_and_an_object_shadows_count_in_the_hash() {
        use crate::layer::LayerOwner;
        use crate::light::SceneLight;
        use crate::light_group::{GroupSite, LightBinding, LightEntry, LightStream, Topology};
        let entry = LightEntry {
            slot: 1,
            record: 2,
            owner: LayerOwner::Cluster(3),
            model: u32::MAX,
            stream: LightStream {
                section: 3,
                part: 0,
                vertex_class: 0,
                first_index: 0,
                index_count: 6,
                topology: Topology::List,
            },
            pose: LightPose::World,
            binding: LightBinding {
                shader: 4,
                selector: 0,
                variant: 0,
                implementation: 2,
            },
            state: Default::default(),
            subparts: None,
        };
        let group = |light, site| LightGroup {
            light,
            layer: 10,
            site,
            projection: None,
            pass: None,
            entries: 0..1,
            remainder: 0,
        };
        let base = || {
            let mut s = (*scene(1, 0.0)).clone();
            s.lights.push(SceneLight {
                handle: 4,
                definition: 5,
                flags: 4,
                definition_flags: 0,
                additional_casters: false,
                steps: 0..0,
                ..Default::default()
            });
            s.views[0].lights = 0..1;
            s.light_entries.push(entry.clone());
            s
        };
        let plain = summary_hash(&base());
        let mut lit = base();
        lit.light_groups.push(group(0, GroupSite::Light));
        let lit_hash = summary_hash(&lit);
        assert_ne!(lit_hash, plain, "a group");
        lit.light_entries[0].binding.implementation = 3;
        assert_ne!(summary_hash(&lit), lit_hash, "its entry's binding");
        lit.light_entries[0].binding.implementation = 2;
        lit.light_groups[0].projection = Some([[1; 4]; crate::light_group::PROJECTION_ROWS]);
        assert_ne!(summary_hash(&lit), lit_hash, "its projection");
        let pass_hash = summary_hash(&lit);
        lit.light_groups[0].pass = Some(crate::light_group::ShadowPass {
            target: 9,
            size: [512, 512],
            flags: 4,
            clip_control: 1,
            raster: 2,
            offset_enable: 3,
            offset_constant: 4,
            offset_slope: 5,
            stencil_mode: 6,
            shadow_function: 7,
        });
        assert_ne!(
            summary_hash(&lit),
            pass_hash,
            "its shadow target and raster state"
        );
        let mut shadowed = base();
        shadowed
            .object_shadows
            .push(crate::light_group::ObjectShadow {
                view: 0,
                identity: [1, 2],
                groups: 0..1,
                creature: false,
                weight_bits: None,
                filter: None,
            });
        shadowed
            .shadow_groups
            .push(group(0, GroupSite::ObjectShadow));
        let shadow_hash = summary_hash(&shadowed);
        assert_ne!(shadow_hash, plain, "an object shadow");
        assert_ne!(shadow_hash, lit_hash, "not the light's group");
        shadowed.object_shadows[0].identity = [1, 3];
        assert_ne!(summary_hash(&shadowed), shadow_hash, "its identity");
        shadowed.object_shadows[0].identity = [1, 2];
        shadowed.object_shadows[0].creature = true;
        assert_ne!(summary_hash(&shadowed), shadow_hash, "the creature branch");
        shadowed.object_shadows[0].creature = false;
        shadowed.object_shadows[0].weight_bits = Some(0);
        assert_ne!(
            summary_hash(&shadowed),
            shadow_hash,
            "a weight of zero is not no weight"
        );
        let weight_hash = summary_hash(&shadowed);
        shadowed.object_shadows[0].filter = Some(crate::ShadowFilter {
            draws: vec![crate::ShadowFilterDraw {
                source: 10,
                dest: 11,
                spread: 1,
            }],
            copy: Some((11, 10)),
            combiner: [2; crate::SHADOW_COMBINER_WORDS],
            signs: [3, 4],
            size: [128, 128],
        });
        assert_ne!(summary_hash(&shadowed), weight_hash, "its filter");
    }
}
