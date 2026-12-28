//! The poses to put him in: the ones that were kept, and the first frame of
//! every clip he has. A press puts him in it, as one step of Undo.

use std::rc::Rc;

use dear_imgui_rs::{Key, ListClipper, StyleVar, Ui};

use super::super::model::parts::tools;
use crate::app::anim::player::Entry;
use crate::app::pose_ask::Ask;
use crate::app::{App, frame};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{bar, feedback};
use crate::ui::pose::short_name;
use crate::ui::shell::Cx;

const KEEP_W: f32 = 64.0;

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// The heading of the kept ones, or of the clips.
    Yours,
    Game,
    Kept(usize),
    Clip(usize),
}

/// A pose that was kept: its name and what is said of it.
struct Kept {
    name: String,
    does: String,
    bones: String,
}

#[derive(Default)]
pub(super) struct Poses {
    typed: String,
    /// The groups that are folded: yours, the game's.
    folded: [bool; 2],
    /// The kept one last pressed.
    on: Option<String>,
    /// The clip he last stood as.
    stood: Option<String>,
    /// The name being typed, and whether its field has the keys yet.
    naming: Option<(String, bool)>,
}

fn fits(name: &str, typed: &str) -> bool {
    let name = name.to_lowercase();
    typed.split_whitespace().all(|w| name.contains(&w.to_lowercase()))
}

/// The list, for what is typed and what is folded: a group that has
/// nothing in it is left out, and none is folded while something is typed.
fn lines(kept: &[Kept], clips: &[Entry], typed: &str, folded: [bool; 2]) -> Vec<Line> {
    let mut out = Vec::new();
    let searching = !typed.trim().is_empty();
    let mut group = |head: Line, folded: bool, mut rows: Vec<Line>| {
        if !rows.is_empty() {
            out.push(head);
            if searching || !folded {
                out.append(&mut rows);
            }
        }
    };
    group(Line::Yours, folded[0], (0..kept.len()).filter(|n| fits(&kept[*n].name, typed)).map(Line::Kept).collect());
    group(Line::Game, folded[1], (0..clips.len()).filter(|n| fits(&clips[*n].name, typed)).map(Line::Clip).collect());
    out
}

/// `combat:rifle:idle` as `combat, rifle, idle`.
fn spoken(clip: &str) -> String {
    clip.replace(':', ", ")
}

fn say(app: &mut App, done: Result<String, String>) {
    app.pose.said = Some(done);
}

impl Poses {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let top = ui.cursor_screen_pos();
        if std::mem::take(&mut cx.app.pose.save_asked) {
            self.naming = Some((String::new(), false));
        }
        let (kept, why) = match cx.app.pose_presets() {
            Ok(all) => {
                let kept = |p: &crate::app::pose::Preset| Kept {
                    name: p.name.clone(),
                    does: format!("Made with {}. A press puts him in it", short_name(&p.from)),
                    bones: frame::plural(p.nodes.len(), "bone", "bones"),
                };
                (all.iter().map(kept).collect::<Vec<_>>(), None)
            }
            Err(why) => (Vec::new(), Some(why)),
        };
        if self.on.as_ref().is_some_and(|on| kept.iter().all(|k| k.name != *on)) {
            self.on = None;
        }
        self.tools(cx);
        if self.naming.is_some() {
            self.name(cx);
        }
        search(ui, "poses-find", Tip::new("Search the poses", "Shows only the poses and clips with these words"), "Search poses", &mut self.typed, room[0]);
        let clips = cx.app.pose_clips();
        let none = Rc::default();
        let entries: &[Entry] = clips.as_ref().unwrap_or(&none);
        let lines = lines(&kept, entries, &self.typed, self.folded);
        let h = (room[1] - (ui.cursor_screen_pos()[1] - top[1])).max(size::ROW);
        scroll(ui, "##rig-poses", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if let Some(why) = why {
                Row::new("poses-unread", "Yours could not be read").icon(Icon::Warning).note(&why).list().show(ui);
            }
            if let Err(why) = &clips {
                Row::new("poses-clips-unread", "His clips could not be read").icon(Icon::Warning).note(why).list().show(ui);
            }
            for i in ListClipper::new(lines.len()).items_height(size::ROW).begin(ui).iter() {
                match lines[i] {
                    Line::Yours => self.group(ui, 0, "Yours", kept.len()),
                    Line::Game => self.group(ui, 1, "From the game", entries.len()),
                    Line::Kept(n) => self.kept(cx, &kept[n]),
                    Line::Clip(n) => self.clip(cx, &entries[n]),
                }
            }
            if lines.is_empty() {
                let (words, hint) = if self.typed.trim().is_empty() { ("No poses yet", "Add keeps the one he is in") } else { ("Nothing by that name", "Search for part of its name") };
                feedback::empty(ui, "rig-poses-none", Icon::Players, words, hint, None, [room[0], 5.0 * size::ROW]);
            }
        });
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        tools(ui, || {
            if Tool::new("poses-add", Icon::Add, "Add", "Keeps the pose he is in, under a name").key(Bound::Own("Cmd+S")).show(ui) {
                self.naming = Some((String::new(), false));
            }
            bar::next(ui);
            let none = self.on.is_none().then_some("Pick one of yours first");
            if Tool::new("poses-duplicate", Icon::Duplicate, "Duplicate", "A copy of the pose picked, under a name of its own").off(none).show(ui)
                && let Some(on) = self.on.clone()
            {
                let done = cx.app.pose_preset_copy(&on);
                if let Ok(to) = &done {
                    self.on = Some(to.clone());
                }
                say(cx.app, done.map(|to| format!("{to} is a copy of {on}")));
            }
            bar::next(ui);
            if Tool::new("poses-delete", Icon::Delete, "Delete", "Takes the pose picked out of your list. He stays as he is").off(none).show(ui)
                && let Some(on) = self.on.take()
            {
                let done = cx.app.pose_preset_delete(&on);
                say(cx.app, done.map(|()| format!("{on} is gone from your poses")));
            }
        });
    }

    /// The name of the pose to keep, over the list until it is given.
    fn name(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((name, has_keys)) = &mut self.naming else { return };
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON * 0.5]);
        if !std::mem::replace(has_keys, true) {
            ui.set_keyboard_focus_here();
        }
        let w = (cx.room[0] - KEEP_W - 3.0 * space::icon()).max(size::row());
        let (press, entered) = bar::action_group_spaced(ui, space::icon(), |row| {
            row.item(w, |ui| {
                TextField::new("poses-name", Tip::new("Name", "What the pose is called in your list. The same name again replaces it"), "Name the pose", w).show(ui, name);
            });
            let none = name.trim().is_empty().then_some("Type a name first");
            let press = row.show(Button::new("poses-keep", "Keep", "Puts the pose he is in into your list").width(KEEP_W).beside_field().off(none));
            let entered = cx.focused && none.is_none() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
            (press, entered)
        });
        if press || entered {
            let done = cx.app.pose_preset_save(name).map(|p| (p.name.clone(), p.nodes.len()));
            if let Ok((name, _)) = &done {
                self.on = Some(name.clone());
                self.naming = None;
            }
            say(cx.app, done.map(|(name, n)| format!("Kept {name}: {}", frame::plural(n, "bone", "bones"))));
        } else if cx.focused && ui.is_key_pressed(Key::Escape) {
            self.naming = None;
        }
        end_at(ui, [x, y + size::FIELD + space::ICON]);
    }

    fn group(&mut self, ui: &Ui, n: usize, words: &str, count: usize) {
        let open = !self.typed.trim().is_empty() || !self.folded[n];
        let icon = if open { Icon::FolderOpen } else { Icon::Folder };
        let hit = Row::new(&format!("poses-group-{n}"), words).icon(icon).note(&count.to_string()).tree(0, Some(open)).does("Folds and opens the group").show(ui);
        if hit.clicked || hit.fold.is_some() {
            self.folded[n] = !self.folded[n];
        }
    }

    fn kept(&mut self, cx: &mut Cx<'_, '_>, k: &Kept) {
        let on = self.on.as_ref() == Some(&k.name);
        let hit = Row::new(&format!("pose-{}", k.name), &k.name).icon(Icon::Players).note(&k.bones).tree(1, None).selected(on, cx.focused).does(&k.does).show(cx.ui);
        if !hit.clicked {
            return;
        }
        (self.on, self.stood) = (Some(k.name.clone()), None);
        let done = cx.app.pose_preset_apply(&k.name).map(|(_, missing)| match missing.len() {
            0 => format!("He is in {}", k.name),
            n => format!("He is in {}. {} of it he does not have", k.name, frame::plural(n, "bone", "bones")),
        });
        say(cx.app, done);
    }

    fn clip(&mut self, cx: &mut Cx<'_, '_>, e: &Entry) {
        let on = self.stood.as_ref() == Some(&e.name);
        let words = spoken(&e.name);
        let does = format!("How the clip of {} starts. A press puts him in it", frame::plural(e.frames, "frame", "frames"));
        let hit = Row::new(&format!("pose-clip-{}", e.name), &words).icon(Icon::Clip).note("frame 0").tree(1, None).selected(on, cx.focused).does(&does).show(cx.ui);
        if !hit.clicked {
            return;
        }
        (self.on, self.stood) = (None, Some(e.name.clone()));
        cx.app.pose_ask(Ask::Stand(e.name.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(name: &str) -> Kept {
        Kept { name: name.to_owned(), does: String::new(), bones: String::new() }
    }

    #[test]
    fn a_group_with_nothing_in_it_is_left_out() {
        let mine = [kept("standing guard"), kept("thumbs up")];
        assert_eq!(lines(&mine, &[], "", [false; 2]), [Line::Yours, Line::Kept(0), Line::Kept(1)]);
        assert_eq!(lines(&mine, &[], "", [true, false]), [Line::Yours]);
        assert_eq!(lines(&mine, &[], "UP thumbs", [true; 2]), [Line::Yours, Line::Kept(1)], "nothing found is folded away");
        assert!(lines(&mine, &[], "sitting", [false; 2]).is_empty());
    }

    #[test]
    fn a_clip_is_named_in_words() {
        assert_eq!(spoken("combat:rifle:idle"), "combat, rifle, idle");
    }
}
