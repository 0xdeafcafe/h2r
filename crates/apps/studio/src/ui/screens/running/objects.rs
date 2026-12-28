//! The objects alive in the game: a page of its own table, sorted here, and
//! what is done with the one that is picked.

use std::cmp::Ordering;
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton};

use super::{Does, GO, TAG, lacks, over, old};
use crate::app::App;
use crate::app::profiler::Jump;
use crate::play::engine::live::{Live, ObjectRow, PAGE, Table, Which};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::screens::changes::parts::{Ring, Sight, beside};
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

/// The object name has what the details leave.
const COLUMNS: [Column<'static>; 5] = [
    Column { title: "Object", width: 0.0, right: false },
    Column { title: "Kind", width: size::RUNNING_OBJECT_COLUMNS[0], right: false },
    Column { title: "ID", width: size::LIST_SIDE_MIN, right: false },
    Column { title: "Position", width: size::RUNNING_OBJECT_COLUMNS[1], right: true },
    Column { title: "Team", width: size::DIALOG_MIN_BUTTON, right: true },
];

pub(super) fn icon(kind: &str) -> Icon {
    match kind {
        "vehicle" => Icon::Vehicle,
        "weapon" | "equipment" => Icon::Weapon,
        "scenery" => Icon::Scenery,
        "player" | "body" => Icon::Players,
        "actor" => Icon::Bot,
        "creature" => Icon::Creature,
        _ => Icon::Crate,
    }
}

/// Whether there are objects before the ones shown, and after them.
pub(super) fn ends(live: &Live) -> (bool, bool) {
    let after = live.objects.table.as_ref().is_some_and(|t| t.value.more || t.value.total > live.query.offset + PAGE);
    (live.query.offset > 0, after)
}

/// Which objects are shown, of how many.
pub(super) fn shown(live: &Live) -> Option<String> {
    let t = &live.objects.table.as_ref()?.value;
    let last = t.offset + t.rows.len() as u64;
    Some(if t.truncated() || t.offset > 0 {
        format!("{} to {last} of {}", (t.offset + 1).min(last), t.total)
    } else if let [kind] = t.query.kinds.as_slice() {
        let many = if kind == "body" { "bodies".to_owned() } else { format!("{kind}s") };
        crate::app::frame::plural(t.rows.len(), kind, &many)
    } else {
        crate::app::frame::plural(t.rows.len(), "object", "objects")
    })
}

/// Whether the table answers what is asked for now.
fn current(live: &Live, t: &Table) -> bool {
    (&t.query.kinds, &t.query.tag, t.query.offset) == (&live.query.kinds, &live.query.tag, live.query.offset)
}

pub(super) fn turn(app: &mut App, back: bool) {
    let live = &mut app.pairing.engine_live;
    let (before, after) = ends(live);
    let at = live.query.offset;
    match back {
        true if before => live.set_offset(at.saturating_sub(PAGE)),
        false if after => live.set_offset(at + PAGE),
        _ => {}
    }
}

/// To the picked object in the World, or to the tag it was made from.
pub(super) fn go(app: &mut App, tag: bool) {
    if app.pairing.engine_live.objects.selected.as_ref().is_some_and(|p| {
        matches!(p.value, crate::play::engine::live::Selected::Gone)
    }) {
        return app.info("This object has left the level");
    }
    match app.pairing.engine_live.query.selected.clone() {
        Some(object) => app.profiler.jump = Some(Jump { object, tag }),
        None => app.info("Pick an object first"),
    }
}

pub(super) fn copy(cx: &mut Cx<'_, '_>) {
    if let Some(id) = &cx.app.pairing.engine_live.query.selected {
        crate::ui::console::copy_text(cx.ui, id);
        crate::ui::toast::push("Copied");
    }
}

fn team(r: &ObjectRow) -> String {
    r.team.map_or_else(String::new, |t| t.to_string())
}

pub(super) fn position(at: Option<[f64; 3]>) -> String {
    at.map_or_else(|| "-".to_owned(), |[x, y, z]| format!("{x:.1}, {y:.1}, {z:.1}"))
}

/// The rows by column `by` of [`COLUMNS`], from the top `down` or from the
/// foot; those the game says nothing of are last in both.
fn order(rows: &mut [ObjectRow], by: Option<(usize, bool)>) {
    let Some((by, down)) = by else { return };
    let turned = |o: Ordering| if down { o } else { o.reverse() };
    let known = |a: bool, b: bool| b.cmp(&a);
    rows.sort_by(|a, b| match by {
        0 => turned(leaf(&a.definition).cmp(leaf(&b.definition))),
        1 => turned(a.kind.cmp(&b.kind)),
        2 => turned(a.id.cmp(&b.id)),
        3 => known(a.position.is_some(), b.position.is_some())
            .then_with(|| turned(a.position.partial_cmp(&b.position).unwrap_or(Ordering::Equal))),
        _ => known(a.team.is_some(), b.team.is_some()).then_with(|| turned(a.team.cmp(&b.team))),
    });
}

#[derive(Default)]
pub(super) struct Objects {
    ring: Ring,
    sorted: Option<(usize, bool)>,
    /// The ids listed, in their order, for the arrow keys.
    listed: Vec<String>,
    /// The picked one is to be brought in sight.
    bring: bool,
}

impl Objects {
    pub(super) fn step(&mut self, app: &mut App, by: isize) {
        let live = &mut app.pairing.engine_live;
        if let Some(to) = beside(&self.listed, live.query.selected.as_ref(), by).cloned() {
            live.select(Some(to));
            self.bring = true;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area) -> Option<Does> {
        let ui = cx.ui;
        let now = Instant::now();
        let mut said = lacks(cx.app, Which::Objects, now);
        let live = &cx.app.pairing.engine_live;
        let table = live.objects.table.as_ref();
        let loading = live.gate(Which::Objects).loading;
        if let Some(words) = table.filter(|_| !live.hold && !loading).and_then(|t| old(t.at, now)) {
            said.push((Level::Warning, format!("{words}: the list is as it was then")));
        }
        let mut rows = table.map(|t| t.value.rows.clone()).unwrap_or_default();
        let (body, mut asked) = over(cx.app, Which::Objects, ui, &said, area);
        if rows.is_empty() {
            self.listed.clear();
            let filtered = live.query.filtered();
            let (words, hint, act) = match table.map(|t| current(live, &t.value)) {
                None if loading => ("The game is loading", "Its objects are listed once the level is in", None),
                None => ("The game did not list its objects", "It is asked again every second", None),
                Some(false) => ("Looking", "The game is asked for them", None),
                Some(true) if filtered => (
                    "No object by that name",
                    "Words are looked for in kinds and in the names of tags",
                    Some(("Show them all", "Empties the search")),
                ),
                Some(true) => ("The game's world is empty", "A level that has not loaded holds nothing", None),
            };
            if body.draw(ui, |body| feedback::empty(ui, "running-empty", Icon::Crate, words, hint, act, body.size())).unwrap_or(false) {
                cx.app.pairing.engine_live.set_filter("");
            }
            return asked;
        }
        order(&mut rows, self.sorted);
        self.listed = rows.iter().map(|r| r.id.clone()).collect();
        let mut dock = Dock::new(ui, body);
        if let Some(by) = dock.top(size::BAND, |_| row::table_head(ui, "running-objects", &COLUMNS, self.sorted)).flatten() {
            row::sort_by(&mut self.sorted, by);
        }
        dock.rest().scroll(ui, "##running-objects", |column| column.put(|_| {
            let sight = Sight::of(ui);
            for r in &rows {
                let on = cx.app.pairing.engine_live.query.selected.as_deref() == Some(r.id.as_str());
                if on && std::mem::take(&mut self.bring) {
                    sight.bring(ui, size::ROW);
                }
                if sight.has(ui, size::ROW) {
                    asked = self.object(cx, r, on).or(asked.take());
                }
            }
        }));
        asked
    }

    fn object(&mut self, cx: &mut Cx<'_, '_>, r: &ObjectRow, picked: bool) -> Option<Does> {
        let ui = cx.ui;
        let (at, team) = (position(r.position), team(r));
        let cells = [leaf(&r.definition), &r.kind, &r.id, &at, &team];
        let id = format!("running-object-{}", r.id);
        let on = row::TableRow::Dense.show_with(ui, &id, Some(icon(&r.kind)), &COLUMNS, &cells, picked, cx.focused, None);
        if self.ring.came(&on, &id) || (on.asks_menu(ui) && !picked) {
            cx.app.pairing.engine_live.select(Some(r.id.clone()));
        }
        let mut asked = None;
        if let Some(_menu) = menu::context(ui, &id, &on) {
            let rows = [
                ("Go to it", GO, Icon::Target, "J", Does::Go { tag: false }),
                ("Open its tag", TAG, Icon::Crate, "T", Does::Go { tag: true }),
                ("Copy its id", "Copies the name the agent API knows it by", Icon::Copy, "C", Does::Copy),
            ];
            for (words, does, icon, key, what) in rows {
                if MenuRow::new(words, words).does(does).icon(icon).key(Bound::Own(key)).show(ui) {
                    asked = Some(what);
                }
            }
        }
        let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if twice || on.key(ui, Key::Enter) {
            asked = Some(Does::Go { tag: false });
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_sorts_both_ways_and_keeps_what_is_not_known_last() {
        let row = |id: &str, team| ObjectRow {
            id: id.into(),
            kind: "biped".into(),
            definition: format!("objects\\{id}"),
            position: None,
            team,
        };
        let mut rows = vec![row("b", Some(1)), row("c", None), row("a", Some(0))];
        let ids = |rows: &[ObjectRow]| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        order(&mut rows, None);
        assert_eq!(ids(&rows), ["b", "c", "a"], "the game's own order");
        order(&mut rows, Some((4, true)));
        assert_eq!(ids(&rows), ["a", "b", "c"]);
        order(&mut rows, Some((4, false)));
        assert_eq!(ids(&rows), ["b", "a", "c"]);
        order(&mut rows, Some((0, false)));
        assert_eq!(ids(&rows), ["c", "b", "a"]);
        assert_eq!((position(None), position(Some([1.0, -2.5, 3.0]))), ("-".to_owned(), "1.0, -2.5, 3.0".to_owned()));
    }
}
