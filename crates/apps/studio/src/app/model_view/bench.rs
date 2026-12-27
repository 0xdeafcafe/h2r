//! What the Model screen is set up for, and how the way a picture lies is
//! looked at there: what the window's tabs and tools change, and
//! `model.view` (docs/apps/studio/design/model.md).

#[cfg(feature = "native")]
use bitmap_edit::unwrap::Look;

#[cfg(feature = "native")]
use super::ModelView;
use super::ViewState;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bench {
    #[default]
    Looks,
    Damage,
    Shape,
    Bumps,
}

impl Bench {
    pub const ALL: [Self; 4] = [Self::Looks, Self::Damage, Self::Shape, Self::Bumps];
    /// Those of a render model by itself.
    pub const PLAIN: [Self; 2] = [Self::Looks, Self::Shape];

    pub fn id(self) -> &'static str {
        ["looks", "damage", "shape", "bumps"][self as usize]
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
        match (self.shape, self.bumps, self.show_damage) {
            (true, ..) => Bench::Shape,
            (_, true, _) => Bench::Bumps,
            (.., true) => Bench::Damage,
            _ => Bench::Looks,
        }
    }

    pub fn set_bench(&mut self, bench: Bench) {
        (self.shape, self.bumps, self.show_damage) = (bench == Bench::Shape, bench == Bench::Bumps, bench == Bench::Damage);
    }
}

/// How the way a picture lies is looked at. It is of no one model, and the
/// browser shows no such way.
#[cfg(feature = "native")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wearing {
    pub look: Look,
    /// How much brighter the flat picture is shown, once that was said.
    pub bright: Option<f32>,
    /// Its pane is to come to the front.
    pub asked: bool,
}

/// The looks by the names the page has for them.
#[cfg(feature = "native")]
const LOOKS: [(&str, Look); 3] = [("picture", Look::Own), ("squares", Look::Checker), ("stretch", Look::Stretch)];

#[cfg(feature = "native")]
impl Wearing {
    pub fn look_id(self) -> &'static str {
        LOOKS.iter().find(|(_, l)| *l == self.look).map_or("picture", |(id, _)| id)
    }

    pub fn parse(id: &str) -> Option<Look> {
        LOOKS.iter().find(|(name, _)| *name == id).map(|(_, l)| *l)
    }
}

#[cfg(feature = "native")]
impl ModelView {
    /// The pane that shows how a picture lies was asked for, once.
    pub(crate) fn wrap_asked(&mut self) -> bool {
        std::mem::take(&mut self.wearing.asked)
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
        assert_eq!(Bench::of(true), [Bench::Looks, Bench::Shape]);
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
