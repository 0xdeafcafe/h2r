//! Which levels a painted picture is changed in: the open one, which then has
//! a copy of its own, or every level that has it
//! (docs/apps/studio/design/picture.md, "Who sees it").
//!
//! It is the `maps` of the picture's `raw` patch. A choice is kept for the
//! saves after it, and what the package holds of the picture already moves
//! with it.

use ::workspace::patches::Patch;
use content::package::{MapScope, Maps};

use super::App;
use super::frame::Scope;
use super::graph::Address;

/// What the package that takes the edits holds of a picture, and what it was
/// read from: the picture, that package, the open level and how often the
/// packages changed.
pub(super) type Seen = ((String, String, Option<String>, u64), Option<Maps>);

/// Where a picture is changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changes {
    pub everywhere: bool,
    /// The open level.
    pub level: Option<String>,
    /// How many levels have the picture, once that is known.
    pub levels: Option<usize>,
}

/// Has the patches that `list` holds of `tags` change every level, or `level`
/// alone, where they do the other. A patch for some other levels stays. Of
/// two that change the same then, the one that the level shows is left.
/// Whether any did.
fn moves(list: &mut Vec<Patch>, tags: &[String], level: Option<&str>, everywhere: bool) -> bool {
    let only = level.map(|l| Maps::Names(vec![l.to_owned()]));
    let every = Maps::Scope(MapScope::All);
    let (Some(from), Some(to)) = (if everywhere { (only, Some(every)) } else { (Some(every), only) }) else {
        return false;
    };
    let ours = |p: &Patch| p.raw.is_some() && tags.contains(&p.tag);
    let image = |p: &Patch| p.raw.as_ref().and_then(|r| r.image).unwrap_or(0);
    if !list.iter().any(|p| ours(p) && p.maps == from) {
        return false;
    }
    for p in list.iter_mut().filter(|p| ours(p) && p.maps == from) {
        p.maps = to.clone();
    }
    // The last of a level's patches is what it shows.
    let mut seen = Vec::new();
    let mut n = list.len();
    while n > 0 {
        n -= 1;
        let p = &list[n];
        if !ours(p) || p.maps != to {
            continue;
        }
        let which = (p.tag.clone(), image(p));
        if seen.contains(&which) {
            list.remove(n);
        } else {
            seen.push(which);
        }
    }
    true
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where picture `tag` (`bitm:<path>`) is changed. None for one that a
    /// package adds.
    pub(crate) fn picture_changes(&mut self, tag: &str) -> Option<Changes> {
        if self.own_picture_of(tag).is_some() {
            return None;
        }
        let package = self.patch_package(None);
        let everywhere = !matches!(self.picture_maps(tag, &package), Maps::Names(_));
        let key = ::workspace::edits::parse_key(tag).ok();
        let levels = key.and_then(|key| Some(self.index_now()?.reach(&Address::tag(&key))?.len()));
        Some(Changes {
            everywhere,
            level: self.loaded_map().map(str::to_owned),
            levels,
        })
    }

    /// The `maps` a save of picture `tag` into `package` gives its patch: what
    /// was chosen, else what the patch there has, else the usual
    /// ([`App::default_maps`]).
    pub(super) fn picture_maps(&mut self, tag: &str, package: &str) -> Maps {
        let level = self.loaded_map().map(str::to_owned);
        if let (Some(everywhere), Some(level)) = (self.pixels.levels.get(tag), &level) {
            return if *everywhere { Maps::Scope(MapScope::All) } else { Maps::Names(vec![level.clone()]) };
        }
        let of = (tag.to_owned(), package.to_owned(), level, self.package_sets.rev());
        let held = match &self.pixels.levels_seen {
            Some((seen, held)) if *seen == of => held.clone(),
            _ => {
                let list = self.patches_read(package).unwrap_or_default();
                let is_here = |p: &&Patch| match (&p.maps, &of.2) {
                    (Maps::Names(names), Some(level)) => names.contains(level),
                    (Maps::Names(_), None) => false,
                    (Maps::Scope(scope), _) => *scope == MapScope::All,
                };
                let held = list.iter().rfind(|p| p.tag == tag && p.raw.is_some() && is_here(p)).map(|p| p.maps.clone());
                self.pixels.levels_seen = Some((of, held.clone()));
                held
            }
        };
        held.unwrap_or_else(|| self.default_maps(tag))
    }

    /// Has picture `tag`, and the small one it was painted on too, change
    /// every level that has it, or the open one alone.
    pub(crate) fn picture_change_in(&mut self, tag: &str, everywhere: bool) -> Result<(), String> {
        if self.own_picture_of(tag).is_some() {
            return Err("A package adds this picture: every level built with it has it".to_owned());
        }
        let level = self.loaded_map().map(str::to_owned);
        if level.is_none() {
            return Err("Open a level to say whether it is changed alone".to_owned());
        }
        let mut tags = vec![tag.to_owned()];
        tags.extend(self.bitmap_preview.taken_to(tag));
        for tag in &tags {
            self.pixels.levels.insert(tag.clone(), everywhere);
        }
        // The tag's own form says the same.
        if let Some(link) = self.frame.chain.cursor.and_then(|i| self.frame.chain.links.get_mut(i))
            && let Address::Tag { key, .. } = &link.address
            && ::workspace::edits::key_text(key) == tag
        {
            link.scope = level.clone().filter(|_| !everywhere).map_or(Scope::Everywhere, Scope::Level);
        }
        let package = self.patch_package(None);
        let mut now = self.patches_read(&package).unwrap_or_default();
        if moves(&mut now, &tags, level.as_deref(), everywhere) {
            self.patches_edit(&package, |list| {
                moves(list, &tags, level.as_deref(), everywhere);
                Ok(())
            })?;
        }
        Ok(())
    }

    /// What was chosen for picture `tag` holds for `other` too.
    pub(super) fn picture_changes_with(&mut self, tag: &str, other: &str) {
        if let Some(everywhere) = self.pixels.levels.get(tag).copied() {
            self.pixels.levels.insert(other.to_owned(), everywhere);
        }
    }
}

#[cfg(test)]
mod tests {
    use ::workspace::patches::RawOp;

    use super::*;

    fn patch(id: &str, tag: &str, maps: Maps) -> Patch {
        let raw = RawOp { image: None, source: "sources/a.png".to_owned(), inputs: Vec::new(), was: None };
        let (block, set) = (Vec::new(), Vec::new());
        Patch { id: id.to_owned(), label: None, tag: tag.to_owned(), maps, on: true, block, set, raw: Some(raw), new: None, take: None }
    }

    #[test]
    fn what_a_package_holds_goes_with_the_choice() {
        let only = |l: &str| Maps::Names(vec![l.to_owned()]);
        let every = || Maps::Scope(MapScope::All);
        let ours = ["bitm:a".to_owned()];
        let start = || vec![patch("1", "bitm:a", only("lockout")), patch("2", "bitm:a", only("midship")), patch("3", "bitm:b", only("lockout"))];
        let maps = |list: &[Patch]| list.iter().map(|p| (p.id.clone(), p.maps.clone())).collect::<Vec<_>>();
        let is = |id: &str, m: Maps| (id.to_owned(), m);

        let mut list = start();
        moves(&mut list, &ours, Some("lockout"), true);
        assert_eq!(maps(&list), [is("1", every()), is("2", only("midship")), is("3", only("lockout"))]);
        moves(&mut list, &ours, Some("lockout"), false);
        assert_eq!(maps(&list), maps(&start()));

        // Both there already: the one that shows is left.
        list.push(patch("4", "bitm:a", every()));
        moves(&mut list, &ours, Some("lockout"), true);
        assert_eq!(maps(&list), [is("2", only("midship")), is("3", only("lockout")), is("4", every())]);
        list.push(patch("5", "bitm:a", only("lockout")));
        moves(&mut list, &ours, Some("lockout"), true);
        assert_eq!(maps(&list), [is("2", only("midship")), is("3", only("lockout")), is("5", every())]);
        // With no level open there is no other.
        assert!(!moves(&mut list, &ours, None, false));
    }
}
