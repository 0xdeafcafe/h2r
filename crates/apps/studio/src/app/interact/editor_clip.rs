//! Clipboard payloads for the editing benches.
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{App, Clip, PasteTo, describe};
use crate::app::mixes::Copied;
use crate::app::model_damage::edit::StepEdit;

#[derive(Clone, Debug)]
pub struct SoundClip(pub(in crate::app) Arc<Copied>);

impl PartialEq for SoundClip {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTable {
    Looks,
    Damage,
}

impl ModelTable {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Looks => "Look cells",
            Self::Damage => "Damage cells",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LookCell {
    Nothing,
    Version(Option<String>),
    Thing(Option<String>),
    Share(f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DamageCell {
    Nothing,
    New(Option<String>),
    Step(Box<StepEdit>),
    Share(f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModelClip {
    Looks(Vec<Vec<Option<LookCell>>>),
    Damage(Vec<Vec<Option<DamageCell>>>),
}

impl ModelClip {
    pub(crate) fn table(&self) -> ModelTable {
        match self {
            Self::Looks(_) => ModelTable::Looks,
            Self::Damage(_) => ModelTable::Damage,
        }
    }
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(v: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(v[key].clone()).map_err(|why| format!("{key}: {why}"))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn copy_package_hud(&mut self, name: &str, pieces: &[String]) -> Result<Vec<String>, String> {
        #[cfg(any(feature = "native", feature = "web-screens"))]
        return self.package_take(name, pieces);
        #[cfg(not(any(feature = "native", feature = "web-screens")))]
        {
            let _ = (name, pieces);
            Err("Package HUD editing is unavailable in this build".into())
        }
    }

    pub(super) fn cut_package_hud(&mut self, name: &str, pieces: &[String]) -> Result<(), String> {
        #[cfg(any(feature = "native", feature = "web-screens"))]
        return self.package_delete(name, pieces);
        #[cfg(not(any(feature = "native", feature = "web-screens")))]
        {
            let _ = (name, pieces);
            Err("Package HUD editing is unavailable in this build".into())
        }
    }

    pub(super) fn paste_package_hud(&mut self, name: &str, at: Option<usize>, pieces: &[String]) -> Result<(), String> {
        #[cfg(any(feature = "native", feature = "web-screens"))]
        return self.package_insert(name, at, pieces).map(drop);
        #[cfg(not(any(feature = "native", feature = "web-screens")))]
        {
            let _ = (name, at, pieces);
            Err("Package HUD editing is unavailable in this build".into())
        }
    }

    /// Check the system clipboard and identify a mismatched editor payload
    /// before an edit can change the document.
    pub(crate) fn checked_clip(&mut self, to: &PasteTo, system: Option<&str>) -> Result<Clip, String> {
        if let Some(text) = system {
            self.interact.sync_system(text);
        }
        let clip = self.clip().ok_or("the clipboard is empty")?;
        if let Some(why) = editor_refusal(to, clip) {
            return Err(why);
        }
        Ok(clip.clone())
    }

    pub(crate) fn editor_paste_refusal(&self, to: &PasteTo, system: Option<&str>) -> Option<String> {
        match self.clip_with(system) {
            Some(clip) => editor_refusal(to, &clip),
            None => Some("The clipboard is empty".into()),
        }
    }

    pub(crate) fn take_model_paste(&mut self, table: ModelTable) -> Option<ModelClip> {
        if self.interact.model_paste.as_ref()?.table() == table {
            self.interact.model_paste.take()
        } else {
            None
        }
    }
}

fn editor_refusal(to: &PasteTo, clip: &Clip) -> Option<String> {
    let (fits, takes) = match to {
        PasteTo::Pose(_) => (matches!(clip, Clip::Pose { .. }), "a bone pose"),
        PasteTo::Sound { .. } => (matches!(clip, Clip::Sound(_)), "sound clips"),
        PasteTo::PackageHud { .. } => (matches!(clip, Clip::PackageHud(_)), "package HUD pieces"),
        PasteTo::Model(table) => (matches!(clip, Clip::Model(data) if data.table() == *table), table.words()),
        _ => return None,
    };
    (!fits).then(|| format!("The clipboard holds {}. Paste here takes {takes}", describe(clip)))
}
