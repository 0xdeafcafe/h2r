//! Fixed columns below the five visible game rows. The image caption can
//! use its full width for the story or a long mission title.
use crate::campaign_info::{DIFFICULTIES, Info};
use crate::campaigns::SavedRun;
use crate::list_class::{ListLayout, Panel, PanelText, TextBlock};
use crate::skulls_menu::{DESCRIPTION_TEXT, LIST_LAYOUT};
use vfs::level_map::Mix;

pub const LIST: ListLayout = ListLayout {
    visible: 5,
    ..LIST_LAYOUT
};
const LINES: usize = 6;
pub fn panel(screen: &'static str) -> Panel {
    use crate::ui_kit::{
        data,
        spec::{PaneText, ScreenSpec},
    };
    let mut spec = ScreenSpec::new(screen, "Campaign");
    spec.texts = (0..2 * LINES)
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

fn columns(lines: Vec<(&str, String)>) -> Vec<String> {
    let mut values: Vec<_> = lines
        .into_iter()
        .take(LINES)
        .flat_map(|(k, v)| [k.to_string(), v])
        .collect();
    values.resize(2 * LINES, String::new());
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
    for &(label, value) in &info.options {
        lines.push((label, value.to_string()));
    }
    columns(lines)
}

pub fn caption(info: &Info) -> String {
    if let Some(mission) = &info.furthest_completed {
        format!("Furthest mission completed\n{mission}")
    } else {
        info.description.clone()
    }
}

pub fn saved(run: &SavedRun) -> Vec<String> {
    let mut lines = vec![];
    if let Some(d) = run
        .difficulty
        .and_then(|d| DIFFICULTIES.get(usize::from(d)))
    {
        lines.push(("Difficulty", d.to_string()));
    }
    if let Some(skulls) = &run.skulls {
        lines.push(("Skulls on", skulls.len().to_string()));
    }
    if let Some(mix) = run.sandbox.as_deref().and_then(|s| Mix::parse(s).ok()) {
        for (label, id) in [
            ("Sandbox", mix.campaign),
            ("Gameplay", mix.gameplay),
            ("AI characters", mix.characters),
        ] {
            lines.push((label, crate::campaign_info::sandbox_name(&id).to_string()));
        }
    }
    columns(lines)
}

pub fn saved_caption(run: &SavedRun) -> String {
    let from = if run.checkpoint {
        "Saved checkpoint"
    } else {
        "Restart mission"
    };
    let mut caption = format!("{}\n{from}", run.level);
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
        caption.push('\n');
        caption.push_str(&names.join(", "));
        if skulls.len() > names.len() {
            caption.push_str(&format!(" +{}", skulls.len() - names.len()));
        }
    }
    caption
}
