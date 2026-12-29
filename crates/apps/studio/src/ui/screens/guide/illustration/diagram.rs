//! The Sound article's annotated example. It has no editor state or hit targets.

use dear_imgui_rs::Ui;

use super::{SPRING, VOICE};
use crate::theme;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::prose;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{band, line, text};
use crate::ui::kit::words;

/// The illustrated timeline uses 558 pt for the clips at its full width.
const TIMELINE: f32 = size::GUIDE_SOUND_ARTICLE - size::LEFT.0 - size::GUIDE_TRACK_NAMES;

pub(in crate::ui::screens::guide) fn sound(ui: &Ui, area: Area, selected: Option<usize>) {
    // The circles on the frame reach past it. Where the page has no margin
    // for them the picture gives it, or half of each would be cut away.
    let clear = area.corners().0[0] - ui.window_pos()[0];
    let area = area.pad(Pad::sides((prose::MARKER_REACH - clear).max(0.0), 0.0));
    area.paint(t::WINDOW);
    let mut dock = Dock::new(ui, area);
    let bar = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
    let foot = dock.cut(Edge::Bottom, Len::Is(size::STATUS));
    let side = dock.cut(Edge::Right, Len::Is(size::LEFT.0));
    let tracks = dock.rest();

    let change = toolbar(ui, bar);
    let [picked, track] = timeline(ui, tracks);
    let [goes_into, in_game, finished] = inspector(ui, side);
    let status_mark = status(ui, foot);
    frame(area, t::LINE);

    // Centre the numbered circles on the frame, clear of the controls.
    let radius = size::ROW * 0.5;
    let above = Pad { top: -radius, ..Pad::default() };
    let beside = Pad { right: -radius, ..Pad::default() };
    let marks = [
        (bar.pad(Pad { left: -radius, ..above }), Stick::TopLeft),
        (change.pad(above), Stick::Top),
        (picked, Stick::TopLeft),
        (track, Stick::Top),
        (goes_into.pad(beside), Stick::Right),
        (in_game.pad(beside), Stick::Right),
        (finished.pad(beside), Stick::Right),
        (status_mark, Stick::Left),
    ];
    for (n, (part, at)) in marks.into_iter().enumerate() {
        prose::marker(ui, part, at, n, selected == Some(n));
    }
}

fn frame(area: Area, ink: [f32; 4]) {
    let (a, b) = area.corners();
    line(&theme::paint(), a, b, ink);
}

fn rule(area: Area, at: Stick, wide: f32, tall: f32, ink: [f32; 4]) {
    area.stick(at, [wide, tall]).paint(ink);
}

fn label(ui: &Ui, area: Area, words: &str, ink: [f32; 4]) {
    let [x, y] = area.corners().0;
    text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, words);
}

fn strong(ui: &Ui, area: Area, title: &str) {
    let _bold = words::push_bold(ui);
    label(ui, area, title, t::TEXT);
}

fn glyph(ui: &Ui, area: Area, glyph: Icon) {
    let at = area.stick(Stick::Centre, [size::ICON; 2]).corners().0;
    icon::draw(ui, glyph, at);
}

fn toolbar(ui: &Ui, bar: Area) -> Area {
    enum Item {
        Icon(Icon),
        Clock,
        Button(&'static str),
        Menu(&'static str),
        Divider,
        Space,
    }
    use Item::{Button, Clock, Divider, Menu, Space};
    let icons = |icons: &[Icon]| icons.iter().copied().map(Item::Icon).collect::<Vec<_>>();
    let mut items = icons(&[Icon::Play, Icon::Repeat]);
    items.push(Clock);
    if bar.width() >= size::GUIDE_ARTICLE - size::GUIDE_SOUND_DETAIL {
        items.push(Divider);
        items.extend(icons(&[Icon::Knife, Icon::Copy, Icon::Paste]));
    }
    items.extend([Divider, Button("Silence"), Button("Fade in"), Button("Fade out"), Button("Fade across"),
        Divider, Menu("Change"), Divider]);
    items.extend(icons(&[Icon::Add, Icon::Snap, Icon::Fit]));
    items.extend([Space, Button("Import")]);

    let cells = items.iter().map(|item| match item {
        Item::Icon(_) => Len::Is(size::TOOL),
        Clock => Len::Is(ui.calc_text_size("0:01.284   of 0:02.910")[0].ceil() + space::WORD),
        Button(name) => Len::Is(ui.calc_text_size(name)[0].ceil() + 2.0 * space::WORD),
        Menu(name) => Len::Is(ui.calc_text_size(name)[0].ceil() + 2.0 * space::WORD + size::ICON),
        Divider => Len::Is(space::ICON),
        Space => Len::REST,
    }).collect::<Vec<_>>();
    let inside = bar.pad(Pad::sides(space::ICON, 0.0));
    let mut change = bar;
    for (item, cell) in items.into_iter().zip(inside.columns(&cells, space::ICON)) {
        if cell.is_empty() { continue; }
        match item {
            Item::Icon(id) => glyph(ui, cell, id),
            Clock => label(ui, cell.pad(Pad::sides(space::ICON, 0.0)), "0:01.284   of 0:02.910", t::LABEL),
            Button(name) => {
                let button = cell.stick(Stick::Centre, [cell.width(), size::BUTTON]);
                button.paint(t::BUTTON);
                frame(button, t::BUTTON_LINE);
                label(ui, button.pad(Pad::sides(space::WORD, 0.0)), name, t::TEXT);
            }
            Menu(name) => {
                let button = cell.stick(Stick::Centre, [cell.width(), size::BUTTON]);
                button.paint(t::BUTTON);
                frame(button, t::BUTTON_LINE);
                let inside = button.pad(Pad::sides(space::WORD, 0.0)).columns(&[Len::REST, Len::Is(size::ICON)], 0.0);
                let [words, arrow] = [inside[0], inside[1]];
                label(ui, words, name, t::TEXT);
                glyph(ui, arrow, Icon::Down);
                change = cell;
            }
            Divider => rule(cell, Stick::Centre, 1.0, size::ICON, t::LINE),
            Space => {}
        }
    }
    rule(bar, Stick::Bottom, bar.width(), 1.0, t::LINE);
    change
}

/// A segment of the illustrative timeline at any document width.
fn span(row: Area, from: f32, to: f32) -> Area {
    row.columns(&[
        Len::Is(row.width() * from / TIMELINE),
        Len::Is(row.width() * (to - from) / TIMELINE),
    ], 0.0)[1]
}

fn timeline(ui: &Ui, area: Area) -> [Area; 2] {
    area.paint(t::WELL);
    let sections = area.rows(&[Len::Is(size::CHIP), Len::Is(size::GUIDE_TRACK_HEIGHT), Len::Is(size::GUIDE_TRACK_HEIGHT), Len::REST], 0.0);
    let [ruler, shot, reload, empty] = [sections[0], sections[1], sections[2], sections[3]];
    let columns = |row: Area| {
        let cells = row.columns(&[Len::Is(size::GUIDE_TRACK_NAMES), Len::REST], 0.0);
        [cells[0], cells[1]]
    };
    let [count, scale] = columns(ruler.paint(t::WINDOW));
    label(ui, count.pad(Pad::sides(space::WORD, 0.0)), "2 tracks", t::DIM);
    {
        let _caption = words::push_caption(ui);
        for (from, tick) in [(0.0, "0.0"), (188.0, "0.5"), (376.0, "1.0")] {
            let at = span(scale, from, from + 48.0);
            label(ui, at.pad(Pad { left: space::ICON, bottom: space::ICON, ..Pad::default() }), tick, t::DIM);
            rule(at, Stick::BottomLeft, 1.0, space::WORD, t::RULER_TICK);
        }
    }
    let repeat = span(scale, 0.0, 548.0);
    rule(repeat, Stick::Bottom, repeat.width(), 3.0, t::LINK);

    let [shot_name, shot_clips] = columns(shot);
    let [reload_name, reload_clips] = columns(reload);
    track_name(ui, shot_name, "Shot", "-3.0 dB");
    track_name(ui, reload_name, "Reload", "-12.0 dB");
    clip(ui, span(shot_clips, 0.0, 360.0), "fire_burst, take 1", &SPRING, true);
    clip(ui, span(shot_clips, 376.0, 546.0), "fire_burst, take 2", &SPRING, false);
    clip(ui, span(reload_clips, 120.0, 548.0), "battle_rifle_reload", &VOICE, false);
    let picked = span(shot_clips, 196.0, 292.0);
    picked.paint(theme::faded(t::LINK, 0.28));
    rule(picked, Stick::Left, 1.0, picked.height(), t::LINK);
    rule(picked, Stick::Right, 1.0, picked.height(), t::LINK);

    for row in [ruler, shot, reload] {
        rule(row, Stick::Bottom, row.width(), 1.0, t::LINE);
    }
    let [labels, timeline] = columns(area);
    rule(labels, Stick::Right, 1.0, ruler.height() + 2.0 * size::GUIDE_TRACK_HEIGHT, t::LINE);
    rule(span(timeline, 240.0, 242.0), Stick::Left, 1.0, timeline.height(), t::ON_SELECTED);
    let [_, drop] = columns(empty);
    label(ui, drop.pad(Pad::sides(space::WORD, 0.0)).stick(Stick::Top, [drop.width(), size::PANE_TOOLS]),
        "Drop a WAV, a FLAC or a sound from the Library here for a new track", t::DIM);
    [picked.pad(Pad { top: size::ICON, ..Pad::default() }), shot_name]
}

fn track_name(ui: &Ui, area: Area, title: &str, level: &str) {
    let mut dock = Dock::new(ui, area.paint(t::PANE).pad(Pad::all(space::WORD)));
    let head = dock.cut(Edge::Top, Len::Is(size::ROW));
    let controls = dock.cut(Edge::Top, Len::Is(size::BUTTON));
    strong(ui, head, title);
    let cells = controls.columns(&[Len::Is(size::NUMBER_WELL), Len::REST, Len::Is(size::ICON), Len::Is(size::ICON)], space::WORD);
    frame(cells[0].paint(t::FIELD), t::FIELD_LINE);
    label(ui, cells[0].pad(Pad::sides(space::ICON, 0.0)), level, t::TEXT);
    glyph(ui, cells[2], Icon::Mesh);
    glyph(ui, cells[3], Icon::Sound);
}

fn clip(ui: &Ui, track: Area, title: &str, peaks: &[[i16; 2]], selected: bool) {
    let area = track.stick(Stick::Centre, [track.width(), size::GUIDE_CLIP_HEIGHT]);
    let colour = t::ink::SOUND;
    let rows = area.paint(theme::faded(colour, 0.34)).rows(&[Len::Is(size::BODY_LINE), Len::REST], 0.0);
    label(ui, rows[0].paint(colour).pad(Pad::sides(space::ICON, 0.0)), title, t::ON_SELECTED);
    let wave = rows[1];
    crate::ui::kit::waveform::clip(wave, peaks, selected.then(|| span(wave, 0.0, 72.0)));
    frame(area, if selected { t::ON_SELECTED } else { colour });
}

fn inspector(ui: &Ui, area: Area) -> [Area; 3] {
    let mut dock = Dock::new(ui, area.paint(t::PANE));
    let marks = [
        group(ui, &mut dock, "Goes into", &[
            ("Sound", "fire_burst"), ("Take", "1 of 4"), ("Kind", "Weapon firing"),
            ("Full to", "2.0 units"), ("Gone by", "30 units"),
        ]),
        group(ui, &mut dock, "In the game", &[("From", "10 units"), ("", "Hear it in the game")]),
        group(ui, &mut dock, "Finished sound", &[("Volume", "0.0 dB"), ("Loudest", "-1.0 dB"), ("", "Even out")]),
    ];
    rule(area, Stick::Left, 1.0, area.height(), t::LINE);
    marks
}

fn group(ui: &Ui, dock: &mut Dock<'_>, title: &str, fields: &[(&str, &str)]) -> Area {
    let head = dock.cut(Edge::Top, Len::Is(size::BAND));
    let (a, b) = head.corners();
    band(&theme::paint(), a, b, t::BAND);
    strong(ui, head.pad(Pad::sides(size::ICON + space::WORD, 0.0)), title);
    dock.cut(Edge::Top, Len::Is(space::GROUP));
    for (name, value) in fields {
        let row = dock.cut(Edge::Top, Len::Is(size::FORM_ROW));
        let cells = row.pad(Pad::sides(space::ICON, 0.0)).columns(
            &[Len::Is(size::LABEL_W), Len::REST, Len::Is(size::MARKER)], space::WORD,
        );
        let name_w = ui.calc_text_size(name)[0].ceil().min(cells[0].width());
        label(ui, cells[0].stick(Stick::Right, [name_w, row.height()]), name, t::LABEL);
        // A button has no mark after it, and takes that room for its words.
        let wide = if name.is_empty() { cells[1].width() + space::WORD + cells[2].width() } else { cells[1].width() };
        let face = row.pad(Pad { left: cells[1].corners().0[0] - row.corners().0[0], ..Pad::default() }).stick(Stick::Left, [wide, size::BUTTON]);
        if *name != "Loudest" {
            frame(face.paint(if name.is_empty() { t::BUTTON } else { t::FIELD }), t::FIELD_LINE);
        }
        label(ui, face.pad(Pad::sides(space::ICON, 0.0)), value, t::TEXT);
        if !name.is_empty() && *name != "Loudest" {
            frame(cells[2].stick(Stick::Centre, [size::MARKER; 2]), t::RULER_TICK);
        }
    }
    dock.cut(Edge::Top, Len::Is(space::GROUP));
    head
}

fn status(ui: &Ui, area: Area) -> Area {
    area.paint(t::ACCENT);
    let rate = "44,100 Hz";
    let level = "Loudest -1.0 dB";
    let cells = area.pad(Pad::sides(space::WORD, 0.0)).columns(
        &[Len::REST, Len::Is(ui.calc_text_size(level)[0].ceil()), Len::Is(ui.calc_text_size(rate)[0].ceil())],
        prose::SECTION_GAP,
    );
    let shift = host_shell::words::keys("Shift+Delete");
    let hint = format!("0.26 s picked on Shot. Delete closes the gap, {shift} leaves silence.");
    let mark = (ui.calc_text_size(&hint)[0].ceil() + space::WORD).min((cells[0].width() - size::ROW).max(0.0));
    label(ui, cells[0].stick(Stick::Left, [mark, area.height()]), &hint, t::ON_SELECTED);
    label(ui, cells[1], level, t::ON_SELECTED);
    label(ui, cells[2], rate, t::ON_SELECTED);
    cells[0].pad(Pad { left: mark, ..Pad::default() })
}
