//! What a decorator set (`DECR`) lays, read from the block trees of the
//! set, its shaders and their bitmaps ([`read_look`]).
use std::collections::HashSet;

use map::TagId;
use map::build::{Block, FixupKind};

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
