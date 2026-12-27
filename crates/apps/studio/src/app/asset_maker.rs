//! Asset makers on the app (docs/apps/studio/asset-makers.md): "Make one
//! like this" over the image jobs, "Make with code" over sandboxed
//! generator scripts. `make.*` (`api::asset_maker`) and the Make page
//! call these; the Keep step is the owner's. What the New menu starts that is
//! no page of its own starts here too ([`New`]).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use bitmap_edit::LayerId;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::App;
use super::assets::{CopyRefusal, NewTagScope};
use super::bitmap_import::import_bitmap;
use super::new_asset::{Made, check_target};
use super::sound_import::import_sound;
use super::image_gen::GenInput;
use super::textures::BitmapAction;
use crate::asset_maker::code::{self, Described};
use crate::asset_maker::{self as maker, CodeRun, CodeState, LikeSet, Source, Traits, View};
use crate::imagegen::Alpha;

/// What a row of the New menu starts that is neither a page of its own nor
/// a file's (`app::commands::catalogue`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum New {
    /// Pictures like one of the game's, on the Make page.
    Like,
    /// A picture or a sound from a script, on the Make page.
    Code,
    /// A tag, of this class when one is named.
    Tag(Option<map::FourCC>),
    /// The block-out's material by the role of a face.
    BlockoutMaterials,
    /// A material look, from the concept board.
    Look,
}

/// What "make one like this" is asked.
pub struct LikeRequest {
    pub bitmap: String,
    pub image: usize,
    pub n: usize,
    pub notes: Option<String>,
    /// The game the asset is from (`halo1`, `halo2`, `halo3`).
    pub game: String,
    /// The brief cut for the asset, when its game has cards:
    /// the brief and the cards and dropped lines it names.
    pub brief: Option<reference_kit::brief::Brief>,
    /// Why no brief was cut for a game that has cards, said in the source.
    pub brief_error: Option<String>,
}

fn refused(m: impl Into<String>) -> CopyRefusal {
    CopyRefusal::Refused(m.into())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl App {
    /// The tag path of bitmap `key` of the open map (so its game is known).
    pub fn make_bitmap_name(&mut self, key: &str) -> Result<String, String> {
        self.sync_textures();
        let tag = self.resolve_bitmap(key)?;
        self.ensure_bitmap(tag)?;
        Ok(self.textures.open[&tag].name.clone())
    }

    /// Starts `what`. The one that has nothing to start with says so.
    pub fn make_new(&mut self, what: New) {
        match what {
            New::Like | New::Code => {
                self.make_show(if what == New::Like { View::Like } else { View::Code });
                self.maker.ui.like = None;
                if let Err(why) = self.open_page("make") {
                    self.error(why);
                }
            }
            New::Tag(group) => {
                let mut context = self.new_tag_context();
                if group.is_some_and(|g| context.group != Some(g)) {
                    (context.group, context.folder) = (group, None);
                }
                self.open_new_tag(NewTagScope::Repository, context);
            }
            New::BlockoutMaterials => match self.make_open_blockout_materials() {
                Ok(said) => self.info(said),
                Err(why) => self.error(why),
            },
            New::Look => {
                let said = self.make_open_concepts();
                self.info(said);
            }
        }
    }

    /// Shows one of the Make page's two makers. The other starts clean: no
    /// tag path, verdict or word of the last one carries over to it.
    pub fn make_show(&mut self, view: View) {
        let ui = &mut self.maker.ui;
        if ui.view != view {
            ui.view = view;
            ui.tag.clear();
            ui.pending_run = false;
            ui.replace_recipe = false;
            ui.said = None;
            ui.check.clear();
        }
    }

    /// The bitmap and image the page makes others like: the one that was
    /// picked there, else the one that was last worked on.
    pub fn make_like_of(&self) -> Option<(String, usize)> {
        self.maker.ui.like.clone().or_else(|| self.maker_like())
    }

    /// The bitmap and image that was last worked on.
    pub fn maker_like(&self) -> Option<(String, usize)> {
        let (tag, at) = self.textures.layer()?;
        Some((self.textures.open.get(&tag)?.name.clone(), at.image as usize))
    }

    /// The page's Make three: three candidates of the bitmap
    /// image, briefed as `make.like` briefs them. The set's id.
    pub fn make_like_quick(&mut self, bitmap: &str, image: usize, notes: Option<String>) -> Result<u64, String> {
        let name = self.make_bitmap_name(bitmap)?;
        let game = crate::api::tag_search_game_of(&name).to_owned();
        let (brief, brief_error) = if game == "halo2" {
            match crate::api::reference::image_brief(self, None) {
                Ok(b) => (b, None),
                Err(e) => (None, Some(e.message)),
            }
        } else {
            (None, None)
        };
        self.make_like_start(LikeRequest { bitmap: bitmap.to_owned(), image, n: 3, notes, game, brief, brief_error })
    }

    fn make_dir(&self, kind: &str, id: impl std::fmt::Display) -> PathBuf {
        self.data_root().join(kind).join("make").join(id.to_string())
    }

    /// Measures image `image` of `bitmap`, briefs and starts the candidates.
    /// The set's id. The original's PNG goes under `<data>/reference/make/`
    /// and is never a reference of a job.
    pub fn make_like_start(&mut self, req: LikeRequest) -> Result<u64, String> {
        if !(1..=maker::MAX_CANDIDATES).contains(&req.n) {
            return Err(format!("n is 1 to {}", maker::MAX_CANDIDATES));
        }
        self.imagegen.poll();
        if self.imagegen.busy() {
            return Err("an image is still being generated: wait for it (image.result)".into());
        }
        let slot = self.image_slot(&req.bitmap, req.image)?;
        let tag = self.resolve_bitmap(&req.bitmap)?;
        let (format, mips) = {
            let open = &self.textures.open[&tag];
            let info = &open.images[req.image];
            (info.format.clone(), info.mips)
        };
        let id = self.maker.next_set + 1;
        let dir = self.make_dir("reference", id);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let original = dir.join("original.png");
        self.bitmap_action(BitmapAction::Export {
            tag,
            layer: LayerId::new(req.image as u32, 0, 0),
            mip: 0,
            path: original.clone(),
        })?;
        let bytes = std::fs::read(&original).map_err(|e| format!("{}: {e}", original.display()))?;
        let (w, h, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| format!("the original: {e}"))?;
        let traits = Traits::measure_of(&rgba, w, h, &format, mips);
        let cut = req.brief.as_ref().map(|b| {
            (
                b.stamp(),
                b.cards.clone(),
                b.dropped.iter().map(|d| format!("{} ({})", d.id, d.why)).collect(),
            )
        });
        let mut source = maker::source_for(&req.game, cut);
        if let Some(e) = &req.brief_error {
            source.note = format!("the art-bible brief could not be cut ({e}): the measured traits of the original alone");
        }
        let prompt = maker::like_prompt(
            req.brief.as_ref().map(|b| b.text.as_str()),
            &traits,
            &source,
            req.notes.as_deref(),
        );
        let alpha = if traits.transparent > 0.0 { Alpha::Auto } else { Alpha::Opaque };
        let input = GenInput {
            prompt: prompt.clone(),
            references: Vec::new(),
            slot: None,
            size: Some((slot.width, slot.height)),
            alpha,
            out: None,
            from: None,
        };
        let jobs = self.image_generate_set(input, req.n, source.brief.clone())?;
        self.maker.next_set = id;
        self.info(format!(
            "make {id}: {} candidates like {} image {} ({})",
            jobs.len(),
            slot.bitmap,
            slot.image,
            source.cite()
        ));
        self.maker.sets.push(LikeSet {
            id,
            key: req.bitmap.clone(),
            bitmap: slot.bitmap,
            image: slot.image,
            traits,
            source,
            prompt,
            jobs,
            dir,
            original,
            sheet: None,
            sheet_error: None,
            kept: None,
        });
        Ok(id)
    }

    /// The set `id` (the newest without it): its candidates and, once they
    /// have all finished, the comparison sheet at `scale`.
    pub fn make_like_report(&mut self, id: Option<u64>, scale: u32) -> Result<Value, String> {
        self.imagegen.poll();
        let set = match id {
            Some(id) => self.maker.set(id),
            None => self.maker.sets.last(),
        }
        .ok_or_else(|| match id {
            Some(id) => format!("no set {id}: make.like starts one"),
            None => "no set: make.like starts one".to_owned(),
        })?
        .clone();
        let mut candidates = Vec::new();
        let mut pictures = Vec::new();
        let mut running = false;
        for (i, job) in set.jobs.iter().enumerate() {
            let Some(j) = self.imagegen.job(*job) else {
                candidates.push(json!({"index": i, "job": job, "state": "gone"}));
                continue;
            };
            let mut c = json!({"index": i, "job": job, "state": j.state_name()});
            running |= j.state_name() == "running";
            if let Some(o) = j.outcome() {
                c["path"] = json!(o.fitted.display().to_string());
                c["size"] = json!([o.fitted_size.0, o.fitted_size.1]);
                if let Ok((w, h, px)) = std::fs::read(&o.fitted)
                    .map_err(|e| e.to_string())
                    .and_then(|b| bitmap_edit::decode_png(&b).map_err(|e| e.to_string()))
                {
                    pictures.push((w, h, px));
                }
            }
            if let Some(e) = j.error() {
                c["error"] = json!(e.kind());
                c["why"] = json!(e.message());
            }
            candidates.push(c);
        }
        let mut sheet = set.sheet.clone();
        // A sheet that failed is not built again each frame: Compare again
        // (`make_like_retry_sheet`) asks for it.
        let mut sheet_error = set.sheet_error.clone();
        if !running && !pictures.is_empty() && sheet.is_none() && sheet_error.is_none() {
            let built = std::fs::read(&set.original)
                .map_err(|e| e.to_string())
                .and_then(|b| bitmap_edit::decode_png(&b).map_err(|e| e.to_string()))
                .and_then(|o| maker::sheet(&o, &pictures, scale));
            match built {
                Ok(png) => {
                    let path = set.dir.join("sheet.png");
                    match std::fs::write(&path, png) {
                        Ok(()) => sheet = Some(path),
                        Err(e) => sheet_error = Some(format!("{}: {e}", path.display())),
                    }
                }
                Err(e) => sheet_error = Some(e),
            }
            if let Some(s) = self.maker.set_mut(set.id) {
                s.sheet = sheet.clone();
                s.sheet_error = sheet_error.clone();
            }
        }
        let sheet_state = match (&sheet, &sheet_error) {
            (Some(_), _) => "ready",
            (None, Some(_)) => "failed",
            (None, None) if !running && pictures.is_empty() => "none",
            (None, None) => "pending",
        };
        let state = if running {
            "running"
        } else if pictures.is_empty() {
            "failed"
        } else {
            "done"
        };
        Ok(json!({
            "set": set.id,
            "state": state,
            "bitmap": set.bitmap,
            "image": set.image,
            "traits": set.traits.json(),
            "source": set.source.json(),
            "cite": set.source.cite(),
            "prompt": set.prompt,
            "original": {"path": set.original.display().to_string(), "note": "the asset's own picture: shown beside the candidates, never sent to a generator"},
            "candidates": candidates,
            "sheet": sheet.map(|p| p.display().to_string()),
            "sheet_state": sheet_state,
            "sheet_error": sheet_error,
            "kept": set.kept,
        }))
    }

    /// Compare again: the next `make_like_report` builds set `id`'s sheet
    /// again after it failed.
    pub fn make_like_retry_sheet(&mut self, id: u64) {
        if let Some(s) = self.maker.set_mut(id) {
            s.sheet_error = None;
        }
    }

    /// The newest set made like image `image` of `bitmap` (as the Make
    /// page names it), not another image's.
    pub fn make_like_latest(&self, bitmap: &str, image: usize) -> Option<u64> {
        self.maker.sets.iter().rev().find(|s| s.key == bitmap && s.image == image).map(|s| s.id)
    }

    /// The page's Keep: [`Self::make_like_keep`], refused when set `id`
    /// was made like another image than `like`, the one the page is on.
    pub fn make_like_keep_for(
        &mut self,
        like: (&str, usize),
        id: u64,
        candidate: usize,
        package: &str,
        tag: &str,
    ) -> Result<Value, CopyRefusal> {
        let set = self.maker.set(id).ok_or_else(|| CopyRefusal::Params(format!("no set {id}")))?;
        if (set.key.as_str(), set.image) != like {
            return Err(refused(format!(
                "set {id} was made like {} image {}, not {} image {}: make candidates for this image first",
                set.key, set.image, like.0, like.1
            )));
        }
        self.make_like_keep(id, candidate, package, tag)
    }

    /// The owner's Keep: candidate `candidate` of set `id` into the local
    /// package `package` as a `bitmap` item for `tag`, with its provenance.
    pub fn make_like_keep(&mut self, id: u64, candidate: usize, package: &str, tag: &str) -> Result<Value, CopyRefusal> {
        self.imagegen.poll();
        let set = self.maker.set(id).ok_or_else(|| CopyRefusal::Params(format!("no set {id}")))?.clone();
        // Nothing reaches a package before its preview: the sheet of the
        // original beside the candidates, which make.like.result builds.
        if set.sheet.is_none() {
            return Err(refused(format!(
                "set {id} has no preview yet: make.like.result shows the candidates beside the original before Keep"
            )));
        }
        let job = *set
            .jobs
            .get(candidate)
            .ok_or_else(|| CopyRefusal::Params(format!("candidate {candidate}: set {id} has {}", set.jobs.len())))?;
        let (fitted, generator, sent, revised) = {
            let j = self.imagegen.job(job).ok_or_else(|| refused(format!("candidate {candidate}'s job is gone")))?;
            let o = j.outcome().ok_or_else(|| refused(format!("candidate {candidate} has no picture ({})", j.state_name())))?;
            (o.fitted.clone(), o.generator.clone(), o.sent_prompt.clone(), o.revised_prompt.clone())
        };
        let mut out = import_bitmap(&self.data_root(), &fitted, package, tag)?;
        let record = json!({
            "kind": "h2recomp made like an existing asset",
            "note": "Original AI-made art. The original's pixels were never sent to the generator.",
            "tag": tag,
            "like": {"bitmap": set.bitmap, "image": set.image, "traits": set.traits.json()},
            "source": set.source.json(),
            "cite": set.source.cite(),
            "generator": generator,
            "prompt": set.prompt,
            "sent_prompt": sent,
            "revised_prompt": revised,
            "candidate": candidate,
            "stored": "as its package says, else the usual way for where it is (workspace::stored_picture)",
        });
        let written = sidecar(&out, "provenance.json", record.to_string().as_bytes());
        out["provenance"] = json!(written);
        out["cite"] = json!(set.source.cite());
        if let Some(s) = self.maker.set_mut(id) {
            s.kept = Some(json!({"candidate": candidate, "package": package, "tag": tag}));
        }
        Ok(out)
    }

    fn scratch(&self, name: &str) -> PathBuf {
        self.data_root().join("studio").join("make").join(name)
    }

    /// What the script at `script` exposes (sliders), asked in the sandbox.
    pub fn make_code_params(&mut self, script: &Path) -> Result<Described, code::RunError> {
        if !script.is_file() {
            return Err(code::RunError { kind: "failed", why: format!("{}: no such file", script.display()), log: String::new() });
        }
        code::describe(script, &self.scratch("describe"))
    }

    /// Starts a run of `script` with `values` over its defaults. Its id.
    pub fn make_code_run(&mut self, script: &Path, name: &str, values: &Map<String, Value>) -> Result<u64, code::RunError> {
        let described = self.make_code_params(script)?;
        let params = described.resolve(values).map_err(|why| code::RunError { kind: "bad_params", why, log: String::new() })?;
        // A slow running generator still owns its scratch directory.
        // Bound the number of workers as well as the retained history.
        for run in &mut self.maker.runs {
            run.poll();
        }
        if self.maker.runs.len() >= 16 {
            let Some(index) = self.maker.runs.iter().position(|r| matches!(r.state, CodeState::Done(_))) else {
                return Err(code::RunError {
                    kind: "busy",
                    why: "All 16 generators are running. Wait for one to finish.".into(),
                    log: String::new(),
                });
            };
            let old = self.maker.runs.remove(index);
            let _ = std::fs::remove_dir_all(&old.dir);
        }
        let id = self.maker.next_run + 1;
        self.maker.next_run = id;
        let dir = self.scratch(&format!("run-{id}"));
        let (tx, rx) = std::sync::mpsc::channel();
        let (s, d, p, kind) = (script.to_owned(), dir.clone(), params.clone(), described.output.clone());
        std::thread::spawn(move || {
            let _ = tx.send(code::run(&s, &d, &p, &kind));
        });
        self.maker.runs.push(CodeRun {
            id,
            script: script.to_owned(),
            name: name.to_owned(),
            dir,
            described,
            params,
            started: Instant::now(),
            script_mtime: std::fs::metadata(script).and_then(|m| m.modified()).ok(),
            script_sha256: std::fs::read(script).ok().map(|b| sha256(&b)),
            state: CodeState::Running(rx),
            kept: None,
        });
        Ok(id)
    }

    /// Collects finished runs, and re-runs the newest run of a script that
    /// was edited since (called each frame, the page open or not).
    pub fn make_code_tick(&mut self) -> Option<u64> {
        for r in &mut self.maker.runs {
            r.poll();
        }
        let last = self.maker.runs.last()?;
        if last.state_name() == "running" || !last.script_changed() {
            return None;
        }
        let (script, name, values) = (last.script.clone(), last.name.clone(), last.params.clone());
        // An edit that changed the params keeps the values that still fit.
        let described = self.make_code_params(&script).ok()?;
        let values: Map<String, Value> = values
            .into_iter()
            .filter(|(k, v)| described.params.iter().any(|p| &p.name == k && p.check(v).is_ok()))
            .collect();
        self.make_code_run(&script, &name, &values).ok()
    }

    pub fn make_code_report(&mut self, id: Option<u64>) -> Result<Value, String> {
        for r in &mut self.maker.runs {
            r.poll();
        }
        match id {
            Some(id) => self.maker.run(id),
            None => self.maker.runs.last(),
        }
        .map(CodeRun::report)
        .ok_or_else(|| "no run: make.code.run starts one".to_owned())
    }

    /// The newest run of `script`, not another script's.
    pub fn make_code_latest(&self, script: &Path) -> Option<u64> {
        self.maker.runs.iter().rev().find(|r| r.script.as_path() == script).map(|r| r.id)
    }

    /// The page's Keep: [`Self::make_code_keep`], refused when run `id`
    /// makes another kind than `want`, what the page was asked for.
    pub fn make_code_keep_as(
        &mut self,
        want: Made,
        id: u64,
        package: &str,
        tag: &str,
        replace: bool,
    ) -> Result<Value, CopyRefusal> {
        let run = self.maker.run(id).ok_or_else(|| CopyRefusal::Params(format!("no run {id}")))?;
        let makes = if run.described.output == "wav" { Made::Sound } else { Made::Bitmap };
        if makes != want {
            return Err(refused(format!("run {id} makes a {}, not a {}", made_word(makes), made_word(want))));
        }
        self.make_code_keep(id, package, tag, replace)
    }

    /// The owner's Keep of a finished run: the output is imported as a
    /// bitmap or sound item for `tag`, and the script, its parameter values
    /// and a provenance record go into the asset's own recipe folder
    /// ([`recipe_dir`]), both or neither ([`keep_staged`]). A recipe
    /// already there is refused unless `replace`; a script edited since the
    /// run is refused (run it again).
    pub fn make_code_keep(&mut self, id: u64, package: &str, tag: &str, replace: bool) -> Result<Value, CopyRefusal> {
        for r in &mut self.maker.runs {
            r.poll();
        }
        let run = self.maker.run(id).ok_or_else(|| CopyRefusal::Params(format!("no run {id}")))?;
        let made = match &run.state {
            CodeState::Done(Ok(m)) => m.clone(),
            CodeState::Done(Err(e)) => return Err(refused(format!("run {id} failed: {}", e.why))),
            CodeState::Running(_) => return Err(refused(format!("run {id} is still running"))),
        };
        let (script, name, params, kind) = (run.script.clone(), run.name.clone(), run.params.clone(), run.described.output.clone());
        let ran = run.script_sha256.clone();
        check_code_name(&name).map_err(CopyRefusal::Params)?;
        let bytes = std::fs::read(&script).map_err(|e| CopyRefusal::Failed(format!("{}: {e}", script.display())))?;
        let digest = sha256(&bytes);
        if ran.as_deref() != Some(digest.as_str()) {
            return Err(refused(format!(
                "{} changed since run {id}: run it again, then Keep what it makes",
                script.display()
            )));
        }
        let data = self.data_root();
        let made_as = if kind == "wav" { Made::Sound } else { Made::Bitmap };
        // Where the import and the recipe go, checked before anything is written.
        let target = check_target(&data, package, made_as, tag).map_err(refused)?;
        let dir = recipe_dir(&target.dir, &target.file);
        let rel = dir.strip_prefix(&target.dir).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
        let ext = script.extension().and_then(|e| e.to_str()).unwrap_or("go");
        let (script_file, params_file) = (format!("{name}.{ext}"), format!("{name}.params.json"));
        let record = json!({
            "kind": "h2recomp generated by script",
            "note": format!("Original art written by a generator script, kept with the package so the asset can be remade: go run {rel}/{script_file} --out DIR --params {rel}/{params_file}"),
            "tag": tag,
            "script": format!("{rel}/{script_file}"),
            "script_sha256": digest,
            "params": params,
            "output": made.output.json(),
        });
        let files = [
            (script_file.clone(), bytes),
            (params_file.clone(), serde_json::to_string_pretty(&params).expect("plain data").into_bytes()),
            (format!("{name}.generator.json"), serde_json::to_string_pretty(&record).expect("plain data").into_bytes()),
        ];
        let output = made.output.path.clone();
        let mut out = keep_staged(&dir, &files, replace, || match made_as {
            Made::Sound => import_sound(&data, &output, package, tag, None),
            Made::Bitmap => import_bitmap(&data, &output, package, tag),
        })?;
        let kept_script = dir.join(&script_file);
        out["generator"] = json!({
            "dir": dir.display().to_string(),
            "script": kept_script.display().to_string(),
            "params": dir.join(&params_file).display().to_string(),
        });
        if let Some(r) = self.maker.run_mut(id) {
            r.kept = Some(json!({"package": package, "tag": tag, "script": kept_script.display().to_string()}));
        }
        Ok(out)
    }

    /// The message that asks the Chat to write a generator script for `name`.
    /// `like` is the bitmap whose traits it should match, when there is one.
    pub fn make_code_ask(
        &mut self,
        name: &str,
        kind: &str,
        script: &Path,
        like: Option<(&str, usize, &str, Option<reference_kit::brief::Brief>)>,
        notes: Option<&str>,
    ) -> Result<(String, Option<Source>), String> {
        let mut traits = None;
        let mut source = None;
        if let Some((bitmap, image, game, brief)) = like {
            let slot = self.image_slot(bitmap, image)?;
            let tag = self.resolve_bitmap(bitmap)?;
            let mips = self.textures.open[&tag].images[image].mips;
            let dir = self.make_dir("reference", format!("code-{name}"));
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = dir.join("original.png");
            self.bitmap_action(BitmapAction::Export { tag, layer: LayerId::new(image as u32, 0, 0), mip: 0, path: path.clone() })?;
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let (w, h, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| e.to_string())?;
            traits = Some(Traits::measure_of(&rgba, w, h, &format!("{:?}", slot.format), mips));
            let cut = brief.as_ref().map(|b| {
                (b.stamp(), b.cards.clone(), b.dropped.iter().map(|d| format!("{} ({})", d.id, d.why)).collect())
            });
            source = Some(maker::source_for(game, cut));
        }
        let text = maker::code_request(name, kind, script, traits.as_ref(), source.as_ref(), notes);
        let dir = self.scratch(&format!("request-{name}"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(dir.join("request.md"), &text).map_err(|e| e.to_string())?;
        Ok((text, source))
    }

    /// Sends `text` into the Chat session (`rush session send`), on a
    /// thread. An error when there is no Chat session yet.
    pub fn make_code_send_to_chat(&mut self, text: &str) -> Result<(), String> {
        let id = self.chat_session().ok_or("no Chat session yet: open the Chat first")?.to_owned();
        let args = super::chat_session::send_args(&id);
        let text = text.to_owned();
        std::thread::spawn(move || {
            let Ok(rush) = super::rush_run::find_rush() else { return };
            let mut cmd = Command::new(rush);
            for k in super::chat_session::inherited_agent_env() {
                cmd.env_remove(k);
            }
            let child = cmd.args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            if let Ok(mut c) = child {
                if let Some(mut stdin) = c.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = c.wait();
            }
        });
        Ok(())
    }
}

/// A script's name as Keep takes it for `generators/<name>`.
pub fn check_code_name(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
        return Err(format!("name: lowercase letters, digits, - and _, not {name:?}"));
    }
    Ok(())
}

/// `bitmap` or `sound`.
pub fn made_word(made: Made) -> &'static str {
    match made {
        Made::Bitmap => "bitmap",
        Made::Sound => "sound",
    }
}

/// The recipe folder of the asset whose source is `file` (`bitmaps/rust.png`)
/// in the package at `package`: `generators/bitmaps/rust/`. One asset's
/// own, as no two items of a package share a source file
/// ([`super::new_asset::package_room`]).
pub fn recipe_dir(package: &Path, file: &str) -> PathBuf {
    package.join("generators").join(Path::new(file).with_extension(""))
}

/// Writes `files` (name, bytes) as the folder `dir` together with `import`:
/// both or neither. The files go to a staging folder beside `dir`, the
/// import runs, and only then does the staging folder become `dir`, so a
/// refused or failed import leaves `dir` and what was in it as they were.
/// An existing `dir` is refused unless `replace`.
pub(crate) fn keep_staged<T>(
    dir: &Path,
    files: &[(String, Vec<u8>)],
    replace: bool,
    import: impl FnOnce() -> Result<T, CopyRefusal>,
) -> Result<T, CopyRefusal> {
    use CopyRefusal::{Failed, Refused};
    use std::fs;
    if dir.exists() && !replace {
        return Err(Refused(format!(
            "{} holds another asset's recipe: choose another tag, or replace it",
            dir.display()
        )));
    }
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else {
        return Err(Failed(format!("{}: not a recipe folder", dir.display())));
    };
    let staging = parent.join(format!(".{name}.staging"));
    let old = parent.join(format!(".{name}.replaced"));
    let _ = fs::remove_dir_all(&staging);
    let staged = (|| -> Result<(), CopyRefusal> {
        fs::create_dir_all(&staging).map_err(|e| Failed(format!("{}: {e}", staging.display())))?;
        for (file, bytes) in files {
            let path = staging.join(file);
            fs::write(&path, bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        }
        Ok(())
    })();
    let out = match staged.and_then(|()| import()) {
        Ok(out) => out,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    // The import is in: the staged recipe takes the folder.
    let _ = fs::remove_dir_all(&old);
    let replacing = dir.exists();
    let stayed = |e: std::io::Error| {
        Failed(format!("the output was imported, but its recipe stayed at {}: {e}", staging.display()))
    };
    if replacing {
        fs::rename(dir, &old).map_err(stayed)?;
    }
    if let Err(e) = fs::rename(&staging, dir) {
        if replacing {
            let _ = fs::rename(&old, dir);
        }
        return Err(stayed(e));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(out)
}

/// A kind of asset `make.kinds` lists
/// (docs/apps/studio/asset-makers.md, "What each kind is made with"), in
/// the list's order: the bitmap first, as both its makers are built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MakeKind {
    Bitmap,
    Sound,
    Model,
    Shader,
    Material,
    Effect,
}

impl MakeKind {
    pub const ALL: [MakeKind; 6] =
        [MakeKind::Bitmap, MakeKind::Sound, MakeKind::Model, MakeKind::Shader, MakeKind::Material, MakeKind::Effect];

    pub fn id(self) -> &'static str {
        match self {
            MakeKind::Bitmap => "bitmap",
            MakeKind::Sound => "sound",
            MakeKind::Model => "model",
            MakeKind::Shader => "shader",
            MakeKind::Material => "material",
            MakeKind::Effect => "effect",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MakeKind::Bitmap => "Bitmap",
            MakeKind::Sound => "Sound",
            MakeKind::Model => "Model",
            MakeKind::Shader => "Shader",
            MakeKind::Material => "Material",
            MakeKind::Effect => "Effect",
        }
    }

    pub fn of(id: &str) -> Option<MakeKind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }
}

/// The two ways a kind is made: by hand or from a file (Classic), or by a
/// generator from words (AI maker).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MakeRoute {
    Classic,
    Ai,
}

impl MakeRoute {
    pub const ALL: [MakeRoute; 2] = [MakeRoute::Classic, MakeRoute::Ai];

    pub fn id(self) -> &'static str {
        match self {
            MakeRoute::Classic => "classic",
            MakeRoute::Ai => "ai",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MakeRoute::Classic => "Classic",
            MakeRoute::Ai => "AI maker",
        }
    }

    pub fn of(id: &str) -> Option<MakeRoute> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }
}

/// One prerequisite of a maker and whether it is met now. One that is not
/// `required` is for part of the route only (Make with code's sandbox
/// beside Import).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MakerNeed {
    pub what: &'static str,
    pub met: bool,
    pub required: bool,
}

/// One cell of the capability table: what makes `kind` by `route`, what it
/// needs and whether it can run now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MakerCell {
    pub kind: MakeKind,
    pub route: MakeRoute,
    /// The maker, as `make.kinds` names it; "" where Studio has none.
    pub maker: &'static str,
    /// The methods (or the dialog) it runs.
    pub methods: &'static [&'static str],
    /// What it takes in, said once (a file, a concept board).
    pub input: &'static str,
    pub needs: Vec<MakerNeed>,
    /// Why Studio has no such maker.
    pub none: Option<&'static str>,
    /// The image source an AI maker generates with (`codex` by default).
    pub source: Option<&'static str>,
}

impl MakerCell {
    /// `ready` (it runs now), `needs` (a required prerequisite is unmet)
    /// or `none` (Studio has no such maker).
    pub fn state(&self) -> &'static str {
        if self.none.is_some() {
            "none"
        } else if self.needs.iter().all(|n| n.met || !n.required) {
            "ready"
        } else {
            "needs"
        }
    }

    /// The required prerequisites not met now.
    pub fn missing(&self) -> Vec<&'static str> {
        self.needs.iter().filter(|n| n.required && !n.met).map(|n| n.what).collect()
    }

    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind.id(),
            "route": self.route.id(),
            "state": self.state(),
            "maker": self.maker,
            "methods": self.methods,
            "input": self.input,
            "needs": self.needs.iter().map(|n| json!({"what": n.what, "met": n.met, "required": n.required})).collect::<Vec<_>>(),
            "missing": self.missing(),
            "none": self.none,
            "source": self.source,
        })
    }
}

/// What the table checks for each prerequisite, read once per table.
struct Facts {
    package: bool,
    image_open: bool,
    source_ready: bool,
    sandbox: bool,
    blockout: bool,
    key: bool,
    shad: bool,
    effe: bool,
}

const PACKAGE: &str = "a local package to keep into";
const SANDBOX: &str = "the macOS sandbox (sandbox-exec) and the go tool, for Make with code";
pub const SOURCE: &str = "the image source ready (Codex installed and signed in, by default)";
const BLOCKOUT: &str = "a block-out map open";
/// The text of why no AI maker makes a kind.
const NO_GENERATOR: &str = "ick has no generator for it";

/// The cell of `kind` by `route` given the `facts`.
fn cell(kind: MakeKind, route: MakeRoute, f: &Facts, source: &'static str) -> MakerCell {
    use MakeKind as K;
    use MakeRoute as R;
    let need = |what, met| MakerNeed { what, met, required: true };
    let part = |what, met| MakerNeed { what, met, required: false };
    let mut c = MakerCell { kind, route, maker: "", methods: &[], input: "", needs: Vec::new(), none: None, source: None };
    match (kind, route) {
        (K::Bitmap, R::Classic) => {
            c.maker = "Import a PNG, or Make with code";
            c.methods = &["import.bitmap", "make.code.ask", "make.code.run", "make.code.keep"];
            c.input = "a PNG, or a generator script the Chat writes";
            c.needs = vec![need(PACKAGE, f.package), part(SANDBOX, f.sandbox)];
        }
        (K::Bitmap, R::Ai) => {
            c.maker = "Make one like this, or New picture";
            c.methods = &["make.like", "make.like.result", "make.like.keep", "asset.new"];
            c.input = "words and the measured traits of an image; never its pixels, never a retail picture";
            c.needs = vec![
                need(SOURCE, f.source_ready),
                need(PACKAGE, f.package),
                part("a picture open, for Make one like this", f.image_open),
            ];
            c.source = Some(source);
        }
        (K::Sound, R::Classic) => {
            c.maker = "Import a WAV, or Make with code";
            c.methods = &["import.sound", "make.code.ask", "make.code.run", "make.code.keep"];
            c.input = "a 16-bit PCM WAV, or a generator script the Chat writes";
            c.needs = vec![need(PACKAGE, f.package), part(SANDBOX, f.sandbox)];
        }
        (K::Sound, R::Ai) => {
            c.none = Some("ick has no sound-effect generator: ai.generate's sfx kind has no provider. A dialogue line is New line's (voice.newline.*)");
        }
        (K::Model, R::Classic) => {
            c.maker = "Import a model source";
            c.methods = &["import.model"];
            c.input = "a model.yaml (content_kit source) with its PNG atlas beside it";
            c.needs = vec![need(PACKAGE, f.package)];
        }
        (K::Model, R::Ai) => {
            c.none = Some("ick has no model generator: ai.generate's model kind has no provider");
        }
        (K::Shader, R::Classic) => {
            c.maker = "New tag (shad), then the shader editor";
            c.methods = &["shell.dialog new-tag", "shader.set", "shader.preview"];
            c.input = "the shader's schema defaults";
            c.needs = vec![need(PACKAGE, f.package), need("New tag offers shad", f.shad)];
        }
        (K::Shader, R::Ai) => c.none = Some(NO_GENERATOR),
        (K::Material, R::Classic) => {
            c.maker = "Block-out materials by role";
            c.methods = &["blockout.set"];
            c.input = "a starter material for each brush role";
            c.needs = vec![need(BLOCKOUT, f.blockout)];
        }
        (K::Material, R::Ai) => {
            c.maker = "Material look from the key concept";
            c.methods = &["concept.generate", "look.measure", "look.suggest", "look.draft", "look.generate"];
            c.input = "a concept board painted from words; the owner picks and accepts its key";
            c.needs = vec![
                need(BLOCKOUT, f.blockout),
                need(SOURCE, f.source_ready),
                part("an accepted key concept (concepts/chosen.yaml), for the look", f.key),
            ];
            c.source = Some(source);
        }
        (K::Effect, R::Classic) => {
            c.maker = "New tag (effe), then its fields";
            c.methods = &["shell.dialog new-tag"];
            c.input = "the effect's schema defaults";
            c.needs = vec![need(PACKAGE, f.package), need("New tag offers effe", f.effe)];
        }
        (K::Effect, R::Ai) => c.none = Some(NO_GENERATOR),
    }
    c
}

impl App {
    /// The capability table (`make.kinds`): each kind by
    /// Classic and by AI maker, what each needs and whether it runs now.
    /// `probe` asks Codex for its sign-in when the last answer is stale
    /// (a process); without it the last answer stands, and none yet is
    /// "not ready".
    pub fn make_capabilities(&mut self, probe: bool) -> Vec<MakerCell> {
        let source = self.imagegen.source_name();
        let source_ready = match source {
            "codex" if probe => self.codex.status(Some(crate::codex_link::STALE)).ready(),
            "codex" => self.codex.status_cached().is_some_and(|(s, _)| s.ready()),
            _ => true,
        };
        let sources = self.blockout.path().and_then(Path::parent).map(Path::to_path_buf);
        let facts = Facts {
            package: !self.local_packages().is_empty(),
            image_open: self.maker_like().is_some(),
            source_ready,
            sandbox: code::sandbox_available(),
            blockout: self.blockout.doc().is_some(),
            key: sources.is_some_and(|d| d.join(crate::concepts::DIR).join(crate::concepts::CHOSEN).is_file()),
            shad: super::assets::new_tag_offers(map::FourCC(*b"shad")),
            effe: super::assets::new_tag_offers(map::FourCC(*b"effe")),
        };
        MakeKind::ALL
            .into_iter()
            .flat_map(|k| MakeRoute::ALL.into_iter().map(move |r| (k, r)))
            .map(|(k, r)| cell(k, r, &facts, source))
            .collect()
    }

    /// A kind that is made from a file (File > New, **Sound from a file...**
    /// and **Model from a file...**): `file` into `package` (the edit
    /// target when empty) as a `kind` item for `tag` (from the file's name
    /// when empty), as a dropped file is. A sound
    /// or a model opens its source. What it says once done.
    pub fn make_import(&mut self, kind: MakeKind, file: &Path, package: &str, tag: &str) -> Result<String, String> {
        use super::assets::{CreateAsset, DropKind};
        let words = |e: CopyRefusal| match e {
            CopyRefusal::Params(m) | CopyRefusal::Refused(m) | CopyRefusal::Failed(m) => m,
        };
        let drop = match kind {
            MakeKind::Bitmap => DropKind::Bitmap,
            MakeKind::Sound => DropKind::Sound,
            MakeKind::Model => DropKind::Model,
            other => return Err(format!("{} is not made from a file", other.label())),
        };
        let package = Some(package.trim().to_owned())
            .filter(|p| !p.is_empty())
            .or_else(|| self.edit_target())
            .ok_or("Choose a package to import into")?;
        let tag = Some(tag.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| drop.tag(file));
        let file = file.to_owned();
        let reply = match drop {
            DropKind::Bitmap => {
                let reply = import_bitmap(&self.data_root(), &file, &package, &tag).map_err(words)?;
                self.refresh_package_document();
                reply
            }
            DropKind::Sound => self.create_asset(CreateAsset::Sound { file, tag, class: None }, &package).map_err(words)?,
            DropKind::Model => self.create_asset(CreateAsset::Model { file, tag }, &package).map_err(words)?,
        };
        Ok(format!("Imported as {} in {package}", reply["tag"].as_str().unwrap_or("an item")))
    }

    /// File > New, **Block-out materials**: block-out mode on
    /// over the level, a brush picked so its bench shows Material by face
    /// role. What it says once open.
    pub fn make_open_blockout_materials(&mut self) -> Result<String, String> {
        if !self.blockout.on && !self.blockout_toggle(true) {
            return Err("Block-out needs a map open: open or start one first".into());
        }
        if self.blockout.selected.is_none() {
            let first = self.blockout.doc().and_then(|d| d.brushes.first()).map(|b| b.id.clone());
            match first {
                Some(id) => self.blockout_pick(&id),
                None => return Ok("Block-out is on: draw a brush, then its bench sets Material by face role".into()),
            }
        }
        Ok("The brush's bench sets Material by face role".into())
    }

    /// File > New, **Material look from a concept**: the Review panel, on the
    /// newest concept board when there is one. What it says once open.
    pub fn make_open_concepts(&mut self) -> String {
        let newest = self
            .reviews
            .items()
            .iter()
            .rev()
            .find(|i| matches!(i.kind, super::review::Kind::ConceptSet))
            .map(|i| i.id);
        self.reviews.focus = true;
        match newest {
            Some(id) => {
                self.reviews.selected = Some(id);
                "The concept board is in the Review panel: Key a painting, then the look is made from it".into()
            }
            None => "No concept board yet: an agent makes one (concept.generate), and it shows in the Review panel".into(),
        }
    }
}

/// Writes `bytes` next to an imported item's source as `<stem>.<suffix>`;
/// the path written, when it could be.
fn sidecar(imported: &Value, suffix: &str, bytes: &[u8]) -> Option<String> {
    let dir = Path::new(imported["dir"].as_str()?);
    let source = Path::new(imported["source"].as_str()?);
    let source = if source.is_absolute() { source.to_owned() } else { dir.join(source) };
    let stem = source.file_stem()?.to_str()?;
    let path = source.with_file_name(format!("{stem}.{suffix}"));
    std::fs::write(&path, bytes).ok()?;
    Some(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(all: bool) -> Facts {
        Facts { package: all, image_open: all, source_ready: all, sandbox: all, blockout: all, key: all, shad: true, effe: true }
    }

    #[test]
    fn every_kind_has_both_routes_and_only_the_built_ones_can_be_ready() {
        let table: Vec<MakerCell> = MakeKind::ALL
            .into_iter()
            .flat_map(|k| MakeRoute::ALL.into_iter().map(move |r| cell(k, r, &facts(true), "codex")))
            .collect();
        assert_eq!(table.len(), 12);
        assert_eq!(table[0].kind, MakeKind::Bitmap, "the bitmap leads");
        let state = |k, r| table.iter().find(|c| c.kind == k && c.route == r).unwrap().state();
        for k in MakeKind::ALL {
            assert_eq!(state(k, MakeRoute::Classic), "ready", "{k:?}");
        }
        for k in [MakeKind::Bitmap, MakeKind::Material] {
            assert_eq!(state(k, MakeRoute::Ai), "ready", "{k:?}");
        }
        for k in [MakeKind::Sound, MakeKind::Model, MakeKind::Shader, MakeKind::Effect] {
            assert_eq!(state(k, MakeRoute::Ai), "none", "{k:?}");
        }
        // An AI maker names its image source and promises words only.
        let ai = table.iter().find(|c| c.kind == MakeKind::Bitmap && c.route == MakeRoute::Ai).unwrap();
        assert_eq!(ai.source, Some("codex"));
        assert!(ai.input.contains("never a retail picture"));
        for k in MakeKind::ALL {
            assert_eq!(MakeKind::of(k.id()), Some(k));
        }
        assert_eq!(MakeRoute::of("ai"), Some(MakeRoute::Ai));
    }

    #[test]
    fn a_maker_says_what_it_still_needs_and_a_partial_need_does_not_block_it() {
        let f = Facts { package: true, sandbox: false, ..facts(false) };
        let classic = cell(MakeKind::Bitmap, MakeRoute::Classic, &f, "codex");
        assert_eq!(classic.state(), "ready", "Import runs without the sandbox");
        let ai = cell(MakeKind::Bitmap, MakeRoute::Ai, &f, "codex");
        assert_eq!(ai.state(), "needs");
        assert_eq!(ai.missing(), vec![SOURCE]);
        let material = cell(MakeKind::Material, MakeRoute::Ai, &f, "codex");
        assert_eq!(material.missing(), vec![BLOCKOUT, SOURCE]);
        let shader = cell(MakeKind::Shader, MakeRoute::Classic, &Facts { shad: false, ..facts(true) }, "codex");
        assert_eq!(shader.missing(), vec!["New tag offers shad"]);
        assert_eq!(ai.json()["missing"], json!([SOURCE]));
        assert_eq!(ai.json()["state"], "needs");
    }

    #[test]
    fn each_asset_has_its_own_recipe_folder() {
        let p = Path::new("/p");
        assert_eq!(recipe_dir(p, "bitmaps/rust.png"), Path::new("/p/generators/bitmaps/rust"));
        assert_ne!(recipe_dir(p, "bitmaps/rust.png"), recipe_dir(p, "bitmaps/moss.png"));
        assert_ne!(recipe_dir(p, "bitmaps/rust.png"), recipe_dir(p, "sounds/rust.wav"));
    }

    fn files(text: &str) -> Vec<(String, Vec<u8>)> {
        vec![("gen.go".to_owned(), text.as_bytes().to_vec()), ("gen.params.json".to_owned(), b"{}".to_vec())]
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_recipe_and_its_import_are_kept_together_or_not_at_all() {
        let t = tempfile::tempdir().unwrap();
        let gens = t.path().join("generators/bitmaps");
        let dir = gens.join("rust");
        // A new asset: the recipe lands with the import.
        let out = keep_staged(&dir, &files("first"), false, || Ok::<_, CopyRefusal>(7)).unwrap();
        assert_eq!(out, 7);
        assert_eq!(std::fs::read_to_string(dir.join("gen.go")).unwrap(), "first");
        assert_eq!(listing(&gens), ["rust"], "no staging folder is left");

        // Another asset's recipe is there: refused before anything runs.
        let mut ran = false;
        let r = keep_staged(&dir, &files("second"), false, || {
            ran = true;
            Ok::<_, CopyRefusal>(())
        });
        assert!(matches!(r, Err(CopyRefusal::Refused(ref why)) if why.contains("another asset's recipe")), "{r:?}");
        assert!(!ran);
        assert_eq!(std::fs::read_to_string(dir.join("gen.go")).unwrap(), "first");

        // Replacing, and the import fails: the old recipe stays whole.
        let r = keep_staged(&dir, &files("second"), true, || Err::<(), _>(CopyRefusal::Failed("disk full".into())));
        assert!(matches!(r, Err(CopyRefusal::Failed(_))), "{r:?}");
        assert_eq!(std::fs::read_to_string(dir.join("gen.go")).unwrap(), "first");
        assert_eq!(listing(&dir), ["gen.go", "gen.params.json"]);
        assert_eq!(listing(&gens), ["rust"]);

        // Replacing, and the import is refused: the same.
        let r = keep_staged(&dir, &files("second"), true, || Err::<(), _>(CopyRefusal::Refused("tag exists".into())));
        assert!(r.is_err());
        assert_eq!(std::fs::read_to_string(dir.join("gen.go")).unwrap(), "first");

        // Replacing, and the import is in: the new recipe takes the folder whole.
        std::fs::write(dir.join("stale.txt"), b"old").unwrap();
        keep_staged(&dir, &files("second"), true, || Ok::<_, CopyRefusal>(())).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("gen.go")).unwrap(), "second");
        assert_eq!(listing(&dir), ["gen.go", "gen.params.json"]);
        assert_eq!(listing(&gens), ["rust"]);
    }

    #[test]
    fn a_script_name_is_checked_before_run_and_keep() {
        assert!(check_code_name("stripe_2-b").is_ok());
        for bad in ["", "Stripe", "a b", "a/b"] {
            assert!(check_code_name(bad).is_err(), "{bad:?}");
        }
    }
}
