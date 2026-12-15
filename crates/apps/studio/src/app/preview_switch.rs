//! **In game** (docs/apps/studio/game-view.md, "The one session"):
//! the document form of `game.preview`, run against the one session.
//!
//! The window's button ([`Action::PreviewInGame`]) leaves an ask that
//! [`crate::api::Api::run_preview_asks`] runs between frames. There is no
//! per-document destination: a preview goes to the session, or is refused.
//!
//! [`Action::PreviewInGame`]: super::Action::PreviewInGame

use map::FourCC;
use serde_json::{Value, json};

use super::kinds;
use super::{App, Doc, Pick};

/// What `game.preview` is asked for a document: its `what` and `target`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamePreview {
    pub what: &'static str,
    pub target: Option<String>,
}

impl GamePreview {
    /// The params of the `game.preview` call.
    pub fn params(&self) -> Value {
        let mut p = json!({"what": self.what});
        if let Some(t) = &self.target {
            p["target"] = json!(t);
        }
        p
    }
}

/// The preview's state: the ask the window's button left, and the last job.
#[derive(Debug, Default)]
pub struct PreviewSwitch {
    /// A **Preview in game** click waiting for the API to run it.
    pub ask: Option<Doc>,
    /// The id of the last job a click started.
    pub last_job: Option<u64>,
    pub report: Option<Value>,
    pub focus_game: bool,
}

pub(crate) enum Route {
    Paired(GamePreview),
    Rules,
}

/// The `game.preview` a tag of `group` and `name` takes, or why its kind
/// has none.
pub fn plan_for_tag(group: FourCC, name: &str) -> Result<GamePreview, String> {
    let id = kinds::group_id(group);
    Ok(match &group.0 {
        b"weap" => GamePreview {
            what: "weapon",
            target: Some(name.to_owned()),
        },
        b"vehi" | b"bipd" | b"scen" | b"eqip" => GamePreview {
            what: "object",
            target: Some(format!("{id}:{name}")),
        },
        b"wgit" | b"wgtz" => GamePreview {
            what: "ui",
            target: Some(super::tag_tree::leaf(name).to_owned()),
        },
        b"nhdt" => GamePreview {
            what: "hud",
            target: None,
        },
        b"snd!" => GamePreview {
            what: "sound",
            target: Some(name.to_owned()),
        },
        b"lsnd" | b"ugh!" => {
            return Err("audio.play starts snd! tags: preview a snd! of it".into());
        }
        b"jmad" => {
            return Err(
                "an animation plays on an object: game.preview {what: animation, target: the object's tag, animation: its name}"
                    .into(),
            );
        }
        b"proj" | b"hlmt" | b"mode" | b"coll" | b"phmo" => {
            return Err(format!(
                "a {id} has no preview of its own in the game: preview the weapon, vehicle or scenery that uses it"
            ));
        }
        _ => {
            return Err(format!(
                "{} tags have no preview in the game",
                kinds::kind(group).label
            ));
        }
    })
}

impl App {
    /// A session is connected.
    fn game_paired(&self) -> bool {
        self.pairing
            .published
            .as_ref()
            .is_some_and(|s| s["state"] == "connected")
    }

    /// The `game.preview` a document's kind takes.
    pub fn game_preview(&self, doc: Doc) -> Result<GamePreview, String> {
        match doc {
            Doc::Package => Err("use Play in the package document".into()),
            Doc::Tag(id) => {
                let t = self.tags.tag(id).ok_or("the tag is not in the open scenario")?;
                plan_for_tag(t.group, &t.name)
            }
            Doc::Hud => Ok(GamePreview {
                what: "hud",
                target: None,
            }),
            Doc::Ui => Ok(GamePreview {
                what: "ui",
                target: match &self.ui_screens.pick {
                    Some(Pick::Native { screen, .. }) => Some(screen.clone()),
                    _ => None,
                },
            }),
            Doc::Map => Err("a map previews in the Scene tab; Playtests and Simulations runs it in the game".into()),
            Doc::Rules => Err(
                "a script reloads into Studio's own game".into(),
            ),
            Doc::Skulls | Doc::Campaigns | Doc::GameVariants | Doc::GameContent => Err(
                "a skull set or a campaign has no preview: Play from here starts a mission".into(),
            ),
            Doc::Voice => Err(
                "a voice has no preview in the game: a line previews as the sound it replaces".into(),
            ),
            Doc::Forge => Err(
                "a map variant plays in Studio's own game in Forge: Start in Forge in its window (game.start {forge: true})".into(),
            ),
            Doc::SourceAsset(_) => Err("Build the package and open a scenario containing this asset".into()),
            Doc::Playlists => Err(
                "a playlist file has no preview in the game: Playtests and Simulations runs it".into(),
            ),
        }
    }

    pub(crate) fn preview_route(&self, doc: Doc) -> Result<Route, String> {
        match doc {
            Doc::Rules => Ok(Route::Rules),
            _ => self.game_preview(doc).map(Route::Paired),
        }
    }

    pub(crate) fn in_game_available(&self, doc: Doc) -> Result<(), String> {
        let route = self.preview_route(doc)?;
        match route {
            Route::Paired(plan) => {
                if !self.game_paired() {
                    return Err("no game session: start one (game.start) or connect (game.list, game.connect)".into());
                }
                if plan.what != "ui"
                    && self.pairing.published.as_ref().is_some_and(|s| s["paused"] == true)
                {
                    return Err("the paired game is paused: resume it (game.control) to preview".into());
                }
                Ok(())
            }
            Route::Rules if self.pairing.link.as_ref().is_some_and(|l| l.own.is_some()) => Ok(()),
            _ => {
                let link = self.pairing.link.as_deref().ok_or("the Game panel is not ready")?;
                match crate::play::pair::Request::StartOwn.refusal(link) {
                    Some(why) => Err(why.into()),
                    None => Ok(()),
                }
            }
        }
    }

    /// [`Action::PreviewInGame`]: leave an ask for the front document,
    /// or say why its kind has none.
    ///
    /// [`Action::PreviewInGame`]: super::Action::PreviewInGame
    pub(super) fn preview_in_game(&mut self, doc: Option<Doc>) {
        self.sync_tabs();
        let Some(doc) = doc.or_else(|| self.front_doc()) else {
            return self.error("no document is open to preview");
        };
        match self.in_game_available(doc) {
            Ok(()) => self.preview.ask = Some(doc),
            Err(why) => self.error(why),
        }
    }
}
