//! The events of the open level (docs/apps/studio/events.md): what is
//! picked, the edits and their undo, and trying one in the paired game. The
//! Event tool, the Events pane and `events.*` share it.
//!
//! The events are a block of the open game type script
//! ([`crate::app::rules_edit::RulesEditor`]), and nothing else holds them:
//! the list is read from the text and an edit writes the text, so the list
//! and the script never say two things. An edit the script cannot hold is
//! refused with the reason, and changes nothing.
use std::collections::BTreeMap;
use std::sync::Arc;

use ::rules::events::{
    self as doc, Action as Does, Condition, Event, EventList, Finding, Known, Repeat, Thing, Ticks, Trigger, check, read, write,
};
use agent_proto::rules::ReloadMode;
use scenario_edit::NameKind;
use scenario_edit::encounters::Skill;
use scenario_edit::event_names::LevelNames;

use super::encounters::Refusal;
use super::rules_edit::{ReloadState, Replacement};
use super::shell::Doc;
use super::App;

pub mod make;
pub mod words;

/// The most steps kept.
const STEPS: usize = 200;

/// Why no cinematic can be played.
pub const NO_CINEMATIC: &str = "The level has no cinematic a script can play and end";

/// What the Events pane shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventsView {
    #[default]
    List,
    Script,
}

/// Whether the open script gives a list of events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    /// No script is open.
    #[default]
    NoScript,
    /// The script plays a built-in game (its `uses`), and holds no events.
    BuiltIn(String),
    /// The events in the script have a line the list has no row for.
    Unread,
    Ready,
}

impl Reading {
    pub const fn word(&self) -> &'static str {
        match self {
            Reading::NoScript => "no_script",
            Reading::BuiltIn(_) => "built_in",
            Reading::Unread => "unread",
            Reading::Ready => "ready",
        }
    }

    /// Why no event can be made, and what to do about it.
    pub fn why(&self) -> Option<String> {
        Some(match self {
            Reading::Ready => return None,
            Reading::NoScript => "No game type script is open, and events are part of one. Start a script".into(),
            Reading::BuiltIn(game) => {
                format!("This script plays the built-in game {game}, which holds no events. Start a script")
            }
            Reading::Unread => "The events in the script were changed in a way the list cannot show. \
                                Fix the lines the problems name"
                .into(),
        })
    }
}

/// What the level has for an event to name.
#[derive(Clone, Debug, Default)]
pub struct Level {
    pub names: LevelNames,
    /// The tags of its music and its sounds, by path.
    pub music: Vec<String>,
    pub sounds: Vec<String>,
    /// Its scripts that play a cinematic and have one that ends it.
    pub cinematics: Vec<String>,
}

/// The events as the script has them, and what is wrong with them.
#[derive(Clone, Debug, Default)]
pub struct EventsNow {
    pub reading: Reading,
    pub list: EventList,
    /// The script without its events.
    base: String,
    things: BTreeMap<String, Thing>,
    pub findings: Vec<Finding>,
    pub level: Arc<Level>,
}

impl EventsNow {
    /// What is wrong with event `i`.
    pub fn problems(&self, i: usize) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |f| f.event == Some(i))
    }

    fn written(&self, list: &EventList) -> Result<String, Vec<Finding>> {
        let known = Known { level: &self.level.names, script: &self.things, list: &self.list };
        write(&self.base, list, &known).map(|w| w.source)
    }
}

/// What a reading was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    /// The map, and how many tags it has.
    level: (u64, usize),
    /// Whether its scripts were read, which name its cinematics.
    scripts: bool,
    placed: u64,
    text: Option<String>,
    /// Whether the findings are for this text. A drag leaves them until it
    /// ends.
    checked: bool,
}

/// One edit, for Undo.
#[derive(Clone, Debug)]
struct Step {
    serial: u64,
    label: &'static str,
    /// The script before and after it.
    before: String,
    after: String,
    /// The event picked before and after it.
    picked: (Option<usize>, Option<usize>),
}

/// The event last sent to the game to be tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tried {
    pub name: String,
    /// The hash of the script sent.
    hash: String,
    /// What sets it off, when it does not go by itself.
    pub waits: Option<String>,
}

#[derive(Default)]
pub struct EventsTool {
    pub selected: Option<usize>,
    /// The Do row picked in the selected event.
    pub action: Option<usize>,
    /// What a press on a thing of the level puts into the event.
    pub put: make::Put,
    pub view: EventsView,
    /// The skill the squads are counted at.
    pub skill: Skill,
    pub search: String,
    /// Why the last edit was refused, until one is taken.
    pub refused: Option<String>,
    cache: Option<(Key, Arc<EventsNow>)>,
    /// The events of the script as it was last saved, and that text.
    saved: Option<(String, Arc<EventList>)>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    /// The step a drag goes on in.
    gesture: Option<u64>,
    /// The map the picks and the steps are for.
    world: Option<u64>,
    tried: Option<Tried>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EventAction {
    /// A script for the level's events, in place of the open one.
    Start,
    Select(Option<usize>),
    /// Pick a Do row of the selected event.
    Pick(Option<usize>),
    /// What a press on a thing of the level puts into the event.
    Aim(make::Put),
    /// Put the selected thing of the level into the picked event, or into a
    /// new one. An area with no name is given one.
    Here,
    /// The same with one of the level's squads, by its place in the
    /// scenario.
    Squad(usize),
    /// A new event after the picked one: this one, or one that is ready to
    /// be told what to do, by this name or the next free one.
    Add { name: Option<String>, event: Option<Box<Event>> },
    /// An event as it should be. A new name is taken by the events that ask
    /// about it.
    Set { event: usize, to: Box<Event> },
    /// One frame of a drag, which is one step with the rest of it.
    Gesture { event: usize, to: Box<Event> },
    EndGesture,
    Duplicate(usize),
    Remove(usize),
    /// `to` is its place once it is moved.
    Move { from: usize, to: usize },
    View(EventsView),
    /// Count the level's squads as they come out at this skill.
    Skill(Skill),
    /// Send the game the script with this event alone, which goes a second
    /// into the round.
    Try(usize),
    /// Send the game the whole script again.
    PutBack,
}

fn no_event(i: usize) -> Refusal {
    Refusal::Params(format!("there is no event {i}"))
}

fn said(findings: &[Finding]) -> Refusal {
    Refusal::Refused(findings.first().map_or_else(|| "the script does not hold it".into(), ToString::to_string))
}

/// The built-in game a script plays.
fn plays(base: &str) -> Option<&str> {
    base.lines().find_map(|l| l.trim().strip_prefix("uses ")).map(str::trim)
}

/// `names` once each, in order.
fn sorted(names: impl Iterator<Item = String>) -> Vec<String> {
    let set: std::collections::BTreeSet<String> = names.collect();
    set.into_iter().collect()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn events_key(&self) -> Key {
        Key {
            level: (self.session.world_rev(), self.tags.tags().len()),
            scripts: self.scripts.for_rev.is_some(),
            placed: self.session.placement_rev(),
            text: self.rules.opened.then(|| self.rules.text.clone()),
            checked: self.events.gesture.is_none(),
        }
    }

    /// The events as they are, read again when the script or the level's
    /// placements changed.
    pub fn events_now(&mut self) -> Arc<EventsNow> {
        if self.events.world != Some(self.session.world_rev()) {
            let (view, skill, tried) = (self.events.view, self.events.skill, self.events.tried.take());
            self.events = EventsTool { world: Some(self.session.world_rev()), view, skill, tried, ..EventsTool::default() };
        }
        self.sync_tags();
        self.sync_scripts();
        let key = self.events_key();
        let old = self.events.cache.take();
        let level = match &old {
            Some((k, now)) if (k.level, k.scripts, k.placed) == (key.level, key.scripts, key.placed) => now.level.clone(),
            // An object that is dragged about keeps the names there are.
            Some((k, now)) if (k.level, k.scripts) == (key.level, key.scripts) => {
                let names = self.session.scenario().map(LevelNames::of).unwrap_or_default();
                if names == now.level.names {
                    now.level.clone()
                } else {
                    Arc::new(Level { names, ..Level::clone(&now.level) })
                }
            }
            _ => Arc::new(self.events_level()),
        };
        if let Some((k, now)) = &old
            && Arc::ptr_eq(&level, &now.level)
            && k.text == key.text
            && (k.checked || !key.checked)
        {
            let now = now.clone();
            self.events.cache = Some((Key { checked: k.checked, ..key }, now.clone()));
            return now;
        }
        let mut now = EventsNow { level, ..EventsNow::default() };
        if let Some(text) = &key.text {
            match read(text) {
                Ok(script) => {
                    now.reading = match plays(&script.base) {
                        Some(game) => Reading::BuiltIn(game.to_owned()),
                        None => Reading::Ready,
                    };
                    now.findings = match old {
                        Some((_, old)) if !key.checked => old.findings.clone(),
                        _ if script.list.events.is_empty() => Vec::new(),
                        // The level alone, so a name it has lost is said.
                        _ => check(&script.base, &script.list, &now.level.names),
                    };
                    now.list = script.list;
                    now.base = script.base;
                    now.things = script.things;
                }
                Err(findings) => {
                    now.reading = Reading::Unread;
                    now.findings = findings;
                }
            }
        }
        let count = now.list.events.len();
        self.events.selected = self.events.selected.filter(|i| *i < count);
        let rows = self.events.selected.map_or(0, |i| now.list.events[i].actions.len());
        self.events.action = self.events.action.filter(|i| *i < rows);
        let now = Arc::new(now);
        self.events.cache = Some((key, now.clone()));
        now
    }

    fn events_level(&mut self) -> Level {
        let of_group = |group: &str| {
            let tags = self.tags.tags().iter().filter(|t| tags::defs::fourcc_text(t.group) == group);
            sorted(tags.map(|t| t.name.replace('\\', "/")))
        };
        let (music, sounds) = (of_group("lsnd"), of_group("snd!"));
        let cinematics = self.events_cinematics();
        Level { names: self.session.scenario().map(LevelNames::of).unwrap_or_default(), music, sounds, cinematics }
    }

    /// The level's cinematics a script can play and end.
    fn events_cinematics(&self) -> Vec<String> {
        match &self.scripts.state {
            Some(Ok(scripts)) => {
                let can = |name: &str| {
                    scripts.entries.iter().any(|e| e.kind == "static" && e.source.name.eq_ignore_ascii_case(name))
                };
                let plays = |name: &String| can(&::rules::show::cinematic_end(name));
                sorted(scripts.entries.iter().filter(|e| e.kind == "static").map(|e| e.source.name.clone()).filter(plays))
            }
            _ => Vec::new(),
        }
    }

    /// What the game was last sent to try, while it plays it.
    pub fn events_tried(&self) -> Option<&Tried> {
        let on = match &self.rules.reload {
            ReloadState::Sending(hash) => hash,
            ReloadState::Done(r) => &r.hash,
            ReloadState::Idle | ReloadState::Refused(_) => return None,
        };
        self.events.tried.as_ref().filter(|t| t.hash == *on)
    }

    pub(crate) fn run_event(&mut self, action: EventAction) {
        if let Err(r) = self.event_apply(action) {
            self.error(format!("Events: {}", r.message()));
        }
    }

    /// Run `action`. Answers the event it made, changed or picked.
    pub fn event_apply(&mut self, action: EventAction) -> Result<Option<usize>, Refusal> {
        let done = self.event_do(action);
        self.events.refused = done.as_ref().err().map(|r| r.message().to_owned());
        done
    }

    fn event_do(&mut self, action: EventAction) -> Result<Option<usize>, Refusal> {
        if self.session.scenario().is_none() {
            return Err(Refusal::Refused("open a level to make its events".into()));
        }
        if !matches!(action, EventAction::Gesture { .. }) {
            self.events.gesture = None;
        }
        let now = self.events_now();
        let there = |i: usize| now.list.events.get(i).ok_or_else(|| no_event(i));
        match action {
            EventAction::EndGesture => return Ok(self.events.selected),
            EventAction::View(view) => {
                self.events.view = view;
                self.event_in_script();
                return Ok(self.events.selected);
            }
            EventAction::Aim(put) => {
                self.events.put = put;
                return Ok(self.events.selected);
            }
            EventAction::Skill(skill) => {
                self.events.skill = skill;
                return Ok(self.events.selected);
            }
            EventAction::Start => return self.events_start(&now).map(|()| None),
            _ => {}
        }
        if let Some(why) = now.reading.why() {
            return Err(Refusal::Refused(why));
        }
        let mut list = now.list.clone();
        match action {
            EventAction::Select(i) => {
                i.map(there).transpose()?;
                if self.events.selected != i {
                    self.events.selected = i;
                    self.events.action = None;
                    self.event_in_script();
                }
                Ok(i)
            }
            EventAction::Pick(row) => {
                let picked = self.events.selected.ok_or_else(|| Refusal::Params("pick an event first".into()))?;
                if let Some(row) = row
                    && row >= there(picked)?.actions.len()
                {
                    return Err(Refusal::Params(format!("the event has no action {row}")));
                }
                self.events.action = row;
                Ok(Some(picked))
            }
            EventAction::Add { name, event } => {
                let name = name.unwrap_or_else(|| make::free_name("event_1", &list));
                let event = event.map_or_else(|| make::event(&name), |e| *e);
                let at = self.events.selected.map_or(list.events.len(), |i| i + 1);
                list.events.insert(at, event);
                self.event_write(&now, &list, "add event", Some(at), false)
            }
            EventAction::Set { event, to } => {
                there(event)?;
                set(&mut list, event, *to);
                self.event_write(&now, &list, "edit event", Some(event), false)
            }
            EventAction::Gesture { event, to } => {
                there(event)?;
                set(&mut list, event, *to);
                self.event_write(&now, &list, "edit event", Some(event), true)
            }
            EventAction::Here => self.event_here(),
            EventAction::Squad(i) => {
                let squad = self.session.encounters().and_then(|s| s.now.squads.get(i));
                let name = squad.ok_or_else(|| Refusal::Params(format!("there is no squad {i}")))?.name();
                self.event_takes(&name)
            }
            EventAction::Duplicate(i) => {
                let from = there(i)?;
                let copy = Event { name: make::free_name(&from.name, &list), ..from.clone() };
                list.events.insert(i + 1, copy);
                self.event_write(&now, &list, "duplicate event", Some(i + 1), false)
            }
            EventAction::Remove(i) => {
                there(i)?;
                list.events.remove(i);
                let left = list.events.len();
                let next = (left > 0).then(|| i.min(left.saturating_sub(1)));
                self.event_write(&now, &list, "remove event", next, false)
            }
            EventAction::Move { from, to } => {
                there(from)?;
                there(to)?;
                let event = list.events.remove(from);
                list.events.insert(to, event);
                self.event_write(&now, &list, "move event", Some(to), false)
            }
            EventAction::Try(i) => {
                there(i)?;
                self.event_try(&now, i)?;
                Ok(Some(i))
            }
            EventAction::PutBack => {
                self.events_paired()?;
                self.rules.queue_text(None, ReloadMode::Restart).map_err(Refusal::Refused)?;
                self.events.tried = None;
                Ok(self.events.selected)
            }
            EventAction::Start | EventAction::EndGesture | EventAction::View(_) | EventAction::Aim(_) | EventAction::Skill(_) => {
                unreachable!("done above")
            }
        }
    }

    /// While the script shows, it stands at the picked event's line. Each
    /// event of the block starts with one that names it.
    fn event_in_script(&mut self) {
        let Some(i) = self.events.selected.filter(|_| self.events.view == EventsView::Script) else { return };
        let mut at = 0;
        let mut starts = self.rules.text.split_inclusive('\n').filter_map(|line| {
            let from = at;
            at += line.len();
            line.trim_start().starts_with("// event ").then_some(from)
        });
        if let Some(from) = starts.nth(i) {
            self.rules.go(from);
        }
    }

    /// The level's squads the picked event uses, by their place in the
    /// scenario, with how many of each come out at [`EventsTool::skill`]. The
    /// Firefight kit's stand nowhere until they are placed, and a name that is
    /// no squad's is not one.
    pub fn event_squads(&mut self) -> Vec<(usize, String, i16)> {
        let now = self.events_now();
        let Some(event) = self.events.selected.and_then(|i| now.list.events.get(i)) else { return Vec::new() };
        let Some(state) = self.session.encounters().filter(|s| s.error.is_none()) else { return Vec::new() };
        let squads = &state.now.squads;
        let of = event.squads().into_iter().filter_map(|name| {
            let i = squads.iter().position(|s| s.name().eq_ignore_ascii_case(name))?;
            Some((i, squads[i].name(), squads[i].count(self.events.skill)))
        });
        of.collect()
    }

    fn event_here(&mut self) -> Result<Option<usize>, Refusal> {
        let refused = |why: &str| Refusal::Refused(why.to_owned());
        let volume = self.session.selected_volume();
        let picked = self.session.selected();
        let rows = self.session.scenario().map(|s| s.script_names()).unwrap_or_default();
        let named = rows.into_iter().find(|n| match (volume, n.kind) {
            (Some(i), NameKind::Volume) => n.index == i,
            (None, NameKind::Object) => n.of.is_some() && n.of == picked,
            _ => false,
        });
        let name = match (named, volume, picked) {
            (Some(row), ..) => row.name,
            (None, Some(i), _) => {
                let now = self.events_now();
                let of = self.events.selected.map_or("event", |i| now.list.events[i].name.as_str());
                let name = make::area_name(of, &now);
                self.session.name_volume(i, Some(&name)).map_err(Refusal::from)?;
                name
            }
            (None, None, Some(_)) => {
                return Err(refused("That has no name, and an event finds a thing by its name. Name it in Properties"));
            }
            (None, None, None) => return Err(refused("Press an area or a thing of the level")),
        };
        self.event_takes(&name)
    }

    /// The level's `name` goes into the picked event, or into a new one.
    fn event_takes(&mut self, name: &str) -> Result<Option<usize>, Refusal> {
        // An area may have been given its name just before.
        let now = self.events_now();
        let mut list = now.list.clone();
        let at = match self.events.selected {
            Some(i) => i,
            None => {
                let name = make::free_name("event_1", &list);
                list.events.push(make::event(&name));
                list.events.len() - 1
            }
        };
        let row = make::put(self.events.put, name, &mut list.events[at], self.events.action, &now)
            .map_err(Refusal::Refused)?;
        self.event_write(&now, &list, "edit event", Some(at), false)?;
        self.events.action = row;
        Ok(Some(at))
    }

    /// Event `i` as the script had it when it was last saved: the one of
    /// its name, or the one in its place when that name is gone.
    pub fn event_saved(&mut self, now: &EventsNow, i: usize) -> Option<Event> {
        let text = self.rules.saved_text();
        if self.events.saved.as_ref().is_none_or(|(of, _)| of != text) {
            let list = read(text).map(|s| s.list).unwrap_or_default();
            self.events.saved = Some((text.to_owned(), Arc::new(list)));
        }
        let (_, saved) = self.events.saved.as_ref()?;
        let name = &now.list.events.get(i)?.name;
        let there = |name: &str| now.list.events.iter().any(|e| e.name == name);
        let same = saved.events.iter().find(|e| e.name == *name);
        same.or_else(|| saved.events.get(i).filter(|e| !there(&e.name))).cloned()
    }

    /// The level's events are not as the script's file has them. What else
    /// was typed in the script is the script's own to save.
    pub fn events_unsaved(&self) -> bool {
        self.events_hold() && self.rules.dirty() && doc::block(&self.rules.text) != doc::block(self.rules.saved_text())
    }

    /// Save the script the events are in, with the level and into the
    /// package `id` it goes to. Answers what was saved, in words. One that
    /// cannot be written comes to the front with its edits, where its own
    /// Save is.
    pub(super) fn save_events(&mut self, id: &str) -> Result<String, String> {
        let saved = if self.rules.conflict.is_some() {
            Err("its file was changed outside ick, and the script's page asks which to keep".to_owned())
        } else {
            self.save_rules_item(id).map_err(|e| e.to_string())
        };
        let name = self.rules.display_name();
        match saved {
            Ok(path) => {
                #[cfg(feature = "native")]
                self.rules_kept();
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or(name);
                Ok(format!("the events ({file})"))
            }
            Err(why) => {
                self.rules.show = true;
                Err(format!("the events in the script {name} ({why}): Save on the script's page writes them"))
            }
        }
    }

    /// Where the script the level's events were started in is saved: the
    /// package its saves go to has it under the level's name.
    fn events_file(&self) -> Option<std::path::PathBuf> {
        let dir = super::package_doc::local_dir(&self.data_root(), &self.patch_package(None)).ok()?;
        let file = super::rules_edit::script_file_name(&self.doc_title(Doc::Map));
        let path = dir.join("rules").join(file);
        hostfs::exists(&path).unwrap_or(false).then_some(path)
    }

    /// Open the script the level's events are saved in, when no script is
    /// open. The level stays in front.
    #[cfg(feature = "native")]
    pub(super) fn open_saved_events(&mut self) {
        if self.rules.opened || self.session.scenario().is_none() {
            return;
        }
        let Some(path) = self.events_file() else { return };
        if let Err(why) = self.rules.replace_with(&Replacement::Path(path)) {
            return self.error(format!("The level's events were not opened: {why}"));
        }
        self.sync_tool_tabs(false);
        self.rules.show = false;
    }

    fn events_start(&mut self, now: &EventsNow) -> Result<(), Refusal> {
        if now.reading == Reading::Ready {
            return Err(Refusal::Refused("the open script holds the level's events".into()));
        }
        // The question the script's page asks: its words are not the
        // events', so nothing is lost by starting another.
        // One the level has already is opened, not made a second time.
        let own = self.events_file().filter(|path| self.rules.path.as_ref() != Some(path) || !self.rules.opened);
        let named = own.map_or_else(|| Replacement::Named(self.doc_title(Doc::Map)), Replacement::Path);
        if !self.rules_replace(named).map_err(Refusal::Refused)? {
            return Err(Refusal::Refused("the open script has unsaved edits: save it or let it go first".into()));
        }
        self.sync_tool_tabs(false);
        // The level stays in front.
        self.rules.show = false;
        Ok(())
    }

    /// Writes `list` into the script as one step, or `now`'s script stays.
    fn event_write(
        &mut self,
        now: &EventsNow,
        list: &EventList,
        label: &'static str,
        picked: Option<usize>,
        drag: bool,
    ) -> Result<Option<usize>, Refusal> {
        let after = now.written(list).map_err(|f| said(&f))?;
        let before = std::mem::take(&mut self.rules.text);
        let was = self.events.selected;
        let same = after == before;
        let on = self.events.steps.last_mut().filter(|s| drag && self.events.gesture == Some(s.serial));
        if same {
            self.rules.text = before;
        } else if let Some(step) = on {
            step.after.clone_from(&after);
            step.picked.1 = picked;
            self.rules.set_text(after);
        } else {
            // On the map's one count, so Undo takes them in the order made.
            let serial = self.tags.next_step();
            let step = Step { serial, label, before, after: after.clone(), picked: (was, picked) };
            self.rules.set_text(after);
            self.events.steps.push(step);
            if self.events.steps.len() > STEPS {
                self.events.steps.remove(0);
            }
            self.events.undone.clear();
            self.events.gesture = drag.then_some(serial);
        }
        if was != picked {
            self.events.action = None;
        }
        self.events.selected = picked;
        self.events_now();
        Ok(picked)
    }

    fn events_paired(&self) -> Result<(), Refusal> {
        super::encounters_live::paired_endpoint(self.pairing.published.as_ref()).map(|_| ()).map_err(Refusal::Refused)
    }

    /// Why no event can be tried: no game is paired.
    pub fn event_try_off(&self) -> Option<String> {
        self.events_paired().err().map(|r| r.message().to_owned())
    }

    fn event_try(&mut self, now: &EventsNow, i: usize) -> Result<(), Refusal> {
        self.events_paired()?;
        let (source, waits) = alone(now, i).map_err(|f| said(&f))?;
        let hash = self.rules.queue_text(Some(&source), ReloadMode::Restart).map_err(Refusal::Refused)?;
        self.events.tried = Some(Tried { name: now.list.events[i].name.clone(), hash, waits });
        Ok(())
    }

    /// The number of the step Undo takes. A script changed since by hand is
    /// not undone from here: its own page has those steps.
    pub(super) fn events_newest(&self) -> Option<u64> {
        let step = self.events.steps.last()?;
        (self.events_hold() && step.after == self.rules.text).then_some(step.serial)
    }

    pub(super) fn events_undone(&self, floor: u64) -> Option<u64> {
        let step = self.events.undone.last()?;
        (self.events_hold() && step.before == self.rules.text && step.serial > floor).then_some(step.serial)
    }

    /// The number and the label of each of those steps, the next one first.
    pub fn events_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &'static str)> {
        let stack = if undo { &self.events.steps } else { &self.events.undone };
        let follows = |s: &Step| self.rules.text == if undo { s.after.as_str() } else { s.before.as_str() };
        let held = self.events_hold() && stack.last().is_some_and(follows);
        stack.iter().rev().filter(move |_| held).map(|s| (s.serial, s.label))
    }

    fn events_hold(&self) -> bool {
        self.rules.opened && self.events.world == Some(self.session.world_rev())
    }

    /// The step [`Self::events_newest`] or [`Self::events_undone`] gave;
    /// its label.
    pub(super) fn events_step(&mut self, undo: bool) -> Option<&'static str> {
        self.events.gesture = None;
        let step = if undo { self.events.steps.pop() } else { self.events.undone.pop() }?;
        self.rules.set_text(if undo { step.before.clone() } else { step.after.clone() });
        self.events.selected = if undo { step.picked.0 } else { step.picked.1 };
        self.events.action = None;
        self.events.refused = None;
        let label = step.label;
        if undo { self.events.undone.push(step) } else { self.events.steps.push(step) }
        self.events_now();
        Some(label)
    }
}

/// `to` in place of event `i`, under its name wherever an event asks about
/// it or starts it.
fn set(list: &mut EventList, i: usize, to: Event) {
    let was = std::mem::replace(&mut list.events[i], to).name;
    let name = list.events[i].name.clone();
    if was == name {
        return;
    }
    for c in list.events.iter_mut().flat_map(|e| &mut e.conditions) {
        if let Condition::Happened { event } | Condition::NotHappened { event } = c
            && *event == was
        {
            event.clone_from(&name);
        }
    }
    for a in list.events.iter_mut().flat_map(|e| &mut e.actions) {
        if let Does::Start { event, .. } = a
            && *event == was
        {
            event.clone_from(&name);
        }
    }
}

/// `first` and every event it starts, those started by them among them,
/// whatever their conditions. Nothing in it starts the event `first` is
/// again.
fn chain(list: &EventList, first: Event) -> EventList {
    let mut out = vec![first];
    let mut at = 0;
    while at < out.len() {
        let own = out[0].name.clone();
        out[at].actions.retain(|a| !matches!(a, Does::Start { event, .. } if *event == own));
        let starts: Vec<String> = out[at]
            .actions
            .iter()
            .filter_map(|a| if let Does::Start { event, .. } = a { Some(event.clone()) } else { None })
            .collect();
        for name in starts {
            if !out.iter().any(|e| e.name == name)
                && let Some(e) = list.events.iter().find(|e| e.name == name)
            {
                out.push(Event { conditions: Vec::new(), ..e.clone() });
            }
        }
        at += 1;
    }
    EventList { events: out }
}

/// The script with event `i` and those it starts alone. It goes once, a
/// second into the round and whatever its conditions. One that needs the
/// player who sets it off keeps its own trigger, given in words.
fn alone(now: &EventsNow, i: usize) -> Result<(String, Option<String>), Vec<Finding>> {
    let event = &now.list.events[i];
    let soon = Event {
        when: Trigger::Timer { after: Ticks::seconds(1) },
        conditions: Vec::new(),
        delay: Ticks(0),
        repeat: Repeat::Once,
        ..event.clone()
    };
    let own = Event { when: event.when.clone(), ..soon.clone() };
    let known = Known { level: &now.level.names, script: &now.things, list: &now.list };
    let built = |e: Event| {
        let list = chain(&now.list, e);
        doc::build(&now.base, &list, &known)?;
        now.written(&list)
    };
    match built(soon) {
        Ok(source) => Ok((source, None)),
        // What is wrong with its own trigger is what a person can fix.
        Err(_) => Ok((built(own)?, Some(words::when(&event.when)))),
    }
}

#[cfg(test)]
mod tests;
