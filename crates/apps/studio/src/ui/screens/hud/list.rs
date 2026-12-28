//! The pieces of a package's HUD as a list, as a block of a tag is one: in
//! the order they are drawn, each with its tools, its menu and its keys. A
//! new piece is one of a few kinds, or like a picture of the game's.

use dear_imgui_rs::Key;

use super::{Desk, Facts, package};
use crate::app::Action;
use crate::app::interact::{ClipAction, PasteTo, Source};
use crate::ui::interact;
use crate::app::hud_kit::{PLAIN, Template, templates};
use crate::app::package_hud::{NewPiece, PackageHudAction};
use crate::app::pieces::{Front, Piece};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::list::{BlockList, Entry, ListHit, Picked};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

const ADD: &str = "##hud-add";

/// What each of [`PLAIN`] is for, in its order.
const PLAIN_DOES: [&str; PLAIN.len()] = [
    "Words at a place of their own",
    "Words where the game writes what was picked up",
    "Words where the game says which button to press",
    "Words in the middle, for a moment",
    "Words in the box the game's training uses",
    "A mark over a place in the level",
    "A bar that fills, as the battery's does",
];

pub(super) struct List {
    picked: Picked,
    open: bool,
    /// Where Shift and an arrow pick from.
    from: usize,
    /// Where the next piece goes, once its kind is chosen.
    at: usize,
    asked: bool,
    templates: Option<Vec<Template>>,
}

impl Default for List {
    fn default() -> Self {
        Self { picked: Picked::default(), open: true, from: 0, at: 0, asked: false, templates: None }
    }
}

/// What tells a piece from the others: its kind, and how it stands.
fn facts(p: &Piece, waits: bool) -> String {
    let kind = p.sort.words().0;
    match (waits, p.changed, p.drawn) {
        (true, ..) => format!("{kind}, waits for its code"),
        (_, true, _) => format!("{kind}, changed"),
        (_, _, false) => format!("{kind}, not drawn"),
        _ => kind.to_owned(),
    }
}

/// Every entry from `from` to `to`.
fn between(from: usize, to: usize) -> Vec<usize> {
    (from.min(to)..=from.max(to)).collect()
}

impl List {
    fn send(cx: &mut Cx<'_, '_>, f: &Facts, action: PackageHudAction) {
        if let Front::Package(name) = &f.front {
            cx.actions.push(Action::PackageHud(name.clone(), action));
        }
    }

    fn ids(f: &Facts, all: impl IntoIterator<Item = usize>) -> Vec<String> {
        all.into_iter().filter_map(|n| f.pieces.get(n)).map(|p| p.id.clone()).collect()
    }

    /// Ask what the piece before number `at` is to be.
    fn ask(&mut self, cx: &mut Cx<'_, '_>, at: usize) {
        (self.at, self.asked) = (at, true);
        cx.show_pane("pieces");
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let Front::Package(name) = &f.front else { return };
        let ui = cx.ui;
        let huds = &cx.app.package_huds;
        let all = huds.all();
        let on = f.picked.unwrap_or(0);
        self.picked.follow(on, (0..f.pieces.len()).filter(|n| all.contains(&f.pieces[*n].id)));
        let read = huds.read(name);
        let entries: Vec<Entry> = f.pieces.iter().map(|p| Entry { name: p.name.clone(), facts: facts(p, read.is_some_and(|r| r.waits(&p.id))) }).collect();
        let rev = huds.drawn(false).and_then(Result::ok).map_or(0, |d| d.rev);
        let to = PasteTo::PackageHud { name: name.clone(), at: None };
        let system = interact::system_text(ui);
        let paste_off = cx.app.editor_paste_refusal(&to, system.as_deref());
        let mut hit = None;
        scroll(ui, "##hud-pieces", cx.room, || {
            let entry = |n: usize| entries[n].clone();
            let cell = std::cell::RefCell::new(&mut *cx);
            let more = |n: usize, _: usize| {
                let Some(p) = f.pieces.get(n) else { return };
                let mut cx = cell.borrow_mut();
                package::holds(&mut cx, name, p, f.off());
                package::back(&mut cx, name, p, f.off());
            };
            let list = BlockList { rev, paste_off: paste_off.as_deref(), off: f.off(), keyed: true, menu: Some(&more), ..BlockList::new("hud-list", "Pieces", entries.len(), &entry) };
            hit = list.show_rows(ui, &mut self.picked, &mut self.open, || ());
        });
        if let Some(hit) = hit {
            self.answer(cx, f, hit);
        }
        if std::mem::take(&mut self.asked) {
            menu::open_here(ui, ADD);
        }
        self.adds(cx, f);
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, hit: ListHit) {
        let Front::Package(name) = &f.front else { return };
        let all = Self::ids(f, self.picked.all.iter().copied());
        let action = match hit {
            ListHit::Picked => {
                if self.picked.all.len() == 1 {
                    self.from = self.picked.on;
                }
                // The one just taken out of the picked shows no values.
                let shown = self.picked.all.get(&self.picked.on).or(self.picked.all.last());
                let Some(on) = shown.and_then(|n| f.pieces.get(*n)) else { return };
                PackageHudAction::PickAll { on: on.id.clone(), all }
            }
            ListHit::Add => return self.ask(cx, f.pieces.len()),
            ListHit::Insert(at) => return self.ask(cx, at),
            ListHit::Copy => return cx.actions.push(Action::Clipboard(ClipAction::Copy(Source::PackageHud { name: name.clone(), pieces: all }))),
            ListHit::Paste(at) => return cx.actions.push(Action::Clipboard(ClipAction::Paste {
                to: PasteTo::PackageHud { name: name.clone(), at: Some(at) },
                system: interact::system_text(cx.ui),
            })),
            ListHit::Duplicate => PackageHudAction::Duplicate(all),
            ListHit::Delete => PackageHudAction::Delete(all),
            ListHit::Move(at, copies) => PackageHudAction::Move { pieces: all, at, copies },
        };
        Self::send(cx, f, action);
    }

    /// The kinds a new piece can be.
    fn adds(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let Some(_menu) = menu::here(ui, ADD) else { return };
        let mut what = None;
        menu::group(ui, "Of its own");
        for ((kind, words), does) in PLAIN.iter().zip(PLAIN_DOES) {
            if MenuRow::new(&format!("hud-add-{kind}"), words).does(does).show(ui) {
                what = Some(NewPiece::Plain(*kind));
            }
        }
        let mut of = None;
        for t in self.templates.get_or_insert_with(templates).iter() {
            if of != Some(&t.hud) {
                of = Some(&t.hud);
                menu::rule(ui);
                menu::group(ui, &if t.hud.is_empty() { "Like the player's HUD has".to_owned() } else { format!("Like {} has", t.hud) });
            }
            let does = "Starts with its picture, and at its place";
            if MenuRow::new(&format!("hud-add-{}", t.widget), &t.widget).does(does).icon(Icon::Picture).show(ui) {
                what = Some(NewPiece::Like { hud: t.hud.clone(), widget: t.widget.clone(), meter: t.meter });
            }
        }
        if let Some(what) = what {
            Self::send(cx, f, PackageHudAction::Add(self.at, what));
        }
    }

    /// The keys that work on the pieces picked, wherever the keyboard is on
    /// the screen, and with `here` those that go through the list.
    pub(super) fn keys(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, here: bool) {
        let ui = cx.ui;
        let io = ui.io();
        let once = |key: Key| ui.is_key_pressed_with_repeat(key, false);
        let command = io.key_ctrl() || io.key_super();
        let (count, on) = (f.pieces.len(), f.picked);
        let after = on.map_or(0, |n| n + 1);
        let all = || cx.app.package_huds.all();
        let can = f.off().is_none();
        let some = can && on.is_some();
        let mut act = None;
        if command {
            if once(Key::D) && some {
                act = Some(PackageHudAction::Duplicate(all()));
            } else if once(Key::A)
                && let Some(p) = f.piece()
            {
                act = Some(PackageHudAction::PickAll { on: p.id.clone(), all: Self::ids(f, 0..count) });
            }
        } else if some && !io.key_alt() && (once(Key::Delete) || once(Key::Backspace)) {
            act = Some(PackageHudAction::Delete(all()));
        }
        if act.is_none() && !command && !io.key_alt() && can && once(Key::Insert) {
            return self.ask(cx, if io.key_shift() { on.unwrap_or(0) } else { after });
        }
        let step = i32::from(ui.is_key_pressed(Key::DownArrow)) - i32::from(ui.is_key_pressed(Key::UpArrow));
        if act.is_none()
            && here
            && !command
            && let Some(on) = on
        {
            if once(Key::Enter) {
                desk.type_it = true;
                return cx.show_pane("properties");
            }
            if step != 0 && io.key_alt() {
                let picked: Vec<usize> = (0..count).filter(|n| all().contains(&f.pieces[*n].id)).collect();
                let (first, last) = (picked.first().copied().unwrap_or(on), picked.last().copied().unwrap_or(on));
                let at = if step > 0 { (last + 1 < count).then_some(last + 2) } else { first.checked_sub(1) };
                act = at.filter(|_| can).map(|at| PackageHudAction::Move { pieces: all(), at, copies: false });
            } else if step != 0 {
                let to = on.saturating_add_signed(step as isize).min(count - 1);
                if !io.key_shift() {
                    self.from = to;
                }
                act = Some(PackageHudAction::PickAll { on: f.pieces[to].id.clone(), all: Self::ids(f, between(self.from.min(count - 1), to)) });
            }
        }
        if let Some(act) = act {
            Self::send(cx, f, act);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::pieces::Sort;

    #[test]
    fn a_row_says_what_a_piece_is_and_how_it_stands() {
        let p = Piece {
            id: "a".into(),
            name: "a".into(),
            sort: Sort::Text,
            at: [0.0; 4],
            drawn: false,
            changed: true,
            stays: None,
            keeps: None,
            held: None,
            anchor: hud_edit::shapes::Anchor::Centre,
            text: None,
            notes: Vec::new(),
            part: None,
        };
        let kind = Sort::Text.words().0;
        assert_eq!(facts(&p, true), format!("{kind}, waits for its code"));
        assert_eq!(facts(&p, false), format!("{kind}, changed"));
        assert_eq!(facts(&Piece { changed: false, ..p.clone() }, false), format!("{kind}, not drawn"));
        assert_eq!(facts(&Piece { changed: false, drawn: true, ..p }, false), kind);
    }

    #[test]
    fn shift_and_an_arrow_pick_a_run_either_way() {
        assert_eq!(between(1, 3), [1, 2, 3]);
        assert_eq!(between(3, 1), [1, 2, 3]);
        assert_eq!(between(2, 2), [2]);
    }
}
