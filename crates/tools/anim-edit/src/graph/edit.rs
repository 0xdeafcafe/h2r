//! What is done to a graph, by name, over any [`Host`]. An edit reads the
//! graph as it stands, checks everything it can, and then writes fields and
//! entries by their paths. What makes a batch all or none is the host's:
//! [`super::GraphDoc`] puts its bytes back, Studio rolls its step back.

use serde::{Deserialize, Serialize};

use super::{ANY, ClipRef, DIRECTIONS, EVENTS, Graph, PARTS, Set, Source, Type, What};

/// A field's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Int(i32),
    /// A string ID, by its text.
    Name(&'a str),
}

/// A graph that takes edits. Paths are the tag's own field paths
/// (`modes[1].classes[0].name`).
pub trait Host: Source {
    fn set(&mut self, path: &str, value: Value<'_>) -> Result<(), String>;
    /// Add a blank entry to the list at `path`: its number.
    fn add(&mut self, path: &str) -> Result<u32, String>;
    /// Copy entry `index` and every list in it: the copy's number.
    fn copy(&mut self, path: &str, index: u32) -> Result<u32, String>;
    fn remove(&mut self, path: &str, index: u32) -> Result<(), String>;
    /// An edit is done: a host may put lists back in the game's order here.
    fn settle(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// A clip, as a caller names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Pick {
    /// One of this graph's by number, -1 for none.
    Index(i16),
    /// One of this graph's by its name.
    Name(String),
    /// One of any graph it plays from.
    Of(ClipRef),
}

/// What an edit is about. `set` alone, with one to three words, is a mode
/// (`combat`), a weapon class (`combat:rifle`) or a weapon type
/// (`combat:rifle:br`); with one more word it is something of that type.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Place {
    pub set: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<String>,
    /// With `state`: its transition to this `mode:state`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damage: Option<String>,
    /// With `damage`: where the hit came from ([`DIRECTIONS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// With `damage`: the part hit ([`PARTS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventList {
    Frame,
    Sound,
    Effect,
}

impl EventList {
    pub fn field(self) -> &'static str {
        match self {
            Self::Frame => "frame_events",
            Self::Sound => "sound_events",
            Self::Effect => "effect_events",
        }
    }
}

/// A frame event, as a caller names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cue {
    Number(i16),
    /// One of [`EVENTS`].
    Word(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// A state, overlay, transition or damage part plays another clip.
    Play {
        at: Place,
        clip: Pick,
    },
    /// A new action or overlay, with the mode, class and type it needs.
    AddState {
        set: Set,
        name: String,
        #[serde(default)]
        overlay: bool,
        clip: Pick,
    },
    /// A clip of its own on the way from a state to a `mode:state`.
    AddTransition {
        set: Set,
        from: String,
        to: String,
        clip: Pick,
        #[serde(default)]
        link: u8,
    },
    /// The moment of the clip being left that a transition is tied to:
    /// [`LINK_NONE`](super::LINK_NONE), or 1 to 4 for a change point.
    Link {
        at: Place,
        link: u8,
    },
    /// Everything a weapon type plays, under another name.
    CopySet {
        set: Set,
        to: Set,
    },
    Rename {
        at: Place,
        name: String,
    },
    Remove {
        at: Place,
    },
    /// One of `event` (a word of [`EVENTS`] or a number), `sound` and
    /// `effect` (a place in the graph's own list).
    AddEvent {
        clip: Pick,
        frame: i16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event: Option<Cue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<i16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marker: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<i16>,
    },
    MoveEvent {
        clip: Pick,
        list: EventList,
        index: usize,
        frame: i16,
    },
    RemoveEvent {
        clip: Pick,
        list: EventList,
        index: usize,
    },
    /// The frame a clip repeats from.
    LoopFrom {
        clip: Pick,
        frame: i16,
    },
}

impl Edit {
    /// What an undo step of it alone is called.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Play { .. } => "play another clip",
            Self::AddState { overlay: true, .. } => "add an overlay",
            Self::AddState { .. } => "add a state",
            Self::AddTransition { .. } => "add a transition",
            Self::Link { .. } => "tie a transition to a moment",
            Self::CopySet { .. } => "copy a weapon type's set",
            Self::Rename { .. } => "rename in the graph",
            Self::Remove { .. } => "remove from the graph",
            Self::AddEvent { .. } => "add an event",
            Self::MoveEvent { .. } => "move an event",
            Self::RemoveEvent { .. } => "remove an event",
            Self::LoopFrom { .. } => "set where a clip repeats",
        }
    }
}

/// Run `edits` in order: what each did, in words. The first that is refused
/// ends it, named by its number, and the host puts back what came before.
pub fn apply<H: Host + ?Sized>(host: &mut H, edits: &[Edit]) -> Result<Vec<String>, String> {
    let mut done = Vec::with_capacity(edits.len());
    for (i, edit) in edits.iter().enumerate() {
        let r = one(host, edit).and_then(|words| host.settle().map(|()| words));
        done.push(r.map_err(|e| {
            if edits.len() > 1 {
                format!("edit {i}: {e}")
            } else {
                e
            }
        })?);
    }
    Ok(done)
}

/// A [`Place`] found: the entry's list, its number in it, and what it is.
struct Spot {
    list: String,
    index: usize,
    what: Spotted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Spotted {
    Mode,
    Class,
    Type,
    State,
    Overlay,
    Transition,
    Damage,
    Hit,
}

impl Spot {
    fn new(list: String, index: usize, what: Spotted) -> Self {
        Self { list, index, what }
    }

    fn path(&self) -> String {
        format!("{}[{}]", self.list, self.index)
    }
}

/// The number of the entry called `name`, else a refusal that says `what`
/// is missing and which there are.
fn named<'n>(
    names: impl Iterator<Item = &'n str>,
    name: &str,
    what: &str,
) -> Result<usize, String> {
    let names: Vec<&str> = names.collect();
    names.iter().position(|n| *n == name).ok_or_else(|| {
        let some = names[..names.len().min(12)].join(", ");
        let more = if names.len() > 12 { ", ..." } else { "" };
        format!(
            "no {what} {name:?} (there is {})",
            if some.is_empty() {
                "none".to_owned()
            } else {
                some + more
            }
        )
    })
}

/// `mode:state`, as a transition's destination is named.
fn mode_state(s: &str) -> Result<(&str, &str), String> {
    s.split_once(':')
        .filter(|(m, s)| !m.is_empty() && !s.is_empty())
        .ok_or_else(|| format!("{s:?} is not a mode and a state, as in crouch:idle"))
}

impl Place {
    /// `combat:rifle:br idle to crouch:idle`.
    fn words(&self) -> String {
        let mut out = self.set.clone();
        for word in [
            &self.state,
            &self.overlay,
            &self.damage,
            &self.from,
            &self.part,
        ]
        .into_iter()
        .flatten()
        {
            out.push(' ');
            out.push_str(word);
        }
        if let Some(to) = &self.to {
            out.push_str(" to ");
            out.push_str(to);
        }
        out
    }

    fn find(&self, g: &Graph) -> Result<Spot, String> {
        let words: Vec<&str> = self.set.split(':').collect();
        if self.set.is_empty() || words.len() > 3 {
            return Err(format!(
                "set: {:?} is not a mode, mode:class or mode:class:type",
                self.set
            ));
        }
        let m = named(g.modes.iter().map(|m| m.name.as_str()), words[0], "mode")?;
        let mut spot = Spot::new("modes".into(), m, Spotted::Mode);
        let mut kind: Option<&Type> = None;
        if let Some(class) = words.get(1) {
            let classes = &g.modes[m].classes;
            let c = named(
                classes.iter().map(|c| c.name.as_str()),
                class,
                "weapon class",
            )?;
            spot = Spot::new(format!("{}.classes", spot.path()), c, Spotted::Class);
            if let Some(name) = words.get(2) {
                let types = &classes[c].types;
                let t = named(types.iter().map(|t| t.name.as_str()), name, "weapon type")?;
                spot = Spot::new(format!("{}.types", spot.path()), t, Spotted::Type);
                kind = Some(&types[t]);
            }
        }
        let given = [&self.state, &self.overlay, &self.damage]
            .into_iter()
            .flatten()
            .count();
        if given == 0 {
            let stray = self.to.is_some() || self.from.is_some() || self.part.is_some();
            return if stray {
                Err("to goes with a state, from and part with a damage".into())
            } else {
                Ok(spot)
            };
        }
        let Some(kind) = kind.filter(|_| given == 1) else {
            return Err(
                "give a whole set, as in combat:rifle:br, and one of state, overlay and damage"
                    .into(),
            );
        };
        if let Some(name) = &self.damage {
            return self.find_damage(&spot.path(), kind, name);
        }
        if self.from.is_some() || self.part.is_some() {
            return Err("from and part go with a damage".into());
        }
        match (&self.state, &self.overlay, &self.to) {
            (Some(state), _, Some(to)) => {
                let (mode, goal) = mode_state(to)?;
                let t = named(
                    kind.transitions.iter().map(|t| t.state.as_str()),
                    state,
                    "state with a transition",
                )?;
                let to = &kind.transitions[t].to;
                let d = to.iter().position(|d| d.mode == mode && d.state == goal);
                let d = d.ok_or_else(|| format!("{state} has no transition to {mode}:{goal}"))?;
                Ok(Spot::new(
                    format!("{}.transitions[{t}].destinations", spot.path()),
                    d,
                    Spotted::Transition,
                ))
            }
            (Some(state), _, None) => {
                let i = named(kind.actions.iter().map(|p| p.name.as_str()), state, "state")?;
                Ok(Spot::new(
                    format!("{}.actions", spot.path()),
                    i,
                    Spotted::State,
                ))
            }
            (None, Some(name), None) => {
                let i = named(
                    kind.overlays.iter().map(|p| p.name.as_str()),
                    name,
                    "overlay",
                )?;
                Ok(Spot::new(
                    format!("{}.overlays", spot.path()),
                    i,
                    Spotted::Overlay,
                ))
            }
            _ => Err("to goes with a state".into()),
        }
    }

    fn find_damage(&self, set: &str, kind: &Type, name: &str) -> Result<Spot, String> {
        let i = named(kind.damage.iter().map(|d| d.name.as_str()), name, "damage")?;
        let list = format!("{set}.death_and_damage");
        let (from, part) = match (&self.from, &self.part) {
            (None, None) => return Ok(Spot::new(list, i, Spotted::Damage)),
            (Some(from), Some(part)) => (from, part),
            _ => return Err("a hit is a from and a part".into()),
        };
        let side = named(DIRECTIONS.into_iter(), from, "side")?;
        let part_at = named(PARTS.into_iter(), part, "part")?;
        if kind.damage[i]
            .hits
            .get(side)
            .is_none_or(|h| part_at >= h.len())
        {
            return Err(format!("{name} has no place for {from} {part}"));
        }
        Ok(Spot::new(
            format!("{list}[{i}].directions[{side}].regions"),
            part_at,
            Spotted::Hit,
        ))
    }
}

impl Pick {
    /// The clip it names in `g`, or why there is none.
    pub fn find(&self, g: &Graph) -> Result<ClipRef, String> {
        match self {
            Self::Index(-1) => Ok(ClipRef::NONE),
            Self::Index(i) => Self::Of(ClipRef {
                graph: -1,
                clip: *i,
            })
            .find(g),
            Self::Of(c) if c.graph == -1 => match c.local() {
                Some(i) if i < g.clips.len() => Ok(*c),
                _ => Err(format!(
                    "no clip {} (the graph has {})",
                    c.clip,
                    g.clips.len()
                )),
            },
            Self::Of(c) => match usize::try_from(c.graph) {
                Ok(i) if i < g.parents.len() => Ok(*c),
                _ => Err(format!(
                    "no graph {} (it plays from {} others)",
                    c.graph,
                    g.parents.len()
                )),
            },
            Self::Name(name) => {
                let mut found = g
                    .clips
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.name == *name)
                    .map(|(i, _)| i);
                match (found.next(), found.next()) {
                    (Some(i), None) => Ok(ClipRef::own(i)),
                    (Some(i), Some(j)) => Err(format!(
                        "clips {i} and {j} are both {name:?}: give a number"
                    )),
                    _ => Err(format!("no clip {name:?}")),
                }
            }
        }
    }

    /// The clip's own number, for an edit of the clip itself.
    pub fn own(&self, g: &Graph) -> Result<usize, String> {
        self.find(g)?
            .local()
            .ok_or_else(|| "the clip is another graph's: edit it there".to_owned())
    }
}

fn clip_words(g: &Graph, clip: ClipRef) -> String {
    match (g.clip_name(clip), clip) {
        (Some(name), _) => name.to_owned(),
        (None, ClipRef { clip: -1, .. }) => "nothing".into(),
        (None, c) => format!("clip {} of graph {}", c.clip, c.graph),
    }
}

fn set_clip<H: Host + ?Sized>(host: &mut H, path: &str, clip: ClipRef) -> Result<(), String> {
    host.set(
        &format!("{path}.graph_index"),
        Value::Int(clip.graph.into()),
    )?;
    host.set(
        &format!("{path}.animation_index"),
        Value::Int(clip.clip.into()),
    )
}

/// Entry `name` of the list at `path`, added when it is not there. `names`
/// are the list's now, `field` the entry's own name.
fn ensure<H: Host + ?Sized>(
    host: &mut H,
    path: &str,
    names: &[String],
    name: &str,
) -> Result<String, String> {
    if name.is_empty() {
        return Err("a mode, a weapon class and a weapon type each need a name".into());
    }
    let i = match names.iter().position(|n| n == name) {
        Some(i) => i as u32,
        None => {
            let i = host.add(path)?;
            host.set(&format!("{path}[{i}].name"), Value::Name(name))?;
            i
        }
    };
    Ok(format!("{path}[{i}]"))
}

/// The path of the weapon type `set`, with what it needs added.
fn ensure_set<H: Host + ?Sized>(host: &mut H, set: &Set) -> Result<String, String> {
    let names: Vec<String> = Graph::read(host)?
        .modes
        .into_iter()
        .map(|m| m.name)
        .collect();
    let mode = ensure(host, "modes", &names, &set.mode)?;
    let modes = Graph::read(host)?.modes;
    let classes = modes
        .into_iter()
        .find(|m| m.name == set.mode)
        .map(|m| m.classes)
        .unwrap_or_default();
    let names: Vec<String> = classes.iter().map(|c| c.name.clone()).collect();
    let class = ensure(host, &format!("{mode}.classes"), &names, &set.class)?;
    let types = classes
        .into_iter()
        .find(|c| c.name == set.class)
        .map(|c| c.types)
        .unwrap_or_default();
    let names: Vec<String> = types.into_iter().map(|t| t.name).collect();
    ensure(host, &format!("{class}.types"), &names, &set.kind)
}

/// The list and the name field of an action or an overlay.
fn play_list(overlay: bool) -> (&'static str, &'static str) {
    if overlay {
        ("overlays", "label")
    } else {
        ("actions", "name")
    }
}

fn add_play<H: Host + ?Sized>(
    host: &mut H,
    set: &str,
    overlay: bool,
    name: &str,
    clip: ClipRef,
) -> Result<(), String> {
    let (list, field) = play_list(overlay);
    let list = format!("{set}.{list}");
    let i = host.add(&list)?;
    host.set(&format!("{list}[{i}].{field}"), Value::Name(name))?;
    set_clip(host, &format!("{list}[{i}]"), clip)
}

/// What a new destination of a transition says.
struct Way<'a> {
    name: &'a str,
    mode: &'a str,
    state: &'a str,
    link: u8,
    index: [i8; 2],
    clip: ClipRef,
}

fn add_way<H: Host + ?Sized>(host: &mut H, transition: &str, way: &Way<'_>) -> Result<(), String> {
    let list = format!("{transition}.destinations");
    let at = format!("{list}[{}]", host.add(&list)?);
    host.set(&format!("{at}.full_name"), Value::Name(way.name))?;
    host.set(&format!("{at}.mode_name"), Value::Name(way.mode))?;
    host.set(&format!("{at}.state_name"), Value::Name(way.state))?;
    host.set(
        &format!("{at}.frame_event_link"),
        Value::Int(way.link.into()),
    )?;
    host.set(&format!("{at}.index_a"), Value::Int(way.index[0].into()))?;
    host.set(&format!("{at}.index_b"), Value::Int(way.index[1].into()))?;
    set_clip(host, &at, way.clip)
}

fn add_transition_row<H: Host + ?Sized>(
    host: &mut H,
    set: &str,
    name: &str,
    state: &str,
    index: [i8; 2],
) -> Result<String, String> {
    let list = format!("{set}.transitions");
    let at = format!("{list}[{}]", host.add(&list)?);
    host.set(&format!("{at}.full_name"), Value::Name(name))?;
    host.set(&format!("{at}.state_name"), Value::Name(state))?;
    host.set(&format!("{at}.index_a"), Value::Int(index[0].into()))?;
    host.set(&format!("{at}.index_b"), Value::Int(index[1].into()))?;
    Ok(at)
}

/// The path of every transition's destination that is the action at `path`.
fn arrivals(g: &Graph, path: &str) -> Vec<String> {
    let sets = g.sets();
    let mut out = Vec::new();
    for (set, at, kind) in &sets {
        for (t, from) in kind.transitions.iter().enumerate() {
            for (d, to) in from.to.iter().enumerate() {
                let goal = Set::new(&to.mode, &set.class, &set.kind);
                if super::find_in(&sets, &goal, false, &to.state).is_some_and(|f| f.path == path) {
                    out.push(format!("{at}.transitions[{t}].destinations[{d}]"));
                }
            }
        }
    }
    out
}

fn one<H: Host + ?Sized>(host: &mut H, edit: &Edit) -> Result<String, String> {
    let g = Graph::read(host)?;
    match edit {
        Edit::Play { at, clip } => {
            let (spot, clip) = (at.find(&g)?, clip.find(&g)?);
            if matches!(
                spot.what,
                Spotted::Mode | Spotted::Class | Spotted::Type | Spotted::Damage
            ) {
                return Err(format!(
                    "{} plays no clip itself: name a state, an overlay or a hit in it",
                    at.words()
                ));
            }
            set_clip(host, &spot.path(), clip)?;
            Ok(format!("{} plays {}", at.words(), clip_words(&g, clip)))
        }
        Edit::AddState {
            set,
            name,
            overlay,
            clip,
        } => {
            let clip = clip.find(&g)?;
            if name.is_empty() {
                return Err("a state needs a name".into());
            }
            if g.set(set)
                .is_some_and(|(_, kind)| kind.plays(*overlay).iter().any(|p| p.name == *name))
            {
                return Err(format!("{set} already has {name}: play another clip in it"));
            }
            let path = ensure_set(host, set)?;
            add_play(host, &path, *overlay, name, clip)?;
            Ok(format!("{set} {name} plays {}", clip_words(&g, clip)))
        }
        Edit::AddTransition {
            set,
            from,
            to,
            clip,
            link,
        } => add_transition(host, &g, set, from, to, clip.find(&g)?, *link),
        Edit::Link { at, link } => tie(host, &g, at, *link),
        Edit::CopySet { set, to } => copy_set(host, &g, set, to),
        Edit::Rename { at, name } => rename(host, &g, at, name),
        Edit::Remove { at } => remove(host, &g, at),
        Edit::AddEvent {
            clip,
            frame,
            event,
            sound,
            marker,
            effect,
        } => {
            let i = clip.own(&g)?;
            let clip = &g.clips[i];
            in_clip(clip, *frame)?;
            if marker.is_some() && sound.is_none() {
                return Err("a marker goes with a sound".into());
            }
            let what = match (event, sound, effect) {
                (Some(cue), None, None) => What::Frame(cue.number()?),
                (None, Some(n), None) => What::Sound {
                    sound: listed(*n, g.sounds.len(), "sound")?,
                    marker: marker.clone().unwrap_or_default(),
                },
                (None, None, Some(n)) => What::Effect(listed(*n, g.effects.len(), "effect")?),
                _ => return Err("give one of event, sound and effect".into()),
            };
            let (field, n) = match &what {
                What::Frame(n) => ("event_type", *n),
                What::Sound { sound, .. } => ("sound", *sound),
                What::Effect(n) => ("effect", *n),
            };
            let path = format!("animations[{i}].{}", what.list().field());
            let at = format!("{path}[{}]", host.add(&path)?);
            host.set(&format!("{at}.{field}"), Value::Int(n.into()))?;
            host.set(&format!("{at}.frame"), Value::Int((*frame).into()))?;
            if let Some(marker) = marker {
                host.set(&format!("{at}.marker_name"), Value::Name(marker))?;
            }
            Ok(format!("{}: {} at frame {frame}", clip.name, what.words()))
        }
        Edit::MoveEvent {
            clip,
            list,
            index,
            frame,
        } => {
            let (name, path) = event_path(&g, clip, *list, *index)?;
            in_clip(&g.clips[clip.own(&g)?], *frame)?;
            host.set(
                &format!("{path}[{index}].frame"),
                Value::Int((*frame).into()),
            )?;
            Ok(format!("{name} to frame {frame}"))
        }
        Edit::RemoveEvent { clip, list, index } => {
            let (name, path) = event_path(&g, clip, *list, *index)?;
            host.remove(&path, *index as u32)?;
            Ok(format!("{name} removed"))
        }
        Edit::LoopFrom { clip, frame } => {
            let i = clip.own(&g)?;
            in_clip(&g.clips[i], *frame)?;
            host.set(
                &format!("animations[{i}].loop_frame"),
                Value::Int((*frame).into()),
            )?;
            Ok(format!("{} repeats from frame {frame}", g.clips[i].name))
        }
    }
}

fn in_clip(clip: &super::Clip, frame: i16) -> Result<(), String> {
    if (0..clip.frames).contains(&frame) {
        return Ok(());
    }
    Err(format!(
        "{} has frames 0 to {}, not {frame}",
        clip.name,
        clip.frames - 1
    ))
}

impl Cue {
    fn number(&self) -> Result<i16, String> {
        let known = match self {
            Self::Number(n) => Some(*n).filter(|n| *n >= 0),
            Self::Word(w) => EVENTS.iter().position(|e| e == w).map(|n| n as i16),
        };
        known.ok_or_else(|| format!("event: one of {} or a number from 0", EVENTS.join(", ")))
    }
}

fn listed(n: i16, count: usize, what: &str) -> Result<i16, String> {
    if usize::try_from(n).is_ok_and(|n| n < count) {
        return Ok(n);
    }
    Err(format!(
        "no {what} {n}: the graph lists {count}, and a new one is added to that list first"
    ))
}

/// An event's words and its list's path.
fn event_path(
    g: &Graph,
    clip: &Pick,
    list: EventList,
    index: usize,
) -> Result<(String, String), String> {
    let i = clip.own(g)?;
    let c = &g.clips[i];
    let event = c
        .events
        .iter()
        .find(|e| e.what.list() == list && e.index == index);
    let event =
        event.ok_or_else(|| format!("{} has no event {index} in {}", c.name, list.field()))?;
    let words = format!(
        "{}: {} at frame {}",
        c.name,
        event.what.words(),
        event.frame
    );
    Ok((words, format!("animations[{i}].{}", list.field())))
}

fn add_transition<H: Host + ?Sized>(
    host: &mut H,
    g: &Graph,
    set: &Set,
    from: &str,
    to: &str,
    clip: ClipRef,
    link: u8,
) -> Result<String, String> {
    let (mode, state) = mode_state(to)?;
    let (path, kind) = g
        .set(set)
        .ok_or_else(|| format!("the graph has no set {set}"))?;
    if g.find(set, false, from).is_none() {
        return Err(format!("{set} has no state {from}"));
    }
    if g.find(&Set::new(mode, &set.class, &set.kind), false, state)
        .is_none()
    {
        return Err(format!(
            "{mode} has no state {state} for {}:{}",
            set.class, set.kind
        ));
    }
    let row = kind.transitions.iter().position(|t| t.state == from);
    if let Some(t) = row
        && kind.transitions[t]
            .to
            .iter()
            .any(|d| d.mode == mode && d.state == state)
    {
        return Err(format!(
            "{set} {from} already has a transition to {to}: play another clip in it"
        ));
    }
    let row = match row {
        Some(t) => format!("{path}.transitions[{t}]"),
        None => add_transition_row(host, &path, from, from, [-1, -1])?,
    };
    // As the disc's are named: combat:rifle:idle:2:crouch:idle.
    let mut name = format!("{}:{}", set.mode, set.class);
    if set.kind != ANY {
        name = format!("{name}:{}", set.kind);
    }
    let name = format!("{name}:{from}:2:{mode}:{state}");
    add_way(
        host,
        &row,
        &Way {
            name: &name,
            mode,
            state,
            link,
            index: [-1, -1],
            clip,
        },
    )?;
    Ok(format!(
        "{set} {from} to {to} plays {}",
        clip_words(g, clip)
    ))
}

fn tie<H: Host + ?Sized>(host: &mut H, g: &Graph, at: &Place, link: u8) -> Result<String, String> {
    if usize::from(link) > super::CHANGE_POINTS.len() {
        return Err(format!("no link {link}: 0 is any time, 1 to 4 a change point"));
    }
    let spot = at.find(g)?;
    if spot.what != Spotted::Transition {
        return Err(format!("{} is not a transition: give a state and to", at.words()));
    }
    host.set(&format!("{}.frame_event_link", spot.path()), Value::Int(link.into()))?;
    Ok(match super::change_point(link) {
        Some(event) => format!("{} waits for event {event}", at.words()),
        None => format!("{} is taken at any time", at.words()),
    })
}

fn copy_set<H: Host + ?Sized>(
    host: &mut H,
    g: &Graph,
    set: &Set,
    to: &Set,
) -> Result<String, String> {
    let (_, kind) = g
        .set(set)
        .ok_or_else(|| format!("the graph has no set {set}"))?;
    if g.set(to).is_some() {
        return Err(format!("the graph already has {to}"));
    }
    let words = format!("{set} copied to {to}");
    if (&set.mode, &set.class) == (&to.mode, &to.class) {
        let at = Place {
            set: set.to_string(),
            ..Place::default()
        }
        .find(g)?;
        let i = host.copy(&at.list, at.index as u32)?;
        host.set(&format!("{}[{i}].name", at.list), Value::Name(&to.kind))?;
        return Ok(words);
    }
    let path = ensure_set(host, to)?;
    for overlay in [false, true] {
        for p in kind.plays(overlay) {
            add_play(host, &path, overlay, &p.name, p.clip)?;
        }
    }
    for t in &kind.transitions {
        let row = add_transition_row(host, &path, &t.name, &t.state, t.index)?;
        for d in &t.to {
            let way = Way {
                name: &d.name,
                mode: &d.mode,
                state: &d.state,
                link: d.link,
                index: d.index,
                clip: d.clip,
            };
            add_way(host, &row, &way)?;
        }
    }
    let list = format!("{path}.death_and_damage");
    for d in &kind.damage {
        let at = format!("{list}[{}]", host.add(&list)?);
        host.set(&format!("{at}.label"), Value::Name(&d.name))?;
        for parts in &d.hits {
            let sides = format!("{at}.directions");
            let regions = format!("{sides}[{}].regions", host.add(&sides)?);
            for &clip in parts {
                let i = host.add(&regions)?;
                set_clip(host, &format!("{regions}[{i}]"), clip)?;
            }
        }
    }
    Ok(words)
}

fn rename<H: Host + ?Sized>(
    host: &mut H,
    g: &Graph,
    at: &Place,
    name: &str,
) -> Result<String, String> {
    let spot = at.find(g)?;
    if name.is_empty()
        || (name.contains(':')
            && matches!(spot.what, Spotted::Mode | Spotted::Class | Spotted::Type))
    {
        return Err(format!("{name:?} is not a name for {}", at.words()));
    }
    // The same place under the new name: one that is there is not joined.
    let mut there = at.clone();
    let field = match spot.what {
        Spotted::Mode | Spotted::Class | Spotted::Type => {
            let head = at
                .set
                .rsplit_once(':')
                .map_or(String::new(), |(h, _)| format!("{h}:"));
            there.set = format!("{head}{name}");
            "name"
        }
        Spotted::State => {
            there.state = Some(name.to_owned());
            "name"
        }
        Spotted::Overlay => {
            there.overlay = Some(name.to_owned());
            "label"
        }
        _ => return Err("a transition is named by its states, and damage by the game".into()),
    };
    if there.find(g).is_ok() {
        return Err(format!("the graph already has {}", there.words()));
    }
    host.set(&format!("{}.{field}", spot.path()), Value::Name(name))?;
    let mut followed = 0;
    if spot.what == Spotted::State {
        let old = at.state.as_deref().unwrap_or_default();
        let (path, _) = spot.list.rsplit_once('.').unwrap_or_default();
        if let Some((_, _, kind)) = g.sets().iter().find(|(_, p, _)| p == path) {
            for (t, _) in kind
                .transitions
                .iter()
                .enumerate()
                .filter(|(_, t)| t.state == old)
            {
                host.set(
                    &format!("{path}.transitions[{t}].full_name"),
                    Value::Name(name),
                )?;
                host.set(
                    &format!("{path}.transitions[{t}].state_name"),
                    Value::Name(name),
                )?;
                followed += 1;
            }
        }
        for way in arrivals(g, &spot.path()) {
            host.set(&format!("{way}.state_name"), Value::Name(name))?;
            followed += 1;
        }
    }
    if spot.what == Spotted::Mode {
        for (_, path, kind) in g.sets() {
            for (t, from) in kind.transitions.iter().enumerate() {
                for (d, _) in from.to.iter().enumerate().filter(|(_, d)| d.mode == at.set) {
                    host.set(
                        &format!("{path}.transitions[{t}].destinations[{d}].mode_name"),
                        Value::Name(name),
                    )?;
                    followed += 1;
                }
            }
        }
    }
    let with = if followed > 0 {
        format!(", with {}", transitions(followed))
    } else {
        String::new()
    };
    Ok(format!("{} renamed {name}{with}", at.words()))
}

fn transitions(n: usize) -> String {
    if n == 1 {
        "1 transition".into()
    } else {
        format!("{n} transitions")
    }
}

fn remove<H: Host + ?Sized>(host: &mut H, g: &Graph, at: &Place) -> Result<String, String> {
    let spot = at.find(g)?;
    if spot.what == Spotted::Hit {
        set_clip(host, &spot.path(), ClipRef::NONE)?;
        return Ok(format!("{} plays nothing", at.words()));
    }
    host.remove(&spot.list, spot.index as u32)?;
    let mut gone = 0;
    if spot.what == Spotted::State {
        let (path, _) = spot.list.rsplit_once('.').unwrap_or_default();
        let sets = g.sets();
        let kind = sets
            .iter()
            .find(|(_, p, _)| p == path)
            .map(|(_, _, kind)| *kind);
        for (t, from) in kind
            .iter()
            .flat_map(|k| k.transitions.iter().enumerate())
            .rev()
        {
            if Some(from.state.as_str()) == at.state.as_deref() {
                host.remove(&format!("{path}.transitions"), t as u32)?;
                gone += from.to.len();
            }
        }
    }
    if matches!(
        spot.what,
        Spotted::State | Spotted::Type | Spotted::Class | Spotted::Mode
    ) {
        gone += drop_ways(host, g)?;
    }
    if spot.what == Spotted::Transition {
        drop_empty(host, &spot)?;
    }
    let with = if gone > 0 {
        format!(", with {}", transitions(gone))
    } else {
        String::new()
    };
    Ok(format!("{} removed{with}", at.words()))
}

/// Remove the transitions that arrived somewhere in `before` and arrive
/// nowhere in the graph as it stands. How many went.
fn drop_ways<H: Host + ?Sized>(host: &mut H, before: &Graph) -> Result<usize, String> {
    let g = Graph::read(host)?;
    let (was, sets) = (before.sets(), g.sets());
    let mut gone = 0;
    for (set, path, kind) in &sets {
        for (t, from) in kind.transitions.iter().enumerate().rev() {
            let mut left = from.to.len();
            for (d, to) in from.to.iter().enumerate().rev() {
                let goal = Set::new(&to.mode, &set.class, &set.kind);
                let arrives = |sets: &[_]| super::find_in(sets, &goal, false, &to.state).is_some();
                if arrives(&was) && !arrives(&sets) {
                    host.remove(&format!("{path}.transitions[{t}].destinations"), d as u32)?;
                    left -= 1;
                }
            }
            gone += from.to.len() - left;
            if left == 0 && !from.to.is_empty() {
                host.remove(&format!("{path}.transitions"), t as u32)?;
            }
        }
    }
    Ok(gone)
}

/// Remove the transition whose last destination was at `spot`.
fn drop_empty<H: Host + ?Sized>(host: &mut H, spot: &Spot) -> Result<(), String> {
    let row = spot
        .list
        .strip_suffix("].destinations")
        .and_then(|r| r.rsplit_once('['));
    let Some((list, t)) = row.and_then(|(list, t)| Some((list, t.parse::<usize>().ok()?))) else {
        return Ok(());
    };
    let g = Graph::read(host)?;
    let sets = g.sets();
    let kind = sets
        .iter()
        .find(|(_, p, _)| list.strip_suffix(".transitions") == Some(p.as_str()));
    let left = kind.and_then(|(_, _, k)| k.transitions.get(t));
    if left.is_some_and(|t| t.to.is_empty()) {
        host.remove(list, t as u32)?;
    }
    Ok(())
}
