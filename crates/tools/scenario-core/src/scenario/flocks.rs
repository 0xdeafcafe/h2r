//! The open level's flocks (docs/tools/scenario-edit/creatures-document.md):
//! the scenario's block at `+0x350` as [`Flock`]s, edited as one value for
//! each undo step. A package's creatures document keeps them, and its build
//! writes them. A save of the whole map does not.
use content::creatures_doc::{self, CREATURE, CreaturesDoc, FLOCK, FLOCKS, Flock, SINK, SOURCE, Sink, Source, at};

use super::*;

/// The most elements the block may claim: past it, it is taken as damaged.
const MOST: u32 = 0x400;

/// The flocks as the map has them and as they are.
#[derive(Clone, Debug, Default)]
pub struct FlockState {
    source: Vec<Flock>,
    now: Vec<Flock>,
    /// The string ID of each of the map's flocks.
    names: Vec<u32>,
    /// Why the block does not read, when it does not.
    pub error: Option<String>,
}

type Fetch<'a> = &'a mut dyn FnMut(u32, u32) -> Result<Vec<u8>>;

/// The elements of the block whose count and address are at `at`.
fn rows(raw: &[u8], at: usize, stride: usize, fetch: Fetch<'_>) -> Result<Vec<Vec<u8>>> {
    let (count, address) = (u32_at(raw, at), u32_at(raw, at + 4));
    if count == 0 {
        return Ok(Vec::new());
    }
    if count > MOST {
        return Err(Error::Invalid("the flocks claim more elements than a map holds"));
    }
    let bytes = fetch(address, count * stride as u32)?;
    Ok(bytes.chunks_exact(stride).map(<[u8]>::to_vec).collect())
}

impl FlockState {
    /// Read the block of the scenario `payload`; `fetch` reads what it
    /// points at.
    pub(super) fn decode(payload: &[u8], tags: &HashMap<TagId, TagInfo>, fetch: Fetch<'_>) -> Self {
        let mut out = Self::default();
        // A payload of the least length has none.
        if payload.len() < FLOCKS as usize + 8 {
            return out;
        }
        let mut read = || -> Result<Vec<(Flock, u32)>> {
            let mut flocks = Vec::new();
            for raw in rows(payload, FLOCKS as usize, FLOCK, fetch)? {
                let creature = TagRef::decode(&raw[at::CREATURE..at::CREATURE + 8]);
                let creature = match tags.get(&creature.id) {
                    _ if creature.is_none() => String::new(),
                    Some(TagInfo { name: Some(name), .. }) => format!("{CREATURE}{name}"),
                    _ => return Err(Error::Invalid("a flock's creature has no path")),
                };
                let flock = Flock {
                    creature,
                    sources: rows(&raw, at::SOURCES, SOURCE, fetch)?.iter().map(|r| Source::decode(r)).collect(),
                    sinks: rows(&raw, at::SINKS, SINK, fetch)?.iter().map(|r| Sink::decode(r)).collect(),
                    ..Flock::decode(&raw)
                };
                flocks.push((flock, u32_at(&raw, at::NAME)));
            }
            Ok(flocks)
        };
        match read() {
            Ok(flocks) => (out.source, out.names) = flocks.into_iter().unzip(),
            Err(e) => out.error = Some(e.to_string()),
        }
        out.now = out.source.clone();
        out
    }

    /// Name each flock from the map's string-ID table (index in the low 24
    /// bits).
    pub(super) fn resolve_names(&mut self, strings: &[Option<String>]) {
        for (f, id) in self.source.iter_mut().zip(&self.names) {
            f.name = strings.get((id & 0x00ff_ffff) as usize).cloned().flatten().unwrap_or_default();
        }
        self.now = self.source.clone();
    }

    /// The flocks that stay in volume `index`.
    pub(super) fn holders(&self, index: usize) -> Vec<&str> {
        let held = self.now.iter().filter(|f| usize::try_from(f.area) == Ok(index));
        held.map(|f| f.name.as_str()).collect()
    }

    /// Volume `from` is volume `to` from here on.
    pub(super) fn repoint(&mut self, from: usize, to: usize) {
        for f in &mut self.now {
            if usize::try_from(f.area) == Ok(from) {
                f.area = to as i16;
            }
        }
    }
}

impl Scenario {
    /// The level's flocks, the map's own among them.
    pub fn flocks(&self) -> &[Flock] {
        &self.flocks.now
    }

    /// The flocks the map came with.
    pub fn source_flocks(&self) -> &[Flock] {
        &self.flocks.source
    }

    /// Every creature the map holds, in tag order: what a flock can be of.
    pub fn creature_tags(&self) -> Vec<map::TagId> {
        let own = self.tags.iter().filter(|(id, t)| t.group.0 == *b"crea" && !self.is_expected(**id));
        let mut ids: Vec<map::TagId> = own.map(|(id, _)| *id).collect();
        ids.sort_unstable_by_key(|id| id.0);
        ids
    }

    /// Why no flock can be changed: the map's own did not read.
    pub fn flocks_error(&self) -> Option<&str> {
        self.flocks.error.as_deref()
    }

    /// Make the flocks `next`, and return what they were, for an undo.
    /// Refused, with the reason, for flocks no build writes.
    pub(crate) fn set_flocks(&mut self, next: Vec<Flock>) -> Result<Vec<Flock>> {
        if let Some(why) = &self.flocks.error {
            return Err(Error::Declined(format!("the level's flocks do not read: {why}")));
        }
        if let Some(why) = creatures_doc::problem(&next) {
            return Err(Error::Declined(why));
        }
        Ok(std::mem::replace(&mut self.flocks.now, next))
    }

    /// The creatures document for map `map`: none while the flocks are the
    /// map's own.
    pub fn creatures_doc(&self, map: &str) -> Result<Option<CreaturesDoc>> {
        if self.flocks.now == self.flocks.source {
            return Ok(None);
        }
        Ok(Some(CreaturesDoc {
            map: map.to_owned(),
            scenario: self.level_tag()?,
            flocks: self.flocks.now.clone(),
        }))
    }

    /// Make the flocks what `doc` says, on a level whose flocks nobody
    /// changed. A document for another scenario is refused, and changes
    /// nothing.
    pub fn load_creatures(&mut self, doc: &CreaturesDoc) -> Result<()> {
        if self.flocks.now != self.flocks.source {
            return Err(Error::Declined("the level's flocks are changed already".into()));
        }
        let tag = self.level_tag()?;
        if !doc.scenario.eq_ignore_ascii_case(&tag) {
            return Err(Error::Declined(format!(
                "the creatures are for {}, and the map's scenario is {tag}",
                doc.scenario
            )));
        }
        self.set_flocks(doc.flocks.clone()).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use content::creatures_doc::{MANNERS, N};
    use map::Map;

    use super::*;
    use crate::edit::{Command, History, Op};
    use crate::fixture::fixture_with_volumes;

    fn read() -> Scenario {
        Scenario::read(&mut Map::from_reader(Cursor::new(fixture_with_volumes())).unwrap()).unwrap()
    }

    fn flock(name: &str, area: i16) -> Flock {
        let mut f = Flock {
            name: name.into(),
            creature: r"crea:life\gull".into(),
            area,
            count: [2, 5],
            sources: vec![Source::default()],
            ..Flock::default()
        };
        f.go_about(&MANNERS[0]);
        f
    }

    fn make(next: Vec<Flock>) -> Command {
        Command {
            label: "Flocks".into(),
            ops: vec![Op::Flocks(next)],
            merge: None,
        }
    }

    /// A payload with two flocks behind its root, as a map holds them.
    fn payload(address: u32) -> (Vec<u8>, u32) {
        let first = FLOCKS as usize + 8;
        let mut b = vec![0; first + 2 * FLOCK + SOURCE + SINK];
        let pair = |b: &mut [u8], at: usize, count: u32, to: usize| {
            b[at..at + 4].copy_from_slice(&count.to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&(address + to as u32).to_le_bytes());
        };
        pair(&mut b, FLOCKS as usize, 2, first);
        for (i, name) in [(0, 0x0500_0001_u32), (1, 0x0700_0002)] {
            let at = first + i * FLOCK;
            b[at..at + FLOCK].copy_from_slice(&flock("", i as i16).element());
            b[at + at::CREATURE..at + at::CREATURE + 8].copy_from_slice(&TagRef::NONE.encode());
            b[at + at::NAME..at + at::NAME + 4].copy_from_slice(&name.to_le_bytes());
        }
        let (source, sink) = (first + 2 * FLOCK, first + 2 * FLOCK + SOURCE);
        pair(&mut b, first + at::SOURCES, 1, source);
        pair(&mut b, first + at::SINKS, 1, sink);
        b[source..source + 4].copy_from_slice(&7.0f32.to_le_bytes());
        b[sink + 12..sink + 16].copy_from_slice(&3.0f32.to_le_bytes());
        (b, address)
    }

    #[test]
    fn the_maps_own_flocks_are_read_with_their_lists_and_names() {
        let (bytes, address) = payload(0x8000);
        let mut fetch = |at: u32, len: u32| Ok(bytes[(at - address) as usize..][..len as usize].to_vec());
        let mut state = FlockState::decode(&bytes, &HashMap::new(), &mut fetch);
        assert_eq!(state.error, None);
        state.resolve_names(&[None, Some("gulls".into()), Some("fish".into())]);
        let [a, b] = state.now.as_slice() else { panic!("{:?}", state.now) };
        assert_eq!((a.name.as_str(), b.name.as_str()), ("gulls", "fish"));
        assert_eq!((a.sources.len(), a.sources[0].at[0], a.sinks[0].radius), (1, 7.0, 3.0));
        assert_eq!((b.sources.len(), b.area, b.count), (0, 1, [2, 5]));
        assert_eq!(a.numbers[N::Throttle], MANNERS[0].number(N::Throttle));
        assert_eq!(state.now, state.source);

        let short = FlockState::decode(&bytes[..0x340], &HashMap::new(), &mut |_, _| panic!("nothing to read"));
        assert!(short.now.is_empty() && short.error.is_none());
        let torn = FlockState::decode(&bytes, &HashMap::new(), &mut |_, _| Err(Error::Invalid("torn")));
        assert!(torn.error.is_some_and(|e| e.contains("torn")));
    }

    #[test]
    fn flocks_are_changed_undone_and_read_back() {
        let (mut s, mut h) = (read(), History::default());
        assert_eq!(s.creatures_doc("example").unwrap(), None);
        let one = vec![flock("gulls", 0)];
        h.apply(&mut s, make(one.clone())).unwrap();
        let two = vec![flock("gulls", 0), flock("crows", -1)];
        h.apply(&mut s, make(two.clone())).unwrap();
        assert!(!s.is_modified(), "a save of the whole map writes none of them");
        assert_eq!(s.edits_beyond_lines(), ["creatures"]);

        let doc = s.creatures_doc("example").unwrap().unwrap();
        let doc = CreaturesDoc::parse(&doc.to_toml().unwrap()).unwrap();
        let mut back = read();
        back.load_creatures(&doc).unwrap();
        assert_eq!(back.flocks(), two);
        assert!(back.load_creatures(&doc).is_err(), "the author changed them since");
        let other = CreaturesDoc {
            scenario: "scnr:elsewhere".into(),
            ..doc
        };
        assert!(read().load_creatures(&other).is_err());

        h.undo(&mut s).unwrap();
        assert_eq!(s.flocks(), one);
        h.undo(&mut s).unwrap();
        assert!(s.flocks().is_empty());
        h.redo(&mut s).unwrap();
        assert_eq!(s.flocks(), one);
        let wrong = Flock {
            count: [5, 2],
            ..flock("gulls", 0)
        };
        assert!(h.apply(&mut s, make(vec![wrong])).is_err());
        assert_eq!(s.flocks(), one);
    }

    #[test]
    fn a_drag_of_a_flock_is_one_step() {
        let (mut s, mut h) = (read(), History::default());
        for x in [1.0, 2.0, 3.0] {
            let mut f = flock("gulls", 0);
            f.sources[0].at[0] = x;
            h.apply(&mut s, make(vec![f]).merging(7)).unwrap();
        }
        assert_eq!(s.flocks()[0].sources[0].at[0], 3.0);
        h.undo(&mut s).unwrap();
        assert!(s.flocks().is_empty());
    }

    #[test]
    fn a_flock_keeps_its_area_as_volumes_come_and_go() {
        let (mut s, mut h) = (read(), History::default());
        let first = s.volume_block(VolumeKind::Trigger).len();
        let frame = s.volumes.triggers[0].frame;
        let add = |s: &mut Scenario, h: &mut History| {
            let entry = volumes::trigger_entry(None, &frame);
            let ops = vec![Op::VolumeAdd { kind: VolumeKind::Trigger, entry }];
            h.apply(s, Command { label: "add".into(), ops, merge: None }).unwrap();
        };
        add(&mut s, &mut h);
        add(&mut s, &mut h);
        h.apply(&mut s, make(vec![flock("gulls", first as i16 + 1)])).unwrap();
        let why = s.volume_remove_refusal(VolumeKind::Trigger, first + 1).unwrap();
        assert!(why.contains("the flock gulls"), "{why}");
        let remove = Op::VolumeRemove { kind: VolumeKind::Trigger, index: first };
        h.apply(&mut s, Command { label: "remove".into(), ops: vec![remove], merge: None }).unwrap();
        assert_eq!(s.flocks()[0].area, first as i16, "the last volume moved into the slot");
        h.undo(&mut s).unwrap();
        assert_eq!(s.flocks()[0].area, first as i16 + 1);
    }
}
