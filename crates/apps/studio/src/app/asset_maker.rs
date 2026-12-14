//! Asset makers on the app (docs/apps/studio/asset-makers.md): "Make one
//! like this" over the image jobs, "Make with code" over sandboxed
//! generator scripts. `make.*` (`api::asset_maker`) and the Make window
//! call these; the Keep step is the owner's.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use bitmap_edit::LayerId;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::App;
use super::assets::CopyRefusal;
use super::bitmap_import::import_bitmap;
use super::sound_import::{import_sound, package_dir};
use super::image_gen::GenInput;
use super::textures::BitmapAction;
use crate::asset_maker::code::{self, Described};
use crate::asset_maker::{self as maker, CodeRun, CodeState, LikeSet, Source, Traits};
use crate::imagegen::Alpha;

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

    /// The window's "make one like this": three candidates of the bitmap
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
            bitmap: slot.bitmap,
            image: slot.image,
            traits,
            source,
            prompt,
            jobs,
            dir,
            original,
            sheet: None,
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
        let mut sheet_error = None;
        if !running && !pictures.is_empty() && sheet.is_none() {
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
            }
        }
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
            "sheet_error": sheet_error,
            "kept": set.kept,
        }))
    }

    /// The owner's Keep: candidate `candidate` of set `id` into the local
    /// package `package` as a `bitmap` item for `tag`, with its provenance.
    pub fn make_like_keep(&mut self, id: u64, candidate: usize, package: &str, tag: &str) -> Result<Value, CopyRefusal> {
        self.imagegen.poll();
        let set = self.maker.set(id).ok_or_else(|| CopyRefusal::Params(format!("no set {id}")))?.clone();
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
            "stored": "the build writes one linear ARGB8888 image with no mips (workspace::bitmap)",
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
            state: CodeState::Running(rx),
            kept: None,
        });
        Ok(id)
    }

    /// Collects finished runs, and re-runs the newest run of a script that
    /// was edited since (the Make window calls this each frame).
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

    /// The owner's Keep of a finished run: the script, its parameter values
    /// and a provenance record go into the package's `generators/` folder,
    /// and the output is imported as a bitmap or sound item for `tag`.
    pub fn make_code_keep(&mut self, id: u64, package: &str, tag: &str) -> Result<Value, CopyRefusal> {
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
        check_code_name(&name).map_err(CopyRefusal::Params)?;
        let data = self.data_root();
        let dir = package_dir(&data, package)?;
        let gens = dir.join("generators");
        std::fs::create_dir_all(&gens).map_err(|e| CopyRefusal::Failed(format!("{}: {e}", gens.display())))?;
        let ext = script.extension().and_then(|e| e.to_str()).unwrap_or("py");
        let kept_script = gens.join(format!("{name}.{ext}"));
        let bytes = std::fs::read(&script).map_err(|e| CopyRefusal::Failed(format!("{}: {e}", script.display())))?;
        let w = |p: &Path, b: &[u8]| std::fs::write(p, b).map_err(|e| CopyRefusal::Failed(format!("{}: {e}", p.display())));
        w(&kept_script, &bytes)?;
        let params_file = gens.join(format!("{name}.params.json"));
        w(&params_file, serde_json::to_string_pretty(&params).expect("plain data").as_bytes())?;
        let mut out = if kind == "wav" {
            import_sound(&data, &made.output.path, package, tag, None)?
        } else {
            import_bitmap(&data, &made.output.path, package, tag)?
        };
        let record = json!({
            "kind": "h2recomp generated by script",
            "note": "Original art written by a generator script, kept with the package so the asset can be remade: python3 generators/<name>.py --out DIR --params <name>.params.json",
            "tag": tag,
            "script": format!("generators/{name}.{ext}"),
            "script_sha256": sha256(&bytes),
            "params": params,
            "output": made.output.json(),
        });
        w(&gens.join(format!("{name}.generator.json")), serde_json::to_string_pretty(&record).expect("plain data").as_bytes())?;
        out["generator"] = json!({"script": kept_script.display().to_string(), "params": params_file.display().to_string()});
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
            let Ok(rush) = crate::ui::console::chat::find_rush() else { return };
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

    #[test]
    fn a_script_name_is_checked_before_run_and_keep() {
        assert!(check_code_name("stripe_2-b").is_ok());
        for bad in ["", "Stripe", "a b", "a/b"] {
            assert!(check_code_name(bad).is_err(), "{bad:?}");
        }
    }
}
