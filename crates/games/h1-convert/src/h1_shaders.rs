//! Halo 1's shader tags into the store as they are (docs/engine/native-render/h1-shaders.md,
//! "Halo 1 shader tags in the store").
//!
//! A shader of one of the nine groups ([`Group`]) that is in [`NATIVE_GROUPS`]
//! is stored under `halo1\<path>.<h1 group>`: Halo 1's bytes, laid out by
//! `h1_contract::shaders`, field for field. Each bitmap, lens flare and
//! extra-layer shader it names is a `halo1\` key of its own entry. Two
//! things change and nothing else:
//!
//! 1. **Origin bit.** A `soso` from an Xbox map gets the "multipurpose map
//!    uses Xbox channel order" flag
//!    ([`h1_contract::shaders::model::XBOX_CHANNEL_ORDER`]); a Custom Edition
//!    tag keeps its own.
//! 2. **Type word.** `+0x24` is zeroed: it differs between Xbox and PC and
//!    nothing reads it. The tag group is the family switch.
//!
//! Name addresses and lengths of the references go to zero (a stored tag
//! names its targets by key) and block addresses are the build's.
//!
//! **Adding a family.** A family slice's whole converter-side step is to
//! put its group in [`NATIVE_GROUPS`]. Everything that names a shader by
//! key reads it: [`crate::store::h2_group_in`] (the group of a stored tag,
//! and so [`crate::store::to_store`]'s dispatch and its error key),
//! `h1_assets::store::shader_key` (a model's materials), the structure
//! plan ([`crate::textures::plan`] and [`crate::textures::Retexture::install`])
//! and the scenario's script references (`h1_campaign`).

use std::collections::HashSet;

use h1_assets::store::{Ctx, Result as StoreResult, Stored};
use h1_contract::shaders::{
    self as shaders, BlockField, BlockShape, Group, Origin, REF_LEN, Ref, Slot, TYPE_WORD, model,
};
use h1_map::{H1Map, Tag, Version};
use h1_store::{Built, Refs};
use map::TagId;
use map::build::{Block, FixupKind};

/// The groups whose shaders are stored as they are, and that model and
/// structure materials name by that key. Each family slice adds its group
/// here and deletes its group's old conversion: `spla` so far.
pub const NATIVE_GROUPS: &[Group] = &[Group::Plasma];

/// Whether `code` is a group in `native`.
pub fn is_native_in(native: &[Group], code: &[u8; 4]) -> bool {
    Group::from_code(code).is_some_and(|g| native.contains(&g))
}

/// Whether `code` is one of [`NATIVE_GROUPS`].
pub fn is_native(code: &[u8; 4]) -> bool {
    is_native_in(NATIVE_GROUPS, code)
}

/// The codes of `native`, for the entries that take codes (`h1-assets`
/// does not see this crate's groups).
pub fn codes(native: &[Group]) -> Vec<[u8; 4]> {
    native.iter().map(|g| g.code()).collect()
}

/// The origin of a map's tags.
pub fn origin(h1: &H1Map) -> Origin {
    match h1.version() {
        Version::Xbox => Origin::Xbox,
        Version::CustomEdition => Origin::Ce,
    }
}

/// The shader group of `tag`, `None` for any other tag.
pub fn group_of(tag: &Tag) -> Option<Group> {
    Group::from_code(&tag.group.0.to_be_bytes())
}

/// The elements of a block of `h1`, for the contract's readers
/// (`h1_contract::shaders::Resolve`).
pub fn resolver<'a>(h1: &'a H1Map) -> impl Fn(BlockField, usize) -> Option<&'a [u8]> + 'a {
    move |b, stride| {
        h1.block(
            h1_map::Block {
                count: b.count,
                address: b.address,
            },
            stride,
        )
        .ok()
    }
}

/// Gives the datum standing for the tag a reference names (its Halo 1 id
/// and the group the reference names).
pub type Target<'a> = dyn FnMut(h1_map::TagId, [u8; 4]) -> Result<TagId, String> + 'a;

/// The tag `tag` of `h1` as the as-is block tree: its root and every block
/// of its shape, the two changes made, each reference a `TagId` fixup the
/// `target` answers. A tag the contract's reader refuses is an error.
pub fn as_is(h1: &H1Map, tag: &Tag, target: &mut Target<'_>) -> Result<Block, String> {
    let group = group_of(tag).ok_or_else(|| format!("{} is not a shader group", tag.group))?;
    let d = h1.tag_data(tag).map_err(|e| e.to_string())?;
    shaders::check(group, d, &resolver(h1)).map_err(|e| e.to_string())?;
    let mut root = Block::new(d[..group.root_len()].to_vec());
    // The two changes.
    root.bytes[TYPE_WORD..TYPE_WORD + 2].fill(0);
    if group == Group::Model && origin(h1) == Origin::Xbox {
        let at = model::FLAGS;
        let flags = u16::from_le_bytes([root.bytes[at], root.bytes[at + 1]]) | model::XBOX_CHANNEL_ORDER;
        root.bytes[at..at + 2].copy_from_slice(&flags.to_le_bytes());
    }
    let shape = group.shape();
    lay(h1, &mut root, 0, shape.refs, shape.blocks, target)?;
    Ok(root)
}

/// Lays the element at `base` of `out` out: the references of `refs` become
/// fixups, and each block of `blocks` a child block of its elements.
fn lay(
    h1: &H1Map,
    out: &mut Block,
    base: usize,
    refs: &[Slot],
    blocks: &[BlockShape],
    target: &mut Target<'_>,
) -> Result<(), String> {
    for s in refs {
        let at = base + s.at;
        let r = Ref::read(&out.bytes, at).ok_or("a reference past its element")?;
        let id = u32::from_le_bytes(out.bytes[at + 12..at + 16].try_into().expect("4"));
        // The name's address and length are the map's.
        out.bytes[at + 4..at + 12].fill(0);
        if r.is_null() {
            out.bytes[at + 12..at + REF_LEN].fill(0xff);
        } else {
            let datum = target(h1_map::TagId(id), r.group)?;
            out.fixup(u32::try_from(at + 12).map_err(|e| e.to_string())?, FixupKind::TagId(datum));
        }
    }
    for b in blocks {
        let at = base + b.at;
        let field = BlockField::read(&out.bytes, at).ok_or("a block past its element")?;
        out.bytes[at..at + shaders::BLOCK_LEN].fill(0);
        if field.count == 0 {
            continue;
        }
        let elements = h1
            .block(
                h1_map::Block {
                    count: field.count,
                    address: field.address,
                },
                b.stride,
            )
            .map_err(|e| e.to_string())?;
        let mut child = Block::new(elements.to_vec());
        for i in 0..field.count as usize {
            lay(h1, &mut child, i * b.stride, b.refs, b.blocks, target)?;
        }
        out.fixup(
            u32::try_from(at).map_err(|e| e.to_string())?,
            FixupKind::Block {
                count: field.count,
                child,
            },
        );
    }
    Ok(())
}

/// Converts the shader `tag` of a group in [`NATIVE_GROUPS`] (or any of
/// the nine, when a caller asks) and puts it as `halo1\<path>.<group>`,
/// then the shaders its extra layers name, as they are too.
pub fn to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> StoreResult<Vec<Stored>> {
    let mut seen = HashSet::new();
    put_as_is(ctx, tag, &mut seen)
}

fn put_as_is(
    ctx: &mut Ctx<'_>,
    tag: &Tag,
    seen: &mut HashSet<h1_map::TagId>,
) -> StoreResult<Vec<Stored>> {
    if !seen.insert(tag.id) {
        return Ok(Vec::new());
    }
    let group = group_of(tag).ok_or_else(|| ctx.unhandled(tag))?;
    let key = ctx.key(tag, &group.code())?;
    let mut refs = Refs::new();
    let mut layers: Vec<Tag> = Vec::new();
    let block = {
        let view: &Ctx<'_> = ctx;
        let mut target = |id: h1_map::TagId, named: [u8; 4]| -> Result<TagId, String> {
            let t = view.map.tag(id).map_err(|e| e.to_string())?;
            let code = t.group.0.to_be_bytes();
            let ok = match &named {
                b"shdr" => Group::from_code(&code).is_some(),
                _ => named == code,
            };
            if !ok {
                return Err(format!("names {} as a `{}`", t.name, String::from_utf8_lossy(&named)));
            }
            let k = match &code {
                b"bitm" | b"lens" => view.key(t, &code),
                c if Group::from_code(c).is_some() => {
                    layers.push(t.clone());
                    view.key(t, c)
                }
                c => return Err(format!("names a `{}`", String::from_utf8_lossy(c))),
            }
            .map_err(|e| e.to_string())?;
            Ok(refs.id(&k))
        };
        as_is(ctx.map, tag, &mut target).map_err(|e| ctx.fail(tag, e))?
    };
    let built = Built::new(key, &block, &[], None, &refs, None).map_err(|e| ctx.fail(tag, e))?;
    let mut out = vec![ctx.put(&built)?];
    for layer in layers {
        out.extend(put_as_is(ctx, &layer, seen)?);
    }
    Ok(out)
}
