//! A Halo 1 shader keeps the Halo 2 template it was built on. A retail
//! Halo 2 level reads each template (`stem`) and pass (`spas`) from its own
//! map's copy (`TagRepo::for_map`), and a handful of Halo 2 maps hold a
//! newer copy of a template than the store's main file, with other
//! parameter bindings: `illum_detail` binds a fourth bitmap and a fifth
//! vector, which the ammunition counter's `shad` (three bitmaps, four
//! vectors, `h1_convert::shad::ILLUM_DETAIL`) does not have, so the digits
//! drew nothing there.
//!
//! The store's main copy is what a Halo 1 conversion is built against. The
//! build reads each template a Halo 1 `shad` names from the main file too;
//! where the level's copy differs (or a pass under it does), the shader gets
//! its own copy of the main template under `halo1\<path>`, and the level's
//! own shaders keep the level's. A level whose copies are the main files, and
//! every Halo 1 or Halo 3 level, pins nothing.

use std::collections::BTreeMap;

use super::{Body, FourCC, LooseTag, Result, SandboxSource, TagKey, TagSource, Value};

/// The groups of the Halo 2 tags a shader's compiled template is made of:
/// the template and the passes it names.
const TEMPLATE_GROUPS: [FourCC; 2] = [FourCC(*b"stem"), FourCC(*b"spas")];

/// A Halo 2 template of a level that the Halo 1 shaders do not draw with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedTemplate {
    /// The template (or pass) the level's own copy differs from the main
    /// file in, or has a pass under it that does.
    pub template: TagKey,
    /// The Halo 1 shaders' copy of the main file.
    pub pinned: TagKey,
}

/// The key of the Halo 1 copy of the Halo 2 template `key`:
/// `halo1\<path>`.
pub fn pinned_key(key: &TagKey) -> TagKey {
    TagKey::new(key.group, format!("{}{}", level_store::key::Game::Halo1.prefix(), key.path))
}

/// Every tag the tag names that is a template or a pass.
fn templates_of(tag: &LooseTag) -> Vec<TagKey> {
    tag.references().into_iter().filter(|k| TEMPLATE_GROUPS.contains(&k.group)).collect()
}

/// `tag`'s references named in `to`, pointed at what `to` maps them to;
/// how many were. A reference's group word is the same for both keys, so
/// only the key changes.
pub fn repoint(tag: &mut LooseTag, to: &BTreeMap<TagKey, TagKey>) -> usize {
    let Body::Tree(tree) = &mut tag.body else { return 0 };
    let mut changed = 0;
    for (_, value) in tree.nodes.iter_mut().flat_map(|n| n.fields.iter_mut()) {
        if let Value::Ref(key) = value
            && let Some(pinned) = to.get(key)
        {
            *key = pinned.clone();
            changed += 1;
        }
    }
    changed
}

/// The store's main Halo 2 templates, and the Halo 1 copies made of them
/// for a level whose own copies differ.
pub struct TemplatePins {
    /// The store's own tags (`TagRepo::open`): the copies a Halo 1
    /// conversion is built against.
    main: Box<dyn TagSource>,
    /// Each template looked at: its Halo 1 copy, or `None` when the level's
    /// copy is the main file.
    known: BTreeMap<TagKey, Option<TagKey>>,
    /// The Halo 1 copies made, by their keys.
    made: BTreeMap<TagKey, LooseTag>,
    /// The copies made, in the order they were.
    pub applied: Vec<PinnedTemplate>,
}

impl TemplatePins {
    /// Pins against `main`.
    pub fn new(main: Box<dyn TagSource>) -> Self {
        Self { main, known: BTreeMap::new(), made: BTreeMap::new(), applied: Vec::new() }
    }

    /// The Halo 1 copies made so far.
    pub fn made(&self) -> &BTreeMap<TagKey, LooseTag> {
        &self.made
    }

    /// The Halo 1 shader `tag` naming the Halo 1 copy of each template its
    /// level's copy ([`level`](TagSource)) differs from.
    pub fn shader(&mut self, level: &mut dyn TagSource, mut tag: LooseTag) -> Result<LooseTag> {
        let mut to = BTreeMap::new();
        for template in templates_of(&tag) {
            if let Some(pinned) = self.pin(level, &template)? {
                to.insert(template, pinned);
            }
        }
        repoint(&mut tag, &to);
        Ok(tag)
    }

    /// The key of the Halo 1 copy of the template or pass `key`, made when
    /// the level's copy of it, or of a pass under it, is not the main file;
    /// `None` when they are the same, or the main files lack it.
    fn pin(&mut self, level: &mut dyn TagSource, key: &TagKey) -> Result<Option<TagKey>> {
        if let Some(known) = self.known.get(key) {
            return Ok(known.clone());
        }
        // Set first, so a template naming itself does not loop.
        self.known.insert(key.clone(), None);
        // A template the store's main files lack is the level's alone.
        let Some(mut main) = self.main.read(key)? else { return Ok(None) };
        let theirs = level.read(key)?;
        let mut to = BTreeMap::new();
        for under in templates_of(&main) {
            if let Some(pinned) = self.pin(level, &under)? {
                to.insert(under, pinned);
            }
        }
        if theirs.as_ref() == Some(&main) && to.is_empty() {
            return Ok(None);
        }
        let pinned = pinned_key(key);
        if level.read(&pinned)?.is_some() {
            return Err(tags::repo::Error::Invalid(format!(
                "the Halo 1 copy of the template {key} would replace {pinned}"
            )));
        }
        repoint(&mut main, &to);
        main.key = pinned.clone();
        if let Body::Tree(tree) = &mut main.body {
            tree.format = level_store::key::Game::Halo1.format();
        }
        logging::log_once!(
            warn,
            target: "h1_templates",
            "the level's {key} is not the store's main file the Halo 1 shaders were built on; \
             they draw with {pinned}, a copy of the main file"
        );
        self.made.insert(pinned.clone(), main);
        self.applied.push(PinnedTemplate { template: key.clone(), pinned: pinned.clone() });
        self.known.insert(key.clone(), Some(pinned.clone()));
        Ok(Some(pinned))
    }
}

impl<S: TagSource> SandboxSource<S> {
    /// `main`, the store's own tags (`TagRepo::open`), is what a Halo 1
    /// shader's templates are read from; a retail Halo 2 level's own copy of
    /// one that differs stays the level's, for the level's own shaders.
    pub fn pin_templates_to(&mut self, main: Box<dyn TagSource>) {
        self.pins = Some(TemplatePins::new(main));
    }

    /// Whether `key` is a Halo 1 shader whose templates are pinned.
    pub(super) fn pins_templates(&self, key: &TagKey) -> bool {
        self.pins.is_some() && key.group == FourCC(*b"shad") && level_store::key::Game::Halo1.owns(key)
    }

    /// The Halo 1 shader `tag` with its templates pinned, and the copies
    /// made listed in [`Applied::pinned_templates`](super::Applied).
    pub(super) fn pin_shader(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let key = tag.key.clone();
        let Some(pins) = self.pins.as_mut() else { return Ok(tag) };
        let before = pins.applied.len();
        let result = pins.shader(&mut self.inner, tag);
        let made = pins.applied[before..].to_vec();
        let out = result.map_err(|e| self.fail(&key, e))?;
        self.applied.pinned_templates.extend(made);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::repo::{Node, Tree};

    fn key(group: &[u8; 4], path: &str) -> TagKey {
        TagKey::new(FourCC(*group), path)
    }

    /// A tag whose root names `refs`, each as the datum of an 8-byte
    /// reference.
    fn tag(own: &TagKey, refs: &[&TagKey]) -> LooseTag {
        let mut root = Node {
            size: 8 * refs.len() as u32,
            count: 1,
            bytes: vec![0; 8 * refs.len()],
            ..Default::default()
        };
        for (i, k) in refs.iter().enumerate() {
            root.fields.push((8 * i as u32 + 4, Value::Ref((*k).clone())));
        }
        LooseTag { key: own.clone(), body: Body::Tree(Tree { nodes: vec![root], ..Default::default() }) }
    }

    #[derive(Default)]
    struct Mem(Vec<LooseTag>);

    impl TagSource for Mem {
        fn keys(&self) -> Vec<TagKey> {
            self.0.iter().map(|t| t.key.clone()).collect()
        }
        fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
            Ok(self.0.iter().find(|t| &t.key == key).cloned())
        }
        fn raw(&mut self, _: &tags::repo::RawRes) -> Result<Vec<u8>> {
            Err(tags::repo::Error::Invalid("no raw".into()))
        }
        fn groups(&self) -> Vec<map::TagGroup> {
            Vec::new()
        }
    }

    fn shader() -> TagKey {
        key(b"shad", r"halo1\weapons\assault rifle\fp\shaders\numbers_ones")
    }
    fn stem() -> TagKey {
        key(b"stem", r"shaders\shader_templates\opaque\illum_detail")
    }
    fn pass() -> TagKey {
        key(b"spas", r"shaders\shader_passes\self_illumination\detail")
    }
    fn bitmap() -> TagKey {
        key(b"bitm", r"shaders\default_bitmaps\bitmaps\default_detail")
    }

    /// The store's main files, and a level holding the shader and its own
    /// copies of the stem and the pass: the main files, or with another
    /// reference (the extra bitmap a newer template binds).
    fn fixture(stem_differs: bool, pass_differs: bool) -> (TemplatePins, Mem) {
        let main = Mem(vec![tag(&stem(), &[&pass()]), tag(&pass(), &[])]);
        let level_stem = if stem_differs { tag(&stem(), &[&pass(), &bitmap()]) } else { tag(&stem(), &[&pass()]) };
        let level_pass = if pass_differs { tag(&pass(), &[&bitmap()]) } else { tag(&pass(), &[]) };
        (TemplatePins::new(Box::new(main)), Mem(vec![tag(&shader(), &[&stem()]), level_stem, level_pass]))
    }

    fn halo1_shader(level: &mut Mem) -> LooseTag {
        level.read(&shader()).unwrap().unwrap()
    }

    #[test]
    fn the_halo_1_copy_of_a_template_is_under_the_halo_1_prefix() {
        assert_eq!(pinned_key(&stem()), key(b"stem", r"halo1\shaders\shader_templates\opaque\illum_detail"));
    }

    #[test]
    fn repoint_changes_only_the_references_it_is_given() {
        let (own, other) = (key(b"shad", r"halo1\a"), key(b"bitm", r"halo1\b"));
        let mut t = tag(&own, &[&stem(), &other, &stem()]);
        let pinned = pinned_key(&stem());
        let changed = repoint(&mut t, &BTreeMap::from([(stem(), pinned.clone())]));
        assert_eq!(changed, 2);
        assert_eq!(t.references(), vec![pinned, other]);
        assert_eq!(repoint(&mut t, &BTreeMap::from([(stem(), key(b"stem", "x"))])), 0, "nothing names it now");
    }

    #[test]
    fn only_stems_and_passes_are_templates() {
        let t = tag(&shader(), &[&bitmap(), &stem(), &pass()]);
        assert_eq!(templates_of(&t), vec![stem(), pass()]);
    }

    #[test]
    fn a_level_whose_copies_are_the_main_files_pins_nothing() {
        let (mut pins, mut level) = fixture(false, false);
        let tag = halo1_shader(&mut level);
        let out = pins.shader(&mut level, tag.clone()).unwrap();
        assert_eq!(out, tag, "the shader is the store's");
        assert!(pins.applied.is_empty() && pins.made().is_empty());
    }

    #[test]
    fn a_stem_that_differs_from_the_main_file_is_pinned() {
        let (mut pins, mut level) = fixture(true, false);
        let tag = halo1_shader(&mut level);
        let out = pins.shader(&mut level, tag).unwrap();
        assert_eq!(out.references(), vec![pinned_key(&stem())]);
        // The Halo 1 copy is the main file's: its one pass, no extra bitmap;
        // the pass is the same in both, so it stays the shared tag.
        let made = &pins.made()[&pinned_key(&stem())];
        assert_eq!(made.references(), vec![pass()]);
        assert_eq!(made.key, pinned_key(&stem()));
        assert_eq!(made.format(), level_store::key::Game::Halo1.format());
        assert_eq!(pins.applied, vec![PinnedTemplate { template: stem(), pinned: pinned_key(&stem()) }]);
        // The level's own copy is what the level has.
        assert_eq!(level.read(&stem()).unwrap().unwrap().references().len(), 2);
    }

    #[test]
    fn a_pass_that_differs_pins_the_stem_over_it_too() {
        let (mut pins, mut level) = fixture(false, true);
        let tag = halo1_shader(&mut level);
        let out = pins.shader(&mut level, tag).unwrap();
        assert_eq!(out.references(), vec![pinned_key(&stem())]);
        assert_eq!(pins.made()[&pinned_key(&stem())].references(), vec![pinned_key(&pass())]);
        assert!(pins.made().contains_key(&pinned_key(&pass())));
        assert_eq!(pins.applied.len(), 2);
    }

    #[test]
    fn a_template_is_pinned_once_for_every_shader_that_names_it() {
        let (mut pins, mut level) = fixture(true, false);
        let (one, two) = (halo1_shader(&mut level), tag(&key(b"shad", r"halo1\tens"), &[&stem()]));
        let (a, b) = (pins.shader(&mut level, one).unwrap(), pins.shader(&mut level, two).unwrap());
        assert_eq!(a.references(), b.references());
        assert_eq!(pins.applied.len(), 1);
    }

    #[test]
    fn a_template_the_main_files_lack_is_the_levels() {
        let mut pins = TemplatePins::new(Box::new(Mem::default()));
        let mut level = Mem(vec![tag(&shader(), &[&stem()]), tag(&stem(), &[])]);
        let tag = halo1_shader(&mut level);
        assert_eq!(pins.shader(&mut level, tag.clone()).unwrap(), tag);
        assert!(pins.applied.is_empty());
    }

    #[test]
    fn a_copy_that_would_replace_a_tag_is_refused() {
        let (mut pins, mut level) = fixture(true, false);
        level.0.push(tag(&pinned_key(&stem()), &[]));
        let tag = halo1_shader(&mut level);
        let why = pins.shader(&mut level, tag).unwrap_err().to_string();
        assert!(why.contains("would replace"), "{why}");
    }
}
