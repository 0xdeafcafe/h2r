//! Which curve, and what moves along it.

use serde::{Deserialize, Serialize};
use tags::defs::{Record, Val};

use crate::curve::{Carries, Shape};
use crate::fields::int;
use crate::view::{ItemId, List};
use crate::{Result, refuse};

/// What a curve's input can be, by the number the game keeps
/// (`crates/engine/sim-effects/src/particle/inputs.rs`). Each
/// runs from 0 to 1, but for the game time and the effect's scales.
pub const INPUTS: [&str; 17] = [
    "Particle's age",
    "Event's time when the particle was made",
    "Random, new for each particle (1)",
    "Random, new for each particle (2)",
    "Event's time",
    "Random, new for each system (1)",
    "Random, new for each system (2)",
    "Distance fade",
    "Game time in seconds",
    "Effect's first scale",
    "Effect's second scale",
    "Particle's spin",
    "Angle to the camera (1)",
    "Angle to the camera (2)",
    "Random, new for each particle (3)",
    "Random, new for each particle (4)",
    "Random, new for each marker",
];

/// The inputs each particle has its own value of.
pub const PER_PARTICLE: u32 = 0xf80f;

/// How a second value changes the curve's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    Add,
    Multiply,
}

/// An input added to a curve's value, or multiplied into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modifier {
    pub how: Combine,
    /// One of [`INPUTS`].
    pub input: u8,
}

/// What moves a curve. Each input is one of [`INPUTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drive {
    /// Along the curve.
    pub input: u8,
    /// Between the curve's two values, when it has two.
    pub range: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modifier: Option<Modifier>,
}

impl Drive {
    /// One input along the curve and nothing else.
    pub fn by(input: u8) -> Self {
        Self {
            input,
            range: 0,
            modifier: None,
        }
    }

    /// Reads a property's four words. An input past the list reads as the
    /// first, as a value nothing supplies.
    pub(crate) fn read(property: &Record) -> Result<Self> {
        let input = |name| Ok(u8::try_from(int(property, name)?).unwrap_or(0));
        let modifier = int(property, "modifier_input")?;
        let how = match int(property, "output_modifier")? {
            1 => Some(Combine::Add),
            2 => Some(Combine::Multiply),
            _ => None,
        };
        Ok(Self {
            input: input("input")?,
            range: input("range_input")?,
            modifier: how
                .zip(u8::try_from(modifier).ok())
                .map(|(how, input)| Modifier { how, input }),
        })
    }

    /// Writes what differs from what is there.
    pub(crate) fn write(&self, property: &mut Record) -> Result<()> {
        let was = Self::read(property)?;
        for input in [
            Some(self.input),
            Some(self.range),
            self.modifier.map(|m| m.input),
        ] {
            if let Some(i) = input
                && usize::from(i) >= INPUTS.len()
            {
                return refuse(format!("the game has no input {i}"));
            }
        }
        let mut put = |name: &str, v: i64| match property.get_mut(name) {
            Some(slot) => {
                *slot = Val::Int(v);
                Ok(())
            }
            None => refuse(format!("the effect has no `{name}`")),
        };
        if self.input != was.input {
            put("input", self.input.into())?;
        }
        if self.range != was.range {
            put("range_input", self.range.into())?;
        }
        if self.modifier != was.modifier {
            let (how, input) = match self.modifier {
                None => (0, -1),
                Some(m) => (
                    match m.how {
                        Combine::Add => 1,
                        Combine::Multiply => 2,
                    },
                    i64::from(m.input),
                ),
            };
            put("output_modifier", how)?;
            put("modifier_input", input)?;
        }
        Ok(())
    }

    /// The inputs it reads for a shape, a bit each.
    pub(crate) fn mask(&self, shape: &Shape) -> u32 {
        let bit = |i: u8| 1_u32.checked_shl(i.into()).unwrap_or(0);
        let mut mask = self.modifier.map_or(0, |m| bit(m.input));
        if shape.is_moving() {
            mask |= bit(self.input);
        }
        if shape.is_between() {
            mask |= bit(self.range);
        }
        mask
    }
}

/// A curve of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveName {
    // An emitter's.
    SpawnRate,
    Lifespan,
    Speed,
    Spin,
    Size,
    Tint,
    Alpha,
    ShapeSize,
    Spread,
    // A beam's.
    BeamColour,
    BeamAlpha,
    BeamWidth,
    BeamLength,
    BeamYaw,
    BeamPitch,
}

impl CurveName {
    /// An emitter's curves, in the order a person reads them.
    pub const EMITTER: [Self; 9] = [
        Self::SpawnRate,
        Self::Lifespan,
        Self::Speed,
        Self::Spin,
        Self::Size,
        Self::Tint,
        Self::Alpha,
        Self::ShapeSize,
        Self::Spread,
    ];

    pub const BEAM: [Self; 6] = [
        Self::BeamColour,
        Self::BeamAlpha,
        Self::BeamWidth,
        Self::BeamLength,
        Self::BeamYaw,
        Self::BeamPitch,
    ];

    /// Its field in the tag's definition.
    pub fn field(self) -> &'static str {
        match self {
            Self::SpawnRate => "spawn_rate",
            Self::Lifespan => "lifespan",
            Self::Speed => "initial_speed",
            Self::Spin => "spin_rate",
            Self::Size => "particle_size",
            Self::Tint => "particle_tint",
            Self::Alpha => "particle_alpha",
            Self::ShapeSize => "shape_input",
            Self::Spread => "velocity_input",
            Self::BeamColour => "colour_function",
            Self::BeamAlpha => "alpha_function",
            Self::BeamWidth => "width_function",
            Self::BeamLength => "length_function",
            Self::BeamYaw => "yaw_function",
            Self::BeamPitch => "pitch_function",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SpawnRate => "Particles made each tick",
            Self::Lifespan => "Lifespan (seconds)",
            Self::Speed => "Speed",
            Self::Spin => "Spin (degrees a second)",
            Self::Size => "Size",
            Self::Tint | Self::BeamColour => "Colour",
            Self::Alpha | Self::BeamAlpha => "Alpha",
            Self::ShapeSize => "Emitter size",
            Self::Spread => "Spread (degrees)",
            Self::BeamWidth => "Width",
            Self::BeamLength => "Length",
            Self::BeamYaw => "Yaw",
            Self::BeamPitch => "Pitch",
        }
    }

    pub fn carries(self) -> Carries {
        match self {
            Self::Tint | Self::BeamColour => Carries::Colour,
            _ => Carries::Number,
        }
    }

    /// Whether a beam has it, rather than an emitter.
    pub fn is_beam(self) -> bool {
        Self::BEAM.contains(&self)
    }

    /// The bit that has the game work it out once for the whole emitter.
    pub(crate) fn once_bit(self) -> u32 {
        match self {
            Self::Alpha => 1,
            Self::Tint => 2,
            Self::Size => 4,
            _ => 0,
        }
    }
}

/// One curve of the effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveId {
    pub item: ItemId,
    /// Which of a particle system's emitters. Left out for a beam.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emitter: Option<usize>,
    pub curve: CurveName,
}

impl CurveId {
    /// Refuses a curve its item can't have.
    pub(crate) fn check(&self) -> Result<()> {
        let good = match self.item.list {
            List::Particles => self.emitter.is_some() && !self.curve.is_beam(),
            List::Beams => self.emitter.is_none() && self.curve.is_beam(),
            List::Parts | List::Pushes => false,
        };
        if good {
            Ok(())
        } else {
            refuse(format!(
                "{} has no `{}` curve there",
                self.item,
                self.curve.field()
            ))
        }
    }
}
