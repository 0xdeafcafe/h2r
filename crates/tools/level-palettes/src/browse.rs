//! Finding a thing in the catalogue: a palette's list with what narrows it,
//! more like this one, and what it takes to place it.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use structure_pack::Recipe;

use crate::catalogue::{Catalogue, Entry, Source};
use crate::evidence::Kind;
use crate::maker::{Look, lower};
use crate::sort::{Palette, Place};

/// Which part of the catalogue is asked for. What is set aside is in none.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Within {
    /// Every palette.
    #[default]
    Palettes,
    One(Palette),
    Unsorted,
}

/// What narrows a list. Nothing set lists every palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub within: Within,
    /// Who made it.
    pub look: Option<Look>,
    /// A map it is in.
    pub map: Option<String>,
    /// Words, each somewhere in its name, path, kind or materials.
    pub text: String,
}

impl Filter {
    pub fn takes(&self, e: &Entry) -> bool {
        let within = match (self.within, e.place) {
            (Within::Palettes, Place::Palette(_)) | (Within::Unsorted, Place::Unsorted) => true,
            (Within::One(want), Place::Palette(is)) => want == is,
            _ => false,
        };
        within
            && self.look.is_none_or(|l| e.look == Some(l))
            && self
                .map
                .as_ref()
                .is_none_or(|m| e.maps.iter().any(|has| has.eq_ignore_ascii_case(m)))
            && {
                let words = e.words();
                self.text
                    .split_whitespace()
                    .all(|w| words.contains(&lower(w)))
            }
    }
}

/// An entry like another, and how it is like it.
#[derive(Clone, Debug, PartialEq)]
pub struct Similar<'a> {
    pub entry: &'a Entry,
    /// From above 0 to 1, a copy.
    pub score: f32,
    /// "same materials, same size", for a person to read.
    pub why: String,
}

/// What it takes to place an entry in the open level.
#[derive(Clone, Debug, PartialEq)]
pub enum Route<'a> {
    /// The level holds the tag.
    Here { group: &'a str, path: &'a str },
    /// Another map holds it: it comes into the level's package first, with
    /// everything it reaches.
    Bring { group: &'a str, path: &'a str },
    /// A level's own geometry: built from the player's disc as a structure.
    Structure(&'a Recipe),
    /// It cannot be placed by hand, with the reason.
    No(&'static str),
}

impl Route<'_> {
    /// The word a call answers.
    pub fn key(&self) -> &'static str {
        match self {
            Route::Here { .. } => "here",
            Route::Bring { .. } => "bring",
            Route::Structure(_) => "structure",
            Route::No(_) => "no",
        }
    }
}

impl Entry {
    /// What a call names it by, and what a favourite keeps: `tag:scen:<path>`,
    /// the word every other call has for a tag, or
    /// `level:<level>:<structure>:<object>`.
    pub fn id(&self) -> String {
        match &self.source {
            Source::Tag { group, path } => format!("tag:{group}:{path}"),
            Source::Level(spots) => spots.first().map_or_else(String::new, |s| {
                format!("level:{}:{}:{}", s.level, s.bsp, s.object)
            }),
        }
    }

    /// Its name without the level a rock's is told apart by, for a list that
    /// says where each thing is from.
    pub fn own_name(&self) -> &str {
        match &self.source {
            Source::Tag { .. } => &self.name,
            Source::Level(_) => self
                .name
                .rsplit_once(" (")
                .map_or(self.name.as_str(), |(own, _)| own),
        }
    }

    /// Whether `id` names it: a level's rock by any place it stands.
    fn is(&self, id: &str) -> bool {
        match &self.source {
            Source::Tag { group, path } => id
                .strip_prefix("tag:")
                .and_then(|rest| rest.split_once(':'))
                .is_some_and(|(g, p)| g == group && lower(p) == lower(path)),
            Source::Level(spots) => id.strip_prefix("level:").is_some_and(|rest| {
                spots
                    .iter()
                    .any(|s| rest == format!("{}:{}:{}", s.level, s.bsp, s.object))
            }),
        }
    }

    /// Everything a search reads, in lower case.
    fn words(&self) -> String {
        let path = match &self.source {
            Source::Tag { path, .. } => path.as_str(),
            Source::Level(_) => "",
        };
        let materials = self.materials.iter().map(|m| last(m));
        let words: Vec<&str> = [self.name.as_str(), path, self.kind.name()]
            .into_iter()
            .chain(materials)
            .collect();
        lower(&words.join(" "))
    }

    /// How it gets into the open level. `holds` answers whether that level
    /// has a tag.
    pub fn route(&self, holds: impl Fn(&str, &str) -> bool) -> Route<'_> {
        match (&self.source, self.kind) {
            (_, Kind::Decal) => {
                Route::No("a decal lies on a surface and faces out of it: the brush cannot turn it")
            }
            (Source::Tag { group, path }, _) if holds(group, path) => Route::Here { group, path },
            (Source::Tag { group, path }, _) => Route::Bring { group, path },
            (Source::Level(_), _) => self.recipe.as_ref().map_or(
                Route::No("it is a piece of its level's ground, not a loose thing"),
                Route::Structure,
            ),
        }
    }

    /// The radius it takes up on the ground: half its longer side across, or
    /// its tag's own radius when it has no model.
    pub fn footprint(&self) -> f32 {
        self.extents.map_or(self.radius, |[x, y, _]| 0.5 * x.max(y))
    }
}

impl Catalogue {
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.is(id))
    }

    /// The entries `filter` takes, in the catalogue's order.
    pub fn matching(&self, filter: &Filter) -> Vec<&Entry> {
        self.entries.iter().filter(|e| filter.takes(e)).collect()
    }

    /// More like the entry `id`, the most alike first: things of its palette
    /// with its materials, name, size and shape. `None` for an id the
    /// catalogue does not have.
    pub fn similar(&self, id: &str, limit: usize) -> Option<Vec<Similar<'_>>> {
        let of = self.get(id)?;
        let mut out: Vec<Similar<'_>> = self
            .entries
            .iter()
            .filter(|e| !std::ptr::eq(*e, of) && e.place == of.place)
            .filter_map(|e| alike(of, e))
            .collect();
        // A stable sort: two as alike stay in the catalogue's order.
        out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal));
        out.truncate(limit);
        Some(out)
    }
}

/// Below this two things of one palette have nothing in common but that.
const LEAST: f32 = 0.2;

fn alike<'a>(of: &Entry, e: &'a Entry) -> Option<Similar<'a>> {
    let shared = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
        let all = a.union(b).count();
        if all == 0 {
            0.0
        } else {
            a.intersection(b).count() as f32 / all as f32
        }
    };
    let materials = shared(&materials(of), &materials(e));
    let names = shared(&name_words(of), &name_words(e));
    let look = f32::from(u8::from(of.look.is_some() && of.look == e.look));
    // 1 for the same size, a half for twice or half of it.
    let size = if of.radius > 0.0 && e.radius > 0.0 {
        of.radius.min(e.radius) / of.radius.max(e.radius)
    } else {
        0.0
    };
    let shape = match (of.extents, e.extents) {
        (Some(a), Some(b)) => shape(a, b),
        _ => 0.0,
    };
    let score = 0.35 * materials + 0.25 * names + 0.1 * look + 0.15 * size + 0.15 * shape;
    // Size, shape and who made it only order what has more in common.
    if score < LEAST || materials.max(names) <= 0.0 {
        return None;
    }
    let mut why = Vec::new();
    match materials {
        1.0.. => why.push("same materials"),
        m if m > 0.0 => why.push("some of the same materials"),
        _ => {}
    }
    if names > 0.0 {
        why.push("a like name");
    }
    if size > 0.8 {
        why.push("about the same size");
    } else if e.radius > of.radius {
        why.push("larger");
    } else if e.radius < of.radius {
        why.push("smaller");
    }
    Some(Similar {
        entry: e,
        score,
        why: why.join(", "),
    })
}

/// 1 for the same proportions, whatever the size and whichever way it is
/// turned about.
fn shape(a: [f32; 3], b: [f32; 3]) -> f32 {
    let sides = |mut s: [f32; 3]| {
        s.sort_by(f32::total_cmp);
        let longest = s[2].max(1e-6);
        s.map(|x| x / longest)
    };
    let (a, b) = (sides(a), sides(b));
    let off = (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
    (1.0 - off).max(0.0)
}

/// Its materials' own names, without the number that tells copies apart.
fn materials(e: &Entry) -> BTreeSet<String> {
    e.materials
        .iter()
        .map(|m| {
            lower(last(m))
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')
                .to_string()
        })
        .collect()
}

/// The words of its name that say what it is. A level's rocks are all named
/// "Rock", which says nothing.
fn name_words(e: &Entry) -> BTreeSet<String> {
    const SIZES: &[&str] = &["small", "medium", "large", "big", "tall", "short", "the"];
    if matches!(e.source, Source::Level(_)) {
        return BTreeSet::new();
    }
    lower(&e.name)
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.len() > 2 && !SIZES.contains(w))
        .map(str::to_string)
        .collect()
}

fn last(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::tests::{build, catalogue, tag};

    fn names(entries: &[&Entry]) -> Vec<String> {
        entries.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn an_id_finds_its_entry_and_a_shared_rock_goes_by_any_place_it_stands() {
        let c = catalogue();
        for e in &c.entries {
            assert_eq!(c.get(&e.id()).map(|f| &f.name), Some(&e.name));
        }
        let rock = c.get("level:one:0:0").expect("the small rock");
        assert_eq!(c.get("level:two:0:8").map(Entry::id), Some(rock.id()));
        // Either slash, any case, as a search types it.
        assert!(c.get("tag:scen:A/trees/Oak_sm").is_some());
        assert!(c.get("tag:weap:a\\trees\\oak_sm").is_none());
        assert!(c.get("").is_none());
    }

    #[test]
    fn a_list_is_narrowed_by_palette_style_map_and_words() {
        let c = catalogue();
        let of = |f: Filter| names(&c.matching(&f));
        let one = |p| Filter {
            within: Within::One(p),
            ..Filter::default()
        };
        assert_eq!(of(one(Palette::Rocks)), ["Rock 1 (ONE)", "Rock 2 (ONE)"]);
        // Aside and unsorted things are in no palette.
        let all = of(Filter::default());
        assert!(!all.contains(&"flag".to_string()) && !all.contains(&"gun".to_string()));
        let unsorted = Filter {
            within: Within::Unsorted,
            ..Filter::default()
        };
        assert_eq!(of(unsorted), ["flag"]);
        let in_two = Filter {
            map: Some("TWO".into()),
            ..one(Palette::Rocks)
        };
        assert_eq!(of(in_two), ["Rock 2 (ONE)"]);
        let human = Filter {
            look: Some(Look::Human),
            ..Filter::default()
        };
        assert_eq!(of(human), ["warthog"]);
        // Each word anywhere: the material, then the name.
        let words = |text: &str| Filter {
            text: text.into(),
            ..Filter::default()
        };
        assert_eq!(of(words("BARK oak")), ["oak_small"]);
        assert!(of(words("bark warthog")).is_empty());
    }

    #[test]
    fn more_like_this_goes_by_materials_and_names_before_size() {
        let (bark, leaf) = (r"base\trees\oak_bark", r"base\trees\oak_leaf");
        let tree = |path: &str, materials: &[&str], extents| crate::Evidence {
            materials: materials.iter().map(|m| m.to_string()).collect(),
            extents: Some(extents),
            radius: 2.0,
            ..tag(Kind::Scenery, "scen", path, "one", bark)
        };
        let c = build(vec![
            tree(r"a\oak_a", &[bark, leaf], [2.0, 2.0, 4.0]),
            tree(r"a\oak_b", &[bark, leaf], [2.1, 2.0, 4.0]),
            tree(r"a\stump", &[bark], [1.0, 1.0, 0.5]),
            tree(r"a\reed", &[r"base\trees\reed_leaf"], [2.0, 2.0, 4.0]),
        ]);
        let found = c.similar(r"tag:scen:a\oak_a", 10).expect("it is there");
        let got: Vec<&str> = found.iter().map(|s| s.entry.name.as_str()).collect();
        // The reed has its size and nothing else.
        assert_eq!(got, ["oak_b", "stump"]);
        assert!(found[0].why.contains("same materials"), "{}", found[0].why);
        assert!(found[0].score > found[1].score && found[0].score <= 1.0);
        assert_eq!(c.similar(r"tag:scen:a\oak_a", 1).map(|l| l.len()), Some(1));
        assert!(c.similar("tag:scen:nothing", 10).is_none());
    }

    #[test]
    fn a_things_route_is_its_tag_its_recipe_or_a_reason() {
        let c = catalogue();
        let oak = c.get(r"tag:scen:a\trees\oak_sm").expect("the oak");
        assert_eq!(oak.route(|_, _| true).key(), "here");
        let away = oak.route(|g, p| (g, p) != ("scen", r"a\trees\oak_sm"));
        assert_eq!(away.key(), "bring");
        let rock = c.get("level:one:0:1").expect("a rock");
        let Route::Structure(recipe) = rock.route(|_, _| true) else {
            panic!("a rock is a structure");
        };
        assert_eq!(recipe.key, "one-rock-0-1");
        let hill = c.get("level:two:0:9").expect("the hillside");
        assert_eq!(hill.route(|_, _| true).key(), "no");
        let gull = build(vec![tag(Kind::Creature, "crea", "a\\gull", "one", "x")]);
        assert_eq!(gull.entries[0].route(|_, _| true).key(), "here");
        assert_eq!(gull.entries[0].route(|_, _| false).key(), "bring");
        let grass = build(vec![tag(Kind::Decorator, "DECR", "a\\grass", "one", "x")]);
        assert_eq!(grass.entries[0].route(|_, _| true).key(), "here");
        assert_eq!(grass.entries[0].route(|_, _| false).key(), "bring");
        let scorch = build(vec![tag(Kind::Decal, "deca", "a\\scorch", "one", "x")]);
        assert_eq!(scorch.entries[0].route(|_, _| true).key(), "no");
    }
}
