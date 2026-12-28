//! The running map loaded again from the one the page's worker built of it
//! (docs/apps/web-runtime/web-forge.md, "The builds of a session"): the
//! page's half of Forge's **Rebuild map**, **Build AI ground** and **Test
//! waves**.
//!
//! The built map stays the page's file ([`offer`]). The reload is the one the
//! desktop's `map.reload` makes (`agent::sim::reload_onto`): the map cache
//! forgets the running map, and the game, started again with the same
//! options, reads the page's file in the place of its own
//! ([`crate::placed`]). Back in the main menu the game's own file returns, so
//! the next game on that map is the map as it is.

use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use ::agent::sim::{PreparedMapReload, ReservedMapReload, calls, reload_onto};
use background::Flow;
use game::forge_glue::reload::{self, Reloader, Ticket};
use game::layout_glue::ReadGm;
use game::{campaign_cache, map_slots};
use guest_layout::memory::GuestMemory;
use runtime::Runtime;
use vfs::{ReadAt, StreamFile};

type Reader = Weak<dyn ReadAt + Send + Sync>;

/// The page's files, by handle, while something here may read them.
static HELD: Mutex<Vec<(u32, Reader)>> = Mutex::new(Vec::new());
/// The map the last build made, until the reload takes it.
static OFFERED: Mutex<Option<StreamFile>> = Mutex::new(None);
/// The path the game knows the map in [`crate::placed`] by.
static SOURCE: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(of: &'static Mutex<T>) -> MutexGuard<'static, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page's file `handle` is the map a build made, for the reload after it.
pub fn offer(handle: u32, file: StreamFile) {
    lock(&HELD).push((handle, Arc::downgrade(&file.reader)));
    *lock(&OFFERED) = Some(file);
}

/// Whether anything still reads the page's file `handle`.
pub fn keeps(handle: u32) -> bool {
    let mut held = lock(&HELD);
    held.retain(|(_, reader)| reader.strong_count() > 0);
    held.iter().any(|(of, _)| *of == handle)
}

/// Forge reloads the running map this way in `runtime`'s game. Before the
/// feature plan.
pub fn install(runtime: &Arc<Runtime>) -> std::io::Result<()> {
    let game = Arc::downgrade(runtime);
    reload::install_host(Box::new(move |queue: calls::Shared| -> Box<dyn Reloader> { Box::new(Page { game, queue }) }));
    let game = Arc::downgrade(runtime);
    background::every("forge-copy", Duration::from_secs(1), move || give_back(&game))
}

/// In the main menu, the game's own map in its place again.
fn give_back(game: &Weak<Runtime>) -> Flow {
    let Some(game) = game.upgrade() else {
        return Flow::Stop;
    };
    let mut source = lock(&SOURCE);
    let Some(path) = source.as_deref() else {
        return Flow::Continue;
    };
    let mut memory = game.memory();
    // The slot's copy is of the page's file: the next start reads anew.
    let Ok(mut keys) = map_slots::round_keys(&*memory, path) else {
        return Flow::Continue;
    };
    if keys.retire(&mut *memory).is_ok() {
        crate::placed::clear();
        *source = None;
    }
    Flow::Continue
}

struct Page {
    game: Weak<Runtime>,
    queue: calls::Shared,
}

impl Reloader for Page {
    fn request(&mut self, m: &dyn GuestMemory, _file: &Path) -> Result<Box<dyn Ticket>, String> {
        let file = lock(&OFFERED).take().ok_or("The built map is gone.")?;
        let game = self.game.clone();
        let reload = reload_onto(&self.queue, m, game::agent_glue::session_view, |name| prepare(m, name, file, game))?;
        Ok(Box::new(reload))
    }
}

/// `file` checked against the running map `name`, and how it takes its place.
fn prepare(m: &dyn GuestMemory, name: &str, file: StreamFile, game: Weak<Runtime>) -> Result<PreparedMapReload, String> {
    let guest = ReadGm(m);
    let source = map_slots::current_source(&guest).ok_or("The running map's file is not known.")?;
    map_slots::can_refresh(&guest, &source)?;
    let at = map_slots::slot_file(&source).ok_or_else(|| format!("The running map is read from {source}, which cannot be replaced."))?;
    let checksum = check(&file, name, campaign_cache::multiplayer_capacity(&guest)?)?;
    Ok(PreparedMapReload::new(checksum, move || {
        let game = game.upgrade().ok_or("the game has ended")?;
        let mut keys;
        let retired;
        {
            let mut memory = game.memory();
            keys = map_slots::refresh_keys(&*memory, &source)?;
            retired = keys.retire(&mut *memory);
        }
        let game = Arc::downgrade(&game);
        let publish = move || {
            crate::placed::place(&at, file);
            *lock(&SOURCE) = Some(source);
            vfs::RawOverlay::global().clear();
        };
        let restore = move || match game.upgrade() {
            Some(game) => keys.restore(&mut *game.memory()),
            None => Ok(()),
        };
        Ok(ReservedMapReload::new(publish, restore).with_retirement(retired))
    }))
}

/// The header checksum of the map in `file`, which must be the multiplayer
/// map `name` and fit in `capacity` bytes.
fn check(file: &StreamFile, name: &str, capacity: u32) -> Result<u32, String> {
    if file.len() > u64::from(capacity) {
        return Err(format!("The built map is {} MB and the game holds {} MB.", file.len() >> 20, capacity >> 20));
    }
    let map = map::Map::from_region(BufReader::new(file.reader()), 0, file.len()).map_err(|e| format!("The built map does not read: {e}"))?;
    let header = map.header();
    if header.cache_type != map::CacheType::Multiplayer || !header.name.eq_ignore_ascii_case(name) {
        return Err(format!("The built map is {}, and {name} is running.", header.name));
    }
    Ok(header.checksum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_file_is_kept_while_something_reads_it() {
        let file = StreamFile::whole(Arc::new(vec![1u8, 2]));
        let reader = file.clone();
        offer(41, file);
        assert!(keeps(41) && !keeps(42));
        *lock(&OFFERED) = None;
        assert!(keeps(41));
        drop(reader);
        assert!(!keeps(41));
    }

    #[test]
    fn a_file_that_is_no_map_or_too_large_is_refused() {
        let file = StreamFile::whole(Arc::new(vec![0u8; 3 << 20]));
        assert_eq!(check(&file, "lockout", 2 << 20).unwrap_err(), "The built map is 3 MB and the game holds 2 MB.");
        assert!(check(&file, "lockout", 4 << 20).unwrap_err().starts_with("The built map does not read"));
    }
}
