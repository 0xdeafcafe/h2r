//! Block-out to concepts, the board (docs/apps/studio/concepts.md, "Flow 2",
//! "The board"): the rules that do not need the App. The App's side
//! (estimates, sets, the dispatch thread, the owner's Key, Pick, Keep,
//! Accept and Settle) is `app::concepts`; the socket's is `api::concepts`.
//!
//! - [`passes`]: the clay and ID passes of a pinned view (a top view or an
//!   eye view).
//! - [`adherence`]: how far a painting keeps the clay's composition.
//! - Here: what a request is allowed to send ([`check_brief`],
//!   [`Steering::check`]), the prompt ([`prompt`]), the count bound
//!   ([`count_check`]), digests and the package's paths.
//!
//! Only each view's clay pass is sent, as the edit input with a mask that leaves
//! the whole picture editable; no retail picture, path or other input is.
//! The prompt opens with the approved brief's text (or says the set is
//! unbriefed), then the framing that keeps the clay's composition. Codex is
//! the default source (the user's ChatGPT allowance): no USD is estimated or
//! recorded for it. An explicit `openai` request is the paid one: a USD
//! quote from `ai::budget`'s price table, held against the month's cap and
//! charged per finished image (`app::concepts`, "Spend").

pub mod adherence;
pub mod passes;
#[cfg(test)]
mod tests;

use reference_kit::brief::{Brief, Stamp, leak};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Images a set may make without `confirm` (3 views × 3 paintings).
pub const UNCONFIRMED: usize = 9;
/// Images a set may make at all (6 views × 4 paintings).
pub const MOST: usize = 24;
/// Views a set may have.
pub const MOST_VIEWS: usize = 6;
/// Paintings of each view when a request names no count.
pub const CANDIDATES: usize = 3;
/// The longest steering text, characters.
pub const STEER_MAX: usize = 200;

/// The name of the one eye view `view` (not `views`) asks for, and its
/// directory in the package.
pub const VIEW: &str = "eye";
/// The default board's views: the top view fitted to the bounds, a fitted
/// three-quarter view, and the World's camera.
pub const TOP: &str = "top";
pub const OVERVIEW: &str = "overview";
pub const WORLD: &str = "world";
/// The package directory, under `sources/<map>/`.
pub const DIR: &str = "concepts";
pub const CHOSEN: &str = "chosen.yaml";
pub const SET_FILE: &str = "set.yaml";
/// The rule Accept adds to the package's `.gitattributes`: kept paintings
/// and passes go through Git LFS.
pub const LFS_RULE: &str = "sources/*/concepts/**/*.png filter=lfs diff=lfs merge=lfs -text";
/// How Codex runs are accounted: the user's ChatGPT allowance, no USD.
pub const CODEX_ACCOUNTING: &str = "chatgpt_allowance";
/// How OpenAI runs are accounted: the owner's API key, USD estimated from
/// the price table and charged to the ledger.
pub const OPENAI_ACCOUNTING: &str = "openai_api";
/// The ledger and cap provider of a paid concept run.
pub const OPENAI: &str = "openai";
/// The qualities a paid run may ask for (each has a price).
pub const QUALITIES: [&str; 3] = ["low", "medium", "high"];

/// The framing every request carries after its brief: keep the clay's
/// composition, paint the surfaces, Bungie-era Halo only.
pub const FRAMING: &str = "Paint a concept painting of this game level for an original game, informed only by Bungie-era Halo (Halo 1 to Halo 3) art direction. \
The attached image is a clay render of the level's block-out from the camera the painting is for. Keep its composition exactly: the same camera, horizon and framing, and the position, size and outline of every surface. \
Paint materials, lighting and atmosphere onto those surfaces. Add no structure, remove none, and do not move the camera. \
No text, labels, logos, interface or watermark.";

/// What an orthographic top view's prompt adds after the framing.
pub const TOP_FRAMING: &str = "This view looks straight down on the level: an orthographic plan with no perspective and no horizon. Paint the surfaces as seen from directly above.";

/// The prompt of one view: the set's prompt, and for a top view the line
/// that says it is a plan.
pub fn view_prompt(base: &str, ortho: bool) -> String {
    if ortho { format!("{base}\n\n{TOP_FRAMING}") } else { base.to_owned() }
}

/// A cell's address on the board: `<view>/<sample>`.
pub fn address(view: &str, sample: &str) -> String {
    format!("{view}/{sample}")
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Biome, mood and time of day: short words for the prompt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steering {
    pub biome: String,
    pub mood: String,
    pub time: String,
}

impl Steering {
    /// At most [`STEER_MAX`] characters each, and nothing a brief may not
    /// carry (a path, a picture's name, a digest).
    pub fn check(&self) -> Result<(), String> {
        for (k, v) in [("biome", &self.biome), ("mood", &self.mood), ("time", &self.time)] {
            if v.chars().count() > STEER_MAX {
                return Err(format!("steering.{k}: at most {STEER_MAX} characters"));
            }
            if let Some(what) = leak(v) {
                return Err(format!("steering.{k} carries {what}: steering is words only"));
            }
        }
        Ok(())
    }

    pub fn json(&self) -> Value {
        json!({"biome": self.biome, "mood": self.mood, "time": self.time})
    }

    fn lines(&self) -> String {
        let mut out = String::new();
        for (k, v) in [("Biome", &self.biome), ("Mood", &self.mood), ("Time of day", &self.time)] {
            if !v.trim().is_empty() {
                out.push_str(&format!("{k}: {}.\n", v.trim().trim_end_matches('.')));
            }
        }
        out
    }
}

/// What steers a set: an approved, current brief, or the owner's explicit
/// `unbriefed: true`.
#[derive(Clone, Debug, PartialEq)]
pub enum Briefing {
    Brief { stamp: Stamp, text: String, cards: Vec<String> },
    Unbriefed,
}

impl Briefing {
    pub fn of(brief: &Brief) -> Briefing {
        Briefing::Brief { stamp: brief.stamp(), text: brief.text.clone(), cards: brief.cards.clone() }
    }

    pub fn unbriefed(&self) -> bool {
        matches!(self, Briefing::Unbriefed)
    }

    pub fn stamp(&self) -> Option<&Stamp> {
        match self {
            Briefing::Brief { stamp, .. } => Some(stamp),
            Briefing::Unbriefed => None,
        }
    }

    pub fn json(&self) -> Value {
        match self {
            Briefing::Brief { stamp, cards, .. } => json!({
                "sha256": stamp.sha256,
                "index_revision": stamp.index_revision,
                "cards": cards,
            }),
            Briefing::Unbriefed => Value::Null,
        }
    }
}

/// A brief a concept set may take: approved cards only, cut from the
/// cards' index as it is now (`current`), and carrying no path, picture or
/// digest.
pub fn check_brief(brief: &Brief, current: Option<&str>) -> Result<(), String> {
    if !brief.proposed.is_empty() {
        return Err(format!(
            "brief {}: {} still proposed; concepts take approved cards only (cut it without allow_proposed)",
            brief.sha256,
            brief.proposed.join(", ")
        ));
    }
    if brief.cards.is_empty() {
        return Err(format!("brief {}: it holds no card; cut one with approved cards, or set unbriefed", brief.sha256));
    }
    let Some(current) = current else {
        return Err("the cards' index does not read here: the brief cannot be checked as current".into());
    };
    if brief.index_revision != current {
        return Err(format!(
            "brief {} was cut from cards at index {}; they are at {current} now: cut it again",
            brief.sha256, brief.index_revision
        ));
    }
    if let Some(what) = leak(&brief.text) {
        return Err(format!("brief {}: its text carries {what}", brief.sha256));
    }
    Ok(())
}

/// The prompt a painting is asked with: the brief's text (or the unbriefed
/// line), the framing, then the steering.
pub fn prompt(briefing: &Briefing, steering: &Steering) -> String {
    let mut out = String::new();
    match briefing {
        Briefing::Brief { text, .. } => {
            out.push_str(text.trim());
            out.push_str("\n\n");
        }
        Briefing::Unbriefed => {
            out.push_str("Unbriefed: no approved reference card steers this painting.\n\n");
        }
    }
    out.push_str(FRAMING);
    let lines = steering.lines();
    if !lines.is_empty() {
        out.push_str("\n\n");
        out.push_str(lines.trim_end());
    }
    out
}

/// The count of images a set makes, checked: at least one, at most
/// [`MOST`], and more than [`UNCONFIRMED`] only with `confirm`.
pub fn count_check(images: usize, confirm: bool) -> Result<(), CountError> {
    if images == 0 || images > MOST {
        return Err(CountError::Bound);
    }
    if images > UNCONFIRMED && !confirm {
        return Err(CountError::Confirm);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountError {
    /// Outside 1..=MOST.
    Bound,
    /// More than UNCONFIRMED without `confirm`.
    Confirm,
}

/// The generator size nearest the view's aspect: landscape, portrait or
/// square, as Codex and OpenAI make them.
pub fn generator_size(width: u32, height: u32) -> (u32, u32) {
    if width * 4 > height * 5 {
        (1536, 1024)
    } else if height * 4 > width * 5 {
        (1024, 1536)
    } else {
        (1024, 1024)
    }
}

/// The sample IDs of a view's `n` candidates.
pub fn samples(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("s{i}")).collect()
}

/// A completed sample is reused only for the same source, prompt, input
/// digests, size, brief and sample ID: this is that identity.
pub fn sample_key(source: &str, prompt: &str, clay: &str, mask: &str, size: (u32, u32), brief: Option<&str>, sample: &str) -> String {
    let v = json!({
        "source": source,
        "prompt": prompt,
        "clay": clay,
        "mask": mask,
        "size": [size.0, size.1],
        "brief": brief,
        "sample": sample,
    });
    sha256_hex(v.to_string().as_bytes())
}

/// A request ID an agent may give: 1 to 40 of `A-Z a-z 0-9 _ -`.
pub fn request_id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A view's name, which is its directory in the package and the first half
/// of its cells' addresses: as a request ID.
pub fn view_name_ok(s: &str) -> bool {
    request_id_ok(s)
}

/// The package's `.gitattributes` with [`LFS_RULE`], or `None` when it
/// already has it.
pub fn with_lfs_rule(attributes: &str) -> Option<String> {
    if attributes.lines().any(|l| l.trim() == LFS_RULE) {
        return None;
    }
    let mut out = attributes.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("# Studio: kept concept paintings and their passes (docs/apps/studio/concepts.md).\n");
    out.push_str(LFS_RULE);
    out.push('\n');
    Some(out)
}

/// A set's files are JSON, which reads as YAML too: pretty, one newline.
pub fn yaml_text(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
    s.push('\n');
    s
}
