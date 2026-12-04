//! The tag workspace's window pieces (docs/tools/workspace/tag-workspace.md,
//! "First start"): the start page of a first run — choose the disc, see
//! the size and the time, extract every map — and the bar the drawer's
//! row shows while an extraction runs in the background.
use std::path::PathBuf;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme::{self, Fonts, icon};

/// The start page's state: the disc chosen and the last start's answer.
#[derive(Default)]
pub struct WorkspaceUi {
    /// The disc path typed or picked.
    disc: String,
    /// "Not now" pressed: the page stays away for this session.
    dismissed: bool,
    /// The disc's maps and bytes, as last read for the path shown.
    summary: Option<(String, Result<(Vec<String>, u64), String>)>,
    /// Why the last Extract would not start, if it would not.
    note: Option<String>,
}

/// The discs offered before anything is typed: `H2_DISC`, then
/// `disc/halo2.iso` in the repository.
fn offered() -> Vec<(&'static str, PathBuf)> {
    let mut out: Vec<(&'static str, PathBuf)> = Vec::new();
    if let Some(p) = std::env::var_os("H2_DISC") {
        out.push(("H2_DISC", p.into()));
    }
    if let Some(p) = editor_core::default_disc(None) {
        out.push(("disc/halo2.iso", p));
    }
    out
}

impl WorkspaceUi {
    /// "Not now" was pressed: the first start stays away this session.
    pub fn dismissed(&self) -> bool {
        self.dismissed
    }
}

/// A Map Pack image beside the disc, if one is there.
fn map_pack_beside(disc: &std::path::Path) -> Option<PathBuf> {
    let dir = disc.parent()?;
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p != disc
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_lowercase().contains("mappack") && n.to_lowercase().ends_with(".iso"))
    })
}

/// The first start (docs/tools/workspace/tag-workspace.md, "First start"):
/// the disc, the store, one Extract, and the passes that follow it. It
/// fills Here and the Bench until the store has a tree or a source opens.
pub fn first_start(
    ui: &Ui,
    app: &mut App,
    st: &mut WorkspaceUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<crate::app::Action>,
) {
    let offered = offered();
    if st.disc.is_empty()
        && let Some((_, p)) = offered.first()
    {
        st.disc = p.display().to_string();
    }
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([10.0, 10.0]));
    {
        let _title = ui.push_font(fonts.title);
        ui.text("Studio: first start");
    }
    // What each part of the window is for, once it fills.
    ui.text_disabled("Here: the map.   Bench: what you opened.   Library: every tag (Cmd+L).");
    ui.spacing();
    let path = PathBuf::from(st.disc.trim());
    if !st.disc.trim().is_empty() && st.summary.as_ref().is_none_or(|(p, _)| *p != st.disc) {
        let r = if path.exists() {
            crate::app::workspace::disc_summary(&path)
        } else {
            Err(format!("{} does not exist", path.display()))
        };
        st.summary = Some((st.disc.clone(), r));
    }
    let summary = st.summary.as_ref().filter(|(p, _)| p == &st.disc).map(|(_, r)| r.clone());
    let flags = dear_imgui_rs::TableFlags::NONE;
    if let Some(_t) = ui.begin_table_with_flags("##first-start-rows", 4, flags) {
        // 1 Disc
        ui.table_next_row();
        ui.table_next_column();
        ui.text("1 Disc");
        ui.table_next_column();
        ui.set_next_item_width(360.0);
        ui.input_text("##workspace-disc", &mut st.disc)
            .hint("an .iso image, a .map file, or a folder of them")
            .build();
        ui.table_next_column();
        if ui.button(format!("{} Choose...##workspace-browse", icon::FOLDER)) && dialogs {
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Choose the disc")
                .add_filter("Disc image or map", &["iso", "map"])
                .pick_file()
            {
                st.disc = p.display().to_string();
            }
        }
        ui.table_next_column();
        match &summary {
            Some(Ok((maps, _))) => {
                ui.text(format!("Halo 2, {} maps", maps.len()));
                ui.same_line();
                ui.text_colored(theme::ACCENT, "found");
            }
            Some(Err(e)) => ui.text_colored(theme::WARN, e),
            None => ui.text_disabled("choose the disc"),
        }
        // Map Pack, beside the disc.
        ui.table_next_row();
        ui.table_next_column();
        ui.text("  Map Pack");
        ui.table_next_column();
        let pack = map_pack_beside(&path);
        ui.text_disabled(match &pack {
            Some(p) => p.file_name().map_or(String::new(), |n| format!("{}, beside the disc", n.to_string_lossy())),
            None => "a mappack .iso beside the disc".to_owned(),
        });
        ui.table_next_column();
        ui.table_next_column();
        if pack.is_some() {
            ui.text_colored(theme::ACCENT, "found");
        } else {
            ui.text_disabled("none");
        }
        // 2 Store
        ui.table_next_row();
        ui.table_next_column();
        ui.text("2 Store");
        ui.table_next_column();
        ui.text_disabled(app.tags_root().display().to_string());
        ui.table_next_column();
        ui.table_next_column();
        if let Some(Ok((_, bytes))) = &summary {
            ui.text_disabled(format!("reads {:.1} GB from the disc", *bytes as f64 / 1_073_741_824.0));
        }
    }
    if let Some(e) = &st.note {
        crate::ui::states::failed(ui, "The extraction did not start", e);
    }
    let can = !st.disc.trim().is_empty();
    let off = ui.begin_disabled_with_cond(!can);
    if ui.button(format!("{} Extract every map##workspace-extract", icon::DISC)) {
        match app.workspace_extract(Some(path), None, false, None) {
            Ok(_) => {
                st.dismissed = true;
                st.note = None;
            }
            Err(e) => st.note = Some(e.to_string()),
        }
    }
    drop(off);
    ui.same_line();
    ui.text_disabled("One pass. Studio opens when Extract ends; the rest runs behind.");
    // The passes, in order.
    let bar = |label: &str, frac: f32, text: &str| {
        ui.text(label);
        ui.same_line_with_pos(90.0);
        ui.progress_bar(frac).size([240.0, 0.0]).overlay_text("").build();
        ui.same_line();
        ui.text_disabled(text);
    };
    match app.workspace.progress() {
        Some((frac, text)) => bar("Extract", frac, &text),
        None => bar("Extract", 0.0, "every map of the disc into the store"),
    }
    bar("Index", 0.0, "references, where used, placements, cinematics");
    bar("Pictures", 0.0, "bitmap and model thumbnails: not built yet");
    ui.spacing();
    ui.text_disabled("The disc is read, never written. The store is rebuilt from the disc at any time.");
    if ui.button("Not now##workspace-later") {
        st.dismissed = true;
    }
    ui.same_line();
    if ui.button(format!("{} Open a map or folder instead...##workspace-open", icon::FOLDER)) && dialogs {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open a disc image, a map or a folder")
            .add_filter("Disc image or map", &["iso", "map"])
            .pick_file()
        {
            actions.push(crate::app::Action::OpenSource(p));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Action;
    use crate::headless::Headless;

    /// The first start draws with no tree, and goes when a source is
    /// opened (a loose map works without one).
    #[test]
    fn the_first_start_draws_with_no_tree_and_yields_to_a_source() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-start");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        h.capture(&mut app, 6).unwrap();
        assert!(app.workspace_start_page());
        // The first start fills Here and the Bench.
        assert!(
            h.scene.find("win:first-start").is_ok(),
            "{:?}",
            h.scene.windows
        );
        assert!(h.scene.find("Extract every map").is_ok());
        // A source opened: the page goes.
        std::fs::write(t.0.join("loose.map"), scenario_edit::fixture::fixture()).unwrap();
        app.dispatch(Action::OpenSource(t.0.join("loose.map")));
        h.capture(&mut app, 2).unwrap();
        assert!(!app.workspace_start_page());
        assert!(h.scene.find("Extract every map").is_err());
    }
}
