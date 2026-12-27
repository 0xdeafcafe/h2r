//! The game's own picture of what the board shows: asked of the paired game
//! until it is there, and compared with the drawing.

use std::sync::Arc;

use serde_json::{Value as Json, json};

use super::{Front, Show, Taken};
use crate::app::App;
use crate::app::bench_stage::StageView;
use crate::app::map_pack::Picture;

impl App {
    /// Ask the game for another picture.
    pub fn board_again(&mut self) {
        self.board.taken = None;
        self.bench_stage.stale();
    }

    /// Ask the game for the picture the board shows, until it is there.
    /// Once a frame.
    pub(crate) fn board_service(&mut self, api: &mut crate::api::Api) {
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
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let (width, height, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| format!("{path}: {e}"))?;
        let all = u64::from(width) * u64::from(height);
        let differs = answer["diff"]["differing"].as_u64().map(|n| (n, all));
        Ok(Some(Taken { picture: Arc::new(Picture { width, height, rgba }), differs, rev }))
    }
}
