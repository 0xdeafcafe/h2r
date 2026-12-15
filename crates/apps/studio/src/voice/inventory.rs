//! What the sources hold for voice datasets, read only: every dialogue
//! sound of every map, by game, map and character, run through the
//! dataset builder's own cleaning ([`dataset::clean`]) and pairing with
//! the map's subtitles, with the transcripts the datasets' manifests
//! already have. `voice.inventory` and the voice document's Inventory
//! show it. docs/apps/studio/voice-cloning.md, "Inventory".
//!
//! Pure over a [`LineSource`], as the builder is. Nothing here writes a
//! file, starts the sidecar or changes a manifest; the subtitle and
//! transcript texts are kept only for [`Inventory::detail`] and never
//! reach the aggregate ([`Inventory::json`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::VoiceError;
use super::dataset::{self, CHARACTERS, DROPS, Filter, LineSource, Rules, TextFrom};

/// The least score a near name is a fuzzy candidate at.
pub const FUZZY: f64 = 0.8;
/// Fuzzy candidates this close to the best are all kept, so a tag between
/// two near names is ambiguous.
const NEAR: f64 = 0.05;
/// Most candidates kept for one tag.
const MOST_CANDIDATES: usize = 5;
/// The rows a page has unless asked, and at most.
pub const PAGE: usize = 50;
pub const MOST_PAGE: usize = 500;

/// A game the inventory splits by: its registry key and name, and the
/// prefix of its stored tags' paths (empty for the host's own maps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameOf {
    pub key: String,
    pub name: String,
    pub prefix: String,
}

/// How a subtitle's string id name matches a sound's tag name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    /// The tag's last path part, as spelled.
    Exact,
    /// The same lowercased: what the builder pairs by.
    Normalised,
    /// Near: letters and digits only, an edit-distance score of at least
    /// [`FUZZY`]. Reported only; the builder never pairs by it.
    Fuzzy,
}

impl MatchKind {
    pub fn id(self) -> &'static str {
        match self {
            MatchKind::Exact => "exact",
            MatchKind::Normalised => "normalised",
            MatchKind::Fuzzy => "fuzzy",
        }
    }
}

/// A subtitle a sound could be paired with.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// Its index in [`Inventory::subtitles`].
    pub sub: usize,
    pub kind: MatchKind,
    pub score: f64,
}

/// A dialogue sound (a `snd!` tag) of a map.
#[derive(Clone, Debug)]
pub struct Sound {
    /// Its index in [`Inventory::games`].
    pub game: usize,
    pub map: String,
    /// The tag path as the map or the store names it.
    pub tag: String,
    /// A [`CHARACTERS`] id, else `code:<speaker code>` or
    /// `folder:<first two folders>`, else `other`.
    pub character: String,
    pub permutations: usize,
    /// The subtitles it could be paired with, the best first: the exact
    /// and normalised ones, or (with none of those) the fuzzy ones.
    pub candidates: Vec<Candidate>,
    /// The subtitle the builder pairs it with: a normalised name with
    /// text, for a sound of one permutation.
    pub paired: Option<usize>,
}

impl Sound {
    /// Several candidates: which subtitle is its text is not certain.
    pub fn ambiguous(&self) -> bool {
        self.candidates.len() > 1
    }
}

/// One permutation of a sound: a clip a dataset would hold.
#[derive(Clone, Debug)]
pub struct Clip {
    /// Its index in [`Inventory::sounds`].
    pub sound: usize,
    pub perm: usize,
    /// The builder's clip id ([`dataset::clip_id`]).
    pub id: String,
    /// Kept: its trimmed length; left out: its decoded length (0 when it
    /// did not decode).
    pub ms: u64,
    /// Kept, with where its text comes from; or why the cleaning left it
    /// out (one of [`DROPS`]).
    pub kept: Result<TextFrom, &'static str>,
}

/// A subtitle of a map: a string list entry's string id name.
#[derive(Clone, Debug)]
pub struct Subtitle {
    pub game: usize,
    pub map: String,
    pub name: String,
    /// Its cleaned text, for [`Inventory::detail`] only.
    text: Option<String>,
    /// The sounds whose best candidate it is.
    pub claimed: Vec<usize>,
    /// Some sound has it as a candidate.
    pub matched: bool,
}

/// What a dataset's manifest says of a clip: its text's source and the
/// transcript, by clip id.
pub type Known = HashMap<String, (TextFrom, Option<String>)>;

/// The inventory of every map read.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub games: Vec<GameOf>,
    pub sounds: Vec<Sound>,
    pub clips: Vec<Clip>,
    pub subtitles: Vec<Subtitle>,
    /// The maps read, with their game.
    pub maps: Vec<(usize, String)>,
    pub failed: Vec<(String, String)>,
    pub filter: Filter,
    /// The transcripts of the kept ASR clips, for [`Inventory::detail`].
    transcripts: HashMap<String, String>,
}

/// A path's part under a game's store prefix.
fn relative<'a>(tag: &'a str, prefix: &str) -> &'a str {
    if prefix.is_empty() {
        return tag;
    }
    match tag.get(..prefix.len()) {
        Some(head) if head.eq_ignore_ascii_case(prefix) => &tag[prefix.len()..],
        _ => tag,
    }
}

/// Whose a dialogue tag (its path under the store prefix) seems to be.
pub fn character_of(rel: &str) -> String {
    if let Some(c) = CHARACTERS.iter().find(|c| Rules::of(c).matches(rel)) {
        return c.id.to_owned();
    }
    match dataset::speaker_of(rel) {
        Some((kind, name)) => format!("{kind}:{name}"),
        None => "other".to_owned(),
    }
}

/// Letters and digits, lowercased.
fn squash(s: &str) -> Vec<u8> {
    s.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| b.to_ascii_lowercase())
        .collect()
}

/// 1 less the edit distance over the longer length.
fn similarity(a: &[u8], b: &[u8]) -> f64 {
    let long = a.len().max(b.len());
    if long == 0 {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (diag + usize::from(ca != cb)).min(up + 1).min(row[j] + 1);
            diag = up;
        }
    }
    1.0 - row[b.len()] as f64 / long as f64
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn seconds(ms: u64) -> f64 {
    (ms as f64 / 100.0).round() / 10.0
}

/// Reads every map of `src`: each dialogue sound (under its game's prefix,
/// once per game), its permutations decoded and cleaned by `filter`, its
/// candidates among the map's subtitles. `game_of` gives a map's game (an
/// index of `games`); `known` holds the manifests' marking. `on` hears the
/// maps read of all and the next. A cancel stops it before its next map.
pub fn survey(
    src: &mut dyn LineSource,
    games: &[GameOf],
    game_of: &dyn Fn(&str) -> usize,
    known: &Known,
    filter: &Filter,
    on: &mut dyn FnMut(usize, usize, &str),
) -> Result<Inventory, VoiceError> {
    let mut inv = Inventory {
        games: games.to_vec(),
        filter: *filter,
        ..Inventory::default()
    };
    let maps = src.maps();
    let total = maps.len();
    let mut seen: HashSet<(usize, String)> = HashSet::new();
    for (done, map) in maps.iter().enumerate() {
        if src.cancelled() {
            return Err(VoiceError::Model("cancelled".into()));
        }
        on(done, total, map);
        let g = game_of(map).min(games.len().saturating_sub(1));
        let sounds = match src.dialogue(map) {
            Ok(s) => s,
            Err(e) => {
                inv.failed.push((map.clone(), e));
                continue;
            }
        };
        inv.maps.push((g, map.clone()));
        let prefix = games.get(g).map_or("", |x| x.prefix.as_str()).to_owned();
        let mine: Vec<_> = sounds
            .into_iter()
            .filter(|s| dataset::is_dialogue(relative(&s.name, &prefix)))
            .filter(|s| seen.insert((g, dataset::norm(&s.name))))
            .collect();
        let first = inv.subtitles.len();
        match src.subtitles(map) {
            Ok(subs) => inv.subtitles.extend(subs.into_iter().map(|(name, text)| Subtitle {
                game: g,
                map: map.clone(),
                text: dataset::clean_text(&text),
                name,
                claimed: Vec::new(),
                matched: false,
            })),
            Err(e) => inv.failed.push((map.clone(), format!("subtitles: {e}"))),
        }
        let subs: Vec<usize> = (first..inv.subtitles.len()).collect();
        let lower: HashMap<usize, String> = subs
            .iter()
            .map(|&i| (i, inv.subtitles[i].name.to_ascii_lowercase()))
            .collect();
        let squashed: Vec<(usize, Vec<u8>)> = subs
            .iter()
            .map(|&i| (i, squash(&inv.subtitles[i].name)))
            .collect();
        // The exact and normalised candidates first; then, for a tag with
        // none, the near names among the subtitles no tag matched so.
        let mut found: Vec<Vec<Candidate>> = mine
            .iter()
            .map(|s| {
                let spelled = s.name.trim().replace('/', "\\");
                let spelled = dataset::leaf(&spelled);
                let n = dataset::norm(&s.name);
                let low = dataset::leaf(&n);
                let mut c: Vec<Candidate> = subs
                    .iter()
                    .filter_map(|&i| {
                        let kind = if inv.subtitles[i].name == spelled {
                            MatchKind::Exact
                        } else if lower[&i] == low {
                            MatchKind::Normalised
                        } else {
                            return None;
                        };
                        Some(Candidate { sub: i, kind, score: 1.0 })
                    })
                    .collect();
                c.sort_by_key(|c| c.kind);
                c
            })
            .collect();
        let taken: HashSet<usize> = found.iter().flatten().map(|c| c.sub).collect();
        for (s, c) in mine.iter().zip(found.iter_mut()) {
            if !c.is_empty() {
                continue;
            }
            let n = dataset::norm(&s.name);
            let me = squash(dataset::leaf(&n));
            let mut near: Vec<Candidate> = squashed
                .iter()
                .filter(|(i, b)| {
                    let long = me.len().max(b.len()).max(1);
                    !taken.contains(i) && (me.len().abs_diff(b.len()) as f64 / long as f64) <= 1.0 - FUZZY
                })
                .map(|(i, b)| (*i, similarity(&me, b)))
                .filter(|(_, score)| *score >= FUZZY)
                .map(|(sub, score)| Candidate { sub, kind: MatchKind::Fuzzy, score: round3(score) })
                .collect();
            near.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.sub.cmp(&b.sub)));
            if let Some(best) = near.first().map(|c| c.score) {
                near.retain(|c| c.score >= best - NEAR);
            }
            near.truncate(MOST_CANDIDATES);
            *c = near;
        }
        for (s, candidates) in mine.into_iter().zip(found) {
            let n = dataset::norm(&s.name);
            let low = dataset::leaf(&n).to_owned();
            let rel = relative(&s.name, &prefix).to_owned();
            let perms = src.permutations(map, &s);
            let count = perms.as_ref().copied().unwrap_or(0);
            // The builder's text: the last subtitle of the lowercased name
            // that has text, for a sound of one permutation.
            let paired = (count == 1)
                .then(|| {
                    subs.iter()
                        .rev()
                        .copied()
                        .find(|i| lower[i] == low && inv.subtitles[*i].text.is_some())
                })
                .flatten();
            let index = inv.sounds.len();
            if let Some(best) = candidates.first() {
                inv.subtitles[best.sub].claimed.push(index);
            }
            for c in &candidates {
                inv.subtitles[c.sub].matched = true;
            }
            inv.sounds.push(Sound {
                game: g,
                map: map.clone(),
                tag: s.name.clone(),
                character: character_of(&rel),
                permutations: count,
                candidates,
                paired,
            });
            if perms.is_err() {
                inv.clips.push(Clip {
                    sound: index,
                    perm: 0,
                    id: dataset::clip_id(&s.name, 0),
                    ms: 0,
                    kept: Err("decode"),
                });
                continue;
            }
            for p in 0..count {
                let id = dataset::clip_id(&s.name, p);
                let (ms, kept) = match src.decode(map, &s, p) {
                    Err(_) => (0, Err("decode")),
                    Ok(d) => {
                        let frames = d.pcm.len() as u64 / u64::from(d.channels.max(1));
                        let raw = frames * 1000 / u64::from(d.rate.max(1));
                        match dataset::clean(&d, &n, filter) {
                            Err((why, _)) => (raw, Err(why)),
                            Ok(c) => {
                                let from = if paired.is_some() {
                                    TextFrom::Subtitle
                                } else {
                                    match known.get(&id) {
                                        Some((TextFrom::Asr, Some(t))) => {
                                            inv.transcripts.insert(id.clone(), t.clone());
                                            TextFrom::Asr
                                        }
                                        Some((TextFrom::None, _)) => TextFrom::None,
                                        _ => TextFrom::Pending,
                                    }
                                };
                                (c.ms, Ok(from))
                            }
                        }
                    }
                };
                inv.clips.push(Clip { sound: index, perm: p, id, ms, kept });
            }
        }
    }
    on(total, total, "");
    Ok(inv)
}

/// Which rows a page lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum List {
    /// Every clip.
    #[default]
    Clips,
    /// Tags with several candidates and subtitles several tags claim.
    Ambiguous,
    UnmatchedSubtitles,
    /// Kept clips with no candidate.
    UnmatchedClips,
}

impl List {
    pub const ALL: [List; 4] = [List::Clips, List::Ambiguous, List::UnmatchedSubtitles, List::UnmatchedClips];

    pub fn id(self) -> &'static str {
        match self {
            List::Clips => "clips",
            List::Ambiguous => "ambiguous",
            List::UnmatchedSubtitles => "unmatched_subtitles",
            List::UnmatchedClips => "unmatched_clips",
        }
    }

    pub fn parse(s: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.id() == s)
    }
}

/// What a report covers: filters (any case), and the page of rows.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// A game key or name.
    pub game: Option<String>,
    pub map: Option<String>,
    pub character: Option<String>,
    /// Kept clips with this text source only.
    pub text: Option<TextFrom>,
    /// Only ambiguous tags and the subtitles several claim; the rows list
    /// them.
    pub ambiguous_only: bool,
    pub list: List,
    pub offset: usize,
    pub limit: usize,
}

/// The numbers of a group of clips.
#[derive(Default)]
struct Tally {
    clips: usize,
    ms: u64,
    kept: usize,
    kept_ms: u64,
    /// Subtitle, ASR, pending, none: clips and ms.
    text: [(usize, u64); 4],
    kinds: [usize; 3],
    unmatched: usize,
    dropped: BTreeMap<&'static str, usize>,
    tags: HashSet<usize>,
    ambiguous_tags: HashSet<usize>,
}

fn slot(t: TextFrom) -> usize {
    match t {
        TextFrom::Subtitle => 0,
        TextFrom::Asr => 1,
        TextFrom::Pending => 2,
        TextFrom::None => 3,
    }
}

impl Tally {
    fn add(&mut self, inv: &Inventory, c: &Clip) {
        let s = &inv.sounds[c.sound];
        self.clips += 1;
        self.ms += c.ms;
        self.tags.insert(c.sound);
        if s.ambiguous() {
            self.ambiguous_tags.insert(c.sound);
        }
        match c.kept {
            Err(why) => *self.dropped.entry(why).or_default() += 1,
            Ok(from) => {
                self.kept += 1;
                self.kept_ms += c.ms;
                let t = &mut self.text[slot(from)];
                t.0 += 1;
                t.1 += c.ms;
                match s.candidates.first() {
                    Some(best) => self.kinds[best.kind as usize] += 1,
                    None => self.unmatched += 1,
                }
            }
        }
    }

    fn text_json(&self) -> Value {
        let one = |(n, ms): (usize, u64)| json!({"clips": n, "seconds": seconds(ms)});
        json!({
            "subtitle": one(self.text[0]),
            "asr": one(self.text[1]),
            "pending": one(self.text[2]),
            "none": one(self.text[3]),
        })
    }

    fn coverage(&self) -> Value {
        let (paired, paired_ms) = self.text[0];
        let share = |a: f64, b: f64| if b > 0.0 { round3(a / b) } else { 0.0 };
        json!({
            "paired_seconds": seconds(paired_ms),
            "usable_seconds": seconds(self.kept_ms),
            "by_seconds": share(paired_ms as f64, self.kept_ms as f64),
            "paired": paired,
            "usable": self.kept,
            "by_count": share(paired as f64, self.kept as f64),
        })
    }

    /// A row of a map or a character: the counts, no alignment.
    fn short(&self) -> Value {
        json!({
            "clips": self.clips,
            "kept": self.kept,
            "kept_seconds": seconds(self.kept_ms),
            "subtitle": self.text[0].0,
            "asr": self.text[1].0,
            "pending": self.text[2].0,
            "none": self.text[3].0,
            "coverage": self.coverage()["by_seconds"],
        })
    }

    /// A game's or the whole report's numbers, with the subtitles'.
    fn full(&self, subs: &SubTally) -> Value {
        let mut dropped = serde_json::Map::new();
        for why in DROPS {
            dropped.insert(why.into(), json!(self.dropped.get(why).copied().unwrap_or(0)));
        }
        json!({
            "tags": self.tags.len(),
            "clips": self.clips,
            "seconds": seconds(self.ms),
            "kept": {"clips": self.kept, "seconds": seconds(self.kept_ms)},
            "text": self.text_json(),
            "alignment": {
                "exact": self.kinds[0],
                "normalised": self.kinds[1],
                "fuzzy": self.kinds[2],
                "unmatched_clips": self.unmatched,
                "ambiguous_tags": self.ambiguous_tags.len(),
                "subtitles": subs.total,
                "unmatched_subtitles": subs.unmatched,
                "contested_subtitles": subs.contested,
            },
            "coverage": self.coverage(),
            "dropped": dropped,
        })
    }
}

#[derive(Default)]
struct SubTally {
    total: usize,
    unmatched: usize,
    /// Claimed by several tags.
    contested: usize,
}

impl SubTally {
    fn add(&mut self, s: &Subtitle) {
        self.total += 1;
        self.unmatched += usize::from(!s.matched);
        self.contested += usize::from(s.claimed.len() > 1);
    }
}

impl Inventory {
    fn game_matches(&self, g: usize, want: &str) -> bool {
        self.games
            .get(g)
            .is_some_and(|x| x.key.eq_ignore_ascii_case(want) || x.name.eq_ignore_ascii_case(want))
    }

    fn place_ok(&self, q: &Query, game: usize, map: &str) -> bool {
        q.game.as_deref().is_none_or(|w| self.game_matches(game, w))
            && q.map.as_deref().is_none_or(|w| map.eq_ignore_ascii_case(w))
    }

    fn clip_ok(&self, q: &Query, c: &Clip) -> bool {
        let s = &self.sounds[c.sound];
        self.place_ok(q, s.game, &s.map)
            && q.character.as_deref().is_none_or(|w| s.character.eq_ignore_ascii_case(w))
            && q.text.is_none_or(|t| c.kept == Ok(t))
            && (!q.ambiguous_only || s.ambiguous())
    }

    /// A subtitle passes the game and map filters (a subtitle has no
    /// character or text source); with `ambiguous_only`, only one several
    /// tags claim.
    fn sub_ok(&self, q: &Query, s: &Subtitle) -> bool {
        self.place_ok(q, s.game, &s.map) && (!q.ambiguous_only || s.claimed.len() > 1)
    }

    fn candidate_json(&self, c: &Candidate) -> Value {
        json!({
            "string_id": self.subtitles[c.sub].name,
            "kind": c.kind.id(),
            "score": c.score,
        })
    }

    fn game_key(&self, g: usize) -> &str {
        self.games.get(g).map_or("", |x| x.key.as_str())
    }

    fn clip_row(&self, c: &Clip) -> Value {
        let s = &self.sounds[c.sound];
        json!({
            "game": self.game_key(s.game),
            "map": s.map,
            "tag": s.tag,
            "perm": c.perm,
            "id": c.id,
            "character": s.character,
            "duration_ms": c.ms,
            "state": if c.kept.is_ok() { "kept" } else { "dropped" },
            "dropped": c.kept.err(),
            "text_from": c.kept.ok().map(TextFrom::id),
            "match": s.candidates.first().map(|b| self.candidate_json(b)),
            "candidates": s.candidates.len(),
            "ambiguous": s.ambiguous(),
        })
    }

    /// The rows of `q`'s list (its filters applied), and how many there are.
    fn rows(&self, q: &Query) -> (usize, Vec<Value>) {
        let list = if q.ambiguous_only { List::Ambiguous } else { q.list };
        let limit = if q.limit == 0 { PAGE } else { q.limit.min(MOST_PAGE) };
        let page = |all: Vec<Value>| {
            let n = all.len();
            (n, all.into_iter().skip(q.offset).take(limit).collect())
        };
        match list {
            List::Clips => page(
                self.clips
                    .iter()
                    .filter(|c| self.clip_ok(q, c))
                    .map(|c| self.clip_row(c))
                    .collect(),
            ),
            List::UnmatchedClips => page(
                self.clips
                    .iter()
                    .filter(|c| self.clip_ok(q, c) && c.kept.is_ok())
                    .filter(|c| self.sounds[c.sound].candidates.is_empty())
                    .map(|c| self.clip_row(c))
                    .collect(),
            ),
            List::UnmatchedSubtitles => page(
                self.subtitles
                    .iter()
                    .filter(|s| self.sub_ok(q, s) && !s.matched)
                    .map(|s| json!({"game": self.game_key(s.game), "map": s.map, "string_id": s.name}))
                    .collect(),
            ),
            List::Ambiguous => {
                let mut rows: Vec<Value> = Vec::new();
                let shown: HashSet<usize> = self
                    .clips
                    .iter()
                    .filter(|c| self.clip_ok(q, c))
                    .map(|c| c.sound)
                    .collect();
                for (i, s) in self.sounds.iter().enumerate() {
                    if s.ambiguous() && shown.contains(&i) {
                        rows.push(json!({
                            "kind": "tag",
                            "game": self.game_key(s.game),
                            "map": s.map,
                            "tag": s.tag,
                            "permutations": s.permutations,
                            "character": s.character,
                            "candidates": s.candidates.iter().map(|c| self.candidate_json(c)).collect::<Vec<_>>(),
                        }));
                    }
                }
                for (i, sub) in self.subtitles.iter().enumerate() {
                    if sub.claimed.len() > 1 && self.place_ok(q, sub.game, &sub.map) {
                        let by: Vec<Value> = sub
                            .claimed
                            .iter()
                            .map(|&t| {
                                let s = &self.sounds[t];
                                let c = s.candidates.iter().find(|c| c.sub == i);
                                json!({
                                    "tag": s.tag,
                                    "kind": c.map(|c| c.kind.id()),
                                    "score": c.map(|c| c.score),
                                })
                            })
                            .collect();
                        rows.push(json!({
                            "kind": "subtitle",
                            "game": self.game_key(sub.game),
                            "map": sub.map,
                            "string_id": sub.name,
                            "claimed_by": by,
                        }));
                    }
                }
                page(rows)
            }
        }
    }

    /// The report `q` asks for: by game (with alignment, coverage and the
    /// cleaning's drops), by map and by character, the whole, and a page
    /// of rows. Counts, durations, tag paths, string id names and scores;
    /// never a subtitle's or a transcript's text.
    pub fn json(&self, q: &Query) -> Value {
        let mut all = Tally::default();
        let mut by_game: Vec<Tally> = self.games.iter().map(|_| Tally::default()).collect();
        let mut by_map: BTreeMap<(usize, String), Tally> = BTreeMap::new();
        let mut by_char: BTreeMap<(usize, String), Tally> = BTreeMap::new();
        for (g, m) in &self.maps {
            if self.place_ok(q, *g, m) {
                by_map.entry((*g, m.clone())).or_default();
            }
        }
        for c in self.clips.iter().filter(|c| self.clip_ok(q, c)) {
            let s = &self.sounds[c.sound];
            all.add(self, c);
            by_game[s.game].add(self, c);
            by_map.entry((s.game, s.map.clone())).or_default().add(self, c);
            by_char.entry((s.game, s.character.clone())).or_default().add(self, c);
        }
        let mut subs_all = SubTally::default();
        let mut subs_game: Vec<SubTally> = self.games.iter().map(|_| SubTally::default()).collect();
        for s in self.subtitles.iter().filter(|s| self.sub_ok(q, s)) {
            subs_all.add(s);
            subs_game[s.game].add(s);
        }
        let maps_of = |g: usize| self.maps.iter().filter(|(x, m)| *x == g && self.place_ok(q, g, m)).count();
        let games: Vec<Value> = self
            .games
            .iter()
            .enumerate()
            .filter(|(g, _)| q.game.as_deref().is_none_or(|w| self.game_matches(*g, w)))
            .map(|(g, x)| {
                let mut v = by_game[g].full(&subs_game[g]);
                v["game"] = json!(x.key);
                v["name"] = json!(x.name);
                v["maps"] = json!(maps_of(g));
                v
            })
            .collect();
        let maps: Vec<Value> = by_map
            .iter()
            .map(|((g, m), t)| {
                let mut v = t.short();
                v["game"] = json!(self.game_key(*g));
                v["map"] = json!(m);
                v
            })
            .collect();
        let mut chars: Vec<(&(usize, String), &Tally)> = by_char.iter().collect();
        chars.sort_by(|a, b| b.1.kept_ms.cmp(&a.1.kept_ms).then(a.0.cmp(b.0)));
        let characters: Vec<Value> = chars
            .into_iter()
            .map(|((g, c), t)| {
                let mut v = t.short();
                v["game"] = json!(self.game_key(*g));
                v["character"] = json!(c);
                v
            })
            .collect();
        let (total, items) = self.rows(q);
        let list = if q.ambiguous_only { List::Ambiguous } else { q.list };
        let mut whole = all.full(&subs_all);
        whole["maps"] = json!(by_map.len());
        json!({
            "total": whole,
            "games": games,
            "maps": maps,
            "characters": characters,
            "rows": {
                "list": list.id(),
                "total": total,
                "offset": q.offset,
                "limit": if q.limit == 0 { PAGE } else { q.limit.min(MOST_PAGE) },
                "items": items,
            },
            "maps_failed": self.failed.iter().map(|(m, w)| json!({"map": m, "why": w})).collect::<Vec<_>>(),
            "filter": self.filter.json(),
        })
    }

    /// One clip, with its own text: the subtitle the builder pairs it
    /// with, or the transcript its dataset holds. `perm` defaults to 0.
    /// `None` when no map read had the tag.
    pub fn detail(&self, tag: &str, perm: usize) -> Option<Value> {
        let want = dataset::norm(tag);
        let c = self.clips.iter().find(|c| {
            c.perm == perm && dataset::norm(&self.sounds[c.sound].tag) == want
        })?;
        let s = &self.sounds[c.sound];
        let text = match c.kept {
            Ok(TextFrom::Subtitle) => s.paired.and_then(|i| self.subtitles[i].text.clone()),
            Ok(TextFrom::Asr) => self.transcripts.get(&c.id).cloned(),
            _ => None,
        };
        let mut v = self.clip_row(c);
        v["permutations"] = json!(s.permutations);
        v["text"] = json!(text);
        v["candidates"] = json!(s.candidates.iter().map(|c| self.candidate_json(c)).collect::<Vec<_>>());
        v["paired"] = json!(s.paired.map(|i| &self.subtitles[i].name));
        Some(v)
    }
}

#[cfg(test)]
pub(crate) mod tests;
