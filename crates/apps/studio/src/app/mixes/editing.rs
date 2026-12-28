//! Timeline and sample edits shared by the Sound screen and its calls.
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sound_edit::fx::{Effect, SampleEdit};
use sound_edit::mixdown::{Output, label_waves_of};
use sound_edit::project::{Edge, On, QuietScan, Ripple, Selection, zero_crossing};
use sound_edit::{Audio, Mixer, Project, Wave};

use super::{App, Mix, open::key_of};

/// A change that can be kept as one step from the screen or the agent API.
#[derive(Clone, Debug, PartialEq)]
pub enum Editing {
    Label {
        id: Option<u64>,
        from: u64,
        to: u64,
        text: String,
    },
    RemoveLabel(u64),
    Repeat {
        on: Option<On>,
        copies: usize,
        ripple: Ripple,
    },
    Align {
        clips: Vec<u64>,
        edge: Edge,
        at: u64,
    },
    Join(Vec<u64>),
    Convert {
        clip: u64,
        rate: Option<u32>,
        channels: Option<u16>,
    },
    Quiet {
        selection: Selection,
        threshold_db: f64,
        minimum: u64,
        /// Leave this much silence when present. Without it, split at each edge.
        keep: Option<u64>,
    },
    Samples {
        clip: u64,
        edit: SampleEdit,
    },
}

impl Mix {
    pub(super) fn editing(&mut self, edit: Editing, run: Option<u64>) -> Result<Vec<u64>, String> {
        match edit {
            Editing::Label { id, from, to, text } => {
                let id = self.step("Label", run, |p| p.set_label(id, from, to, &text))?;
                Ok(vec![id])
            }
            Editing::RemoveLabel(id) => {
                self.step("Remove label", run, |p| {
                    p.remove_mark(id)?;
                    if let Some(target) = &mut p.target {
                        target.labels.retain(|&label| label != id);
                    }
                    Ok(())
                })?;
                Ok(Vec::new())
            }
            Editing::Repeat { on, copies, ripple } => {
                let on = on.unwrap_or_else(|| self.on());
                let ids = self.step("Repeat audio", run, |p| p.repeat_audio(&on, copies, ripple))?;
                self.stretch = None;
                self.picked.clone_from(&ids);
                Ok(ids)
            }
            Editing::Align { clips, edge, at } => {
                self.step("Align clips", run, |p| p.align_clips(&clips, edge, at))?;
                Ok(clips)
            }
            Editing::Join(ids) => self.join_clips(&ids, run).map(|id| vec![id]),
            Editing::Convert { clip, rate, channels } => {
                self.convert_clip(clip, rate, channels, run).map(|id| vec![id])
            }
            Editing::Quiet { selection, threshold_db, minimum, keep } => {
                let quiet = self.find_quiet(&selection, threshold_db, minimum)?;
                if let Some(keep) = keep {
                    self.cutting("Shorten silence", run, |p| p.shorten_quiet(&selection, &quiet, keep))?;
                } else {
                    self.cutting("Split at silence", run, |p| p.split_at_quiet(&selection, &quiet))?;
                }
                Ok(Vec::new())
            }
            Editing::Samples { clip, edit } => {
                edit.check_at_rate(self.rate())?;
                if edit.end() > self.project().clip(clip)?.frames() {
                    return Err("the sample edit goes past the end of the clip".into());
                }
                let name = match &edit {
                    SampleEdit::Draw { .. } => "Draw samples",
                    SampleEdit::SpectralGain { .. } => "Spectral gain",
                };
                self.step(name, run, |p| {
                    p.clip_mut(clip)?.effects.insert(Effect::SampleEdit { edit }, None)
                })?;
                Ok(vec![clip])
            }
        }
    }

    /// A quiet crossing near a project frame, from the samples the clip is
    /// playing. The caller can snap either edge of a selection.
    pub fn zero_at(&self, clip: u64, at: u64, reach: u64) -> Result<u64, String> {
        let clip = self.project().clip(clip)?;
        if !(clip.at..=clip.end()).contains(&at) {
            return Err("the frame is outside the clip".into());
        }
        if reach > u64::from(self.rate()) {
            return Err("look for a crossing within one second".into());
        }
        let at = at - clip.at;
        let from = at.saturating_sub(reach + 1);
        let to = at.saturating_add(reach + 1).min(clip.frames());
        let frames = (to - from) as usize;
        let mixer = self.mixer().ok_or("the clip is still being read")?;
        let samples = match mixer.clip_samples(clip.id, from, frames) {
            Some(samples) => samples,
            None if clip.effects.active().next().is_none() => {
                let audio = self.pool.get(&clip.source).ok_or("the clip is still being read")?;
                audio.stereo((clip.from + from) as usize, frames)
            }
            None => return Err("play the clip first so its effects can be heard".into()),
        };
        let window = Audio::new(2, self.rate(), samples)?;
        let crossing = zero_crossing(&window, (at - from) as usize, reach as usize);
        Ok(clip.at + from + crossing as u64)
    }

    /// The samples of the selected tracks, with their own effects and levels.
    fn find_quiet(
        &self,
        selection: &Selection,
        threshold_db: f64,
        minimum: u64,
    ) -> Result<Vec<std::ops::Range<u64>>, String> {
        let mut scan = QuietScan::new(selection.from, threshold_db, minimum)?;
        if selection.from >= selection.to || selection.to > self.end() {
            return Err("pick a stretch inside the sound".into());
        }
        if selection.tracks.is_empty() {
            return Err("pick a track to measure".into());
        }
        let mut project = self.project().as_heard();
        for &id in &selection.tracks {
            project.track(id)?;
        }
        project.tracks.retain(|t| selection.tracks.contains(&t.id));
        project.effects = Default::default();
        project.gain_db = 0.0;
        project.volume = Default::default();
        let mut mixer = self.analysis_mixer(&project)?;
        mixer.seek(selection.from)?;
        let mut block = [0.0; 4096];
        let width = block.len() / 2;
        while mixer.position() < selection.to {
            let count = (selection.to - mixer.position()).min(width as u64) as usize;
            let block = &mut block[..count * 2];
            mixer.render(block);
            scan.push(block.as_chunks::<2>().0);
        }
        Ok(scan.finish())
    }

    fn analysis_mixer(&self, project: &Project) -> Result<Mixer, String> {
        let mut mixer = self.mixer().ok_or("the sound is still being read")?.clone();
        mixer.update(project, &self.pool)?;
        mixer.seek(0)?;
        Ok(mixer)
    }

    /// Insert generated audio into the same local source pool as imports.
    pub(super) fn put_generated(
        &mut self,
        name: &str,
        wave: Wave,
        track: Option<u64>,
        at: u64,
    ) -> Result<u64, String> {
        let id = self.commit_wave("Generate audio", name, wave, None, |p, key| {
            let track = match track {
                Some(track) => track,
                None => p.add_track(name),
            };
            let clip = p.insert_clip(track, key, at)?;
            p.clip_mut(clip)?.name = name.to_owned();
            Ok(clip)
        })?;
        self.stretch = None;
        self.picked = vec![id];
        Ok(id)
    }

    fn commit_wave(
        &mut self,
        step: &str,
        name: &str,
        wave: Wave,
        run: Option<u64>,
        change: impl FnOnce(&mut Project, &str) -> Result<u64, String>,
    ) -> Result<u64, String> {
        let mut project = self.project().clone();
        let key = key_of(name, &wave);
        let mut pool = self.pool.clone();
        if let Some(old) = self.waves.get(&key)
            && **old != wave
        {
            return Err("two different source files have the same name".into());
        }
        if !project.sources.contains_key(&key) {
            pool.add(&mut project, &key, &format!("{key}.wav"), &wave, &[])?;
        }
        let clip = change(&mut project, &key)?;
        let former = std::mem::replace(&mut self.pool, pool);
        let result = self.step(step, run, |p| {
            *p = project;
            Ok(clip)
        });
        if result.is_err() {
            self.pool = former;
        } else {
            self.waves.entry(key).or_insert_with(|| Arc::new(wave));
        }
        result
    }

    /// Change the source format of one clip while keeping its placement and
    /// effects. Other clips still play the original source.
    fn convert_clip(
        &mut self, id: u64, rate: Option<u32>, channels: Option<u16>, run: Option<u64>,
    ) -> Result<u64, String> {
        let clip = self.project().clip(id)?;
        let source = self.pool.get(&clip.source).ok_or("the clip is still being read")?;
        let original_rate = self.waves.get(&clip.source).map_or(source.rate(), |wave| wave.rate);
        let rate = rate.unwrap_or(original_rate);
        let channels = channels.unwrap_or(source.channels() as u16);
        if rate == original_rate && channels == source.channels() as u16 {
            return Ok(id);
        }
        let wave = source.converted_wave(clip.from as usize, clip.len as usize, rate, channels)?;
        let name = format!("{} converted", clip.name);
        self.commit_wave("Convert clip", &name, wave, run, |p, key| {
            let clip = p.clip_mut(id)?;
            clip.source = key.to_owned();
            clip.from = 0;
            Ok(id)
        })
    }

    /// Render selected clips together before the track's effects, keeping
    /// gaps and overlaps as heard. The track still owns its effects and fader.
    fn join_clips(&mut self, ids: &[u64], run: Option<u64>) -> Result<u64, String> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        if ids.len() < 2 {
            return Err("pick two or more clips on one track to join".into());
        }
        let sel = self.project().span_of(&ids.iter().copied().collect::<Vec<_>>())?;
        let [track] = sel.tracks.as_slice() else {
            return Err("joined clips need the same track".into());
        };
        let track = *track;
        let mut single = self.project().track(track)?.clone();
        single.clips.retain(|clip| ids.contains(&clip.id));
        if single.clips.iter().any(|clip| clip.mute || clip.take) {
            return Err("choose audible clips that are outside a take group to join".into());
        }
        for clip in &mut single.clips {
            clip.at -= sel.from;
        }
        single.gain_db = 0.0;
        single.pan = 0.0;
        single.mute = false;
        single.solo = false;
        single.effects = Default::default();
        single.volume = Default::default();
        let mut project = self.project().as_heard();
        project.tracks = vec![single];
        project.effects = Default::default();
        project.gain_db = 0.0;
        project.volume = Default::default();

        let mut mixer = self.analysis_mixer(&project)?;
        let frames = usize::try_from(mixer.frames()).map_err(|_| "the joined sound is too long")?;
        let capacity = frames.checked_mul(2).ok_or("the joined sound is too long")?;
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(capacity).map_err(|_| "there is not enough memory to join these clips")?;
        let mut block = [0.0f32; 4096];
        let block_frames = block.len() / 2;
        let mut stereo = false;
        while (mixer.position() as usize) < frames {
            let n = (frames - mixer.position() as usize).min(block_frames) * 2;
            let buf = &mut block[..n];
            mixer.render(buf);
            for &[l, r] in buf.as_chunks::<2>().0 {
                stereo |= l != r;
                for sample in [l, r] {
                    let step = (sample * 32768.0).round();
                    if !(-32768.0..=32767.0).contains(&step) {
                        return Err("the joined sound would clip, turn the clips down first".into());
                    }
                    pcm.push(step as i16);
                }
            }
        }
        if !stereo {
            let mut first = true;
            pcm.retain(|_| {
                let keep = first;
                first = !first;
                keep
            });
        }
        let wave = Wave { channels: if stereo { 2 } else { 1 }, rate: self.rate(), pcm };
        let id = self.commit_wave("Join clips", "Joined", wave, run, |p, key| {
            for id in ids {
                p.remove_clip(id)?;
            }
            let clip = p.insert_clip(track, key, sel.from)?;
            p.clip_mut(clip)?.name = "Joined".into();
            Ok(clip)
        })?;
        self.stretch = None;
        self.picked = vec![id];
        Ok(id)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Write every labelled piece as a separate WAV, without overwriting an
    /// existing file. Returns the label, destination, and clipped samples.
    pub fn mix_export_labels(
        &mut self,
        mix: u64,
        labels: &[u64],
        output: Output,
        folder: &Path,
    ) -> Result<Vec<(u64, PathBuf, usize)>, String> {
        if self.mixes.get(mix)?.reading() != 0 {
            self.mix_finish(mix)?;
        }
        let sound = self.mixes.get(mix)?;
        let mixer = sound.mixer().ok_or("there is no sound to export")?.clone();
        let waves = label_waves_of(&mixer, labels, &output)?;
        hostfs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let mut written = Vec::new();
        let write_all = (|| {
            for (mark, rendered) in waves {
                let name = crate::app::slug::slug_of(&mark.text);
                let path = folder.join(format!("{name}-{}.wav", mark.id));
                let mut file = hostfs::File::create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                written.push((mark.id, path.clone(), rendered.clipped));
                file.write_all(&rendered.wave.to_wav()).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Ok(())
        })();
        if let Err(why) = write_all {
            for (_, path, _) in written {
                let _ = hostfs::remove_file(path);
            }
            return Err(why);
        }
        Ok(written)
    }
}
