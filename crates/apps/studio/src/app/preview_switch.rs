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

/// Why In game waits with no game paired, as the API says it.
const NO_SESSION: &str = "no game session: start one (game.start) or connect (game.list, game.connect)";
/// Why In game waits on a paused game, as the API says it.
const PAUSED: &str = "the paired game is paused: resume it (game.control) to preview";

/// What `game.preview` is asked for a document: its `what` and `target`.
#[derive(Clone, Debug, PartialEq)]
pub struct GamePreview {
    pub what: &'static str,
    pub target: Option<String>,
    /// How far in front of the player a sound is played; `None` plays it
    /// at them.
    pub distance: Option<f64>,
}

impl GamePreview {
    /// The params of the `game.preview` call.
    pub fn params(&self) -> Value {
        let mut p = json!({"what": self.what});
        if let Some(t) = &self.target {
            p["target"] = json!(t);
        }
        if let Some(d) = self.distance {
            p["distance"] = json!(d);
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
    /// The editor document and level when a sound preview was requested.
    pub(crate) sound_job: Option<(u64, u64)>,
    pub report: Option<Value>,
    pub focus_game: bool,
    /// The script's page asked: its match runs in a pane beside it, and the
    /// script stays in front.
    pub beside: bool,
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
            distance: None,
            target: Some(name.to_owned()),
        },
        b"vehi" | b"bipd" | b"scen" | b"eqip" => GamePreview {
            what: "object",
            distance: None,
            target: Some(format!("{id}:{name}")),
        },
        b"wgit" | b"wgtz" => GamePreview {
            what: "ui",
            distance: None,
            target: Some(super::tag_tree::leaf(name).to_owned()),
        },
        b"nhdt" => GamePreview {
            what: "hud",
            distance: None,
            target: None,
        },
        b"snd!" => GamePreview {
            what: "sound",
            distance: None,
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

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A session is connected.
    pub(crate) fn game_paired(&self) -> bool {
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
                distance: None,
                target: None,
            }),
            Doc::Ui => Ok(GamePreview {
                what: "ui",
                distance: None,
                target: match &self.ui_screens.pick {
                    Some(Pick::Native { screen, .. }) => Some(screen.clone()),
                    _ => None,
                },
            }),
            Doc::Map => Err("a map previews in the Scene tab; the World's Playtest pane runs it in the game".into()),
            Doc::Rules => Err(
                "a script reloads into ick's own game".into(),
            ),
            Doc::Skulls => Err("a skull set has no preview: Play from here starts a mission with it".into()),
            Doc::Campaigns => Err("a campaign has no preview: Play from here starts one of its missions".into()),
            Doc::GameContent => Err("Game content has no preview: open a row in its editor to preview it".into()),
            Doc::Voice => Err(
                "a voice has no preview in the game: a line previews as the sound it replaces".into(),
            ),
            Doc::Forge => Err(
                "a map variant plays in ick's own game in Forge: Start in Forge in its window (game.start {forge: true})".into(),
            ),
            Doc::Material(_) => Err("the game does not draw a material of our own yet: it shows in the Material screen's Preview".into()),
            Doc::Asset(_) => Err("a new asset plays from its Try it step".into()),
            Doc::Sound(id) => {
                let mix = self.mixes.get(id)?;
                let target = mix.project().target.as_ref().ok_or("choose the game's sound it goes into first")?;
                // Of a looping one the game plays what goes round, once.
                let path = match target.looping {
                    Some(_) => {
                        let sound = self.loop_round(target)?.pieces[1].and_then(|t| self.shown_tags().tag(t));
                        sound.ok_or("the open level does not have its loop")?.name.clone()
                    }
                    None => target.tag.clone(),
                };
                Ok(GamePreview { what: "sound", target: Some(path), distance: mix.away })
            }
            Doc::SourceAsset(_) => Err("Build the package and open a scenario containing this asset".into()),
            Doc::Playlists => Err(
                "a playlist file has no preview in the game: the World's Playtest pane runs it".into(),
            ),
        }
    }

    pub(crate) fn preview_route(&self, doc: Doc) -> Result<Route, String> {
        match doc {
            Doc::Rules => Ok(Route::Rules),
            _ => self.game_preview(doc).map(Route::Paired),
        }
    }

    /// Why In game cannot run for `doc`, in the window's words: the
    /// controls a person can see, where [`Self::in_game_available`] names
    /// the API's methods. None when it can run.
    pub(crate) fn in_game_off(&self, doc: Doc) -> Option<String> {
        match self.in_game_available(doc) {
            Ok(()) => None,
            Err(why) if why == NO_SESSION => {
                Some("No game is running: start one with Play, or pair one from the game link at the right of the bar".into())
            }
            Err(why) if why == PAUSED => Some("The game is paused: Resume it in the game link menu to preview".into()),
            Err(why) => Some(why),
        }
    }

    pub(crate) fn in_game_available(&self, doc: Doc) -> Result<(), String> {
        let route = self.preview_route(doc)?;
        match route {
            Route::Paired(plan) => {
                if !self.game_paired() {
                    return Err(NO_SESSION.into());
                }
                if plan.what != "ui"
                    && self.pairing.published.as_ref().is_some_and(|s| s["paused"] == true)
                {
                    return Err(PAUSED.into());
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
        match self.in_game_off(doc) {
            None => self.preview.ask = Some(doc),
            Some(why) => self.error(why),
        }
    }
}
