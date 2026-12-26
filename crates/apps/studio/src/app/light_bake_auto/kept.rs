//! A BSP's bundle kept under the name of the level's state
//! (docs/apps/studio/light-bake-background.md, "What an edit leaves alone").
//! A bundle is named by a hash of every light of the scenario, so an edit to
//! a light drawn live only, or in another BSP, names another file though the
//! BSP's lighting is as it was. Its bundle is filed under the new name, on a
//! thread, rather than baked again.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;

use content_hash::Sha256;
use level_packs::lightmap_bundle::Bundle as File;

use super::Bundle;

/// Each BSP's bundle as the level's state names it, and the state.
pub type Names = BTreeMap<u16, (PathBuf, Sha256)>;

struct Moving {
    bsp: u16,
    from: PathBuf,
    to: PathBuf,
    rx: mpsc::Receiver<Result<(), String>>,
}

#[derive(Default)]
pub struct Kept {
    /// The file that holds each BSP's lighting as it is now, whatever state
    /// it is filed under. A BSP out of date has none.
    right: BTreeMap<u16, PathBuf>,
    names: Names,
    moving: Option<Moving>,
}

impl Kept {
    /// Takes a scan in: the names now, where each BSP's bundle stands, and
    /// which BSPs the edits since the last scan reach.
    pub fn scanned(
        &mut self,
        names: Names,
        bundles: &BTreeMap<u16, Bundle>,
        reached: impl Fn(u16) -> bool,
    ) {
        self.right
            .retain(|b, _| names.contains_key(b) && !reached(*b));
        for (b, (path, _)) in &names {
            if bundles.get(b) == Some(&Bundle::Current) {
                self.right.insert(*b, path.clone());
            }
        }
        self.names = names;
    }

    /// Whether `bsp`'s lighting on disc is as it is now.
    pub fn holds(&self, bsp: u16) -> bool {
        self.right.contains_key(&bsp)
    }

    /// Whether a bundle is being filed: no bake may read the folder.
    pub fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// Takes a finished move and starts the next, if `may_start`. The BSP
    /// whose bundle could not be filed, and why: it is out of date then.
    pub fn step(&mut self, may_start: bool) -> Result<(), (u16, String)> {
        if let Some(m) = &self.moving {
            let done = match m.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(mpsc::TryRecvError::Disconnected) => Err("the write stopped".to_owned()),
                Ok(done) => done,
            };
            let Some(m) = self.moving.take() else {
                return Ok(());
            };
            if self.right.get(&m.bsp) == Some(&m.from) {
                match done {
                    Ok(()) => self.right.insert(m.bsp, m.to),
                    Err(why) => {
                        self.right.remove(&m.bsp);
                        return Err((m.bsp, why));
                    }
                };
            }
        }
        let next = self.right.iter().find_map(|(b, from)| {
            let (to, state) = self.names.get(b)?;
            (from != to).then(|| (*b, from.clone(), to.clone(), *state))
        });
        if let Some((bsp, from, to, state)) = next.filter(|_| may_start) {
            let (tx, rx) = mpsc::channel();
            let (a, b) = (from.clone(), to.clone());
            std::thread::spawn(move || {
                let _ = tx.send(File::refile(&a, &b, &state).map_err(|e| e.to_string()));
            });
            self.moving = Some(Moving { bsp, from, to, rx });
        }
        Ok(())
    }
}
