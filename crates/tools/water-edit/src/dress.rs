//! One of the looks every map has given to water by a share, with a second one
//! mixed in, its parts one by one, and plain words that change a look: "rough
//! and dark" (docs/apps/studio/water-and-sky.md, "The Water tool").

use serde::{Deserialize, Serialize};

use crate::{Foam, Look, Waves};

/// What a look is made of, each of which can be locked, in the order a pane
/// has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Colour,
    Clear,
    Waves,
    WaveLength,
    WaveSpeed,
    Ripples,
    FoamEdges,
    FoamCrests,
    Shine,
}

impl Part {
    pub const ALL: [Part; 9] = [
        Part::Colour,
        Part::Clear,
        Part::Waves,
        Part::WaveLength,
        Part::WaveSpeed,
        Part::Ripples,
        Part::FoamEdges,
        Part::FoamCrests,
        Part::Shine,
    ];

    /// What a pane calls it.
    pub fn label(self) -> &'static str {
        match self {
            Part::Colour => "Colour",
            Part::Clear => "Clear to",
            Part::Waves => "Waves",
            Part::WaveLength => "Wave length",
            Part::WaveSpeed => "Wave speed",
            Part::Ripples => "Ripples",
            Part::FoamEdges => "Foam at edges",
            Part::FoamCrests => "Foam on crests",
            Part::Shine => "Shine",
        }
    }

    /// What the agent API and a file call it.
    pub fn key(self) -> &'static str {
        match self {
            Part::Colour => "colour",
            Part::Clear => "clear",
            Part::Waves => "waves",
            Part::WaveLength => "wave-length",
            Part::WaveSpeed => "wave-speed",
            Part::Ripples => "ripples",
            Part::FoamEdges => "foam-edges",
            Part::FoamCrests => "foam-crests",
            Part::Shine => "shine",
        }
    }

    pub fn named(key: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|part| part.key().eq_ignore_ascii_case(key.trim()))
    }

    fn differs(self, a: &Look, b: &Look) -> bool {
        match self {
            Part::Colour => a.colour != b.colour,
            Part::Clear => a.clarity != b.clarity,
            Part::Waves => a.waves.height != b.waves.height,
            Part::WaveLength => a.waves.length != b.waves.length,
            Part::WaveSpeed => a.waves.speed != b.waves.speed,
            Part::Ripples => a.ripples != b.ripples,
            Part::FoamEdges => (a.foam.amount, a.foam.width) != (b.foam.amount, b.foam.width),
            Part::FoamCrests => a.foam.crests != b.foam.crests,
            Part::Shine => a.shine != b.shine,
        }
    }

    /// Gives `to` this part of `from`.
    pub fn take(self, to: &mut Look, from: &Look) {
        match self {
            Part::Colour => to.colour = from.colour,
            Part::Clear => to.clarity = from.clarity,
            Part::Waves => to.waves.height = from.waves.height,
            Part::WaveLength => to.waves.length = from.waves.length,
            Part::WaveSpeed => to.waves.speed = from.waves.speed,
            Part::Ripples => to.ripples = from.ripples,
            Part::FoamEdges => (to.foam.amount, to.foam.width) = (from.foam.amount, from.foam.width),
            Part::FoamCrests => to.foam.crests = from.foam.crests,
            Part::Shine => to.shine = from.shine,
        }
    }
}

/// The parts in which `now` is not as it was `left`.
pub fn changed(left: &Look, now: &Look) -> Vec<Part> {
    Part::ALL.into_iter().filter(|part| part.differs(left, now)).collect()
}

/// How a look of the map was picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    /// The look of the map it is about, by its name.
    pub look: String,
    /// 0 is plain, still water, 1 all of the look.
    pub strong: f32,
    /// A second look every map has, and the share of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<(String, f32)>,
}

/// The share of a second look when nobody says.
pub const USUAL_SHARE: f32 = 0.2;

impl Wear {
    /// All of `look` and nothing else.
    pub fn whole(look: &str) -> Wear {
        Wear { look: look.to_owned(), strong: 1.0, mix: None }
    }

    /// What it comes to. None for a look of the map's own that is named after
    /// none of the ones every map has.
    pub fn made(&self) -> Option<Look> {
        let mut to = Look::preset_of(&self.look)?;
        if let Some((other, share)) = &self.mix {
            to = to.towards(&Look::preset(other)?, *share);
        }
        let made = Look::preset(STILL)?.towards(&to, self.strong);
        Some(Look { name: self.look.clone(), shore: to.shore, ..made })
    }
}

/// The look with nothing in it.
const STILL: &str = "plain";

fn mix(a: f32, b: f32, t: f32) -> f32 {
    if t <= 0.0 { a } else if t >= 1.0 { b } else { a + (b - a) * t }
}

impl Look {
    /// The look every map has that is called `name`.
    pub fn preset(name: &str) -> Option<Look> {
        Look::presets().into_iter().find(|look| look.name == name)
    }

    /// The one that `name` is, or is a numbered copy of: `sea 2` is a sea.
    pub fn preset_of(name: &str) -> Option<Look> {
        let stem = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
        Look::preset(name).or_else(|| Look::preset(stem))
    }

    /// It, so far on the way to `to`. It keeps its name.
    pub fn towards(&self, to: &Look, t: f32) -> Look {
        let one = |of: fn(&Look) -> f32| mix(of(self), of(to), t);
        Look {
            name: self.name.clone(),
            colour: std::array::from_fn(|c| mix(self.colour[c], to.colour[c], t)),
            clarity: one(|l| l.clarity),
            waves: Waves { height: one(|l| l.waves.height), length: one(|l| l.waves.length), speed: one(|l| l.waves.speed) },
            ripples: one(|l| l.ripples),
            foam: Foam { width: one(|l| l.foam.width), amount: one(|l| l.foam.amount), crests: one(|l| l.foam.crests) },
            // What is no number is the nearer one's.
            shore: if t < 0.5 { self.shore } else { to.shore },
            shine: one(|l| l.shine),
            // A material is drawn in place of the numbers, so the numbers need
            // it gone. One cannot be blended.
            material: if t < 0.5 { self.material.clone() } else { to.material.clone() },
        }
    }
}

/// What plain words came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// A look every map has, by its name.
    pub look: Option<&'static str>,
    changes: Vec<Change>,
    /// The words that mean nothing here, as they were written.
    pub unknown: Vec<String>,
}

type Change = fn(&mut Look);

impl Said {
    pub fn is_empty(&self) -> bool {
        self.look.is_none() && self.changes.is_empty()
    }

    /// `look` with what was said of it.
    pub fn of(&self, look: &Look) -> Look {
        let mut next = look.clone();
        for change in &self.changes {
            change(&mut next);
        }
        next.colour = next.colour.map(|v| v.clamp(0.0, 1.0));
        next.clarity = next.clarity.clamp(0.05, 60.0);
        next.waves.height = next.waves.height.clamp(0.0, 4.0);
        next.waves.length = next.waves.length.clamp(0.2, 60.0);
        next.waves.speed = next.waves.speed.clamp(0.0, 20.0);
        next.ripples = next.ripples.clamp(0.0, 1.0);
        next.foam.amount = next.foam.amount.clamp(0.0, 1.0);
        next.foam.crests = next.foam.crests.clamp(0.0, 1.0);
        next.shine = next.shine.clamp(0.0, 1.0);
        next
    }

    /// The unknown words as one line, or none.
    pub fn problem(&self) -> Option<String> {
        let words: Vec<String> = self.unknown.iter().map(|word| format!("\u{201c}{word}\u{201d}")).collect();
        let (last, first) = words.split_last()?;
        let named = if first.is_empty() { last.clone() } else { format!("{} and {last}", first.join(", ")) };
        let what = if self.is_empty() { "Nothing was changed: I do not know" } else { "I do not know" };
        Some(format!("{what} {named}. Try a water and how it is, such as \u{201c}rough and dark\u{201d}"))
    }
}

/// The names of looks that are more than one word go first.
const LOOKS: &[(&[&str], &str)] = &[
    (&["halo", "3", "water"], "halo 3 water"),
    (&["halo", "3"], "halo 3 water"),
    (&["ice", "melt"], "ice melt"),
    (&["sea"], "sea"),
    (&["ocean"], "sea"),
    (&["lake"], "lake"),
    (&["river"], "river"),
    (&["stream"], "river"),
    (&["marsh"], "marsh"),
    (&["swamp"], "marsh"),
    (&["ice"], "ice melt"),
    (&["shallows"], "shallows"),
    (&["shallow"], "shallows"),
    (&["plain"], "plain"),
];

/// Words that only join others.
const JOINS: &[&str] = &["a", "an", "the", "and", "with", "but", "water", "it", "make", "more", "of"];

/// How `look` is with its colour of this hue, as light as it was.
fn hued(look: &mut Look, hue: [f32; 3]) {
    let light = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let by = light(look.colour) / light(hue);
    look.colour = hue.map(|v| v * by);
}

fn change_of(word: &str) -> Option<Change> {
    let change: Change = match word {
        "rough" | "stormy" | "wild" => |l| {
            l.waves.height = (l.waves.height * 1.8).max(0.4);
            l.foam.crests = l.foam.crests.max(0.35);
        },
        "choppy" => |l| {
            l.waves.height = (l.waves.height * 1.3).max(0.2);
            l.waves.length *= 0.6;
            l.ripples = l.ripples.max(0.7);
        },
        "calm" | "still" | "quiet" | "flat" => |l| {
            l.waves.height *= 0.2;
            l.ripples *= 0.5;
            l.foam.crests = 0.0;
        },
        "dark" | "deep" => |l| l.colour = l.colour.map(|v| v * 0.5),
        "light" | "bright" | "pale" => |l| l.colour = l.colour.map(|v| v * 1.7),
        "clear" | "clean" => |l| l.clarity *= 2.0,
        "murky" | "muddy" | "cloudy" | "dirty" => |l| l.clarity *= 0.3,
        "foamy" => |l| {
            l.foam.amount = l.foam.amount.max(0.85);
            l.foam.width = l.foam.width.max(1.5);
        },
        "shiny" | "glassy" => |l| {
            l.shine = l.shine.max(0.15);
            l.ripples *= 0.5;
        },
        "dull" | "matt" => |l| l.shine *= 0.3,
        "fast" | "quick" => |l| l.waves.speed *= 1.8,
        "slow" => |l| l.waves.speed *= 0.5,
        "blue" => |l| hued(l, [0.02, 0.08, 0.16]),
        "green" => |l| hued(l, [0.02, 0.1, 0.04]),
        "teal" | "turquoise" => |l| hued(l, [0.01, 0.1, 0.1]),
        "brown" => |l| hued(l, [0.09, 0.055, 0.02]),
        "grey" | "gray" => |l| hued(l, [0.07, 0.075, 0.08]),
        "red" => |l| hued(l, [0.14, 0.015, 0.012]),
        _ => return None,
    };
    Some(change)
}

/// What `words` ask of water: "rough and dark", "a clear green lake".
pub fn read(words: &str) -> Said {
    let trimmed = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
    let mut left: Vec<String> = words.split_whitespace().map(trimmed).filter(|word| !word.is_empty()).collect();
    let mut said = Said::default();
    for (named, look) in LOOKS {
        let is = |w: &[String]| w.iter().zip(*named).all(|(a, b)| a.eq_ignore_ascii_case(b));
        if let Some(at) = left.windows(named.len()).position(is) {
            left.drain(at..at + named.len());
            said.look = Some(*look);
            break;
        }
    }
    for word in left {
        let low = word.to_ascii_lowercase();
        match change_of(&low) {
            Some(change) => said.changes.push(change),
            None if JOINS.contains(&low.as_str()) => {}
            None => said.unknown.push(word),
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Waters;

    fn named(name: &str) -> Look {
        Look::preset(name).unwrap()
    }

    #[test]
    fn all_of_a_look_is_that_look_and_none_of_it_is_still_water() {
        for look in Look::presets() {
            assert_eq!(Wear::whole(&look.name).made(), Some(look.clone()));
            let none = Wear { strong: 0.0, ..Wear::whole(&look.name) }.made().unwrap();
            assert_eq!(Look { name: STILL.into(), ..none }, named(STILL));
        }
        assert_eq!(Wear::whole("tar").made(), None);
        assert_eq!(Wear::whole("sea 2").made(), Some(Look { name: "sea 2".into(), ..named("sea") }));
    }

    #[test]
    fn a_share_of_another_lies_between_the_two() {
        let made = Wear { mix: Some(("ice melt".into(), 0.2)), ..Wear::whole("sea") }.made().unwrap();
        let (sea, ice) = (named("sea"), named("ice melt"));
        assert!(made.clarity > sea.clarity && made.clarity < ice.clarity);
        assert!(made.waves.height < sea.waves.height && made.waves.height > ice.waves.height);
        assert_eq!(made.name, "sea");
    }

    #[test]
    fn each_part_is_told_apart_and_put_back() {
        let (sea, marsh) = (named("sea"), named("marsh"));
        assert!(changed(&sea, &sea).is_empty());
        for part in Part::ALL {
            let mut next = sea.clone();
            part.take(&mut next, &Look { shine: 0.5, ..marsh.clone() });
            assert_eq!(changed(&sea, &next), [part]);
            part.take(&mut next, &sea);
            assert_eq!(next, sea);
            assert_eq!(Part::named(part.key()), Some(part));
            assert_eq!(serde_json::to_value(part).unwrap(), part.key());
        }
    }

    #[test]
    fn words_change_a_look_and_name_what_they_do_not_know() {
        let said = read("Rough and dark");
        let (lake, made) = (named("lake"), said.of(&named("lake")));
        assert!(said.look.is_none() && said.unknown.is_empty());
        assert!(made.waves.height > lake.waves.height && made.colour[1] < lake.colour[1]);
        let said = read("a clear green sea with penguins");
        assert_eq!((said.look, said.unknown.as_slice()), (Some("sea"), &["penguins".to_owned()][..]));
        let made = said.of(&named("sea"));
        assert!(made.colour[1] > made.colour[2] && made.clarity > named("sea").clarity);
        assert!(read("elephants").is_empty() && read("elephants").problem().is_some());
        assert!(LOOKS.iter().all(|(_, look)| Look::preset(look).is_some()));
    }

    #[test]
    fn whatever_is_said_a_map_takes_it() {
        for word in ["rough", "choppy", "calm", "dark", "pale", "clear", "murky", "foamy", "glassy", "dull", "fast", "slow", "blue", "green", "teal", "brown", "grey", "red"] {
            let said = read(&[word; 6].join(" "));
            for look in Look::presets() {
                let look = said.of(&look);
                Waters::default().apply(&crate::Op::PutLook { look, at: None }).unwrap();
            }
        }
    }
}
