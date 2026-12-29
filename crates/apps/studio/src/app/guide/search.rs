//! Finds what the guide says by plain words, with no AI: any order, other
//! forms of a word, and a letter or two wrong
//! (docs/apps/studio/design/guide.md, "The list of pages"). It is asked in two
//! ways: [`Index::answers`] ranks what answers a question, and
//! [`Index::saying`] names the pages that have every word typed so far.
//! What there is to find is [`super::index`]'s.

use std::collections::{HashMap, HashSet};

/// Words of a question that say nothing of what is asked.
const SMALL: &str = " a about all also an and any are as at be but by can cant change could do does doesnt done dont for from get give go had \
has have he help her him his how i if im in into is isnt it its ive just know let like look looks make makes many may maybe me might more much \
my need needs no not of off on one or our out over please put see set she should show so some something tell than thanks that the their them \
then there these they thing things this those to too try up us use using want was way we were what whats when where which who why will with wont \
would you your ";

/// Names of things that only look like something being done.
const WHOLE: [&str; 2] = ["setting", "building"];

/// What an [`Entry`] is of, which says how much a word counts in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Something Guilty Spark can lead somebody through.
    Walk,
    Feature,
    Page,
}

impl Kind {
    /// For a word of the title, of what goes with it, and of the line.
    fn counts(self) -> [f32; 3] {
        match self {
            Kind::Walk => [1.5, 1.3, 1.3],
            Kind::Feature => [1.5, 0.7, 1.0],
            Kind::Page => [1.2, 1.0, 1.0],
        }
    }
}

/// What can be done with one that was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// The walk of this id.
    Walk(&'static str),
    /// This page of the guide, at this one of its sections.
    Page { page: &'static str, section: Option<usize> },
}

/// One sentence there is to find.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub title: String,
    pub line: String,
    /// Words it is asked by and does not show.
    pub also: String,
    /// It goes on from the sentence before it.
    pub later: bool,
    pub does: Does,
}

/// An entry's words, by their number.
struct Row {
    title: HashSet<usize>,
    also: HashSet<usize>,
    line: HashSet<usize>,
    /// Those of the title that say something.
    named: Vec<usize>,
}

/// A word that was asked.
struct Term {
    /// The words there are that it may be, and how surely each.
    means: Vec<(usize, f32)>,
    /// How much it says: more, the fewer entries have it.
    says: f32,
}

pub struct Index {
    entries: Vec<Entry>,
    rows: Vec<Row>,
    /// Every word as it is written, and the number of its stem.
    written: Vec<(String, usize)>,
    stems: HashMap<String, usize>,
    /// How many entries have each stem.
    had: Vec<usize>,
}

fn small(word: &str) -> bool {
    SMALL.contains(&format!(" {word} "))
}

fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.strip_suffix("'s").unwrap_or(w).replace('\'', ""))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Takes `end` off `word` where `leaves` letters stay, a vowel among them.
fn cut(word: &mut String, end: &str, leaves: usize) -> bool {
    let rest = word.strip_suffix(end).filter(|rest| rest.chars().count() >= leaves && rest.contains(['a', 'e', 'i', 'o', 'u', 'y'])).map(str::len);
    if let Some(rest) = rest {
        word.truncate(rest);
    }
    rest.is_some()
}

/// `rockets` is a `rocket`, `firing` is `fire` and `rainy` is `rain`: what
/// their forms have in common, which need not be a word.
fn stem(word: &str) -> String {
    let mut word = word.to_owned();
    if word.chars().count() > 4 && word.ends_with("ies") {
        word.truncate(word.len() - "ies".len());
        word.push('y');
    } else if !word.ends_with("ss") && !word.ends_with("us") && !cut(&mut word, "es", 3) {
        cut(&mut word, "s", 3);
    }
    if !word.ends_with("eed") && !WHOLE.contains(&word.as_str()) && !cut(&mut word, "ing", 3) {
        cut(&mut word, "ed", 3);
    }
    cut(&mut word, "y", 4);
    cut(&mut word, "e", 3);
    let last: Vec<char> = word.chars().rev().take(2).collect();
    if word.chars().count() > 3 && last[0] == last[1] {
        word.pop();
    }
    word
}

/// The letters to add, drop, change or swap with their neighbour to get from
/// `a` to `b`, counted up to `most` and one more.
fn apart(a: &[char], b: &[char], most: usize) -> usize {
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let swap = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = swap.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(before[j - 2] + 1);
            }
            row.push(least);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// `line` as a row has room for it, cut between two words.
pub fn short(line: &str, most: usize) -> String {
    if line.chars().count() <= most {
        return line.to_owned();
    }
    let mut out = String::new();
    for word in line.split(' ') {
        if out.chars().count() + word.chars().count() + 1 > most {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    // A mark whose other end is gone would show as it is.
    for mark in ['*', '`'] {
        if out.matches(mark).count() % 2 == 1
            && let Some(at) = out.rfind(mark)
        {
            out.remove(at);
        }
    }
    format!("{}\u{2026}", out.trim_end_matches([',', ':', ';', ' ']))
}

impl Index {
    pub fn new(entries: Vec<Entry>) -> Self {
        let mut all = Self { entries: Vec::new(), rows: Vec::new(), written: Vec::new(), stems: HashMap::new(), had: Vec::new() };
        let mut known = HashMap::<String, usize>::new();
        for entry in &entries {
            let mut ids = |text: &str| -> HashSet<usize> { words(text).into_iter().map(|word| all.number(word, &mut known)).collect() };
            let (title, also, line) = (ids(&entry.title), ids(&entry.also), ids(&entry.line));
            let named = words(&entry.title).into_iter().filter(|w| !small(w)).map(|w| known[&w]).collect::<HashSet<_>>();
            for id in title.iter().chain(&also).chain(&line).collect::<HashSet<_>>() {
                all.had[*id] += 1;
            }
            all.rows.push(Row { title, also, line, named: named.into_iter().collect() });
        }
        all.written = known.into_iter().collect();
        all.entries = entries;
        all
    }

    fn number(&mut self, word: String, known: &mut HashMap<String, usize>) -> usize {
        if let Some(id) = known.get(&word) {
            return *id;
        }
        let next = self.stems.len();
        let id = *self.stems.entry(stem(&word)).or_insert(next);
        if id == next {
            self.had.push(0);
        }
        known.insert(word, id);
        id
    }

    /// The words there are that `word` may be. While it is `typing` it may
    /// be the beginning of a longer one too. One that nothing has is taken
    /// for what it is nearest to.
    fn means(&self, word: &str, typing: bool) -> Vec<(usize, f32)> {
        let stem = stem(word);
        let mut out: Vec<(usize, f32)> = self.stems.get(&stem).map(|id| (*id, 1.0)).into_iter().collect();
        if !out.is_empty() && !typing {
            return out;
        }
        if typing || word.chars().count() >= 3 {
            for (_, id) in self.written.iter().filter(|(written, _)| written.starts_with(word)) {
                if !out.iter().any(|(had, _)| had == id) {
                    out.push((*id, 0.8));
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
        let asked: Vec<char> = stem.chars().collect();
        let most = match asked.len() {
            0..4 => return out,
            4..8 => 1,
            _ => 2,
        };
        let mut best = most;
        for (there, id) in &self.stems {
            let there: Vec<char> = there.chars().collect();
            // The first letter is the one people get right.
            let begins = asked[0] == there[0] || there.len() > 1 && asked[0] == there[1] && asked[1] == there[0];
            if !begins {
                continue;
            }
            let far = apart(&asked, &there, best);
            if far < best {
                best = far;
                out.clear();
            }
            if far == best {
                out.push((*id, if far == 1 { 0.85 } else { 0.7 }));
            }
        }
        out
    }

    fn rare(&self, id: usize) -> f32 {
        (1.0 + self.entries.len() as f32 / self.had[id].max(1) as f32).ln()
    }

    fn terms(&self, question: &str) -> Vec<Term> {
        let mut asked = words(question);
        asked.retain(|w| !small(w) && w.chars().count() > 1);
        let mut seen = HashSet::new();
        asked.retain(|w| seen.insert(w.clone()));
        let mut terms: Vec<Term> = asked
            .into_iter()
            .map(|word| (word.chars().count(), self.means(&word, false)))
            // A short word nothing has is a slip of the hand.
            .filter(|(long, means)| *long > 3 || !means.is_empty())
            .map(|(_, means)| Term { says: means.iter().map(|(id, _)| self.rare(*id)).fold(0.0, f32::max), means })
            .collect();
        // One nothing has says as much as the others do: a question that is
        // half of such words is about something else.
        let known: Vec<f32> = terms.iter().filter(|t| !t.means.is_empty()).map(|t| t.says).collect();
        let middle = known.iter().sum::<f32>() / known.len().max(1) as f32;
        for term in terms.iter_mut().filter(|t| t.means.is_empty()) {
            term.says = middle;
        }
        if known.is_empty() { Vec::new() } else { terms }
    }

    /// At most `most` that answer `question`, the best first: none when
    /// nothing is about most of it.
    pub fn answers(&self, question: &str, most: usize) -> Vec<&Entry> {
        let terms = self.terms(question);
        let whole: f32 = terms.iter().map(|t| t.says).sum();
        // The words some title is about, and the most of them one entry has.
        let mut titled = vec![false; terms.len()];
        let mut widest = 0.0f32;
        let mut found: Vec<(f32, f32, &Entry)> = Vec::new();
        for (entry, row) in self.entries.iter().zip(&self.rows) {
            let [title, also, line] = entry.kind.counts();
            let (mut score, mut has) = (0.0, 0.0);
            for (n, term) in terms.iter().enumerate() {
                let mut best = 0.0f32;
                for (id, sure) in &term.means {
                    let [in_title, in_also, in_line] = [&row.title, &row.also, &row.line].map(|part| part.contains(id));
                    titled[n] |= in_title || in_also && entry.kind == Kind::Walk;
                    let counts = if in_title { title } else if in_also { also } else if in_line { line } else { 0.0 };
                    best = best.max(sure * (counts + if in_line { 0.35 } else { 0.0 }));
                }
                if best > 0.0 {
                    score += term.says * best;
                    has += term.says;
                }
            }
            if has == 0.0 {
                continue;
            }
            let has = has / whole;
            widest = widest.max(has);
            // Of two that have the words, the one whose title is little else.
            let asked = row.named.iter().filter(|id| terms.iter().any(|t| t.means.iter().any(|(m, _)| m == *id))).count();
            let about = 1.0 + 0.25 * asked as f32 / row.named.len().max(1) as f32;
            let led = if entry.kind == Kind::Walk { 1.1 } else { 1.0 };
            let later = if entry.later { 0.93 } else { 1.0 };
            let long = 1.0 + 0.002 * entry.line.chars().count() as f32;
            found.push((score / whole * has * about * led * later / long, has, entry));
        }
        let all_titled = titled.iter().all(|t| *t);
        if found.is_empty() || widest < 0.6 && !all_titled {
            return Vec::new();
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (top, top_has) = (found[0].0, found[0].1);
        let mut out: Vec<&Entry> = Vec::new();
        for (score, has, entry) in found {
            if out.len() == most {
                break;
            }
            // The rest answer about as much of it, and no page is all there is.
            let near = has >= 0.65 * top_has && score >= 0.35 * top;
            let same = |other: &&&Entry| match (entry.does, other.does) {
                (Does::Page { page, .. }, Does::Page { page: had, .. }) => entry.kind == other.kind && page == had,
                _ => false,
            };
            if near && out.iter().all(|had| had.title != entry.title) && out.iter().filter(same).count() < 2 {
                out.push(entry);
            }
        }
        out
    }

    /// The pages of the guide that have every word of `typed`, which may
    /// still be half a word.
    pub fn saying(&self, typed: &str) -> Vec<&'static str> {
        let all = words(typed);
        let mut asked: Vec<&String> = all.iter().filter(|w| !small(w)).collect();
        if asked.is_empty() {
            asked = all.iter().collect();
        }
        let mut pages: Option<Vec<&'static str>> = None;
        for word in asked {
            let means: HashSet<usize> = self.means(word, true).into_iter().map(|(id, _)| id).collect();
            let mut has: Vec<&'static str> = Vec::new();
            for (entry, row) in self.entries.iter().zip(&self.rows) {
                if let (Kind::Page, Does::Page { page, .. }) = (entry.kind, entry.does)
                    && !has.contains(&page)
                    && [&row.title, &row.also, &row.line].into_iter().any(|part| !part.is_disjoint(&means))
                {
                    has.push(page);
                }
            }
            pages = Some(match pages {
                Some(before) => before.into_iter().filter(|page| has.contains(page)).collect(),
                None => has,
            });
        }
        pages.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forms_of_a_word_are_one_word() {
        for (a, b) in [
            ("rockets", "rocket"), ("fires", "fire"), ("firing", "fire"), ("fired", "fires"), ("rainy", "rain"), ("foggy", "fog"), ("skies", "sky"),
            ("boxes", "box"), ("vehicles", "vehicle"), ("hills", "hill"), ("placed", "placing"), ("sizes", "size"), ("damaged", "damage"),
            ("settings", "setting"), ("buildings", "building"), ("glasses", "glass"), ("uses", "use"),
        ] {
            assert_eq!(stem(a), stem(b), "{a} and {b}");
        }
        for (a, b) in [("setting", "set"), ("string", "strong"), ("speed", "speck"), ("sky", "skin"), ("ring", "ringer")] {
            assert_ne!(stem(a), stem(b), "{a} and {b}");
        }
        assert_eq!(words("A weapon\u{2019}s `Cmd+S`, can't"), ["a", "weapon", "cmd", "s", "cant"]);
    }

    #[test]
    fn letters_apart_are_counted_and_a_swap_is_one() {
        let far = |a: &str, b: &str| apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>(), 2);
        for (a, b, n) in [("snipr", "sniper", 1), ("roket", "rocket", 1), ("warthgo", "warthog", 1), ("hill", "hill", 0), ("cat", "sniper", 3), ("weapin", "weapon", 1)] {
            assert_eq!(far(a, b), n, "{a} and {b}");
        }
    }

    fn entry(kind: Kind, title: &str, line: &str, also: &str, page: &'static str) -> Entry {
        let does = if kind == Kind::Walk { Does::Walk(page) } else { Does::Page { page, section: None } };
        Entry { kind, title: title.into(), line: line.into(), also: also.into(), later: false, does }
    }

    fn index() -> Index {
        Index::new(vec![
            entry(Kind::Page, "Sound", "The waveform is in the middle", "", "sound"),
            entry(Kind::Page, "Sound", "Drag its ends to cut it", "", "sound"),
            entry(Kind::Page, "Sky", "Drag the sun", "", "sky"),
            entry(Kind::Feature, "Cut", "Takes the part that is picked out of a sound", "", "sound"),
            entry(Kind::Walk, "Record a sound", "With a microphone", "noise voice", "record"),
        ])
    }

    #[test]
    fn a_page_is_named_while_its_word_is_still_typed_and_every_word_counts() {
        let all = index();
        assert_eq!(all.saying("wavef"), ["sound"]);
        assert_eq!(all.saying("drag"), ["sound", "sky"]);
        assert_eq!(all.saying("drag the sun"), ["sky"]);
        assert!(all.saying("wavefzzz").is_empty() && all.saying("drag microphone").is_empty());
        assert_eq!(all.saying("the"), ["sound", "sky"], "a small word alone is what is asked");
    }

    #[test]
    fn the_order_of_the_words_and_a_slip_do_not_matter() {
        let all = index();
        for asked in ["record a sound", "sound record", "How do I recrod sounds?", "RECORDING sound"] {
            assert_eq!(all.answers(asked, 5)[0].does, Does::Walk("record"), "{asked}");
        }
        assert!(all.answers("record a sound", 5).len() <= 5 && all.answers("record a sound", 1).len() == 1);
        for asked in ["", "how do I", "flurble gazork", "pizza sound delivery"] {
            assert!(all.answers(asked, 5).is_empty(), "{asked}");
        }
    }

    #[test]
    fn a_long_line_is_cut_between_words_and_leaves_no_mark_open() {
        assert_eq!(short("Press *Bake*", 20), "Press *Bake*");
        assert_eq!(short("Press *Bake the whole level* now", 18), "Press Bake the\u{2026}");
        assert_eq!(short("One, two, three", 9), "One, two\u{2026}");
    }
}
