//! The Changes view: what the package shown holds, tag by tag, a row for
//! each field that is set with the game's value beside the package's.

use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::command::{Ask, DRAG_TIP, carry_rows};
use super::parts::{NONE, Pack, act, counted};
use super::table::{Group, Line, Look, Sort, Table, fits, turned};
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::{Held, Saved};
use crate::app::pending_edits::PendingEdit;
use crate::ui::kit::feedback;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{Column, Row, RowHit};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::screens::package::kinds;
use crate::ui::shell::Cx;
use crate::ui::tags::class;

const COLUMNS: [Column<'static>; 5] = [
    Column { title: "Change", width: 0.0, right: false },
    Column { title: "Game", width: size::DIALOG_LABEL, right: false },
    Column { title: "Package", width: size::DIALOG_LABEL, right: false },
    Column { title: "Levels", width: size::SCREEN_THUMB[1], right: false },
    Column { title: "State", width: size::FORM_INLINE_MIN, right: false },
];
/// The columns there is room for, the widest set first.
const FITS: [(f32, &[usize]); 3] = [(size::DIALOG_WIDE, &[0, 1, 2, 3, 4]), (size::DIALOG_REPORT, &[0, 1, 2, 4]), (0.0, &[0, 2, 4])];

pub(super) const OFF: &str = "Off";
pub(super) const ON: &str = "On";
const WAITS: &str = "Waits for a reload";

/// What the table is made from.
type Of = (Arc<Held>, String, Sort, usize, Option<crate::app::past::Kind>, u64);

#[derive(Default)]
pub(super) struct Rows {
    table: Table,
    groups: Vec<Group<RowKey>>,
    of: Option<Of>,
    sort: Sort,
    unsaved_shut: bool,
}

/// How the change stands, in a word or two.
pub(super) fn state(s: &Saved, waits: bool) -> String {
    if !s.row.on {
        OFF.into()
    } else if s.beaten() {
        "Overridden".into()
    } else if waits {
        WAITS.into()
    } else if !s.skipped.is_empty() {
        format!("{} it", if s.skipped.len() == 1 { "1 level skips".into() } else { format!("{} levels skip", s.skipped.len()) })
    } else {
        ON.into()
    }
}

/// The rows of `held`. `sort` puts them all in one list, each with its tag.
fn groups(held: &Held, sort: Sort, waits: impl Fn(&RowKey) -> bool) -> Vec<Group<RowKey>> {
    let mut out: Vec<Group<RowKey>> = Vec::new();
    for part in &held.parts {
        let mut lines = Vec::new();
        for s in &part.saved {
            let (key, state) = (s.key(), state(s, waits(&s.key())));
            for (n, l) in s.lines.iter().enumerate() {
                let words = if sort.is_some() { format!("{} \u{203a} {}", part.name, l.words) } else { l.words.clone() };
                let of = |v: &Option<String>| v.clone().unwrap_or_else(|| NONE.into());
                let icon = if s.beaten() && s.row.on { Icon::Warning } else { part.group.map_or(Icon::Label, class::icon) };
                let cells = vec![words, of(&l.game), of(&l.package), s.levels.clone(), state.clone()];
                lines.push(Line { id: format!("changes-row-{}-{n}", key.word()), key: key.clone(), icon, cells });
            }
        }
        out.push(Group {
            key: part.tag.clone(),
            words: part.name.clone(),
            note: counted(part.saved.len(), "change"),
            shut: false,
            switch: Some((part.on(), part.keys())),
            lines,
        });
    }
    let items: Vec<Line<RowKey>> = held
        .items
        .iter()
        .map(|i| {
            let (kind, icon) = kinds::words_of(&i.kind);
            let cells = vec![i.name.clone(), NONE.into(), kind.into(), i.maps.clone(), ON.into()];
            Line { key: i.key.clone(), id: format!("changes-row-{}", i.key.word()), icon, cells }
        })
        .collect();
    if !items.is_empty() {
        let note = items.len().to_string();
        out.push(Group { key: "files".into(), words: "Files and other items".into(), note, shut: false, switch: None, lines: items });
    }
    let Some((by, down)) = sort else { return out };
    let mut all: Vec<Line<RowKey>> = out.into_iter().flat_map(|g| g.lines).collect();
    all.sort_by(|a, b| {
        let of = |l: &Line<RowKey>| l.cells.get(by).map(|c| c.to_lowercase()).unwrap_or_default();
        let order = of(a).cmp(&of(b));
        if down { order } else { order.reverse() }
    });
    vec![Group::plain(all)]
}

impl Rows {
    /// Make the rows again when the package, the search or the order did.
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>, cards: &super::cards::Cards) {
        let held = cx.app.changes_held();
        let find = &cx.app.changes_page.find;
        let waiting = cx.app.patch_state.waiting.len();
        let kind = cards.kind();
        let rev = cx.app.past.holds.rev();
        let same = |of: &Of| Arc::ptr_eq(&of.0, &held) && of.1 == *find && of.2 == self.sort && of.3 == waiting && of.4 == kind && of.5 == rev;
        if self.of.as_ref().is_some_and(same) {
            return;
        }
        let pkg = cx.app.changes_package();
        let mut shown = held.found(find);
        if kind.is_some() {
            let keys: std::collections::BTreeSet<_> = cards.keys(cx.app).into_iter().collect();
            for part in &mut shown.parts {
                part.saved.retain(|s| keys.contains(&s.key()));
            }
            shown.parts.retain(|p| !p.saved.is_empty());
            shown.items.retain(|i| keys.contains(&i.key));
        }
        self.groups = groups(&shown, self.sort, |key| cx.app.changes_waits(&pkg, key));
        self.of = Some((held, find.clone(), self.sort, waiting, kind, rev));
    }

    /// The changes that show, in their order.
    pub(super) fn keys(&self) -> Vec<RowKey> {
        self.table.keys(&self.groups)
    }

    /// Bring the change picked last in sight.
    pub(super) fn go(&mut self) {
        self.table.go = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
        let unsaved = if pack.working { cx.app.unsaved_rows() } else { Vec::new() };
        if self.groups.is_empty() && unsaved.is_empty() {
            return nothing(cx, pack, room);
        }
        let cells = fits(&FITS, room[0]);
        let columns: Vec<Column<'_>> = cells.iter().map(|c| COLUMNS[*c]).collect();
        let sorted = self.sort.and_then(|(by, down)| cells.iter().position(|c| *c == by).map(|n| (n, down)));
        let look = Look { actions: true, id: "changes-table", size: room, columns: &columns, cells, sorted };
        let all = self.keys();
        let lead = cx.app.changes_page.reached().cloned();
        let shut = &mut self.unsaved_shut;
        let hit = self.table.draw(
            cx,
            &look,
            &self.groups,
            lead.as_ref(),
            |cx| unsaved_band(cx.ui, &unsaved, shut),
            |app, key| app.changes_page.is_picked(key),
            |cx, on, line, ring| {
                let name = &line.cells[0];
                if on.hovered {
                    tips::last(cx.ui, &Tip::new(name, DRAG_TIP).note(&line.cells[1..].join(" · ")));
                }
                if carry_rows(cx, on, std::slice::from_ref(&line.key), name, line.icon, None) {
                    return None;
                }
                act(cx, on, &line.id, &line.key, &all, ring)
            },
        );
        if let Some(n) = hit.sort {
            self.sort = turned(self.sort, cells[n]);
            self.go();
        }
        hit.ask
    }
}

/// An edit that is not saved: what it is, and a button to save it.
pub(in crate::ui) fn unsaved_row(ui: &Ui, id: &str, words: &str, edit: &PendingEdit, does: &str) -> RowHit {
    let row = Row::new(id, words).icon(Icon::Save).changed(true).does(does);
    row.trail_on_hover(Icon::SaveAll, "Save it", edit.saves()).show(ui)
}

/// What is edited and not saved, over what is.
pub(super) fn unsaved_band(ui: &Ui, unsaved: &[(PendingEdit, String)], shut: &mut bool) -> Option<Ask> {
    if unsaved.is_empty() {
        return None;
    }
    let mut open = !*shut;
    if form::band(ui, "changes-unsaved", "Not saved yet", &unsaved.len().to_string(), &mut open) {
        *shut = !open;
    }
    let mut ask = None;
    for (n, (edit, words)) in unsaved.iter().enumerate().filter(|_| open) {
        let id = format!("changes-unsaved-{n}");
        let hit = unsaved_row(ui, &id, words, edit, "Goes to it");
        if hit.trail {
            ask = Some(Ask::Save(edit.clone()));
        } else if hit.clicked || hit.opened {
            ask = Some(Ask::Unsaved(edit.clone()));
        }
    }
    ask
}

/// Said where a package is being read for the first time.
pub(super) const READING: &str = "Reading what it changes\u{2026}";

/// Why the list is empty, and what would put something in it.
pub(super) fn nothing(cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
    if cx.app.changes_reading() {
        feedback::quiet(cx.ui, READING, room);
        return None;
    }
    if !cx.app.changes_page.find.trim().is_empty() {
        let act = Some(("Show everything", "Empties the search"));
        if feedback::empty(cx.ui, "changes-everything", Icon::Search, "Nothing here fits", "Try a tag, a field, a value or a level", act, room) {
            cx.app.changes_page.find.clear();
        }
        return None;
    }
    let act = (!pack.working).then_some(("Save here", "What you save from here on goes in this package"));
    let hint = if pack.working { "Change a tag, a sound or a level and save it: it is listed here" } else { "Saves go to another package" };
    feedback::empty(cx.ui, "changes-save-here", Icon::Package, "Nothing is saved in it yet", hint, act, room).then(|| Ask::SaveHere(pack.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::changes_view::{Line as Sets, Over, Part};
    use crate::app::graph::tests::Temp;
    use crate::app::patch_store::{PatchRow, SCRATCH};
    use crate::app::{Action, App};
    use crate::headless::package_shots::changes_app;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    fn drag(h: &mut Headless, app: &mut App, from: &str, to: &str) {
        h.step(app, &Step::Move(from.into())).unwrap();
        h.step(app, &Step::Down).unwrap();
        h.step(app, &Step::Move(to.into())).unwrap();
        h.step(app, &Step::Up).unwrap();
        h.frame(app, 1.0 / 60.0).unwrap();
    }

    fn saved(id: &str, on: bool, lines: &[(&str, &str)]) -> Saved {
        let row = PatchRow {
            id: id.into(),
            label: None,
            tag: "sky:a".into(),
            group: None,
            name: "a".into(),
            what: String::new(),
            reach: String::new(),
            op: "set",
            maps: String::new(),
            on,
            effect: "live",
            summary: String::new(),
            level_only: false,
        };
        let line = |(words, value): &(&str, &str)| Sets { words: (*words).into(), path: None, game: None, package: Some((*value).into()) };
        Saved { row, levels: "every level".into(), lines: lines.iter().map(line).collect(), over: Vec::new(), skipped: Vec::new() }
    }

    #[test]
    fn a_change_says_what_became_of_it() {
        let mut s = saved("p-0001", true, &[("Fog", "1")]);
        assert_eq!(state(&s, false), ON);
        s.skipped = vec![("a".into(), "why".into())];
        assert_eq!(state(&s, false), "1 level skips it");
        s.skipped.push(("b".into(), "why".into()));
        assert_eq!(state(&s, false), "2 levels skip it");
        assert_eq!(state(&s, true), WAITS);
        s.over = vec![Over { field: "Fog".into(), package: "Night".into(), wins: true }];
        assert_eq!(state(&s, true), WAITS, "one that wins is not said");
        s.over[0].wins = false;
        assert_eq!(state(&s, true), "Overridden");
        s.row.on = false;
        assert_eq!(state(&s, true), OFF);
    }

    #[test]
    fn sorted_the_rows_are_one_list_and_say_their_tag() {
        let part = |name: &str, saved: Vec<Saved>| Part { tag: format!("sky:{name}"), group: None, name: name.into(), saved };
        let held = Held { parts: vec![part("b", vec![saved("p-2", true, &[("Fog", "2"), ("Haze", "9")])]), part("a", vec![saved("p-1", true, &[("Fog", "5")])])], ..Held::default() };
        let as_it_is = groups(&held, None, |_| false);
        assert_eq!(as_it_is.iter().map(|g| (g.words.as_str(), g.lines.len())).collect::<Vec<_>>(), [("b", 2), ("a", 1)]);
        assert_eq!(as_it_is[0].lines[1].cells[0], "Haze");
        let by = |sort| groups(&held, Some(sort), |_| false)[0].lines.iter().map(|l| l.cells[0].clone()).collect::<Vec<_>>();
        assert_eq!(by((0, true)), ["a \u{203a} Fog", "b \u{203a} Fog", "b \u{203a} Haze"]);
        assert_eq!(by((2, false)), ["b \u{203a} Haze", "a \u{203a} Fog", "b \u{203a} Fog"]);
    }

    #[test]
    fn a_narrow_page_keeps_the_change_its_value_and_its_state() {
        assert_eq!(fits(&FITS, 900.0).len(), 5);
        assert_eq!(fits(&FITS, 600.0), [0, 1, 2, 4]);
        assert_eq!(fits(&FITS, 300.0), [0, 2, 4]);
    }

    #[test]
    fn dropping_picked_rows_preselects_the_package_and_keeps_partial_failures() {
        const PATCH: &str = "changes-table>##changes-row-p-0002-0";
        const DESTINATION: &str = "lockout-night";
        const MOVE: &str = "###changes-drop-confirm";
        const FILE: &str = "rules/slayer_pro.rules";
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let temp = Temp::new("package-drop-to-move");
        let mut app = changes_app(&temp);
        let conflict = app.data_root().join("packages").join(DESTINATION).join(FILE);
        std::fs::create_dir_all(conflict.parent().unwrap()).unwrap();
        std::fs::write(&conflict, "rules another {}\n").unwrap();
        app.dispatch(Action::OpenAsset { asset: format!("package:{SCRATCH}"), map: None });
        for _ in 0..4 {
            h.frame(&mut app, 1.0 / 60.0).unwrap();
        }
        app.changes_page.list = true;
        app.changes_page.pick_set(&[RowKey::Patch("p-0002".into()), RowKey::Item(FILE.into())]);
        h.frame(&mut app, 1.0 / 60.0).unwrap();

        drag(&mut h, &mut app, PATCH, &format!("changes-packs>##changes-pack-{SCRATCH}"));
        assert!(h.scene.find(MOVE).is_err(), "the source does not take its own changes");
        drag(&mut h, &mut app, PATCH, &format!("changes-packs>##changes-pack-{DESTINATION}"));
        assert!(h.scene.find(MOVE).is_ok(), "dropping opens the Move to confirmation");
        assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 2);
        assert!(app.patches_read(DESTINATION).unwrap().is_empty(), "dropping writes nothing");

        h.step(&mut app, &Step::Click(MOVE.into(), Button::Left)).unwrap();
        assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 1);
        assert_eq!(app.patches_read(DESTINATION).unwrap().len(), 1, "Move uses the dropped-on package");
        assert!(app.change_list(DESTINATION).unwrap().iter().any(|change| change.moved_from.as_deref() == Some(SCRATCH)));
        assert!(h.scene.find("changes-table>##changes-row-item:rules/slayer_pro.rules").is_ok(), "the failed row stays in the source");
        assert!(app.unseen_error().is_some_and(|why| why.contains("the other package has another rules/slayer_pro.rules")));
        assert_eq!(std::fs::read_to_string(conflict).unwrap(), "rules another {}\n");
    }
}
