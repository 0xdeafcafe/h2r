//! What waits for a verdict: what the assistant or another agent made and
//! nobody has kept or dropped yet (`app::review`). A change set shows its
//! edits by the thing they are of, each beside what the level says now.

use std::collections::BTreeMap;

use super::act::Verdict;
use super::read::Source;
use super::{Choice, Clash, Detail, Entry, Kind, Sides, Stands, Thing, Value, Who, detail, says};
use crate::App;
use crate::app::change_sets::{Fit, Stands as Fits, in_words};
use crate::app::field_addr::FieldPath;
use crate::app::field_says::{Angles, Says};
use crate::app::frame::plural;
use crate::app::review::{Item, Kind as Made, ReviewAction, State, Target};

/// The sort of thing `item` is.
fn kind_of(item: &Item) -> Kind {
    match item.kind {
        Made::Image => Kind::Texture,
        Made::Screen => Kind::Menu,
        Made::ChangeSet | Made::PlanRead | Made::ConceptSet | Made::LookProposal => Kind::Level,
        Made::Reference | Made::DeviceKey => Kind::Package,
        Made::Tag => match &item.target {
            Some(Target::Tag(tag)) => says::kind_of_group(tag.split_once(':').map_or("", |(group, _)| group)),
            _ => Kind::Values,
        },
    }
}

/// Every review stays available, including ones whose work was kept.
pub(super) fn entry_of(item: &Item) -> Entry {
    let stands = match item.state {
        State::Pending | State::ChangesAsked => Stands::Waiting,
        State::Discarded => Stands::Undone,
        State::Accepted => Stands::Kept,
    };
    let about = match (&item.state, &item.comment) {
        (State::ChangesAsked, Some(words)) => format!("You asked to change it: {words}"),
        (State::Discarded, _) => "You discarded it".to_owned(),
        (State::Accepted, _) => "You kept it".to_owned(),
        _ => item.note.lines().next().unwrap_or_default().trim_end_matches('.').to_owned(),
    };
    Entry {
        key: format!("review:{}", item.id),
        words: item.title.clone(),
        who: if item.kind == Made::ChangeSet { Who::Assistant } else { Who::Agent },
        at: item.created * 1000,
        kind: kind_of(item),
        stands,
        about,
        review: Some((item.kind, item.state)),
        ..Entry::default()
    }
}

/// The edits of a set by the thing each is of, with the rows of the set.
fn by_thing(fits: &[Fit]) -> Vec<(says::Of, Vec<usize>)> {
    let mut out: Vec<(says::Of, Vec<usize>)> = Vec::new();
    for (n, fit) in fits.iter().enumerate() {
        let of = of(fit);
        match out.iter_mut().find(|(had, _)| had.id == of.id) {
            Some((_, rows)) => rows.push(n),
            None => out.push((of, vec![n])),
        }
    }
    out
}

/// What an edit of a set is of: a tag, or a placement of the level.
fn of(fit: &Fit) -> says::Of {
    if fit.id.contains(':') {
        return says::of_tag(&fit.id, &fit.path);
    }
    let level = says::of_tag("scnr:", &fit.id);
    // A list with no element is the level itself.
    says::Of { id: fit.id.clone(), name: if level.name.is_empty() { FieldPath::new(fit.id.as_str()).words() } else { level.name }, kind: level.kind }
}

/// What `fit` sets, as its form names it.
fn field_name(fit: &Fit) -> String {
    if fit.id.contains(':') { detail::field_words(&fit.id, &fit.path) } else { FieldPath::new(fit.path.as_str()).words() }
}

/// `v`, which is what `fit` sets or was, as its form writes it. A set has
/// angles in degrees already, as `tag.set` takes them.
fn said(fit: &Fit, v: &serde_json::Value) -> String {
    let says = if fit.id.contains(':') { Says::of(&fit.id, &fit.path) } else { Says::of("scnr:", &format!("{}.{}", fit.id, fit.path)) };
    says.map_or_else(|| in_words(v), |says| says.value(v, Angles::Shown))
}

fn value(n: usize, fit: &Fit) -> Value {
    let words = |v: &serde_json::Value| if v.is_null() { String::new() } else { said(fit, v) };
    let name = match &fit.verb {
        Some(verb) => {
            let mut letters = verb.replace('_', " ").chars().collect::<Vec<_>>();
            letters.first_mut().into_iter().for_each(|c| *c = c.to_ascii_uppercase());
            letters.into_iter().collect()
        }
        None => field_name(fit),
    };
    let off = match &fit.stands {
        Fits::Moved(why) | Fits::Refused(why) => Some(why.clone()),
        Fits::Same => Some("Yours says that already".to_owned()),
        // The set is kept or left out by its things.
        Fits::Fits | Fits::Clash | Fits::Out => Some("Leave the whole thing out, or put this back after it is kept".to_owned()),
    };
    Value { id: format!("set/{n}"), name, was: words(fit.yours.as_ref().unwrap_or(&fit.was)), is: words(&fit.now), undone: fit.stands == Fits::Same, off, ..Value::default() }
}

fn detail_of(fits: &[Fit]) -> Detail {
    let things = by_thing(fits).into_iter().map(|(of, rows)| {
        let values: Vec<Value> = rows.iter().map(|n| value(*n, &fits[*n])).collect();
        Thing {
            note: plural(values.len(), "edit", "edits"),
            left_out: rows.iter().all(|n| fits[*n].stands == Fits::Out),
            id: of.id,
            name: of.name,
            kind: of.kind,
            values,
            ..Thing::default()
        }
    });
    let clash = |(n, fit): (usize, &Fit)| {
        let of = of(fit);
        let words = |v: &serde_json::Value, note: &str| Choice { words: said(fit, v), note: note.to_owned(), picture: None };
        Clash {
            id: n.to_string(),
            name: format!("{}, {}", of.name, field_name(fit)),
            kind: of.kind,
            now: words(fit.yours.as_ref().unwrap_or(&fit.was), "Yours, changed since it was made"),
            back: words(&fit.now, "The assistant's"),
            takes_back: fit.take.then_some(true),
        }
    };
    let clashes = fits.iter().enumerate().filter(|(_, fit)| fit.stands == Fits::Clash).map(clash).collect();
    Detail { things: things.collect(), clashes, ..Detail::default() }
}

impl App {
    /// Counts up as the list of what waits changes.
    pub(super) fn past_reviews_rev(&mut self, fresh: bool) -> (u64, usize, usize) {
        // The list is read from the package saves go to, so only as a
        // package changed.
        if fresh || self.reviews.file().is_none() {
            self.sync_reviews();
        } else {
            self.poll_reviews();
        }
        let items = self.reviews.items();
        let pictures = items.iter().filter(|i| i.image.as_ref().is_some_and(|c| c.picture.is_some())).count();
        (self.reviews.seq(), items.len(), pictures)
    }

    pub(super) fn past_reviews(&mut self) -> Vec<(Entry, Source)> {
        let items: Vec<Item> = self.reviews.items().to_vec();
        let entry = |item: &Item| {
            let mut entry = entry_of(item);
            if let Some(Target::ChangeSet(id)) = &item.target
                && let Ok(set) = self.change_set(id)
            {
                entry.edits = set.entries.len();
                entry.package = self.package_name(&set.package);
            }
            (entry, Source::Review(item.id))
        };
        items.iter().map(entry).collect()
    }

    /// The file of the picture that waits as review `id`, where it is one.
    pub(super) fn past_review_file(&self, id: u64) -> Option<std::path::PathBuf> {
        self.reviews.get(id)?.image.as_ref()?.picture.clone().map(Into::into)
    }

    pub(super) fn past_review_detail(&mut self, id: u64) -> Detail {
        let Some(item) = self.reviews.get(id).cloned() else { return Detail::default() };
        if item.state == State::Accepted {
            return Detail::default();
        }
        match &item.target {
            Some(Target::ChangeSet(set)) => match self.change_set_fits(set) {
                // Nothing is to be chosen of what does not wait.
                Ok(fits) if item.state == State::Discarded => Detail { clashes: Vec::new(), ..detail_of(&fits) },
                Ok(fits) => detail_of(&fits),
                Err(why) => {
                    self.error(why);
                    Detail::default()
                }
            },
            Some(Target::Bitmap { bitmap, image }) => {
                crate::perf::reads_files("a picture that waits, before and after");
                let after = item.image.as_ref().and_then(|c| c.picture.as_ref()).and_then(|file| std::fs::read(file).ok()).and_then(|b| detail::art(&b));
                let tag = self.resolve_bitmap(bitmap).ok();
                let before = tag.and_then(|tag| self.bitmap_picture(tag, *image).ok()).map(std::sync::Arc::new);
                let of = says::of_tag(&format!("bitm:{}", bitmap.strip_prefix("bitm:").unwrap_or(bitmap)), "");
                let sides = Sides::Pictures { before, after, pixels: true, moved: Vec::new() };
                let thing = Thing { id: of.id, name: of.name, note: "New picture".into(), kind: Kind::Texture, sides, ..Thing::default() };
                let asked = item.image.as_ref().map_or_else(String::new, |c| c.prompt.clone());
                Detail { things: vec![thing], asked, ..Detail::default() }
            }
            _ => Detail::default(),
        }
    }

    /// The verdict on what waits as entry `key`.
    pub(super) fn past_verdict(&mut self, key: &str, verdict: Verdict) -> Result<(), String> {
        let Source::Review(id) = self.past_source(key)? else { return Err("That waits for nothing".into()) };
        let item = self.reviews.get(id).cloned().ok_or("That does not wait by now")?;
        let (verdict, comment) = match verdict {
            Verdict::Keep => (State::Accepted, None),
            Verdict::Discard => (State::Discarded, None),
            Verdict::Change(words) => (State::ChangesAsked, Some(words)),
        };
        if verdict == State::Accepted {
            if let Some(Target::ChangeSet(set)) = &item.target {
                let chosen: BTreeMap<usize, bool> = match self.past.details.get(key) {
                    Some(d) => d.clashes.iter().filter_map(|c| Some((c.id.parse().ok()?, c.takes_back?))).collect(),
                    None => BTreeMap::new(),
                };
                for (row, take) in chosen {
                    self.change_set_take(set, row, take)?;
                }
            }
            self.past_own_point(&format!("Before keeping: {}", item.title))?;
        }
        self.past.page.choosing = false;
        self.run_review(ReviewAction::Resolve { id, verdict, comment });
        self.past.reading.forget();
        self.past_follow();
        Ok(())
    }

    /// What was discarded as review `id` waits for a verdict again.
    pub(super) fn past_review_again(&mut self, id: u64) -> Result<(), String> {
        self.review_undiscard(id)?;
        self.past.reading.forget();
        self.past_follow();
        Ok(())
    }

    /// Leaves thing `thing` of what waits out of what is kept, or takes it
    /// in again.
    pub(super) fn past_review_leave_out(&mut self, id: u64, thing: usize, out: bool) -> Result<(), String> {
        let item = self.reviews.get(id).cloned().ok_or("That does not wait by now")?;
        let Some(Target::ChangeSet(set)) = &item.target else { return Err("It is one thing: keep it or discard it".into()) };
        let fits = self.change_set_fits(set)?;
        let things = by_thing(&fits);
        let (_, rows) = things.get(thing).ok_or("That is not in it by now")?;
        self.change_set_leave_out(set, rows, out)
    }

    pub(super) fn past_open_review(&mut self, id: u64) -> Result<(), String> {
        self.review_target(id)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fit(id: &str, path: &str, stands: Fits) -> Fit {
        Fit { id: id.into(), path: path.into(), verb: None, was: json!(1), now: json!(2), yours: None, stands, take: false }
    }

    #[test]
    fn a_set_is_shown_by_its_things_and_what_was_changed_since_is_a_choice() {
        let clash = Fit { yours: Some(json!(3)), ..fit("vehicles[0]", "scale", Fits::Clash) };
        let fits = [fit("vehicles[0]", "position", Fits::Fits), fit("weap:a\\rifle", "damage", Fits::Out), clash];
        let detail = detail_of(&fits);
        let things: Vec<_> = detail.things.iter().map(|t| (t.name.as_str(), t.values.len(), t.left_out)).collect();
        assert_eq!(things, [("Vehicle 0", 2, false), ("Rifle", 1, true)]);
        assert_eq!(detail.clashes.len(), 1);
        assert_eq!((detail.clashes[0].id.as_str(), detail.clashes[0].now.words.as_str(), detail.clashes[0].back.words.as_str()), ("2", "3", "2"));
    }

    #[test]
    fn every_verdict_stays_in_history() {
        let mut item = Item {
            id: 4,
            kind: Made::ChangeSet,
            title: "A small outpost".into(),
            note: String::new(),
            target: Some(Target::ChangeSet("a".into())),
            state: State::Pending,
            comment: None,
            image: None,
            created: 10,
            seq: 0,
            map: None,
        };
        let entry = entry_of(&item);
        assert_eq!((entry.key.as_str(), entry.who, entry.stands, entry.at), ("review:4", Who::Assistant, Stands::Waiting, 10_000));
        item.state = State::Discarded;
        assert_eq!(entry_of(&item).stands, Stands::Undone);
        item.state = State::Accepted;
        assert_eq!(entry_of(&item).stands, Stands::Kept);
    }
}
