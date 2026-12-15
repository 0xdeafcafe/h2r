//! Map-independent cinematic source documents. Each draft is saved on its own
//! so editing one window's draft leaves other drafts alone.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::{App, frame, graph::Address};

#[derive(Clone, Debug)]
pub struct Draft {
    pub id: u64,
    pub title: String,
    pub source: String,
}

pub struct CueEdit {
    pub draft: u64,
    pub span: (usize, usize),
    pub before: String,
    pub text: String,
}

#[derive(Default)]
pub struct Drafts {
    pub active: Option<Draft>,
    pub cue: Option<CueEdit>,
    pub issue: Option<String>,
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

impl App {
    pub(super) fn open_cinematic_drafts(&mut self, create: bool) {
        if create {
            self.new_cinematic_draft();
        }
        let address = Address::Other {
            kind: "cine".into(),
            rest: "drafts".into(),
        };
        if !self
            .frame
            .chain
            .current()
            .is_some_and(|link| link.address == address)
        {
            self.frame.peek = None;
            self.frame.chain.hop(frame::Link {
                address,
                lens: "primary".into(),
                selection: None,
                scope: frame::Scope::Everywhere,
            });
        }
    }

    pub(crate) fn new_cinematic_draft(&mut self) {
        self.cinematic_drafts.cue = None;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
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
        self.save_cinematic_draft();
    }

    pub(crate) fn save_cinematic_draft(&mut self) {
        if let Some(draft) = &self.cinematic_drafts.active {
            self.cinematic_drafts.issue = save(&self.data_root(), draft)
                .err()
                .map(|why| why.to_string());
        }
    }
}
