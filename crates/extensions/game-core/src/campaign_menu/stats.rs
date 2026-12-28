//! Fixed columns below the five visible game rows. The image caption can
//! use its full width for the story or a long mission title.
use crate::campaign_info::{DIFFICULTIES, Info};
use crate::campaigns::SavedRun;
use crate::list_class::{ListLayout, Panel, PanelText, TextBlock};
use crate::skulls_menu::{DESCRIPTION_TEXT, LIST_LAYOUT};
use crate::ui_kit::{text::join_sentences, text_fit};

pub const LIST: ListLayout = ListLayout {
    visible: 5,
    ..LIST_LAYOUT
};
const CAMPAIGN_LINES: usize = 6;
const RESUME_LINES: usize = 8;
/// A value's width on the campaign picker (`content/ui/screens/campaigns.yaml`);
/// Resume's is its view's.
const CAMPAIGN_VALUE: i32 = 112;

pub fn panel(screen: &'static str) -> Panel {
    let rows = if screen == super::home::SCREEN {
        RESUME_LINES
    } else {
        CAMPAIGN_LINES
    };
    panel_for(screen, 2 * rows)
}

pub(super) fn panel_for(screen: &'static str, cells: usize) -> Panel {
    use crate::ui_kit::{
        data,
        spec::{PaneText, ScreenSpec},
    };
    let mut spec = ScreenSpec::new(screen, "Campaign");
    spec.texts = (0..cells)
        .map(|i| PaneText {
            id: format!("panel.{i}"),
            text: String::new(),
            rect: [0; 4],
            colour: [1.; 3],
            font: 1,
            right: false,
        })
        .collect();
    let doc = data::require(screen).expect("campaign layout");
    let spec = data::present(&spec, &doc, &data::active_design()).expect("campaign stats");
    Panel {
        texts: spec
            .texts
            .into_iter()
            .map(|t| PanelText {
                block: TextBlock {
                    rect: t.rect,
                    colour: t.colour,
                    font: t.font,
                    ..DESCRIPTION_TEXT
                },
                right: t.right,
                bias: 0,
            })
            .collect(),
        ..Default::default()
    }
}

/// `lines` as cells, each value cut to `room`, empty past the last to
/// `rows` lines.
fn columns(lines: Vec<(&str, String)>, rows: usize, room: i32) -> Vec<String> {
    debug_assert!(lines.len() <= rows);
    let mut values: Vec<_> = lines
        .into_iter()
        .flat_map(|(k, v)| [k.to_string(), text_fit::line(&v, room)])
        .collect();
    values.resize(2 * rows, String::new());
    values
}

pub fn campaign(info: &Info) -> Vec<String> {
    let mut lines = vec![];
    if let Some(total) = info.levels {
        lines.push(("Missions", total.to_string()));
    }
    if let Some(progress) = info.progress {
        lines.push((
            "Highest clear",
            progress
                .highest_difficulty_completed
                .map_or("None", |d| DIFFICULTIES[d])
                .into(),
        ));
    }
    if let Some(n) = info.skulls_found {
        lines.push(("Skulls found", n.to_string()));
    }
    if let Some((year, studio)) = info.facts {
        lines.push((studio, year.to_string()));
    }
    columns(lines, CAMPAIGN_LINES, CAMPAIGN_VALUE)
}

/// The columns of a campaign that cannot be played.
pub fn refused() -> Vec<String> {
    columns(vec![("Status", "Unplayable".into())], CAMPAIGN_LINES, CAMPAIGN_VALUE)
}

pub fn caption(info: &Info) -> String {
    if let Some(mission) = &info.furthest_completed {
        format!("Furthest mission completed – {mission}")
    } else {
        info.description.clone()
    }
}

pub fn saved(run: &SavedRun) -> Vec<String> {
    let choices = crate::campaign_info::saved_selections(run);
    let mut lines = vec![];
    if let Some(d) = run
        .difficulty
        .and_then(|d| DIFFICULTIES.get(usize::from(d)))
    {
        lines.push(("Difficulty", d.to_string()));
    }
    // A full mix takes the table; the caption names the skulls.
    if let Some(skulls) = run.skulls.as_ref().filter(|_| lines.len() + choices.len() < RESUME_LINES) {
        lines.push(("Skulls on", skulls.len().to_string()));
    }
    lines.extend(choices);
    columns(lines, RESUME_LINES, super::home::view().width("panel.1"))
}

pub fn saved_caption(run: &SavedRun) -> String {
    let from = if run.checkpoint {
        "Saved checkpoint"
    } else {
        "Restart mission"
    };
    // The picture caption fits five lines, including a two-line title
    // and two more for skull names. Keep the checkpoint status visible.
    let title = text_fit::paragraph(&run.level, text_fit::SUMMARY, 2);
    // The game skips bare line feeds in these widgets. Let it wrap
    // the words and keep a separator even when the title fits one line.
    let mut skull_summary = String::new();
    if let Some(skulls) = run.skulls.as_ref().filter(|v| !v.is_empty()) {
        let names = skulls
            .iter()
            .take(3)
            .map(|key| {
                crate::skulls::SKULLS
                    .iter()
                    .find(|s| s.key == key)
                    .map_or(key.as_str(), |s| s.label)
            })
            .collect::<Vec<_>>();
        let mut summary = names.join(", ");
        if skulls.len() > names.len() {
            summary.push_str(&format!(" +{}", skulls.len() - names.len()));
        }
        skull_summary = text_fit::paragraph(&summary, text_fit::SUMMARY, 2);
    }
    join_sentences([title.as_str(), from, &skull_summary])
}
