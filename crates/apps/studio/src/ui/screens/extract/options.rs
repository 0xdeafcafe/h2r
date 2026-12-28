//! Properties: the folder the files go in, and the options of the kinds
//! that are picked.

use std::path::Path;

use dear_imgui_rs::Ui;

use super::list::List;
use super::{CHOOSE, Does, NO_DIALOGS, REVEAL, folder_name};
use crate::app::extract::{Cube, Kind, StringsFormat, Units, Up, VariantFiles};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Boxed, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{touch, words};
use crate::ui::screens::parts::{opens, says, words_in};
use crate::ui::shell::Cx;

/// The typed name lists, as `Extract::lists` has them: the name, the id,
/// what an empty one means and whose names they are.
const LISTS: [(&str, &str, &str, &str); 4] = [
    ("Variants", "extract-variants", "All variants", "The variants to write"),
    ("Regions", "extract-regions", "All regions", "The regions to keep"),
    ("Permutations", "extract-perms", "The variant's", "The permutations to keep. A star writes each on its own"),
    ("Clips", "extract-clips", "All clips", "The animations to write"),
];

/// The bands, folded or open.
pub(super) struct Options {
    folder: bool,
    /// Ask for focus on the next frame, or keep the full input open while editing.
    edit_folder: Option<bool>,
    sounds: bool,
    shapes: bool,
    models: bool,
    bitmaps: bool,
    strings: bool,
    scenarios: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { folder: true, edit_folder: None, sounds: true, shapes: true, models: true, bitmaps: true, strings: true, scenarios: true }
    }
}

fn prop<'a>(id: &'a str, tip: Tip<'a>) -> Property<'a> {
    Property { id, tip, fixed: true, ..Property::default() }
}

/// A setting that is on or off: its name, and the words beside the box.
fn tick(ui: &Ui, id: &str, name: &str, words: &str, does: &str, on: &mut bool) -> bool {
    let mut hit = false;
    let row = format!("{id}-row");
    prop(&row, Tip::new(name, does)).show(ui, |_, _| hit = check(ui, id, &Tip::new(words, does), on, false, None));
    hit
}

/// One of two, each with what it does.
fn either<T: Copy + PartialEq>(ui: &Ui, id: &str, name: &str, does: &str, of: [(&str, &str, T); 2], on: &mut T) {
    let words = of.map(|(word, does, _)| (word, does));
    let now = usize::from(*on == of[1].2);
    let row = format!("{id}-row");
    prop(&row, Tip::new(name, does)).show(ui, |_, _| {
        if let Some(n) = tabs::switch(ui, id, &words, now) {
            *on = of[n].2;
        }
    });
}

fn folder_field(ui: &Ui, width: f32, output: &mut String, default: &str, full: &str, edit: &mut Option<bool>) {
    let mut value = folder_name(Path::new(output.as_str()));
    let tip = Tip::new("Destination", "Clear the field to use the default folder").note(full);
    let pad = space::FIELD + size::DIALOG_BORDER;
    let room = width - 2.0 * pad;
    let hint = words::fit_middle(ui, default, room);
    let opening = edit.take();
    if opening.is_none() && ui.calc_text_size(&value)[0] > room {
        let shown = words::fit_middle(ui, &value, room);
        let tip = tip.key(Bound::Focused("Return"));
        let hit = Boxed { tip, width, ..Default::default() }.show(ui, |width| {
            let hit = touch::touch(ui, "##extract-out", [width, size::field()], &tip);
            touch::text(ui, &crate::theme::paint(), hit.min[0] + pad, hit.min[1], size::field(),
                room, crate::ui::kit::tokens::TEXT, &shown);
            hit
        });
        if hit.clicked {
            *edit = Some(true);
            crate::perf::keep_drawing("focus the extract destination");
        }
        return;
    }
    let mut opening = opening.unwrap_or_default();
    if opening {
        ui.set_keyboard_focus_here();
    }
    if TextField::new("extract-out", tip, &hint, width).show_at_end(ui, &mut value, &mut opening) {
        *output = value;
    }
    // The keyboard comes in a frame after it is asked for: until the caret
    // stands at the end the field stays, or it would go before a letter came.
    *edit = if opening {
        crate::perf::keep_drawing("focus the extract destination");
        Some(true)
    } else {
        ui.is_item_active().then_some(false)
    };
}

fn destination(ui: &Ui, output: &mut String, default: &str, full: &str, edit: &mut Option<bool>, dialogs: bool) -> Option<Does> {
    layout::column(ui, |form| form.inset(Pad::all(space::EDGE), |form| {
        form.gap(space::WORD);
        form.put(|width| folder_field(ui, width, output, default, full, edit));
        form.put(|width| {
            let buttons = [
                Button::new("extract-pick-folder", "Choose\u{2026}", CHOOSE).icon(Icon::Folder)
                    .key(Bound::Own("O")).off((!dialogs).then_some(NO_DIALOGS)),
                Button::new("extract-show-folder", host_shell::words::show_in_manager(), REVEAL).icon(Icon::FolderOpen),
            ];
            let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
            let mut asked = None;
            layout::flow(ui, width, [space::WORD; 2], &sizes, |n, cell| {
                if buttons[n].width(cell.width()).show(ui) {
                    asked = Some([Does::Choose, Does::RevealDestination][n]);
                }
            });
            asked
        })
    }))
}

impl Options {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, list: &List) -> Option<Does> {
        let ui = cx.ui;
        let mut asked = None;
        let counts = list.picked(cx.app);
        let has = |kind: Kind| counts[kind as usize] > 0;
        let dialogs = cx.studio.dialogs;
        let default = folder_name(&cx.app.extract_default_out());
        let out = cx.app.extract_out();
        let full = out.to_string_lossy();
        let next = if cx.app.extract_result_root().is_some_and(|root| root != out.as_path()) { "Next run" } else { "" };
        let extract = &mut cx.app.extract;
        Area::here(ui, cx.room).scroll(ui, "##extract-options", |column| column.put(|_| {
            if let Some(why) = &extract.note {
                says(ui, Level::Warning, why);
            }
            if opens(ui, "extract-folder", "Destination", next, &mut self.folder) {
                asked = destination(ui, &mut extract.out, &default, &full, &mut self.edit_folder, dialogs);
            }
            let o = &mut extract.options;
            if has(Kind::Sound) && opens(ui, "extract-sounds", "Sounds", "WAV", &mut self.sounds) {
                let does = "Also writes each sound as a FLAC, which holds the same samples";
                tick(ui, "extract-flac", "FLAC", "Beside each WAV", does, &mut o.flac);
                let does = "Also writes each sound's class, pitch and volume ranges as a text file";
                tick(ui, "extract-sound-json", "JSON", "Include settings", does, &mut o.sound_json);
            }
            // A structure takes some of a model's options.
            let (models, levels) = (has(Kind::Model), has(Kind::Structure));
            let words = match (models, levels) {
                (true, true) => "Models and structures",
                (true, false) => "Shapes",
                _ => "Structures",
            };
            if (models || levels) && opens(ui, "extract-shapes", words, "glTF", &mut self.shapes) {
                let does = "Also writes each as an OBJ, which more tools read but has no bones";
                tick(ui, "extract-obj", "OBJ", "Beside each GLB", does, &mut o.obj);
                let does = "Writes the shaders as glTF materials and their pictures as PNG files";
                tick(ui, "extract-materials", "Materials", "With PNG textures", does, &mut o.materials);
                let does = "Writes the shape that shots and players hit";
                tick(ui, "extract-collision", "Collision", "Separate file", does, &mut o.collision);
                let of = [
                    ("Y up", "Turns the model to stand as glTF tools expect", Up::Y),
                    ("Z up", "Leaves the axes as the tag has them", Up::Z),
                ];
                either(ui, "extract-up", "Up", "Which way is up in the files", of, &mut o.up);
                let of = [
                    ("Metres", "Writes lengths in metres: a world unit is 3.048 m", Units::Metres),
                    ("World", "Leaves lengths as the tag has them: a world unit is 10 feet", Units::World),
                ];
                either(ui, "extract-units", "Units", "What a length of 1 is in the files", of, &mut o.units);
            }
            if models && opens(ui, "extract-models", "Models", "", &mut self.models) {
                let does = "Writes the bones, and how much each vertex follows each of them";
                tick(ui, "extract-skeleton", "Skeleton", "With skin weights", does, &mut o.skeleton);
                let does = "Writes the named points things attach to, as empty nodes";
                tick(ui, "extract-markers", "Markers", "As empty nodes", does, &mut o.markers);
                let does = "Writes the shapes the game moves the object with";
                tick(ui, "extract-physics", "Physics", "Separate file", does, &mut o.physics);
                let of = [
                    ("Finest", "Writes the model drawn from close by only", false),
                    ("Every one", "Also writes the simpler models drawn from further away", true),
                ];
                either(ui, "extract-lods", "Detail", "Which levels of detail are written", of, &mut o.all_lods);
                let of = [
                    ("One file", "Writes a model's variants side by side in one glb", VariantFiles::Nodes),
                    ("A file each", "Writes one glb for each of a model's variants", VariantFiles::Separate),
                ];
                either(
                    ui,
                    "extract-variant-files",
                    "Variants go in",
                    "How the variants are written",
                    of,
                    &mut o.variant_files,
                );
                let mut clips = o.animations.is_some();
                let does = "Writes the model's animations, all of them or those named under Clips";
                let mut changed = tick(ui, "extract-anims", "Animations", "From its graph", does, &mut clips);
                if changed {
                    o.animations = clips.then(Vec::new);
                }
                for (n, (name, id, hint, does)) in LISTS.into_iter().enumerate() {
                    let off = (n == 3 && !clips).then_some("Animations are not written");
                    let does = format!("{does}. Names with commas between");
                    let tip = Tip::new(name, &does);
                    let row = format!("{id}-row");
                    prop(&row, tip).show(ui, |w, _| {
                        changed |= TextField::new(id, tip, hint, w).off(off).show(ui, &mut extract.lists[n]);
                    });
                }
                if changed {
                    extract.read_lists();
                }
            }
            let o = &mut extract.options;
            if has(Kind::Bitmap) && opens(ui, "extract-bitmaps", "Pictures", "PNG", &mut self.bitmaps) {
                let of = [
                    ("Six faces", "Writes a cube map as six pictures, one a side", Cube::Faces),
                    ("A cross", "Writes a cube map as one picture, its sides laid out 4 by 3", Cube::Cross),
                ];
                either(ui, "extract-cube", "Cube maps", "How a picture of six sides is written", of, &mut o.cube);
                let does = "Also writes each picture as the game packs it, with every smaller size";
                tick(ui, "extract-dds", "DDS", "Beside each PNG", does, &mut o.dds);
            }
            if has(Kind::Strings) && opens(ui, "extract-strings", "Strings", "", &mut self.strings) {
                let of = [
                    ("JSON", "Writes each string list as one JSON file", StringsFormat::Json),
                    ("CSV", "Writes each string list as a table for a spreadsheet", StringsFormat::Csv),
                ];
                either(ui, "extract-format", "Format", "What a string list is written as", of, &mut o.strings);
            }
            if has(Kind::Scenario) && opens(ui, "extract-scenarios", "Levels", "JSON", &mut self.scenarios) {
                words_in(ui, "Extract saves all placements in one file.");
            }
        }));
        asked
    }
}
