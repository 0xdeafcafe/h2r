//! Switches are one bordered list, two to a line where their names fit.
//! The bits the definition names come first; the rest stay folded at the
//! end as `Bit 7`. A word with no names shows every bit it stores.
use dear_imgui_rs::Key;

use super::{Cx, Row, picker, row};
use crate::app::{Action, TagAction};
use crate::ui::kit::button::{self, Flag};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;

/// Bulk edits address exactly the switches given, preserving the others
/// of the word.
fn set_visible(value: u64, bits: &[picker::Bit], on: bool) -> u64 {
    let mask = bits.iter().fold(0u64, |mask, b| mask | (1 << b.bit));
    if on { value | mask } else { value & !mask }
}

/// The switch an arrow goes to from `index`, in a list `cols` across.
fn neighbour(index: usize, len: usize, cols: usize, key: Key) -> Option<usize> {
    match key {
        Key::UpArrow => index.checked_sub(cols),
        Key::DownArrow if index + cols < len => Some(index + cols),
        Key::LeftArrow if !index.is_multiple_of(cols) => Some(index - 1),
        Key::RightArrow if index % cols + 1 < cols && index + 1 < len => Some(index + 1),
        _ => None,
    }
}

/// The bits a definition names, or every bit of a word it names none of.
fn named(bits: Vec<picker::Bit>) -> Vec<picker::Bit> {
    if bits.iter().any(|b| b.name.is_some()) { bits.into_iter().filter(|b| b.name.is_some()).collect() } else { bits }
}

impl Cx<'_, '_> {
    /// The switches of a word. In the form the row's cursor walks them:
    /// the arrows move it, Space flips the one it is on.
    pub(super) fn flags(&mut self, at: u32, r: &Row, b: &[u8], bytes: u8, names: &[String], width: f32) {
        let ui = self.ui;
        let id = format!("flags-{:x}", r.address);
        let value = row::le(b);
        let bits = picker::bits(names, u32::from(bytes) * 8);
        if bits.iter().all(|b| b.name.is_none()) {
            button::open_unnamed(&id);
        }
        let list: Vec<Flag<'_>> = bits
            .iter()
            .map(|b| Flag { bit: b.bit, name: if b.name.is_some() { &b.label } else { "" }, does: super::rows::does(r) })
            .collect();
        let mut next = value;
        let keys = self.form && self.st.cursor.field(r.address) && self.st.cursor.by_keys && !self.st.block_keys;
        let mut here = None;
        if keys && self.st.cursor.editing && !ui.io().want_text_input() {
            let open = button::unnamed_open(&id);
            let (named, unnamed): (Vec<u32>, Vec<u32>) = {
                let (a, b): (Vec<_>, Vec<_>) = bits.iter().partition(|b| b.name.is_some());
                (a.iter().map(|b| b.bit).collect(), b.iter().map(|b| b.bit).collect())
            };
            let shown: Vec<u32> = named.into_iter().chain(unnamed.into_iter().filter(|_| open)).collect();
            let index = self.st.cursor.bit.and_then(|bit| shown.iter().position(|b| *b == bit)).unwrap_or(0);
            let across = button::flags_across(ui, &list, width);
            let to = [Key::UpArrow, Key::DownArrow, Key::LeftArrow, Key::RightArrow]
                .into_iter()
                .find(|&key| ui.is_key_pressed(key))
                .and_then(|key| neighbour(index, shown.len(), across, key));
            here = shown.get(to.unwrap_or(index)).copied();
            self.st.cursor.bit = here;
        }
        if self.row_key(r, "play") && r.read_only.is_none() {
            // The first Space on the row takes its first switch.
            let bit = here.or_else(|| named(bits.clone()).first().map(|b| b.bit));
            self.st.cursor.edit_by_keys();
            self.st.cursor.bit = bit;
            here = bit;
            next ^= bit.map_or(0, |bit| 1 << bit);
        }
        let was = (r.edited || r.saved_edited).then(|| self.set_beside(at, r)).flatten().map(|b| row::le(&b) as u32);
        let before = next as u32;
        let mut word = before;
        if button::flags(ui, &id, &mut word, was, &list, width, here, r.read_only) {
            if self.form {
                self.st.cursor.bit = Some((word ^ before).trailing_zeros());
            }
            next = u64::from(word);
        }
        if next != value {
            self.write_flags(r, bytes, next);
        }
    }

    fn write_flags(&mut self, r: &Row, bytes: u8, value: u64) {
        self.write(r.address, value.to_le_bytes()[..usize::from(bytes)].to_vec(), &r.field.name);
        self.actions.push(Action::Tag(TagAction::Seal));
    }

    /// The row menu's commands for every named switch at once.
    pub(super) fn flags_menu(&mut self, r: &Row, bytes: u8, names: &[String]) {
        let Some(b) = self.doc.read(self.tag, r.address, u32::from(bytes)) else { return };
        let value = row::le(&b);
        let bits = named(picker::bits(names, u32::from(bytes) * 8));
        for (id, words, does, icon, on) in [
            ("flags-on", "Turn all on", "Ticks every one that has a name", Icon::Done, true),
            ("flags-off", "Turn all off", "Clears every one that has a name", Icon::Close, false),
        ] {
            let next = set_visible(value, &bits, on);
            let why = r.read_only.or((next == value).then_some("They already are"));
            if MenuRow::new(id, words).does(does).icon(icon).off(why).show(self.ui) {
                self.write_flags(r, bytes, next);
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
    fn bulk_edits_touch_only_the_bits_with_names() {
        let bits = named(picker::bits(&["loud".into(), "_".into(), "quiet".into()], 32));
        assert_eq!(set_visible(0x8000_0002, &bits, true), 0x8000_0007);
        assert_eq!(set_visible(0x8000_0007, &bits, false), 0x8000_0002);
        assert_eq!(named(picker::bits(&["_".into()], 16)).len(), 16);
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

    /// One press on a switch's row flips it as one undo step. The bits
    /// with no name stay behind their line until it is pressed; bit 17 is
    /// on in the fixture and has no name.
    #[test]
    fn a_press_flips_one_switch_and_the_unnamed_ones_stay_folded() {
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
        let id = |bit: u32| format!("###flags-{addr:x}-{bit}");
        assert_eq!(read(&app), 0x20001);
        assert!(h.scene.find(&format!("Bit 17{}", id(17))).is_err(), "folded");
        click(&mut h, &mut app, &mut st, &format!("Quiet{}", id(1)));
        assert_eq!(read(&app), 0x20003);
        app.dispatch(Action::Undo);
        assert_eq!(read(&app), 0x20001);
        click(&mut h, &mut app, &mut st, &format!("###flags-{addr:x}-unnamed"));
        click(&mut h, &mut app, &mut st, &format!("Bit 17{}", id(17)));
        assert_eq!(read(&app), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
