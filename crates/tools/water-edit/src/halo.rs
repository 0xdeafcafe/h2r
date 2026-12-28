//! Whose water it is: each Halo draws water its own way, and any of them can
//! be laid in any map.

use serde::{Deserialize, Serialize};

use crate::look::{Look, Waves};

/// As clear as a look can be, in world units.
const CLEAR: f32 = 1_000.0;

/// How the tags of a level converted from Halo 1 begin.
const HALO1: &str = "halo1\\";

/// The Halo a water is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Halo {
    /// Flat, tinted, with ripples that cross. It bends nothing under it.
    Halo1,
    /// Flat and clear: what is under it wavers, and it has no colour.
    Halo2,
    /// Waves that rise, foam, and a bed that goes dark with depth.
    #[default]
    Halo3,
}

impl Halo {
    pub const ALL: [Halo; 3] = [Halo::Halo1, Halo::Halo2, Halo::Halo3];

    pub fn name(self) -> &'static str {
        match self {
            Halo::Halo1 => "Halo 1",
            Halo::Halo2 => "Halo 2",
            Halo::Halo3 => "Halo 3",
        }
    }

    /// As the documents have it, and the game's water styles.
    pub fn id(self) -> &'static str {
        match self {
            Halo::Halo1 => "halo1",
            Halo::Halo2 => "halo2",
            Halo::Halo3 => "halo3",
        }
    }

    pub fn known(id: &str) -> Option<Halo> {
        Halo::ALL.into_iter().find(|of| of.id() == id)
    }

    /// What sets it apart, for a tip.
    pub fn about(self) -> &'static str {
        match self {
            Halo::Halo1 => "Flat and tinted, with ripples that cross each other",
            Halo::Halo2 => "Flat and clear: what is under it wavers",
            Halo::Halo3 => "Waves that rise and break, foam, and a bed that goes dark with depth",
        }
    }

    /// Whose new water is on the level at `scenario`, its scenario's tag, until
    /// somebody picks: Halo 1's on a level converted from Halo 1, else Halo 3's,
    /// a Halo 2 level's too.
    pub fn usual_on(scenario: &str) -> Halo {
        let start = scenario.get(..HALO1.len());
        if start.is_some_and(|start| start.eq_ignore_ascii_case(HALO1)) { Halo::Halo1 } else { Halo::Halo3 }
    }

    /// Whether it is the one a document leaves out.
    pub fn is_usual(&self) -> bool {
        *self == Halo::default()
    }

    /// Why this water has no waves and no foam; none when it has them.
    pub fn no_waves(self) -> Option<&'static str> {
        match self {
            Halo::Halo1 => Some("Halo 1 water is flat: it has no waves and no foam"),
            Halo::Halo2 => Some("Halo 2 water is flat: it has no waves and no foam"),
            Halo::Halo3 => None,
        }
    }

    /// Why this water has no colour of its own.
    pub fn no_colour(self) -> Option<&'static str> {
        (self == Halo::Halo2).then_some("Halo 2 water is clear: it has no colour of its own")
    }

    /// Why how far one sees into it is not a number here.
    pub fn no_depth(self) -> Option<&'static str> {
        match self {
            Halo::Halo1 => Some("Halo 1 water covers what is under it the same at any depth"),
            Halo::Halo2 => Some("Halo 2 water is clear all the way down"),
            Halo::Halo3 => None,
        }
    }

    /// Why how much it mirrors is not a number here.
    pub fn no_shine(self) -> Option<&'static str> {
        match self {
            Halo::Halo1 => Some("Halo 1 water mirrors the sky by its own amount"),
            Halo::Halo2 => Some("Halo 2 water mirrors the sky by its own amount"),
            Halo::Halo3 => None,
        }
    }

    /// What is left of `look` on this water: what it has no use for is out of
    /// it.
    pub fn wears(self, look: Look) -> Look {
        if self == Halo::Halo3 {
            return look;
        }
        let mut look = look;
        if self == Halo::Halo2 {
            look.clarity = CLEAR;
        }
        look.waves = Waves { height: 0.0, ..look.waves };
        (look.foam.amount, look.foam.crests) = (0.0, 0.0);
        look
    }

    /// The Halo `text` asks water of: "halo 3 water", "h2 water", "make all
    /// the water halo 1". None when it says anything else too.
    pub fn said(text: &str) -> Option<Halo> {
        let lower = text.to_lowercase().replace("halo ", "halo").replace("halo-", "halo");
        let mut of = None;
        let mut water = false;
        for word in lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
            match word {
                "halo1" | "h1" | "ce" | "haloce" => of = one(of, Halo::Halo1)?,
                "halo2" | "h2" => of = one(of, Halo::Halo2)?,
                "halo3" | "h3" => of = one(of, Halo::Halo3)?,
                "water" | "waters" => water = true,
                _ if FILLER.contains(&word) => {}
                _ => return None,
            }
        }
        of.filter(|_| water)
    }
}

/// `of` with `new` in it; none when it has another already.
fn one(of: Option<Halo>, new: Halo) -> Option<Option<Halo>> {
    match of {
        Some(was) if was != new => None,
        _ => Some(Some(new)),
    }
}

/// Words that ask for nothing of their own.
const FILLER: [&str; 24] = [
    "a", "all", "as", "every", "from", "give", "i", "in", "it", "level", "like", "make", "map", "me", "of", "please",
    "put", "set", "style", "the", "this", "to", "use", "want",
];
