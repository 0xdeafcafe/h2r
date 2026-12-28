//! A timeline as a script the game runs today.
//!
//! | Track | Calls |
//! |---|---|
//! | Camera | `camera_set`, `camera_set_field_of_view`, `cinematic_screen_effect_set_depth_of_field` |
//! | Body | `custom_animation`, `custom_animation_loop`, `unit_custom_animation_at_frame`, `unit_stop_custom_animation`, `recording_play`, `recording_kill` |
//! | Movement | `object_teleport`, `custom_animation` of a [walk](crate::walk) |
//! | Face | `unit_set_emotional_state`, `custom_animation` of a [walk](crate::walk) for the mouth |
//! | Weapon | `object_create`, `objects_attach`, `object_destroy` |
//! | Dialogue | `sound_impulse_start`, `cinematic_subtitle` |
//! | Sound | `sound_impulse_start`, `sound_looping_start`, `sound_looping_set_scale`, `sound_looping_stop` |
//! | Lights | `object_create`, `object_teleport`, `objects_attach`, `object_destroy` of a [lamp](crate::lamp) |
//! | Effects | `effect_new`, `effect_new_on_object_marker` |
//! | Titles | `cinematic_set_title` |
//! | Fade | `fade_out`, `fade_in` |
//! | Time of day | `time_of_day_speed`, `time_of_day_set` |
//! | Script | the call itself |
//!
//! What moves in between ticks the script can name is sampled every
//! [`SAMPLE`] ticks. [`LIMITS`] says what the game can't do for each kind of
//! track, and [`Compiled::limits`](crate::doc::Compiled) where a document
//! runs into it.

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::doc::{
    Cinematic, Compiled, Flag, Held, Mixed, NAME_MAX, Point, Quiet, SAMPLE, Subtitle, Title,
    end_of, script_name, script_of,
};
use crate::ending::only_shows;
use crate::lamp::{Lamp, Look, looks};
use crate::play::{Flat, Player, View};
use crate::timeline::{
    Actor, Body, Camera, Clip, Kind, Light, RATE, SoundSource, Spot, Stand, Vec3, What,
};
use crate::walk::{Say, Walk, Way, says, standing, talks, ways};
use key_curves::{Ease, Keyed};

/// The game's own field of view across, degrees.
pub(crate) const FOV: f64 = 70.0;

/// Something of a timeline the game doesn't play as the editor shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    /// The clip, or none when it is the whole timeline.
    pub clip: Option<u64>,
    /// The clip's track.
    pub kind: Option<Kind>,
    /// Not played at all. Otherwise it is played, but not quite the same.
    pub lost: bool,
    pub why: String,
}

/// What the game can't do yet, by kind of track.
pub const LIMITS: [(Kind, &str); 15] = [
    (Kind::Folder, "Nothing: a folder is only for the editor."),
    (
        Kind::Camera,
        "A path, keys, a shake or a moving target become a camera point every 5 ticks, and the game eases each short move, so a fast one is less even than the editor's. The blur outside the focus changes in the same steps.",
    ),
    (
        Kind::Body,
        "Animations play at their own speed and blend over their own time. A recording plays from its start.",
    ),
    (
        Kind::Move,
        "The build makes one animation of the way and of what the Body track plays on it, so the feet move as fast as that does. With nothing there, the actor is only put at the start and then at the end.",
    ),
    (
        Kind::Face,
        "The build lays the mouth over what the Body track plays, so it moves only while an animation does. Over a line it has the say: the sound's own mouth is left out for as long as the line lasts. An expression is set and cleared.",
    ),
    (
        Kind::Weapon,
        "The build places the weapon in the map, and the script ties it to the hand. Nobody fires it, and whoever has a weapon of its own keeps that as well.",
    ),
    (
        Kind::Dialogue,
        "A line plays whole, at its own volume. One subtitle shows at a time, where the game puts it, to players who have subtitles on.",
    ),
    (
        Kind::Sound,
        "A mix keeps its trim, its fades and its volume, but plays at its own speed. A sound tag that doesn't loop plays whole, at the volume it starts with.",
    ),
    (
        Kind::Light,
        "The build places a lamp for it, which the script makes, moves and takes away. It shines the same every way, so its turn changes nothing, and it casts no shadow. Its place, colour, brightness and reach change every 5 ticks.",
    ),
    (
        Kind::Effect,
        "An effect starts where it is told and ends by itself. It can't be moved by keys, faded, slowed, or started part way in.",
    ),
    (
        Kind::Title,
        "A title goes where the game puts its own, in the game's letters. Four show at once.",
    ),
    (
        Kind::Fade,
        "The game fades the whole picture in a straight line, to one colour at a time. It can't stop part way.",
    ),
    (Kind::TimeOfDay, "The sun moves every 5 ticks."),
    (
        Kind::Event,
        "A call that waits holds up everything after it.",
    ),
    (
        Kind::Sequence,
        "Nothing: nested clips are laid out in the one script.",
    ),
];

/// The whole tick nearest a main time.
pub(crate) fn tick(t: f64) -> u32 {
    t.round().max(0.0) as u32
}

/// A number as a script has it, to a ten-thousandth.
fn num(v: f64) -> String {
    let v = (v * 1e4).round() / 1e4;
    // Not "-0".
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

/// A tag path or a name in quotes.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What goes first of the calls at one tick.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    /// What a clip that ends undoes, before another starts.
    End,
    Camera,
    Start,
}

struct Writer<'a> {
    doc: &'a Cinematic,
    player: &'a Player,
    end: u32,
    /// The tick, its place in it, the call, and whether it changes the
    /// world.
    calls: Vec<(u32, Turn, String, bool)>,
    points: Vec<Point>,
    flags: Vec<Flag>,
    titles: Vec<Title>,
    subtitles: Vec<Subtitle>,
    sounds: Vec<Mixed>,
    quiet: Vec<Quiet>,
    ways: Vec<Way<'a>>,
    says: Vec<Say>,
    walks: Vec<Walk>,
    held: Vec<Held>,
    lamps: Vec<Lamp>,
    shot_of: Vec<usize>,
    limits: Vec<Limit>,
}

pub(crate) fn compiled(doc: &Cinematic) -> Compiled {
    let player = match Player::new(doc) {
        Ok(player) => player,
        // Only a document `check` refuses comes here.
        Err(why) => {
            return Compiled {
                source: script_of(&doc.script, &[], doc.ticks(), &doc.watching),
                world: doc.watched(),
                end_source: end_of(&doc.end_script(), &[], &[], &doc.watching),
                points: doc.points.clone(),
                shot_of: Vec::new(),
                flags: doc.flags.clone(),
                titles: Vec::new(),
                subtitles: Vec::new(),
                sounds: Vec::new(),
                quiet: Vec::new(),
                walks: Vec::new(),
                held: Vec::new(),
                lamps: Vec::new(),
                limits: vec![Limit {
                    clip: None,
                    kind: None,
                    lost: true,
                    why,
                }],
            };
        }
    };
    let ways = ways(&player);
    let says = says(&player, &ways);
    let mut w = Writer {
        doc,
        player: &player,
        end: player.ticks(),
        calls: Vec::new(),
        points: doc.points.clone(),
        flags: doc.flags.clone(),
        titles: Vec::new(),
        subtitles: Vec::new(),
        sounds: Vec::new(),
        quiet: Vec::new(),
        ways,
        says,
        walks: Vec::new(),
        held: Vec::new(),
        lamps: Vec::new(),
        shot_of: Vec::new(),
        limits: Vec::new(),
    };
    w.cast();
    w.camera();
    w.moves();
    w.weapons();
    for (nth, f) in player.flat().iter().enumerate() {
        w.clip(nth, f);
    }
    // Stable: calls of one tick and turn stay in the order of their rows.
    w.calls.sort_by_key(|(tick, turn, ..)| (*tick, *turn));
    let mut world = doc.watched();
    world.extend(
        w.calls
            .iter()
            .filter(|(.., world)| *world)
            .map(|(tick, _, call, _)| (*tick, call.clone())),
    );
    let calls: Vec<_> = w
        .calls
        .into_iter()
        .map(|(tick, _, call, _)| (tick, call))
        .collect();
    let placed = player.cast().iter().filter(|a| a.tag.is_some());
    let made: Vec<String> = (w.held.iter().map(|h| &h.object))
        .chain(w.lamps.iter().map(|l| &l.object))
        .chain(placed.map(|a| &a.object))
        .cloned()
        .collect();
    Compiled {
        source: script_of(&doc.script, &calls, w.end, &doc.watching),
        world,
        end_source: end_of(&doc.end_script(), &calls, &made, &doc.watching),
        points: w.points,
        shot_of: w.shot_of,
        flags: w.flags,
        titles: w.titles,
        subtitles: w.subtitles,
        sounds: w.sounds,
        quiet: w.quiet,
        walks: w.walks,
        held: w.held,
        lamps: w.lamps,
        limits: w.limits,
    }
}

impl Writer<'_> {
    fn call(&mut self, tick: u32, turn: Turn, call: String) {
        let world = !only_shows(&call);
        self.calls.push((tick, turn, call, world));
    }

    /// Notes a limit, once for a clip that is laid out twice.
    fn limit(&mut self, clip: &Clip, lost: bool, why: &str) {
        let limit = Limit {
            clip: Some(clip.id),
            kind: Some(clip.what.kind()),
            lost,
            why: why.to_owned(),
        };
        if !self.limits.contains(&limit) {
            self.limits.push(limit);
        }
    }

    /// `end` after the script's name, as short as a name has to be, and
    /// with a number when something has that name.
    fn free_name(&self, end: &str, taken: impl Fn(&str) -> bool) -> String {
        let mut n = 1;
        loop {
            let end = if n == 1 {
                end.to_owned()
            } else {
                format!("{end}_{n}")
            };
            let stem: String = self
                .doc
                .script
                .chars()
                .take(NAME_MAX.saturating_sub(end.len()))
                .collect();
            let name = stem + &end;
            if !taken(&name) {
                return name;
            }
            n += 1;
        }
    }

    /// The name of a flag at a place, one that is there or a new one.
    fn flag(&mut self, position: Vec3, yaw: f64, pitch: f64) -> String {
        let position = position.map(|v| v as f32);
        let facing = [yaw as f32, pitch as f32];
        if let Some(f) = self
            .flags
            .iter()
            .find(|f| f.position == position && f.facing == facing)
        {
            return f.name.clone();
        }
        let name = self.free_name(&format!("_f{}", self.flags.len()), |name| {
            self.flags.iter().any(|f| f.name.eq_ignore_ascii_case(name))
        });
        self.flags.push(Flag {
            name: name.clone(),
            position,
            facing,
        });
        name
    }

    fn object(&self, f: &Flat) -> Option<String> {
        let actor = f.actor.as_deref()?;
        self.player
            .cast()
            .iter()
            .find(|a| a.name == actor)
            .map(|a| a.object.clone())
    }

    /// Whoever acts is made, and put where the cast has them. So is
    /// whoever the build places, who is taken away again at the end.
    fn cast(&mut self) {
        let acting: BTreeSet<&str> = self
            .player
            .flat()
            .iter()
            .filter_map(|f| f.actor.as_deref())
            .collect();
        for a in self.player.cast() {
            if a.tag.is_some() {
                self.call(
                    self.end,
                    Turn::Start,
                    format!("(object_destroy {})", a.object),
                );
            }
            if a.tag.is_some() || acting.contains(a.name.as_str()) {
                self.call(0, Turn::End, format!("(object_create {})", a.object));
                let flag = self.flag(a.position, a.yaw, 0.0);
                self.call(
                    0,
                    Turn::End,
                    format!("(object_teleport {} {flag})", a.object),
                );
            }
        }
    }

    // The camera.

    /// The stretches one shot shows for: its place in the flat list, from
    /// where and up to where.
    fn stretches(&self) -> Vec<(usize, u32, u32)> {
        let mut found: Vec<(usize, u32, u32)> = Vec::new();
        for t in 0..self.end {
            let Some((shot, _)) = self.player.shot_at(f64::from(t)) else {
                continue;
            };
            match found.last_mut() {
                Some((last, _, to)) if *last == shot && *to == t => *to = t + 1,
                _ => found.push((shot, t, t + 1)),
            }
        }
        found
    }

    fn camera(&mut self) {
        let player = self.player;
        // What the lens and the focus are set to: the game's own at first.
        let (mut fov, mut focus): (Option<f64>, Option<[f64; 2]>) = (None, None);
        for (n, (shot, from, to)) in self.stretches().into_iter().enumerate() {
            let f = &player.flat()[shot];
            let What::Camera(camera) = &f.clip.what else {
                continue;
            };
            let mut ticks: Vec<u32> = (from..to).step_by(SAMPLE as usize).collect();
            if ticks.last() != Some(&(to - 1)) {
                ticks.push(to - 1);
            }
            let views: Vec<View> = ticks
                .iter()
                .filter_map(|t| player.shot_at(f64::from(*t)).map(|(_, view)| view))
                .collect();
            if views.len() != ticks.len() {
                continue;
            }
            self.stand(n, f, camera, from, &ticks, &views);
            self.lens(&ticks, &views, &mut fov);
            self.focus(&ticks, &views, &mut focus);
        }
        if fov.is_some() {
            self.call(
                self.end,
                Turn::Camera,
                format!("(camera_set_field_of_view {} 0)", num(FOV)),
            );
        }
        if focus.is_some() {
            self.call(
                self.end,
                Turn::Camera,
                "(cinematic_screen_effect_stop)".into(),
            );
        }
    }

    /// The camera's place over one stretch.
    fn stand(
        &mut self,
        n: usize,
        f: &Flat,
        camera: &Camera,
        from: u32,
        ticks: &[u32],
        views: &[View],
    ) {
        // A plain shot is the call the game has for it, its move included.
        let plain = camera.look.is_none() && camera.roll.is_none() && camera.shake.is_none();
        let whole = f64::from(from) == f.origin && f.scale == 1.0;
        let fade = f.clip.fade_in;
        if let Stand::Point { point } = &camera.stand
            && plain
            && whole
            && (fade.ticks == 0 || fade.ease == Ease::EaseInOut)
        {
            self.call(
                from,
                Turn::Camera,
                format!("(camera_set {point} {})", fade.ticks),
            );
            self.shot_of.push(n);
            return;
        }
        let still = views
            .iter()
            .all(|v| v.position == views[0].position && v.turn == views[0].turn);
        let count = if still { 1 } else { ticks.len() };
        for (j, view) in views[..count].iter().enumerate() {
            let name = self.free_name(&format!("_{n}_{j}"), |name| {
                self.points
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(name))
            });
            self.points.push(Point {
                name: name.clone(),
                position: view.position.map(|v| v as f32),
                orientation: view.turn.map(|v| v as f32),
            });
            // A cut to the first, then a move to each from the one before.
            let before = j.checked_sub(1).map_or(ticks[j], |b| ticks[b]);
            self.call(
                before,
                Turn::Camera,
                format!("(camera_set {name} {})", ticks[j] - before),
            );
            self.shot_of.push(n);
        }
        if !still {
            self.limit(
                &f.clip,
                false,
                "the camera moves through a point every 5 ticks, and the game eases each move",
            );
        }
    }

    fn lens(&mut self, ticks: &[u32], views: &[View], now: &mut Option<f64>) {
        let set = |v: f64, over: u32| format!("(camera_set_field_of_view {} {over})", num(v));
        if views[0].fov != *now {
            self.call(ticks[0], Turn::Camera, set(views[0].fov.unwrap_or(FOV), 0));
            *now = views[0].fov;
        }
        for (t, v) in ticks.windows(2).zip(views.windows(2)) {
            if v[1].fov != *now {
                self.call(
                    t[0],
                    Turn::Camera,
                    set(v[1].fov.unwrap_or(FOV), t[1] - t[0]),
                );
                *now = v[1].fov;
            }
        }
    }

    fn focus(&mut self, ticks: &[u32], views: &[View], now: &mut Option<[f64; 2]>) {
        for (t, view) in ticks.iter().zip(views) {
            if view.focus == *now {
                continue;
            }
            match view.focus {
                None => self.call(*t, Turn::Camera, "(cinematic_screen_effect_stop)".into()),
                Some([distance, blur]) => {
                    if now.is_none() {
                        self.call(
                            *t,
                            Turn::Camera,
                            "(cinematic_screen_effect_start true)".into(),
                        );
                    }
                    // The distance, then from, to and seconds for the blur
                    // nearer than it, and the same for farther.
                    let (d, b) = (num(distance), num(blur));
                    let call = format!(
                        "(cinematic_screen_effect_set_depth_of_field {d} {b} {b} 0 {b} {b} 0)"
                    );
                    self.call(*t, Turn::Camera, call);
                }
            }
            *now = view.focus;
        }
    }

    // The actors.

    /// Sends everybody on their ways, and has who stands move their mouths.
    fn moves(&mut self) {
        for way in std::mem::take(&mut self.ways) {
            self.go(&way);
            self.ways.push(way);
        }
    }

    fn go(&mut self, way: &Way<'_>) {
        let Some(who) = self.object(way.flat) else {
            return;
        };
        let player = self.player;
        let put = |w: &mut Self, tick: u32, turn: Turn| {
            if way.moves()
                && let Some((position, yaw)) = way.place(player, tick)
            {
                let flag = w.flag(position, yaw, 0.0);
                w.call(tick, turn, format!("(object_teleport {who} {flag})"));
            }
        };
        put(self, way.from, Turn::Start);
        let short = way.steps() <= Walk::STEPS_MAX;
        let walk = way.walk(player).filter(|_| short);
        match walk {
            Some(walk) => {
                let graph = quoted(&self.walk(way.flat, walk));
                let blend = way
                    .bodies
                    .iter()
                    .any(|b| tick(b.start) == way.from && b.clip.fade_in.ticks > 0);
                let name = quoted(Walk::ANIMATION);
                self.call(
                    way.from,
                    Turn::Start,
                    format!("(custom_animation {who} {graph} {name} {blend})"),
                );
                self.call(
                    way.to,
                    Turn::End,
                    format!("(unit_stop_custom_animation {who})"),
                );
            }
            // Its Face clip says so by itself.
            None if !way.moves() => {}
            None => self.limit(
                &way.flat.clip,
                true,
                if short {
                    "the Body track has no animation for the way: the actor is put at the start, then at the end"
                } else {
                    "it is longer than an animation can be: the actor is put at the start, then at the end"
                },
            ),
        }
        put(self, way.to, Turn::End);
    }

    /// The path of the graph a walk is in. Two the same share one.
    fn walk(&mut self, f: &Flat, mut walk: Walk) -> String {
        let same = |w: &&Walk| {
            let (a, b) = (*w, &walk);
            (&a.plays, &a.steps, &a.face, a.stands) == (&b.plays, &b.steps, &b.face, b.stands)
        };
        if let Some(made) = self.walks.iter().find(same) {
            return made.graph.clone();
        }
        let leaf = format!(
            "{}_walk",
            script_name(f.actor.as_deref().unwrap_or_default())
        );
        walk.graph = self.path(&leaf, |path| self.walks.iter().any(|w| w.graph == path));
        self.walks.push(walk.clone());
        walk.graph
    }

    /// Puts weapons in hands and takes them away again.
    fn weapons(&mut self) {
        let player = self.player;
        for actor in player.cast() {
            let clips: Vec<(&Flat, Option<&str>)> = player
                .flat()
                .iter()
                .filter(|f| f.actor.as_ref() == Some(&actor.name))
                .filter_map(|f| match &f.clip.what {
                    What::Weapon(w) => {
                        let weapon = w.weapon.as_deref();
                        Some((f, weapon.map(|w| w.strip_prefix("weap:").unwrap_or(w))))
                    }
                    _ => None,
                })
                .collect();
            for (f, _) in clips.iter().filter(|(_, weapon)| weapon.is_none()) {
                self.limit(
                    &f.clip,
                    false,
                    "whoever has a weapon of its own in the map keeps it",
                );
            }
            // Of the clips that show, the last that started has the say.
            let ends: BTreeSet<u32> = clips
                .iter()
                .flat_map(|(f, _)| [tick(f.start), tick(f.end)])
                .collect();
            let ends: Vec<u32> = ends.into_iter().collect();
            let mut spans: Vec<(u32, u32, &str)> = Vec::new();
            for (from, to) in ends.iter().zip(ends.iter().skip(1)) {
                let shows = |f: &Flat| tick(f.start) <= *from && tick(f.end) >= *to;
                let Some((_, Some(weapon))) = clips.iter().rev().find(|(f, _)| shows(f)) else {
                    continue;
                };
                match spans.last_mut() {
                    Some((_, end, last)) if *end == *from && last == weapon => *end = *to,
                    _ => spans.push((*from, *to, *weapon)),
                }
            }
            for (from, to, weapon) in spans {
                let held = self.hold(actor, weapon);
                self.call(
                    from,
                    Turn::Start,
                    format!("(object_create {})", held.object),
                );
                self.call(from, Turn::Start, held.attach(Held::HAND));
                self.call(to, Turn::End, format!("(object_destroy {})", held.object));
            }
        }
    }

    /// The object an actor holds as a weapon: the same one each time.
    fn hold(&mut self, actor: &Actor, weapon: &str) -> Held {
        let same = |h: &&Held| h.by == actor.object && h.weapon == weapon;
        if let Some(held) = self.held.iter().find(same) {
            return held.clone();
        }
        let object = self.free_name("_held", |name| self.is_object(name));
        let held = Held {
            object,
            weapon: weapon.to_owned(),
            by: actor.object.clone(),
            position: actor.position,
        };
        self.held.push(held.clone());
        held
    }

    /// Makes a lamp for each look of a light, and takes it away again.
    fn light(&mut self, f: &Flat, light: &Light) {
        let clip = &f.clip;
        let looks = looks(light, f);
        if looks.is_empty() {
            self.limit(
                clip,
                true,
                "it never shines: it has no brightness, no reach or no colour",
            );
            return;
        }
        let changes =
            light.colour.is_keyed() || light.brightness.is_keyed() || light.reach.is_keyed();
        if changes || clip.fade_in.ticks > 0 || clip.fade_out.ticks > 0 {
            self.limit(clip, false, "it changes in steps");
        }
        let begins = f.content(f.start);
        let position = match &light.spot {
            Spot::Place { position, .. } => position.at(begins),
            // Where the script puts it is the script's to say.
            Spot::Flag { .. } | Spot::Actor { .. } => [0.0; 3],
        };
        let mut own: Vec<Lamp> = Vec::new();
        for (from, to, look) in looks {
            let object = self.lamp(&mut own, look, position);
            self.call(from, Turn::Start, format!("(object_create {object})"));
            match &light.spot {
                Spot::Place { position, .. } => {
                    let mut last = None;
                    for t in (from..to).step_by(SAMPLE as usize) {
                        let now = position.at(f.content(f64::from(t).max(f.start)));
                        if last == Some(now) {
                            continue;
                        }
                        last = Some(now);
                        let flag = self.flag(now, 0.0, 0.0);
                        self.call(t, Turn::Start, format!("(object_teleport {object} {flag})"));
                    }
                }
                Spot::Flag { flag } => {
                    self.call(
                        from,
                        Turn::Start,
                        format!("(object_teleport {object} {flag})"),
                    );
                }
                Spot::Actor { actor, marker } => {
                    let who = self
                        .player
                        .cast()
                        .iter()
                        .find(|a| a.name == *actor)
                        .map_or("none", |a| a.object.as_str());
                    let call = format!("(objects_attach {who} {} {object} \"\")", quoted(marker));
                    self.call(from, Turn::Start, call);
                }
            }
            self.call(to, Turn::End, format!("(object_destroy {object})"));
        }
    }

    /// The object of a clip's lamp with a look: the same one each time.
    fn lamp(&mut self, own: &mut Vec<Lamp>, look: Look, position: Vec3) -> String {
        if let Some(lamp) = own.iter().find(|l| l.look == look) {
            return lamp.object.clone();
        }
        let object = self.free_name("_light", |name| self.is_object(name));
        let lamp = Lamp {
            object: object.clone(),
            tag: self.path("light", |path| self.lamps.iter().any(|l| l.tag == path)),
            look,
            position,
        };
        own.push(lamp.clone());
        self.lamps.push(lamp);
        object
    }

    /// Whether something the script makes has a name.
    fn is_object(&self, name: &str) -> bool {
        let cast = self.player.cast().iter().map(|a| &a.object);
        cast.chain(self.held.iter().map(|h| &h.object))
            .chain(self.lamps.iter().map(|l| &l.object))
            .any(|o| o.eq_ignore_ascii_case(name))
    }

    /// Says where a mouth stays shut: the build lays it over what the Body
    /// track plays.
    fn mouth(&mut self, f: &Flat, from: u32, to: u32) {
        let left = self.standing(f.actor.as_deref(), from, to);
        let shut: u32 = left.iter().map(|(a, b)| b - a).sum();
        if shut == 0 {
            return;
        }
        let long = self.ways.iter().any(|w| {
            let under = w.flat.actor == f.actor && w.from < to && w.to > from;
            under && !w.bodies.is_empty() && !w.walked()
        });
        let (lost, why) = match (shut < to - from, long) {
            (true, false) => (
                false,
                "the mouth moves only while an animation on the Body track plays",
            ),
            (true, true) => (
                false,
                "part of the way what the Body track plays is longer than an animation can be, and the mouth stays shut",
            ),
            (false, false) => (
                true,
                "the mouth is laid over an animation, and the Body track has none under it",
            ),
            (false, true) => (
                true,
                "what the Body track plays under it is longer than an animation can be",
            ),
        };
        self.limit(&f.clip, lost, why);
    }

    // The rest.

    /// `f` is the `nth` of the clips laid out.
    fn clip(&mut self, nth: usize, f: &Flat) {
        let (from, to) = (tick(f.start), tick(f.end));
        let object = self.object(f);
        // The content time it starts at.
        let begins = f.content(f.start);
        let clip = &f.clip;
        let own_speed = clip.speed == 1.0 && f.scale == 1.0;
        let who = object.as_deref().unwrap_or("none");
        match &clip.what {
            // These have been laid out already.
            What::Camera(_) | What::Move(_) | What::Weapon(_) | What::Sequence(_) => {}
            What::Body(body) => {
                self.body(f, body, who, from, to, own_speed);
            }
            What::Face(face) => {
                if let Some(expression) = &face.expression {
                    let set = |weight: u32, over: u32| {
                        format!(
                            "(unit_set_emotional_state {who} {} {weight} {over})",
                            quoted(expression)
                        )
                    };
                    self.call(from, Turn::Start, set(1, clip.fade_in.ticks));
                    let go = clip.fade_out.ticks.min(to - from);
                    self.call(to - go, Turn::End, set(0, go));
                }
                if talks(f) {
                    self.mouth(f, from, to);
                }
            }
            What::Dialogue(l) => {
                let speaker = l.speaker.as_deref().or(f.actor.as_deref());
                let cast = self.player.cast().iter();
                let object = speaker
                    .and_then(|s| cast.clone().find(|a| a.name == s))
                    .map_or("none", |a| a.object.as_str());
                let by_face = self.says.iter().find(|s| s.nth == nth && s.face());
                let sound = match by_face.map(|s| s.shut) {
                    Some(shut) => {
                        if shut > 0 {
                            self.limit(
                                clip,
                                false,
                                "a Face clip has the say in the mouth, which stays shut for the rest of the line",
                            );
                        }
                        self.quiet(&l.sound)
                    }
                    None => l.sound.clone(),
                };
                self.call(
                    from,
                    Turn::Start,
                    format!("(sound_impulse_start {} {object} 1)", quoted(&sound)),
                );
                self.whole_sound(f, begins, own_speed);
                if !l.subtitle.trim().is_empty() {
                    let name = self.subtitle(l.subtitle.trim());
                    let seconds = num(f64::from(to - from) / f64::from(RATE));
                    self.call(
                        from,
                        Turn::Start,
                        format!("(cinematic_subtitle {name} {seconds})"),
                    );
                }
            }
            What::Sound(s) => match &s.source {
                SoundSource::Mix { mix } => {
                    let level = |t: f64| gain(s.volume_db.at(f.content(t))) * f.weight(t);
                    self.mix(f, mix, level, from, to);
                }
                SoundSource::Tag {
                    sound,
                    looped: false,
                } => {
                    let scale = num(gain(s.volume_db.at(begins)));
                    self.call(
                        from,
                        Turn::Start,
                        format!("(sound_impulse_start {} none {scale})", quoted(sound)),
                    );
                    self.whole_sound(f, begins, own_speed);
                    if s.volume_db.is_keyed() {
                        self.limit(clip, false, "it keeps the volume it starts with");
                    }
                }
                SoundSource::Tag {
                    sound,
                    looped: true,
                } => self.looped(f, sound, from, to),
            },
            What::Light(l) => self.light(f, l),
            What::Effect(e) => {
                let call = match &e.spot {
                    Spot::Actor { actor, marker } => {
                        let object = self
                            .player
                            .cast()
                            .iter()
                            .find(|a| a.name == *actor)
                            .map_or("none", |a| a.object.as_str());
                        format!(
                            "(effect_new_on_object_marker {} {object} {})",
                            quoted(&e.effect),
                            quoted(marker)
                        )
                    }
                    Spot::Flag { flag } => format!("(effect_new {} {flag})", quoted(&e.effect)),
                    Spot::Place { position, turn } => {
                        if position.is_keyed() || turn.is_keyed() {
                            self.limit(clip, false, "it stays where it starts");
                        }
                        let [yaw, pitch, _] = turn.at(begins);
                        let flag = self.flag(position.at(begins), yaw, pitch);
                        format!("(effect_new {} {flag})", quoted(&e.effect))
                    }
                };
                self.call(from, Turn::Start, call);
                if clip.fade_in.ticks > 0 || clip.fade_out.ticks > 0 {
                    self.limit(clip, false, "it isn't faded");
                }
                if !own_speed || begins != 0.0 {
                    self.limit(clip, false, "it plays from its start, at its own speed");
                }
            }
            What::Title(t) => {
                self.call(
                    from,
                    Turn::Start,
                    format!("(cinematic_set_title {})", t.title),
                );
                if self
                    .titles
                    .iter()
                    .any(|other| other.name.eq_ignore_ascii_case(&t.title))
                {
                    return;
                }
                // Its own length, which may run past the last shot.
                let long = |ticks: f64| (ticks * f.scale / f64::from(RATE)) as f32;
                let (come, go) = (
                    f64::from(clip.fade_in.ticks),
                    f64::from(clip.fade_out.ticks),
                );
                self.titles.push(Title {
                    name: t.title.clone(),
                    text: t.text.clone(),
                    tick: from,
                    seconds: [
                        long(come),
                        long((f64::from(clip.len) - come - go).max(0.0)),
                        long(go),
                    ],
                });
            }
            What::Fade(c) => {
                let [r, g, b] = c.colour.map(num);
                let (come, go) = (clip.fade_in.ticks, clip.fade_out.ticks.min(to - from));
                self.call(from, Turn::Start, format!("(fade_out {r} {g} {b} {come})"));
                self.call(to - go, Turn::End, format!("(fade_in {r} {g} {b} {go})"));
                if c.amount != Keyed::Fixed(1.0) {
                    self.limit(clip, false, "it goes all the way to the colour");
                }
            }
            What::TimeOfDay(d) => {
                self.call(from, Turn::Start, "(time_of_day_speed 0)".into());
                self.steps(
                    from,
                    to,
                    |t| num(d.hour.at(f.content(f64::from(t))).rem_euclid(24.0)),
                    |hour| format!("(time_of_day_set {hour})"),
                );
            }
            What::Event(e) => {
                // A nested one that starts part way in has passed its call.
                if f.start == f.origin {
                    let call = e.call.trim().to_owned();
                    self.calls.push((from, Turn::Start, call, true));
                }
                if e.call.contains("(sleep") {
                    self.limit(clip, false, "everything after it waits for it");
                }
            }
        }
    }

    /// Notes what a sound that plays whole loses.
    fn whole_sound(&mut self, f: &Flat, begins: f64, own_speed: bool) {
        if begins != 0.0 || !own_speed {
            self.limit(&f.clip, false, "it plays from its start, at its own speed");
        }
        if f.clip.fade_in.ticks > 0 || f.clip.fade_out.ticks > 0 {
            self.limit(&f.clip, false, "it isn't faded, and plays to its own end");
        }
    }

    /// The name of the string for `text`, one for the same words.
    fn subtitle(&mut self, text: &str) -> String {
        if let Some(s) = self.subtitles.iter().find(|s| s.text == text) {
            return s.name.clone();
        }
        let name = format!("{}_line_{}", self.doc.script, self.subtitles.len() + 1);
        self.subtitles.push(Subtitle {
            name: name.clone(),
            text: text.to_owned(),
        });
        name
    }

    /// A sound the build makes of a project, as loud as `level` at a main
    /// time. Clips that sound the same share one.
    fn mix(&mut self, f: &Flat, mix: &str, level: impl Fn(f64) -> f64, from: u32, to: u32) {
        if from >= to {
            return;
        }
        let gains = (0..=to - from)
            .map(|i| level((f.start + f64::from(i)).min(f.end)))
            .collect();
        let mut sound = Mixed {
            tag: String::new(),
            mix: mix.to_owned(),
            from: (f.content(f.start) / f64::from(RATE)).max(0.0),
            gains,
        };
        let same =
            |s: &&Mixed| (&s.mix, s.from, &s.gains) == (&sound.mix, sound.from, &sound.gains);
        sound.tag = match self.sounds.iter().find(same) {
            Some(made) => made.tag.clone(),
            None => self.sound_path(&sound),
        };
        let call = format!("(sound_impulse_start {} none 1)", quoted(&sound.tag));
        self.call(from, Turn::Start, call);
        if !self.sounds.iter().any(|s| s.tag == sound.tag) {
            self.sounds.push(sound);
        }
        if f.clip.speed != 1.0 || f.scale != 1.0 {
            self.limit(&f.clip, false, "it plays at its own speed");
        }
    }

    /// A path for a new sound: the script's folder, and the project's name.
    fn sound_path(&self, sound: &Mixed) -> String {
        let file = sound.file();
        let leaf = file.rsplit(['/', '\\']).next().unwrap_or(&file);
        let leaf = script_name(leaf.split('.').next().unwrap_or(leaf));
        self.path(&leaf, |path| self.has_sound(path))
    }

    /// Whether the build makes a sound of this path already.
    fn has_sound(&self, path: &str) -> bool {
        let made = self.sounds.iter().map(|s| &s.tag);
        made.chain(self.quiet.iter().map(|q| &q.tag))
            .any(|tag| tag == path)
    }

    /// The path of a sound like `of` that moves no mouth: one for as many
    /// lines as say it.
    fn quiet(&mut self, of: &str) -> String {
        let same = |q: &&Quiet| q.of.eq_ignore_ascii_case(of);
        if let Some(made) = self.quiet.iter().find(same) {
            return made.tag.clone();
        }
        let leaf = script_name(of.rsplit(['/', '\\']).next().unwrap_or(of));
        let tag = self.path(&leaf, |path| self.has_sound(path));
        self.quiet.push(Quiet {
            tag: tag.clone(),
            of: of.to_owned(),
        });
        tag
    }

    /// A path in the script's folder that isn't taken.
    fn path(&self, leaf: &str, taken: impl Fn(&str) -> bool) -> String {
        let path = format!("cinematics\\{}\\{leaf}", self.doc.script);
        let mut n = 1;
        loop {
            let path = if n == 1 {
                path.clone()
            } else {
                format!("{path}_{n}")
            };
            if !taken(&path) {
                return path;
            }
            n += 1;
        }
    }

    /// A call at the start and each time a sampled value changes.
    fn steps(
        &mut self,
        from: u32,
        to: u32,
        value: impl Fn(u32) -> String,
        call: impl Fn(&str) -> String,
    ) {
        let mut last = None;
        for t in (from..to).step_by(SAMPLE as usize) {
            let now = value(t);
            if last.as_ref() != Some(&now) {
                self.call(t, Turn::Start, call(&now));
                last = Some(now);
            }
        }
    }

    fn looped(&mut self, f: &Flat, sound: &str, from: u32, to: u32) {
        let What::Sound(s) = &f.clip.what else { return };
        let sound = quoted(sound);
        let scale = |t: u32| {
            let t = f64::from(t).clamp(f.start, f.end);
            num(gain(s.volume_db.at(f.content(t))) * f.weight(t))
        };
        let mut started = false;
        for t in (from..to).step_by(SAMPLE as usize) {
            let now = scale(t);
            if !started {
                self.call(
                    t,
                    Turn::Start,
                    format!("(sound_looping_start {sound} none {now})"),
                );
                started = true;
            } else if now != scale(t - SAMPLE) {
                self.call(
                    t,
                    Turn::Start,
                    format!("(sound_looping_set_scale {sound} {now})"),
                );
            }
        }
        self.call(to, Turn::End, format!("(sound_looping_stop {sound})"));
        if f.clip.speed != 1.0 || f.scale != 1.0 {
            self.limit(&f.clip, false, "it plays at its own speed");
        }
    }

    /// What of `from` to `to` an actor's walks leave: a body clip plays it
    /// by itself, and a mouth stays shut there.
    fn standing(&self, actor: Option<&str>, from: u32, to: u32) -> Vec<(u32, u32)> {
        standing(&self.ways, actor, from, to)
    }

    fn body(&mut self, f: &Flat, body: &Body, who: &str, from: u32, to: u32, own_speed: bool) {
        let standing = self.standing(f.actor.as_deref(), from, to);
        if !own_speed && !standing.is_empty() {
            self.limit(&f.clip, false, "it plays at its own speed");
        }
        // Another clip that takes the body over stops this one by itself.
        let taken_over = self.player.flat().iter().any(|o| {
            o.kind == Kind::Body
                && o.actor == f.actor
                && !std::ptr::eq(o, f)
                && o.start <= f.end
                && o.end > f.end
        });
        match body {
            Body::Animation {
                graph,
                animation,
                looped,
                anchor,
            } => {
                let (graph, animation) = (quoted(graph), quoted(animation));
                for (a, b) in standing {
                    let blend = a == from && f.clip.fade_in.ticks > 0;
                    let frame = tick(f.content(f64::from(a).max(f.start)));
                    let call = match (anchor, *looped, frame) {
                        (Some(a), ..) => {
                            let again = if *looped { "_loop" } else { "" };
                            format!(
                                "(custom_animation_relative{again} {who} {graph} {animation} {blend} {})",
                                a.object
                            )
                        }
                        (None, true, _) => {
                            format!("(custom_animation_loop {who} {graph} {animation} {blend})")
                        }
                        (None, false, 0) => {
                            format!("(custom_animation {who} {graph} {animation} {blend})")
                        }
                        (None, false, _) => format!(
                            "(unit_custom_animation_at_frame {who} {graph} {animation} {blend} {frame})"
                        ),
                    };
                    self.call(a, Turn::Start, call);
                    if *looped && frame > 0 {
                        self.limit(&f.clip, false, "a looped animation starts at its start");
                    } else if anchor.is_some() && frame > 0 {
                        self.limit(
                            &f.clip,
                            false,
                            "an animation played from an object starts at its start",
                        );
                    }
                    let fades = b == to && f.clip.fade_out.ticks > 0;
                    if blend || fades {
                        self.limit(&f.clip, false, "the game blends it over its own time");
                    }
                    // A walk that starts before the end takes the body over.
                    if b == to && !taken_over {
                        self.call(b, Turn::End, format!("(unit_stop_custom_animation {who})"));
                    }
                }
            }
            Body::Recording { recording } => {
                self.call(
                    from,
                    Turn::Start,
                    format!("(recording_play {who} {recording})"),
                );
                if f.content(f.start) != 0.0 {
                    self.limit(&f.clip, false, "a recording plays from its start");
                }
                if standing != [(from, to)] {
                    self.limit(&f.clip, false, "a walk shows over it");
                }
                self.call(to, Turn::End, format!("(recording_kill {who})"));
            }
        }
    }
}

/// Decibels as the factor a sound call takes, 1 at its own volume.
fn gain(db: f64) -> f64 {
    if db.is_finite() {
        libm::pow(10.0, db / 20.0)
    } else {
        0.0
    }
}

impl Compiled {
    /// The limits as lines for a person, the lost ones first.
    pub fn limits_text(&self) -> String {
        let mut text = String::new();
        for lost in [true, false] {
            for l in self.limits.iter().filter(|l| l.lost == lost) {
                let kind = l.kind.map_or("Timeline", Kind::name);
                let how = if lost {
                    "not played"
                } else {
                    "not quite the same"
                };
                // Writing to a string can't fail.
                let _ = writeln!(text, "{kind}: {how}: {}", l.why);
            }
        }
        text
    }
}
