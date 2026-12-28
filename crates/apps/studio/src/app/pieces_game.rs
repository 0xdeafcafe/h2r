//! The game's own picture of what the board shows: asked of the paired game
//! until it is there, and compared with the drawing.

use std::sync::Arc;

use serde_json::{Value as Json, json};

use super::{Front, Show, Taken};
use crate::app::App;
use crate::app::bench_stage::StageView;
use crate::app::map_pack::Picture;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn hud_vitals(&self) -> Option<[f32; 2]> {
        let (_, player) = self.pairing.player()?;
        Some([player.shield, player.body])
    }

    /// Ask the game for another picture.
    pub fn board_again(&mut self) {
        self.board.taken = None;
        self.bench_stage.stale();
    }

    /// Ask the game for the picture the board shows, until it is there.
    /// Once a frame.
    pub(crate) fn board_service(&mut self, api: &mut crate::api::Api) {
        if self.board.backdrop_on() || self.board.backdrop.job.is_some() {
            if let Err(detail) = self.backdrop_step(api) {
                self.board.backdrop = Default::default();
                let why = if detail.contains("could not restore") {
                    "The game could not show its HUD again. Turn off Hide HUD in the game"
                } else {
                    "No clean game picture was available. The level backdrop is in use"
                };
                self.board.backdrop.detail = Some(detail);
                self.error(why);
            }
            // The preview service runs one job at a time. Let an in-flight
            // capture finish restoring the HUD before asking for Game.
            if self.board.backdrop.job.is_some() {
                crate::perf::keep_drawing("the HUD backdrop");
                return;
            }
        }
        if crate::ui::sandbox::editing(self) && self.sandbox_design.picture_view.of_game() {
            return;
        }
        let view = match self.board.show {
            Show::Game => StageView::Game,
            Show::Difference => StageView::Diff,
            _ => return,
        };
        let preview = match self.flat_front() {
            Some(Front::Hud(_) | Front::Package(_)) => json!({"what": "hud"}),
            Some(Front::Menu(tag)) => json!({"what": "ui", "target": tag.rsplit('\\').next()}),
            Some(Front::Ours(screen)) => json!({"what": "ui", "target": screen}),
            _ => return,
        };
        let ask = format!("{} {preview}", view.id());
        if self.board.taken.as_ref().is_some_and(|(asked, _)| *asked == ask) {
            return;
        }
        let taken = self.board_ask(api, view, &preview);
        if let Some(taken) = taken.transpose() {
            self.board.count += 1;
            self.board.taken = Some((ask, taken));
        } else {
            crate::perf::keep_drawing("the game's picture");
        }
    }

    fn backdrop_step(&mut self, api: &mut crate::api::Api) -> Result<(), String> {
        use studio_proto::method::{GAME_PREVIEW, GAME_RESULT};
        let camera = (self.pairing.view.mode().name(), self.pairing.view.drawn().map(|p| p.params()));
        if self.board.backdrop_on() && (self.backdrop_source().ok() != self.board.backdrop.requested
            || self.board.backdrop.camera.as_ref().is_some_and(|was| *was != camera))
        {
            self.hud_backdrop(false)?;
        }
        if let Some(id) = self.board.backdrop.job {
            let result = api.call(self, GAME_RESULT, json!({"id": id})).map_err(|e| e.message)?;
            match result["state"].as_str() {
                Some("sending" | "running") => return Ok(()),
                Some("done") => {}
                _ => return Err(result["why"].as_str().unwrap_or("The game took no picture").to_owned()),
            }
            self.board.backdrop.job = None;
            if self.board.backdrop_on() {
                let capture = &result["capture"];
                if result["what"] != "backdrop" || result["reads"]["hud"]["shown"] != false
                    || capture["method"] != "render.capture" || capture["black"] != false
                {
                    return Err("The game did not confirm a clean frame".into());
                }
                let picture = read_picture(capture["path"].as_str().ok_or("Missing game picture")?)?;
                self.board.backdrop.frame = Some(Arc::new(picture));
            }
        } else if let Some(source) = &self.board.backdrop.requested && self.board.backdrop.frame.is_none() {
            let preview = json!({"what": "backdrop", "target": source.map});
            let answer = api.call(self, GAME_PREVIEW, preview).map_err(|e| e.message)?;
            self.board.backdrop.job = Some(answer["id"].as_u64().ok_or("No picture was requested")?);
            self.board.backdrop.camera = Some(camera);
        }
        Ok(())
    }

    fn board_ask(&mut self, api: &mut crate::api::Api, view: StageView, preview: &Json) -> Result<Option<Taken>, String> {
        let front = self.flat_front().ok_or("nothing is in front")?;
        let rev = self.flat_rev(&front).ok_or("it is not drawn")?;
        let mut params = json!({"view": view.id(), "preview": preview});
        let dir = studio_proto::output_dir().join("bench");
        if view == StageView::Diff && self.bench_stage.capture.is_some() {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let (draft, out) = (dir.join("flat-now.png"), dir.join("flat-difference.png"));
            let written = match front {
                Front::Hud(_) => self.hud.shot().map(|s| s.picture.canvas.write_png(&draft)),
                Front::Package(_) => self.package_huds.drawn(false).and_then(Result::ok).map(|d| d.shot.canvas.write_png(&draft).map_err(Into::into)),
                _ => self.ui_screens.shot().map(|s| s.canvas.write_png(&draft).map_err(Into::into)),
            };
            written.ok_or("it is not drawn")?.map_err(|e| format!("{e:#}"))?;
            params["draft"] = json!(draft);
            params["compare"] = json!({ "out": out });
        }
        let answer = api.call(self, studio_proto::method::BENCH_STAGE, params).map_err(|e| e.message)?;
        if answer["state"] == "failed" {
            return Err(answer["why"].as_str().unwrap_or("the game took no picture").to_owned());
        }
        let path = if view == StageView::Diff { &answer["diff"]["out"] } else { &answer["capture"] };
        let Some(path) = path.as_str() else { return Ok(None) };
        let picture = Arc::new(read_picture(path)?);
        let all = u64::from(picture.width) * u64::from(picture.height);
        let differs = answer["diff"]["differing"].as_u64().map(|n| (n, all));
        Ok(Some(Taken { picture, differs, rev }))
    }
}

pub(crate) fn read_picture(path: &str) -> Result<Picture, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (width, height, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| format!("{path}: {e}"))?;
    Ok(Picture { width, height, rgba })
}
