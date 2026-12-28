//! The first look at a model (docs/apps/studio/model-tab.md): its map
//! opened, its tags followed to a render model, its geometry read and its
//! pictures decoded. A window that is drawn has all of it done on a thread
//! ([`Kept`]) and says [`READING`](crate::app::art_reads::READING) until it
//! is in; an agent's call, a run without a window and the browser do the same
//! work here and now.

use std::sync::{Arc, Mutex, PoisonError};

use map::{FourCC, TagId};
use scenario_edit::native_view::preview::{self, ModelMarker, Pickable, Piece, SectionEdit};
use tags::object::Context;

use super::{Target, blank, named, resolve};
use crate::app::art_reads::is_reading;
use crate::app::tag_browse::ShownMap;
use crate::app::tag_doc::TagDoc;

/// The way from a tag to its model, as far as the document knows it: the
/// rest is in the map ([`Way::target`]).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Way {
    /// As the map has it.
    Own(TagId),
    /// Through a model the document names: the shape and the animations are
    /// those of `like`, which the map has.
    Through { tag: TagId, group: FourCC, hlmt: TagId, like: TagId, copied: bool },
}

impl Way {
    pub(super) fn of(doc: &TagDoc, tag: TagId) -> Result<Way, String> {
        const NONE: &str = "the object names no model (obje.model is null)";
        let copied = doc.copied(tag).is_some();
        let group = match doc.tag(tag) {
            Some(t) => t.group,
            None if copied => return Err("no such tag".into()),
            None => return Ok(Way::Own(tag)),
        };
        let hlmt = match &group.0 {
            // The map read has a model brought in, under the id it has here.
            b"hlmt" | b"mode" if !copied || doc.root_like(tag) == tag => return Ok(Way::Own(tag)),
            b"hlmt" => tag,
            _ if copied => named(doc, tag, "model").ok_or(NONE)?,
            _ => match blank::reference(doc, tag, "model") {
                None => return Ok(Way::Own(tag)),
                Some(None) => return Err(NONE.into()),
                Some(Some(hlmt)) => hlmt,
            },
        };
        Ok(Way::Through { tag, group, hlmt, like: doc.root_like(hlmt), copied })
    }

    pub(super) fn target(&self, ctx: &Context) -> Result<Target, String> {
        match *self {
            Way::Own(tag) => resolve(ctx, tag),
            Way::Through { tag, group, hlmt, like, copied } => {
                // One that names the model the map has for it is as it is there.
                if !copied
                    && let Ok(of) = resolve(ctx, tag)
                    && of.hlmt == Some(hlmt)
                {
                    return Ok(of);
                }
                Ok(Target { tag, group, hlmt: Some(hlmt), ..resolve(ctx, like)? })
            }
        }
    }
}

/// What a tag's model is, read of its map.
pub(super) struct ReadSource {
    pub target: Target,
    pub pickable: Pickable,
    pub markers: Vec<ModelMarker>,
}

impl ReadSource {
    /// `hands`: the model a weapon names for the player's hands, and whether
    /// that one is shown.
    pub(super) fn read(shown: ShownMap, way: &Way, hands: (Option<TagId>, bool)) -> Result<Self, String> {
        crate::perf::reads_files("a model of the map");
        let (mut map, mut files) = shown.open()?;
        let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
        let target = way.target(&ctx)?.with_hands(hands.0, hands.1);
        let pickable = Pickable::read(&mut map, &mut files, target.mode)?;
        let markers = preview::markers(&ctx, target.mode).unwrap_or_default();
        Ok(Self { target, pickable, markers })
    }
}

/// A model to be put together of the parts that are picked.
pub(super) struct Build {
    pub pickable: Arc<Mutex<Pickable>>,
    pub shown: ShownMap,
    /// The render model, where it is to be read again: its pictures are
    /// others.
    pub again: Option<TagId>,
    pub edits: Vec<SectionEdit>,
    /// The shapes that were drawn last, for an edit that cannot be.
    pub was: Vec<SectionEdit>,
    pub tag: TagId,
    pub picks: Vec<(String, Option<String>)>,
}

/// What came of [`Build`].
#[derive(Clone)]
pub(super) struct Made {
    pub piece: Result<Arc<Piece>, String>,
    /// Why some of the unsaved geometry is not in it.
    pub refused: Vec<String>,
    /// What is drawn of the edits, when one cannot be.
    pub drawn: Option<Vec<SectionEdit>>,
}

type Got = Result<Piece, String>;

impl Build {
    /// `through`: what the piece is read through ([`crate::app::art_reads`]).
    pub(super) fn make(self, through: impl FnOnce(&mut dyn FnMut() -> Got) -> Got) -> Result<Made, String> {
        crate::perf::reads_files("a model's geometry and pictures");
        let Build { pickable, shown, again, edits, was, tag, picks } = self;
        let (mut map, mut files) = shown.open()?;
        let mut pickable = held(&pickable);
        if let Some(mode) = again {
            *pickable = Pickable::read(&mut map, &mut files, mode)?;
        }
        let mut refused = pickable.set_edits(&edits);
        let mut drawn = None;
        if !refused.is_empty() {
            // One that can't be drawn keeps its last shape that could.
            let mut kept = Vec::new();
            for edit in &edits {
                if pickable.set_edits(std::slice::from_ref(edit)).is_empty() {
                    kept.push(edit.clone());
                } else if let Some(was) = was.iter().find(|w| w.section == edit.section) {
                    kept.push(was.clone());
                }
            }
            if kept.len() == edits.len() {
                refused.iter_mut().for_each(|r| *r = r.replace("shows the saved geometry", "shows the last shape that can be drawn"));
            }
            pickable.set_edits(&kept);
            drawn = Some(kept);
        }
        let piece = through(&mut || pickable.piece(&mut map, &mut files, tag, &picks)).map(Arc::new);
        if piece.as_ref().is_err_and(|why| is_reading(why)) {
            pickable.forget_decoded();
        }
        Ok(Made { piece, refused, drawn })
    }
}

/// The model that is read, for as long as something is made of it.
pub(super) fn held(pickable: &Mutex<Pickable>) -> std::sync::MutexGuard<'_, Pickable> {
    // A part that stopped halfway leaves pictures that are whole.
    pickable.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Each of `worn` by itself, of the parts `regions`.
pub(super) fn parts(pickable: &Mutex<Pickable>, shown: ShownMap, regions: &[String], tag: TagId, worn: &[super::pick::Worn]) -> Result<Vec<Result<Arc<Piece>, String>>, String> {
    crate::perf::reads_files("the parts of a model");
    let (mut map, mut files) = shown.open()?;
    let mut pickable = held(pickable);
    let mut one = |(region, permutation): &super::pick::Worn| {
        let picks: Vec<_> = regions.iter().map(|name| (name.clone(), (name == region).then(|| permutation.clone()))).collect();
        pickable.piece(&mut map, &mut files, tag, &picks).map(Arc::new)
    };
    Ok(worn.iter().map(&mut one).collect())
}

#[cfg(feature = "native")]
pub(super) use aside::Aside;

#[cfg(feature = "native")]
mod aside {
    use super::super::{Source, fitted, pick::Worn};
    use super::*;
    use crate::app::App;
    use crate::app::anim::GraphKey;
    use crate::app::anim::player::Chain;
    use crate::app::art_reads::READING;
    use crate::app::kept_read::Kept;

    /// Which tag's model, whose hands it is in, and the level it is of.
    pub(in crate::app::model_view) type Which = (GraphKey, (Option<TagId>, bool), u64);
    /// What is painted, and what is edited of what it is drawn by.
    type Painted = (Vec<(TagId, u64)>, u64);

    /// Which picture of a read model: the read, the paint, the parts picked,
    /// the unsaved geometry, and the far section that is shown.
    type Picture = (u64, Painted, Vec<(String, Option<String>)>, Vec<SectionEdit>, Option<(usize, usize)>);

    /// What the window has read of the model it shows, each on a thread.
    #[derive(Default)]
    pub(in crate::app::model_view) struct Aside {
        /// It is taken out by the one that asked.
        source: Kept<(Which, Painted), Mutex<Option<Result<ReadSource, String>>>>,
        piece: Kept<Picture, Result<Made, String>>,
        parts: Kept<((u64, u64), Vec<Worn>), Result<Vec<Result<Arc<Piece>, String>>, String>>,
        hung: Kept<((u64, u64), TagId, String), Result<fitted::Hung, String>>,
        /// The model's graphs: by the graph, the read of the model and the
        /// edits. It is taken out by the one that asked.
        chain: Kept<(GraphKey, u64, u64), Mutex<Option<Result<Chain, String>>>>,
    }

    /// What `slot` has of `at`, or that it is on its way. `job` makes the
    /// read, of what `app` has.
    fn read<K: Clone + PartialEq, T: Send + 'static, J: FnOnce() -> T + Send + 'static>(
        app: &mut App,
        slot: fn(&mut Aside) -> &mut Kept<K, T>,
        at: &K,
        job: impl FnOnce(&mut App) -> J,
    ) -> Result<Arc<T>, String> {
        let mut kept = std::mem::take(slot(&mut app.model_view.aside));
        let got = kept.get(at, true, || job(app)).filter(|(of, _)| *of == at).map(|(_, got)| Arc::clone(got));
        let stopped = kept.stopped(at);
        *slot(&mut app.model_view.aside) = kept;
        got.ok_or_else(|| if stopped { "Reading the model stopped".to_owned() } else { READING.to_owned() })
    }

    impl App {
        /// Reads the model `which` is of. While it is read again after an edit
        /// of its own tag, the one there is stands.
        pub(in crate::app::model_view) fn model_source_aside(&mut self, tag: TagId, which: Which) -> Result<(), String> {
            let hands = which.1;
            let at = (which, (self.painted_now(), self.edits_now()));
            let got = read(self, |aside| &mut aside.source, &at, |app| {
                let (shown, way) = (app.painted_shown_map(), Way::of(app.shown_tags(), tag));
                move || {
                    let read = || ReadSource::read(shown?, &way?, hands);
                    Mutex::new(Some(read()))
                }
            });
            let ((key, hands, level), painted) = at;
            let got = got.map(|got| {
                let mut held = got.lock().unwrap_or_else(PoisonError::into_inner);
                match &*held {
                    Some(Err(why)) => Some(Err(why.clone())),
                    _ => held.take(),
                }
            });
            let why = match got {
                Ok(Some(Ok(read))) => {
                    self.model_source_put((key, hands, level), painted, read);
                    return Ok(());
                }
                Ok(Some(Err(why))) | Err(why) => why,
                // It was given already, and another took its place since.
                Ok(None) => {
                    self.model_view.aside.source = Kept::default();
                    READING.to_owned()
                }
            };
            let place = key.place();
            let same = |s: &Source| s.level == level && s.hands == hands && s.key.clone().place() == place;
            if is_reading(&why) && self.model_view.source.as_ref().is_some_and(same) {
                return Ok(());
            }
            (self.model_view.source, self.model_view.setup) = (None, None);
            Err(why)
        }

        /// The animations of the model that is read, `graph` the one it names.
        pub(in crate::app::model_view) fn model_chain_aside(&mut self, graph: TagId) -> Result<Chain, String> {
            let serial = self.model_view.source.as_ref().ok_or("no model read")?.serial;
            let at = (self.anim_graph_key(graph), serial, self.edits_now());
            let got = read(self, |aside| &mut aside.chain, &at, |app| {
                let (shown, draft, key) = (app.shown_map(), app.shown_tags().draft_space(), at.0.clone());
                move || {
                    let read = || {
                        let (map, _) = shown?.open()?;
                        Chain::of_map(map, draft, key).map_err(|e| e.to_string())
                    };
                    Mutex::new(Some(read()))
                }
            })?;
            let taken = got.lock().unwrap_or_else(PoisonError::into_inner).take();
            // Whoever asks again after it was given has it read again.
            self.model_view.aside.chain = Kept::default();
            taken.unwrap_or_else(|| Err(READING.to_owned())).map(|chain| chain.placed(self))
        }

        /// The picture `build` makes, or that it is on its way.
        pub(in crate::app::model_view) fn model_made_aside(
            &mut self,
            painted: &Painted,
            far: Option<(usize, usize)>,
            build: Result<Build, String>,
        ) -> Result<Made, String> {
            let build = build?;
            let serial = self.model_view.source.as_ref().ok_or("no model read")?.serial;
            let at = (serial, painted.clone(), build.picks.clone(), build.edits.clone(), far);
            let made = read(self, |aside| &mut aside.piece, &at, |_| move || build.make(|piece| piece()))?;
            (*made).clone()
        }

        /// Has the parts `missing` of the model made.
        pub(in crate::app::model_view) fn model_parts_aside(&mut self, missing: Vec<Worn>) -> Result<(), String> {
            let source = self.model_view.source.as_ref().ok_or("no model read")?;
            let at = ((source.serial, source.turn), missing);
            let (pickable, tag) = (Arc::clone(&source.pickable), source.target.tag);
            let regions: Vec<String> = source.regions.iter().map(|r| r.name.clone()).collect();
            let worn = at.1.clone();
            let made = read(self, |aside| &mut aside.parts, &at, |app| {
                let shown = app.painted_shown_map();
                move || parts(&pickable, shown?, &regions, tag, &worn)
            })?;
            let made = (*made).clone()?;
            if let Some(source) = self.model_view.source.as_mut() {
                source.parts.extend(at.1.into_iter().zip(made));
            }
            Ok(())
        }

        /// The thing `id` as it hangs on its point `child`.
        pub(in crate::app::model_view) fn model_hung_aside(&mut self, id: TagId, child: &str) -> Result<fitted::Hung, String> {
            let source = self.model_view.source.as_ref().ok_or("no model read")?;
            let at = ((source.serial, source.turn), id, child.to_owned());
            let point = at.2.clone();
            let made = read(self, |aside| &mut aside.hung, &at, |app| {
                let shown = app.painted_shown_map();
                move || fitted::hang(shown?, id, &point)
            })?;
            (*made).clone()
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::tag_tests::{app as tags_app, weap_id};

    #[test]
    fn a_tag_that_is_as_the_map_has_it_goes_the_maps_own_way() {
        let t = crate::app::graph::tests::Temp::new("model-way");
        let (app, _, _) = tags_app(&t.0);
        let gone = TagId(0xdead_beef);
        assert_eq!(Way::of(app.shown_tags(), gone), Ok(Way::Own(gone)), "the map says that there is none");
        let way = Way::of(app.shown_tags(), weap_id());
        assert!(!matches!(way, Ok(Way::Through { copied: true, .. })), "{way:?}");
    }

    #[test]
    fn a_model_is_read_off_the_windows_thread() {
        use crate::perf::watched::watch;
        let t = crate::app::graph::tests::Temp::new("model-aside");
        let (mut app, _, _) = tags_app(&t.0);
        app.loads.background = true;
        for turn in 0..5_000 {
            let mut said = None;
            let frame = watch(|| said = Some(app.model_setup(weap_id()).map(drop)));
            assert_eq!(frame.reads, [""; 0]);
            match said.unwrap() {
                Err(why) if is_reading(&why) => std::thread::sleep(std::time::Duration::from_millis(1)),
                // The invented weapon has no model of the map: that is an
                // answer too, and is not asked for again.
                _ => return assert!(turn > 0, "it was read in the frame that asked"),
            }
        }
        panic!("it was never read");
    }
}
