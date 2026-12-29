//! What the open map would take with what stands in it, counted beside the
//! window before the map is built (docs/apps/studio/whole-levels.md, "What
//! fits"). Being over stops the build and nothing else.

use starter_map::takes::{self, Limit, Takes};

use super::*;

enum Counted {
    #[cfg(feature = "native")]
    Coming(mpsc::Receiver<Result<Takes, String>>),
    There(Result<Takes, String>),
}

/// The last count, and what of.
pub(super) struct Count {
    of: Placements,
    /// The map's own floor is counted too, which another save changes.
    rev: u64,
    answer: Counted,
}

#[cfg(test)]
impl Count {
    pub(super) fn known(of: Placements, rev: u64, takes: Takes) -> Count {
        Count { of, rev, answer: Counted::There(Ok(takes)) }
    }
}

/// What passes a limit, by how much, a sentence each.
pub(crate) fn said(takes: &Takes) -> String {
    takes.passed().map(Limit::said).collect::<Vec<_>>().join(". ")
}

impl App {
    /// What the open map would take as it stands now, or why that cannot be
    /// said. None while it is counted: the first call after a change starts
    /// that.
    pub(crate) fn structures_take(&mut self) -> Option<Result<&Takes, &str>> {
        if !self.structures_counted() {
            self.start_count()?;
        }
        match &self.standing.count.as_ref()?.answer {
            Counted::There(answer) => Some(answer.as_ref().map_err(String::as_str)),
            #[cfg(feature = "native")]
            Counted::Coming(_) => None,
        }
    }

    /// Whether the count is of what stands there now. Takes what is in.
    fn structures_counted(&mut self) -> bool {
        let rev = self.session.world_rev();
        let s = &mut self.standing;
        let Some(count) = &mut s.count else { return false };
        if count.rev != rev || !count.of.stands_as(&s.now) {
            return false;
        }
        #[cfg(feature = "native")]
        if let Counted::Coming(rx) = &count.answer {
            let answer = match rx.try_recv() {
                Ok(answer) => answer,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Err("the count stopped".into()),
            };
            count.answer = Counted::There(answer);
        }
        true
    }

    /// Starts one. None while a whole level it needs is still being read.
    fn start_count(&mut self) -> Option<()> {
        self.standing.count = None;
        self.read_shapes();
        let name = self.standing.package.clone()?;
        let of = self.standing.now.clone();
        let rev = self.session.world_rev();
        let answer = match self.standing.wholes()? {
            Err(why) => Counted::There(Err(why)),
            Ok(wholes) => {
                let (data, all) = (self.data_root(), of.clone());
                let count = move || takes::of_map(&data, &name, &all, &wholes).map_err(|e| e.to_string());
                self.count_with(count)
            }
        };
        self.standing.count = Some(Count { of, rev, answer });
        Some(())
    }

    #[cfg(feature = "native")]
    fn count_with(&self, count: impl FnOnce() -> Result<Takes, String> + Send + 'static) -> Counted {
        if !self.aside() {
            return Counted::There(count());
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(count());
            crate::app::new_map::wake();
        });
        Counted::Coming(rx)
    }

    /// The browser has no thread for it.
    #[cfg(not(feature = "native"))]
    fn count_with(&self, count: impl FnOnce() -> Result<Takes, String>) -> Counted {
        Counted::There(count())
    }

    /// What is over, while that keeps the map from being built.
    pub(super) fn structures_over_limit(&self) -> Option<String> {
        let s = &self.standing;
        let count = s.count.as_ref()?;
        let Counted::There(Ok(takes)) = &count.answer else { return None };
        (!takes.fits() && count.of.stands_as(&s.now)).then(|| said(takes))
    }

    /// Whether the map may be built. A count that came to nothing does not
    /// stop the build, which says what is wrong itself.
    pub(super) fn structures_fit(&mut self) -> bool {
        match self.structures_take() {
            None => false,
            Some(Ok(takes)) => takes.fits(),
            Some(Err(_)) => true,
        }
    }

    /// What map `name` would take with `placed`. It answers when it is counted.
    #[cfg(feature = "native")]
    pub(crate) fn count_of(&mut self, name: &str, placed: &Placements) -> Result<Takes, String> {
        let data = self.data_root();
        let mut wholes = BTreeMap::new();
        for recipe in starter_map::placed::uncut(&data, placed) {
            let shown = self.standing.shape(&recipe.key).and_then(|s| s.whole.clone());
            let read = || self.levels_here().read(&recipe).map(Arc::new);
            let whole = shown.map_or_else(read, Ok)?;
            wholes.insert(recipe.key, whole);
        }
        takes::of_map(&data, name, placed, &wholes).map_err(|e| e.to_string())
    }
}

impl Standing {
    /// The whole levels that stand there and are not in the pack. None while
    /// one is being read.
    fn wholes(&self) -> Option<Result<BTreeMap<String, Arc<Packed>>, String>> {
        let mut out = BTreeMap::new();
        for recipe in self.now.recipes.iter().filter(|r| r.is_whole()) {
            let shape = match self.shapes.get(&recipe.key)? {
                Reading::There(shape) => shape,
                #[cfg(feature = "native")]
                Reading::Coming(_) => return None,
            };
            let Some(shape) = shape else {
                let why = self.unread.get(&recipe.key).map_or("it did not read", String::as_str);
                return Some(Err(format!("{}: {why}", recipe.name)));
            };
            if let Some(whole) = &shape.whole {
                out.insert(recipe.key.clone(), whole.clone());
            }
        }
        Some(Ok(out))
    }
}
