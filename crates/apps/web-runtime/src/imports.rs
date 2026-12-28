//! The browser's imports as steps before the boot
//! (docs/apps/web-runtime/web-content.md, "The import steps"): the worker
//! runs each step the visitor chose (`h2rt_import`) after it gave the discs
//! and folders and opened the data root, and before `h2rt_init`, whose boot
//! only lists and serves what the store holds (`halo1::at_boot`). Each step
//! syncs the data root; each says its maps as they start
//! (`host::import_progress`).

use crate::extra::ExtraDiscs;
use h1_import::disc::DiscRef;
use std::path::{Path, PathBuf};

/// A step. The numbers are `h2rt_import`'s `step`, in the order the worker
/// runs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Halo 2's shared tags from its disc (`halo2_tags::extract_shared`):
    /// the Halo 1 and Halo 3 steps need them in the store.
    Halo2Tags,
    /// The Multiplayer Map Pack: installed by the boot, onto the hard disk
    /// partitions the boot makes (`map_pack::install`), so not a step here.
    MapPack,
    /// Halo 1: the disc and the loose map folders (`halo1::convert`).
    Halo1,
    /// Halo 3: the disc (`halo3::convert`).
    Halo3,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Halo2Tags, Step::MapPack, Step::Halo1, Step::Halo3];

    pub fn from_code(code: u32) -> Option<Step> {
        Step::ALL.get(code as usize).copied()
    }

    pub fn code(self) -> u32 {
        self as u32
    }
}

/// What a step did. [`Outcome::code`] is `h2rt_import`'s return.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The line for the visitor.
    Done(String),
    /// The named error.
    Failed(String),
    /// No input for the step.
    Nothing,
}

impl Outcome {
    pub fn code(&self) -> u32 {
        match self {
            Outcome::Done(_) => 0,
            Outcome::Failed(_) => 1,
            Outcome::Nothing => 2,
        }
    }

    fn of(r: Result<Option<String>, String>) -> Self {
        match r {
            Ok(Some(line)) => Outcome::Done(line),
            Ok(None) => Outcome::Nothing,
            Err(e) => Outcome::Failed(e),
        }
    }
}

/// What the steps read.
pub struct Inputs<'a> {
    pub extras: &'a ExtraDiscs,
    /// The Halo 1 map folders (`sources::mount`).
    pub ce: &'a [PathBuf],
    /// Halo 2's disc; `None` when the page gave none.
    pub halo2: Option<&'a DiscRef>,
    /// The data root.
    pub data: &'a Path,
    /// Only these maps are converted: a direct launch's (`level=halo1/a10`
    /// gives `a10`), or those somebody ticked in Studio. Every map with none.
    pub only: &'a [String],
}

/// The error of a step that reads Halo 2's disc when the page gave none.
fn no_halo2(game: &str) -> String {
    format!("{game}: not converted: the page gave no Halo 2 disc")
}

/// Run `step` over `inputs`, `say` carrying its console lines and
/// `progress(done, total, name)` told as each map starts, then sync the data
/// root, whose error joins the step's.
pub fn run(
    step: Step,
    inputs: &Inputs,
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Outcome {
    // The levels that are done are kept as the next one starts, so a page that
    // stops part way has them. The sync after the step says what went wrong.
    let mut progress = |done: usize, total: usize, name: &str| {
        if done > 0 {
            let _ = crate::data_root::sync();
        }
        progress(done, total, name);
    };
    let progress: &mut dyn FnMut(usize, usize, &str) = &mut progress;
    let outcome = match step {
        Step::Halo2Tags => match inputs.halo2 {
            None => Outcome::Nothing,
            Some(d) => Outcome::of(crate::halo2_tags::extract_shared(d, inputs.data, say, progress).map(|o| Some(o.line()))),
        },
        Step::MapPack => Outcome::Failed(
            "Map Pack: installed by the boot onto the hard disk it makes (h2rt_init), not an import step".into(),
        ),
        Step::Halo1 => {
            let given = inputs.extras.has(crate::extra::Kind::Halo1) || !inputs.ce.is_empty();
            match inputs.halo2 {
                None if given => Outcome::Failed(no_halo2("Halo 1")),
                None => Outcome::Nothing,
                Some(h2) => Outcome::of(
                    crate::halo1::convert(inputs.extras, inputs.ce, h2, inputs.data, inputs.only, say, progress)
                        .map(|c| c.map(|c| c.line())),
                ),
            }
        }
        Step::Halo3 => halo3(inputs, say, progress),
    };
    if outcome == Outcome::Nothing {
        return outcome;
    }
    // Keep what converted, a partial import's levels included.
    match (crate::data_root::sync(), outcome) {
        (Ok(_), o) => o,
        (Err(e), Outcome::Done(line) | Outcome::Failed(line)) => Outcome::Failed(format!("{line}\n{e}")),
        (Err(e), Outcome::Nothing) => Outcome::Failed(e),
    }
}

#[cfg(feature = "services")]
fn halo3(inputs: &Inputs, say: &mut dyn FnMut(String), progress: &mut dyn FnMut(usize, usize, &str)) -> Outcome {
    Outcome::of(crate::halo3::convert(inputs.extras, inputs.data, inputs.only, say, progress))
}

#[cfg(not(feature = "services"))]
fn halo3(inputs: &Inputs, _: &mut dyn FnMut(String), _: &mut dyn FnMut(usize, usize, &str)) -> Outcome {
    if inputs.extras.has(crate::extra::Kind::Halo3) {
        Outcome::Failed("Halo 3: not converted: this build has no Halo 3 import (feature services)".into())
    } else {
        Outcome::Nothing
    }
}

/// Run `step` with the page's inputs: the discs and folders it gave
/// (`extra::given`, `sources::mount`), Halo 2's disc (handle 1), the data
/// root; each map as it starts to the page (`host::import_progress`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn run_page(step: Step, only: &[String]) -> Outcome {
    use std::sync::Arc;
    let extras = crate::extra::given();
    let ce = crate::sources::mount();
    // SAFETY: a plain import with no pointers.
    let has_halo2 = unsafe { crate::host::file_size(1) } > 0.0;
    let halo2 = has_halo2.then(|| {
        crate::halo1::halo2_disc(Arc::new(crate::storage::SharedDisc::new(crate::disc::PageDisc::new(1))))
    });
    let data = content::store::default_data_root();
    let inputs = Inputs { extras: &extras, ce: &ce, halo2: halo2.as_ref(), data: &data, only };
    let code = step.code();
    run(step, &inputs, &mut |l| crate::host::log_line(&l), &mut |done, total, name| {
        crate::host::progress(code, done as u32, total as u32, name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;
    use crate::extra::Kind;

    fn halo2() -> DiscRef {
        crate::halo1::halo2_disc(std::sync::Arc::new(crate::storage::SharedDisc::new(BytesDisc(vec![0; 16]))))
    }

    fn step(step: Step, extras: &ExtraDiscs, ce: &[PathBuf], halo2: Option<&DiscRef>) -> Outcome {
        let data = Path::new("/no-such-data-root");
        let inputs = Inputs { extras, ce, halo2, data, only: &[] };
        run(step, &inputs, &mut |_| {}, &mut |_, _, _| {})
    }

    #[test]
    fn the_step_codes_are_the_pages() {
        assert_eq!(Step::ALL.map(Step::code), [0, 1, 2, 3]);
        assert_eq!(Step::from_code(2), Some(Step::Halo1));
        assert_eq!(Step::from_code(4), None);
        assert_eq!([Outcome::Done(String::new()).code(), Outcome::Failed(String::new()).code(), Outcome::Nothing.code()], [0, 1, 2]);
    }

    #[test]
    fn a_step_with_no_input_has_nothing_to_do() {
        let none = ExtraDiscs::none();
        for s in [Step::Halo2Tags, Step::Halo1, Step::Halo3] {
            assert_eq!(step(s, &none, &[], None), Outcome::Nothing, "{s:?}");
        }
        assert_eq!(step(Step::Halo1, &none, &[], Some(&halo2())), Outcome::Nothing);
    }

    #[test]
    fn the_map_pack_is_the_boots_and_refused_here() {
        assert!(matches!(step(Step::MapPack, &ExtraDiscs::none(), &[], None), Outcome::Failed(e) if e.contains("h2rt_init")));
    }

    #[test]
    fn halo_2s_tags_step_names_a_disc_that_does_not_extract() {
        let o = step(Step::Halo2Tags, &ExtraDiscs::none(), &[], Some(&halo2()));
        assert!(matches!(&o, Outcome::Failed(e) if e.starts_with("Halo 2 tags: not extracted: ")), "{o:?}");
    }

    #[test]
    fn halo_1_needs_halo_2s_disc_and_its_tags_and_extracts_none_itself() {
        let ce = [PathBuf::from("/sources/h1pc")];
        let none = ExtraDiscs::none();
        assert_eq!(step(Step::Halo1, &none, &ce, None), Outcome::Failed(no_halo2("Halo 1")));
        let o = step(Step::Halo1, &none, &ce, Some(&halo2()));
        assert!(matches!(&o, Outcome::Failed(e) if e.starts_with("Halo 1: not converted: Halo 2's tags are not extracted")), "{o:?}");
        let disc = ExtraDiscs::none().with(Kind::Halo1, BytesDisc(vec![0; 16]));
        assert!(matches!(step(Step::Halo1, &disc, &[], Some(&halo2())), Outcome::Failed(_)));
    }
}
