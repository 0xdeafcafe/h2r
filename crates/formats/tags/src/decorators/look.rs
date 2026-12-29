//! What a decorator set (`DECR`) lays, read from the block trees of the
//! set, its shaders and their bitmaps ([`read_look`]), or from a map's
//! metadata as it is ([`read_look_at`]).
use std::collections::HashSet;

use map::build::{Block, FixupKind};
use map::{FourCC, TagId};

use super::{ClassLook, PlantKind, PlantSprite, SetLook, VariantLook, bad};
use crate::Result;
use crate::bytes::{f32_at, i16_at, u32_at};

/// `DECR`: the shaders its variants name, and its classes.
const SHADERS: u32 = 0;
const SHADER: usize = 8;
const CLASSES: u32 = 0x10;
const CLASS: usize = 0x14;
const VARIANTS: u32 = 0xc;
const VARIANT: usize = 0x28;
/// `bitm`: its sequences, a sequence's sprites, and its images.
const SEQUENCES: u32 = 0x3c;
const SEQUENCE: usize = 0x3c;
const SPRITES: u32 = 0x34;
const SPRITE: usize = 0x20;
const IMAGES: u32 = 0x44;
const IMAGE: usize = 0x74;

/// The elements of the array at `at` of the element of `block` that starts
/// at `from`, and the block they are in.
fn array<'a>(block: &'a Block, from: usize, at: u32, stride: usize) -> Result<(usize, &'a Block)> {
    static NONE: Block = Block {
        bytes: Vec::new(),
        align: 4,
        fixups: Vec::new(),
        share: None,
        phase: 0,
        sort_by_string_id: None,
    };
    let field = from as u32 + at;
    match block.fixups.iter().find(|f| f.offset == field) {
        Some(f) => match &f.kind {
            FixupKind::Block { count, child } if child.bytes.len() >= *count as usize * stride => {
                Ok((*count as usize, child))
            }
            _ => bad("a decorator set's tags have an array that is cut short"),
        },
        None => Ok((0, &NONE)),
    }
}

/// What may be a tag in a tree, a block's own before those of its arrays:
/// its references, and each word of its bytes, since the tree of a
/// decomposed map's own tag keeps its datums there.
fn names(block: &Block, out: &mut Vec<TagId>) {
    let mut fixups: Vec<_> = block.fixups.iter().collect();
    fixups.sort_by_key(|f| f.offset);
    let own = fixups.iter().filter_map(|f| match f.kind {
        FixupKind::TagRef(id) | FixupKind::TagId(id) => Some((f.offset, id)),
        _ => None,
    });
    let words = block.bytes.chunks_exact(4).enumerate();
    let words = words.map(|(i, w)| (i as u32 * 4, TagId(u32_at(w, 0))));
    let mut found: Vec<_> = own.chain(words).filter(|(_, id)| id.0 != 0 && *id != TagId::NULL).collect();
    found.sort_by_key(|(at, _)| *at);
    out.extend(found.into_iter().map(|(_, id)| id));
    for f in fixups {
        if let FixupKind::Block { child, .. } = &f.kind {
            names(child, out);
        }
    }
}

/// The sprites of each sequence of a bitmap.
fn sheet(bitmap: &Block) -> Result<Vec<Vec<PlantSprite>>> {
    let (images, image) = array(bitmap, 0, IMAGES, IMAGE)?;
    let (count, sequences) = array(bitmap, 0, SEQUENCES, SEQUENCE)?;
    (0..count)
        .map(|s| {
            let (n, sprites) = array(sequences, s * SEQUENCE, SPRITES, SPRITE)?;
            (0..n)
                .map(|i| {
                    let b = &sprites.bytes[i * SPRITE..(i + 1) * SPRITE];
                    let of = usize::try_from(i16_at(b, 0)).unwrap_or(usize::MAX);
                    if of >= images {
                        return bad("a decorator's sprite is of no image");
                    }
                    let size = |at| f32::from(i16_at(&image.bytes, of * IMAGE + at));
                    Ok(PlantSprite {
                        rect: std::array::from_fn(|k| f32_at(b, 8 + k * 4)),
                        registration: [f32_at(b, 0x18), f32_at(b, 0x1c)],
                        pixels: [size(4), size(6)],
                    })
                })
                .collect()
        })
        .collect()
}

/// Read what the set `set` lays. `tree` gives the block tree of a shader or
/// a bitmap by its datum, and `None` for anything else, a word that is no
/// tag's datum among them.
///
/// A variant shows the sprites of its own sequence in the first bitmap of
/// its shader that has any.
pub fn read_look(
    set: &Block,
    tree: &mut dyn FnMut(TagId) -> Result<Option<Block>>,
) -> Result<SetLook> {
    let (count, shaders) = array(set, 0, SHADERS, SHADER)?;
    let mut sheets = Vec::with_capacity(count);
    for i in 0..count {
        let mut found = Vec::new();
        if let Some(shader) = shaders.tag_at((i * SHADER) as u32)
            && let Some(shader) = tree(shader)?
        {
            let mut named = Vec::new();
            names(&shader, &mut named);
            let mut asked = HashSet::new();
            for id in named.into_iter().filter(|id| asked.insert(*id)) {
                let Some(bitmap) = tree(id)? else { continue };
                if bitmap.bytes.len() < IMAGES as usize + 8 {
                    continue;
                }
                found = sheet(&bitmap)?;
                if found.iter().any(|s| !s.is_empty()) {
                    break;
                }
            }
        }
        sheets.push(found);
    }
    let (count, classes) = array(set, 0, CLASSES, CLASS)?;
    let classes = (0..count)
        .map(|c| {
            let at = c * CLASS;
            let (n, variants) = array(classes, at, VARIANTS, VARIANT)?;
            let kind = PlantKind::of(classes.bytes[at + 4]);
            let variants = (0..n).map(|v| {
                let b = &variants.bytes[v * VARIANT..(v + 1) * VARIANT];
                let of = |n: u8| usize::try_from(n as i8).ok();
                let sprites = of(b[4])
                    .and_then(|s| sheets.get(s))
                    .zip(of(b[0xa]))
                    .and_then(|(sheet, sequence)| sheet.get(sequence));
                VariantLook {
                    flags: b[8],
                    weight: b[0xb] as i8,
                    size: [f32_at(b, 0xc), f32_at(b, 0x10)],
                    tints: [u32_at(b, 0x14), u32_at(b, 0x18)],
                    takes: [f32_at(b, 0x1c), f32_at(b, 0x20)],
                    sprites: match kind {
                        PlantKind::Model => Vec::new(),
                        _ => sprites.cloned().unwrap_or_default(),
                    },
                }
            });
            Ok(ClassLook {
                kind,
                variants: variants.collect(),
            })
        })
        .collect::<Result<_>>()?;
    Ok(SetLook { classes })
}

/// The arrays of a tag's element that a look reads: where each is, its
/// stride and those of its own elements.
struct Arrays(&'static [(u32, usize, Arrays)]);

const LEAF: Arrays = Arrays(&[]);
const SET_ROOT: usize = 0x6c;
const SET_ARRAYS: Arrays = Arrays(&[
    (SHADERS, SHADER, LEAF),
    (CLASSES, CLASS, Arrays(&[(VARIANTS, VARIANT, LEAF)])),
]);
const BITMAP_ROOT: usize = 0x4c;
const BITMAP_ARRAYS: Arrays = Arrays(&[
    (SEQUENCES, SEQUENCE, Arrays(&[(SPRITES, SPRITE, LEAF)])),
    (IMAGES, IMAGE, LEAF),
]);
/// `shad`: its properties, whose bitmaps come before the drawn ones, and
/// its compiled element's bitmap parameters.
const SHADER_ROOT: usize = 0x54;
const SHADER_ARRAYS: Arrays = Arrays(&[
    (0xc, 0x50, LEAF),
    (0x20, 0x7c, Arrays(&[(4, 0xc, LEAF)])),
]);

/// A map's metadata by address; `None` past it.
pub type MetadataBytes<'a> = dyn Fn(u32, usize) -> Option<Vec<u8>> + 'a;

/// `count` elements of `stride` bytes at `address`, with the arrays
/// `arrays` names in each.
fn elements(
    bytes: &MetadataBytes<'_>,
    address: u32,
    count: usize,
    stride: usize,
    arrays: &Arrays,
) -> Result<Block> {
    const SHORT: crate::Error =
        crate::Error::Invalid("a decorator set's tags have an array that is cut short");
    let size = count.checked_mul(stride).ok_or(SHORT)?;
    let mut out = Block::new(bytes(address, size).ok_or(SHORT)?);
    for from in (0..count).map(|i| i * stride) {
        for (field, stride, arrays) in arrays.0 {
            let at = from + *field as usize;
            let (count, address) = (u32_at(&out.bytes, at), u32_at(&out.bytes, at + 4));
            if count == 0 {
                continue;
            }
            let child = elements(bytes, address, count as usize, *stride, arrays)?;
            out.block(at as u32, count, child);
        }
    }
    Ok(out)
}

/// What the set at `address` lays, from a map's own metadata: as
/// [`read_look`] with no layout of the tags needed. `tag` gives a tag's
/// group and address by its datum.
pub fn read_look_at(
    address: u32,
    bytes: &MetadataBytes<'_>,
    tag: &dyn Fn(TagId) -> Option<(FourCC, u32)>,
) -> Result<SetLook> {
    let set = elements(bytes, address, 1, SET_ROOT, &SET_ARRAYS)?;
    read_look(&set, &mut |id| {
        let (root, arrays, address) = match tag(id) {
            Some((FourCC(group), address)) if group == *b"shad" => {
                (SHADER_ROOT, &SHADER_ARRAYS, address)
            }
            Some((FourCC(group), address)) if group == *b"bitm" => {
                (BITMAP_ROOT, &BITMAP_ARRAYS, address)
            }
            _ => return Ok(None),
        };
        elements(bytes, address, 1, root, arrays).map(Some)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADER_ID: TagId = TagId(0xe100_0001);
    const PLAIN: TagId = TagId(0xe100_0002);
    const LEAVES: TagId = TagId(0xe100_0003);

    fn put(b: &mut Block, at: usize, bytes: &[u8]) {
        b.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A bitmap of one 64 by 32 image and `sequences` of sprites, each a
    /// left edge.
    fn bitmap(sequences: &[&[f32]]) -> Block {
        let mut image = Block::zeroed(IMAGE);
        put(&mut image, 4, &[64, 0, 32, 0]);
        let mut list = Block::zeroed(sequences.len() * SEQUENCE);
        for (i, lefts) in sequences.iter().enumerate() {
            let mut sprites = Block::zeroed(lefts.len() * SPRITE);
            for (k, left) in lefts.iter().enumerate() {
                sprites.put_f32(k * SPRITE + 8, *left);
                sprites.put_f32(k * SPRITE + 0x18, 0.25);
            }
            if !lefts.is_empty() {
                list.block((i * SEQUENCE) as u32 + SPRITES, lefts.len() as u32, sprites);
            }
        }
        let mut out = Block::zeroed(0x4c);
        out.block(IMAGES, 1, image);
        if !sequences.is_empty() {
            out.block(SEQUENCES, sequences.len() as u32, list);
        }
        out
    }

    fn set() -> Block {
        let mut shaders = Block::zeroed(SHADER);
        shaders.tag_ref(0, SHADER_ID);
        let mut variants = Block::zeroed(2 * VARIANT);
        put(&mut variants, 8, &[1, 0, 1, 3]);
        variants.put_f32(0xc, 0.5);
        variants.put_f32(0x10, 1.5);
        variants.put_u32(0x18, 0x0011_2233);
        variants.put_f32(0x1c, 0.75);
        // The second names no shader.
        put(&mut variants, VARIANT + 4, &[0xff]);
        let mut classes = Block::zeroed(2 * CLASS);
        put(&mut classes, 4, &[4]);
        classes.block(VARIANTS, 2, variants.clone());
        classes.block(CLASS as u32 + VARIANTS, 2, variants);
        let mut out = Block::zeroed(0x6c);
        out.block(SHADERS, 1, shaders).block(CLASSES, 2, classes);
        out
    }

    fn tree(id: TagId) -> Result<Option<Block>> {
        Ok(match id {
            SHADER_ID => {
                let mut stage = Block::zeroed(8);
                stage.tag_ref(0, LEAVES);
                let mut out = Block::zeroed(0x20);
                out.block(0, 1, stage).tag_ref(8, PLAIN);
                Some(out)
            }
            PLAIN => Some(bitmap(&[])),
            LEAVES => Some(bitmap(&[&[0.0], &[0.25, 0.5]])),
            _ => None,
        })
    }

    #[test]
    fn a_set_shows_the_sprites_of_the_first_sheet_its_shader_has() {
        let look = read_look(&set(), &mut tree).unwrap();
        let [grass, model] = look.classes.as_slice() else {
            panic!("{look:?}")
        };
        assert_eq!((grass.kind, model.kind), (PlantKind::Standing, PlantKind::Model));
        let v = &grass.variants[0];
        assert_eq!((v.flags, v.weight, v.size), (1, 3, [0.5, 1.5]));
        assert_eq!((v.tints, v.takes), ([0, 0x0011_2233], [0.75, 0.0]));
        let lefts: Vec<_> = v.sprites.iter().map(|s| s.rect[0]).collect();
        assert_eq!(lefts, [0.25, 0.5], "the variant's own sequence");
        assert_eq!(v.sprites[0].pixels, [64.0, 32.0]);
        assert_eq!(v.sprites[0].registration, [0.25, 0.0]);
        assert!(grass.variants[1].sprites.is_empty(), "it names no shader");
        assert!(model.variants[0].sprites.is_empty(), "a model has no picture");
    }

    /// `block` as a decomposed map's own tag has it: its references are
    /// datums in its bytes.
    fn plain(mut block: Block) -> Block {
        for f in std::mem::take(&mut block.fixups) {
            match f.kind {
                FixupKind::TagRef(id) => {
                    block.put_u32(f.offset as usize + 4, id.0);
                }
                FixupKind::Block { count, child } => {
                    block.block(f.offset, count, plain(child));
                }
                _ => panic!("no other in these"),
            }
        }
        block
    }

    #[test]
    fn references_kept_as_datums_are_followed_too() {
        let mut datums = |id| Ok(tree(id)?.map(plain));
        let look = read_look(&plain(set()), &mut datums).unwrap();
        assert_eq!(look, read_look(&set(), &mut tree).unwrap());
    }

    /// `block` as a tag laid from the tag tree has it: a reference is a
    /// fixup of its datum, over bytes that hold its number in the stored
    /// tag.
    fn stored(mut block: Block) -> Block {
        for f in std::mem::take(&mut block.fixups) {
            match f.kind {
                FixupKind::TagRef(id) => {
                    block.put_u32(f.offset as usize + 4, 1).tag_id(f.offset + 4, id);
                }
                FixupKind::Block { count, child } => {
                    block.block(f.offset, count, stored(child));
                }
                _ => panic!("no other in these"),
            }
        }
        block
    }

    #[test]
    fn a_set_brought_from_another_map_shows_its_sprites() {
        let mut brought = |id| Ok(tree(id)?.map(stored));
        let look = read_look(&stored(set()), &mut brought).unwrap();
        assert_eq!(look, read_look(&set(), &mut tree).unwrap());
        assert_eq!(look.classes[0].variants[0].sprites.len(), 2);
    }

    /// `block` and its arrays in `out`, as a map has them.
    fn lay(block: &Block, out: &mut Vec<u8>) -> u32 {
        const BASE: u32 = 0x8000_0000;
        let at = out.len();
        out.extend_from_slice(&block.bytes);
        for f in &block.fixups {
            let field = at + f.offset as usize;
            let (first, second) = match &f.kind {
                FixupKind::Block { count, child } => (*count, lay(child, out)),
                FixupKind::TagRef(id) => (0, id.0),
                other => panic!("{other:?}"),
            };
            out[field..field + 4].copy_from_slice(&first.to_le_bytes());
            out[field + 4..field + 8].copy_from_slice(&second.to_le_bytes());
        }
        BASE + at as u32
    }

    #[test]
    fn a_look_read_from_a_maps_metadata_is_the_one_its_trees_give() {
        // The shader as the disc has it: its sheet is among its bitmap
        // parameters, after a picture with no sprites in its properties.
        let mut properties = Block::zeroed(0x50);
        properties.put_u32(4, PLAIN.0);
        let mut parameters = Block::zeroed(0xc);
        parameters.put_u32(0, LEAVES.0);
        let mut compiled = Block::zeroed(0x7c);
        compiled.block(4, 1, parameters);
        let mut shader = Block::zeroed(SHADER_ROOT);
        shader.block(0xc, 1, properties).block(0x20, 1, compiled);

        let mut image = Vec::new();
        let of = [(SHADER_ID, *b"shad", shader)]
            .into_iter()
            .chain([PLAIN, LEAVES].map(|id| (id, *b"bitm", tree(id).unwrap().unwrap())))
            .map(|(id, group, block)| (id, (FourCC(group), lay(&block, &mut image))))
            .collect::<Vec<_>>();
        let at = lay(&set(), &mut image);
        let bytes = |a: u32, n: usize| {
            let from = a.checked_sub(0x8000_0000)? as usize;
            image.get(from..from + n).map(<[u8]>::to_vec)
        };
        let tag = |id: TagId| of.iter().find(|(i, _)| *i == id).map(|(_, at)| *at);
        let look = read_look_at(at, &bytes, &tag).unwrap();
        assert_eq!(look, read_look(&set(), &mut tree).unwrap());
        assert_eq!(look.classes[0].variants[0].sprites.len(), 2);
        // An array that does not read is refused.
        let short = |a: u32, n: usize| bytes(a, n).filter(|_| n != 2 * CLASS);
        assert!(read_look_at(at, &short, &tag).is_err());
    }

    #[test]
    fn a_set_cut_short_or_with_a_sprite_of_no_image_is_refused() {
        let mut short = set();
        let FixupKind::Block { count, .. } = &mut short.fixups[1].kind else {
            panic!()
        };
        *count = 3;
        assert!(read_look(&short, &mut tree).is_err());
        let mut lost = |id: TagId| -> Result<Option<Block>> {
            Ok(tree(id)?.map(|mut b| {
                if id == LEAVES {
                    b.fixups.retain(|f| f.offset != IMAGES);
                }
                b
            }))
        };
        assert!(read_look(&set(), &mut lost).is_err());
    }
}
