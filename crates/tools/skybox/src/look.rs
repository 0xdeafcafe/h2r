//! What a sky part's shader draws it with: the pictures of its sky pass, how
//! each is laid on, and how the whole goes over what is behind.
//!
//! A shader (`shad`) gives values to a template (`stem`), whose sky pass
//! names which of the shader's pictures each texture stage takes
//! (docs/formats/tags/shader-instances.md). All 134 shaders the retail skies
//! use have one pass of the sky's layer. In 132 the pictures that are not
//! stand-ins are multiplied together, one has none, and one adds a picture to
//! the product of three.

use tags::defs::{Record, Val};
use tags::repo::{TagKey, TagSource};

use crate::Result;
use crate::record::{block, int, names, read};

/// The layer the game's sky is drawn in.
const LAYER: usize = 15;

/// A picture of the pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub picture: TagKey,
    /// What takes a place on the piece, `[u, v, 0, 1]`, to one on the
    /// picture.
    pub across: [f32; 4],
    pub down: [f32; 4],
}

impl Laid {
    pub fn place(&self, [u, v]: [f32; 2]) -> [f32; 2] {
        [self.across, self.down].map(|r| r[0] * u + r[1] * v + r[3])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The last word of the template's name.
    pub template: String,
    /// By texture slot. What is drawn is all of them multiplied.
    pub pictures: Vec<Laid>,
    /// It is light, added to what is behind; it covers it by the pictures'
    /// alpha otherwise.
    pub adds: bool,
    /// Something of it moves by itself, as clouds that drift do.
    pub moves: bool,
}

/// A range word: the first element in the low 9 bits, the count over it.
fn some<'a>(all: &'a [Record], word: i64) -> &'a [Record] {
    let (first, count) = ((word & 0x1ff) as usize, ((word >> 9) & 0x7f) as usize);
    all.get(first..first + count).unwrap_or(&[])
}

/// A picture that stands in for none: white, black, or a flat default.
pub(crate) fn stands_in(path: &str) -> bool {
    let (folder, name) = path.rsplit_once('\\').unwrap_or(("", path));
    folder.ends_with("default_bitmaps\\bitmaps") && (name.starts_with("default_") || name.starts_with("color_"))
}

/// Which picture a vector binding lays, by its texture slot, and which of its
/// two rows: 0 across, 1 down. Nothing for a binding of anything else.
///
/// The slot is in the word itself (bits 10 to 12): the register is the
/// stage's that the pass draws the slot on, and the cloud and light templates
/// draw slot 0 on stage 1.
fn row_of(target: u16) -> Option<(usize, usize)> {
    let constant = target & 0x10 != 0;
    let lays = matches!((target >> 5) & 0x1f, 5..=20);
    (constant && lays).then(|| (usize::from((target >> 10) & 7), usize::from(target & 1)))
}

/// The components a vector binding writes, by its mode (`0x00017130`).
fn components(mode: u16) -> &'static [usize] {
    match mode {
        0 | 5 => &[0],
        1 | 6 => &[1],
        2 | 7 => &[2],
        3 | 8 => &[3],
        4 | 16 | 17 => &[0, 1, 2],
        9 | 11 => &[0, 1],
        10 | 12 => &[2, 3],
        14 | 15 => &[0, 1, 3],
        _ => &[0, 1, 2, 3],
    }
}

fn vector(rec: &Record) -> [f32; 4] {
    match rec.get("vector") {
        Some(Val::List(l)) if l.len() == 4 => std::array::from_fn(|i| match l[i] {
            Val::Float(v) if v.is_finite() => v,
            _ => 0.0,
        }),
        _ => [0.0; 4],
    }
}

impl Look {
    /// What `shader` draws in the sky; nothing when its template has no pass
    /// there, and then the game does not draw a sky part with it either.
    pub fn read(src: &mut dyn TagSource, shader: &TagKey) -> Result<Option<Look>> {
        let shad = read(src, shader)?;
        let Some(post) = block(&shad, "postprocess").first() else { return Ok(None) };
        let Some(template) = names(&shad, "template").or_else(|| names(post, "template")) else { return Ok(None) };
        let stem = read(src, &template)?;
        let Some(drawn) = block(&stem, "postprocess").first() else { return Ok(None) };
        let layers = block(drawn, "lods").first().map_or(&[][..], |l| some(block(drawn, "layers"), int(l, "layers")));
        let passes = layers.get(LAYER).map_or(&[][..], |l| some(block(drawn, "passes"), int(l, "passes")));
        let Some(pass) = passes.first() else { return Ok(None) };
        let Some(by) = some(block(drawn, "implementations"), int(pass, "implementations")).first() else {
            return Ok(None);
        };
        let bound = |range: &str| some(block(drawn, "bindings"), int(by, range));
        let mut rows = [[[0.0f32; 4]; 2]; 8];
        let vectors = block(post, "vectors");
        for b in bound("vertex_constants") {
            let target = int(b, "target") as u16;
            let Some(from) = vectors.get(int(b, "source") as usize).map(vector) else { continue };
            let Some((slot, row)) = row_of(target) else { continue };
            for &c in components((target >> 5) & 0x1f) {
                rows[slot][row][c] = from[c];
            }
        }
        let bitmaps = block(post, "bitmaps");
        let mut pictures: Vec<(usize, Laid)> = bound("bitmaps")
            .iter()
            .filter_map(|b| {
                let slot = (int(b, "target") & 0xff) as usize;
                let picture = names(bitmaps.get(int(b, "source") as usize)?, "bitmap")?;
                let [across, down] = rows.get(slot).copied().unwrap_or_default();
                let real = !stands_in(&picture.path);
                real.then_some((slot, Laid { picture, across, down }))
            })
            .collect();
        pictures.sort_by_key(|p| p.0);
        let template = template.path.rsplit('\\').next().unwrap_or_default().to_owned();
        Ok(Some(Look {
            adds: adds(&template),
            pictures: pictures.into_iter().map(|p| p.1).collect(),
            template,
            moves: !block(post, "animations").is_empty(),
        }))
    }
}

/// Whether a template adds light: its name says so, but for one that has
/// `add` for how its pictures are put together.
fn adds(template: &str) -> bool {
    template.contains("_add") && !template.contains("two_plus_two")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_are_told_from_pictures_in_the_same_folder() {
        assert!(stands_in(r"shaders\default_bitmaps\bitmaps\default_additive_cube_map"));
        assert!(stands_in(r"shaders\default_bitmaps\bitmaps\color_white"));
        assert!(!stands_in(r"shaders\default_bitmaps\bitmaps\clouds_a"));
        assert!(!stands_in(r"scenarios\skies\multi\somewhere\bitmaps\color_of_dusk"));
    }

    #[test]
    fn a_template_says_whether_it_adds() {
        for (name, add) in [
            ("sky_one_alpha_env", false),
            ("sky_two_alpha_clouds", false),
            ("sky_two_add_clouds", true),
            ("one_add_illum", true),
            ("two_add_detail_masked", true),
            ("sky_one_add_two_plus_two", false),
        ] {
            assert_eq!(adds(name), add, "{name}");
        }
    }

    /// The words of the retail templates' sky passes.
    #[test]
    fn a_picture_s_rows_are_found_by_its_slot_and_not_by_the_register() {
        // `sky_one_alpha_env` draws a slot on the stage of its number, and
        // `one_add_illum_detail` and the clouds on the one after.
        assert_eq!([0x5d2, 0x5f3, 0xdd6, 0xdf7].map(row_of), [Some((1, 0)), Some((1, 1)), Some((3, 0)), Some((3, 1))]);
        assert_eq!([0x1d2, 0x1f3, 0x5d4, 0x5f5].map(row_of), [Some((0, 0)), Some((0, 1)), Some((1, 0)), Some((1, 1))]);
        // A colour of the vertices, and one of a constant.
        assert_eq!([0x1c8a, 0x1c9a].map(row_of), [None, None]);
    }

    #[test]
    fn a_picture_is_laid_by_its_two_rows() {
        let picture = TagKey::new(map::FourCC(*b"bitm"), "p");
        let laid = Laid { picture, across: [3.0, 0.0, 0.0, 0.5], down: [0.0, 2.0, 0.0, 0.0] };
        assert_eq!(laid.place([0.5, 0.25]), [2.0, 0.5]);
    }
}
