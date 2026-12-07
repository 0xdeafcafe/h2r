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
    Variant,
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
            Doc::Map => Err("a map previews in the Scene tab; Playtest runs it in the game".into()),
            Doc::Rules => Err(
                "a script reloads into Studio's own game".into(),
            ),
            Doc::Voice => Err(
                "a voice has no preview in the game: a line previews as the sound it replaces".into(),
            ),
            Doc::Forge => Err(
                "a map variant plays in Studio's own game in Forge: Start in Forge in its window (game.start {forge: true})".into(),
            ),
            Doc::SourceAsset(_) => Err("Build the package and open a scenario containing this asset".into()),
            Doc::Variant => Err("a variant starts Studio's own game".into()),
            Doc::Playlists => Err(
                "a playlist file has no preview in the game: Playtest runs it".into(),
            ),
        }
    }

    /// Serializes the exact open record, carrying its verified script when
    /// Studio has the source. A record can also name a game-store script.
    pub(crate) fn preview_variant(&self) -> Result<String, String> {
        use variants::portable::{self, Attach, Bundle};

        let editor = self.variants.as_ref().ok_or("open a game variant first")?;
        let record = editor.current().ok_or("open a game variant first")?;
        let text = portable::export(record);
        let Some(prefix) = editor.script_prefix() else { return Ok(text) };
        let ir = super::rules_edit::find_script(prefix, &self.rules).or_else(|| {
            rules::build(&self.rules.text).ok().map(|(ir, _)| ir)
                .filter(|ir| ir.id().0[..8] == prefix)
        });
        let Some(ir) = ir else { return Ok(text) };
        let original = portable::read(&text).map_err(|e| e.to_string())?;
        let attach = Attach {
            ir: ir.encode(),
            source: None,
            options: Some(record.ext().script.options),
        };
        let mut bundle = Bundle::new(record, &record.name(), "", Some(attach))
            .map_err(|e| e.to_string())?;
        bundle.record_hex = original.record_hex;
        bundle.integrity().map_err(|e| e.to_string())?;
        serde_json::to_string(&bundle).map_err(|e| e.to_string())
    }

    pub(crate) fn preview_route(&self, doc: Doc) -> Result<Route, String> {
        match doc {
            Doc::Variant if self.variants.as_ref().and_then(|e| e.current()).is_some() => {
                Ok(Route::Variant)
            }
            Doc::Variant => Err("open a game variant first".into()),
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
