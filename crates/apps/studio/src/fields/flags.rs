//! Switches on the Sheet. The definition's named bits make the grid.
//! Where it has no names the grid exposes the whole word as Bit 0, Bit 1,
//! ... instead. Holes in a partly named word stay behind Unnamed bits.

use std::sync::Arc;

use dear_imgui_rs::Key;
use tags::registry::{Kind, Layout};

use super::{Cx, GAP, NodeLead, Row, picker, row, tree_row};
use crate::app::{Action, TagAction};
use crate::theme::{self, ButtonKind};
use crate::ui::controls::{self, sheet};

const INLINE: usize = 12;
const FILTER_AFTER: usize = 16;
const OPEN_LIMIT: usize = 6;

/// Count the boxes the editor shows directly, ignoring gaps in the names
/// and any that lie outside the stored word.
fn grid_len(bytes: u8, names: &[String]) -> usize {
    let width = usize::from(bytes) * 8;
    let named = names.iter().take(width).filter(|n| row::is_name(n)).count();
    if named == 0 { width } else { named }
}

fn starts_open(layout: &Layout, section: &str) -> bool {
    layout.fields.iter()
        .filter(|f| f.section == section && matches!(&f.kind,
            Kind::Flags { bytes, bits } if grid_len(*bytes, bits) > INLINE))
        .nth(OPEN_LIMIT)
        .is_none()
}

const CELL_MIN: f32 = 64.0;

/// Give a grid enough room for the columns it would use below the label.
pub(super) fn minimum(bytes: u8, names: &[String], form_width: f32) -> f32 {
    let len = grid_len(bytes, names);
    // A single named bit can use the whole column on its own.
    columns(len, form_width, sheet::WIDE).min(len) as f32 * CELL_MIN
}

fn columns(len: usize, form_width: f32, width: f32) -> usize {
    let wanted = if len > INLINE || form_width >= sheet::SMALL_FORM { 3 } else { 2 };
    // A very narrow inspector still needs room for a tick and a word.
    wanted.min((width / CELL_MIN).floor() as usize).max(1)
}

/// Bulk edits address exactly the visible switches, preserving unnamed
/// bits in mixed words and switches hidden by a filter.
fn set_visible(value: u64, bits: &[picker::Bit], on: bool) -> u64 {
    let mask = bits.iter().fold(0u64, |mask, b| mask | (1 << b.bit));
    if on { value | mask } else { value & !mask }
}

/// Move by visible cells, even when a filter has left holes in the word.
fn neighbour(index: usize, len: usize, cols: usize, key: Key) -> Option<usize> {
    match key {
        Key::UpArrow => index.checked_sub(cols),
        Key::DownArrow if index + cols < len => Some(index + cols),
        Key::LeftArrow if !index.is_multiple_of(cols) => Some(index - 1),
        Key::RightArrow if index % cols + 1 < cols && index + 1 < len => Some(index + 1),
        _ => None,
    }
}

impl Cx<'_, '_> {
    /// A short grid starts at the label's top. A long one starts with its
    /// count and can fold to that line, even on a read-only tag.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn flags(
        &mut self,
        at: u32,
        layout: &Arc<Layout>,
        r: &Row,
        b: &[u8],
        bytes: u8,
        names: &[String],
        width: f32,
    ) {
        let ui = self.ui;
        let x = ui.cursor_pos()[0];
        let key = (self.tag, r.address);
        let value = row::le(b);
        let word = u32::from(bytes) * 8;
        let len = grid_len(bytes, names);
        let _grid = ui.begin_group();
        if self.row_key(r, "play") && r.read_only.is_none() {
            self.st.flag_open.insert(key, true);
        }
        if len > INLINE {
            let mut open = self.st.flag_open.get(&key).copied()
                .unwrap_or_else(|| starts_open(layout, &r.field.section));
            let text = row::flags_well_text(names, value, word, open);
            let button = if value == 0 || self.numeric_default(r.field) == Some(value as f64) {
                theme::field_button_faint
            } else {
                theme::field_button
            };
            let head_w = width.min(sheet::M);
            if button(ui, "flags-well", &text, theme::Trail::Chevron, head_w) {
                open = !open;
                self.st.flag_open.insert(key, open);
            }
            if ui.calc_text_size(&text)[0] + theme::FIELD_TRAIL_SPACE > head_w {
                ui.set_item_tooltip(&text);
            }
            self.hover(at, layout, r);
            if !open {
                return;
            }
        }

        let (mut main, mut other): (Vec<_>, Vec<_>) = picker::bits(names, word)
            .into_iter().partition(|bit| bit.name.is_some());
        if main.is_empty() {
            std::mem::swap(&mut main, &mut other);
        }
        if len > FILTER_AFTER {
            ui.set_cursor_pos_x(x);
            let text = self.st.text.entry(key).or_default();
            theme::search(ui, &format!("flag-filter{:x}", r.address), "Filter switches", text, width.min(sheet::M));
            if !text.is_empty() {
                let query = text.to_lowercase();
                main.retain(|bit| bit.label.to_lowercase().contains(&query));
            }
        }

        let cols = columns(len, self.form_width, width);
        let mut next = value;
        if main.is_empty() {
            ui.set_cursor_pos_x(x);
            ui.text_colored(theme::DIM, controls::fit_text(ui, "No matching switches", width));
        } else {
            let _off = theme::off(ui, r.read_only);
            self.bit_columns(at, layout, r, &mut next, &main, cols, x, width);
            if len > INLINE {
                ui.set_cursor_pos_x(x);
                let on = theme::button(ui, "All on", ButtonKind::Ghost);
                self.hover(at, layout, r);
                if ui.item_rect_size()[0] + GAP + theme::action_width(ui, "All off", ButtonKind::Ghost) <= width {
                    ui.same_line_with_spacing(0.0, GAP);
                } else {
                    ui.set_cursor_pos_x(x);
                }
                let off = theme::button(ui, "All off", ButtonKind::Ghost);
                self.hover(at, layout, r);
                if on || off {
                    next = set_visible(value, &main, on);
                }
            }
        }

        if !other.is_empty() {
            let set = other.iter().filter(|b| value >> b.bit & 1 != 0).count();
            let label = format!("Unnamed bits ({}) · {set} on", other.len());
            ui.set_cursor_pos_x(x);
            let lead = NodeLead::measured(x, ui.cursor_screen_pos()[0], width, ui.frame_height(), true, width);
            let id = format!("ubits{:x}", r.address);
            if let Some(_tree) = tree_row(ui, &lead, &id, &label, None) {
                let _off = theme::off(ui, r.read_only);
                self.bit_columns(at, layout, r, &mut next, &other, cols, x, width);
            }
        }
        if next != value {
            self.write(r.address, next.to_le_bytes()[..usize::from(bytes)].to_vec(), &r.field.name);
            self.actions.push(Action::Tag(TagAction::Seal));
        }
    }

    /// Studio leaves global keyboard navigation off. Move focus within
    /// this grid only, and draw the focused checkbox's keyboard ring.
    /// Fit each label to its cell so its hit area cannot cover the next box.
    #[allow(clippy::too_many_arguments)]
    fn bit_columns(
        &mut self,
        at: u32,
        layout: &Arc<Layout>,
        r: &Row,
        value: &mut u64,
        bits: &[picker::Bit],
        cols: usize,
        x: f32,
        width: f32,
    ) {
        let ui = self.ui;
        let pitch = ((width + GAP) / cols as f32).floor();
        let room = (pitch - GAP - 24.0).max(0.0);
        let keyboard = self.form && self.st.cursor.field(r.address) && !self.st.block_keys && self.st.cursor.by_keys;
        let keys = r.read_only.is_none() && (if self.form { keyboard } else { ui.is_window_focused() })
            && !ui.io().want_text_input();
        if keyboard && self.st.cursor.bit.is_none() {
            self.st.cursor.bit = bits.first().map(|b| b.bit);
        }
        let bit_at_start = self.st.cursor.bit;
        let pending = self.st.flag_focus;
        for (line_index, line) in bits.chunks(cols).enumerate() {
            for (i, bit) in line.iter().enumerate() {
                if i > 0 {
                    ui.same_line();
                }
                ui.set_cursor_pos_x(x + i as f32 * pitch);
                let mut on = *value >> bit.bit & 1 != 0;
                let label = controls::fit_text(ui, &bit.label, room);
                if pending == Some((self.tag, r.address, bit.bit)) {
                    if keys {
                        ui.set_keyboard_focus_here();
                    }
                    self.st.flag_focus = None;
                }
                let clicked = theme::checkbox(ui, &format!("{label}##b{}", bit.bit), &mut on);
                if clicked && self.form {
                    self.st.cursor.bit = Some(bit.bit);
                }
                let focused = keys && if self.form {
                    self.st.cursor.editing && bit_at_start == Some(bit.bit)
                } else { ui.is_item_focused() };
                if focused {
                    theme::key_ring(ui);
                    let index = line_index * cols + i;
                    let arrows = [Key::UpArrow, Key::DownArrow, Key::LeftArrow, Key::RightArrow];
                    if let Some(key) = arrows.into_iter().find(|&key| ui.is_key_pressed(key))
                        && let Some(to) = neighbour(index, bits.len(), cols, key)
                    {
                        self.st.flag_focus = Some((self.tag, r.address, bits[to].bit));
                        self.st.cursor.bit = Some(bits[to].bit);
                    }
                }
                let space = if self.form {
                    keys && bit_at_start == Some(bit.bit) && self.row_key(r, "play")
                } else {
                    focused && ui.is_key_pressed_with_repeat(Key::Space, false)
                };
                if clicked || space {
                    *value ^= 1 << bit.bit;
                }
                if label != bit.label && r.read_only.is_none() {
                    ui.set_item_tooltip(&bit.label);
                }
                self.hover(at, layout, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;
    use crate::fields::{PanelState, tag_panel};
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::{Condition, WindowFlags};
    use tags::registry::Registry;

    #[test]
    fn arrows_stop_at_the_grid_edges_and_incomplete_last_line() {
        assert_eq!(neighbour(4, 8, 3, Key::UpArrow), Some(1));
        assert_eq!(neighbour(4, 8, 3, Key::DownArrow), Some(7));
        assert_eq!(neighbour(5, 8, 3, Key::DownArrow), None);
        assert_eq!(neighbour(5, 8, 3, Key::RightArrow), None);
        assert_eq!(neighbour(6, 8, 3, Key::LeftArrow), None);
        assert_eq!(neighbour(6, 8, 3, Key::RightArrow), Some(7));
    }

    #[test]
    fn bulk_edits_touch_only_the_bits_in_the_grid() {
        let bits = picker::bits(&["loud".into(), "_".into(), "quiet".into()], 32);
        let visible: Vec<_> = bits.into_iter().filter(|b| b.name.is_some()).collect();
        assert_eq!(set_visible(0x8000_0002, &visible, true), 0x8000_0007);
        assert_eq!(set_visible(0x8000_0007, &visible, false), 0x8000_0002);
        assert_eq!(set_visible(0x8000_0007, &visible[1..], false), 0x8000_0003);
    }

    /// A sparse flags32 with two named bits is a short grid. A word with
    /// no names still has one editable checkbox for every stored bit.
    #[test]
    fn short_grids_follow_the_form_breakpoint_and_long_ones_have_three_columns() {
        let names = ["loud".into(), "_".into(), "quiet".into()];
        assert_eq!(grid_len(4, &names), 2);
        assert_eq!(grid_len(4, &[]), 32);
        assert_eq!(grid_len(2, &["_".into()]), 16);
        assert_eq!(minimum(2, &["loud".into()], 380.0), 64.0);
        assert_eq!(minimum(2, &names, 380.0), 128.0);
        assert_eq!(minimum(2, &[], 380.0), 192.0);
        assert_eq!(columns(12, 719.0, 400.0), 2);
        assert_eq!(columns(12, 720.0, 400.0), 3);
        assert_eq!(columns(13, 480.0, 206.0), 3);
    }

    /// The seventh long grid folds the section's long grids. Short grids
    /// and fields in another section never count towards that limit.
    #[test]
    fn long_grids_start_open_through_six_in_the_same_section() {
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("sections", "\
group test 0x10
  0x0 flags16 a
  0x2 flags16 b
  0x4 flags16 c
  0x6 flags16 d
  0x8 flags16 e
  0xa flags16 f
  0xc flags16 g
  0xe flags16 h bits=one|two
").unwrap();
        let mut layout = Layout::from_definition(defs.group(map::FourCC(*b"test")).unwrap());
        assert!(!starts_open(&layout, ""));
        layout.fields[6].section = "nested".into();
        assert!(starts_open(&layout, ""));
        assert!(starts_open(&layout, "nested"));
    }

    fn registry() -> &'static Registry {
        static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        REGISTRY.get_or_init(|| {
            let schema = tags::schema::Schema::parse(
                "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
            ).unwrap();
            let mut defs = tags::defs::Defs::default();
            defs.parse_into("flags", "\
group weap 0x10
  0x0 f32 speed
  0x4 flags32 flags bits=loud|quiet|a|b|c|d|e|f|g|h|i|j|k|l|m|n|o
  0x8 pad 0x8
").unwrap();
            Registry::build(&schema, &defs)
        })
    }

    /// The long grid folds, filters and edits in place. Each bulk button
    /// is one undo step. Bit 17 is on in the fixture but has no name.
    #[test]
    fn the_grid_folds_filters_and_preserves_unnamed_bits_on_bulk_edits() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([900.0, 900.0], 1.0) else { return };
        let dir = std::env::temp_dir().join(format!("h2studio-flags-grid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(&dir, tag_tests::map(), registry());
        let mut st = PanelState::default();
        let tag = tag_tests::weap_id();
        let addr = tag_tests::WEAP + 4;
        let draw = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState| {
            let mut actions = Vec::new();
            h.draw(|ui| {
                ui.window("Flags test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([800.0, 900.0], Condition::Always)
                    .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                    .build(|| tag_panel(ui, &app.tags, tag, None, st, &mut actions));
            }).unwrap();
            for action in actions {
                app.dispatch(action);
            }
        };
        let click = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, label: &str| {
            let pos = h.scene.find(label).expect(label).1;
            for down in [false, true, false, false] {
                h.mouse(pos, down);
                draw(h, app, st);
            }
        };
        for _ in 0..3 {
            draw(&mut h, &mut app, &mut st);
        }
        let read = |app: &crate::App| row::le(&app.tags.read(tag, addr, 4).unwrap());
        assert_eq!(read(&app), 0x20001);
        assert!(h.scene.find("Loud##b0").is_ok());
        assert!(h.scene.find("Quiet##b1").is_ok());
        click(&mut h, &mut app, &mut st, "flags-well");
        assert!(h.scene.find("Loud##b0").is_err());
        assert!(h.scene.find("All on").is_err());
        click(&mut h, &mut app, &mut st, "flags-well");
        click(&mut h, &mut app, &mut st, "All on");
        assert_eq!(read(&app), 0x3ffff);
        st.text.insert((tag, addr), "qui".into());
        draw(&mut h, &mut app, &mut st);
        assert!(h.scene.find("Loud##b0").is_err());
        assert!(h.scene.find("Quiet##b1").is_ok());
        click(&mut h, &mut app, &mut st, "All off");
        assert_eq!(read(&app), 0x3fffd);
        app.dispatch(Action::Undo);
        assert_eq!(read(&app), 0x3ffff);
        app.dispatch(Action::Undo);
        assert_eq!(read(&app), 0x20001);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
