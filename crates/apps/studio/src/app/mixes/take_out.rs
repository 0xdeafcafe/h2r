//! Taking a take out of the sound it was added to, and what that leaves: the
//! takes after it are called one less, in their files, in the documents they
//! were made with and in the tabs that are open.
//!
//! ```text
//! rain-1.wav, rain-1.mix.yaml    taken out: the sound goes, its document is kept
//! rain-2.wav, rain-2.mix.yaml    is rain-1 from then on
//! out-rain-1.mix.yaml            the document that is kept, which goes nowhere
//! ```
//!
//! A part of a looping sound is taken out the same way (`loop_save`), and its
//! documents with it.
use sound_edit::{Project, Target};

use super::super::audition::sound_named;
use super::super::package_doc::{self, Moved};
use super::super::sound_replace::{package_dir_in, take_file};
use super::super::App;
use super::Mix;
use super::files::MIX;
use super::loop_save::Has;

/// A sound that a take is taken out of.
struct Of {
    has: Has,
    path: String,
    /// Where the files of a replacement of one of the level's are.
    stem: Option<String>,
}

/// The name, beside `stem`, that a document which goes nowhere is kept by.
fn aside(files: &[String], stem: &str) -> String {
    let (folder, name) = stem.rsplit_once('/').map_or(("", stem), |(folder, name)| (folder, name));
    let named = |n: usize| {
        let name = if n < 2 { format!("out-{name}") } else { format!("out{n}-{name}") };
        if folder.is_empty() { name } else { format!("{folder}/{name}") }
    };
    let free = |stem: &String| !files.contains(&format!("{stem}{MIX}"));
    (1..).map(named).find(free).unwrap_or_else(|| named(1))
}

impl Mix {
    /// What it goes into is called something else, or is there no longer. No
    /// step of its did that, so none takes it back.
    fn retarget(&mut self, now: &dyn Fn(&mut Option<Target>)) {
        let was = self.project().target.clone();
        now(&mut self.saved.target);
        self.history.each(|p| now(&mut p.target));
        self.takes = None;
        if self.project().target != was {
            self.run = None;
            let _ = self.settle();
        }
    }
}

impl App {
    /// Makes `moves` in `package`, and has every document of it, saved and
    /// open, go where `now` says. A saved one is then called what `place`
    /// says of where it goes and what it was called, less its ending; one
    /// that goes nowhere is kept beside.
    pub(super) fn mix_moved(
        &mut self,
        package: &str,
        mut moves: Vec<Moved>,
        now: &dyn Fn(&mut Option<Target>),
        place: &dyn Fn(&Target, &str) -> String,
    ) -> Result<(), String> {
        let data = self.data_root();
        let dir = package_dir_in(&data, package)?;
        let manifest = package_doc::manifest_of(&data, package).map_err(|e| e.to_string())?;
        let files: Vec<String> = manifest.items.into_iter().filter_map(|i| i.source).collect();
        let mut paths = Vec::new();
        for (file, stem) in files.iter().filter_map(|f| Some((f, f.strip_suffix(MIX)?))) {
            let path = dir.join(file);
            let said = |e: String| format!("{}: {e}", path.display());
            let text = hostfs::read_to_string(&path).map_err(|e| said(e.to_string()))?;
            let mut project = Project::from_yaml(&text).map_err(said)?;
            let was = project.target.clone();
            now(&mut project.target);
            if project.target == was {
                continue;
            }
            let to = match &project.target {
                Some(target) => place(target, stem),
                None => aside(&files, stem),
            };
            let name = format!("{to}{MIX}");
            moves.push(Moved { from: file.clone(), to: Some(name.clone()), bytes: Some(project.to_yaml().into_bytes()) });
            if to != stem {
                // The sounds it plays go with it.
                let parts = files.iter().filter_map(|f| Some((f, f.strip_prefix(stem)?.strip_prefix(".mix/")?)));
                moves.extend(parts.map(|(from, part)| Moved { from: from.clone(), to: Some(format!("{to}.mix/{part}")), bytes: None }));
            }
            paths.push((path, dir.join(name)));
        }
        package_doc::move_files(&data, package, &moves).map_err(|e| e.to_string())?;
        let ours: Vec<u64> = self.mixes.all().iter().filter(|m| self.patch_package(m.package.as_deref()) == package).map(|m| m.id).collect();
        for mix in &mut self.mixes.open {
            if ours.contains(&mix.id) {
                mix.retarget(now);
            }
            if let Some((_, to)) = paths.iter().find(|(from, _)| Some(from) == mix.path.as_ref()) {
                mix.path = Some(to.clone());
            }
        }
        self.packages_changed();
        #[cfg(feature = "native")]
        self.play_sound_saved(package);
        Ok(())
    }

    /// Takes the take that sound `id` goes into out of its sound, which a
    /// package added it to, and out of every part of a looping sound that has
    /// as many. `id` stays open and goes nowhere.
    pub fn mix_take_out(&mut self, id: u64) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let named = mix.package.clone();
        let target = mix.project().target.clone().ok_or("it goes into no sound")?;
        let takes = self.mix_takes(id);
        let (range, at) = (target.range, target.permutation);
        if at >= takes.count {
            return Err("the take it goes into is not saved yet".into());
        }
        if at < takes.own {
            return Err(format!("take {} is the sound's own, and only one that was added to it is taken out: save over it to change it", at + 1));
        }
        let package = self.save_package(named.as_deref())?;
        let sounds = match (target.looping, sound_named(self.shown_tags(), &target.tag)) {
            (Some(_), _) => self.loop_sounds(&package, &target)?,
            (None, Some(tag)) => vec![Has::Level(tag)],
            (None, None) => vec![Has::Own(target.tag.clone())],
        };
        let (mut moves, mut of) = (Vec::new(), Vec::new());
        for has in sounds {
            let (path, stem, made) = match &has {
                Has::None => continue,
                Has::Level(tag) => {
                    let path = self.shown_tags().tag(*tag).map(|t| t.name.clone()).unwrap_or_default();
                    let (stem, made) = self.sound_take_out(*tag, range, at, &package)?;
                    (path, Some(stem), made)
                }
                Has::Own(path) => (path.clone(), None, self.new_take_out(&package, path, at)?),
            };
            moves.extend(made);
            moves.extend(self.mouths_without(&package, &path, range, at)?);
            of.push(Of { has, path, stem });
        }
        let now = |target_now: &mut Option<Target>| {
            let Some(goes) = target_now.as_mut() else { return };
            let ours = goes.range == range
                && match goes.looping {
                    None => of.iter().any(|o| o.path.eq_ignore_ascii_case(&goes.tag)),
                    looping => looping == target.looping && goes.tag.eq_ignore_ascii_case(&target.tag),
                };
            if !ours || goes.permutation < at {
                return;
            }
            if goes.permutation == at {
                *target_now = None;
            } else {
                goes.permutation -= 1;
            }
        };
        let place = |goes: &Target, was: &str| {
            if goes.looping.is_some() {
                return Self::loop_stem(goes);
            }
            let stem = of.iter().find(|o| o.path.eq_ignore_ascii_case(&goes.tag)).and_then(|o| o.stem.as_ref());
            // One of the package's own keeps the file it has.
            let Some(stem) = stem else { return was.to_owned() };
            take_file(stem, goes.range, goes.permutation).trim_end_matches(".wav").to_owned()
        };
        self.mix_moved(&package, moves, &now, &place)?;
        for o in &of {
            if let Has::Level(tag) = o.has {
                self.replaced_out(tag, range, at);
            }
        }
        Ok(())
    }
}
