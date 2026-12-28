use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File<T> {
    version: u32,
    film: T,
}

#[derive(Deserialize)]
struct Header {
    version: u32,
}

impl Span {
    pub fn contains(self, at: f64) -> bool {
        self.from <= at && at < self.to
    }

    pub fn duration(self) -> f64 {
        self.to - self.from
    }

    pub(crate) fn check(self) -> Result<(), String> {
        require(
            nonnegative(self.from) && self.to.is_finite() && self.from < self.to,
            "The start and end must be finite, and the end must come after the start",
        )
    }
}

impl Film {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            backdrop: Backdrop::NeonGrid,
            people: Vec::new(),
            props: Vec::new(),
            lights: lights_for(Look::Studio, Place::default()),
            look: Some(Look::Studio),
            shots: Vec::new(),
            lines: Vec::new(),
            sounds: Vec::new(),
            music: Vec::new(),
            recordings: Vec::new(),
            titles: Vec::new(),
            black_bars: false,
            subtitles: true,
            cuts_on_words: true,
            range: Span {
                from: 0.0,
                to: 10.0,
            },
            fades: Vec::new(),
        }
    }

    pub fn open(text: &str) -> Result<Self, String> {
        let header: Header = serde_json::from_str(text)
            .map_err(|why| format!("The film file could not be read: {why}"))?;
        if header.version != VERSION {
            return Err(format!(
                "This film uses version {}, and this editor reads version {VERSION}",
                header.version
            ));
        }
        let File { film, .. }: File<Self> = serde_json::from_str(text)
            .map_err(|why| format!("The film file could not be read: {why}"))?;
        film.check()?;
        Ok(film)
    }

    pub fn save(&self) -> Result<String, String> {
        self.check()?;
        let mut text = serde_json::to_string_pretty(&File {
            version: VERSION,
            film: self,
        })
        .map_err(|why| format!("The film could not be saved: {why}"))?;
        text.push('\n');
        Ok(text)
    }

    pub fn next_id(&self) -> Id {
        let ids = self.all_ids();
        let top = ids.iter().copied().max().unwrap_or_default();
        top.checked_add(1).unwrap_or_else(|| {
            let used: BTreeSet<_> = ids.into_iter().collect();
            (1..)
                .find(|id| !used.contains(id))
                .expect("an ID fits in memory")
        })
    }

    pub(crate) fn all_ids(&self) -> Vec<Id> {
        self.people
            .iter()
            .map(|x| x.id)
            .chain(self.props.iter().map(|x| x.id))
            .chain(self.lights.iter().map(|x| x.id))
            .chain(self.shots.iter().map(|x| x.id))
            .chain(self.lines.iter().map(|x| x.id))
            .chain(self.sounds.iter().map(|x| x.id))
            .chain(self.music.iter().map(|x| x.id))
            .chain(self.recordings.iter().map(|x| x.id))
            .chain(self.titles.iter().map(|x| x.id))
            .chain(self.fades.iter().map(|x| x.id))
            .collect()
    }

    pub fn check(&self) -> Result<(), String> {
        require(!self.name.trim().is_empty(), "Give the film a name")?;
        self.range.check()?;
        let mut used = BTreeSet::new();
        for id in self.all_ids() {
            if id == 0 || !used.insert(id) {
                return Err(format!(
                    "The film has an invalid or repeated item number ({id})"
                ));
            }
        }
        match &self.backdrop {
            Backdrop::NeonGrid => {}
            Backdrop::PlainStage { colour } => check_colour(*colour)?,
            Backdrop::Level { level, place } => {
                require(!level.trim().is_empty(), "Pick a level for the backdrop")?;
                check_place(*place)?;
            }
        }
        for person in &self.people {
            self.check_person(person)
                .map_err(|why| format!("{}: {why}", person.name))?;
        }
        for prop in &self.props {
            require(!prop.model.trim().is_empty(), "Pick a model for the prop")?;
            check_place(prop.place)?;
            require(
                positive(prop.scale),
                "A prop's size must be greater than zero",
            )?;
        }
        for light in &self.lights {
            require(finite(light.position), "Put the light at a finite position")?;
            check_colour(light.colour)?;
            require(
                nonnegative(light.strength) && positive(light.reach),
                "A light needs a nonnegative strength and a reach greater than zero",
            )?;
        }
        self.check_shots()?;
        for recording in &self.recordings {
            require(
                recording.sample_rate > 0
                    && recording.channels > 0
                    && !recording.samples.is_empty()
                    && recording
                        .samples
                        .len()
                        .is_multiple_of(usize::from(recording.channels)),
                "A recording needs a sample rate, channels and whole samples",
            )?;
        }
        for line in &self.lines {
            self.check_person_ref(line.person)?;
            line.span.check()?;
            check_gain(line.gain)?;
            if let Some(audio) = &line.audio {
                self.check_audio(audio)?;
            }
            let mut end = 0.0;
            for word in &line.words {
                word.span.check()?;
                require(
                    word.span.from >= end && word.span.to <= line.span.duration() + 1e-9,
                    "Words must be in time order and fit within their line",
                )?;
                require(!word.text.trim().is_empty(), "A timed word needs text")?;
                end = word.span.to;
            }
            if let Some(mouth) = &line.mouth {
                mouth.check().map_err(|why| why.to_string())?;
                require(
                    mouth
                        .end()
                        .is_none_or(|end| end <= line.span.duration() + 1e-9),
                    "The mouth's timing must fit within its line",
                )?;
            }
            let mut takes = BTreeSet::new();
            for &id in &line.takes {
                self.check_audio(&AudioSource::Recording { id })?;
                require(takes.insert(id), "The line lists the same take twice")?;
            }
        }
        for cue in self.sounds.iter().chain(&self.music) {
            cue.span.check()?;
            self.check_audio(&cue.source)?;
            check_gain(cue.gain)?;
            require(
                nonnegative(cue.offset),
                "A sound's offset must be zero or later",
            )?;
        }
        for title in &self.titles {
            title.span.check()?;
        }
        for fade in &self.fades {
            fade.span.check()?;
            check_colour(fade.colour)?;
            require(
                unit(fade.from) && unit(fade.to),
                "A fade's opacity must be between zero and one",
            )?;
        }
        Ok(())
    }

    fn check_person(&self, person: &Person) -> Result<(), String> {
        require(
            !person.model.trim().is_empty(),
            "Pick a model for this person",
        )?;
        check_place(person.place)?;
        require(
            positive(person.head_height),
            "Head height must be greater than zero",
        )?;
        for animation in [&person.idle, &person.walk, &person.dance]
            .into_iter()
            .flatten()
        {
            check_animation(animation)?;
        }
        for action in &person.actions {
            action.span.check()?;
            match &action.what {
                ActionKind::Play { animation, speed } => {
                    check_animation(animation)?;
                    require(
                        positive(*speed),
                        "An animation needs a speed greater than zero",
                    )?;
                }
                ActionKind::Walk { mark, speed } => {
                    require(
                        finite(*mark) && positive(*speed),
                        "A walk needs a finite mark and a speed greater than zero",
                    )?;
                }
                ActionKind::Look { target } | ActionKind::Reach { target, .. } => {
                    self.check_target(target)?
                }
                ActionKind::Hug { person: target } => {
                    require(*target != person.id, "Pick someone else to hug")?;
                    self.check_person_ref(*target)?;
                }
                ActionKind::Face { .. } => {}
            }
        }

        let mut position = person.place.position;
        let mut end = 0.0;
        for action in crate::evaluation::walks(person) {
            let ActionKind::Walk { mark, speed } = action.what else {
                continue;
            };
            require(action.span.from >= end, "Give each walk its own time")?;
            require(
                crate::math::distance(position, mark) / speed <= action.span.duration() + 1e-9,
                "The walk needs more time to reach its mark at that speed",
            )?;
            position = mark;
            end = action.span.to;
        }
        Ok(())
    }

    fn check_shots(&self) -> Result<(), String> {
        let mut starts = Vec::new();
        for shot in &self.shots {
            require(nonnegative(shot.at), "A shot's start must be zero or later")?;
            starts.push(shot.at);
            if let Arrival::ThroughBlack { seconds } = shot.comes_in {
                require(
                    positive(seconds),
                    "Give the transition through black a length",
                )?;
            }
            match &shot.camera {
                ShotCamera::Manual { camera, push } => {
                    require(
                        finite(camera.position)
                            && finite(camera.target)
                            && camera.position != camera.target
                            && camera.roll.is_finite(),
                        "The camera needs a position and a different place to look",
                    )?;
                    check_fov(camera.fov)?;
                    self.check_lens(camera.focus, camera.shake)?;
                    if let Some(push) = push {
                        require(
                            finite(push.position)
                                && finite(push.target)
                                && push.position != push.target
                                && positive(push.seconds),
                            "A camera move needs an end view and a length",
                        )?;
                    }
                }
                ShotCamera::Suggested {
                    subject,
                    other,
                    changes,
                    ..
                } => {
                    for &id in [subject, other].into_iter().flatten() {
                        self.check_person_ref(id)?;
                    }
                    require(
                        subject.is_none() || subject != other,
                        "Pick two different people for the shot",
                    )?;
                    if let Some(fov) = changes.fov {
                        check_fov(fov)?;
                    }
                    require(
                        changes.roll.is_none_or(f64::is_finite),
                        "The camera roll must be finite",
                    )?;
                    self.check_lens(changes.focus, changes.shake)?;
                }
            }
        }
        starts.sort_by(f64::total_cmp);
        require(
            starts.windows(2).all(|pair| pair[0] != pair[1]),
            "Two shots cannot start at the same time",
        )
    }

    fn check_lens(&self, focus: Option<Focus>, shake: Option<Shake>) -> Result<(), String> {
        if let Some(focus) = focus {
            require(
                unit(focus.blur) && nonnegative(focus.distance),
                "Focus needs a nonnegative distance and blur between zero and one",
            )?;
            if let Some(id) = focus.on {
                self.check_person_ref(id)?;
            }
        }
        if let Some(shake) = shake {
            require(
                nonnegative(shake.shift) && nonnegative(shake.turn) && positive(shake.rate),
                "Camera shake needs nonnegative movement and a rate greater than zero",
            )?;
        }
        Ok(())
    }

    fn check_person_ref(&self, id: Id) -> Result<(), String> {
        if self.people.iter().any(|person| person.id == id) {
            Ok(())
        } else {
            Err(format!("Person {id} is missing from the film"))
        }
    }

    fn check_target(&self, target: &Target) -> Result<(), String> {
        match *target {
            Target::Point { position } => {
                require(finite(position), "The target position must be finite")
            }
            Target::Person { id, offset } => {
                self.check_person_ref(id)?;
                require(finite(offset), "The target offset must be finite")
            }
            Target::Prop { id, offset } => {
                require(
                    self.props.iter().any(|prop| prop.id == id),
                    &format!("Prop {id} is missing from the film"),
                )?;
                require(finite(offset), "The target offset must be finite")
            }
        }
    }

    fn check_audio(&self, source: &AudioSource) -> Result<(), String> {
        match source {
            AudioSource::Game { sound, .. } => require(
                !sound.trim().is_empty(),
                "Pick a sound from the local game content",
            ),
            AudioSource::Recording { id } => require(
                self.recordings.iter().any(|audio| audio.id == *id),
                &format!("Recording {id} is missing from the film"),
            ),
        }
    }
}

fn check_animation(animation: &Animation) -> Result<(), String> {
    match animation {
        Animation::Clip { graph, name, .. } => require(
            !graph.trim().is_empty() && !name.trim().is_empty(),
            "Pick an animation and its graph",
        ),
        Animation::Mocap { take } => require(!take.trim().is_empty(), "Pick a motion capture take"),
    }
}

fn check_place(place: Place) -> Result<(), String> {
    require(
        finite(place.position) && place.facing.is_finite(),
        "The place and facing must be finite",
    )
}

fn check_fov(fov: f64) -> Result<(), String> {
    require(
        fov.is_finite() && (1.0..179.0).contains(&fov),
        "The camera field of view must be at least one degree and below 179 degrees",
    )
}

fn check_colour(colour: Colour) -> Result<(), String> {
    require(
        colour.into_iter().all(unit),
        "Each colour channel must be between zero and one",
    )
}

fn check_gain(gain: f32) -> Result<(), String> {
    require(
        nonnegative(f64::from(gain)),
        "Volume must be finite and at least zero",
    )
}

pub(crate) fn require(ok: bool, why: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(why.to_owned()) }
}

fn finite(vector: Vec3) -> bool {
    vector.into_iter().all(f64::is_finite)
}
fn nonnegative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}
fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}
fn unit(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}
