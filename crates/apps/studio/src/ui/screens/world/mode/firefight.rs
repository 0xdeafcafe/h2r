//! Firefight on a level: where squads land and what is defended, the crates,
//! the waves round by round, and what the whole set goes by.

use dear_imgui_rs::Ui;
use firefight::{Arrival, Drop, Skull};
use forge_doc::waves::{CLASSES, Problem};
use scenario_edit::{BlockKind, LabelKind};
use serde_json::{Value, json};

use super::land::{add, whole};
use super::{Head, capital, head, land, many, send};
use crate::app::game_setup::firefight::{self as ff, FirefightEdit, FirefightTool, Supply, SupplyKind};
use crate::app::game_setup::{MapMode, Saved, SetupAction};
use crate::app::Action;
use crate::ui::kit::button::{Button, Flag, flags};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;
use crate::viewport::placing::next_team_phase;

/// How a squad comes, in the order of `Arrival::ALL`.
const ARRIVALS: [&str; 6] = ["As its side does", "On foot", "Its side's ship", "Drop pod", "Phantom", "Pelican"];
/// The parts of the ground a squad may be sent to, and what they are called.
const ROLES: [(&str, &str); 3] = [("line", "The front line"), ("flank", "The flank"), ("heavy", "Where the heavy ones go")];
const TICKS: u32 = 30;

pub(super) struct Firefight {
    /// Places, crates, waves and rules.
    open: [bool; 4],
    /// The waves that are folded.
    folded: Vec<usize>,
    /// The squad whose numbers show: its wave, and which of it.
    squad: Option<(usize, usize)>,
}

impl Default for Firefight {
    fn default() -> Self {
        Self { open: [true; 4], folded: Vec::new(), squad: None }
    }
}

fn edit(actions: &mut Vec<Action>, asked: FirefightEdit) {
    send(actions, SetupAction::Firefight(asked));
}

fn arrival(a: Arrival) -> &'static str {
    ARRIVALS[a.number() as usize]
}

/// Where a squad may land: what each is called, and as an edit spells it.
fn landings(drops: usize) -> Vec<(String, Value)> {
    let mut all = vec![("The edge of the level".to_owned(), json!("edge"))];
    all.extend((0..drops.max(1)).map(|z| (format!("Drop {}", z + 1), json!({"prefer_zone": z}))));
    all.extend(ROLES.map(|(word, name)| (name.to_owned(), json!({"role": word}))));
    all
}

fn landing(all: &[(String, Value)], drop: &Drop) -> usize {
    let now = serde_json::to_value(drop).unwrap_or_default();
    all.iter().position(|(_, v)| *v == now).unwrap_or(all.len())
}

/// Skulls to tick. The other set of them.
fn skulls(ui: &Ui, id: &str, tip: Tip<'_>, on: &[Skull]) -> Option<Vec<Skull>> {
    let names: Vec<String> = ff::SKULLS.iter().map(|s| capital(&ff::skull_word(*s).replace('_', " "))).collect();
    let list: Vec<Flag<'_>> = names.iter().enumerate().map(|(n, name)| Flag { bit: 1 << n, name, does: "A skull that changes how the enemy fights" }).collect();
    let mut bits = ff::SKULLS.iter().enumerate().filter(|(_, s)| on.contains(s)).fold(0, |bits, (n, _)| bits | 1 << n);
    let mut changed = false;
    land::property(ui, id, tip, None, |w| changed = flags(ui, id, &mut bits, None, &list, w, None, None));
    // The order they were turned on in is the order they arrive in.
    let mut next: Vec<Skull> = on.iter().copied().filter(|s| ff::SKULLS.iter().position(|k| k == s).is_some_and(|n| bits & 1 << n != 0)).collect();
    next.extend(ff::SKULLS.iter().enumerate().filter(|(n, s)| bits & 1 << n != 0 && !on.contains(s)).map(|(_, s)| *s));
    changed.then_some(next)
}

impl Firefight {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, ready: &mut bool) {
        let ui = cx.ui;
        cx.app.firefight_tool();
        let places = ff::places(&cx.app.session);
        let problems = cx.app.firefight_problems();
        let checks = cx.app.firefight_checklist();
        let dirty = cx.app.firefight_dirty();
        let drops = places.iter().filter(|p| p.1 == LabelKind::Drop).count();
        let tool = cx.app.game_setup.firefight.clone();
        let top = Head {
            mode: MapMode::Firefight,
            what: Saved::Firefight,
            refusal: (drops == 0).then(|| "Put a drop down first: squads need somewhere to land".to_owned()),
            dirty,
            source: tool.source.clone(),
            checks,
            marks: tool.overlay,
        };
        if let Some(on) = head(cx, ready, &top) {
            edit(cx.actions, FirefightEdit::Overlay(on));
        }
        form::band(ui, "ff-places", "Places", &places.len().to_string(), &mut self.open[0]);
        if self.open[0] {
            places_of(cx, &tool, &places);
        }
        form::band(ui, "ff-crates", "Crates", &tool.supplies.len().to_string(), &mut self.open[1]);
        if self.open[1] {
            crates(cx, &tool);
        }
        form::band(ui, "ff-waves", "Waves", &many(tool.waves.rounds.len(), "round"), &mut self.open[2]);
        if self.open[2] {
            self.waves(cx, &tool, &problems, drops);
        }
        form::band(ui, "ff-rules", "The whole set", "", &mut self.open[3]);
        if self.open[3] {
            rules(cx, &tool);
        }
    }

    fn waves(&mut self, cx: &mut Cx<'_, '_>, tool: &FirefightTool, problems: &[Problem], drops: usize) {
        let ui = cx.ui;
        for p in problems {
            let words = p.sentence(&tool.waves);
            let id = format!("ff-problem-{}-{}-{}", p.round, p.wave, p.squad);
            if Row::new(&id, &words).list().icon(Icon::Warning).does(&words).show(ui).clicked {
                edit(cx.actions, FirefightEdit::Round(usize::from(p.round).saturating_sub(1)));
                self.squad = Some((usize::from(p.wave).saturating_sub(1), usize::from(p.squad).saturating_sub(1)));
                self.folded.clear();
            }
        }
        let rounds: Vec<String> = (1..=tool.waves.rounds.len()).map(|r| format!("Round {r}")).collect();
        let names: Vec<&str> = rounds.iter().map(String::as_str).collect();
        if let Some(n) = land::one_of(ui, "ff-round", Tip::new("Round", "The round whose waves are under it"), &names, tool.round) {
            edit(cx.actions, FirefightEdit::Round(n));
            self.squad = None;
        }
        land::acts(ui, |w| {
            let half = land::half(w);
            if Button::new("ff-round-add", "Add a round", "Puts one like the last after it").width(half).show(ui) {
                edit(cx.actions, FirefightEdit::AddRound);
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            let only = (rounds.len() < 2).then_some("A set has at least one round");
            if Button::new("ff-round-rm", "Remove it", "Takes this round out of the set").width(half).off(only).show(ui) {
                edit(cx.actions, FirefightEdit::RemoveRound(tool.round));
                self.squad = None;
            }
        });
        let Some(round) = tool.waves.rounds.get(tool.round) else { return };
        let r = tool.round;
        if let Some(on) = skulls(ui, "ff-round-skull", Tip::new("Skulls", "Those this round turns on. They stay on after it"), &round.skulls_on) {
            edit(cx.actions, FirefightEdit::RoundSkulls { round: r, skulls: on });
        }
        if !round.allies.is_empty() {
            land::say(ui, Level::Info, &format!("{} of the players' own side comes with the round", many(round.allies.len(), "squad")));
        }
        for (w, wave) in round.waves.iter().enumerate() {
            let open = !self.folded.contains(&w);
            let name = format!("Wave {}", w + 1);
            let note = if wave.boss { format!("{}, the boss", many(wave.squads.len(), "squad")) } else { many(wave.squads.len(), "squad") };
            let id = format!("ff-wave-{w}");
            let row = Row::new(&id, &name).icon(Icon::Squad).note(&note).tree(0, Some(open)).does("The squads that come together");
            let hit = row.trail(Icon::Add, "Add a squad", "Puts one like the last in this wave").show(ui);
            if hit.trail {
                edit(cx.actions, FirefightEdit::Squad { round: r, wave: w, squad: None, set: json!({}) });
                self.folded.retain(|f| *f != w);
                self.squad = Some((w, wave.squads.len()));
            } else if hit.fold.is_some() || hit.clicked {
                if open { self.folded.push(w) } else { self.folded.retain(|f| *f != w) }
            }
            if !open {
                continue;
            }
            let tip = Tip::new("Wait", "How long after the wave before it this one comes");
            if let Some(gap) = whole(ui, &format!("ff-{w}-gap"), tip, wave.gap_ticks / TICKS, [0, 300], "s") {
                edit(cx.actions, FirefightEdit::WaveGap { round: r, wave: w, gap_ticks: gap * TICKS });
            }
            for (s, squad) in wave.squads.iter().enumerate() {
                let at = [r + 1, w + 1, s + 1];
                let wrong = problems.iter().find(|p| [p.round, p.wave, p.squad].map(usize::from) == at).map(|p| p.sentence(&tool.waves));
                self.squad(cx, [r, w, s], squad, wrong.as_deref(), drops);
            }
        }
    }

    /// One squad, and while it is picked what may be changed of it.
    fn squad(&mut self, cx: &mut Cx<'_, '_>, [r, w, s]: [usize; 3], squad: &firefight::SquadSpec, wrong: Option<&str>, drops: usize) {
        let ui = cx.ui;
        let picked = self.squad == Some((w, s));
        let to = landings(drops);
        let at = landing(&to, &squad.drop);
        let c = squad.count;
        let note = format!("{} each, {} at most", c.per_player, c.max);
        let does = wrong.map_or_else(|| format!("{}, {}", arrival(squad.arrival), to.get(at).map_or("", |t| &t.0).to_lowercase()), str::to_owned);
        let id = format!("ff-{w}-{s}");
        let name = capital(&squad.class);
        let icon = if wrong.is_some() { Icon::Warning } else { Icon::Players };
        let row = Row::new(&id, &name).icon(icon).note(&note).tree(1, None).selected(picked, cx.focused).does(&does);
        let hit = row.trail_on_hover(Icon::Delete, "Remove", "Takes this squad out of the wave").show(ui);
        if hit.trail {
            edit(cx.actions, FirefightEdit::RemoveSquad { round: r, wave: w, squad: s });
            self.squad = None;
            return;
        }
        if hit.clicked {
            self.squad = (!picked).then_some((w, s));
        }
        if !picked {
            return;
        }
        if let Some(why) = wrong {
            land::say(ui, Level::Warning, why);
        }
        let mut set = |v: Value| edit(cx.actions, FirefightEdit::Squad { round: r, wave: w, squad: Some(s), set: v });
        let classes = CLASSES.map(capital);
        let names = classes.each_ref().map(String::as_str);
        let on = CLASSES.iter().position(|c| *c == squad.class).unwrap_or(CLASSES.len());
        if let Some(n) = land::one_of(ui, "ff-class", Tip::new("Who", "What they are"), &names, on) {
            set(json!({"class": CLASSES[n]}));
        }
        if let Some(n) = land::one_of(ui, "ff-arrival", Tip::new("Comes", "How they get to the level"), &ARRIVALS, squad.arrival.number() as usize) {
            set(json!({"arrival": Arrival::ALL[n].word()}));
        }
        let names: Vec<&str> = to.iter().map(|t| t.0.as_str()).collect();
        if let Some(n) = land::one_of(ui, "ff-drop", Tip::new("Lands at", "Where they are put down. One the players can see is passed over"), &names, at) {
            set(json!({"drop": to[n].1}));
        }
        if let Some(n) = whole(ui, "ff-per", Tip::new("For each player", "How many come for every player in the game"), u32::from(c.per_player), [0, 8], "") {
            set(json!({"count": {"per_player": n, "min": c.min, "max": c.max}}));
        }
        if let Some(n) = whole(ui, "ff-max", Tip::new("At most", "However many play, no more than this come"), u32::from(c.max), [1, 20], "") {
            set(json!({"count": {"per_player": c.per_player, "min": u32::from(c.min).min(n), "max": n}}));
        }
        if let Some(n) = whole(ui, "ff-tier", Tip::new("Weapons", "0 is what they start with, 3 the heaviest they have"), u32::from(squad.weapon_tier), [0, 3], "") {
            set(json!({"weapon_tier": n}));
        }
    }
}

/// The places squads land, the points that are defended, and cover.
fn places_of(cx: &mut Cx<'_, '_>, tool: &FirefightTool, places: &[(usize, LabelKind, [f32; 3], f32, u8)]) {
    let ui = cx.ui;
    let at = cx.app.session.camera().target;
    let kinds = [
        (LabelKind::Drop, "ff-place-drop", "Drop", "Where a wave's squads land. It goes where the camera looks"),
        (LabelKind::Base, "ff-place-base", "Defend point", "Where the players start and what they hold. It goes where the camera looks"),
        (LabelKind::Cover, "ff-place-cover", "Cover", "Where the enemy takes cover. It goes where the camera looks"),
    ];
    let names: Vec<String> = kinds.iter().map(|k| k.2.to_owned()).collect();
    if let Some(n) = add(ui, "ff-place", Tip::new("Add", "Puts a place where the camera looks"), "A place", &names, "") {
        let kind = kinds[n].0;
        let team = match kind {
            LabelKind::Base => cx.app.session.scenario().map_or(0, |s| next_team_phase(s, LabelKind::Base).0),
            _ => 0,
        };
        cx.actions.push(Action::PlaceLabelAt { kind, at, facing: 0.0, team, phase: 0 });
    }
    if places.is_empty() {
        land::say(ui, Level::Info, "None yet. Look at where one should be, and add it");
        return;
    }
    let selected = cx.app.session.selected();
    let mut drop = 0;
    for &(flag, kind, _, _, team) in places {
        let (name, note, icon) = match kind {
            LabelKind::Drop => {
                drop += 1;
                let ways: Vec<&str> = ff::arrivals_at(&tool.waves, drop - 1).into_iter().map(arrival).collect();
                (format!("Drop {drop}"), if ways.is_empty() { "Any squad".to_owned() } else { ways.join(", ") }, Icon::Down)
            }
            LabelKind::Base => {
                let side = if team == 0 { "Red" } else { "Blue" };
                ("Defend point".to_owned(), if team == tool.home { format!("{side}, home") } else { side.to_owned() }, Icon::Flag)
            }
            _ => ("Cover".to_owned(), String::new(), Icon::Building),
        };
        let id = format!("ff-place-{flag}");
        let it = Some((BlockKind::NetgameFlags, flag));
        let row = Row::new(&id, &name).list().icon(icon).note(&note).selected(selected == it, cx.focused).does("Picks it in the picture. Twice goes to it");
        let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes this place out of the level").show(ui);
        if hit.trail {
            cx.actions.extend([Action::Select(it), Action::Delete]);
        } else if hit.opened {
            cx.actions.extend([Action::Select(it), Action::FocusSelected]);
        } else if hit.clicked {
            cx.actions.push(Action::Select(it));
        }
    }
    land::say(ui, Level::Info, "Whether a pod or a ship can reach a drop is found when the level is built for the game");
}

fn crates(cx: &mut Cx<'_, '_>, tool: &FirefightTool) {
    let ui = cx.ui;
    let items = ff::item_collections(cx.app);
    let at = cx.app.session.camera().target;
    let short = |path: &str| path.rsplit('\\').next().unwrap_or(path).replace('_', " ");
    if items.is_empty() {
        land::say(ui, Level::Info, "The level has no items for a crate to hold");
    } else {
        let on = tool.item.as_ref().and_then(|i| items.iter().position(|x| x == i)).unwrap_or(0);
        let names: Vec<String> = items.iter().map(|i| short(i)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        if let Some(n) = land::one_of(ui, "ff-item", Tip::new("Holds", "What the next crate gives"), &names, on) {
            edit(cx.actions, FirefightEdit::Item(items[n].clone()));
        }
        land::acts(ui, |w| {
            let half = land::half(w);
            for (kind, id, words, does) in [
                (SupplyKind::Weapon, "ff-crate-weapon", "Weapon crate", "Puts a crate of weapons where the camera looks"),
                (SupplyKind::Ammo, "ff-crate-ammo", "Ammo crate", "Puts a crate of ammunition where the camera looks"),
            ] {
                if kind == SupplyKind::Ammo {
                    ui.same_line_with_spacing(0.0, space::WORD);
                }
                if Button::new(id, words, does).width(half).show(ui) {
                    edit(cx.actions, FirefightEdit::AddSupply(Supply { kind, item: items[on].clone(), at, facing: 0.0 }));
                }
            }
        });
    }
    for (i, s) in tool.supplies.iter().enumerate() {
        let on = tool.selected == Some(i);
        let id = format!("ff-crate-{i}");
        let name = capital(&short(&s.item));
        let row = Row::new(&id, &name).list().icon(Icon::Crate).note(s.kind.label()).selected(on, cx.focused).does("Picks this crate");
        let hit = row.trail_on_hover(Icon::Delete, "Delete", "Takes this crate out").show(ui);
        if hit.trail {
            edit(cx.actions, FirefightEdit::RemoveSupply(i));
        } else if hit.clicked {
            edit(cx.actions, FirefightEdit::SelectSupply(Some(i)));
        }
        if on {
            land::acts(ui, |w| {
                if Button::new("ff-crate-move", "Bring it here", "Moves it to where the camera looks").width(land::half(w)).show(ui) {
                    edit(cx.actions, FirefightEdit::MoveSupply { index: i, at, facing: None });
                }
            });
        }
    }
}

fn rules(cx: &mut Cx<'_, '_>, tool: &FirefightTool) {
    let ui = cx.ui;
    let set = &tool.waves.set;
    if let Some(n) = land::one_of(ui, "ff-home", Tip::new("Players are", "The team whose defend points the players hold"), &["Red", "Blue"], usize::from(tool.home)) {
        edit(cx.actions, FirefightEdit::Home(n as u8));
    }
    let lives = &tool.waves.lives;
    if let Some(n) = whole(ui, "ff-pool", Tip::new("Lives", "How many the players start with"), u32::from(lives.pool_start), [0, 99], "") {
        edit(cx.actions, FirefightEdit::Lives { pool_start: Some(n as u16), per_round_bonus: None });
    }
    if let Some(n) = whole(ui, "ff-bonus", Tip::new("Back each round", "How many they get back when a round ends"), u32::from(lives.per_round_bonus), [0, 20], "") {
        edit(cx.actions, FirefightEdit::Lives { pool_start: None, per_round_bonus: Some(n as u16) });
    }
    let mut endless = set.endless;
    let does = "The set starts again until the players are out. It needs one team and three rounds";
    if land::tick(ui, "ff-endless", "Then", "Again, without end", does, &mut endless) {
        edit(cx.actions, FirefightEdit::SetRules { endless: Some(endless), scale: None });
    }
    if set.endless {
        let tip = Tip::new("Grows by", "How many more come with every set that is played");
        if let Some(n) = whole(ui, "ff-scale", tip, u32::from(set.scale) / 10, [0, 50], "%") {
            edit(cx.actions, FirefightEdit::SetRules { endless: None, scale: Some((n * 10) as u16) });
        }
        if let Some(on) = skulls(ui, "ff-set-skull", Tip::new("Later skulls", "Those that come with the second, third and fourth set"), &set.skulls) {
            edit(cx.actions, FirefightEdit::SetSkulls(on));
        }
    }
    land::acts(ui, |w| {
        if Button::new("ff-reset", "Start over", "Puts the waves back to Holdout, the first set there is").width(land::half(w)).show(ui) {
            edit(cx.actions, FirefightEdit::ResetWaves);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_squad_lands_where_its_words_say() {
        let all = landings(2);
        let names: Vec<&str> = all.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(names[..3], ["The edge of the level", "Drop 1", "Drop 2"]);
        assert_eq!(all.len(), 6);
        assert_eq!(landing(&all, &Drop::Edge), 0);
        assert_eq!(landing(&all, &Drop::PreferZone(1)), 2);
        assert_eq!(landing(&all, &Drop::PreferZone(7)), all.len(), "a drop the level lacks is none of them");
        for (name, v) in &all {
            let drop: Drop = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(all[landing(&all, &drop)].0, *name);
        }
    }

    #[test]
    fn every_way_to_come_has_words() {
        for (n, a) in Arrival::ALL.into_iter().enumerate() {
            assert_eq!(arrival(a), ARRIVALS[n]);
        }
    }
}
