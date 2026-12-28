//! The script's check report. Options shows the host and map requirements.
//! Check shows the cost of a tick and how a variant starts.

use dear_imgui_rs::Ui;

use super::super::parts::{opens, words_in};
use crate::app::rules_edit::{Analysis, script_section};
use crate::ui::interact;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;
use ::rules::workbench::{CapLine, CheckReport, LabelLine};

/// Which bands are folded: they are all open to start with.
#[derive(Default)]
pub(super) struct Side {
    shut: [bool; 3],
}

#[derive(Default)]
pub(super) struct Requirements {
    map_shut: bool,
    host_shut: bool,
}

/// A thing the script needs, whether it is given, and what that means.
struct Need<'a> {
    icon: Icon,
    words: &'a str,
    note: &'a str,
    does: &'static str,
}

fn need(c: &CapLine) -> Need<'_> {
    match (c.known, c.grantable) {
        (false, _) => Need { icon: Icon::Error, words: &c.name, note: "not in this API", does: "No host has it: the name is spelt wrong or is of another version" },
        (true, false) => Need { icon: Icon::Warning, words: c.words, note: &c.name, does: "The script may ask for it, and a host does not grant it" },
        (true, true) => Need { icon: Icon::Done, words: c.words, note: &c.name, does: "A host grants it to a script that asks" },
    }
}

/// How many a map must have of a label.
fn how_many(l: &LabelLine) -> String {
    let count = match (l.min, l.max) {
        (0, None) => "any number".to_owned(),
        (min, None) => format!("at least {min}"),
        (min, Some(max)) if min == max => format!("{min}"),
        (0, Some(max)) => format!("up to {max}"),
        (min, Some(max)) => format!("{min} to {max}"),
    };
    let each = if l.per_team { ", for each team" } else { "" };
    format!("{count}, {}{each}", l.kind)
}

/// A bar of `used` out of `limit`, with its words over it.
fn meter(ui: &Ui, words: &str, used: u64, limit: u64, unit: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let part = if limit == 0 { 0.0 } else { used as f32 / limit as f32 };
    let level = if used > limit {
        Level::Error
    } else if part > 0.8 {
        Level::Warning
    } else {
        Level::Done
    };
    ui.set_cursor_screen_pos([x + space::EDGE, y]);
    feedback::message(ui, level, &format!("{words}: {used} of {limit} {unit}"), w);
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::ROW]);
    feedback::progress(ui, w, Some(part.clamp(0.0, 1.0)));
    let foot = ui.item_rect_max()[1];
    end_at(ui, [x, foot + space::WORD]);
}

fn head(ui: &Ui, analysis: &Analysis) {
    let Some(check) = &analysis.check else { return };
    let name = check.name.as_deref().unwrap_or("Untitled game type");
    let version = check.version.map(|v| format!("version {v}")).unwrap_or_default();
    let (icon, says) = if check.ok { (Icon::Done, "It builds, verifies and fits the budget") } else { (Icon::Error, "It does not ship") };
    Row::new("rules-check-name", name).list().icon(icon).note(&version).does(says).show(ui);
    words_in(ui, says);
    for e in check.errors.iter().filter(|e| e.line == 0) {
        words_in(ui, &e.message);
    }
}

/// Count only markers which have a known representation in the scenario.
fn count_flags(session: &scenario_edit::Session, label: &str) -> Option<usize> {
    use scenario_edit::{BlockKind, geometry::Gameplay, marker_view::{flag_kind, game_markers::Kind}};
    let scenario = session.scenario()?;
    let wanted = Kind::of_label(label)?;
    let mut count = 0;
    for marker in session.markers().iter().filter(|m| m.block == BlockKind::NetgameFlags) {
        if let Some(custom) = scenario.flag_label(marker.index) {
            count += usize::from(custom.kind.text() == label);
        } else if let Some(kind) = Gameplay::of(Some(scenario), marker).flag_type.and_then(flag_kind) {
            count += usize::from(kind == wanted);
        }
    }
    Some(count)
}

pub(super) fn requirements(cx: &mut Cx<'_, '_>, side: &mut Requirements) {
    let ui = cx.ui;
    let Some(rep) = cx.app.rules.analysis.check.as_ref().and_then(|c| c.report.as_ref()) else { return };
    let session = &cx.app.session;
    let map = session.map_name();
    let name = map.map(|m| cx.app.name_of_map(m)).unwrap_or_default();
    let mut open = !side.map_shut;
    if !rep.labels.is_empty() && opens(ui, "rules-check-map", "Map labels", &name, &mut open) {
        if let Some(pic) = map.and_then(|m| cx.app.test_level_picture(m))
            && let Some(tex) = cx.studio.map_list.picture(cx.gpu, &format!("script-level:{name}"), &pic)
        {
            let width = ui.content_region_avail()[0];
            crate::ui::kit::card::picture::in_well(ui, width * 0.5, [pic.width as f32, pic.height as f32], tex);
        }
        for (n, l) in rep.labels.iter().enumerate() {
            let need = how_many(l);
            let name = scenario_edit::marker_view::game_markers::Kind::of_label(&l.text)
                .map_or_else(|| crate::fields::row::words(&l.text), |kind| crate::fields::row::words(kind.name()));
            let note = count_flags(session, &l.text).map_or_else(|| need.clone(), |count| format!("{count} found · {need}"));
            let help = format!("{} · {}", l.text, l.needs);
            Row::new(&format!("rules-label-{n}"), &name).list().icon(Icon::Flag).note(&note).does(&help).show(ui);
        }
    }
    side.map_shut = !open;
    let mut open = !side.host_shut;
    if !rep.capabilities.is_empty() && opens(ui, "rules-check-needs", "Host requirements", "", &mut open) {
        for (n, c) in rep.capabilities.iter().enumerate() {
            let need = need(c);
            Row::new(&format!("rules-need-{n}"), need.words).list().icon(need.icon).note(need.note).does(need.does).show(ui);
        }
        if !rep.unhostable.is_empty() {
            words_in(ui, &format!("No host runs these yet: {}", rep.unhostable.join(", ")));
        }
    }
    side.host_shut = !open;
}

fn report(ui: &Ui, side: &mut Side, rep: &CheckReport, starts: &[String], quick: &[String], go: &mut Option<String>) {
    let mut band = |n: usize, id: &str, words: &str, note: usize| {
        let mut open = !side.shut[n];
        let shows = opens(ui, id, words, &if note == 0 { String::new() } else { note.to_string() }, &mut open);
        side.shut[n] = !open;
        shows
    };
    if band(0, "rules-check-cost", "What a tick costs", 0) {
        meter(ui, "The worst tick", rep.worst_tick_ops, rep.budget, "ops");
        for (n, h) in rep.handlers.iter().enumerate() {
            let most = rep.costliest.as_deref() == Some(h.event.as_str());
            let note = format!("{} ops{}", h.worst_ops, if most { ", the most" } else { "" });
            let id = format!("rules-handler-{n}");
            let row = Row::new(&id, &h.event).list().icon(Icon::Event).note(&note);
            if row.does("Press to go to it").show(ui).clicked {
                *go = Some(h.event.clone());
            }
        }
    }
    if band(1, "rules-check-size", "What it holds", 0) {
        meter(ui, "Its size", rep.ir_bytes as u64, rep.ir_limit as u64, "bytes");
        for s in &rep.slots {
            let note = format!("{} of {}", s.used, s.limit);
            Row::new(&format!("rules-slots-{}", s.scope), s.scope).list().icon(Icon::Label).of("variables").note(&note).show(ui);
        }
    }
    if !(starts.is_empty() && quick.is_empty()) && band(2, "rules-check-variant", "What a variant starts with", starts.len()) {
        for (n, line) in starts.iter().enumerate() {
            let (name, value) = line.split_once(": ").unwrap_or((line, ""));
            Row::new(&format!("rules-start-{n}"), name).list().note(value).show(ui);
        }
        if !quick.is_empty() {
            words_in(ui, "Quick Options in the lobby, in order");
        }
        for (n, line) in quick.iter().enumerate() {
            let (name, value) = line.split_once(": ").unwrap_or((line, ""));
            Row::new(&format!("rules-quick-{n}"), name).list().note(value).show(ui);
        }
    }
}

/// Whether the outline's `on timer`, with its own words beside it, is the
/// handler a cost names `timer(next)`.
fn is_handler(name: &str, detail: &str, event: &str) -> bool {
    let (kind, of) = event.split_once('(').unwrap_or((event, ""));
    name.strip_prefix("on ") == Some(kind) && detail.contains(of.trim_end_matches(')'))
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, side: &mut Side) {
    let ui = cx.ui;
    let r = &mut cx.app.rules;
    let mut go = None;
    scroll(ui, "##rules-check", cx.room, || {
        head(ui, &r.analysis);
        let Some(check) = &r.analysis.check else { return };
        let Some(rep) = &check.report else {
            return words_in(ui, "What it needs and costs is worked out once it compiles.");
        };
        let section = script_section(check).unwrap_or_default();
        report(ui, side, rep, &section.settings, &section.quick, &mut go);
        if let Some(hash) = &check.hash {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::WORD]);
            if Button::new("rules-copy-hash", "Copy its SHA-256", "Copies the name a host knows this build of the script by").icon(Icon::Copy).show(ui) {
                interact::set_system_text(ui, hash);
            }
            end_at(ui, [x, y + 2.0 * space::WORD + size::BUTTON]);
        }
    });
    let Some(event) = go else { return };
    if let Some(at) = r.analysis.outline.iter().find(|s| is_handler(&s.name, &s.detail, &event)).map(|s| s.at) {
        r.jump(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_need_says_whether_a_host_grants_it() {
        let cap = |known, grantable| CapLine { name: "x.y".into(), words: "Does a thing", grantable, known };
        assert!(need(&cap(true, true)).icon == Icon::Done && need(&cap(true, false)).icon == Icon::Warning);
        assert_eq!((need(&cap(false, false)).words, need(&cap(false, false)).note), ("x.y", "not in this API"));
    }

    #[test]
    fn a_handlers_cost_leads_to_it_in_the_outline() {
        use crate::app::rules_edit::outline;
        use ::rules::builtin;
        for script in builtin::ALL {
            let report = ::rules::workbench::check(script.source).report.expect("it builds");
            let items = outline::items(script.source);
            for h in &report.handlers {
                assert!(items.iter().any(|s| is_handler(&s.name, &s.detail, &h.event)), "{}: {}", script.name, h.event);
            }
        }
        assert!(!is_handler("on tick", "", "kill"));
    }
}
