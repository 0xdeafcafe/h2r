use crate::*;

const HISTORY_DEPTH: usize = 200;

impl History {
    pub fn new(film: Film) -> Self {
        Self {
            film,
            past: Vec::new(),
            future: Vec::new(),
        }
    }

    pub fn film(&self) -> &Film {
        &self.film
    }

    /// Apply and validate a command as one undo step.
    pub fn apply(&mut self, label: &str, command: Command) -> Result<(), String> {
        let mut next = self.film.clone();
        apply(&mut next, command)?;
        next.check()?;
        if next != self.film {
            let previous = std::mem::replace(&mut self.film, next);
            self.past.push((label.to_owned(), previous));
            if self.past.len() > HISTORY_DEPTH {
                self.past.remove(0);
            }
            self.future.clear();
        }
        Ok(())
    }

    pub fn undo(&mut self) -> Option<&str> {
        let (label, previous) = self.past.pop()?;
        let next = std::mem::replace(&mut self.film, previous);
        self.future.push((label, next));
        self.future.last().map(|(label, _)| label.as_str())
    }

    pub fn redo(&mut self) -> Option<&str> {
        let (label, next) = self.future.pop()?;
        let previous = std::mem::replace(&mut self.film, next);
        self.past.push((label, previous));
        self.past.last().map(|(label, _)| label.as_str())
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.past.last().map(|(label, _)| label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.future.last().map(|(label, _)| label.as_str())
    }
}

fn apply(film: &mut Film, command: Command) -> Result<(), String> {
    match command {
        Command::Batch(commands) => {
            for command in commands {
                apply(film, command)?;
            }
        }
        Command::Name(name) => film.name = name,
        Command::Backdrop(backdrop) => film.backdrop = backdrop,
        Command::Range(span) => film.range = span,
        Command::BlackBars(bars) => film.black_bars = bars,
        Command::Subtitles(on) => film.subtitles = on,
        Command::CutsOnWords(on) => film.cuts_on_words = on,
        Command::SetLook(look) => {
            let lights = lights_for(look, Place::default());
            for (i, mut light) in lights.into_iter().enumerate() {
                if let Some(old) = film.lights.get_mut(i) {
                    light.id = old.id;
                    *old = light;
                } else {
                    light.id = film.next_id();
                    film.lights.push(light);
                }
            }
            film.look = Some(look);
        }
        Command::PutPerson(item) => put(&mut film.people, item, |item| item.id),
        Command::PutProp(item) => put(&mut film.props, item, |item| item.id),
        Command::PutLight(item) => put(&mut film.lights, item, |item| item.id),
        Command::PutShot(item) => put(&mut film.shots, item, |item| item.id),
        Command::PutLine(item) => put(&mut film.lines, item, |item| item.id),
        Command::PutSound(item) => put(&mut film.sounds, item, |item| item.id),
        Command::PutMusic(item) => put(&mut film.music, item, |item| item.id),
        Command::PutRecording(item) => put(&mut film.recordings, item, |item| item.id),
        Command::PutTitle(item) => put(&mut film.titles, item, |item| item.id),
        Command::PutFade(item) => put(&mut film.fades, item, |item| item.id),
        Command::Remove(id) => remove(film, id)?,
        Command::ReplaceShots(shots) => film.shots = shots,
        Command::CutForMe => film.shots = cut_for_me(film)?,
        Command::MoveCut {
            shot,
            to,
            tolerance,
        } => {
            let time = if film.cuts_on_words {
                snap_to_word(film, to, tolerance).unwrap_or(to)
            } else {
                to
            };
            move_cut(film, shot, time)?;
        }
        Command::SnapCut {
            shot,
            near,
            tolerance,
        } => {
            let time = snap_to_word(film, near, tolerance)
                .ok_or("There is no timed word close enough for this cut")?;
            move_cut(film, shot, time)?;
        }
    }
    Ok(())
}

fn move_cut(film: &mut Film, id: Id, to: f64) -> Result<(), String> {
    let shot = film
        .shots
        .iter_mut()
        .find(|shot| shot.id == id)
        .ok_or("That shot is missing")?;
    shot.at = to;
    Ok(())
}

fn put<T>(items: &mut Vec<T>, item: T, id: impl Fn(&T) -> Id) {
    if let Some(old) = items.iter_mut().find(|old| id(old) == id(&item)) {
        *old = item;
    } else {
        items.push(item);
    }
}

fn delete<T>(items: &mut Vec<T>, id: Id, identify: impl Fn(&T) -> Id) -> bool {
    let before = items.len();
    items.retain(|item| identify(item) != id);
    items.len() != before
}

fn remove(film: &mut Film, id: Id) -> Result<(), String> {
    if delete(&mut film.people, id, |item| item.id) {
        film.lines.retain(|line| line.person != id);
        for shot in &mut film.shots {
            match &mut shot.camera {
                ShotCamera::Manual { camera, .. } => clear_focus(&mut camera.focus, id),
                ShotCamera::Suggested {
                    subject,
                    other,
                    changes,
                    ..
                } => {
                    clear_id(subject, id);
                    clear_id(other, id);
                    clear_focus(&mut changes.focus, id);
                }
            }
        }
        for person in &mut film.people {
            person.actions.retain(|action| match &action.what {
                ActionKind::Hug { person } => *person != id,
                ActionKind::Look { target } | ActionKind::Reach { target, .. } => {
                    !matches!(target, Target::Person { id: target, .. } if *target == id)
                }
                _ => true,
            });
        }
        return Ok(());
    }

    if delete(&mut film.props, id, |item| item.id) {
        for person in &mut film.people {
            person.actions.retain(|action| match &action.what {
                ActionKind::Look { target } | ActionKind::Reach { target, .. } => {
                    !matches!(target, Target::Prop { id: target, .. } if *target == id)
                }
                _ => true,
            });
        }
        return Ok(());
    }

    if delete(&mut film.recordings, id, |item| item.id) {
        let is_recording = |source: &AudioSource| matches!(source, AudioSource::Recording { id: source } if *source == id);
        for line in &mut film.lines {
            line.takes.retain(|take| *take != id);
            if line.audio.as_ref().is_some_and(is_recording) {
                line.audio = None;
            }
        }
        film.sounds.retain(|cue| !is_recording(&cue.source));
        film.music.retain(|cue| !is_recording(&cue.source));
        return Ok(());
    }

    if delete(&mut film.lights, id, |item| item.id)
        || delete(&mut film.shots, id, |item| item.id)
        || delete(&mut film.lines, id, |item| item.id)
        || delete(&mut film.sounds, id, |item| item.id)
        || delete(&mut film.music, id, |item| item.id)
        || delete(&mut film.titles, id, |item| item.id)
        || delete(&mut film.fades, id, |item| item.id)
    {
        return Ok(());
    }
    Err(format!("Item {id} is missing from the film"))
}

fn clear_focus(focus: &mut Option<Focus>, id: Id) {
    if let Some(focus) = focus {
        clear_id(&mut focus.on, id);
    }
}

fn clear_id(slot: &mut Option<Id>, id: Id) {
    if *slot == Some(id) {
        *slot = None;
    }
}
