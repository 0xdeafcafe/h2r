//! The one mist over a whole level, everything lower than a height: what the
//! game's own `fog ` tag holds, by the hour, and what a fog volume draws of
//! it besides.
use key_curves::Keyed;
use serde::{Deserialize, Serialize};

use super::keys::{Held, at, colours, each, round, round_keyed};
use super::place::{Body, Number};
use super::{DriftSheets, is_plain};

/// Less of a mist than this is none of it.
const NONE: f32 = 1e-3;
/// The furthest one sees in a mist, in world units.
pub(super) const FAR: f32 = 1e4;

fn all() -> Number {
    Keyed::Fixed(1.0)
}

fn is_all(amount: &Number) -> bool {
    *amount == all()
}

/// Mist over a whole level: everything lower than a height is in it. What is
/// a [`Keyed`] may change over the day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelMist {
    /// Neither the map nor a picture has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// It lies up to here, in world units.
    pub height: Number,
    /// As [`super::AirFog::colour`].
    pub colour: Keyed<[f32; 3]>,
    /// How much it hides at the most, 0 to 1.
    pub thickest: f32,
    /// How far one sees in it, in world units.
    pub sight: Number,
    /// 0 is none of it, 1 all of it.
    #[serde(default = "all", skip_serializing_if = "is_all")]
    pub amount: Number,
    /// How far under its height it is whole; it thins out from there up.
    pub deep: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<DriftSheets>,
    /// What a fog volume draws of it besides.
    #[serde(default, skip_serializing_if = "is_plain")]
    pub body: Body,
}

/// A [`LevelMist`] at one hour, as the game's tags hold one.
#[derive(Clone, Debug, PartialEq)]
pub struct MistNow {
    pub height: f32,
    /// As a screen shows it, 0 to 1.
    pub colour: [f32; 3],
    pub thickest: f32,
    pub sight: f32,
    pub deep: f32,
    pub sheets: Option<DriftSheets>,
}

impl LevelMist {
    /// It at an hour; `None` when there is none of it then. Less of it is
    /// mist one sees further in.
    pub fn at(&self, hour: f32) -> Option<MistNow> {
        let amount = at(&self.amount, hour);
        (!self.hidden && amount > NONE).then(|| MistNow {
            height: at(&self.height, hour),
            colour: at(&self.colour, hour).map(|v| v.clamp(0.0, 1.0)),
            thickest: self.thickest,
            sight: (at(&self.sight, hour) / amount).clamp(0.1, FAR),
            deep: self.deep,
            sheets: self.sheets.clone(),
        })
    }

    /// It as it is at an hour, all day long: what a map whose tags are built
    /// for one hour takes.
    #[must_use]
    pub fn still(&self, hour: f32) -> Self {
        Self {
            height: at(&self.height, hour).into(),
            colour: at(&self.colour, hour).into(),
            sight: at(&self.sight, hour).into(),
            amount: at(&self.amount, hour).clamp(0.0, 1.0).into(),
            ..self.clone()
        }
    }

    /// Whether anything of it changes over the day.
    pub fn is_keyed(&self) -> bool {
        self.colour.is_keyed()
            || [&self.height, &self.sight, &self.amount]
                .iter()
                .any(|n| n.is_keyed())
    }

    /// The hour there is most of it. A map of the disc, whose tags hold no
    /// hours, has it as it is then, all day.
    pub fn fullest(&self) -> f32 {
        const NOON: f32 = 12.0;
        let keys = self.amount.curve().into_iter().flat_map(|c| c.keys());
        let most = keys.reduce(|a, b| if b.value > a.value { b } else { a });
        most.map_or(NOON, |k| k.at as f32)
    }

    pub(super) fn held(&self) -> Vec<Held> {
        let mut out = colours(&self.colour);
        out.extend(each("height", &self.height, -1e5, 1e5));
        out.extend(each("sight", &self.sight, 0.1, FAR));
        out.extend(each("amount", &self.amount, 0.0, 1.0));
        out.extend([
            ("thickest", self.thickest, 0.0, 1.0),
            ("deep", self.deep, 0.01, 1e3),
        ]);
        if let Some(s) = &self.sheets {
            out.extend([
                ("sheets' amount", s.amount, 0.0, 1.0),
                ("sheets' far", s.far, 0.1, 1e4),
                ("sheets' speed", s.speed, 0.0, 100.0),
            ]);
        }
        out.extend(self.body.held());
        out
    }

    pub(super) fn round(&mut self) {
        round_keyed(&mut self.colour);
        for number in [&mut self.height, &mut self.sight, &mut self.amount] {
            round_keyed(number);
        }
        let mut alone = vec![&mut self.thickest, &mut self.deep];
        if let Some(s) = &mut self.sheets {
            alone.extend([&mut s.amount, &mut s.far, &mut s.speed]);
        }
        alone.extend(self.body.numbers());
        alone.into_iter().for_each(round);
    }
}
