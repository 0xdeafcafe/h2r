//! What the Model screen is set up for, and how the way a picture lies is
//! looked at there: what the window's tabs and tools change, and
//! `model.view` (docs/apps/studio/design/model.md).

use bitmap_edit::unwrap::Look;

use super::ViewState;
use super::laid::held::GAP;
use super::wrap_edit::WrapOp;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bench {
    #[default]
    Looks,
    Damage,
    Shape,
    Wrap,
    Bumps,
}

impl Bench {
    pub const ALL: [Self; 5] = [Self::Looks, Self::Damage, Self::Shape, Self::Wrap, Self::Bumps];
    /// Those of a render model by itself.
    pub const PLAIN: [Self; 3] = [Self::Looks, Self::Shape, Self::Wrap];

    pub fn id(self) -> &'static str {
        ["looks", "damage", "shape", "wrap", "bumps"][self as usize]
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == id)
    }

    /// The benches of a model, by itself or with looks.
    pub fn of(alone: bool) -> &'static [Self] {
        if alone { &Self::PLAIN } else { &Self::ALL }
    }
}

impl ViewState {
    pub fn bench(&self) -> Bench {
        match (self.shape, self.wrap, self.bumps, self.show_damage) {
            (true, ..) => Bench::Shape,
            (_, true, ..) => Bench::Wrap,
            (_, _, true, _) => Bench::Bumps,
            (.., true) => Bench::Damage,
            _ => Bench::Looks,
        }
    }

    pub fn set_bench(&mut self, bench: Bench) {
        let is = |b| bench == b;
        (self.shape, self.wrap, self.bumps, self.show_damage) = (is(Bench::Shape), is(Bench::Wrap), is(Bench::Bumps), is(Bench::Damage));
    }

    /// Goes to the model a weapon has in the player's `hands`, or to the
    /// one everybody else sees.
    pub fn show_hands(&mut self, hands: bool) {
        if std::mem::replace(&mut self.hands, hands) != hands {
            // What was looked at is a part of the other.
            self.orbit.go_to(None);
            self.far = None;
        }
    }

    /// Whether a weapon shows the model it has in the player's hands: Wrap
    /// alone is about either.
    pub fn in_hands(&self) -> bool {
        self.hands && self.bench() == Bench::Wrap
    }
}

/// How the way a picture lies is looked at. It is of no one model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wearing {
    pub look: Look,
    /// How much brighter the flat picture is shown, once that was said.
    pub bright: Option<f32>,
    /// Dots to a square of the Wrap checker.
    each: Option<u32>,
    /// What Lay flat uses to cut and space its new pieces.
    bends: Option<f32>,
    gap: Option<f32>,
}

/// The looks by the names the page has for them.
const LOOKS: [(&str, Look); 3] = [("picture", Look::Own), ("squares", Look::Checker), ("stretch", Look::Stretch)];

impl Wearing {
    pub(crate) const SQUARE_SIZES: [u32; 4] = [8, 16, 32, 64];
    pub(crate) const BEND_RANGE: [f32; 2] = [1.0, 180.0];
    pub(crate) const GAP_RANGE: [f32; 2] = [0.0, 40.0];
    const BEND_USUAL: f32 = 66.0;

    pub(crate) fn each(self) -> u32 {
        self.each.unwrap_or(32)
    }

    pub(crate) fn set_each(&mut self, each: u32) -> Result<(), &'static str> {
        if !Self::SQUARE_SIZES.contains(&each) {
            return Err("Each square takes 8, 16, 32 or 64 dots");
        }
        self.each = Some(each);
        Ok(())
    }

    pub(crate) fn bends(self) -> f32 {
        self.bends.unwrap_or(Self::BEND_USUAL)
    }

    pub(crate) fn gap(self) -> f32 {
        self.gap.unwrap_or(GAP)
    }

    pub(crate) fn set_bends(&mut self, angle: f32) -> Result<(), &'static str> {
        let [min, max] = Self::BEND_RANGE;
        if !(min..=max).contains(&angle) {
            return Err("Bends over takes 1 to 180 degrees");
        }
        self.bends = Some(angle);
        Ok(())
    }

    pub(crate) fn set_gap(&mut self, gap: f32) -> Result<(), &'static str> {
        let [min, max] = Self::GAP_RANGE;
        if !(min..=max).contains(&gap) {
            return Err("Gap takes 0 to 40 dots");
        }
        self.gap = Some(gap);
        Ok(())
    }

    pub(crate) fn flat(self) -> WrapOp {
        WrapOp::Flat { angle: self.bends(), gap: self.gap() }
    }

    pub fn look_id(self) -> &'static str {
        LOOKS.iter().find(|(_, l)| *l == self.look).map_or("picture", |(id, _)| id)
    }

    pub fn parse(id: &str) -> Option<Look> {
        LOOKS.iter().find(|(name, _)| *name == id).map(|(_, l)| *l)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bench_that_is_set_is_the_one_that_is_on() {
        let mut state = ViewState::default();
        for bench in Bench::ALL {
            state.set_bench(bench);
            assert_eq!(state.bench(), bench);
            assert_eq!(Bench::parse(bench.id()), Some(bench));
        }
        assert_eq!(Bench::parse("paint"), None);
        assert_eq!(Bench::of(true), [Bench::Looks, Bench::Shape, Bench::Wrap]);
    }

    #[test]
    fn what_is_in_the_hands_shows_on_wrap_alone() {
        let mut state = ViewState { hands: true, ..ViewState::default() };
        let on: Vec<Bench> = Bench::ALL
            .into_iter()
            .filter(|bench| {
                state.set_bench(*bench);
                state.in_hands()
            })
            .collect();
        assert_eq!(on, [Bench::Wrap]);
    }

    #[test]
    fn a_look_goes_by_the_words_on_its_tool() {
        for (id, look) in LOOKS {
            assert_eq!(Wearing::parse(id), Some(look));
            assert_eq!(Wearing { look, ..Wearing::default() }.look_id(), id);
        }
        assert_eq!(Wearing::parse("checker"), None);
    }
}
