//! The Playlist pane: the map picked on the page, then the playlist's own
//! words, how many play it, the old playlists it can be filled from and
//! the game types it can be given.

use dear_imgui_rs::Ui;
use hopper_edit::map_variants::{MapVariantChoice, level_name};
use hopper_edit::model::{self, EditHopper, EditRecord};
use hopper_edit::players::{self, MOST, Players};
use hopper_edit::presets::{self, PRESETS, ResolvedGame};
use live_proto::hopper::{HopperType, MAX_DESCRIPTION, MAX_TITLE, defaults};

use super::entries::plays;
use crate::ui::kit::{card::picture, row::Row};
use super::{Writing, edit, own, pick};
use crate::app::{Action, PlaylistEdit, playlist_variants};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo, Number, TextField, area};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{button, opens, words_in};
use crate::ui::shell::Cx;

/// A list of the pane its key asked to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Level,
    Game,
}

const DESCRIPTION_ROWS: usize = 4;

pub(super) struct About {
    pub(super) ask: Option<Ask>,
    /// What is typed in the search of an open list.
    find: String,
    picked: bool,
    related: bool,
    pub(super) jump: Option<(usize, u64)>,
    words: bool,
    title: Option<Draft<(usize, String)>>,
    players: bool,
    old: bool,
    games: bool,
}

impl Default for About {
    fn default() -> Self {
        Self { ask: None, find: String::new(), picked: true, related: false, jump: None, words: true, title: None, players: true, old: false, games: false }
    }
}

fn property<'a>(id: &'a str, tip: Tip<'a>) -> Property<'a> {
    Property { id, tip, fixed: true, ..Property::default() }
}

/// A whole number between `ends`: the new one.
fn count(ui: &Ui, id: &str, tip: Tip<'_>, now: u32, ends: [u32; 2]) -> Option<u32> {
    let mut value = now as f32;
    let mut changed = false;
    property(id, tip).show(ui, |w, _| {
        changed = Number::new(id, tip, w).step(1.0, 0).ends(ends.map(|n| n as f32)).show(ui, &mut value);
    });
    let to = value.round() as u32;
    (changed && to != now).then_some(to)
}

impl About {
    pub(super) fn rename(&mut self, h: &EditHopper) {
        self.words = true;
        self.title = Some(Draft::new((h.index, h.title.clone()), &h.title));
    }

    /// `on` is the row of the entry picked on the page.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, on: Option<usize>, writing: &mut Writing) {
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##playlist-about", |_| {
            if model::is_unused(h) {
                self.title = None;
                return words_in(ui, "There is no playlist here yet. Pick what to make of it on the page.");
            }
            if let Some(n) = on {
                let record = &h.records[n];
                if let Some((id, pic)) = own::picture(cx.app, record.id)
                    && let Some(texture) = cx.studio.map_list.picture(cx.gpu, &id, &pic)
                {
                    picture::in_well(ui, size::SCREEN_STRIP[0], [pic.width as f32, pic.height as f32], texture);
                }
                self.entry(cx, h, n, &h.records[n]);
            }
            self.words(cx, h, writing);
            self.players(cx, h, writing);
            if let Some(n) = on {
                self.other_entries(cx, h, &h.records[n]);
            }
            self.old(cx, h);
            self.games(cx);
        });
        self.ask = None;
    }

    fn entry(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize, r: &EditRecord) {
        let ui = cx.ui;
        let note = format!("{} of {}", n + 1, h.records.len());
        self.picked |= self.ask.is_some();
        if !opens(ui, "playlist-picked", "Entry", &note, &mut self.picked) {
            return;
        }
        let playlist = h.index;
        let level = level_name(r.id);
        let tip = Tip::new("Level", "What it is played on");
        let mut to = None;
        property("playlist-level", tip).show(ui, |w, _| {
            let combo = Combo::new("playlist-level", tip, &level, w).icon(Icon::Level).open(self.ask == Some(Ask::Level));
            combo.list(ui, || {
                to = pick::levels(cx, "playlist-level", &mut self.find, &[r.id]);
                if to.is_some() {
                    ui.close_current_popup();
                }
            });
        });
        if let Some(map) = to.filter(|map| *map != r.id) {
            edit(cx, PlaylistEdit::Map { playlist, entry: n, map });
        }

        let (game, kind) = plays(cx.app, r);
        let now = cx.app.hoppers.entry_variant(playlist, n);
        let tip = Tip::new("Game type", "What is played on it").note(&kind);
        let mut to = None;
        property("playlist-game", tip).show(ui, |w, _| {
            let combo = Combo::new("playlist-game", tip, &game, w).icon(Icon::Rules).open(self.ask == Some(Ask::Game));
            combo.list(ui, || {
                to = pick::games(cx, "playlist-game", &mut self.find, now.as_ref());
                if to.is_some() {
                    ui.close_current_popup();
                }
            });
        });
        if let Some(v) = to {
            cx.actions.push(Action::SetEntryVariant(playlist, n, Box::new(v)));
        }

        let forged: Vec<MapVariantChoice> = cx.app.hoppers.map_variants().iter().filter(|v| v.is_of(r.id)).cloned().collect();
        let shown = match r.map_variant {
            Some(_) => playlist_variants::label(&forged, r.map_variant),
            None => "As on disc".to_owned(),
        };
        let none = format!("There is no Forge map of {level} here");
        let off = (forged.is_empty() && r.map_variant.is_none()).then_some(none.as_str());
        let mut options = vec!["As on disc"];
        options.extend(forged.iter().map(|v| v.name.as_str()));
        let on = match r.map_variant {
            None => 0,
            Some(id) => forged.iter().position(|v| v.id == id).map_or(options.len(), |at| at + 1),
        };
        let tip = Tip::new("Forge map", "The level as someone built it in Forge. Players fetch it from Live");
        let mut to = None;
        property("playlist-forge", tip).show(ui, |w, _| {
            to = Combo::new("playlist-forge", tip, &shown, w).off(off).choose(ui, &options, on);
        });
        if let Some(at) = to.filter(|at| *at != on) {
            let variant = at.checked_sub(1).and_then(|at| forged.get(at)).cloned();
            edit(cx, PlaylistEdit::MapVariant { playlist, entry: n, variant });
        }

    }

    fn other_entries(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, record: &EditRecord) {
        let Some(all) = cx.app.hoppers.hoppers() else { return };
        let matches: Vec<_> = all.iter().filter(|p| p.index != h.index && !p.clear && !model::is_unused(p))
            .flat_map(|p| p.records.iter().filter(|r| r.id == record.id).map(move |r| (p, r))).collect();
        if matches.is_empty() || !opens(cx.ui, "playlist-other", "Other entries on this level", &matches.len().to_string(), &mut self.related) {
            return;
        }
        for (p, r) in matches {
            let id = format!("playlist-other-{}-{}", p.index, r.key);
            let name = super::name(p);
            let (game, _) = plays(cx.app, r);
            let hit = Row::new(&id, &name).list().note(&game).does("Show this entry in the other playlist").show(cx.ui);
            if hit.clicked || hit.opened {
                self.jump = Some((p.index, r.key));
            }
        }
    }

    fn words(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, writing: &mut Writing) {
        let ui = cx.ui;
        if !opens(ui, "playlist-words", "Playlist", "", &mut self.words) {
            self.title = None;
            return;
        }
        let tip = Tip::new("Title", "What players pick it by. Return keeps it and Escape puts it back").key(Bound::Own("F2"));
        let of = (h.index, h.title.clone());
        let existing = self.title.take().filter(|draft| draft.of == of);
        let editing = existing.is_some();
        let mut draft = existing.unwrap_or_else(|| Draft::new(of, &h.title).unfocused());
        let title = |text| PlaylistEdit::Title { playlist: h.index, text };
        property("playlist-title", tip).show(ui, |w, label| {
            let count_width = ui.calc_text_size(format!("{MAX_TITLE}/{MAX_TITLE}"))[0].ceil();
            let show_count = w >= size::VALUE_ROW_INLINE + count_width + space::FIELD;
            let number = if show_count { count_width } else { 0.0 };
            let mut answer = None;
            let mut active = false;
            let mut f2 = false;
            layout::across(ui, [w, size::field()], &[Len::REST, Len::Is(number)], space::FIELD, |n, cell| {
                if n == 0 {
                    let field = TextField::new("playlist-title", tip, "Team Slayer", cell.width());
                    answer = draft.show_checked(ui, field, |name| title(name.to_owned()).text_refusal().map_or(Ok(()), Err));
                    f2 = rename::focused(ui) || rename::requested(ui, label);
                    active = ui.is_item_active();
                } else {
                    field::note(ui, &format!("{}/{MAX_TITLE}", draft.text().len()));
                }
            });
            match answer {
                Some(Some(name)) => edit(cx, title(name)),
                Some(None) => {}
                None if editing || f2 || active => {
                    if f2 && !active {
                        draft.focus();
                    }
                    self.title = Some(draft);
                }
                None => {}
            }
        });
        let typed = self.title.as_ref().map_or(h.title.as_str(), Draft::text);
        let clipped = (typed.len() > MAX_TITLE).then(|| model::clip(typed, MAX_TITLE)).filter(|text| !text.trim().is_empty());
        if let Some(clipped) = clipped
            && button(ui, Button::new("playlist-title-cut", "Shorten it", "Cuts the title to what the file has room for"))
        {
            self.title = None;
            edit(cx, title(clipped));
        }

        let tip = Tip::new("Description", "What players read under it in the lobby");
        let mut words = h.description.clone();
        let mut changed = false;
        property("playlist-description", tip).show(ui, |w, _| {
            changed = area(ui, "playlist-description", tip, &mut words, [w, DESCRIPTION_ROWS as f32 * size::ROW]);
            field::note(ui, &format!("{}/{MAX_DESCRIPTION}", words.len()));
        });
        let cut = Button::new("playlist-description-cut", "Shorten it", "Cuts the description to what the file has room for");
        if h.description.len() > MAX_DESCRIPTION && button(ui, cut) {
            (words, changed) = (model::clip(&words, MAX_DESCRIPTION), true);
        }
        if changed {
            // The game shows it on one line, wrapped to its box.
            let words = words.replace('\n', " ");
            writing.write(cx.app, "description", |h| h.description = words);
        }

        let tip = Tip::new("Kind", "Whether it is played in teams, and for a rank. Its maps and words stay");
        let mut to = None;
        property("playlist-kind", tip).show(ui, |w, _| {
            Combo::new("playlist-kind", tip, players::sort(h), w).list(ui, || {
                for t in defaults::templates() {
                    let mut made = h.clone();
                    model::create_playlist(&mut made, t.playlist_id);
                    let does = format!("{}, {}", players::sort(&made), players::of(&made).map(|p| p.words()).unwrap_or_default());
                    let id = format!("playlist-as-{}", t.playlist_id);
                    if MenuRow::new(&id, &format!("As {}", t.title)).does(&does).check(h.template == Some(t.playlist_id)).show(ui) {
                        to = Some(t.playlist_id);
                    }
                }
            });
        });
        if let Some(template) = to {
            edit(cx, PlaylistEdit::Kind { playlist: h.index, template });
        }
    }

    fn players(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, writing: &mut Writing) {
        let ui = cx.ui;
        if !opens(ui, "playlist-players", "Players", "", &mut self.players) {
            return;
        }
        let Some(now) = players::of(h) else { return };
        let ranked = HopperType::from_raw(h.hopper_type) == Some(HopperType::RankedTeams);
        let least = if ranked { 2 } else { 1 };
        // A number that would not fit the others takes them with it, so
        // whatever is dragged is a size the game takes.
        let to = match now {
            Players::Alone { fewest, most } => {
                let tip = Tip::new("Fewest", "How few a match starts with");
                let low = count(ui, "playlist-fewest", tip, fewest, [least, MOST]);
                let tip = Tip::new("Most", "How many a match holds, 16 at most");
                let high = count(ui, "playlist-most", tip, most, [least, MOST]);
                match (low, high) {
                    (Some(fewest), _) => Some(Players::Alone { fewest, most: most.max(fewest) }),
                    (_, Some(most)) => Some(Players::Alone { fewest: fewest.min(most), most }),
                    _ => None,
                }
            }
            Players::Teams { teams, fewest, most } => {
                let sides = count(ui, "playlist-teams", Tip::new("Teams", "How many teams a match has"), teams, [2, MOST / least]);
                let room = [least, MOST / teams.max(1)];
                let tip = Tip::new("Fewest per team", "How few in a team a match starts with");
                let low = count(ui, "playlist-fewest", tip, fewest, room);
                let tip = Tip::new("Most per team", "How many a team holds. A match holds 16 players");
                let high = count(ui, "playlist-most", tip, most, room);
                match (sides, low, high) {
                    (Some(teams), ..) => {
                        let most = most.min(MOST / teams.max(1));
                        Some(Players::Teams { teams, fewest: fewest.min(most), most })
                    }
                    (_, Some(fewest), _) => Some(Players::Teams { teams, fewest, most: most.max(fewest) }),
                    (_, _, Some(most)) => Some(Players::Teams { teams, fewest: fewest.min(most), most }),
                    _ => None,
                }
            }
        };
        if let Some(to) = to {
            let mut refused = None;
            writing.write(cx.app, "players", |h| refused = players::set(h, to).err());
            if let Some(why) = refused {
                cx.app.error(why);
            }
        }
        let (fewest, most) = now.in_all();
        let all = if fewest == most { most.to_string() } else { format!("{fewest} to {most}") };
        words_in(ui, &format!("{all} players a match."));
    }

    /// The playlists Halo 2 had over the years, to fill this one from.
    fn old(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let ui = cx.ui;
        if !opens(ui, "playlist-old", "Use an old playlist", "", &mut self.old) {
            return;
        }
        if let Some(why) = cx.app.hoppers.catalog_note() {
            words_in(ui, &why);
        }
        let labels: Vec<String> = PRESETS.iter().map(|p| format!("{}, {}", p.label, p.era)).collect();
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        let on = cx.app.hopper_preset.filter(|n| *n < PRESETS.len());
        let shown = on.map_or("Pick one", |n| options[n]);
        let tip = Tip::new("Playlist", "One Halo 2 had, with the maps and game types it was played on");
        property("playlist-old-pick", tip).show(ui, |w, _| {
            if let Some(n) = Combo::new("playlist-old-pick", tip, shown, w).choose(ui, &options, on.unwrap_or(options.len())) {
                cx.app.hopper_preset = Some(n);
            }
        });
        let Some(preset) = on.map(|n| &PRESETS[n]) else { return };
        let Some(baseline) = cx.app.hoppers.baseline() else { return };
        let found = presets::resolve(preset, cx.app.hoppers.catalog(), baseline);
        words_in(ui, &format!("{}: {}", found.title, found.description));
        if let Some(why) = preset.uncertain {
            words_in(ui, &format!("From memory: {why}."));
        }
        let plays: Vec<&str> = found.games.iter().filter(|g| g.missing.is_none()).map(|g| g.label.as_str()).collect();
        if !plays.is_empty() {
            words_in(ui, &plays.join(", "));
        }
        if let Some(words) = gone(&found.games) {
            words_in(ui, &words);
        }
        let n = found.records.len();
        let fill = format!("Fill it with {n} {}", if n == 1 { "map" } else { "maps" });
        let off = (n == 0).then_some("None of its games can be used here");
        let fill = Button::new("playlist-fill", &fill, "Its words, its sizes and its maps take the place of these");
        if button(ui, fill.off(off)) {
            match cx.app.playlist_preset(h.index, preset.key) {
                Ok(filled) => {
                    edit(cx, filled);
                    cx.app.hopper_preset = None;
                }
                Err(why) => cx.app.error(why),
            }
        }
    }

    /// The game types there are to pick, and more from a file.
    fn games(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let count = cx.app.hoppers.variant_choices().map_or(0, |c| c.offered().count());
        if !opens(ui, "playlist-games", "Game types", &count.to_string(), &mut self.games) {
            return;
        }
        words_in(ui, own::GAMES);
        let notes = cx.app.hoppers.variant_choices().map(|c| c.notes.clone()).unwrap_or_default();
        if !notes.is_empty() {
            layout::column(ui, |column| {
                column.inset(Pad::sides(space::EDGE, 0.0), |column| {
                    column.gap(space::ICON);
                    for why in &notes {
                        column.put(|width| feedback::explain(ui, Level::Warning, why, width));
                    }
                });
            });
        }
        let no_dialogs = (!cx.studio.dialogs).then_some("File pickers open in the window only");
        let load = Button::new("playlist-load", "Add one from a file\u{2026}", "Reads a .h2variant, to pick it for a map");
        if button(ui, load.icon(Icon::FolderOpen).off(no_dialogs)) {
            own::add_game(cx);
        }
        let again = Button::new("playlist-again", "Read them again", own::AGAIN);
        if button(ui, again.icon(Icon::Refresh).tone(Tone::Plain)) {
            cx.actions.push(Action::RefreshPickerVariants);
        }
    }
}

/// The games of an old playlist that can't be used here, and why: the
/// reason once when they share it.
fn gone(games: &[ResolvedGame]) -> Option<String> {
    let gone: Vec<(&str, &str)> = games.iter().filter_map(|g| Some((g.label.as_str(), g.missing.as_deref()?))).collect();
    let (_, first) = *gone.first()?;
    let count = if gone.len() == 1 { "1 of its games".to_owned() } else { format!("{} of its games", gone.len()) };
    if gone.iter().all(|(_, why)| *why == first) {
        return Some(format!("{count} can't be used here: {first}."));
    }
    let each: Vec<String> = gone.iter().map(|(label, why)| format!("{label} ({why})")).collect();
    Some(format!("{count} can't be used here: {}.", each.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_games_share_is_said_once() {
        let game = |label: &str, why: Option<&str>| ResolvedGame { label: label.into(), record: None, missing: why.map(str::to_owned) };
        assert_eq!(gone(&[game("A", None)]), None);
        assert_eq!(gone(&[game("A", Some("no disc")), game("B", None)]).unwrap(), "1 of its games can't be used here: no disc.");
        assert_eq!(gone(&[game("A", Some("no disc")), game("B", Some("no disc"))]).unwrap(), "2 of its games can't be used here: no disc.");
        let said = gone(&[game("A", Some("no disc")), game("B", Some("no map"))]).unwrap();
        assert_eq!(said, "2 of its games can't be used here: A (no disc), B (no map).");
    }
}
