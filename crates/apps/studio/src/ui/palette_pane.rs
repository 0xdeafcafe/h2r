//! What the command bar's preview pane shows for a voice and a package
//! item (docs/apps/studio/frame.md, "Command bar"): read once per row
//! after the selection settles, then kept until the row changes.
use std::sync::Arc;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::assets::AssetId;
use crate::app::map_pack::Picture;
use crate::theme;
use crate::voice::dataset;

/// Dataset lines named under a voice.
const SAMPLES: usize = 4;

/// A voice as the pane shows it: its state and the lines of its dataset.
pub(super) struct VoiceInfo {
    id: String,
    name: &'static str,
    state: &'static str,
    label: String,
    /// The dataset's clip count, usable count and usable minutes.
    clips: Option<(usize, usize, f64)>,
    /// A few lines with text: the words and the length (s).
    samples: Vec<(String, f64)>,
    needs_setup: bool,
}

impl VoiceInfo {
    /// The voice `id` (a `voice:<id>` row), or `None` when it is not one.
    pub(super) fn read(app: &App, row_id: &str) -> Option<Self> {
        let id = row_id.strip_prefix("voice:")?;
        let status = app.voice_status(id)?;
        let manifest = app.voices_dir().join(id).join(dataset::MANIFEST);
        let lines = dataset::read_manifest(&manifest).ok();
        let clips = lines.as_ref().map(|lines| {
            let usable = lines.iter().filter(|l| l.usable()).count();
            (lines.len(), usable, status.minutes)
        });
        let samples = lines
            .iter()
            .flatten()
            .filter(|l| l.usable())
            .filter_map(|l| Some((l.text.clone().filter(|t| !t.trim().is_empty())?, l.duration_ms as f64 / 1000.0)))
            .take(SAMPLES)
            .collect();
        Some(Self {
            id: row_id.to_owned(),
            name: status.name,
            state: status.state(),
            label: status.label(),
            clips,
            samples,
            needs_setup: status.needs_setup(),
        })
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn needs_setup(&self) -> bool {
        self.needs_setup
    }

    pub(super) fn draw(&self, ui: &Ui) {
        ui.text_colored(theme::DIM, theme::icon::ZAP);
        ui.same_line();
        ui.text(self.name);
        ui.text_disabled(format!("Voice  {}", self.state));
        wrapped(ui, &self.label);
        if let Some((clips, usable, minutes)) = self.clips {
            ui.spacing();
            ui.text_disabled(format!("Dataset  {clips} clips, {usable} usable, {minutes:.1} min of speech"));
        }
        if self.samples.is_empty() {
            return;
        }
        ui.spacing();
        ui.text_disabled("Lines");
        for (text, seconds) in &self.samples {
            ui.bullet_text("");
            ui.same_line();
            ui.text_wrapped(format!("{text}  ({seconds:.1} s)"));
        }
    }
}

/// A package item as the pane shows it: its picture when it has one.
pub(super) struct ItemInfo {
    id: String,
    picture: Option<Arc<Picture>>,
}

impl ItemInfo {
    pub(super) fn read(app: &App, row_id: &str) -> Self {
        let picture = AssetId::parse(row_id)
            .ok()
            .and_then(|id| app.thumb_picture(&id).ok())
            .map(Arc::new);
        Self { id: row_id.to_owned(), picture }
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn picture(&self) -> Option<&Arc<Picture>> {
        self.picture.as_ref()
    }
}

fn wrapped(ui: &Ui, text: &str) {
    let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    ui.text_wrapped(text);
}
