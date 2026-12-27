//! The engine edit loop in the window (docs/apps/studio/engine-loop.md):
//! **Rebuild the game**, and the World's picture before and after the build
//! with a wipe between them.
//!
//! The toolbar shows what [`offers`] lists and runs it with [`press`];
//! [`compare`] is drawn once a frame. The progress is the status bar's
//! (`app::activity`), the errors the Problems pane's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::map_list::MapListUi;
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::rebuild::{Part, Phase};
use crate::theme;
use crate::ui::kit::{tips, touch};
use crate::viewport::Gpu;

const POPUP: &str = "Before and after###rebuild-compare";
const REBUILD: &str = "rebuild-game";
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

/// One of the loop's two commands, for the toolbar (`shell::toolbar`).
pub(super) struct Offer {
    pub id: &'static str,
    pub words: &'static str,
    pub does: String,
    pub off: Option<&'static str>,
}

/// **Rebuild the game**, which is **Stop build** while it builds, and
/// **Compare** once there is a before and an after: none when the running
/// game is no checkout's build.
pub(super) fn offers(app: &App) -> Vec<Offer> {
    let [first, compare] = labels(app);
    let first = first.map(|words| {
        let (does, off) = match app.rebuild.phase() {
            Phase::Idle => ("Build h2 from your source, then start the game again right here".to_owned(), None),
            Phase::Building => (format!("Building {}. The game runs on until it is done", app.rebuild.step()), None),
            _ => (String::new(), Some("The build is over: wait for the game")),
        };
        Offer { id: REBUILD, words, does, off }
    });
    let compare = compare.map(|words| Offer { id: "rebuild-compare", words, does: "The picture before and after the last build".to_owned(), off: None });
    first.into_iter().chain(compare).collect()
}

/// Run the offer `id`: the same call as `game.rebuild`, or the compare
/// dialog opened.
pub(super) fn press(app: &mut App, st: &mut RebuildUi, id: &str) {
    if id != REBUILD {
        st.open = true;
        return;
    }
    app.dispatch(crate::app::Action::RebuildGame);
}

fn labels(app: &App) -> [Option<&'static str>; 2] {
    let first = match app.rebuild.phase() {
        Phase::Idle if app.rebuild.offered() => Some("Rebuild the game"),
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
    let width = crate::ui::kit::dialog::dialog_width(ui, WIDTH);
    let max = [width + 2.0 * theme::WINDOW_PADDING[0] + 4.0, ui.main_viewport().work_size()[1]];
    crate::ui::kit::dialog::dialog(ui, POPUP, &mut want, [max[0], 200.0], max, || {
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
    let tip = tips::Tip::new("Before and after", "Drag to wipe between before and after. Left and Right move the divide").key(tips::Bound::Focused("Left, Right"));
    let on = touch::touch(ui, "##rebuild-wipe", [width, height], &tip);
    if on.held && ui.is_mouse_down(MouseButton::Left) {
        *at = Some(((ui.io().mouse_pos()[0] - x) / width).clamp(0.0, 1.0));
    }
    let step = i32::from(on.key(ui, Key::RightArrow)) - i32::from(on.key(ui, Key::LeftArrow));
    if step != 0 {
        *at = Some((at.unwrap_or(0.5) + step as f32 * 0.02).clamp(0.0, 1.0));
    }
    let share = at.unwrap_or(0.5);
    let split = x + width * share;
    let dl = ui.get_window_draw_list();
    dl.add_image(after.0, [x, y], [x + width, y + height], [0.0; 2], [1.0; 2], theme::IMAGE);
    dl.add_image(before.0, [x, y], [split, y + height], [0.0; 2], [share, 1.0], theme::IMAGE);
    dl.add_line([split, y], [split, y + height], theme::TEXT).build();
    on.ring(ui, &theme::paint(), false);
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
