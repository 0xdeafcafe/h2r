//! The editor attributes of a definition: units, titles and the words that
//! give a label or an axis. Each has a closed word list or a single-line
//! text check, so a wrong word fails the parse
//! (`docs/formats/tags/tag-definitions.md`, "Editor attributes").

/// The unit of a numeric field (`unit=<word>`). The value is stored in the
/// tag as this unit says; `Degrees` and `DegreesPerSecond` are stored in
/// radians and shown in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unit {
    Seconds,
    Ticks,
    WorldUnits,
    WorldUnitsPerSecond,
    Degrees,
    DegreesPerSecond,
    Fraction,
    Percent,
    Pixels,
    Count,
    Index,
}

impl Unit {
    /// Every unit, in the order the docs list them.
    pub const ALL: [Unit; 11] = [
        Unit::Seconds,
        Unit::Ticks,
        Unit::WorldUnits,
        Unit::WorldUnitsPerSecond,
        Unit::Degrees,
        Unit::DegreesPerSecond,
        Unit::Fraction,
        Unit::Percent,
        Unit::Pixels,
        Unit::Count,
        Unit::Index,
    ];

    /// The word the definition files use.
    pub fn word(self) -> &'static str {
        match self {
            Unit::Seconds => "seconds",
            Unit::Ticks => "ticks",
            Unit::WorldUnits => "world_units",
            Unit::WorldUnitsPerSecond => "world_units_per_second",
            Unit::Degrees => "degrees",
            Unit::DegreesPerSecond => "degrees_per_second",
            Unit::Fraction => "fraction",
            Unit::Percent => "percent",
            Unit::Pixels => "pixels",
            Unit::Count => "count",
            Unit::Index => "index",
        }
    }

    /// The unit a definition word names.
    pub fn from_word(word: &str) -> Option<Unit> {
        Unit::ALL.into_iter().find(|u| u.word() == word)
    }

    /// Whether the value is an angle stored in radians.
    pub fn is_angle(self) -> bool {
        matches!(self, Unit::Degrees | Unit::DegreesPerSecond)
    }
}

/// How a field is shown in a rich editor (`view=<word>`): the stored form
/// of a colour, or a function blob. The list is closed; a field gets a
/// word only with evidence of its form, which goes in its meaning text
/// (`docs/apps/studio/rich-editors.md`, "One seam for every rich view").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldView {
    /// `f32[3]` colour, 0 to 1.
    Rgb,
    /// `f32[4]` colour, alpha first.
    Argb,
    /// Packed 32-bit colour, top byte unused.
    Rgb8,
    /// Packed 32-bit colour, alpha in the top byte.
    Argb8,
    /// Packed 32-bit colour, top byte unused (a tag's own `x` byte).
    Xrgb8,
    /// `f32[3]` colour with values above 1.
    HdrRgb,
    /// A function blob in a data reference.
    Function,
}

impl FieldView {
    /// Every word, in the order the docs list them.
    pub const ALL: [FieldView; 7] = [
        FieldView::Rgb,
        FieldView::Argb,
        FieldView::Rgb8,
        FieldView::Argb8,
        FieldView::Xrgb8,
        FieldView::HdrRgb,
        FieldView::Function,
    ];

    /// The word the definition files use.
    pub fn word(self) -> &'static str {
        match self {
            FieldView::Rgb => "rgb",
            FieldView::Argb => "argb",
            FieldView::Rgb8 => "rgb8",
            FieldView::Argb8 => "argb8",
            FieldView::Xrgb8 => "xrgb8",
            FieldView::HdrRgb => "hdr_rgb",
            FieldView::Function => "function",
        }
    }

    /// The view a definition word names.
    pub fn from_word(word: &str) -> Option<FieldView> {
        FieldView::ALL.into_iter().find(|v| v.word() == word)
    }

    /// Whether the view is a colour.
    pub fn is_colour(self) -> bool {
        !matches!(self, FieldView::Function)
    }
}

/// What names an element of a block, or the kind of a group or struct
/// (`title=`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    /// Fixed words: the kind of a group or struct (`Weapon`).
    Text(String),
    /// The element field whose value titles each element of a block.
    Field(String),
}

/// The words a group's `applies=` may take, the live-write timings.
pub fn applies_word(word: &str) -> Option<&'static str> {
    ["frame", "use", "creation"]
        .into_iter()
        .find(|w| *w == word)
}

/// Whether `text` is fit for a label or title: not empty, no space at
/// either end, no double space, no control character.
pub fn check_text(text: &str) -> Result<(), &'static str> {
    if text.is_empty() {
        Err("is empty")
    } else if text.trim() != text {
        Err("has a space at an end")
    } else if text.contains("  ") {
        Err("has a double space")
    } else if text.chars().any(char::is_control) {
        Err("has a control character")
    } else {
        Ok(())
    }
}

/// Whether `word` can stand as an axis letter or a field name: ASCII
/// letters, digits and underscores, not starting with a digit.
pub fn check_word(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The values a numeric field may take (`min=`, `max=`, `step=`), in the
/// unit its editors show: degrees for an angle (`Unit::is_angle`, stored
/// in radians), the value itself otherwise. Every component of an array
/// has the same range. A bound the definition leaves out is the storage
/// type's. `step` is the increment a slider moves by; a value off the step
/// is not out of range.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
}

impl Range {
    /// Whether `value`, in the shown unit, is below `min` or above `max`.
    /// A value the definition does not bound (NaN aside) is in range.
    pub fn outside(&self, value: f64) -> bool {
        if value.is_nan() {
            return self.min.is_some() || self.max.is_some();
        }
        self.min.is_some_and(|m| value < m) || self.max.is_some_and(|m| value > m)
    }

    /// Whether it bounds anything (a `step` alone does not).
    pub fn bounds(&self) -> bool {
        self.min.is_some() || self.max.is_some()
    }

    /// The range in words: `0 to 1`, `at least 0`, `at most 90`, with the
    /// unit's word when there is one (`0 to 180 degrees`).
    pub fn words(&self, unit: Option<Unit>) -> String {
        let n = |x: f64| {
            let s = format!("{x}");
            s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
        };
        let span = match (self.min, self.max) {
            (Some(a), Some(b)) => format!("{} to {}", n(a), n(b)),
            (Some(a), None) => format!("at least {}", n(a)),
            (None, Some(b)) => format!("at most {}", n(b)),
            (None, None) => "any value".to_owned(),
        };
        match unit {
            Some(u) => format!("{span} {}", u.word().replace('_', " ")),
            None => span,
        }
    }

    /// Parses the `min=`, `max=` and `step=` values of a field of the given
    /// storage (`int`: an integer of `bytes`, `signed`; else a float).
    /// `None` when none is given. A bound is a finite number, `min` not
    /// above `max`, `step` above zero; an integer field's bounds are whole
    /// numbers its storage holds.
    pub fn parse(
        min: Option<&str>,
        max: Option<&str>,
        step: Option<&str>,
        int: Option<(u8, bool)>,
    ) -> Result<Option<Range>, String> {
        if min.is_none() && max.is_none() && step.is_none() {
            return Ok(None);
        }
        let num = |key: &str, v: Option<&str>| -> Result<Option<f64>, String> {
            let Some(v) = v else { return Ok(None) };
            let x: f64 = v.parse().map_err(|_| format!("{key}={v}: a number"))?;
            if !x.is_finite() {
                return Err(format!("{key}={v}: a finite number"));
            }
            Ok(Some(x))
        };
        let r = Range { min: num("min", min)?, max: num("max", max)?, step: num("step", step)? };
        if let (Some(a), Some(b)) = (r.min, r.max)
            && a > b
        {
            return Err(format!("min={a} is above max={b}"));
        }
        if r.step.is_some_and(|s| s <= 0.0) {
            return Err("step needs a number above 0".to_owned());
        }
        if let Some((bytes, signed)) = int {
            let bits = 8 * u32::from(bytes);
            let (lo, hi) = if signed {
                (-(2f64.powi(bits as i32 - 1)), 2f64.powi(bits as i32 - 1) - 1.0)
            } else {
                (0.0, 2f64.powi(bits as i32) - 1.0)
            };
            for (key, v) in [("min", r.min), ("max", r.max), ("step", r.step)] {
                if let Some(x) = v {
                    if x.fract() != 0.0 {
                        return Err(format!("{key}={x}: an integer field takes whole numbers"));
                    }
                    if key != "step" && !(lo..=hi).contains(&x) {
                        return Err(format!("{key}={x}: outside the field's storage ({lo} to {hi})"));
                    }
                }
            }
        }
        Ok(Some(r))
    }
}
