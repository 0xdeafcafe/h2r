//! How a material glows: the colours its glow picture is seen in, and how
//! it goes from the one to the other (docs/tools/shader-edit/
//! shader-documents.md, "How it glows"). The picture says where it glows
//! and how much; these are the colour that is put through it and the curve
//! that moves that.

use serde::{Deserialize, Serialize};
use tags::effects::function::{Function, FunctionType, Set};

use super::{Driver, Edit, NodeId, Part, ShaderTag, Slot, SlotKind, SlotValue};
use crate::{Refused, Result, refuse};

/// What the names of the glow's colours begin with ([`super::Names`]).
const COLOUR: &str = "Self-illumination colour";
/// How long a glow that begins to swing takes, there and back.
const USUAL: f32 = 4.0;
/// How much of its colour it has at its darkest, as one begins to swing.
const DARK: f32 = 0.3;
/// How many moments of one swing [`Glow::shades`] has.
const MOMENTS: usize = 64;

/// How the glow goes from its one colour to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Swing {
    /// It has one colour.
    Still,
    /// There and back, slower at the ends.
    Gently,
    /// There and back, as fast all the way.
    Evenly,
    /// There, and at once at the start again.
    Jumps,
    /// By a curve of its own.
    Own,
}

impl Swing {
    /// Those that can be chosen.
    pub const ALL: [Self; 4] = [Self::Still, Self::Gently, Self::Evenly, Self::Jumps];

    /// The game's wave of it (`tags::effects::function::Tables`).
    fn wave(self) -> Option<u8> {
        match self {
            Self::Gently => Some(2),
            Self::Evenly => Some(4),
            Self::Jumps => Some(6),
            Self::Still | Self::Own => None,
        }
    }

    fn of(f: &Function) -> Self {
        let plain = f.kind == FunctionType::Periodic && !f.is_ranged();
        let is = |s: &Self| s.wave() == Some(f.sub_types[0]);
        Self::ALL
            .into_iter()
            .find(|s| plain && is(s))
            .unwrap_or(Self::Own)
    }
}

/// How a material glows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Glow {
    /// The colour the picture is seen in, and the curve that moves it.
    pub slot: usize,
    pub curve: Option<usize>,
    /// What it goes through, `0xaarrggbb`, from the start of the curve to its
    /// end. One when it stays as it is.
    pub colours: Vec<u32>,
    pub swing: Swing,
    /// How long it takes to come round, when time moves it.
    pub seconds: Option<f32>,
    /// The object's own value that moves it, when that does.
    pub by: Option<String>,
    /// The colour it has at each of as many moments of one swing, as far
    /// from each other; or as the object's value goes from the least to the
    /// most. One when it stays as it is.
    pub shades: Vec<u32>,
}

fn light(c: u32) -> u32 {
    let part = |shift: u32| c >> shift & 0xff;
    299 * part(16) + 587 * part(8) + 114 * part(0)
}

impl Glow {
    /// The first of [`Self::colours`] is the darkest, not the last.
    pub fn dark_first(&self) -> bool {
        let light = |c: Option<&u32>| c.map_or(0, |c| light(*c));
        light(self.colours.first()) <= light(self.colours.last())
    }

    /// When in a swing it is darkest and when brightest, each a share of it.
    pub fn moments(&self) -> [f32; 2] {
        let all = self.shades.iter().map(|c| light(*c)).enumerate();
        let first = |(n, _): (usize, u32)| n as f32 / self.shades.len() as f32;
        let dark = all.clone().min_by_key(|(_, l)| *l).map_or(0.0, first);
        // The last of the brightest is the first that a reversed list has.
        let bright = all.rev().max_by_key(|(_, l)| *l).map_or(0.0, first);
        [dark, bright]
    }

    /// Whether `part` of it is another than it `was`. The colours of a glow
    /// that has more or fewer of them now are other ones by how it swings.
    pub fn differs(&self, was: &Glow, part: GlowPart) -> bool {
        match part {
            GlowPart::Colour(n) => {
                let of = |g: &Glow| g.colours.get(n).map(|c| c & 0x00ff_ffff);
                self.colours.len() == was.colours.len() && of(self) != of(was)
            }
            GlowPart::Swing => (self.swing, &self.by) != (was.swing, &was.by),
            GlowPart::Seconds => match (self.seconds, was.seconds) {
                (Some(now), Some(was)) => (now - was).abs() > 5e-4,
                _ => false,
            },
        }
    }
}

/// A part of how a material glows that is put back by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowPart {
    /// One of [`Glow::colours`].
    Colour(usize),
    Swing,
    Seconds,
}

/// One change of how a material glows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlowEdit {
    /// One of [`Glow::colours`], `0xrrggbb`.
    Colour {
        n: usize,
        rgb: u32,
    },
    Swing(Swing),
    /// How long it takes to come round.
    Seconds(f32),
}

fn bad(e: impl ToString) -> Refused {
    Refused(e.to_string())
}

/// How often a curve comes round while it is gone along once.
fn times(f: &Function) -> f32 {
    match f.set_values(0) {
        Some(Set::Periodic { frequency, .. }) if frequency.is_finite() && frequency > 0.0 => {
            frequency
        }
        _ => 1.0,
    }
}

impl ShaderTag {
    /// How it glows; none when nothing in it colours a glow picture.
    pub fn glow(&self) -> Option<Glow> {
        let names = self.names();
        let slot = (0..self.slots(SlotKind::Colour)).find(|n| {
            let named = names.of(Slot::new(SlotKind::Colour, *n));
            named.is_some_and(|n| n.colour && n.name.starts_with(COLOUR))
        })?;
        let Some(SlotValue::Colour(own)) = self.value(Slot::new(SlotKind::Colour, slot)) else {
            return None;
        };
        let still = Glow {
            slot,
            curve: None,
            colours: vec![own],
            swing: Swing::Still,
            seconds: None,
            by: None,
            shades: vec![own],
        };
        let Some((n, f)) = self.glow_curve(slot) else {
            return Some(still);
        };
        let (seconds, by) = match self.driver(n).ok()? {
            Driver::Time { seconds } => (Some(seconds / times(&f)), None),
            Driver::Object { function, .. } => (None, Some(function)),
        };
        let along = if by.is_none() { 1.0 / times(&f) } else { 1.0 };
        let moment = |i: usize| {
            let at = i as f32 / MOMENTS as f32 * along;
            f.output_colour(f.evaluate(at, 0.0))
        };
        Some(Glow {
            curve: Some(n),
            shades: (0..MOMENTS).map(moment).collect(),
            colours: f.colour_stops().1,
            swing: Swing::of(&f),
            seconds,
            by,
            ..still
        })
    }

    /// The curve of colours that stands in for colour `slot`.
    fn glow_curve(&self, slot: usize) -> Option<(usize, Function)> {
        let view = self.view(0).ok()?;
        let to = NodeId::Slot(Slot::new(SlotKind::Colour, slot));
        view.wires.iter().filter(|w| w.to == to).find_map(|w| {
            let NodeId::Curve(n) = w.from else {
                return None;
            };
            let f = self.curve(n).ok()?;
            (!f.colour_stops().1.is_empty()).then_some((n, f))
        })
    }

    /// The edits that put `part` of its glow back to what it `was`, to be
    /// made as one; none when it is that. A swing that is another wave keeps
    /// the colours and the time there are now. One that had stopped, or was a
    /// curve of its own, comes back whole.
    pub fn glow_back(&self, was: &ShaderTag, part: GlowPart) -> Result<Vec<Edit>> {
        let (Some(now), Some(then)) = (self.glow(), was.glow()) else {
            return refuse("this material had no colour of its own for a glow");
        };
        if !now.differs(&then, part) {
            return Ok(Vec::new());
        }
        let at = match (part, then.curve) {
            (GlowPart::Colour(n), _) => {
                let rgb = then.colours[n] & 0x00ff_ffff;
                return self.glow_edits(&GlowEdit::Colour { n, rgb });
            }
            (GlowPart::Seconds, _) => {
                let to = then.seconds.map(GlowEdit::Seconds);
                return to.map_or(Ok(Vec::new()), |to| self.glow_edits(&to));
            }
            (GlowPart::Swing, None) => return self.glow_edits(&GlowEdit::Swing(Swing::Still)),
            (GlowPart::Swing, Some(at)) => at,
        };
        let waves = then.swing != Swing::Own && then.by.is_none();
        if waves && now.colours.len() > 1 {
            return self.glow_edits(&GlowEdit::Swing(then.swing));
        }
        let (function, by) = (was.curve(at)?.to_bytes(), was.driver(at)?);
        Ok(match now.curve {
            Some(curve) => vec![Edit::Curve { curve, function }, Edit::Drive { curve, by }],
            None => vec![Edit::Animate {
                slot: Slot::new(SlotKind::Colour, now.slot),
                part: Part::Colour,
                by,
                function,
            }],
        })
    }

    /// The edits that make `change`, to be made as one.
    pub fn glow_edits(&self, change: &GlowEdit) -> Result<Vec<Edit>> {
        let Some(glow) = self.glow() else {
            return refuse("this material has no colour of its own for a glow");
        };
        let curve = glow
            .curve
            .map(|n| self.curve(n).map(|f| (n, f)))
            .transpose()?;
        Ok(match (*change, curve) {
            (GlowEdit::Colour { n, rgb }, _) if n >= glow.colours.len() => {
                return refuse(format!(
                    "it has {} of them, so there is no colour {n} (#{rgb:06x})",
                    glow.colours.len()
                ));
            }
            (GlowEdit::Colour { n, rgb }, curve) => {
                // What is beside the colour is another number's.
                let argb = glow.colours[n] & 0xff00_0000 | rgb & 0x00ff_ffff;
                match curve {
                    None => vec![Edit::Colour {
                        slot: glow.slot,
                        argb,
                    }],
                    Some((at, mut f)) => {
                        f.set_colour_stop(n, argb).map_err(bad)?;
                        vec![Edit::Curve {
                            curve: at,
                            function: f.to_bytes(),
                        }]
                    }
                }
            }
            (GlowEdit::Seconds(_), None) => {
                return refuse("its glow stays as it is: choose how it swings first");
            }
            (GlowEdit::Seconds(_), Some(_)) if glow.by.is_some() => {
                return refuse("the object moves its glow, not time: choose how it swings first");
            }
            (GlowEdit::Seconds(v), Some((at, f))) => {
                if !(v.is_finite() && v > 0.0) {
                    return refuse("it takes more than 0 seconds to come round");
                }
                let by = Driver::Time {
                    seconds: v * times(&f),
                };
                vec![Edit::Drive { curve: at, by }]
            }
            (GlowEdit::Swing(Swing::Own), _) => {
                return refuse("a curve of its own is drawn in the material");
            }
            (GlowEdit::Swing(Swing::Still), None) => Vec::new(),
            (GlowEdit::Swing(Swing::Still), Some((at, _))) => {
                let bright = if glow.dark_first() {
                    glow.colours.last()
                } else {
                    glow.colours.first()
                };
                let argb = bright.copied().unwrap_or(u32::MAX);
                let slot = glow.slot;
                vec![Edit::Stop { curve: at }, Edit::Colour { slot, argb }]
            }
            (GlowEdit::Swing(to), None) => {
                let bright = glow.colours[0];
                let part =
                    |shift: u32| ((bright >> shift & 0xff) as f32 * DARK).round() as u32 & 0xff;
                let dark = bright & 0xff00_0000 | part(16) << 16 | part(8) << 8 | part(0);
                let mut f = Function {
                    kind: FunctionType::Identity,
                    flags: 2 << 4,
                    sub_types: [0; 2],
                    range: [0.0; 2],
                    unknown_0c: [0; 8],
                    payload: Vec::new(),
                };
                waved(&mut f, to)?;
                f.set_colour_stop(0, dark).map_err(bad)?;
                f.set_colour_stop(1, bright).map_err(bad)?;
                vec![Edit::Animate {
                    slot: Slot::new(SlotKind::Colour, glow.slot),
                    part: Part::Colour,
                    by: Driver::Time { seconds: USUAL },
                    function: f.to_bytes(),
                }]
            }
            (GlowEdit::Swing(to), Some((at, mut f))) => {
                if glow.colours.len() < 2 {
                    return refuse("its curve has one colour: make it still, then have it swing");
                }
                waved(&mut f, to)?;
                let mut edits = vec![Edit::Curve {
                    curve: at,
                    function: f.to_bytes(),
                }];
                // Its time stays; what the object moved begins to go by it.
                let seconds = glow.seconds.unwrap_or(USUAL) * times(&f);
                edits.push(Edit::Drive {
                    curve: at,
                    by: Driver::Time { seconds },
                });
                edits
            }
        })
    }
}

/// Has `f` go as `to` does, its colours as they were.
fn waved(f: &mut Function, to: Swing) -> Result<()> {
    let Some(wave) = to.wave() else {
        return refuse("that is not a wave");
    };
    if f.kind != FunctionType::Periodic {
        *f = f.with_kind(FunctionType::Periodic).map_err(bad)?;
    }
    // One set, by one wave.
    f.flags &= !1;
    f.sub_types = [wave; 2];
    Ok(())
}
