//! One key, and how it gets to the next.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{is_default, value::Value};

/// How the value gets from this key to the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    /// Holds until the next key, then jumps.
    Step,
    /// A straight line.
    #[default]
    Linear,
    /// Rounds the corners at the keys and never passes a key's value on the
    /// way. Between two keys alone it is a straight line.
    Smooth,
    /// Leaves slowly, arrives at speed.
    EaseIn,
    /// Leaves at speed, arrives slowly.
    EaseOut,
    /// Leaves slowly and arrives slowly.
    EaseInOut,
    /// Follows the handles: this key's `after` and the next key's `before`.
    /// A handle that isn't there follows [`Ease::Smooth`].
    Free,
}

impl Ease {
    pub const ALL: [Ease; 7] = [
        Ease::Step,
        Ease::Linear,
        Ease::Smooth,
        Ease::EaseIn,
        Ease::EaseOut,
        Ease::EaseInOut,
        Ease::Free,
    ];

    /// The name a menu shows.
    pub fn name(self) -> &'static str {
        match self {
            Ease::Step => "Step",
            Ease::Linear => "Linear",
            Ease::Smooth => "Smooth",
            Ease::EaseIn => "Ease in",
            Ease::EaseOut => "Ease out",
            Ease::EaseInOut => "Ease in and out",
            Ease::Free => "Free",
        }
    }

    /// How far the value has come, 0 to 1, when `u` of the time has gone:
    /// a fade. Without keys around it or handles, Smooth and Free are
    /// straight lines.
    pub fn of(self, u: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Ease::Step => u.floor(),
            Ease::Linear | Ease::Smooth | Ease::Free => u,
            Ease::EaseIn => u * u,
            Ease::EaseOut => u * (2.0 - u),
            Ease::EaseInOut => u * u * (3.0 - 2.0 * u),
        }
    }

    /// The same movement run backwards.
    pub fn reversed(self) -> Self {
        match self {
            Ease::EaseIn => Ease::EaseOut,
            Ease::EaseOut => Ease::EaseIn,
            other => other,
        }
    }
}

/// A handle's end, measured from its key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handle<V> {
    /// Time from the key: nought or less on `before`, nought or more on
    /// `after`. One that reaches past the neighbouring key is shortened to
    /// it when the curve is worked out.
    pub at: f64,
    /// Value from the key's.
    pub value: V,
}

/// A value at a time, and how it gets to the next key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key<V> {
    pub at: f64,
    pub value: V,
    #[serde(default, skip_serializing_if = "is_default")]
    pub ease: Ease,
    /// Shapes the arrival, when the key before is [`Ease::Free`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Handle<V>>,
    /// Shapes the leaving, when this key is [`Ease::Free`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Handle<V>>,
    /// The handles turn by themselves. Otherwise they stay in one line.
    #[serde(default, skip_serializing_if = "is_default")]
    pub split: bool,
}

impl<V: Value> Key<V> {
    /// A key with a straight line after it.
    pub fn new(at: f64, value: V) -> Self {
        Self::eased(at, value, Ease::Linear)
    }

    pub fn eased(at: f64, value: V, ease: Ease) -> Self {
        Self {
            at,
            value,
            ease,
            before: None,
            after: None,
            split: false,
        }
    }

    /// Why a curve can't hold this key.
    pub(crate) fn check(&self) -> Result<(), Problem> {
        if !self.at.is_finite() || !self.value.is_finite() {
            return Err(Problem::NotFinite { at: self.at });
        }
        let good = |h: &Handle<V>, sign: f64| {
            h.at.is_finite() && h.value.is_finite() && h.at * sign >= 0.0
        };
        if self.before.as_ref().is_some_and(|h| !good(h, -1.0))
            || self.after.as_ref().is_some_and(|h| !good(h, 1.0))
        {
            return Err(Problem::Handle { at: self.at });
        }
        Ok(())
    }
}

/// Why a list of keys isn't a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// There are no keys.
    Empty,
    /// A time or a value isn't a finite number.
    NotFinite { at: f64 },
    /// Two keys share a time.
    Twice { at: f64 },
    /// A key in a file comes after a later one.
    Order { at: f64 },
    /// A handle isn't finite, or points through its key to the other side.
    Handle { at: f64 },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Empty => write!(f, "a curve needs at least one key"),
            Problem::NotFinite { at } => {
                write!(
                    f,
                    "the key at {at} has a time or a value that isn't a number"
                )
            }
            Problem::Twice { at } => write!(f, "two keys are at {at}"),
            Problem::Order { at } => write!(f, "the key at {at} comes after a later key"),
            Problem::Handle { at } => {
                write!(
                    f,
                    "a handle of the key at {at} points to the wrong side of it"
                )
            }
        }
    }
}

impl std::error::Error for Problem {}
