//! The New asset window (docs/apps/studio/new-asset.md): File > New
//! asset..., the command bar's "New asset...", and the Account menu's
//! button open it. Pick what to make, say what it shows, press **Make
//! it**; the picture is previewed, **Keep** puts it in a package. The work
//! is `App::new_asset_*`, the calls `asset.new*` run; this only holds the
//! picture on the GPU and the fields.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Condition, Ui};

use super::controls;
use super::image_gen::picture;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::new_asset::{KINDS, NewRequest};
use crate::theme;
use crate::viewport::Gpu;

/// The tallest the preview is drawn.
const HEIGHT: f32 = 240.0;

/// How often the local packages are listed again.
const PACKAGES_EVERY: Duration = Duration::from_secs(2);

/// What the window holds besides the app's fields: the preview on the GPU
/// and the packages last listed.
#[derive(Default)]
pub struct Pictures {
    pictures: MapListUi,
    read: Option<(PathBuf, Option<Arc<Picture>>)>,
    packages: Option<(Instant, Vec<String>)>,
}

impl Pictures {
    fn packages(&mut self, app: &App) -> Vec<String> {
        let stale = self.packages.as_ref().is_none_or(|(at, _)| at.elapsed() > PACKAGES_EVERY);
        if stale {
            self.packages = Some((Instant::now(), app.new_asset_packages()));
        }
        self.packages.as_ref().map(|(_, p)| p.clone()).unwrap_or_default()
    }

    fn show(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, path: &Path) {
        if self.read.as_ref().is_none_or(|(p, _)| p != path) {
            self.read = Some((path.to_owned(), picture(path)));
        }
        let Some(pic) = self.read.as_ref().and_then(|(_, p)| p.clone()) else {
            ui.text_colored(theme::ERROR, format!("{} does not read", path.display()));
            return;
        };
        let size = [pic.width as f32 * HEIGHT / pic.height.max(1) as f32, HEIGHT];
        match self.pictures.picture(gpu, "new-asset/preview", &pic) {
            Some(tex) => {
                ui.image(tex, size);
            }
            None => ui.text_disabled("(no picture)"),
        }
    }
}

pub fn window(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>) {
    if !app.new_asset.form.open {
        return;
    }
    app.imagegen.poll();
    let mut open = true;
    ui.window("New asset###new-asset")
        .size([480.0, 680.0], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app, st, gpu));
    app.new_asset.form.open = open;
}

fn body(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>) {
    app.codex_settings();
    app.codex.refresh_if_stale();
    theme::section(ui, "What to make");
    let labels: Vec<&str> = KINDS.iter().map(|k| k.label).collect();
    let at = app.new_asset.form.kind.min(KINDS.len() - 1);
    if let Some(i) = controls::segmented(ui, &labels, "new-asset-kind", at) {
        app.new_asset.form.kind = i;
    }
    let kind = &KINDS[app.new_asset.form.kind.min(KINDS.len() - 1)];
    ui.text_disabled(format!("{} ({} by {} pixels)", kind.about, kind.size.0, kind.size.1));

    theme::section(ui, "What it shows");
    ui.set_next_item_width(-1.0);
    ui.input_text("##new-asset-prompt", &mut app.new_asset.form.prompt)
        .hint("a rusty metal floor with hazard stripes")
        .build();
    ui.set_next_item_width(-1.0);
    ui.input_text("##new-asset-name", &mut app.new_asset.form.name)
        .hint("name (made from the words)")
        .build();

    theme::section(ui, "Keep it in");
    let packages = st.packages(app);
    package_row(ui, app, &packages);

    let off = codex_state(ui, app);
    let off = off.or_else(|| {
        app.new_asset.form.prompt.trim().is_empty().then_some("Say what the picture shows")
    });
    if controls::primary_action_off(ui, "Make it", "new-asset-go", off) {
        let form = &app.new_asset.form;
        let req = NewRequest {
            kind: kind.id.to_owned(),
            prompt: form.prompt.clone(),
            name: Some(form.name.clone()).filter(|n| !n.trim().is_empty()),
            package: Some(form.package.clone()).filter(|p| !p.is_empty()),
            size: None,
            brief: None,
        };
        app.new_asset.form.line = match app.new_asset_start(req) {
            Ok(v) => format!("making {}", v["tag"].as_str().unwrap_or("the picture")),
            Err(e) => e.to_string(),
        };
    }
    result(ui, app, st, gpu, &packages);
    if !app.new_asset.form.line.is_empty() {
        ui.separator();
        ui.text_disabled(app.new_asset.form.line.clone());
    }
}

/// The package the picture is kept in: the one picked, the edit target, or
/// the first there is.
fn package_row(ui: &Ui, app: &mut App, packages: &[String]) {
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
    if packages.len() <= 4 {
        let at = packages.iter().position(|p| *p == app.new_asset.form.package).unwrap_or(0);
        let names: Vec<&str> = packages.iter().map(String::as_str).collect();
        if packages.len() == 1 {
            ui.text(format!("Package {}", packages[0]));
        } else if let Some(i) = controls::segmented(ui, &names, "new-asset-package", at) {
            app.new_asset.form.package = packages[i].clone();
        }
    } else {
        ui.set_next_item_width(-1.0);
        ui.input_text("##new-asset-package", &mut app.new_asset.form.package)
            .hint("package id")
            .build();
    }
}

/// What Codex needs before it can draw, as the window says it. `Some` is the
/// reason Make it is off.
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

/// The newest asset: working, its picture and Keep, or why it failed.
fn result(ui: &Ui, app: &mut App, st: &mut Pictures, gpu: &mut Gpu<'_>, _packages: &[String]) {
    let Ok(r) = app.new_asset_report(None) else {
        return;
    };
    theme::section(ui, "The picture");
    ui.text_disabled(r["tag"].as_str().unwrap_or(""));
    match r["state"].as_str() {
        Some("running") => ui.text("Codex is drawing it. This takes about a minute."),
        Some("failed") => {
            crate::ui::states::failed(ui, "The picture was not made", r["why"].as_str().unwrap_or(""));
            if let Some(fix) = r["fix"].as_str() {
                ui.text_disabled(fix);
            }
        }
        Some("done") => {
            if let Some(path) = r["path"].as_str() {
                st.show(ui, gpu, Path::new(path));
                let package = app.new_asset.form.package.clone();
                let kept = r["kept"]["tag"].as_str().map(str::to_owned);
                if let Some(tag) = kept {
                    ui.text(format!("Kept as {tag} in {}", r["kept"]["package"].as_str().unwrap_or("")));
                }
                let off = package.is_empty().then_some("Make a package first");
                if controls::primary_action_off(ui, "Keep", "new-asset-keep", off) {
                    app.new_asset.form.line = match app.new_asset_keep(None, &package, None) {
                        Ok(v) => format!("kept {} in {package}", v["tag"].as_str().unwrap_or("")),
                        Err(e) => format!("{e:?}"),
                    };
                }
                ui.same_line();
                if controls::action_off(ui, "Open the picture", "new-asset-open", None) {
                    let _ = std::process::Command::new("open").arg(path).spawn();
                }
            }
        }
        _ => {}
    }
}
