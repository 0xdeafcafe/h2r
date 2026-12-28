//! The pane at the left of a sound of the disc: the sound with its takes, or
//! a loop with its tracks and their pieces, then what plays it, then the
//! other sounds of its folder (docs/apps/studio/design/sound.md, "The tree").

use std::collections::BTreeSet;

use map::TagId;
use tags::repo::TagKey;

use super::super::tag;
use super::{disc, pieces, wave};
use crate::app::mixes::MixAction;
use crate::app::shortcuts::Command;
use crate::app::{App, lsnd};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row, Rows};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::words;
use crate::ui::shell::Cx;
use crate::ui::sound::{self, Bank, Take};

const ADD: &str = "##sound-tree-add";
const SHOWN: &str = "##sound-tree-shown";
/// What uses the sound, past which the Used by pane has the rest.
const USERS: usize = 12;

/// The groups a person can leave out, by what they are called.
const GROUPS: [(&str, &str, Icon); 3] = [
    (TAKES, "Takes", Icon::Wave),
    (USED, "Played by", Icon::Link),
    (FOLDER, "Its folder", Icon::Folder),
];
const ROOT: &str = "sound";
const TAKES: &str = "takes";
const USED: &str = "used";
const FOLDER: &str = "folder";

/// What the sound in front is made of.
pub(super) enum Of<'a> {
    /// Its takes, once they are read.
    Takes { bank: Option<&'a Bank>, pick: Take },
    Loop { music: &'a lsnd::Looping, pick: (usize, usize), waves: &'a pieces::Waves, counts: &'a pieces::Counts },
}

/// What a press on the pane asks of the page.
pub(super) enum Asked {
    Take(Take),
    Piece((usize, usize)),
    Play,
    Replace,
}

/// What a press on a row does.
#[derive(Clone, Copy)]
enum Did {
    Fold(&'static str),
    Take(Take),
    Piece((usize, usize)),
    User(usize),
    AllUsers,
    Sound(TagId),
    Nothing,
}

struct Line {
    id: String,
    words: String,
    icon: Icon,
    depth: usize,
    open: Option<bool>,
    note: String,
    does: String,
    on: bool,
    dim: bool,
    /// The sound the page is of, among those of its folder.
    here: bool,
    did: Did,
}

impl Line {
    fn new(id: impl Into<String>, words: impl Into<String>, icon: Icon, depth: usize, did: Did) -> Self {
        Line { id: id.into(), words: words.into(), icon, depth, open: None, note: String::new(), does: String::new(), on: false, dim: false, here: false, did }
    }
}

/// The folder of a tag's path, and what it is called.
fn folder(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |(folder, _)| folder)
}

#[derive(Default)]
pub(super) struct Tree {
    find: String,
    shut: BTreeSet<&'static str>,
    hidden: BTreeSet<&'static str>,
    /// The sounds beside the one in front, and what they were read of.
    beside: Option<(String, u64, Vec<(TagId, String)>)>,
}

impl Tree {
    /// The sounds in the folder of `key`, by name.
    fn read(&mut self, app: &App, key: &TagKey) {
        let doc = app.shown_tags();
        let (of, rev) = (key.to_string(), doc.rev());
        if self.beside.as_ref().is_some_and(|(o, r, _)| *o == of && *r == rev) {
            return;
        }
        let home = folder(&key.path);
        let mut all: Vec<(TagId, String)> = doc
            .tags()
            .iter()
            .filter(|t| t.group == key.group && folder(&t.name).eq_ignore_ascii_case(home))
            .map(|t| (t.id, disc::leaf(&t.name).to_owned()))
            .collect();
        all.sort_by(|a, b| a.1.cmp(&b.1));
        self.beside = Some((of, rev, all));
    }

    /// The rows of the pane. What is searched for is among the takes, what
    /// plays them and the folder: the groups over them stay.
    fn lines(&self, app: &App, key: &TagKey, id: Option<TagId>, of: &Of<'_>, users: &[(String, Icon, String)], more: Option<String>) -> Vec<Line> {
        let query = self.find.trim().to_lowercase();
        let found = |words: &str| query.is_empty() || words.to_lowercase().contains(&query);
        // What is searched for shows in a group that is shut.
        let open = |group: &str| !self.shut.contains(group) || !query.is_empty();
        let shown = |group: &str| !self.hidden.contains(group);
        let mut out = Vec::new();
        let looped = matches!(of, Of::Loop { .. });
        out.push(Line {
            open: Some(open(ROOT)),
            note: if looped { "a loop".to_owned() } else { String::new() },
            does: key.path.clone(),
            ..Line::new("sound-tree-root", disc::leaf(&key.path), Icon::Sound, 0, Did::Fold(ROOT))
        });
        if open(ROOT) {
            if shown(TAKES) {
                match of {
                    Of::Takes { bank, pick } => {
                        out.push(Line {
                            open: Some(open(TAKES)),
                            note: bank.map(|b| b.rows.len().to_string()).unwrap_or_default(),
                            does: "The game picks one of them each time it plays the sound".into(),
                            ..Line::new("sound-tree-takes", "Takes", Icon::Wave, 1, Did::Fold(TAKES))
                        });
                        if let Some(bank) = bank.filter(|_| open(TAKES)) {
                            for r in &bank.rows {
                                let take = (r.range, r.permutation);
                                let words = wave::take_name(bank, take);
                                if !found(&words) {
                                    continue;
                                }
                                let of = bank.info.range_names.get(r.range).and_then(Option::as_deref).filter(|_| bank.info.ranges.len() > 1);
                                out.push(Line {
                                    note: sound::row_cells(r, false).length,
                                    does: of.map_or_else(|| "Shows this take on the timeline".to_owned(), |range| format!("Shows this take on the timeline. Pitch range {range}")),
                                    on: take == *pick,
                                    ..Line::new(format!("sound-pick-{}-{}", r.range, r.permutation), words, Icon::Wave, 2, Did::Take(take))
                                });
                            }
                        }
                    }
                    Of::Loop { music, pick, waves, counts } => pieces::rows(app, music, waves, counts, |row| {
                        let (words, did) = (row.words, row.pick.map_or(Did::Nothing, Did::Piece));
                        if row.pick.is_some() && !found(&words) {
                            return;
                        }
                        out.push(Line {
                            note: row.note,
                            does: row.does,
                            on: row.leaf && row.pick == Some(*pick),
                            dim: row.pick.is_none(),
                            ..Line::new(row.id, words, row.icon, if row.leaf { 2 } else { 1 }, did)
                        });
                    }),
                }
            }
            if shown(USED) {
                out.push(Line {
                    open: (!users.is_empty()).then(|| open(USED)),
                    note: more.clone().unwrap_or_else(|| "none".into()),
                    does: "What names this sound, and the levels that hold it".into(),
                    dim: users.is_empty(),
                    ..Line::new("sound-tree-used", "Played by", Icon::Link, 1, Did::Fold(USED))
                });
                if open(USED) {
                    for (n, (words, icon, does)) in users.iter().enumerate().filter(|(_, u)| found(&u.0)) {
                        out.push(Line { does: does.clone(), ..Line::new(format!("sound-user-{n}"), words, *icon, 2, Did::User(n)) });
                    }
                    if users.len() == USERS && query.is_empty() {
                        out.push(Line { does: "Lists them all in the Used by pane".into(), ..Line::new("sound-users-all", "Show all of them", Icon::More, 2, Did::AllUsers) });
                    }
                }
            }
        }
        if let Some((_, _, all)) = self.beside.as_ref().filter(|(.., all)| !all.is_empty() && shown(FOLDER)) {
            let home = folder(&key.path);
            out.push(Line {
                open: Some(open(FOLDER)),
                note: all.len().to_string(),
                does: format!("The sounds of {home}"),
                ..Line::new("sound-tree-folder", disc::leaf(home), if open(FOLDER) { Icon::FolderOpen } else { Icon::Folder }, 0, Did::Fold(FOLDER))
            });
            if open(FOLDER) {
                out.extend(all.iter().filter(|(_, name)| found(name)).map(|(tag, name)| Line {
                    does: format!("Opens {home}\\{name}"),
                    here: Some(*tag) == id,
                    ..Line::new(format!("sound-beside-{name}"), name, Icon::Sound, 1, Did::Sound(*tag))
                }));
            }
        }
        out
    }

    /// The pane. What it asks of the page.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, key: &TagKey, id: Option<TagId>, of: &Of<'_>, beside: &tag::side::Panes, heard: bool) -> Option<Asked> {
        let ui = cx.ui;
        self.read(cx.app, key);
        let mut asked = None;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| {
            bar::ground(ui, area.width(), size::PANE_TOOLS);
            bar::pane_tools(ui, area.width(), size::TOOL, |end| match end {
                bar::End::Left => {
                    if Tool::new("sound-tree-new", Icon::Add, "Add", "A sound of your own, or a file in this one's place").more().show(ui) {
                        menu::open_below(ui, ADD, false);
                    }
                    if let Some(_list) = menu::popup(ui, ADD) {
                        if MenuRow::new("sound-add-new", "New sound").does("An empty one, on tracks").icon(Icon::Sound).show(ui) {
                            cx.actions.push(super::act(MixAction::New));
                        }
                        let off = match of {
                            Of::Loop { .. } => Some("Pick a piece and press Swap for a file at the right"),
                            Of::Takes { bank: Some(b), .. } if b.held.is_some() => Some("Open the level that holds this sound to change it"),
                            Of::Takes { bank: Some(_), .. } => None,
                            Of::Takes { bank: None, .. } => Some("Its takes are not read"),
                        };
                        if MenuRow::new("sound-add-file", "A file in this take's place...").does("Replaces the picked take with a WAV or a FLAC in the package").icon(Icon::FolderOpen).off(off).show(ui) {
                            asked = Some(Asked::Replace);
                        }
                    }
                    bar::next(ui);
                    let (icon, name, does) = if heard { (Icon::Stop, "Stop", "Stops what plays") } else { (Icon::Play, "Play", "Plays the take or the piece that is picked") };
                    let off = matches!(of, Of::Takes { bank: None, .. }).then_some("Its takes are not read");
                    if Tool::new("sound-tree-play", icon, name, does).off(off).show(ui) {
                        asked = Some(Asked::Play);
                    }
                }
                bar::End::Right => {
                    if Tool::new("sound-tree-filter", Icon::Filter, "What is listed", "Leaves groups out of the list").switch(!self.hidden.is_empty()).more().show(ui) {
                        menu::open_below(ui, SHOWN, false);
                    }
                    if let Some(_list) = menu::popup(ui, SHOWN) {
                        for (group, words, icon) in GROUPS {
                            let on = !self.hidden.contains(group);
                            if MenuRow::new(&format!("sound-list-{group}"), words).does("Lists it here, or leaves it out").icon(icon).check(on).show(ui) {
                                if on { self.hidden.insert(group); } else { self.hidden.remove(group); }
                            }
                        }
                    }
                }
            });
        });
        dock.search(|area| {
            let tip = Tip::new("Search", "Finds a take, what plays this and the sounds of its folder by name").key(Bound::Shell(Command::Find));
            search(ui, "sound-tree-find", tip, "Search sounds", &mut self.find, area.width());
        });
        let users = beside.users(USERS);
        let named: Vec<(String, Icon, String)> = users.iter().map(|u| (u.name.clone(), u.icon, u.does.clone())).collect();
        let lines = self.lines(cx.app, key, id, of, &named, beside.note("used-by"));
        let focused = cx.focused;
        let mut did = None;
        dock.fill(|body| {
            Rows::default().scroll(ui, "##sound-tree", body.size(), || {
                row::tree::clipped(ui, 0..lines.len(), None, |i| (lines[i].depth, lines[i].open, lines[i].on), |i| {
                    let l = &lines[i];
                    let _bold = (l.depth == 0 && l.open.is_some()).then(|| words::push_bold(ui));
                    let hit = Row::new(&l.id, &l.words).icon(l.icon).note(&l.note).tree(l.depth, l.open).does(&l.does).selected(l.on || l.here, focused && l.on).dim(l.dim).show(ui);
                    if hit.clicked || hit.opened || hit.fold.is_some() {
                        did = Some((l.did, hit.opened));
                    }
                });
            });
        });
        match did {
            Some((Did::Fold(group), _)) => {
                if !self.shut.remove(group) {
                    self.shut.insert(group);
                }
            }
            Some((Did::Take(take), twice)) => asked = Some(if twice { Asked::Play } else { Asked::Take(take) }),
            Some((Did::Piece(piece), twice)) => asked = Some(if twice { Asked::Play } else { Asked::Piece(piece) }),
            Some((Did::User(n), _)) => {
                if let (Some(user), Some(t)) = (users.get(n), tag::entry(cx.app).cloned()) {
                    beside.open_user(cx, &t, user);
                }
            }
            Some((Did::AllUsers, _)) => {
                cx.app.frame.aside_folded = false;
                cx.show_pane("used-by");
            }
            Some((Did::Sound(tag), _)) if Some(tag) != id => crate::ui::tags::go_to_tag(cx.app, tag, cx.actions),
            _ => {}
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_is_beside_those_of_its_own_folder_only() {
        assert_eq!(folder(r"sound\weapons\rifle\fire"), r"sound\weapons\rifle");
        assert_eq!(folder("fire"), "");
        assert_eq!(disc::leaf(folder(r"sound\weapons\rifle\fire")), "rifle");
    }
}
