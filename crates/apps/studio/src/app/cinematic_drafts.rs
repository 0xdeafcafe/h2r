//! Map-independent cinematic source documents. Each draft is saved on its own
//! so editing one window's draft leaves other drafts alone.
//!
//! A cue picked on the draft's timeline is edited in a field of its own
//! ([`CueEdit`]). That edit is never skipped: Compile, picking another cue,
//! opening another draft and a new draft each write it into the source
//! first ([`App::cinematic_cue_apply`]), and when it cannot be written (the
//! source changed under it) the action stops and the typed text stays.
//! Compile is offered only once the draft compiles into the open map: a
//! dry run ([`App::cinematic_draft_fit`]) says up front why a map cannot
//! take it (docs/apps/studio/cinematics.md, "Cinematics in Studio").

use std::path::{Path, PathBuf};

use ::timeline::host_clock::since_unix_epoch;
use hostfs as fs;

use serde_json::{Value, json};

use super::App;

#[derive(Clone, Debug)]
pub struct Draft {
    pub id: u64,
    pub title: String,
    pub source: String,
}

/// A cue being edited: its draft, its span in the draft's source, the text
/// it had there and the text typed.
#[derive(Clone, Debug)]
pub struct CueEdit {
    pub draft: u64,
    pub span: (usize, usize),
    pub before: String,
    pub text: String,
}

impl CueEdit {
    /// Whether the typed text differs from the cue's.
    pub fn edited(&self) -> bool {
        self.text.trim() != self.before
    }
}

/// The dry run of the active draft against the open map: the source and
/// session revision it ran for, and whether the map takes it.
#[derive(Clone, Debug)]
pub struct Fit {
    pub source: String,
    pub rev: Option<u64>,
    pub result: Result<(), String>,
}

#[derive(Default)]
pub struct Drafts {
    pub active: Option<Draft>,
    pub cue: Option<CueEdit>,
    /// Why the draft's file did not save.
    pub issue: Option<String>,
    /// What the last cue write or compile said: `Ok` a line, `Err` why it
    /// stopped.
    pub said: Option<Result<String, String>>,
    pub fit: Option<Fit>,
}

fn directory(data: &Path) -> PathBuf {
    data.join("studio").join("cinematic-drafts")
}

pub fn saved(data: &Path) -> std::io::Result<Vec<Draft>> {
    let dir = match fs::read_dir(directory(data)) {
        Ok(dir) => dir,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(why),
    };
    let mut drafts = Vec::new();
    for row in dir {
        let path = row?.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            let doc: Value = serde_json::from_slice(&fs::read(&path)?)?;
            let read = || -> Option<Draft> {
                Some(Draft {
                    id: doc["id"].as_u64()?,
                    title: doc["title"].as_str()?.to_owned(),
                    source: doc["source"].as_str()?.to_owned(),
                })
            };
            let draft = read().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} has no draft id, title or source", path.display()),
                )
            })?;
            drafts.push(draft);
        }
    }
    drafts.sort_by_key(|d| std::cmp::Reverse(d.id));
    Ok(drafts)
}

pub fn save(data: &Path, draft: &Draft) -> std::io::Result<()> {
    let path = directory(data).join(format!("{}.json", draft.id));
    let doc = json!({ "id": draft.id, "title": draft.title, "source": draft.source });
    content::store::write_atomic(&path, &serde_json::to_vec_pretty(&doc)?)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Show the open level's Cinematic screen: with its question how a new
    /// one starts when `create`, and else with a script draft in its pane,
    /// the last one saved or a new one.
    #[cfg(feature = "native")]
    pub(super) fn open_cinematic_drafts(&mut self, create: bool) {
        if !self.choose_level_tab(super::level_tab::LevelTab::Cinematics) {
            self.info("Cinematics belong to a level. Open one first");
            return;
        }
        if create {
            self.cinematics.authored.form = Some(super::cinematics::authored::NewForm::default());
        } else if self.cinematic_drafts.active.is_none() {
            match saved(&self.data_root()) {
                Ok(drafts) if !drafts.is_empty() => self.cinematic_drafts.active = drafts.into_iter().next(),
                _ => {
                    self.new_cinematic_draft();
                }
            }
        }
    }

    /// A new draft, once the cue in hand is written; `false` (and the cue
    /// kept, with why) when it cannot be.
    pub(crate) fn new_cinematic_draft(&mut self) -> bool {
        if self.cinematic_cue_apply().is_err() {
            return false;
        }
        self.cinematic_drafts.cue = None;
        let time = since_unix_epoch();
        let id = (time.as_nanos() as u64).max(
            self.cinematic_drafts
                .active
                .as_ref()
                .map_or(0, |draft| draft.id.saturating_add(1)),
        );
        self.cinematic_drafts.active = Some(Draft {
            id,
            title: "Untitled cinematic".into(),
            source: format!(
                "(script static void shot_{}\n    (cinematic_start)\n    (cinematic_stop)\n)\n",
                id
            ),
        });
        self.cinematic_drafts.fit = None;
        self.save_cinematic_draft();
        true
    }

    pub(crate) fn save_cinematic_draft(&mut self) {
        if let Some(draft) = &self.cinematic_drafts.active {
            self.cinematic_drafts.issue = save(&self.data_root(), draft)
                .err()
                .map(|why| why.to_string());
        }
    }

    /// Write the cue in hand into its draft's source and save the draft:
    /// `Ok(true)` when it changed the source, `Ok(false)` when there was
    /// no cue or it was not edited. When the source no longer holds the
    /// cue's text where it was picked (the source was edited since), or
    /// its draft is not the open one, nothing is written, the cue keeps
    /// the typed text, and why is said.
    pub fn cinematic_cue_apply(&mut self) -> Result<bool, String> {
        let d = &mut self.cinematic_drafts;
        let Some(cue) = d.cue.clone() else {
            return Ok(false);
        };
        if !cue.edited() {
            d.cue = None;
            return Ok(false);
        }
        let why = match d.active.as_mut() {
            Some(draft) if draft.id == cue.draft => {
                let (start, end) = cue.span;
                if draft.source.get(start..end) == Some(cue.before.as_str()) {
                    draft.source.replace_range(start..end, cue.text.trim());
                    None
                } else {
                    Some(format!(
                        "the cue {:?} is no longer at its place in the source (the source was edited): the typed text {:?} is kept; pick the cue again and paste it",
                        cue.before,
                        cue.text.trim()
                    ))
                }
            }
            _ => Some(format!("the cue's draft is not open: the typed text {:?} is kept", cue.text.trim())),
        };
        if let Some(why) = why {
            d.said = Some(Err(why.clone()));
            return Err(why);
        }
        d.cue = None;
        d.said = Some(Ok(format!("cue written: {}", cue.text.trim())));
        self.save_cinematic_draft();
        Ok(true)
    }

    /// Edit the cue at `span` of the open draft, once the cue in hand is
    /// written (else that one stays, with why).
    pub fn cinematic_cue_pick(&mut self, span: (usize, usize)) -> Result<(), String> {
        if self.cinematic_drafts.cue.as_ref().is_some_and(|c| c.span == span) {
            return Ok(());
        }
        self.cinematic_cue_apply()?;
        let draft = self.cinematic_drafts.active.as_ref().ok_or("no draft is open")?;
        let text = draft
            .source
            .get(span.0..span.1)
            .ok_or_else(|| format!("no cue at {span:?} in the draft"))?
            .to_owned();
        self.cinematic_drafts.cue = Some(CueEdit { draft: draft.id, span, before: text.clone(), text });
        Ok(())
    }

    /// Open `draft`, once the cue in hand is written (else nothing changes,
    /// with why).
    pub fn cinematic_draft_switch(&mut self, draft: Draft) -> Result<(), String> {
        self.cinematic_cue_apply()?;
        let d = &mut self.cinematic_drafts;
        d.active = Some(draft);
        d.cue = None;
        d.issue = None;
        d.fit = None;
        Ok(())
    }

    /// Whether the open map takes the open draft: a dry run of the
    /// Scripts compiler (nothing is written), kept until the source or the
    /// map changes. `Err` says why not, before any Compile is offered.
    pub fn cinematic_draft_fit(&mut self) -> Result<(), String> {
        let source = self
            .cinematic_drafts
            .active
            .as_ref()
            .map(|d| d.source.clone())
            .ok_or("no draft is open")?;
        let rev = self.session.is_open().then(|| self.session.world_rev());
        if let Some(f) = &self.cinematic_drafts.fit
            && f.source == source
            && f.rev == rev
        {
            return f.result.clone();
        }
        let result = match (self.session.map_name().map(str::to_owned), rev) {
            (Some(map), Some(_)) => self
                .script_compile(&source, None, false)
                .map(drop)
                .map_err(|e| format!("{map} cannot take this draft: {}", e.line())),
            _ => Err("open a scenario to compile the draft into it".to_owned()),
        };
        if result.as_ref().is_err_and(|why| super::art_reads::is_reading(why)) {
            return result;
        }
        self.cinematic_drafts.fit = Some(Fit { source, rev, result: result.clone() });
        result
    }

    /// Compile the open draft into the open map: the cue in hand written
    /// first (a cue that cannot be written stops it, the text kept), then
    /// the dry run, then the compile, one Scripts undo step.
    pub fn cinematic_draft_compile(&mut self) -> Result<(), String> {
        let done = self
            .cinematic_cue_apply()
            .and_then(|_| self.cinematic_draft_fit())
            .and_then(|()| {
                let source = self.cinematic_drafts.active.as_ref().map(|d| d.source.clone()).unwrap_or_default();
                self.script_compile(&source, None, true).map(drop).map_err(|e| e.line())
            });
        self.cinematic_drafts.said = Some(match &done {
            Ok(()) => Ok("compiled into the map's scripts (unsaved)".to_owned()),
            Err(why) => Err(why.clone()),
        });
        done
    }
}
