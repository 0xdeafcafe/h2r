//! The art bible in the app (docs/apps/studio/visual-bible.md, "Review and
//! approval", slice 4): the cards the Library lists, the card page's
//! address (`reference:<id>`), the picks a card makes for a plan or an asset
//! tool, and the verdicts that move a card between states.
//!
//! The encyclopedia's articles (`content/reference/encyclopedia/`) open as
//! `article:<slug>` ([`App::article_open`]).
//!
//! The cards are the committed files of `content/reference/`
//! (`reference_kit`), read again when three seconds old or after a change.
//! A review item of kind `reference` names a card; its verdict moves the
//! card's state in its file ([`App::reference_verdict`]): `accepted` to
//! `approved`, `changes_asked` to `measured`, `discarded` to `retired`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reference_kit::Card;
use reference_kit::encyclopedia::Encyclopedia;
use reference_kit::card::{Evidence, Faction, Kind, State};
use reference_kit::index::load;

use super::App;
use super::review::State as Verdict;

/// How old the read of the cards may be before it is read again.
const FRESH: Duration = Duration::from_secs(3);

/// The factions in the order the Library lists them.
pub const FACTIONS: [Faction; 4] = [Faction::Human, Faction::Covenant, Faction::Forerunner, Faction::Shared];

/// The cards' directory in the checkout the binary was built from.
pub fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/reference")
}

/// The state a verdict gives a card ("Review and approval"): `accepted` to
/// `approved`, `changes_asked` to `measured`, `discarded` to `retired`;
/// a `pending` item gives none.
pub fn verdict_state(verdict: Verdict) -> Option<State> {
    match verdict {
        Verdict::Accepted => Some(State::Approved),
        Verdict::ChangesAsked => Some(State::Measured),
        Verdict::Discarded => Some(State::Retired),
        Verdict::Pending => None,
    }
}

/// A faction as the Library names it.
pub fn faction_name(f: Faction) -> &'static str {
    match f {
        Faction::Human => "Human",
        Faction::Covenant => "Covenant",
        Faction::Forerunner => "Forerunner",
        Faction::Shared => "Shared",
    }
}

/// A kind as a word.
pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Palette => "Palette",
        Kind::Material => "Material",
        Kind::Assembly => "Assembly",
        Kind::Space => "Space",
        Kind::Application => "Application",
    }
}

/// A state as a word.
pub fn state_name(s: State) -> &'static str {
    match s {
        State::Draft => "Draft",
        State::Captured => "Captured",
        State::Measured => "Measured",
        State::Proposed => "Proposed",
        State::Approved => "Approved",
        State::Stale => "Stale",
        State::Retired => "Retired",
    }
}

/// One card as the Library lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub faction: Faction,
    pub kind: Kind,
    pub state: State,
    pub uses: Vec<String>,
    /// Relative to the cards' directory.
    pub path: String,
}

impl Entry {
    pub fn of(path: &str, c: &Card) -> Entry {
        Entry {
            id: c.id.clone(),
            title: c.title.clone(),
            faction: c.faction,
            kind: c.kind,
            state: c.state,
            uses: c.applies_to.uses.clone(),
            path: path.to_owned(),
        }
    }

    /// The name a row shows.
    pub fn name(&self) -> &str {
        if self.title.is_empty() { &self.id } else { &self.title }
    }

    /// Whether every word of `text` is in the card's id, name, faction,
    /// kind, state or uses.
    pub fn matches(&self, text: &str) -> bool {
        let hay = format!(
            "{} {} {} {} {} {}",
            self.id,
            self.title,
            faction_name(self.faction),
            kind_name(self.kind),
            state_name(self.state),
            self.uses.join(" ")
        )
        .to_ascii_lowercase();
        text.split_whitespace().all(|w| hay.contains(&w.to_ascii_lowercase()))
    }

    /// Whether the card applies to a plan tip or an asset: `uses` names a
    /// tip it is retrieved for, and a palette or a material has none, so
    /// it applies to every asset tool.
    pub fn applies(&self, uses: &[&str], asset: bool) -> bool {
        self.state != State::Retired
            && (self.uses.iter().any(|u| uses.contains(&u.as_str()))
                || (asset && matches!(self.kind, Kind::Palette | Kind::Material)))
    }
}

/// A published source of a card, or a line of `sources.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub title: String,
    pub detail: String,
    pub url: String,
}

/// What `sources.md` and the cards' published evidence give the Library's
/// Sources and Retro notes groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub sources: Vec<Source>,
    pub retro: Vec<String>,
}

/// `sources.md`: the bullets under a heading with "retro" in it are retro
/// notes; every other bullet is a source, its first `http` word its url.
pub fn parse_notes(text: &str) -> Notes {
    let mut notes = Notes::default();
    let mut retro = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(h) = line.strip_prefix('#') {
            retro = h.to_ascii_lowercase().contains("retro");
            continue;
        }
        let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) else { continue };
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if retro {
            notes.retro.push(item.to_owned());
            continue;
        }
        let url = item
            .split_whitespace()
            .find(|w| w.trim_matches(['(', '<', ')', '>']).starts_with("http"))
            .map(|w| w.trim_matches(['(', '<', ')', '>', ',', '.']).to_owned())
            .unwrap_or_default();
        let rest = if url.is_empty() { item.to_owned() } else { item.replace(&url, "") };
        let rest = rest.replace("<>", "").replace("()", "");
        let rest = rest.trim_matches(|c: char| c.is_whitespace() || "-:<>()".contains(c));
        let (title, detail) = match rest.split_once(" - ").or_else(|| rest.split_once(": ")) {
            Some((t, d)) => (t.trim().to_owned(), d.trim().to_owned()),
            None => (rest.to_owned(), String::new()),
        };
        notes.sources.push(Source { title, detail, url });
    }
    notes
}

/// The cards' published evidence not yet in `notes`, by url or title.
fn merge_published(notes: &mut Notes, cards: &[Card]) {
    for c in cards {
        for e in &c.evidence {
            let Evidence::Published { title, author, url, observation, .. } = e else { continue };
            let seen = notes
                .sources
                .iter()
                .any(|s| (!url.is_empty() && s.url == *url) || (url.is_empty() && s.title == *title));
            if !seen && !title.is_empty() {
                let detail = if author.is_empty() { observation.clone() } else { author.clone() };
                notes.sources.push(Source { title: title.clone(), detail, url: url.clone() });
            }
        }
    }
}

struct Read {
    at: Instant,
    dir: PathBuf,
    entries: Vec<Entry>,
    notes: Notes,
    unreadable: usize,
    /// The encyclopedia under `<dir>/encyclopedia`.
    articles: Encyclopedia,
}

/// The art bible's state in the app.
#[derive(Default)]
pub struct Reference {
    /// The cards' directory; the checkout's `content/reference` when none.
    pub dir: Option<PathBuf>,
    read: Option<Read>,
    /// Bumped on a change a page must read again for.
    pub rev: u64,
    /// A card to capture again, run by the API loop (`Api::run_preview_asks`).
    pub capture_ask: Option<String>,
    /// The last capture's line, for the page.
    pub captured: Option<String>,
    /// The cards picked for the plan's `references`, and for an asset tool.
    pub plan: BTreeSet<String>,
    pub asset: BTreeSet<String>,
}

impl Reference {
    pub fn dir(&self) -> PathBuf {
        self.dir.clone().unwrap_or_else(default_dir)
    }

    /// Reads the cards again on the next [`Self::entries`].
    pub fn invalidate(&mut self) {
        self.read = None;
        self.rev += 1;
    }

    fn fresh(&mut self) -> &Read {
        let dir = self.dir();
        if self.read.as_ref().is_none_or(|r| r.dir != dir || r.at.elapsed() > FRESH) {
            let loaded = load(&dir).unwrap_or_default();
            let cards: Vec<Card> = loaded.cards.iter().map(|c| c.card.clone()).collect();
            let mut notes = std::fs::read_to_string(dir.join("sources.md")).map(|t| parse_notes(&t)).unwrap_or_default();
            merge_published(&mut notes, &cards);
            let articles = Encyclopedia::load(&dir.join("encyclopedia"));
            self.read = Some(Read {
                at: Instant::now(),
                dir,
                entries: loaded.cards.iter().map(|c| Entry::of(&c.path, &c.card)).collect(),
                notes,
                unreadable: loaded.errors.len(),
                articles,
            });
        }
        self.read.as_ref().expect("read above")
    }

    /// The cards, in path order (factions A to Z, then by id).
    pub fn entries(&mut self) -> &[Entry] {
        &self.fresh().entries
    }

    pub fn notes(&mut self) -> &Notes {
        &self.fresh().notes
    }

    /// The encyclopedia's articles (`content/reference/encyclopedia/`),
    /// read again with the cards.
    pub fn articles(&mut self) -> &Encyclopedia {
        &self.fresh().articles
    }

    /// How many card files did not read as cards.
    pub fn unreadable(&mut self) -> usize {
        self.fresh().unreadable
    }

    /// One card's row.
    pub fn entry(&mut self, id: &str) -> Option<Entry> {
        self.entries().iter().find(|e| e.id == id).cloned()
    }

    /// The cards that apply to a plan tip or an asset tool, approved first,
    /// then proposed, then the rest.
    pub fn applying(&mut self, uses: &[&str], asset: bool) -> Vec<Entry> {
        let mut rows: Vec<Entry> = self.entries().iter().filter(|e| e.applies(uses, asset)).cloned().collect();
        rows.sort_by_key(|e| match e.state {
            State::Approved => 0,
            State::Proposed => 1,
            _ => 2,
        });
        rows
    }
}

/// The text of a card file with its top-level `state` set to `to`; the
/// rest of the file is as it was.
pub fn with_state(text: &str, to: State) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut done = false;
    for line in text.split_inclusive('\n') {
        if !done && let Some(rest) = line.strip_prefix("  \"state\":") {
            let comma = if rest.trim_end().ends_with(',') { "," } else { "" };
            let eol = if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" };
            out.push_str(&format!("  \"state\": \"{}\"{comma}{eol}", to.id()));
            done = true;
            continue;
        }
        out.push_str(line);
    }
    if done {
        return Ok(out);
    }
    // Any other layout is read and written again as pretty JSON.
    let mut v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let object = v
        .as_object_mut()
        .filter(|o| o.contains_key("state"))
        .ok_or("the card file has no top-level \"state\"")?;
    object.insert("state".to_owned(), serde_json::json!(to.id()));
    serde_json::to_string_pretty(&v).map(|t| t + "\n").map_err(|e| e.to_string())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The state a review item's card goes to for `verdict`, checked: a
    /// card is accepted only from `proposed`. Nothing is written.
    pub fn reference_verdict_plan(&mut self, id: &str, verdict: Verdict) -> Result<Option<State>, String> {
        let Some(to) = verdict_state(verdict) else { return Ok(None) };
        let entry = self.reference.entry(id).ok_or_else(|| format!("no card {id:?} (reference.list has them)"))?;
        if verdict == Verdict::Accepted && entry.state != State::Proposed {
            return Err(format!(
                "card {id} is {}, not proposed: only a proposed card is approved",
                entry.state.id()
            ));
        }
        Ok((entry.state != to).then_some(to))
    }

    /// Writes a card's new state into its file and reads the cards again.
    pub fn reference_set_state(&mut self, id: &str, to: State) -> Result<(), String> {
        let entry = self.reference.entry(id).ok_or_else(|| format!("no card {id:?} (reference.list has them)"))?;
        let file = self.reference.dir().join(&entry.path);
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let text = with_state(&text, to).map_err(|e| format!("{}: {e}", file.display()))?;
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
        self.reference.invalidate();
        Ok(())
    }

    /// Opens an encyclopedia article's page (`article:<slug>`) through the
    /// frame chain, as a card opens.
    pub fn article_open(&mut self, slug: &str) {
        use super::frame::{Link, Scope};
        self.frame.chain.open(Link {
            address: super::graph::Address::Other { kind: "article".into(), rest: slug.to_owned() },
            lens: "primary".into(),
            selection: None,
            scope: Scope::Everywhere,
        });
    }

    /// Opens a card's page through the frame chain, as a tag opens.
    pub fn reference_open(&mut self, id: &str) {
        use super::frame::{Link, Scope};
        self.frame.chain.open(Link {
            address: super::graph::Address::Other { kind: "reference".into(), rest: id.to_owned() },
            lens: "primary".into(),
            selection: None,
            scope: Scope::Everywhere,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The verdict table of "Review and approval".
    #[test]
    fn verdicts_map_to_states() {
        assert_eq!(verdict_state(Verdict::Accepted), Some(State::Approved));
        assert_eq!(verdict_state(Verdict::ChangesAsked), Some(State::Measured));
        assert_eq!(verdict_state(Verdict::Discarded), Some(State::Retired));
        assert_eq!(verdict_state(Verdict::Pending), None);
    }

    fn card(id: &str, faction: Faction, kind: Kind, state: State, uses: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            title: String::new(),
            faction,
            kind,
            state,
            uses: uses.iter().map(|u| (*u).to_owned()).collect(),
            path: format!("{}/{id}.card.json", faction.id()),
        }
    }

    #[test]
    fn a_card_applies_by_tip_and_a_palette_to_every_asset_tool() {
        let door = card("steel-gate", Faction::Human, Kind::Assembly, State::Proposed, &["base", "bridge"]);
        let grey = card("grey-plate", Faction::Shared, Kind::Palette, State::Approved, &[]);
        let old = card("old-gate", Faction::Human, Kind::Assembly, State::Retired, &["base"]);
        assert!(door.applies(&["base"], false));
        assert!(!door.applies(&["tunnel"], false));
        assert!(!grey.applies(&["base"], false));
        assert!(grey.applies(&[], true));
        assert!(!old.applies(&["base"], true));
    }

    #[test]
    fn a_search_needs_every_word() {
        let door = card("steel-gate", Faction::Human, Kind::Assembly, State::Proposed, &["base"]);
        assert!(door.matches("human gate"));
        assert!(door.matches("proposed base"));
        assert!(!door.matches("human covenant"));
    }

    #[test]
    fn the_state_line_is_the_only_text_that_changes() {
        let text = "{\n  \"id\": \"a\",\n  \"state\": \"proposed\",\n  \"review\": {\"state\": \"x\"}\n}\n";
        let out = with_state(text, State::Approved).unwrap();
        assert_eq!(out, "{\n  \"id\": \"a\",\n  \"state\": \"approved\",\n  \"review\": {\"state\": \"x\"}\n}\n");
        assert!(with_state("{}", State::Approved).is_err());
        let compact = with_state("{\"id\":\"a\",\"state\":\"proposed\"}", State::Retired).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&compact).unwrap()["state"], "retired");
    }

    #[test]
    fn sources_md_gives_sources_and_retro_notes() {
        let text = "# Sources\n\n- An Affinity for Art - Chris Wood https://example.test/art\n- Plain note\n\n## Retro notes\n\n- Doors sit recessed\n";
        let notes = parse_notes(text);
        assert_eq!(notes.sources.len(), 2);
        assert_eq!(notes.sources[0].title, "An Affinity for Art");
        assert_eq!(notes.sources[0].url, "https://example.test/art");
        assert_eq!(notes.sources[1].title, "Plain note");
        assert_eq!(notes.retro, ["Doors sit recessed"]);
    }
}
