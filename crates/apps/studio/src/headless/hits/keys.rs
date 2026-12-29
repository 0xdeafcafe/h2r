//! The command catalogue: each command by its item of the menu bar and by its
//! key, on the invented level with its first weapon picked. Both send the same,
//! and one that is off sends nothing. A tool's key also lends the tool while
//! it is held (`App::press_world_tool`), so the two are compared by the tool
//! that is in hand after the key is let go.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::pages::{Go, LEVEL};
use super::*;
use crate::app::commands::catalogue::{self, Bind, CATALOGUE, Def, Menu, Run};
use crate::app::shortcuts;
use crate::app::world_tool::WorldTool;

const AWAY: [f32; 2] = [-1.0e4, -1.0e4];

/// Commands whose item and key may part, each with its reason.
const APART: &[(&str, &str)] = &[];

impl Hand<'_> {
    fn item(&mut self, d: &Def) -> Result<Came> {
        self.again()?;
        self.act(AWAY, |hand| {
            hand.h.as_mut().expect("a window").pick_menu_item(&hand.app, d.id, false);
            hand.frames(2)
        })
    }

    fn key(&mut self, chord: shortcuts::Chord) -> Result<Came> {
        self.again()?;
        self.act(AWAY, |hand| {
            crate::ui::interact::press(hand.h().ctx.io_mut(), chord);
            hand.frames(3)
        })
    }

    fn again(&mut self) -> Result<()> {
        if self.clean { Ok(()) } else { self.build() }
    }
}

fn one(hand: &mut Hand<'_>, d: &Def, row: &mut Row) -> Result<()> {
    hand.again()?;
    let off = catalogue::off(&hand.app, d);
    if let Some(why) = &off {
        let _ = writeln!(row.lines, "    off: {why}");
        if why.trim().is_empty() {
            row.fault("is off, and says no reason");
        }
    }
    let there = hand.h.as_mut().expect("a window").studio.has_menu_item(&hand.app, d.id);
    let item = if there { Some(hand.item(d)?) } else { None };
    if let Some(came) = &item {
        row.came("menu", came);
        if off.is_some() && !came.sent.is_empty() {
            row.fault("is off, and its item still sends");
        }
        if off.is_none() && came.nothing() && matches!(d.run, Run::Command(_) | Run::Page(_) | Run::Act(_) | Run::Tool(_) | Run::Row(_)) {
            row.fault("is on, and its item does nothing");
        }
    }
    let Bind::Shell(command) = d.key else { return Ok(()) };
    let Some(chord) = shortcuts::shell_row(command).map(|row| row.chord) else { return Ok(()) };
    let key = hand.key(chord)?;
    row.came(&format!("key {}", spelt(chord)), &key);
    if off.is_some() && !key.sent.is_empty() {
        row.fault("is off, and its key still sends");
    }
    if let Run::Tool(tool) = d.run {
        let held = hand.app.world_tool();
        if off.is_none() && held != tool {
            row.fault(&format!("is {tool:?}, and its key leaves {held:?} in hand"));
        }
        return Ok(());
    }
    let names = |came: &Came| came.opened.iter().map(|t| t.words().to_owned()).collect::<Vec<_>>();
    if let Some(item) = &item
        && (item.sent != key.sent || names(item) != names(&key))
        && !APART.iter().any(|(id, _)| *id == d.id)
    {
        row.fault("does one thing by its item and another by its key");
    }
    Ok(())
}

/// The same words on every machine.
fn spelt(chord: shortcuts::Chord) -> String {
    let mut out = String::new();
    for (held, word) in [(chord.ctrl, "Ctrl+"), (chord.alt, "Alt+"), (chord.shift, "Shift+"), (chord.cmd, "Cmd+")] {
        if held {
            out.push_str(word);
        }
    }
    out + chord.key
}

fn commands_of(name: &'static str, title: &'static str, menus: &[Menu]) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page { name, title, go: Go::With(WorldTool::Select), ..LEVEL };
    let mut hand = Hand::on(&page).unwrap_or_else(|why| panic!("{name}: {why:#}"));
    let (mut table, mut faults) = (format!("{title}\n\n"), Vec::new());
    for d in CATALOGUE.iter().filter(|d| menus.contains(&d.menu) && !matches!(d.run, Run::System(_) | Run::Clip(_)) && (d.shown)(&hand.app)).collect::<Vec<_>>() {
        let mut row = Row::new(&Control { id: format!("{} ({}: {})", d.id, d.place(), d.label), ..Control::default() }, &hand.room.0);
        match catch_unwind(AssertUnwindSafe(|| one(&mut hand, d, &mut row))) {
            Ok(Ok(())) => {}
            Ok(Err(why)) => {
                row.fault(&format!("{why:#}"));
                hand.clean = false;
            }
            Err(_) => {
                row.fault("panics");
                hand.recover().unwrap_or_else(|why| panic!("{name}: after {} panicked: {why:#}\n{table}", d.id));
            }
        }
        table.push_str(&row.lines);
        faults.extend(row.faults.into_iter().map(|why| format!("{} {why}", d.id)));
    }
    heard::stop();
    faults.extend(compare(name, &table));
    assert!(faults.is_empty(), "{title}:\n{}", faults.join("\n"));
}

#[test]
fn the_file_and_edit_menus_and_their_keys() {
    commands_of("menu-file-edit", "The File and Edit menus", &[Menu::Studio, Menu::File, Menu::Edit]);
}

#[test]
fn the_view_and_window_menus_and_their_keys() {
    commands_of("menu-view-window", "The View, Window and Help menus", &[Menu::View, Menu::Window, Menu::Help]);
}

#[test]
fn the_level_and_tag_menus_and_their_keys() {
    commands_of("menu-level-tag", "The Level and Tag menus", &[Menu::Level, Menu::Tag]);
}

#[test]
fn the_game_animate_and_tools_menus_and_their_keys() {
    commands_of("menu-game-tools", "The Game, Animate and Tools menus", &[Menu::Game, Menu::Animate, Menu::Tools]);
}

/// Every command of `menus` that the pane lists runs itself, by a press on its
/// row: once, and by its own id. Would fail if a row ran the one above it.
fn pane_runs_the_row_that_is_pressed(menus: &[Menu]) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page { name: "command-pane", title: "The command pane", go: Go::With(WorldTool::Select), ..LEVEL };
    let mut hand = Hand::on(&page).unwrap();
    let mut wrong = Vec::new();
    let mut asked = 0;
    // A command that is only calls of the API is listed as those
    // (`app::commands::menu_bar`).
    for d in CATALOGUE.iter().filter(|d| d.listed() && menus.contains(&d.menu) && !matches!(d.run, Run::Methods(_))) {
        if !(d.shown)(&hand.app) || catalogue::off(&hand.app, d).is_some() {
            continue;
        }
        // Not to be heard: the test opens the pane, not the hand.
        heard::stop();
        hand.app.dialog_set("command-bar", true, &serde_json::json!({"query": format!(">{}", d.label)}), true).ok().unwrap();
        let row = |hand: &Hand<'_>| {
            let items = &hand.h.as_ref().expect("a window").scene.items;
            items.iter().find(|i| i.label.starts_with(&format!("{}###command-pane-", d.label))).map(|i| i.rect)
        };
        // The frame that opens it: the rows before that are of the words before.
        hand.frame().unwrap();
        let started = Instant::now();
        while row(&hand).is_none() && started.elapsed() < Duration::from_secs(5) {
            hand.frame().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        hand.frames(2).unwrap();
        let Some([x0, y0, x1, y1]) = row(&hand) else {
            wrong.push(format!("{}: the pane does not list {:?}", d.id, d.label));
            continue;
        };
        heard::listen();
        hand.frames.clear();
        hand.point_at([(x0 + x1) * 0.5, (y0 + y1) * 0.5]).unwrap();
        hand.button(MouseButton::Left, true).unwrap();
        hand.button(MouseButton::Left, false).unwrap();
        hand.frames(2).unwrap();
        let sent: Vec<_> = hand.frames.drain(..).flatten().filter(|s| s.by == By::Api).collect();
        asked += 1;
        let its_own = format!("\"id\":\"menu:{}\"", d.id);
        match &sent[..] {
            [one] if one.name == "command.run" && one.values.contains(&its_own) => {}
            other => wrong.push(format!("{}: {:?} sent {other:?}", d.id, d.label)),
        }
    }
    heard::stop();
    assert!(wrong.is_empty(), "{} wrong, {asked} pressed:\n{}", wrong.len(), wrong.join("\n"));
    assert!(asked > 10, "only {asked} commands were on");
}

#[test]
fn the_command_pane_runs_its_rows_of_the_file_and_edit_menus() {
    pane_runs_the_row_that_is_pressed(&[Menu::Studio, Menu::File, Menu::Edit]);
}

#[test]
fn the_command_pane_runs_its_rows_of_the_view_and_window_menus() {
    pane_runs_the_row_that_is_pressed(&[Menu::View, Menu::Window, Menu::Help]);
}

#[test]
fn the_command_pane_runs_its_rows_of_the_level_and_tag_menus() {
    pane_runs_the_row_that_is_pressed(&[Menu::Level, Menu::Tag]);
}

#[test]
fn the_command_pane_runs_its_rows_of_the_game_animate_and_tools_menus() {
    pane_runs_the_row_that_is_pressed(&[Menu::Game, Menu::Animate, Menu::Tools]);
}
