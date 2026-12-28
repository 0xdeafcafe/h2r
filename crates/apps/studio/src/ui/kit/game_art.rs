//! The game's own pictures for the kinds of thing somebody makes: a sound's
//! loudspeakers, a voice line's headset, a Warthog for a vehicle. They are
//! read off the person's disc ([`crate::app::App::game_art`]) and are in no
//! file of ick's. A part asks for one and [`upload`] puts it on the GPU for
//! the next frame. With no disc, and in the browser, there is none: the
//! card shows its kind's small icon.

use std::cell::Cell;

use super::card::Shown;
use super::icon::Icon;

/// What a picture stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GameArt {
    Sound,
    Voice,
    Hud,
    Film,
    GameType,
    Vehicle,
    Weapon,
    Picture,
    Level,
    Building,
    Sky,
}

thread_local! {
    static WANTED: [Cell<bool>; GameArt::LEN] = const { [const { Cell::new(false) }; GameArt::LEN] };
    static SHOWN: [Cell<Option<Shown>>; GameArt::LEN] = const { [const { Cell::new(None) }; GameArt::LEN] };
}

impl GameArt {
    pub(crate) const LEN: usize = Self::ALL.len();
    pub(crate) const ALL: [Self; 11] = [
        Self::Sound,
        Self::Voice,
        Self::Hud,
        Self::Film,
        Self::GameType,
        Self::Vehicle,
        Self::Weapon,
        Self::Picture,
        Self::Level,
        Self::Building,
        Self::Sky,
    ];

    /// The one for a card of `icon` with no picture. Only the kinds that
    /// never have one of their own: a card that waits for its vehicle's
    /// picture must not show another vehicle.
    pub(crate) fn of(icon: Icon) -> Option<Self> {
        match icon {
            Icon::Sound => Some(Self::Sound),
            Icon::Mic => Some(Self::Voice),
            Icon::Rules => Some(Self::GameType),
            _ => None,
        }
    }

    /// The one for a topic of the Guide.
    pub(crate) fn of_topic(id: &str) -> Option<Self> {
        Some(match id {
            "level" => Self::Level,
            "building" => Self::Building,
            "sky" => Self::Sky,
            "model" => Self::Vehicle,
            "colour" => Self::Picture,
            "sound" => Self::Sound,
            "voice" => Self::Voice,
            "cinematic" => Self::Film,
            "hud" => Self::Hud,
            "game-type" => Self::GameType,
            _ => return None,
        })
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Sound => "game:sound",
            Self::Voice => "game:voice",
            Self::Hud => "game:hud",
            Self::Film => "game:film",
            Self::GameType => "game:game-type",
            Self::Vehicle => "game:vehicle",
            Self::Weapon => "game:weapon",
            Self::Picture => "game:picture",
            Self::Level => "game:level",
            Self::Building => "game:building",
            Self::Sky => "game:sky",
        }
    }

    /// It, once it is read and on the GPU. Made to cover a card's picture,
    /// from three by two to sixteen by nine.
    pub(crate) fn picture(self) -> Option<Shown> {
        WANTED.with(|wanted| wanted[self as usize].set(true));
        SHOWN.with(|shown| shown[self as usize].get())
    }
}

/// Put those asked for last frame on the GPU (`Studio::frame`, which has
/// it). One that shows is looked up every frame, asked for or not: its id is
/// of the renderer of that frame, and of no other.
#[cfg(feature = "native")]
pub(crate) fn upload(gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut crate::ui::map_list::MapListUi, app: &mut crate::app::App) {
    for art in GameArt::ALL {
        let wanted = WANTED.with(|pending| pending[art as usize].replace(false));
        SHOWN.with(|shown| {
            let slot = &shown[art as usize];
            if wanted || slot.get().is_some() {
                let read = app.game_art(art);
                slot.set(read.and_then(|p| Some((pictures.picture(gpu, art.key(), &p)?, [p.width, p.height]))));
            }
        });
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn every_topic_has_one_and_a_thing_that_waits_for_its_own_has_none() {
        for topic in &crate::app::guide::TOPICS {
            assert!(GameArt::of_topic(topic.id).is_some(), "{}", topic.id);
        }
        for icon in [Icon::Vehicle, Icon::Weapon, Icon::Picture, Icon::Level, Icon::Headset] {
            assert_eq!(GameArt::of(icon), None, "{icon:?}");
        }
        for (n, art) in GameArt::ALL.into_iter().enumerate() {
            assert_eq!(art as usize, n);
            assert!(GameArt::ALL.iter().filter(|other| other.key() == art.key()).count() == 1);
        }
    }
}
