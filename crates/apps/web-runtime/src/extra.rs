//! The visitor's other discs (docs/apps/web-runtime/web-content.md,
//! "Other discs"): the Multiplayer Map Pack, Halo 1 and Halo 3, each the
//! page's own `File` under its own read handle, read through its own
//! [`SharedDisc`] (the same block cache as Halo 2's). Nothing on them is
//! served or baked: the import converters read them in the worker.

use crate::disc::DiscSource;
use crate::storage::SharedDisc;
use std::sync::Arc;

/// Which disc. The numbers are the page's: `h2rt_extra_disc`'s `kind`, and
/// the page's file handle for a disc is [`Kind::handle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MapPack,
    Halo1,
    Halo3,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::MapPack, Kind::Halo1, Kind::Halo3];

    pub fn from_code(code: u32) -> Option<Kind> {
        Kind::ALL.get(code as usize).copied()
    }

    pub fn code(self) -> u32 {
        self as u32
    }

    /// The page's file handle for this disc: Halo 2's is 1
    /// (`gameWorker.ts`, `DISC`), these follow it.
    pub fn handle(self) -> u32 {
        2 + self.code()
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::MapPack => "map pack",
            Kind::Halo1 => "Halo 1",
            Kind::Halo3 => "Halo 3",
        }
    }
}

type Reader = Arc<dyn vfs::ReadAt + Send + Sync>;

/// The extra discs the page gave, by [`Kind`].
#[derive(Clone, Default)]
pub struct ExtraDiscs {
    discs: [Option<Reader>; 3],
}

impl ExtraDiscs {
    pub fn none() -> Self {
        Self::default()
    }

    /// `source` as the `kind` disc, read through a block cache.
    pub fn with<S: DiscSource + Send + 'static>(mut self, kind: Kind, source: S) -> Self {
        self.discs[kind as usize] = Some(Arc::new(SharedDisc::new(source)));
        self
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.discs[kind as usize].is_some()
    }

    /// The disc's shared reader.
    pub fn reader(&self, kind: Kind) -> Option<Reader> {
        self.discs[kind as usize].clone()
    }

    /// The disc as an XDVDFS backend over its shared reader, as Halo 2's
    /// (`storage::open_disc`); `None` when the page gave no such disc.
    pub fn backend(
        &self,
        kind: Kind,
    ) -> Option<Result<vfs::DiscBackend<vfs::StreamReader>, String>> {
        self.reader(kind).map(|r| {
            vfs::DiscBackend::shared(r).map_err(|e| format!("{} disc: {e:?}", kind.name()))
        })
    }
}

thread_local! {
    static GIVEN: std::cell::RefCell<ExtraDiscs> = std::cell::RefCell::new(ExtraDiscs::none());
}

/// Record that the page's `handle`-th file is the `kind` disc, for the
/// next machine ([`take`]). The page calls it before `h2rt_init`
/// (`h2rt_extra_disc`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn give(kind: Kind) {
    let source = crate::disc::PageDisc::new(kind.handle());
    GIVEN.with(|g| {
        let next = std::mem::take(&mut *g.borrow_mut()).with(kind, source);
        *g.borrow_mut() = next;
    });
}

/// Give the machine's builder `extras` (host tests, tools).
pub fn set(extras: ExtraDiscs) {
    GIVEN.with(|g| *g.borrow_mut() = extras);
}

/// What the page gave, kept for the boot ([`take`]): the import steps
/// read it before `h2rt_init` (`crate::imports`).
pub fn given() -> ExtraDiscs {
    GIVEN.with(|g| g.borrow().clone())
}

/// What the page gave since the last call.
pub fn take() -> ExtraDiscs {
    GIVEN.with(|g| std::mem::take(&mut *g.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;

    #[test]
    fn each_disc_reads_through_its_own_reader() {
        let e = ExtraDiscs::none()
            .with(Kind::MapPack, BytesDisc(vec![1; 10]))
            .with(Kind::Halo3, BytesDisc(vec![3; 20]));
        assert!(e.has(Kind::MapPack) && e.has(Kind::Halo3) && !e.has(Kind::Halo1));
        let mut b = [0u8; 4];
        assert_eq!(
            e.reader(Kind::Halo3).unwrap().read_at(18, &mut b).unwrap(),
            2
        );
        assert_eq!(b[..2], [3, 3]);
        assert_eq!(e.reader(Kind::MapPack).unwrap().size(), 10);
        assert!(e.backend(Kind::Halo1).is_none());
    }

    #[test]
    fn handles_follow_halo_2s() {
        assert_eq!(Kind::ALL.map(Kind::handle), [2, 3, 4]);
        assert_eq!(Kind::from_code(2), Some(Kind::Halo3));
        assert_eq!(Kind::from_code(3), None);
    }

    #[test]
    fn take_empties_the_given_set() {
        set(ExtraDiscs::none().with(Kind::Halo1, BytesDisc(vec![0; 4])));
        assert!(take().has(Kind::Halo1));
        assert!(!take().has(Kind::Halo1));
    }
}
