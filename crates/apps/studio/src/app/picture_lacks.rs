//! What a picture by the game's renderer lacks, in words for a screen
//! (docs/apps/studio/level-lights.md, "The light of an object's picture").
//! The object stage names what it left out in full; that text is for the log
//! and the agent API ([`Lack::text`]), and no screen shows it. A screen says
//! what is missing by the name of its material:
//!
//! ```text
//!  "model 0x... section 108 part 2 pass 0 (layer 7): Animation(...)" ─> the log
//!  Lacks::Layer { headlights, layer 7, pass 0 } ─┐
//!  Lacks::Layer { headlights, layer 7, pass 1 } ─┴─> "2 moving layers of
//!                                                     headlights are not drawn"
//! ```

use std::collections::BTreeSet;

use level_objects::host::{Lacks, LeftOut};
use map::TagId;

use super::App;

/// What is not as it is in the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Of the objects.
    Objects(Lacks),
    /// What is painted on a bitmap, or on every one.
    Paint(Option<TagId>),
    /// Of the sky or the level behind them.
    Behind,
    /// What was not ready as the picture was taken.
    Late,
}

/// One thing a picture lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lack {
    /// In full, for the log and an agent.
    pub text: String,
    pub what: What,
}

impl Lack {
    pub fn new(what: What, text: impl Into<String>) -> Self {
        Self { text: text.into(), what }
    }
}

impl From<LeftOut> for Lack {
    fn from(left: LeftOut) -> Self {
        Self { text: left.text, what: What::Objects(left.what) }
    }
}

/// `lacks` in full, each a line.
pub fn texts(lacks: &[Lack]) -> Vec<String> {
    lacks.iter().map(|lack| lack.text.clone()).collect()
}

/// `lacks` by what they are, in the order of the first of each, with how many
/// layers it is of one that is a layer. A material on several pieces of an
/// object lacks the same layer once.
pub(super) fn grouped(lacks: &[Lack]) -> Vec<(What, usize)> {
    let mut groups: Vec<(What, BTreeSet<(u8, u8)>)> = Vec::new();
    for lack in lacks {
        let (what, at) = match lack.what {
            What::Objects(Lacks::Layer { shader, layer, pass, moves }) => {
                (What::Objects(Lacks::Layer { shader, layer: 0, pass: 0, moves }), (layer, pass))
            }
            what => (what, (0, 0)),
        };
        match groups.iter_mut().find(|(known, _)| *known == what) {
            Some((_, of)) => {
                of.insert(at);
            }
            None => groups.push((what, BTreeSet::from([at]))),
        }
    }
    groups.into_iter().map(|(what, of)| (what, of.len())).collect()
}

/// What `lacks` says on a screen, a line for each kind of thing. `name` has
/// the name of a tag.
pub(super) fn words(lacks: &[Lack], name: impl Fn(TagId) -> Option<String>) -> Vec<String> {
    let of = |tag: TagId, else_: &str| name(tag).unwrap_or_else(|| else_.to_owned());
    let line = |(what, count): (What, usize)| match what {
        What::Objects(Lacks::Layer { shader, moves, .. }) => {
            let (layers, are) = if count == 1 { ("layer", "is") } else { ("layers", "are") };
            let moving = if moves { "moving " } else { "" };
            format!("{count} {moving}{layers} of {} {are} not drawn", of(shader, "a material"))
        }
        What::Objects(Lacks::Material { shader }) => format!("what is made of {} is not drawn", of(shader, "one material")),
        What::Objects(Lacks::Light { shader }) => {
            format!("{} has no light of its own, which only a running game gives it", of(shader, "a material"))
        }
        What::Objects(Lacks::Piece) => "a piece of it is not drawn".to_owned(),
        What::Objects(Lacks::Pose) => "it stands at rest, as its pose is of another model".to_owned(),
        What::Objects(Lacks::Object) => "one of the things in it is not drawn".to_owned(),
        What::Paint(Some(bitmap)) => format!("what is painted on {} does not show", of(bitmap, "one of its pictures")),
        What::Paint(None) => "what is painted on its pictures does not show".to_owned(),
        What::Behind => "a part of what is behind it is not drawn".to_owned(),
        What::Late => "a part of it was not ready".to_owned(),
    };
    grouped(lacks).into_iter().map(line).collect()
}

/// The line under a picture that lacks `words`; none when it lacks nothing.
pub fn said(words: &[String]) -> Option<String> {
    let (first, rest) = words.split_first()?;
    Some(match rest {
        [] => format!("Not as in the game: {first}"),
        [second] => format!("Not as in the game: {first}, {second}"),
        more => format!("Not as in the game: {first}, and {} more under Notes in Problems", more.len()),
    })
}

/// Whether `why` was written for a person: it has no address, no value of the
/// code, no number of a piece and no path of a tag in it.
pub fn is_plain(why: &str) -> bool {
    const RAW: [&str; 9] = ["0x", "{", "section", "(layer ", "layer-", "::", "(\"", "objects: ", "\\"];
    !RAW.iter().any(|raw| why.contains(raw))
}

/// `why` the game's renderer refuses a picture, for a screen.
pub fn plain_why(why: &str) -> &str {
    if is_plain(why) { why } else { "the game's renderer cannot draw this one" }
}

/// Why the plain picture stands in, for a screen.
pub fn plainly(why: &str) -> String {
    format!("Shown plainly: {}", plain_why(why))
}

impl App {
    /// [`words`] by the names of the shown map's tags.
    pub(super) fn lack_words(&self, lacks: &[Lack]) -> Vec<String> {
        words(lacks, |tag| self.leaf_of(tag))
    }

    /// The last part of the name of a tag of the shown map; none for one with
    /// no name.
    pub(super) fn leaf_of(&self, tag: TagId) -> Option<String> {
        let name = &self.shown_tags().tag(tag)?.name;
        (!name.starts_with('#')).then(|| name.rsplit('\\').next().unwrap_or(name).to_owned())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const HEADLIGHTS: TagId = TagId(0xe000_0010);

    /// A refused pass as the object stage names it.
    pub(crate) fn pass(shader: TagId, section: u32, pass: u8) -> Lack {
        let what = What::Objects(Lacks::Layer { shader, layer: 7, pass, moves: true });
        let raw = "Animation(\"animated constants: object_animation: ObjectAnimation { property: 0 }\")";
        Lack::new(what, format!("model 0xe75c05e7 section {section} part 2 pass {pass} (layer 7): {raw}"))
    }

    fn name(tag: TagId) -> Option<String> {
        (tag == HEADLIGHTS).then(|| "headlights".to_owned())
    }

    #[test]
    fn layers_are_counted_by_their_material_and_once_for_all_its_pieces() {
        let lacks = [pass(HEADLIGHTS, 108, 0), pass(HEADLIGHTS, 108, 1), pass(HEADLIGHTS, 109, 0), pass(TagId(9), 1, 0)];
        assert_eq!(words(&lacks, name), ["2 moving layers of headlights are not drawn", "1 moving layer of a material is not drawn"]);
        let still = Lack::new(What::Objects(Lacks::Layer { shader: HEADLIGHTS, layer: 1, pass: 0, moves: false }), "");
        assert_eq!(words(&[still], name), ["1 layer of headlights is not drawn"]);
    }

    /// Nothing that a screen says has the renderer's own text in it.
    #[test]
    fn no_line_holds_debug_text() {
        let shader = HEADLIGHTS;
        let layer = Lacks::Layer { shader, layer: 7, pass: 0, moves: false };
        let of = [layer, Lacks::Material { shader }, Lacks::Light { shader }, Lacks::Piece, Lacks::Pose, Lacks::Object];
        let others = [What::Paint(Some(shader)), What::Paint(None), What::Behind, What::Late];
        let raw = "model 0xe75c05e7 section 108 part 2: ObjectAnimation { property: 0 }";
        let lacks: Vec<Lack> = of.map(What::Objects).into_iter().chain(others).map(|what| Lack::new(what, raw)).collect();
        for named in [true, false] {
            let lines = words(&lacks, |tag| name(tag).filter(|_| named));
            assert_eq!(lines.len(), lacks.len());
            for n in 1..=lines.len() {
                let line = said(&lines[lines.len() - n..]).unwrap();
                assert!(is_plain(&line), "{line}");
            }
            assert!(lines.iter().all(|line| is_plain(line)), "{lines:?}");
        }
        assert_eq!(plainly(raw), "Shown plainly: the game's renderer cannot draw this one");
        assert_eq!(plainly("there is no renderer"), "Shown plainly: there is no renderer");
    }

    #[test]
    fn a_long_list_is_for_the_problems_panel() {
        let lines = ["a", "b", "c"].map(str::to_owned);
        assert_eq!(said(&[]), None);
        assert_eq!(said(&lines[..1]).unwrap(), "Not as in the game: a");
        assert_eq!(said(&lines[..2]).unwrap(), "Not as in the game: a, b");
        assert_eq!(said(&lines).unwrap(), "Not as in the game: a, and 2 more under Notes in Problems");
    }
}
