//! The tag form's flag value, row cursor and bulk edits.

use dear_imgui_rs::Key;

use super::{Cx, Row, picker, row};
use crate::app::{Action, TagAction};
use crate::ui::kit::flags::{Command, Flag, Flags, Keys, State, name_matches};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;

/// Short captions for long switches in the vehicle and seat grids. The
/// tooltip, expanded list and both searches retain the definition wording.
fn compact_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "can_trigger_automatic_opening_doors" => "Can open automatic doors",
        "kills_riders_at_terminal_velocity" => "Terminal speed kills riders",
        "first_person_camera_slaved_to_gun" => "First person follows gun",
        "allow_vehicle_communication_animations" => "Vehicle comms animations",
        "ai_firing_disabled_by_maximum_acceleration" => "Max accel. stops AI fire",
        "boarding_need_any_passenger" => "Boarding needs a rider",
        "not_valid_without_driver" => "Needs a driver",
        "no_friction_with_driver" => "No friction with a driver",
        "invisible_under_major_damage" => "Hidden with major damage",
        _ => return None,
    })
}

/// The local query a flag-name hit passes from Find a field.
fn local_query<'a>(query: &'a str, list: &[Flag<'_>]) -> &'a str {
    let query = query.trim();
    if !query.starts_with('=') && list.iter().any(|f| !f.name.is_empty() && name_matches(f.name, query)) { query } else { "" }
}

/// Bulk edits address the entire stored word.
fn all_flags(bytes: u8, on: bool) -> u64 {
    if on { u64::MAX >> (64 - u32::from(bytes) * 8) } else { 0 }
}

impl Cx<'_, '_> {
    /// The switch rows, with the form's keyboard cursor when it is here.
    pub(super) fn flags(&mut self, at: u32, r: &Row, b: &[u8], bytes: u8, names: &[String], width: f32) {
        let ui = self.ui;
        let id = format!("flags-{:x}", r.address);
        let value = row::le(b);
        let bits = picker::bits(names, u32::from(bytes) * 8);
        let does = super::rows::does(r);
        let mut list: Vec<_> = bits.iter().map(|b| Flag { bit: b.bit, name: if b.name.is_some() { &b.label } else { "" }, does }).collect();
        let selected = self.st.selected.as_ref().is_some_and(|s| s.tag == self.tag && s.address == r.address);
        let query = if self.form && selected { local_query(&self.st.settings.search, &list) } else { "" };
        let was = (r.edited || r.saved_edited).then(|| self.set_beside(at, r)).flatten().map(|b| row::le(&b));
        let other_changes = if r.edited && r.saved_edited {
            let other = if self.st.settings.compare == super::Compare::Disc { row::saved_bytes } else { row::disc_bytes };
            other(self.doc, self.tag, at, r.field).map_or(0, |b| row::le(&b) ^ value)
        } else {
            0
        };
        let keys = self.form.then(|| {
            let cursor = &self.st.cursor;
            let current = cursor.field(r.address) && !self.st.block_keys;
            let editing = current && cursor.editing && cursor.by_keys;
            let command = if current {
                match cursor.key {
                    Some("play") => Some(Command::Space),
                    Some("flags_return") => Some(Command::Return),
                    Some("flags_escape") => Some(Command::Escape),
                    Some("up") if editing => Some(Command::Move(Key::UpArrow)),
                    Some("down") if editing => Some(Command::Move(Key::DownArrow)),
                    Some("left") if editing => Some(Command::Move(Key::LeftArrow)),
                    Some("right") if editing => Some(Command::Move(Key::RightArrow)),
                    _ => None,
                }
            } else {
                None
            };
            Keys { focused: current && cursor.marked, editing, command }
        });
        let remembered = self.st.open_flags.contains(&r.field.name);
        let state = self.st.flag_boxes.entry(r.address).or_insert_with(|| State::new(remembered));
        state.compact = match r.field.name.as_str() {
            "vehicle_flags" if self.form => Some(6),
            "flags" if self.form && self.prefix.starts_with("seats[") && self.depth == 1 => Some(4),
            _ => None,
        };
        state.page_search(query);
        if !state.is_open() {
            for (flag, bit) in list.iter_mut().zip(&bits) {
                if let Some(short) = bit.name.as_deref().and_then(compact_name) {
                    if r.read_only.is_none() {
                        flag.does = flag.name;
                    }
                    flag.name = short;
                }
            }
        }
        state.keep_changed(other_changes);
        let mut next = value;
        let used_space = keys.as_ref().is_some_and(|keys| matches!(keys.command, Some(Command::Space)));
        let hit = Flags { id: &id, list: &list, width, was, off: r.read_only }.show(ui, &mut next, state, keys);
        if let Some(open) = hit.fold {
            if open {
                self.st.open_flags.insert(r.field.name.clone());
            } else {
                self.st.open_flags.remove(&r.field.name);
            }
        }
        if self.form && self.st.cursor.field(r.address) && (hit.take_keys || used_space) {
            self.st.cursor.by_keys = true;
            self.st.cursor.edit_by_keys();
        }
        if next != value {
            self.write_flags(r, bytes, next);
        }
    }

    fn write_flags(&mut self, r: &Row, bytes: u8, value: u64) {
        let bytes = value.to_le_bytes()[..usize::from(bytes)].to_vec();
        // Escape puts a change made with the keys back.
        self.st.cursor.step(self.doc, self.tag, r.address, &bytes);
        self.actions.push(super::write_action(self.tag, r.address, bytes, &r.field.name));
        self.actions.push(Action::Tag(TagAction::Seal));
    }

    /// The row menu's commands for the whole word.
    pub(super) fn flags_menu(&mut self, r: &Row, bytes: u8) {
        let Some(b) = self.doc.read(self.tag, r.address, u32::from(bytes)) else {
            return;
        };
        let value = row::le(&b);
        for (id, words, does, icon, on) in [
            ("flags-on", "Turn all on", "Ticks every bit in the field", Icon::Done, true),
            ("flags-off", "Turn all off", "Clears every bit in the field", Icon::Close, false),
        ] {
            let next = all_flags(bytes, on);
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
    fn bulk_commands_cover_the_whole_stored_word() {
        assert_eq!(all_flags(1, true), 0xff);
        assert_eq!(all_flags(2, true), 0xffff);
        assert_eq!(all_flags(4, true), 0xffff_ffff);
        assert_eq!(all_flags(4, false), 0);
    }

    fn registry() -> &'static Registry {
        static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        REGISTRY.get_or_init(|| {
            let schema =
                tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n")
                    .unwrap();
            let mut defs = tags::defs::Defs::default();
            defs.parse_into(
                "flags",
                "\
group weap 0x10
  0x0 f32 speed
  0x4 flags32 flags bits=loud|quiet|a|b|c|d|e|f|g|h|i|j|k|l|allow_vehicle_communication_animations|heavy_recoil|light_recoil
  0x8 pad 0x8
",
            )
            .unwrap();
            Registry::build(&schema, &defs)
        })
    }

    /// One press on a switch's row flips it as one undo step. The bits
    /// with no name stay behind their line until it is pressed; bit 17 is
    /// on in the fixture and has no name.
    #[test]
    fn a_press_flips_one_switch_and_the_unnamed_ones_stay_folded() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([900.0, 900.0], 1.0) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-flags-grid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(&dir, tag_tests::map(), registry());
        let mut st = PanelState::default();
        let tag = tag_tests::weap_id();
        let addr = tag_tests::WEAP + 4;
        let draw = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, id| {
            let mut actions = Vec::new();
            h.draw(|ui| {
                ui.window("Flags test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([800.0, 900.0], Condition::Always)
                    .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_NAV_INPUTS)
                    .build(|| tag_panel(ui, &app.tags, id, None, st, &mut actions));
            })
            .unwrap();
            for action in actions {
                app.dispatch(action);
            }
        };
        let click = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, label: &str| {
            let pos = h.scene.find(label).expect(label).1;
            for down in [false, true, false, false] {
                h.mouse(pos, down);
                draw(h, app, st, tag);
            }
        };
        for _ in 0..3 {
            draw(&mut h, &mut app, &mut st, tag);
        }
        let read = |app: &crate::App| row::le(&app.tags.read(tag, addr, 4).unwrap());
        let id = |bit: u32| format!("###flags-{addr:x}-{bit}");
        assert_eq!(read(&app), 0x20001);
        let loud = h.scene.find(&id(0)).unwrap().0;
        let quiet = h.scene.find(&id(1)).unwrap().0;
        assert_eq!(loud[1], quiet[1], "the first two flags share a line");
        assert!(loud[2] <= quiet[0], "the two click targets do not overlap");
        assert!(h.scene.find(&format!("Bit 17{}", id(17))).is_err(), "folded");
        click(&mut h, &mut app, &mut st, &format!("Quiet{}", id(1)));
        assert_eq!(read(&app), 0x20003);
        app.dispatch(Action::Undo);
        assert_eq!(read(&app), 0x20001);
        click(&mut h, &mut app, &mut st, &format!("###flags-{addr:x}-fold"));
        let full = row::words("allow_vehicle_communication_animations");
        assert!(h.scene.find(&format!("{full}{}", id(14))).is_ok(), "expansion restores the definition name");
        click(&mut h, &mut app, &mut st, &format!("Bit 17{}", id(17)));
        assert_eq!(read(&app), 1);

        // Leaving the tag discards its temporary view but keeps its fold.
        let other = map::TagId(tag.0 ^ 1);
        draw(&mut h, &mut app, &mut st, other);
        draw(&mut h, &mut app, &mut st, tag);
        assert!(h.scene.find(&format!("Show fewer###flags-{addr:x}-fold")).is_ok());
        assert!(h.scene.find(&format!("Bit 17{}", id(17))).is_ok());

        // A page search knows about names even when the flag is off.
        let schema = super::super::find::Schema::of(&app.tags, tag, &[]);
        let hits = schema.find("Recoil Heavy", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(schema.fields[hits[0].at].name, "flags");
        st.settings.search = "Recoil Heavy".into();
        let focus = crate::app::tag_api::field_focus(&app.tags, tag, "flags").unwrap();
        st.focus_field(tag, focus);
        draw(&mut h, &mut app, &mut st, tag);
        assert!(h.scene.find(&id(15)).is_ok());
        assert!(h.scene.find(&id(16)).is_err());
        assert!(h.scene.find(&id(0)).is_err());
        assert!(h.scene.find(&id(17)).is_err());

        // Return flips the selected field's one match and keeps the search.
        let press = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, key| {
            h.hold(key, true);
            draw(h, app, st, tag);
            h.hold(key, false);
            draw(h, app, st, tag);
        };
        press(&mut h, &mut app, &mut st, Key::Enter);
        assert_eq!(read(&app), 1 | (1 << 15));
        press(&mut h, &mut app, &mut st, Key::Escape);
        assert!(h.scene.find(&id(16)).is_ok(), "Escape clears the words");
        press(&mut h, &mut app, &mut st, Key::Escape);
        assert!(h.scene.find(&format!("Show all 17###flags-{addr:x}-fold")).is_ok());
        assert!(h.scene.find(&id(15)).is_ok(), "the changed flag stays");
        assert!(h.scene.find(&id(16)).is_err(), "an untouched flag folds away");

        // Walk the compact view to the fold without touching a hidden bit.
        // Eight flags at this width take four lines.
        for _ in 0..4 {
            press(&mut h, &mut app, &mut st, Key::DownArrow);
        }
        press(&mut h, &mut app, &mut st, Key::Space);
        assert_eq!(read(&app), 1 | (1 << 15));
        assert!(h.scene.find(&id(16)).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
