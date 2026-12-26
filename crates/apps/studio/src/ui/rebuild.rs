//! The engine edit loop in the window (docs/apps/studio/engine-loop.md):
//! **Rebuild game**, and the World's picture before and after the build
//! with a wipe between them.
//!
//! Both are functions a bar or a panel places: [`button`] ([`width`] is its
//! room, 0 when the running game is no checkout's build) and [`compare`],
//! once a frame. The progress is the footer's (`app::activity`), the
//! errors the Error List's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};

use super::controls;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::rebuild::{Part, Phase};
use crate::theme;
use crate::viewport::Gpu;

const POPUP: &str = "Before and after###rebuild-compare";
/// The pictures' width: the World's own is halved at most on a laptop.
const WIDTH: f32 = 960.0;

/// The dialog's state.
#[derive(Default)]
pub struct RebuildUi {
    open: bool,
    /// Where the wipe is, 0 to 1 from the left: before to its left, after
    /// to its right.
    wipe: Option<f32>,
    pictures: MapListUi,
    read: Vec<(PathBuf, Option<Arc<Picture>>)>,
}

fn labels(app: &App) -> [Option<&'static str>; 2] {
    let first = match app.rebuild.phase() {
        Phase::Idle if app.rebuild.offered() => Some("Rebuild game"),
        Phase::Idle => None,
        Phase::Building => Some("Stop build"),
        Phase::Cancelling => Some("Stopping build"),
        Phase::Built | Phase::Restarting | Phase::GoingBack => Some(match app.rebuild.part() {
            Part::Game => "Starting game",
            Part::Renderer => "Starting renderer",
        }),
    };
    let both = app.rebuild.last().is_some_and(|o| o.before.is_some() && o.after.is_some());
    [first, (both && !app.rebuild.busy()).then_some("Compare")]
}

/// The room [`button`] takes; 0 when it draws nothing.
pub(super) fn width(ui: &Ui, app: &App) -> f32 {
    labels(app).into_iter().flatten().map(|label| controls::button_width(ui, label)).sum()
}

/// **Rebuild game**, which is **Stop build** while it builds, and
/// **Compare** once there is a before and an after. The same call as
/// `game.rebuild`. Drawn at the cursor, on one row.
pub(super) fn button(ui: &Ui, app: &mut App, st: &mut RebuildUi) {
    let [first, compare] = labels(app);
    let [x, y] = ui.cursor_pos();
    if let Some(label) = first {
        let off = match app.rebuild.phase() {
            Phase::Idle | Phase::Building => None,
            _ => Some("The build is over: wait for its first picture"),
        };
        if controls::action_off(ui, label, "rebuild-game", off) {
            let done = if app.rebuild.busy() { app.rebuild.cancel() } else { app.start_rebuild(Part::Game, None, false, true) };
            if let Err(why) = done {
                app.error(format!("Rebuild: {why}"));
            }
        }
        if off.is_none() {
            let tip = match app.rebuild.phase() {
                Phase::Building => format!("Building {}. The game runs on until it is done", app.rebuild.step()),
                _ => "Build h2 from your source, then start the game again right here".to_owned(),
            };
            ui.set_item_tooltip(controls::tooltip(&tip));
        }
    }
    if let Some(label) = compare {
        let x = x + first.map_or(0.0, |label| controls::button_width(ui, label));
        ui.set_cursor_pos([x, y]);
        if controls::ghost(ui, label, "rebuild-compare") {
            st.open = true;
        }
        ui.set_item_tooltip("The picture before and after the last build");
    }
}

/// The before and after of the last rebuild, over the window while it is
/// asked for: **Compare**, or the end of a rebuild the button started.
pub(super) fn compare(ui: &Ui, app: &mut App, st: &mut RebuildUi, gpu: &mut Gpu<'_>) {
    st.open |= std::mem::take(&mut app.rebuild.show_compare);
    let pair = app.rebuild.last().and_then(|o| Some((o.before.clone()?, o.after.clone()?, o.line())));
    let Some((before, after, line)) = pair else {
        st.open = false;
        return;
    };
    if !st.open && !ui.is_popup_open(POPUP) {
        return;
    }
    let mut want = st.open;
    let width = controls::dialog_width(ui, WIDTH);
    let max = [width + 2.0 * theme::WINDOW_PADDING[0] + 4.0, ui.main_viewport().work_size()[1]];
    controls::dialog(ui, POPUP, &mut want, [max[0], 200.0], max, || {
        ui.text_wrapped(&line);
        match (st.texture(gpu, &before), st.texture(gpu, &after)) {
            (Some(before), Some(after)) => wipe(ui, &mut st.wipe, width, before, after),
            _ => ui.text_colored(theme::ERROR, "The pictures do not read"),
        }
        false
    });
    st.open = want;
}

type Shown = (dear_imgui_rs::TextureId, [f32; 2]);

/// `after` over the whole frame and `before` over its left part, up to the
/// pointer while the button is held.
fn wipe(ui: &Ui, at: &mut Option<f32>, width: f32, before: Shown, after: Shown) {
    let height = width * after.1[1] / after.1[0].max(1.0);
    let [x, y] = ui.cursor_screen_pos();
    ui.invisible_button("##rebuild-wipe", [width, height]);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        *at = Some(((ui.io().mouse_pos()[0] - x) / width).clamp(0.0, 1.0));
    }
    ui.set_item_tooltip("Drag to wipe between before and after");
    let share = at.unwrap_or(0.5);
    let split = x + width * share;
    let dl = ui.get_window_draw_list();
    dl.add_image(after.0, [x, y], [x + width, y + height], [0.0; 2], [1.0; 2], theme::IMAGE);
    dl.add_image(before.0, [x, y], [split, y + height], [0.0; 2], [share, 1.0], theme::IMAGE);
    dl.add_line([split, y], [split, y + height], theme::TEXT).build();
    ui.text_disabled("Before");
    ui.same_line();
    let word = ui.calc_text_size("After")[0];
    let [_, row] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + width - word, row]);
    ui.text_disabled("After");
}

impl RebuildUi {
    fn texture(&mut self, gpu: &mut Gpu<'_>, path: &Path) -> Option<Shown> {
        let pic = match self.read.iter().find(|(p, _)| p == path) {
            Some((_, pic)) => pic.clone(),
            None => {
                let pic = std::fs::read(path)
                    .ok()
                    .and_then(|bytes| bitmap_edit::decode_png(&bytes).ok())
                    .map(|(width, height, rgba)| Arc::new(Picture { width, height, rgba }));
                // Two pictures are shown at a time: the last pair goes.
                if self.read.len() >= 2 {
                    self.read.clear();
                    self.pictures.forget(gpu, "rebuild/");
                }
                self.read.push((path.to_owned(), pic.clone()));
                pic
            }
        }?;
        let id = self.pictures.picture(gpu, &format!("rebuild/{}", path.display()), &pic)?;
        Some((id, [pic.width as f32, pic.height as f32]))
    }
}
