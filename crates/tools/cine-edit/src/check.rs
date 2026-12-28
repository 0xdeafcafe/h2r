//! What a timeline must be to play.

use std::collections::BTreeSet;

use crate::doc::{Cinematic, KEYS_MAX, NAME_MAX, valid_name};
use crate::play;
use crate::timeline::{
    Body, Camera, Clip, Kind, Look, MAIN, Sequence, Shake, SoundSource, Spot, Stand, Timeline,
    Track, What,
};

/// The longest a sequence runs, ticks: over nine hours.
const TICKS_MAX: u32 = 1_000_000;
/// The least and the most a clip's speed is.
const SPEEDS: std::ops::RangeInclusive<f64> = 0.01..=100.0;

fn need(ok: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if ok { Ok(()) } else { Err(why()) }
}

fn finite(what: &str, v: &[f64]) -> Result<(), String> {
    need(v.iter().all(|x| x.is_finite()), || {
        format!("{what}: {v:?} is not finite")
    })
}

impl Timeline {
    /// Why this can't be played in `doc`, whose points and flags it names.
    pub(crate) fn check(&self, doc: &Cinematic) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for a in &self.cast {
            need(!a.name.trim().is_empty(), || {
                "the cast has somebody without a name".into()
            })?;
            need(names.insert(&a.name), || {
                format!("{:?} is in the cast twice", a.name)
            })?;
            finite(
                &format!("actor {:?}", a.name),
                &[&a.position[..], &[a.yaw]].concat(),
            )?;
            if let Some(tag) = &a.tag {
                let names = a
                    .tag_parts()
                    .is_some_and(|(group, path)| group.len() == 4 && !path.trim().is_empty());
                need(names, || {
                    format!(
                        "actor {:?}: a tag is a group and a path, bipd:objects\\..., not {tag:?}",
                        a.name
                    )
                })?;
                need(valid_name(&a.object), || {
                    format!(
                        "actor {:?}: the build can't name an object {:?}",
                        a.name, a.object
                    )
                })?;
            }
        }
        let mut ids = BTreeSet::new();
        let mut titles = BTreeSet::new();
        let odd = |name: &String| name == MAIN || name.trim().is_empty();
        need(!self.sequences.keys().any(odd), || {
            format!("a sequence can't be called {MAIN:?} or nothing")
        })?;
        for (name, sequence) in self.all_sequences() {
            let within = |e: String| {
                if name == MAIN {
                    e
                } else {
                    format!("sequence {name:?}: {e}")
                }
            };
            self.check_sequence(sequence, doc, &mut ids, &mut titles)
                .map_err(within)?;
        }
        if let Some(id) = ids.iter().find(|id| **id >= self.next_id) {
            return Err(format!("next_id {} is not past {id}", self.next_id));
        }
        // Follows every nested sequence, so it finds one inside itself.
        play::flatten(self).map(drop)
    }

    fn check_sequence(
        &self,
        s: &Sequence,
        doc: &Cinematic,
        ids: &mut BTreeSet<u64>,
        titles: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        let mut once = |id: u64| need(ids.insert(id), || format!("two things have the id {id}"));
        need(
            s.ticks() <= TICKS_MAX && s.content_end() <= TICKS_MAX,
            || format!("longer than {TICKS_MAX} ticks"),
        )?;
        for m in &s.marks {
            once(m.id)?;
            need(m.from <= m.to, || {
                format!("mark {:?} ends before it starts", m.text)
            })?;
        }
        need(s.marks.is_sorted_by_key(|m| m.from), || {
            "the marks are out of order".into()
        })?;
        if let Some(w) = s.work {
            need(w.from < w.to, || {
                format!("the work area is from {} to {}", w.from, w.to)
            })?;
        }
        for (i, t) in s.tracks.iter().enumerate() {
            once(t.id)?;
            let on = |e: String| format!("track {:?}: {e}", t.name);
            if let Some(folder) = t.within {
                let before = s.tracks[..i]
                    .iter()
                    .any(|f| f.id == folder && f.kind == Kind::Folder);
                need(before, || on(format!("no folder {folder} comes before it")))?;
            }
            if let Some(actor) = &t.actor {
                self.known(actor).map_err(on)?;
            }
            need(t.kind != Kind::Folder || t.clips.is_empty(), || {
                on("a folder holds no clips".into())
            })?;
            need(
                !t.kind.acts() || t.clips.is_empty() || s.actor_of(t.id).is_some(),
                || on("nobody is named to do this".into()),
            )?;
            need(t.clips.is_sorted_by_key(|c| c.at), || {
                on("the clips are out of order".into())
            })?;
            for c in &t.clips {
                once(c.id)?;
                self.check_clip(c, t, doc, titles)
                    .map_err(|e| on(format!("clip {:?}: {e}", c.name)))?;
            }
        }
        Ok(())
    }

    fn check_clip(
        &self,
        c: &Clip,
        track: &Track,
        doc: &Cinematic,
        titles: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        need(c.len > 0, || "it lasts no time".into())?;
        finite("from", &[c.from])?;
        need(SPEEDS.contains(&c.speed), || {
            format!(
                "speed {}: from {} to {}",
                c.speed,
                SPEEDS.start(),
                SPEEDS.end()
            )
        })?;
        let (fades_in, fades_out) = track.kind.fades();
        need(fades_in || c.fade_in.ticks == 0, || {
            format!("a {} clip has no fade in", track.kind.name())
        })?;
        need(fades_out || c.fade_out.ticks == 0, || {
            format!("a {} clip has no fade out", track.kind.name())
        })?;
        // A camera may be cut away from before it has arrived.
        need(
            track.kind == Kind::Camera || c.fade_in.ticks <= c.len,
            || "its fade in is longer than it is".into(),
        )?;
        need(c.fade_out.ticks <= c.len, || {
            "its fade out is longer than it is".into()
        })?;
        self.check_what(&c.what, track, doc)?;
        for t in &c.takes {
            finite("from", &[t.from])
                .and_then(|()| self.check_what(&t.what, track, doc))
                .map_err(|e| format!("take {:?}: {e}", t.name))?;
        }
        if let What::Title(t) = &c.what {
            need(valid_name(&t.title), || {
                format!(
                    "title {:?}: a name is 1 to {NAME_MAX} letters, digits, _ or -",
                    t.title
                )
            })?;
            need(titles.insert(t.title.to_ascii_lowercase()), || {
                format!("title {:?} is named twice", t.title)
            })?;
            need(t.text.chars().count() <= 255, || {
                "at most 255 characters".into()
            })?;
        }
        Ok(())
    }

    fn known(&self, actor: &str) -> Result<(), String> {
        need(self.actor(actor).is_some(), || {
            format!("nobody in the cast is {actor:?}")
        })
    }

    fn check_what(&self, what: &What, track: &Track, doc: &Cinematic) -> Result<(), String> {
        need(what.kind() == track.kind, || {
            format!(
                "a {} clip can't go on a {} track",
                what.kind().name(),
                track.kind.name()
            )
        })?;
        for (name, prop) in what.props() {
            need(prop.is_finite(), || format!("{name} is not finite"))?;
        }
        if let Some(path) = what.path() {
            path_array::Curve::new(path, false).map_err(|e| format!("its path: {e}"))?;
        }
        let flag = |name: &str| {
            need(doc.flag(name).is_some(), || {
                format!("no cutscene flag {name:?}")
            })
        };
        let filled =
            |name: &str, v: &str| need(!v.trim().is_empty(), || format!("it names no {name}"));
        let spot = |s: &Spot| match s {
            Spot::Place { .. } => Ok(()),
            Spot::Flag { flag: name } => flag(name),
            Spot::Actor { actor, .. } => self.known(actor),
        };
        match what {
            What::Camera(c) => self.check_camera(c, doc),
            What::Body(Body::Animation {
                graph,
                animation,
                anchor,
                ..
            }) => filled("animation graph", graph)
                .and_then(|()| filled("animation", animation))
                .and_then(|()| match anchor {
                    Some(a) => {
                        need(valid_name(&a.object), || {
                            format!(
                                "{:?} is not the name of an object to play it from",
                                a.object
                            )
                        })?;
                        finite("the place of what it is played from", &a.position)?;
                        finite("the turn of what it is played from", &[a.yaw])
                    }
                    None => Ok(()),
                }),
            What::Body(Body::Recording { recording }) => filled("recording", recording),
            What::Weapon(w) => w.weapon.as_deref().map_or(Ok(()), |w| filled("weapon", w)),
            What::Dialogue(l) => filled("sound", &l.sound)
                .and_then(|()| l.speaker.as_deref().map_or(Ok(()), |s| self.known(s)))
                .and_then(|()| {
                    need(l.subtitle.encode_utf16().count() <= 255, || {
                        "a subtitle has at most 255 characters".into()
                    })
                }),
            What::Sound(s) => match &s.source {
                SoundSource::Mix { mix } => filled("mix", mix),
                SoundSource::Tag { sound, .. } => filled("sound", sound),
            },
            What::Light(l) => spot(&l.spot),
            What::Effect(e) => filled("effect", &e.effect).and_then(|()| spot(&e.spot)),
            What::Event(e) => {
                let call = e.call.trim();
                need(call.starts_with('(') && call.ends_with(')'), || {
                    format!("a call is in brackets, as in a script, not {:?}", e.call)
                })
            }
            What::Fade(f) => finite("colour", &f.colour),
            What::Face(f) => {
                let mouth = f.mouth.as_ref().map_or(Ok(()), |m| m.check());
                mouth.map_err(|e| format!("the mouth's {e}"))
            }
            // `flatten` looks the sequence up.
            What::Sequence(_) | What::Move(_) | What::Title(_) | What::TimeOfDay(_) => Ok(()),
        }
    }

    fn check_camera(&self, c: &Camera, doc: &Cinematic) -> Result<(), String> {
        match &c.stand {
            Stand::Point { point } => {
                need(doc.point(point).is_some(), || {
                    format!("no camera point {point:?}")
                })?;
            }
            Stand::Recorded { anchor, keys, .. } => {
                need((1..=KEYS_MAX).contains(&keys.len()), || {
                    format!("{} keys (1 to {KEYS_MAX})", keys.len())
                })?;
                if let Some(a) = anchor {
                    need(doc.flag(a).is_some(), || {
                        format!("no cutscene flag {a:?} to anchor at")
                    })?;
                }
                let whole = keys.iter().all(|k| {
                    k.position
                        .iter()
                        .chain(&k.orientation)
                        .all(|v| v.is_finite())
                });
                need(whole, || "a key is not finite".into())?;
            }
            Stand::With {
                actor,
                offset,
                turn,
            } => {
                self.known(actor)?;
                finite("offset", offset)?;
                finite("turn", turn)?;
            }
            Stand::Keys { .. } | Stand::Path(_) => {}
        }
        match &c.look {
            Some(Look::Actor { actor, lift }) => {
                self.known(actor)?;
                finite("lift", &[*lift])?;
            }
            Some(Look::Flag { flag }) => {
                need(doc.flag(flag).is_some(), || {
                    format!("no cutscene flag {flag:?} to look at")
                })?;
            }
            Some(Look::Place { .. }) | None => {}
        }
        if let Some(Shake { rate, .. }) = &c.shake {
            need(rate.is_finite() && (0.0..=60.0).contains(rate), || {
                format!("shake {rate} times a second: 0 to 60")
            })?;
        }
        Ok(())
    }
}
