//! Asset makers: "Make one like this" (a brief from the measured traits of
//! an asset, candidates from the default image source, shown beside the
//! original) and "Make with code" (a generator script run in a sandbox).
//! The App side is `app::asset_maker`, the API `api::asset_maker`, the
//! design docs/apps/studio/asset-makers.md.
//!
//! Nothing of the original's pixels reaches a generator: a brief carries
//! words and numbers (`traits`), the original's PNG is kept under
//! `<data>/reference/make/`, where `image.generate`'s brief check refuses
//! it as a reference, and it is only ever drawn beside the candidates.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Instant, SystemTime};

use serde_json::{Map, Value, json};

use crate::app::new_asset::{Made, TargetCheck};

#[cfg(windows)]
mod app_container;
pub mod code;
pub mod references;
pub mod traits;

pub use traits::Traits;

/// Candidates one "make one like this" asks for.
pub const MAX_CANDIDATES: usize = 4;

/// Where a brief's style came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// `cards` (art-bible cards cut by `reference.brief`) or `traits`
    /// (the asset's measured traits alone).
    pub kind: &'static str,
    /// `halo1`, `halo2` or `halo3`: the game the asset is from.
    pub game: String,
    /// Why this source, in a line.
    pub note: String,
    pub cards: Vec<String>,
    pub brief: Option<reference_kit::brief::Stamp>,
    pub dropped: Vec<String>,
}

impl Source {
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind, "game": self.game, "note": self.note, "cards": self.cards,
            "brief": self.brief.as_ref().map(|b| json!({"sha256": b.sha256, "index_revision": b.index_revision})),
            "dropped": self.dropped,
        })
    }

    /// The citation a report or commit message carries.
    pub fn cite(&self) -> String {
        match &self.brief {
            Some(b) => format!(
                "brief {} (index {}): cards {}; dropped {}",
                b.sha256,
                b.index_revision,
                self.cards.join(", "),
                if self.dropped.is_empty() { "none".into() } else { self.dropped.join(", ") }
            ),
            None => format!("no card: {}", self.note),
        }
    }
}

/// The source of the style for an asset of `game`. Halo 2 takes the art
/// bible's cards; any other game takes none unless the caller names some,
/// because the bible's cards are Halo 2's. `cut` is the brief when cards
/// applied: `(stamp, cards, dropped)`.
pub fn source_for(
    game: &str,
    cut: Option<(reference_kit::brief::Stamp, Vec<String>, Vec<String>)>,
) -> Source {
    let (kind, note) = match (&cut, game) {
        (Some(_), "halo2") => ("cards", "the visual bible's approved Halo 2 cards for an image".to_owned()),
        (Some(_), g) => ("cards", format!("cards the caller named for a {g} asset, plus the measured traits")),
        (None, "halo2") => (
            "traits",
            "no approved art-bible card covers this image: the measured traits of the original alone".to_owned(),
        ),
        (None, g) => (
            "traits",
            format!("a {g} asset: the art bible's cards are Halo 2's, so the measured traits of the original alone steer it"),
        ),
    };
    let (brief, cards, dropped) = match cut {
        Some((b, c, d)) => (Some(b), c, d),
        None => (None, Vec::new(), Vec::new()),
    };
    Source { kind, game: game.to_owned(), note, cards, brief, dropped }
}

/// The prompt for candidates like an asset: the brief's text (when cards
/// were cut), the measured traits, what to make.
pub fn like_prompt(brief_text: Option<&str>, traits: &Traits, source: &Source, notes: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(t) = brief_text.filter(|t| !t.trim().is_empty()) {
        out.push_str(t.trim());
        out.push_str("\n\n");
    }
    out.push_str(&format!("Style source: {}.\n", source.note));
    out.push_str(
        "Make one new, original picture to sit in the same set as an existing in-game asset. \
         You are not shown the asset: match what was measured on it. ",
    );
    out.push_str(&traits.sentences());
    out.push_str("\n\n");
    out.push_str(notes.map(str::trim).filter(|n| !n.is_empty()).unwrap_or(
        "Draw a different subject of the same kind, with the same framing, palette and line weight.",
    ));
    out
}

/// The comparison sheet: the original, then each candidate, side by side
/// at `scale` times their pixel size over a checkerboard, so the owner
/// judges them at the size the game shows them. PNG bytes.
pub fn sheet(original: &(u32, u32, Vec<u8>), candidates: &[(u32, u32, Vec<u8>)], scale: u32) -> Result<Vec<u8>, String> {
    const GAP: u32 = 8;
    let scale = scale.clamp(1, 8);
    let tiles: Vec<&(u32, u32, Vec<u8>)> = std::iter::once(original).chain(candidates).collect();
    let height = tiles.iter().map(|t| t.1 * scale).max().unwrap_or(0) + 2 * GAP;
    let width = tiles.iter().map(|t| t.0 * scale + GAP).sum::<u32>() + GAP;
    if width as u64 * height as u64 > 64 << 20 {
        return Err(format!("a {width} by {height} sheet is too large: lower the scale"));
    }
    let mut px = vec![0u8; (width * height * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[24, 24, 24, 255]);
    }
    let mut x0 = GAP;
    for (w, h, rgba) in tiles {
        for y in 0..h * scale {
            for x in 0..w * scale {
                let s = ((y / scale) * w + x / scale) as usize * 4;
                let a = rgba[s + 3] as u32;
                let back = if ((x / 8) + (y / 8)) % 2 == 0 { 48 } else { 64 };
                let d = (((y + GAP) * width) + x0 + x) as usize * 4;
                for c in 0..3 {
                    px[d + c] = ((rgba[s + c] as u32 * a + back * (255 - a)) / 255) as u8;
                }
            }
        }
        x0 += w * scale + GAP;
    }
    bitmap_edit::encode_png(width, height, &px).map_err(|e| e.to_string())
}

/// One "make one like this": the asset, how it was measured and briefed,
/// and the candidate jobs.
#[derive(Clone, Debug)]
pub struct LikeSet {
    pub id: u64,
    /// The bitmap as the request named it (the Make page's `like`): the
    /// page shows only the sets of the image it is on.
    pub key: String,
    pub bitmap: String,
    pub image: usize,
    pub traits: Traits,
    pub source: Source,
    pub prompt: String,
    pub jobs: Vec<u64>,
    /// `<data>/reference/make/<id>`: the original's PNG and the sheet.
    pub dir: PathBuf,
    pub original: PathBuf,
    pub sheet: Option<PathBuf>,
    /// Why the sheet could not be made; it is not tried again until
    /// `App::make_like_retry_sheet`.
    pub sheet_error: Option<String>,
    /// What Keep wrote.
    pub kept: Option<Value>,
}

/// One run of a generator script.
pub struct CodeRun {
    pub id: u64,
    pub script: PathBuf,
    pub name: String,
    pub dir: PathBuf,
    pub described: code::Described,
    pub params: Map<String, Value>,
    pub started: Instant,
    pub script_mtime: Option<SystemTime>,
    /// The SHA-256 of the script as the run started: Keep copies the
    /// script only while it still is this one.
    pub script_sha256: Option<String>,
    pub state: CodeState,
    pub kept: Option<Value>,
}

pub enum CodeState {
    Running(mpsc::Receiver<Result<code::Made, code::RunError>>),
    Done(Result<code::Made, code::RunError>),
}

impl CodeRun {
    pub fn state_name(&self) -> &'static str {
        match &self.state {
            CodeState::Running(_) => "running",
            CodeState::Done(Err(_)) => "failed",
            CodeState::Done(Ok(_)) => "done",
        }
    }

    /// Collects a finished run.
    pub fn poll(&mut self) {
        if let CodeState::Running(rx) = &self.state {
            match rx.try_recv() {
                Ok(r) => self.state = CodeState::Done(r),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = CodeState::Done(Err(code::RunError {
                        kind: "failed",
                        why: "the run's thread ended without an answer".into(),
                        log: String::new(),
                    }))
                }
            }
        }
    }

    pub fn report(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "state": self.state_name(),
            "name": self.name,
            "script": self.script.display().to_string(),
            "dir": self.dir.display().to_string(),
            "elapsed_ms": self.started.elapsed().as_millis() as u64,
            "output_kind": self.described.output,
            "params": self.described.params.iter().map(code::Param::json).collect::<Vec<_>>(),
            "values": self.params,
            "script_current": !self.script_changed(),
            "kept": self.kept,
        });
        match &self.state {
            CodeState::Done(Ok(m)) => {
                v["output"] = m.output.json();
                v["log"] = json!(m.log);
            }
            CodeState::Done(Err(e)) => {
                v["error"] = json!(e.kind);
                v["why"] = json!(e.why);
                v["log"] = json!(e.log);
            }
            CodeState::Running(_) => {}
        }
        v
    }

    /// Whether the script file changed since this run started (a re-run on
    /// edit).
    pub fn script_changed(&self) -> bool {
        std::fs::metadata(&self.script).and_then(|m| m.modified()).ok() != self.script_mtime
    }
}

/// The two makers that have a page of their own (`ui::screens::maker`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Pictures in the style of one of the game's.
    #[default]
    Like,
    /// A picture or a sound that a script draws.
    Code,
}

/// Keep the selected start separate from the last generator's fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    File,
    References,
    Like,
    Code,
    Other,
}

/// The Make page's fields.
#[derive(Default)]
pub struct MakeUi {
    pub picture: Option<references::Draft>,
    pub open: bool,
    pub route: Route,
    pub view: View,
    /// The picture that was picked to make others like, and which of its
    /// images. None for the one that was last worked on
    /// (`App::make_like_of`).
    pub like: Option<(String, usize)>,
    pub notes: String,
    /// What a script is to make.
    pub makes: Made,
    /// The package picked to keep into. Empty for the one saves go to.
    pub package: String,
    pub tag: String,
    pub script: String,
    pub name: String,
    /// Latest edited parameter values awaiting a single run after release.
    pub pending_run: bool,
    /// The slider values of the run shown.
    pub values: Map<String, Value>,
    /// How the last thing asked of the page went.
    pub said: Option<Result<String, String>>,
    /// What Keep would write, for the package and tag in the fields.
    pub check: TargetCheck,
    /// The owner chose to replace a recipe already at the kept asset's
    /// recipe folder (Make with code's Keep).
    pub replace_recipe: bool,
}

/// The makers' state, on the app.
#[derive(Default)]
pub struct Maker {
    /// Also covers indirect API routes such as opening a menu command.
    pub(crate) from_api: bool,
    pub(crate) picture_uses: Option<(references::UseStamp, Result<usize, String>)>,
    pub(crate) pictures: Vec<references::Run>,
    pub(crate) next_reference: u64,
    pub ui: MakeUi,
    pub sets: Vec<LikeSet>,
    pub runs: Vec<CodeRun>,
    pub next_set: u64,
    pub next_run: u64,
}

impl Maker {
    pub fn set(&self, id: u64) -> Option<&LikeSet> {
        self.sets.iter().find(|s| s.id == id)
    }
    pub fn set_mut(&mut self, id: u64) -> Option<&mut LikeSet> {
        self.sets.iter_mut().find(|s| s.id == id)
    }
    pub fn run(&self, id: u64) -> Option<&CodeRun> {
        self.runs.iter().find(|r| r.id == id)
    }
    pub fn run_mut(&mut self, id: u64) -> Option<&mut CodeRun> {
        self.runs.iter_mut().find(|r| r.id == id)
    }
}

/// The message "Make with code" gives the assistant: the brief for a script, the
/// script contract, and where the script goes.
pub fn code_request(
    name: &str,
    kind: &str,
    script: &std::path::Path,
    traits: Option<&Traits>,
    source: Option<&Source>,
    notes: Option<&str>,
) -> String {
    let mut out = format!(
        "Write a generator script for a new in-game asset called `{name}` (a {kind}). Save it at `{}`, \
         then call `make.code.params` and `make.code.run` with that path, look at the result, and \
         edit and run again until it is right. Stop at the preview: the owner decides Keep.\n\n",
        script.display()
    );
    if let Some(s) = source {
        out.push_str(&format!("Style source: {}.\n", s.note));
        if s.brief.is_some() {
            out.push_str(&format!("Cards: {}.\n", s.cite()));
        }
    }
    if let Some(t) = traits {
        out.push_str("The asset it should sit beside, measured (its pixels are not shown to you):\n");
        out.push_str(&t.sentences());
        out.push('\n');
    }
    if let Some(n) = notes.map(str::trim).filter(|n| !n.is_empty()) {
        out.push_str(&format!("\nWhat to make: {n}\n"));
    }
    out.push_str(
        "\nThe script contract:\n\
         - One Go file (`package main`, standard library only: no cgo, no modules, no network). Studio builds it with `go build` and runs the binary in a sandbox that can write only its output directory.\n\
         - `gen --describe` prints JSON: {\"output\": \"png\"|\"wav\", \"params\": [{\"name\", \"label\", \"type\": \"float|int|bool|choice|color\", \"min\", \"max\", \"default\", \"options\"}]}. Each param becomes a slider or control in Studio.\n\
         - `gen --out DIR --params FILE` reads the params JSON (name to value) and writes DIR/out.png (straight RGBA, no alpha where the asset has none) or DIR/out.wav (16-bit PCM).\n\
         - Same params, same bytes: seed any randomness from a param.\n\
         - Draw the way the existing asset is drawn: its size, palette and stroke weight above, and nothing copied from a retail picture.\n",
    );
    out
}
