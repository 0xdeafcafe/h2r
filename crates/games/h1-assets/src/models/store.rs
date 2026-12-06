//! Render models and animation graphs into the tag store
//! (docs/games/h1/asset-store.md, "Assets into the store").

use h1_map::Tag;
use h1_store::Refs;
use tags::repo::TagKey;

use crate::models::{
    Converted, graph_from_map_with, h1, jmad, mode, short_name, sounds, tag_address,
};
use crate::store::{Ctx, Result, Stored, datum, shader_key};

/// Converts the `mode` `tag` and puts it as `halo1\<path>.mode`, each
/// material naming the `halo1\<shader path>.shad` of its Halo 1 shader.
///
/// `sky` is the model of a sky ([`crate::sky::store::SkyUse`]): drawn as
/// strips, with the edge-on triangles dropped. `native` are the shader
/// group codes stored as they are: a material whose shader is of one names
/// `halo1\<shader path>.<its group>` ([`shader_key`]). `markers` are what
/// the objects showing the model add to it (a vehicle's powered mass
/// points, `h1_objects::convert::vehicle_model_markers`), each kept unless
/// the model has a marker of its name ([`h1::Model::add_markers`]).
///
/// `digit` gives the key a shader entry names instead of its shader's own,
/// having put that tag: a counter digit, which draws one digit of a
/// number by the entry's permutation (`h1_convert::shad::counter_to_store`);
/// `None` keeps the shader's key.
pub fn model_to_store(
    ctx: &mut Ctx<'_>,
    tag: &Tag,
    sky: bool,
    native: &[[u8; 4]],
    markers: &[h1::Marker],
    digit: &mut dyn FnMut(&mut Ctx<'_>, &h1::ShaderRef) -> Result<Option<TagKey>>,
) -> Result<Stored> {
    let key = ctx.key(tag, b"mode")?;
    let at = tag_address(ctx.map, tag, b"mode").map_err(|e| ctx.fail(tag, e))?;
    let mut model = h1::Model::read(ctx.map, at).map_err(|e| ctx.fail(tag, e))?;
    model.add_markers(markers);
    let mut refs = Refs::new();
    let mut shaders = Vec::new();
    for s in &model.shaders {
        let k = match digit(ctx, s)? {
            Some(k) => Some(k),
            None => shader_key(ctx, tag, s.tag, native)?,
        };
        shaders.push(datum(&mut refs, k.as_ref()));
    }
    let opts = mode::ModelOptions {
        shaders,
        strips: sky,
    };
    if sky {
        crate::sky::convert::drop_edge_on(&mut model);
    }
    let converted: Converted = mode::convert_model(&model, short_name(&tag.name), &opts)
        .map_err(|e| ctx.fail(tag, e))?;
    ctx.put_converted(tag, key, &converted, &refs, None)
}

/// Converts the `antr` `tag` and puts it as `halo1\<path>.jmad`.
///
/// A graph with no node block of its own (a vehicle's or scenery's) takes
/// its skeleton from the object's `model`; without one it is a named
/// error, and the object's own entry (slice 4) passes it. The graph's role
/// (campaign player, player, sentinel, biped) is read from the source map.
pub fn graph_to_store(
    ctx: &mut Ctx<'_>,
    tag: &Tag,
    model: Option<&Tag>,
    opts: &jmad::GraphOptions,
) -> Result<Stored> {
    let key = ctx.key(tag, b"jmad")?;
    let mut refs = Refs::new();
    let mut opts = opts.clone();
    if let Some(parent) = crate::models::graph_parent(ctx.map, tag).map_err(|e| ctx.fail(tag, e))? {
        let (_, report, _) =
            graph_from_map_with(ctx.map, &parent, None, &jmad::GraphOptions::default())
                .map_err(|e| ctx.fail(&parent, e))?;
        let parent_key = ctx.key(&parent, b"jmad")?;
        opts.parents.push(jmad::Parent {
            id: refs.id(&parent_key),
            report,
        });
    }
    let (_, _, mut converted) =
        graph_from_map_with(ctx.map, tag, model, &opts).map_err(|e| ctx.fail(tag, e))?;
    add_graph_sounds(ctx, tag, &mut refs, &mut converted.root)?;
    ctx.put_converted(tag, key, &converted, &refs, None)
}

/// The sounds the Halo 1 graph `tag` plays from its animations (the
/// first-person reloads, readies and melees, a biped's body falls), written
/// into its converted `root` as Halo 2 sound events
/// ([`crate::models::sounds`]). Each sound is named by its `halo1\` key,
/// which the asset stage stores from the same map; a reference to a tag
/// that is not a `snd!` is an error naming it.
fn add_graph_sounds(
    ctx: &Ctx<'_>,
    tag: &Tag,
    refs: &mut Refs,
    root: &mut map::build::Block,
) -> Result<()> {
    let sounds = sounds::read(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    if sounds.events.is_empty() {
        return Ok(());
    }
    let mut targets = Vec::with_capacity(sounds.refs.len());
    for r in &sounds.refs {
        let Some(id) = r else {
            targets.push(None);
            continue;
        };
        let s = ctx.map.tag(*id).map_err(|e| ctx.fail(tag, e))?;
        if s.group != h1_map::Group::new(b"snd!") {
            return Err(ctx.fail(
                tag,
                format!("sound reference names {} {}, not a snd!", s.group, s.name),
            ));
        }
        targets.push(Some(refs.id(&ctx.key_of(&s.name, b"snd!", tag)?)));
    }
    sounds::add_sound_events(root, &sounds, &targets).map_err(|e| ctx.fail(tag, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_map::testing::{BASE, SCNR_ID, Spec, build_with_extra_tags, put};
    use h1_map::{Group, H1Map};
    use h1_store::{LevelKind, Source, SourceKind, Store};
    use map::build::{Block, FixupKind};

    /// An invented map with a graph whose one animation (4 frames) plays
    /// its one sound reference at frame 2, and that sound.
    fn graph_with_a_sound() -> H1Map {
        let spec = |group: &'static [u8; 4], name: &'static str, len: usize| Spec {
            group,
            parent: None,
            name,
            data: Some(vec![0; len]),
        };
        let mut fixture = build_with_extra_tags(
            &Default::default(),
            vec![
                spec(
                    b"antr",
                    "weapons\\pistol\\fp\\fp",
                    h1::ANTR_HEADER + sounds::H1_SOUND_REF_LEN + 0xb4,
                ),
                spec(b"snd!", "sound\\sfx\\weapons\\pistol_reload", 0xa4),
            ],
        );
        let slot = fixture.data_at.len() - 2;
        let graph = fixture.data_at[slot].unwrap();
        let address = |off: usize| BASE + (off - h1_map::HEADER_LEN) as u32;
        let sref = graph + h1::ANTR_HEADER;
        let anim = sref + sounds::H1_SOUND_REF_LEN;
        let f = &mut fixture.file;
        put(f, graph + sounds::H1_SOUND_REFS, 1);
        put(f, graph + sounds::H1_SOUND_REFS + 4, address(sref));
        put(f, graph + 0x74, 1);
        put(f, graph + 0x78, address(anim));
        put(f, sref, Group::new(b"snd!").0);
        put(f, sref + 12, SCNR_ID + slot as u32 + 1);
        f[anim + 0x22..anim + 0x24].copy_from_slice(&4i16.to_le_bytes());
        f[anim + 0x3c..anim + 0x3e].copy_from_slice(&0i16.to_le_bytes());
        f[anim + 0x3e..anim + 0x40].copy_from_slice(&2i16.to_le_bytes());
        H1Map::from_decompressed(fixture.file).unwrap()
    }

    /// A graph converted for the store keeps the sounds its animations
    /// play: the reference names the sound's `halo1\` key, and the
    /// animation's event plays it at Halo 1's frame. Without them every
    /// stored first-person reload, ready and melee was silent.
    #[test]
    fn a_stored_graph_keeps_its_animation_sounds() {
        let map = graph_with_a_sound();
        let tag = map
            .tags()
            .iter()
            .find(|t| t.group == Group::new(b"antr"))
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let src = Source {
            kind: SourceKind::Disc,
            stem: "synth".into(),
            level: LevelKind::Multiplayer,
            file: None,
        };
        let ctx = Ctx {
            store: &mut store,
            source: &src,
            map: &map,
        };
        let mut root = Block::zeroed(0xbc);
        root.block(sounds::H2_ANIMATIONS, 1, Block::zeroed(0x6c));
        let mut refs = Refs::new();
        add_graph_sounds(&ctx, tag, &mut refs, &mut root).unwrap();

        let key = h1_store::key::key(map::FourCC(*b"snd!"), "sound\\sfx\\weapons\\pistol_reload")
            .unwrap();
        assert_eq!(key.path, "halo1\\sound\\sfx\\weapons\\pistol_reload");
        let id = refs.id(&key);
        let block_at = |b: &Block, at: u32| {
            b.fixups.iter().find_map(|f| match &f.kind {
                FixupKind::Block { count, child } if f.offset == at => Some((*count, child.clone())),
                _ => None,
            })
        };
        let (count, list) = block_at(&root, sounds::H2_SOUND_REFS).expect("the sound references");
        assert_eq!(count, 1);
        assert_eq!(list.fixups[0].kind, FixupKind::TagRef(id));
        let (_, anims) = block_at(&root, sounds::H2_ANIMATIONS).unwrap();
        let (_, event) = block_at(&anims, sounds::H2_SOUND_EVENTS).expect("the animation's sound event");
        assert_eq!(event.bytes, [0, 0, 2, 0, 0, 0, 0, 0]);
    }
}
