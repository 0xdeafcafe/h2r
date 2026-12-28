//! The voices at the left: those with lines on the level that is open, the
//! others, and the user's own; and, while something is looked for, the
//! lines that have it. docs/apps/studio/design/voice.md, "The voices".

use dear_imgui_rs::Key;

use super::{Ears, Sound, tell};
use crate::app::App;
use crate::app::shortcuts::Command;
use crate::app::voice_lines::{Pick, Shown};
use crate::app::voice_setup::Person;
use crate::app::voices::Pane as Shows;
use crate::ui::interact::{self, Panel};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Dock};
use crate::ui::kit::bar;
use crate::ui::shell::Cx;

const ADD: &str = "##voice-add";
const ADD_W: f32 = size::DIALOG_CAP;
/// The most lines listed under one voice, and the fewest letters lines are
/// looked for with.
const FOUND: usize = 6;
const LETTERS: usize = 2;

/// The groups the voices stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Here,
    Elsewhere,
    Own,
}

impl Group {
    const ALL: [Group; 3] = [Group::Here, Group::Elsewhere, Group::Own];

    fn words(self) -> &'static str {
        match self {
            Group::Here => "On this level",
            Group::Elsewhere => "On other levels",
            Group::Own => "Yours",
        }
    }

    fn of(app: &App, v: &Person) -> Group {
        if v.own {
            Group::Own
        } else if app.voices.level.count(&v.id) > 0 {
            Group::Here
        } else {
            Group::Elsewhere
        }
    }
}

#[derive(Default)]
pub(super) struct Voices {
    find: String,
    /// The groups that are folded, as [`Group::ALL`] has them.
    folded: [bool; 3],
    /// Only the voices of the level that is open.
    short: bool,
    /// The name of a new voice, while it is typed.
    name: String,
}

impl Voices {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, ears: &mut Ears) {
        let ui = cx.ui;
        interact::panel(ui, Panel::Page);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| {
            let w = area.width();
            bar::ground(ui, w, size::PANE_TOOLS);
            bar::pane_tools(ui, w, size::TOOL, |end| match end {
                bar::End::Left => self.adds(cx, ears),
                bar::End::Right => {
                    let does = "Leaves out the voices with no line on the level that is open";
                    if Tool::new("voices-short", Icon::Filter, "Only this level's", does).switch(self.short).show(ui) {
                        self.short = !self.short;
                    }
                }
            });
        });
        dock.search(|area| {
            let tip = Tip::new("Search", "Finds a voice by its name, and lines by their words").key(Bound::Shell(Command::Find));
            search(ui, "voices-find", tip, "Search voices and lines", &mut self.find, area.width());
        });
        let rows = dock.rest();
        rows.scroll(ui, "##voices-rows", |column| {
            column.put(|w| self.rows(cx, ears, [w, rows.height()]));
        });
    }

    fn adds(&mut self, cx: &mut Cx<'_, '_>, ears: &mut Ears) {
        let ui = cx.ui;
        let does = "Makes a voice of your own, from lines of the game that no voice here has";
        if Tool::new("voices-add", Icon::Add, "Add a voice", does).show(ui) {
            self.name.clear();
            menu::open_below(ui, ADD, false);
        }
        if let Some(_popup) = menu::popup(ui, ADD) {
            if ui.is_window_appearing() {
                ui.set_keyboard_focus_here();
            }
            TextField::new("voices-name", Tip::new("Name", "What the voice is called"), "Name", ADD_W).show(ui, &mut self.name);
            let off = self.name.trim().is_empty().then_some("Type a name first");
            let answer = layout::column(ui, |column| {
                column.space(space::WORD);
                column.put(|_| menu::popup_actions(ui, "voices-add", "Add it", false, off))
            });
            match answer {
                Some(true) => {
                    let done = cx.app.voice_cast_add(self.name.trim());
                    if let Some(id) = tell(cx.app, done) {
                        cx.app.open_voice(&id);
                        ui.close_current_popup();
                    }
                }
                Some(false) => ui.close_current_popup(),
                None => {}
            }
        }
        bar::next(ui);
        let voice = cx.app.voices.doc.clone();
        let first = voice.as_deref().and_then(|v| cx.app.voice_real_lines(v).first().map(|l| Sound::Line(Pick::Real(l.tag.clone()))));
        let off = first.is_none().then_some("The voice in front has no line on this level");
        let on = first.as_ref().is_some_and(|s| ears.on(s));
        let (icon, name) = if on { (Icon::Stop, "Stop") } else { (Icon::Play, "Hear the voice") };
        if Tool::new("voices-hear", icon, name, "Plays the first real line of the voice in front").off(off).show(ui)
            && let (Some(voice), Some(first)) = (voice, first)
        {
            ears.press(cx.app, &voice, first);
        }
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, ears: &mut Ears, room: [f32; 2]) {
        let ui = cx.ui;
        // The counts are of the level that is shown.
        cx.app.voice_level();
        let people = cx.app.voice_people();
        let find = self.find.trim().to_lowercase();
        let mut any = false;
        for (n, group) in Group::ALL.into_iter().enumerate() {
            if self.short && group == Group::Elsewhere {
                continue;
            }
            let mut hits: Vec<(&Person, Vec<(Pick, String, String)>)> = Vec::new();
            for v in people.iter() {
                if Group::of(cx.app, v) != group {
                    continue;
                }
                let lines = found(cx.app, v, &find);
                if v.name.to_lowercase().contains(&find) || v.id.contains(&find) || !lines.is_empty() {
                    hits.push((v, lines));
                }
            }
            if hits.is_empty() {
                continue;
            }
            any = true;
            let open = !self.folded[n] || !find.is_empty();
            let count = hits.len().to_string();
            let head = Row::new(&format!("voices-group-{n}"), group.words()).note(&count).tree(0, Some(open)).show(ui);
            if head.clicked || head.fold.is_some() {
                self.folded[n] = head.fold.map_or(open, |f| !f);
            }
            if !open {
                continue;
            }
            for (v, lines) in hits {
                voice(cx, v);
                for (pick, name, words) in lines {
                    let sound = Sound::Line(pick.clone());
                    let icon = if ears.on(&sound) { Icon::Stop } else { Icon::Sound };
                    let id = format!("voices-line-{}-{name}", v.id);
                    if Row::new(&id, &words).icon(icon).tree(2, None).does(&name).show(ui).clicked {
                        cx.app.open_voice(&v.id);
                        cx.app.voices.pane = Shows::Lines;
                        cx.app.voices.view.picked = Some(pick);
                        ears.press(cx.app, &v.id, sound);
                    }
                }
            }
        }
        if !any {
            feedback::empty(ui, "voices-none", Icon::Mic, "No voice has that", "Another word may find one", None, room);
        }
        // The level's own voices need a level.
        if any && cx.app.voice_level().map().is_none() && find.is_empty() {
            layout::column(ui, |column| {
                column.space(space::WORD);
                column.put(|_| row::group(ui, "Open a level to see who speaks on it"));
            });
        }
    }
}

/// The lines of `v` that have the words looked for: which, its name and
/// what is said.
fn found(app: &mut App, v: &Person, find: &str) -> Vec<(Pick, String, String)> {
    if find.chars().count() < LETTERS || v.name.to_lowercase().contains(find) {
        return Vec::new();
    }
    let rows = app.voice_rows(&v.id, Shown::All, find).unwrap_or_default();
    rows.into_iter().take(FOUND).map(|r| (r.pick, r.name.clone(), r.words.unwrap_or(r.name))).collect()
}

fn voice(cx: &mut Cx<'_, '_>, v: &Person) {
    let ui = cx.ui;
    let count = cx.app.voices.level.count(&v.id);
    let made = cx.app.voice_made(&v.id).map_or(0, <[_]>::len);
    let note = match (v.own, count, made) {
        (true, 0, 1) => "1 line".to_owned(),
        (true, 0, m) if m > 0 => format!("{m} lines"),
        (_, 0, _) => String::new(),
        (_, n, _) => n.to_string(),
    };
    let does = match (count, made) {
        (0, 0) => "No line on this level, and none made".to_owned(),
        (n, m) => format!("Lines on this level: {n}. Lines made: {m}"),
    };
    let selected = cx.app.voices.doc.as_deref() == Some(v.id.as_str());
    let id = format!("voices-{}", v.id);
    let hit = Row::new(&id, &v.name).icon(if v.own { Icon::Mic } else { Icon::Players }).note(&note).tree(1, None).selected(selected, cx.focused).does(&does).show(ui);
    if hit.clicked {
        cx.app.open_voice(&v.id);
    }
    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
        if MenuRow::new("voices-lines", "New lines for it").icon(Icon::Add).show(ui) {
            cx.app.open_voice(&v.id);
            cx.app.voices.pane = Shows::Lines;
        }
        if MenuRow::new("voices-setup", "Set it up").icon(Icon::Settings).show(ui) {
            cx.app.open_voice(&v.id);
            cx.app.voices.pane = Shows::Setup;
        }
        let off = (!v.own).then_some("The game's own voices stay");
        let does = "Takes it off this list. What it read, learnt and made stays on this Mac";
        if MenuRow::new("voices-remove", "Take it off the list").does(does).danger().icon(Icon::Delete).off(off).show(ui) {
            remove(cx.app, &v.id);
        }
    } else if v.own && (hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace)) {
        remove(cx.app, &v.id);
    }
}

fn remove(app: &mut App, id: &str) {
    let done = app.voice_cast_remove(id);
    if let Some(dir) = tell(app, done) {
        app.info(format!("Off the list. Its files stay in {}", dir.display()));
    }
}
