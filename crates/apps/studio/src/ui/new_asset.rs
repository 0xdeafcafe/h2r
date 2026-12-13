//! The New picture window (docs/apps/studio/new-asset.md): File > New
//! picture..., the command bar's "New picture..." and the Account menu's
//! button open it. Pick what to make, say what it shows, choose a size, an
//! art brief and the package, press **Make picture**; the picture is
//! previewed (a texture tiled twice over, to see its seams), **Keep** puts
//! it in a package and **Try again** makes another from the words as edited.
//! The work is `App::new_asset_*`, the calls `asset.new*` run; this only
//! holds the picture on the GPU and the fields.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Key, Ui, WindowFlags};

use super::controls;
use super::image_gen::picture;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::new_asset::{AssetKind, KINDS, Made, NewRequest, SCALES, TargetCheck, keep_tag, keep_words, name_from, scaled};
use crate::theme;
use crate::viewport::Gpu;

/// The tallest the preview is drawn (a texture's two tiles of it).
const HEIGHT: f32 = 240.0;
/// The widest the words fields are, points; a narrow window shrinks them.
const FIELD: f32 = 440.0;
/// How many picker rows are listed before the search must narrow them.
const ROWS: usize = 12;

/// How often the local packages and the briefs are listed again.
const LIST_EVERY: Duration = Duration::from_secs(2);

const POPUP: &str = "New picture###new-asset";
const PACKAGE_POPUP: &str = "Package###new-asset-package-dialog";
const BRIEF_POPUP: &str = "Art brief###new-asset-brief-dialog";

/// What the window holds besides the app's fields: the preview on the GPU,
/// the lists last read and the pickers' searches.
#[derive(Default)]
pub struct Pictures {
    pictures: MapListUi,
    read: Option<(PathBuf, Option<Arc<Picture>>)>,
    packages: Option<(Instant, Vec<String>)>,
    briefs: Option<(Instant, Vec<(String, String)>)>,
    package_query: String,
    brief_query: String,
    check: TargetCheck,
}

impl Pictures {
    fn packages(&mut self, app: &App) -> Vec<String> {
        let stale = self.packages.as_ref().is_none_or(|(at, _)| at.elapsed() > LIST_EVERY);
        if stale {
            self.packages = Some((Instant::now(), app.new_asset_packages()));
        }
        self.packages.as_ref().map(|(_, p)| p.clone()).unwrap_or_default()
    }

    /// The briefs a picture can take: sha256 and a line for each.
    fn briefs(&mut self, app: &App) -> Vec<(String, String)> {
        let stale = self.briefs.as_ref().is_none_or(|(at, _)| at.elapsed() > LIST_EVERY);
        if stale {
            self.briefs = Some((Instant::now(), app.new_asset_briefs()));
        }
        self.briefs.as_ref().map(|(_, b)| b.clone()).unwrap_or_default()
    }

    /// The picture at `path`, once read.
    fn picture(&mut self, path: &Path) -> Option<Arc<Picture>> {
        if self.read.as_ref().is_none_or(|(p, _)| p != path) {
            self.read = Some((path.to_owned(), picture(path)));
        }
        self.read.as_ref().and_then(|(_, p)| p.clone())
    }

    /// The preview: the picture, and for a texture the same picture four
    /// times as two by two tiles, so a seam shows.
    fn show(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, path: &Path, tiled: bool) {
        let Some(pic) = self.picture(path) else {
            ui.text_colored(theme::ERROR, "The picture file could not be read");
            return;
        };
        let height = HEIGHT.min(ui.main_viewport().work_size()[1] * 0.25);
        let tile = if tiled { height / 2.0 } else { height };
        let size = [pic.width as f32 * tile / pic.height.max(1) as f32, tile];
        let Some(tex) = self.pictures.picture(gpu, "new-asset/preview", &pic) else {
            ui.text_disabled("(no picture)");
            return;
        };
        if !tiled {
            ui.image(tex, size);
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        for i in 0..4u8 {
            ui.set_cursor_screen_pos([x + size[0] * f32::from(i % 2), y + size[1] * f32::from(i / 2)]);
            ui.image(tex, size);
        }
        ui.set_cursor_screen_pos([x, y + size[1] * 2.0]);
        ui.dummy([size[0] * 2.0, 1.0]);
    }
}

pub fn window(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>) {
    let open = app.new_asset.form.open;
    if !open && !ui.is_popup_open(POPUP) {
        return;
    }
    if open && !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let Some(_modal) = ui
        .begin_modal_popup_config(POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    if !open {
        ui.close_current_popup();
        return;
    }
    app.imagegen.poll();
    body(ui, app, st, gpu);
    if ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
        app.new_asset.form.open = false;
    }
}

/// The fields' width in this window.
pub(super) fn field_width(ui: &Ui) -> f32 {
    (ui.main_viewport().work_size()[0] * 0.8).min(FIELD)
}

fn body(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>) {
    app.codex_settings();
    app.codex.refresh_if_stale();
    ui.text("New picture");
    ui.text_disabled("Say what it shows and Codex draws it; Keep puts it in a package");

    theme::section(ui, "What to make");
    let labels: Vec<&str> = KINDS.iter().map(|k| k.label).collect();
    let at = app.new_asset.form.kind.min(KINDS.len() - 1);
    if let Some(i) = controls::segmented(ui, &labels, "new-asset-kind", at) {
        app.new_asset.form.kind = i;
    }
    let kind = &KINDS[app.new_asset.form.kind.min(KINDS.len() - 1)];
    ui.text_disabled(kind.about);

    theme::section(ui, "What it shows");
    ui.set_next_item_width(field_width(ui));
    ui.input_text("##new-asset-prompt", &mut app.new_asset.form.prompt)
        .hint("a rusty metal floor with hazard stripes")
        .build();
    ui.set_next_item_width(field_width(ui));
    ui.input_text("##new-asset-name", &mut app.new_asset.form.name)
        .hint("name (made from the words)")
        .build();

    theme::section(ui, "Size");
    let at = (i32::from(app.new_asset.form.scale) + 1).clamp(0, 2) as usize;
    if let Some(i) = controls::segmented(ui, &SCALES, "new-asset-size", at) {
        app.new_asset.form.scale = i as i8 - 1;
    }
    let (w, h) = scaled(kind.size, app.new_asset.form.scale);
    controls::readout(ui, &format!("{w} by {h} pixels"), None);

    theme::section(ui, "Art brief");
    brief_row(ui, app, st);

    theme::section(ui, "Keep it in");
    let packages = st.packages(app);
    package_row(ui, app, st, &packages);
    let conflict = destination(ui, app, st, kind);

    ui.spacing();
    let off = codex_state(ui, app);
    let off = off.or_else(|| {
        app.new_asset.form.prompt.trim().is_empty().then_some("Say what the picture shows")
    });
    // Not drawn when it could not be kept: a picture takes about a minute.
    let off = off.or(conflict.then_some("Change the name or the package first"));
    // Cancel on the left, the primary on the right.
    if controls::action(ui, "Cancel", "new-asset-close") {
        ui.close_current_popup();
        app.new_asset.form.open = false;
    }
    ui.same_line();
    if controls::primary_action_off(ui, "Make picture", "new-asset-go", off) {
        make(app);
    }
    result(ui, app, st, gpu, off);
    if !app.new_asset.form.line.is_empty() {
        ui.separator();
        ui.text_disabled(app.new_asset.form.line.clone());
    }
}

/// Where Keep will write the picture the fields ask for, or why it cannot.
/// Whether it cannot.
fn destination(ui: &Ui, app: &mut App, st: &mut Pictures, kind: &AssetKind) -> bool {
    let form = &app.new_asset.form;
    if form.prompt.trim().is_empty() && form.name.trim().is_empty() {
        return false;
    }
    let made = format!("{}\\{}", kind.folder, name_from(&form.prompt));
    let checked = keep_tag(&made, &form.name).and_then(|tag| {
        if form.package.is_empty() {
            return Ok(None);
        }
        st.check.get(&app.data_root(), &form.package, Made::Bitmap, &tag).map(Some)
    });
    match checked {
        Ok(Some(t)) => controls::readout(ui, &format!("Writes {} and {}", t.tag, t.file), Some(theme::FAINT)),
        Ok(None) => {}
        Err(why) => {
            crate::ui::states::failed(ui, "It could not be kept there", &why);
            return true;
        }
    }
    false
}

/// Starts a picture from the fields as they are now: Make picture and Try again.
fn make(app: &mut App) {
    let form = &app.new_asset.form;
    let kind = &KINDS[form.kind.min(KINDS.len() - 1)];
    let brief = match form.brief.as_deref() {
        Some(sha) => match app.new_asset_brief(sha) {
            Ok(b) => Some(b),
            Err(why) => {
                app.new_asset.form.line = why;
                return;
            }
        },
        None => None,
    };
    let form = &app.new_asset.form;
    let req = NewRequest {
        kind: kind.id.to_owned(),
        prompt: form.prompt.clone(),
        name: Some(form.name.clone()).filter(|n| !n.trim().is_empty()),
        package: Some(form.package.clone()).filter(|p| !p.is_empty()),
        size: Some(scaled(kind.size, form.scale)),
        brief,
    };
    app.new_asset.form.line = match app.new_asset_start(req) {
        Ok(v) => format!("Making {}", v["tag"].as_str().unwrap_or("the picture")),
        Err(e) => e.to_string(),
    };
}

/// The art brief steering the picture: none, or one cut with `reference.brief`.
fn brief_row(ui: &Ui, app: &mut App, st: &mut Pictures) {
    let briefs = st.briefs(app);
    let chosen = app.new_asset.form.brief.clone();
    let label = match &chosen {
        Some(sha) => briefs.iter().find(|(s, _)| s == sha).map_or_else(|| format!("Brief {}", &sha[..sha.len().min(8)]), |(_, l)| l.clone()),
        None => "No brief".to_owned(),
    };
    if controls::picker(ui, &label, "new-asset-brief") {
        st.brief_query.clear();
        ui.open_popup(BRIEF_POPUP);
    }
    ui.set_item_tooltip("The look to hold: the art bible's cards for this picture, from reference.brief");
    let mut rows = vec![(String::new(), "No brief".to_owned())];
    rows.extend(briefs);
    if let Some(sha) = pick_dialog(ui, BRIEF_POPUP, "new-asset-brief-pick", &mut st.brief_query, &rows, chosen.as_deref().unwrap_or("")) {
        app.new_asset.form.brief = Some(sha).filter(|s| !s.is_empty());
    }
}

/// The package the picture is kept in: the one picked, the edit target, or
/// the first there is. More than one is a searchable picker.
fn package_row(ui: &Ui, app: &mut App, st: &mut Pictures, packages: &[String]) {
    if packages.is_empty() {
        ui.text_disabled("No local package yet: make one in the Package menu");
        return;
    }
    let held = &app.new_asset.form.package;
    if !packages.contains(held) {
        app.new_asset.form.package = crate::app::package_doc::target(&app.data_root())
            .filter(|t| packages.contains(t))
            .unwrap_or_else(|| packages[0].clone());
    }
    if packages.len() == 1 {
        controls::readout(ui, &format!("Package {}", packages[0]), None);
        return;
    }
    let current = app.new_asset.form.package.clone();
    if controls::picker(ui, &current, "new-asset-package") {
        st.package_query.clear();
        ui.open_popup(PACKAGE_POPUP);
    }
    ui.set_item_tooltip("The local package the picture is kept in");
    let rows: Vec<(String, String)> = packages.iter().map(|p| (p.clone(), p.clone())).collect();
    if let Some(p) = pick_dialog(ui, PACKAGE_POPUP, "new-asset-package-pick", &mut st.package_query, &rows, &current) {
        app.new_asset.form.package = p;
    }
}

/// A searchable list in a dialog: `rows` are (key, label). The key picked.
pub(super) fn pick_dialog(ui: &Ui, popup: &str, id: &str, query: &mut String, rows: &[(String, String)], current: &str) -> Option<String> {
    let _modal = ui.begin_modal_popup_config(popup).flags(WindowFlags::ALWAYS_AUTO_RESIZE).begin()?;
    ui.set_next_item_width(field_width(ui));
    ui.input_text(format!("##{id}-search"), query).hint("Search").build();
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut picked = None;
    let mut shown = 0;
    let mut hidden = 0;
    for (key, label) in rows {
        let hay = label.to_lowercase();
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        if shown >= ROWS {
            hidden += 1;
            continue;
        }
        shown += 1;
        if ui.selectable_config(format!("{label}###{id}-{key}")).selected(key == current).build() {
            picked = Some(key.clone());
        }
    }
    if shown == 0 {
        controls::readout(ui, "Nothing matches", Some(theme::FAINT));
    }
    if hidden > 0 {
        controls::readout(ui, &format!("{hidden} more: type to narrow the list"), Some(theme::FAINT));
    }
    if picked.is_some() || controls::ghost(ui, "Close", &format!("{id}-close")) || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
    picked
}

/// What Codex needs before it can draw, as the window says it. `Some` is the
/// reason Make picture is off.
fn codex_state(ui: &Ui, app: &mut App) -> Option<&'static str> {
    if app.imagegen.source_name() != "codex" {
        ui.text_disabled(format!("Made with the {} image source", app.imagegen.source_name()));
        return None;
    }
    let Some((st, _)) = app.codex.status_cached() else {
        ui.text_disabled("Asking Codex...");
        return None;
    };
    if let Some(fix) = st.fix() {
        let what = if st.installed { "Codex is signed out" } else { "Codex is not installed" };
        crate::ui::states::failed(ui, what, fix);
        if st.installed && !app.codex.signing_in() && controls::action_off(ui, "Sign in to Codex", "new-asset-sign-in", None) {
            app.new_asset.codex_note = Some(match app.codex.sign_in() {
                Ok(line) => Ok(line),
                Err(e) => Err(e.message),
            });
        }
        return Some(if st.installed { "Sign in to Codex first" } else { "Install Codex first" });
    }
    ui.text_disabled("Made with Codex (your ChatGPT account)");
    None
}

/// The newest picture: working with a bar, its preview with Keep and Try
/// again, or why it failed.
fn result(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>, off: Option<&'static str>) {
    let Ok(r) = app.new_asset_report(None) else {
        return;
    };
    theme::section(ui, "The picture");
    controls::readout(ui, r["tag"].as_str().unwrap_or(""), None);
    match r["state"].as_str() {
        Some("running") => {
            let seconds = r["seconds"].as_u64().unwrap_or(0);
            // Codex does not say how far it is: the bar fills toward a
            // minute, which is about what a picture takes.
            ui.progress_bar((seconds as f32 / 60.0).min(0.95)).size([field_width(ui), 8.0]).overlay_text("").build();
            controls::readout(ui, &format!("Codex is drawing it: {seconds} s, usually about a minute"), None);
        }
        Some("failed") => {
            crate::ui::states::failed(ui, "The picture was not made", r["why"].as_str().unwrap_or(""));
            if let Some(fix) = r["fix"].as_str() {
                ui.text_disabled(fix);
            }
            if controls::action_off(ui, "Try again", "new-asset-again", off) {
                make(app);
            }
        }
        Some("done") => {
            if let Some(path) = r["path"].as_str() {
                let tiled = r["kind"].as_str() == Some("texture");
                st.show(ui, gpu, Path::new(path), tiled);
                if tiled {
                    ui.text_disabled("Shown twice over each way, to see where it tiles");
                }
                done_row(ui, app, st, &r, path, off);
            }
        }
        _ => {}
    }
}

/// Keep, Try again and Open for a picture that was made, and what to do
/// after Keep.
fn done_row(ui: &Ui, app: &mut App, st: &mut Pictures, r: &serde_json::Value, path: &str, off: Option<&'static str>) {
    let package = app.new_asset.form.package.clone();
    let kept = r["kept"]["tag"].as_str();
    let tag = keep_tag(r["tag"].as_str().unwrap_or(""), &app.new_asset.form.name);
    let mut keep_off = None;
    if let Some(tag) = kept {
        let into = r["kept"]["package"].as_str().unwrap_or("");
        controls::readout(ui, &format!("Kept as {tag} in {into}"), Some(theme::OK));
        controls::readout(ui, "A new tag shows in the game after a build and a load", None);
        keep_off = Some("Already kept: make another to keep again".to_owned());
    } else if package.is_empty() {
        keep_off = Some("Make a package first".to_owned());
    } else {
        match tag.as_deref().map_err(Clone::clone).and_then(|tag| st.check.get(&app.data_root(), &package, Made::Bitmap, tag)) {
            Ok(t) => controls::readout(ui, &format!("Keep writes {} into {package}", t.tag), None),
            Err(why) => {
                crate::ui::states::failed(ui, "It cannot be kept: change the name or the package", &why);
                keep_off = Some(why);
            }
        }
    }
    if controls::primary_action_off(ui, "Keep", "new-asset-keep", keep_off.as_deref())
        && let Ok(tag) = &tag
    {
        app.new_asset.form.line = match app.new_asset_keep(None, &package, Some(tag)) {
            Ok(_) => String::new(),
            Err(e) => keep_words(&e),
        };
        st.check.clear();
    }
    ui.same_line();
    if controls::action_off(ui, "Try again", "new-asset-again", off) {
        make(app);
    }
    ui.set_item_tooltip("Make another from the words above as they are now");
    ui.same_line();
    if controls::ghost(ui, "Open the picture", "new-asset-open") {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    if kept.is_some()
        && let Ok(dir) = crate::app::sound_import::package_dir(&app.data_root(), r["kept"]["package"].as_str().unwrap_or(""))
    {
        ui.same_line();
        if controls::ghost(ui, "Show the package folder", "new-asset-folder") {
            let _ = std::process::Command::new("open").arg(dir).spawn();
        }
    }
}
