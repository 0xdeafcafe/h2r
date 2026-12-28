//! The script's text (docs/apps/studio/design/game-types.md, "The script"):
//! the widget and what is drawn under it, the list at its caret, its hover
//! and its keys, over `ui::kit::code`. The World's Events pane shows the
//! same text ([`text_alone`]).

use super::outline::{Outline, Projection};
use dear_imgui_rs::{Key, MouseButton, Ui};

use crate::app::rules_edit::{self, LensAction, MenuKind, RulesEditor};
use crate::app::rules_edit::cases::ScoreFix;
use crate::app::{Action, App, Doc};
use crate::theme::{self, Fonts};
use crate::ui::interact;
use crate::ui::kit::code::{
    Caret, SCRIPT_GUTTER, byte_under, caret_menu, caret_point, code_width, current_line, doc_blocks, draw_notes, follow_caret, frame,
    highlight, line_numbers, lit_line, note_width, paint, popup_width, underline,
};

/// The script's text alone, `height` tall, for the World's Events pane: the
/// same text, cursor and undo as this screen's.
pub(in crate::ui) fn text_alone(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32) {
    if text(ui, app, fonts, height, &mut Outline::default(), None) == Some(LensAction::Check) {
        app.rules.ask_pane = Some("check");
        app.dispatch(Action::FocusDoc(Doc::Rules));
    }
}

/// The text, `height` tall. **Run in game** on the header reloads it; the
/// check asked for there is the caller's to show.
pub(super) fn text(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32, outline: &mut Outline, score: Option<&ScoreFix>) -> Option<LensAction> {
    sync_tags(app);
    let mut said = (Vec::new(), None);
    crate::ui::kit::pane::window::code(ui, "##rules-body", height, || {
        if let Some(view) = outline.project(&app.rules) {
            folded(ui, &mut app.rules, fonts, view, std::mem::take(&mut outline.changed), score);
        } else {
            said = editor(ui, &mut app.rules, fonts, score);
        }
    });
    for note in said.0 {
        app.info(note);
    }
    if said.1 == Some(LensAction::Run) {
        super::game::reload(app);
    }
    said.1
}

/// The folded view is a source navigator. Never hand a shortened buffer
/// to the text widget: doing so would make undo and a selection crossing
/// a fold operate on different bytes. Enter or a press resumes the one
/// editor at the original position.
fn folded(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, view: Projection, changed: bool, score: Option<&ScoreFix>) {
    use crate::ui::kit::{code::numbered, tips::Tip, touch::touch};

    r.typing = false;
    r.menu = None;
    r.refresh();
    interact::document_text(false);
    let code = ui.push_font(fonts.editor_code);
    let lh = ui.text_line_height();
    let pad = ui.clone_style().frame_padding();
    let gutter = SCRIPT_GUTTER;
    let captions: Vec<_> = view.hidden.iter().map(|&(row, count)| rules_edit::LineNote {
        line: row,
        text: if count == 1 { "… 1 line".into() } else { format!("… {count} lines") },
        links: Vec::new(),
    }).collect();
    let widths: Vec<_> = view.text.split('\n').map(|s| ui.calc_text_size(s)[0]).collect();
    let widest = captions.iter().map(|n| widths[n.line] + note_width(ui, n)).fold(widths.iter().copied().fold(0.0, f32::max), f32::max);
    let width = gutter + code_width(ui, gutter, widest, pad[0]);
    let height = ((view.original.len() + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);
    let tip = Tip::new("Folded source", "Click to edit at that line or press Return to resume at the caret. The outline arrows open individual bodies");
    let hit = touch(ui, "##rules-folded", [width, height], &tip);
    let left = [hit.min[0], hit.min[1] + pad[1]];
    let origin = [left[0] + gutter + pad[0], left[1]];
    r.drawn = Some([origin[0] - pad[0], hit.min[1], width - gutter, height]);
    let cursor = view.shown_byte(&r.text, r.cursor);
    let mut marked: Vec<_> = r.analysis.diagnostics.iter().map(|d| {
        (view.row(d.range.start.line as usize), rules_edit::severity_name(d.severity))
    }).collect();
    let spans: Vec<_> = rules_edit::spans(&r.text, &r.analysis.tokens).into_iter().filter_map(|mut s| {
        s.line = view.visible(s.line)?;
        Some(s)
    }).collect();
    let mut problems: Vec<_> = r.analysis.diagnostics.iter().filter_map(|d| {
        view.visible(d.range.start.line as usize)?;
        let from = view.shown_byte(&r.text, rules_edit::byte_at(&r.text, d.range.start));
        let to = view.shown_byte(&r.text, rules_edit::byte_at(&r.text, d.range.end));
        Some((from, to, rules_edit::severity_name(d.severity)))
    }).collect();
    if let Some((line, from, to)) = score_award(r, score) {
        marked.push((view.row(line), "error"));
        if view.visible(line).is_some() {
            problems.push((view.shown_byte(&r.text, from), view.shown_byte(&r.text, to), "error"));
        }
    }
    frame(ui, hit.min, hit.max);
    current_line(ui, &view.text, cursor, left, hit.max[0], lh);
    numbered(ui, &view.text, cursor, &marked, left, gutter, pad[0], lh, &view.original);
    paint(ui, &view.text, &spans, origin, lh);
    underline(ui, &view.text, &problems, origin, lh);
    let _ = draw_notes(ui, &view.text, &captions, origin, lh, false);
    hit.ring(ui, &theme::paint(), false);
    if changed { follow_caret(ui, &view.text, cursor, origin, lh, true); }
    let byte = hit.hovered.then(|| view.source_byte(byte_under(ui, &view.text, origin, lh, ui.io().mouse_pos())));
    drop(code);
    if hit.clicked && let Some(at) = byte {
        if !(ui.io().key_ctrl() || ui.io().key_super()) || r.go_to_definition(at).is_err() {
            r.jump(at);
        }
    } else if hit.key(ui, Key::Enter) {
        r.jump(r.cursor);
    } else if let Some(at) = byte {
        hover(ui, r, fonts, at);
    }
}

/// The tag paths a string completes with: the open map's weapons, objects,
/// sounds and music with the stock list, else the stock list alone. Rebuilt when
/// the map's tag list changes.
fn sync_tags(app: &mut App) {
    let entries = if app.session.is_open() { app.tags.tags() } else { &[] };
    let key = entries.len() as u64 ^ entries.first().map_or(0, |e| e.name.len() as u64) << 32;
    if app.rules.tags.as_ref().is_some_and(|(k, _)| *k == key) {
        return;
    }
    let mut catalog = ::rules::ide::TagCatalog::stock();
    for e in entries {
        let group = tags::defs::fourcc_text(e.group);
        let path = e.name.replace('\\', "/");
        match group.as_str() {
            "weap" => catalog.weapons.push(path.clone()),
            "snd!" => {
                catalog.sounds.push(path);
                continue;
            }
            "lsnd" => {
                catalog.music.push(path);
                continue;
            }
            _ => {}
        }
        if OBJECT_GROUPS.contains(&group.as_str()) {
            catalog.objects.push((path, group));
        }
    }
    catalog.weapons.sort();
    catalog.weapons.dedup();
    catalog.objects.sort();
    catalog.objects.dedup_by(|a, b| a.0 == b.0);
    catalog.sounds.sort();
    catalog.sounds.dedup();
    catalog.music.sort();
    catalog.music.dedup();
    app.rules.tags = Some((key, std::sync::Arc::new(catalog)));
}

/// The tag groups of object definitions a `tag` place takes.
const OBJECT_GROUPS: &[&str] = &["weap", "vehi", "eqip", "scen", "bloc", "mach", "ctrl", "bipd", "crea", "proj", "ssce", "garb"];

/// The text widget, what is drawn under it, its shortcuts, its hover and
/// the list at the caret. Returns notes for the status line (no quick
/// fix here, no declaration found) and the lens link clicked.
fn editor(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, score: Option<&ScoreFix>) -> (Vec<String>, Option<rules_edit::LensAction>) {
    let mut notes = Vec::new();
    // The text, its measures and the hit tests are in the code font; the
    // popups (the list, the hover) are drawn after it is popped.
    let code_font = ui.push_font(fonts.editor_code);
    let lh = ui.text_line_height();
    let pad = ui.clone_style().frame_padding();
    let lines = r.text.split('\n').count().max(1);
    // The widest line, with its note after it (last frame's analysis: the
    // width is wanted before the text is read again).
    let widest = {
        let rows: Vec<&str> = r.text.split('\n').collect();
        let noted = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses)
            .iter()
            .filter_map(|n| Some(ui.calc_text_size(rows.get(n.line)?)[0] + note_width(ui, n)))
            .fold(0.0f32, f32::max);
        rows.iter().map(|l| ui.calc_text_size(l)[0]).fold(noted, f32::max)
    };
    let gutter = SCRIPT_GUTTER;
    let width = code_width(ui, gutter, widest, pad[0]);
    // At least the panel's height, and one line more than the text, so the
    // widget never scrolls itself: the panel scrolls, and the colouring
    // stays where the glyphs are.
    let height = ((lines + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);

    // Shortcuts that act before the widget sees the keys.
    let io = ui.io();
    let cmd = io.key_ctrl() || io.key_super();
    let mut swallow = None;
    let mut hold = None;
    let escape = r.typing && ui.is_key_pressed(Key::Escape);
    let keep = escape.then(|| r.text.clone());
    let menu_was_open = r.menu.is_some();
    if r.typing {
        if io.key_ctrl() && ui.is_key_pressed(Key::Space) {
            swallow = Some(' ');
            if r.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Completions) {
                r.menu = None;
            } else {
                r.open_completions(true);
                if r.menu.is_none() {
                    notes.push("Nothing to complete here.".to_string());
                }
            }
        }
        if cmd && ui.is_key_pressed(Key::Period) {
            swallow = Some('.');
            if let Err(why) = r.open_fixes() {
                notes.push(why);
            }
        }
        if r.menu.is_some() {
            if ui.is_key_pressed(Key::UpArrow) {
                r.menu_move(-1);
                hold = Some(r.cursor);
            }
            if ui.is_key_pressed(Key::DownArrow) {
                r.menu_move(1);
                hold = Some(r.cursor);
            }
        }
        if crate::ui::kit::rename::pressed(ui)
            && let Err(why) = r.start_rename()
        {
            notes.push(why);
        }
        if ui.is_key_pressed(Key::F12)
            && let Err(why) = r.go_to_definition(r.cursor)
        {
            notes.push(why);
        }
        if io.key_shift()
            && io.key_alt()
            && ui.is_key_pressed(Key::F)
            && let Err(why) = r.format()
        {
            notes.push(why);
        }
    }

    // A cursor put somewhere from outside the text (a problem, a symbol, a
    // definition) is brought into view.
    let reveal = std::mem::take(&mut r.reveal) || r.want_cursor.is_some();
    let pending = r.want_cursor.is_some() || r.edit.is_some();
    if pending && !r.typing && r.renaming.is_none() {
        ui.set_keyboard_focus_here();
    }
    let before_text = r.text.clone();
    let before_cursor = r.cursor;
    let accept = if r.typing { r.menu_edit() } else { None };
    let mut accepted = false;
    let mut typed = None;
    {
        let caret = Caret {
            want: &mut r.want_cursor,
            edit: &mut r.edit,
            cursor: &mut r.cursor,
            accept,
            accepted: &mut accepted,
            hold,
            swallow,
            typed: &mut typed,
        };
        crate::ui::kit::code::editor(ui, "##rules-text", &mut r.text, [width, height], caret);
    }
    r.typing = ui.is_item_active();
    interact::document_text(r.typing);
    let hovered = ui.is_item_hovered();
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    r.drawn = Some([min[0], min[1], max[0] - min[0], max[1] - min[1]]);
    let origin = [min[0] + pad[0], min[1] + pad[1]];
    r.cursor = r.cursor.min(r.text.len());

    // Escape closes the list, or leaves the text; it never throws the
    // typing away (Dear ImGui's Escape reverts a text widget).
    if let Some(kept) = keep {
        if r.text != kept {
            r.text = kept;
        }
        r.cursor = r.cursor.min(r.text.len());
        if menu_was_open {
            r.menu = None;
            r.want_cursor = Some(r.cursor);
        }
    } else if accepted {
        r.menu = None;
    } else if r.text != before_text || r.cursor != before_cursor || typed.is_some() {
        r.after_typing(typed);
    }

    r.refresh();
    frame(ui, [min[0] - gutter, min[1]], max);
    current_line(ui, &r.text, r.cursor, [min[0] - gutter, origin[1]], max[0], lh);
    let mut marked: Vec<(usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| (d.range.start.line as usize, rules_edit::severity_name(d.severity)))
        .collect();
    let award = score_award(r, score);
    if let Some((line, _, _)) = award {
        marked.push((line, "error"));
    }
    line_numbers(ui, &r.text, r.cursor, &marked, [min[0] - gutter, origin[1]], gutter, pad[0], lh);
    let marks = if r.typing { r.marks().to_vec() } else { Vec::new() };
    highlight(ui, &r.text, &marks, origin, lh);
    let spans = rules_edit::spans(&r.text, &r.analysis.tokens);
    paint(ui, &r.text, &spans, origin, lh);
    let mut under_lines: Vec<(usize, usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| {
            let at = rules_edit::byte_at(&r.text, d.range.start);
            let end = rules_edit::byte_at(&r.text, d.range.end);
            (at, end, rules_edit::severity_name(d.severity))
        })
        .collect();
    if let Some((_, from, to)) = award {
        under_lines.push((from, to, "error"));
    }
    underline(ui, &r.text, &under_lines, origin, lh);
    let mut notes_now = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses);
    if r.live.runs() {
        r.said.want();
        for lit in r.lit() {
            lit_line(ui, lit.line, [min[0] - gutter, origin[1]], max[0], lh);
            match notes_now.iter_mut().find(|n| n.line == lit.line) {
                Some(n) if n.text.is_empty() => n.text = lit.words(),
                Some(n) => n.text = format!("{}  \u{b7}  {}", n.text, lit.words()),
                None => notes_now.push(rules_edit::LineNote { line: lit.line, text: lit.words(), links: Vec::new() }),
            }
        }
        notes_now.sort_by_key(|n| n.line);
    }
    let lens = draw_notes(ui, &r.text, &notes_now, origin, lh, hovered);

    // Keep the cursor in view when it moves (the panel scrolls, not the
    // widget).
    if reveal || (r.typing && r.cursor != before_cursor) {
        follow_caret(ui, &r.text, r.cursor, origin, lh, reveal);
    }

    // Cmd+click goes to the declaration.
    if hovered && cmd && ui.is_mouse_clicked(MouseButton::Left) {
        let byte = byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos());
        if let Err(why) = r.go_to_definition(byte) {
            notes.push(why);
        }
    }

    let caret = caret_point(ui, &r.text, r.cursor, origin, lh);
    let under = (hovered && !ui.is_mouse_down(MouseButton::Left))
        .then(|| byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos()));
    drop(code_font);
    if r.menu.is_some() {
        // The list scrolls to its selection when it opens or the selection
        // moves; the wheel scrolls it otherwise.
        let follow = hold.is_some() || !menu_was_open;
        menu(ui, r, fonts, caret, follow);
    } else if let Some(byte) = under {
        hover(ui, r, fonts, byte);
    }
    (notes, lens)
}

fn score_award(r: &RulesEditor, score: Option<&ScoreFix>) -> Option<(usize, usize, usize)> {
    let score = score?;
    let (from, to) = score.award_in(&r.text)?;
    Some((score.line.saturating_sub(1) as usize, from, to))
}

/// The rules editor's list: Up and Down move it, Enter or Tab takes the
/// row (`Caret`), a click takes one, Escape closes it.
fn menu(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, at: [f32; 2], follow: bool) {
    let Some(m) = &r.menu else {
        return;
    };
    let rows: Vec<(&str, &str)> = m.choices.iter().map(|c| (c.label.as_str(), c.detail.as_str())).collect();
    let title = match m.kind {
        MenuKind::Completions => None,
        MenuKind::Fixes => Some("Quick fixes"),
    };
    let doc = m.choices.get(m.selected).map_or("", |c| c.doc.as_str());
    if let Some(i) = caret_menu(ui, fonts, "##rules-menu", at, title, &rows, m.selected, follow, doc) {
        r.choose(i);
    }
}

/// The hover at a byte: the problems there, then what the language says
/// the token is.
fn hover(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, byte: usize) {
    let problems: Vec<(String, [f32; 4], bool)> = r
        .diagnostics_at(byte)
        .into_iter()
        .map(|d| {
            let severity = rules_edit::severity_name(d.severity);
            (format!("{severity}: {}", d.message), theme::severity_colour(severity), !d.fixes.is_empty())
        })
        .collect();
    let blocks = r.hover_cached(byte).map(rules_edit::hover_blocks).unwrap_or_default();
    if problems.is_empty() && blocks.is_empty() {
        return;
    }
    ui.tooltip(|| {
        let width = popup_width(ui);
        for (text, colour, _) in &problems {
            crate::ui::kit::words::paragraph(ui, text, *colour, width);
        }
        if problems.iter().any(|p| p.2) {
            crate::ui::kit::words::muted(ui, "Cmd+. for quick fixes");
        }
        if !problems.is_empty() && !blocks.is_empty() {
            ui.separator();
        }
        doc_blocks(ui, fonts, &blocks, width);
    });
}
