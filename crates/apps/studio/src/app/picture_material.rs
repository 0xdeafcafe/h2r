//! The material a painted picture is in: its other pictures, any of which
//! can be painted in its place, and the colours its glow is seen in
//! (docs/apps/studio/design/picture.md, "The material it is in").

use std::sync::Arc;

use map::TagId;
use shader_edit::instance::{Edit, Glow, GlowEdit, GlowPart, Names, ShaderTag, Slot, SlotKind, SlotValue};

use super::art_reads::{Got, MapKey, is_reading};
use super::bitmap_preview::{Subject, User};
use super::model_view::laid::{Tile, named_sheets};
use super::pixels::tag_text;
use super::{App, Doc, tag_api};

/// Which of a material's pictures the brush paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintOn {
    Colour,
    Glow,
    Bumps,
}

impl PaintOn {
    pub(crate) const ALL: [Self; 3] = [Self::Colour, Self::Glow, Self::Bumps];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Colour => "colour",
            Self::Glow => "glow",
            Self::Bumps => "bumps",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Colour => "Colour",
            Self::Glow => "Glow",
            Self::Bumps => "Bumps",
        }
    }

    pub(crate) fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|on| on.id() == id)
    }

    /// What the slot it is in is called ([`Names`]).
    fn slot(self) -> &'static str {
        match self {
            Self::Colour => "Base map",
            Self::Glow => "Self-illumination map",
            Self::Bumps => "Bump map",
        }
    }
}

/// What a picture is to the material, by the name of its slot.
const WORDS: [(&str, &str); 8] = [
    ("Base map", "Colour"),
    ("Self-illumination map", "Glow"),
    ("Bump map", "Bumps"),
    ("Detail map", "Detail"),
    ("Reflection map", "Shine"),
    ("Specular map", "Where it shines"),
    ("Specular mask map", "Where it shines"),
    ("Alpha test map", "Holes"),
];

/// A slot's name in words: `Reflection map 2` is `Shine 2`.
fn in_words(name: &str) -> String {
    let known = WORDS.iter().find_map(|(slot, words)| Some((name.strip_prefix(slot)?, words)));
    match known {
        Some((rest, words)) => format!("{words}{rest}"),
        None => name.replace(" map", ""),
    }
}

/// Whether `path` is the game's own help in drawing, not a picture of the
/// thing: what stands in for one it lacks, or a table a program reads.
fn is_help(path: &str) -> bool {
    path.starts_with("rasterizer\\") || path.split('\\').any(|p| p == "default_bitmaps")
}

/// A picture of a material.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Under {
    /// What it is to the material: `Bumps`.
    pub words: String,
    /// What the brush calls it, when that can paint it.
    pub on: Option<PaintOn>,
    /// Which of the material's pictures.
    pub slot: usize,
    /// Nothing for one the material could have and does not.
    pub path: Option<String>,
    pub bitmap: Option<TagId>,
    pub image: usize,
    /// How often it repeats over the thing, when the material says.
    pub tile: Option<Tile>,
}

/// The material the picture in front is in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Material {
    pub shader: TagId,
    pub path: String,
    pub pictures: Vec<Under>,
    /// Nothing when no colour of its own goes through a glow picture.
    pub glow: Option<Glow>,
    /// What the picture in front is to it.
    pub on: Option<PaintOn>,
    pub(super) since: Since,
}

/// What of a material a picture's page shows, in one state of it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Has {
    glow: Option<Glow>,
    /// The picture in each of its places, the game's own help too.
    paths: Vec<Option<String>>,
}

impl Has {
    fn of(tag: &ShaderTag) -> Self {
        let path = |n| match tag.value(Slot::new(SlotKind::Bitmap, n)) {
            Some(SlotValue::Bitmap { path, .. }) => path,
            _ => None,
        };
        Self { glow: tag.glow(), paths: (0..tag.slots(SlotKind::Bitmap)).map(path).collect() }
    }
}

/// A material as it is and as it was before it was changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Since {
    now: Has,
    /// [`App::shader_before`]'s.
    was: Vec<Has>,
    disc: Option<Glow>,
}

impl Material {
    pub(crate) fn disc_glow(&self) -> Option<&Glow> {
        self.since.disc.as_ref()
    }

    /// Its glow when `part` of that was another, where that is changed.
    pub(crate) fn glow_was(&self, part: GlowPart) -> Option<&Glow> {
        let now = self.glow.as_ref()?;
        self.since.was.iter().filter_map(|has| has.glow.as_ref()).find(|was| now.differs(was, part))
    }

    /// The picture that was in place `slot`, where another is: nothing when
    /// it had none.
    pub(crate) fn under_was(&self, slot: usize) -> Option<Option<&str>> {
        let now = self.since.now.paths.get(slot)?;
        self.since.was.iter().filter_map(|has| has.paths.get(slot)).find(|was| *was != now).map(Option::as_deref)
    }

    fn of(shader: TagId, path: String, tag: &ShaderTag, front: &str, find: impl Fn(&str) -> Option<TagId>) -> Self {
        let pictures = pictures(tag, &tag.names(), find);
        let is = |u: &&Under| u.path.as_deref().is_some_and(|p| tag_text(p) == front);
        let on = pictures.iter().find(is).and_then(|u| u.on);
        let since = Since { now: Has::of(tag), was: Vec::new(), disc: tag.glow() };
        Self { shader, path, pictures, glow: since.now.glow.clone(), on, since }
    }

    /// The one the brush calls `on`, when it has it.
    pub(crate) fn picture(&self, on: PaintOn) -> Option<&Under> {
        self.pictures.iter().find(|u| u.on == Some(on) && u.bitmap.is_some())
    }

    /// Those that can be painted.
    pub(crate) fn paints(&self) -> Vec<PaintOn> {
        PaintOn::ALL.into_iter().filter(|on| self.picture(*on).is_some()).collect()
    }
}

/// The pictures of `tag` that are known, the ones to paint first.
fn pictures(tag: &ShaderTag, names: &Names, find: impl Fn(&str) -> Option<TagId>) -> Vec<Under> {
    let sheets = named_sheets(tag, &find);
    let each = (0..tag.slots(SlotKind::Bitmap)).filter_map(|n| {
        let slot = Slot::new(SlotKind::Bitmap, n);
        let named = names.of(slot).filter(|n| n.known)?;
        let Some(SlotValue::Bitmap { path, image, .. }) = tag.value(slot) else { return None };
        if path.as_deref().is_some_and(|p| p.starts_with("rasterizer\\")) {
            return None;
        }
        let path = path.filter(|p| !is_help(p));
        Some(Under {
            words: in_words(&named.name),
            on: PaintOn::ALL.into_iter().find(|on| on.slot() == named.name),
            slot: n,
            bitmap: path.as_deref().and_then(&find),
            path,
            image: usize::try_from(image).unwrap_or(0),
            tile: sheets.iter().find(|s| s.name == named.name).and_then(|s| s.tile),
        })
    });
    let mut all: Vec<Under> = each.collect();
    all.sort_by_key(|u| u.on.map_or(PaintOn::ALL.len(), |on| on as usize));
    all
}

/// Which of the materials of `user` is meant: the one that was in front, or
/// the one the picture was come to from.
fn which<'a>(user: &'a User, kept: Option<&str>, from: &[String]) -> Option<&'a String> {
    let all = &user.shaders;
    let came = |s: &&String| from.iter().any(|f| f.strip_prefix("shad:").is_some_and(|f| f.eq_ignore_ascii_case(s)));
    all.iter().find(|s| Some(s.as_str()) == kept).or_else(|| all.iter().find(came))
}

/// What was read of the material last, and of which state of the tags.
type Read = ((MapKey, u64, String, String), Got<Arc<Material>>);

#[derive(Default)]
pub(crate) struct PictureMaterial {
    /// The one in front, by path.
    kept: Option<String>,
    /// The one that is meant while none was asked for, of which map, picture
    /// and thing.
    best: Option<((MapKey, String, String), String)>,
    read: Option<Read>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The material the picture in front is in, as it is now. Nothing while
    /// what wears the picture is still being read, on a worker.
    pub(crate) fn picture_material(&mut self) -> Option<Got<Arc<Material>>> {
        let tag = self.pixels.tag.clone()?;
        if self.bitmap_users_wait(&tag) {
            return None;
        }
        // On a page the material's bytes may be on their way.
        Some(self.picture_material_now()).filter(|read| !read.as_ref().is_err_and(|why| is_reading(why)))
    }

    /// The same, read here and now.
    pub(crate) fn picture_material_now(&mut self) -> Got<Arc<Material>> {
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let users = self.bitmap_users(&tag)?;
        let on = match self.bitmap_preview_subject(&users) {
            Subject::User(key) => users.iter().find(|u| u.key() == key),
            Subject::Shape(_) => None,
        };
        let user = on.or(users.first()).ok_or("Nothing in this level wears it, so it is in no material")?;
        let from = self.bitmap_preview_from();
        let path = match which(user, self.picture_material.kept.as_deref(), &from) {
            Some(path) => path.clone(),
            None => self.best_material(&tag, user)?,
        };
        let key = (self.art_map(), self.shown_tags().rev(), tag, path);
        if let Some((k, read)) = &self.picture_material.read
            && *k == key
        {
            return read.clone();
        }
        let read = self.read_material(&key.2, &key.3).map(Arc::new);
        if read.as_ref().is_err_and(|why| is_reading(why)) {
            return read;
        }
        self.picture_material.read = Some((key, read.clone()));
        read
    }

    /// The material of `user` that has the most to paint beside the picture in
    /// `front`: a car's paint, and not the glass that takes its mask from the
    /// same picture. The first of those that are even.
    fn best_material(&mut self, front: &str, user: &User) -> Got<String> {
        let first = user.shaders.first().ok_or("What wears it has no material")?;
        if user.shaders.len() == 1 {
            return Ok(first.clone());
        }
        let key = (self.art_map(), front.to_owned(), user.key());
        if let Some((k, path)) = &self.picture_material.best
            && *k == key
        {
            return Ok(path.clone());
        }
        let mut best = (0, first);
        for path in &user.shaders {
            let has = match self.read_material(front, path) {
                Ok(made) => made.on.map_or(0, |_| made.paints().len()),
                Err(why) if is_reading(&why) => return Err(why),
                Err(_) => 0,
            };
            if has > best.0 {
                best = (has, path);
            }
        }
        let path = best.1.clone();
        self.picture_material.best = Some((key, path.clone()));
        Ok(path)
    }

    fn read_material(&self, front: &str, path: &str) -> Got<Material> {
        let find = |name: &str| tag_api::find_tag(self.shown_tags(), name);
        let shader = find(&format!("shad:{path}")).ok_or_else(|| format!("{path} is not in this level"))?;
        let open = self.disc().read(("picture material", u64::from(shader.0)), || self.shader_doc(shader))?;
        let mut made = Material::of(shader, path.to_owned(), &open.shader, front, |p| find(&tag_text(p)));
        let before = self.shader_before(shader);
        if self.shown_tags().is_edited(shader) || self.shown_tags().is_changed(shader) {
            let state = if self.shown_tags().is_edited(shader) { super::tag_record::State::Disc } else { super::tag_record::State::Saved };
            made.since.disc = before.iter().find(|(s, _)| *s == state).and_then(|(_, tag)| tag.glow());
        }
        made.since.was = before.iter().map(|(_, tag)| Has::of(tag)).collect();
        Ok(made)
    }

    /// Has the material's `on` in front in place of the picture that is, on
    /// what wears both and looked at from the same place.
    pub(crate) fn picture_paint_on(&mut self, on: PaintOn) -> Got<TagId> {
        let made = self.picture_material_now()?;
        let to = made.picture(on).and_then(|u| u.bitmap);
        let to = to.ok_or_else(|| format!("{} has no picture for its {}", made.path, on.label().to_lowercase()))?;
        self.picture_instead(to, &made.path)?;
        if on == PaintOn::Bumps {
            self.picture_has_reliefs();
        }
        Ok(to)
    }

    /// Has bitmap `to`, of the material at `path` as the one in front is, in
    /// its place.
    pub(crate) fn picture_instead(&mut self, to: TagId, path: &str) -> Got<()> {
        if self.picture_painting() {
            return Err("Finish the stroke first".to_owned());
        }
        let name = self.shown_tags().tag(to).map(|t| tag_text(&t.name)).ok_or("this level has no such picture")?;
        self.picture_material.kept = Some(path.to_owned());
        let Some(was) = self.pixels.tag.clone().filter(|was| *was != name) else { return Ok(()) };
        let users = self.bitmap_users(&was)?;
        let subject = self.bitmap_preview_subject(&users);
        // The page goes along when it has the picture in front.
        let front = match self.front_doc() {
            Some(Doc::Tag(id)) => self.shown_tags().tag(id),
            _ => None,
        };
        let shown = front.is_some_and(|t| t.group.0 == *b"bitm" && tag_text(&t.name) == was);
        self.bitmap_preview.stay(&name, subject);
        if shown {
            self.turn_tag(to)?;
        }
        self.pixels_open(&name, None)
    }

    /// Changes how the material the picture is in glows, as one undo step.
    /// `run` names a drag.
    pub(crate) fn picture_glow(&mut self, change: &GlowEdit, run: Option<u64>) -> Got<()> {
        let shader = self.picture_material_now()?.shader;
        let edits = self.shader_doc(shader)?.shader.glow_edits(change).map_err(|e| e.to_string())?;
        if edits.is_empty() { Ok(()) } else { self.edit_shader(shader, &edits, run) }
    }

    /// Puts `part` of how it glows back to what [`Material::glow_was`] says,
    /// as one undo step.
    pub(crate) fn picture_glow_back(&mut self, part: GlowPart) -> Got<()> {
        let shader = self.picture_material_now()?.shader;
        let now = self.shader_doc(shader)?.shader;
        let differs = |was: &ShaderTag| now.glow().zip(was.glow()).is_some_and(|(now, was)| now.differs(&was, part));
        let was = self.shader_before(shader).into_iter().map(|(_, tag)| tag).find(differs).ok_or("it is as it was")?;
        let edits = now.glow_back(&was, part).map_err(|e| e.to_string())?;
        if edits.is_empty() { Ok(()) } else { self.edit_shader(shader, &edits, None) }
    }

    /// Has the material read bitmap `path` in `slot`, or none, as one undo
    /// step.
    pub(crate) fn picture_put_under(&mut self, slot: usize, path: Option<&str>) -> Got<()> {
        let shader = self.picture_material_now()?.shader;
        let images = path.map_or(1, |p| self.image_count(p));
        self.edit_shader(shader, &[Edit::Bitmap { slot, path: path.map(str::to_owned), images }], None)
    }

    /// How many layers over the disc's picture bitmap `tag` has.
    pub(crate) fn picture_layers(&self, tag: &str, image: usize) -> usize {
        let front = self.pixels.doc.as_ref().filter(|_| self.pixels.tag.as_deref() == Some(tag) && self.pixels.at.image as usize == image && self.pixels.copy == 0);
        let behind = self.pixels.drafts.iter().find(|((t, at, copy), _)| t == tag && at.image as usize == image && *copy == 0).map(|(_, d)| &d.doc);
        front.or(behind).map_or(0, |d| d.layers().len().saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::FourCC;

    #[test]
    fn a_slot_is_called_by_what_it_does_to_the_thing() {
        let words = ["Base map", "Self-illumination map", "Reflection map 2", "Second detail map", "Noise map"].map(in_words);
        assert_eq!(words, ["Colour", "Glow", "Shine 2", "Second detail", "Noise"]);
        assert!(is_help(r"shaders\default_bitmaps\bitmaps\default_vector") && is_help(r"rasterizer\linear_corner_fade"));
        assert!(!is_help(r"scenarios\bitmaps\detail_maps\metal"));
        assert_eq!(PaintOn::ALL.map(|on| PaintOn::parse(on.id())), PaintOn::ALL.map(Some));
    }

    #[test]
    fn the_material_is_the_one_in_front_then_the_one_it_was_come_to_from() {
        let user = User {
            tag: TagId(1),
            group: FourCC(*b"weap"),
            name: "mace".into(),
            mode: TagId(2),
            model: "mace".into(),
            materials: vec![0, 1],
            shaders: vec!["a\\head".into(), "a\\haft".into()],
            in_scenario: false,
            weapon: None,
            surface: None,
        };
        let is = |kept, from: &[&str]| which(&user, kept, &from.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).cloned();
        assert_eq!(is(None, &["weap:mace"]), None, "none was asked for");
        assert_eq!(is(None, &["shad:a\\haft", "weap:mace"]).as_deref(), Some("a\\haft"));
        assert_eq!(is(Some("a\\head"), &["shad:a\\haft"]).as_deref(), Some("a\\head"));
        assert_eq!(is(Some("b\\other"), &[]), None);
    }
}
