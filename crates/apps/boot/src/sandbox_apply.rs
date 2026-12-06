//! `sandbox.apply`'s host part (docs/extensions/agent/agent-api-sandbox.md,
//! "Sandbox reload"; docs/games/h1/asset-store.md, "Settings"): the
//! running level, built for the sandbox in force on a worker, then its
//! cache slot retired at the tick boundary so the reload the agent queues
//! (retail's options queue, as `map.reload {}`) copies the level afresh
//! from the VFS, whose level backend serves the image just built.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use game::map_slots;

/// The [`agent::sim::LevelRefresh`] over the VFS's level builds and the
/// game's memory.
pub fn sandbox_refresh(
    builds: vfs::level_map::SharedBuilds,
    rt: Arc<runtime::Runtime>,
) -> agent::sim::LevelRefresh {
    Box::new(move |map, _scenario, cancelled: Arc<AtomicBool>| {
        let (index, source) = {
            let mem = rt.memory();
            let index = mem.u32(map_slots::CURRENT).map_err(|e| e.to_string())?;
            let source = map_slots::current_source(&*mem)
                .ok_or("the current cache slot has no known map source")?;
            map_slots::can_refresh(&*mem, &source)?;
            (index, source)
        };
        let sandbox = game::sandbox::get();
        let map = map.to_owned();
        let refused = |why: String| format!("{map} cannot load in sandbox {sandbox}: {why}");
        // A path the level backend does not serve as a level (a direct T:
        // or W: map) has nothing to build: the reload alone takes it.
        let job = match game::sandbox::level_of_slot(&source) {
            Some(level) => builds.build_job(&level, &sandbox).map_err(refused)?,
            None => None,
        };
        let (send, recv) = std::sync::mpsc::channel();
        let rt = Arc::clone(&rt);
        let (wanted, said) = (sandbox.clone(), refused(String::new()));
        std::thread::Builder::new()
            .name("sandbox-apply".into())
            .spawn(move || {
                let built = job.map_or(Ok(()), |job| job());
                let out = built
                    .map_err(|why| format!("{said}{why}"))
                    .map(|()| reload(rt, index, source, wanted));
                if !cancelled.load(Ordering::Acquire) {
                    let _ = send.send(out);
                }
            })
            .map_err(|e| format!("cannot start the level's build: {e}"))?;
        Ok((sandbox, recv))
    })
}

/// The binding: at the tick boundary the active slot and the sandbox must
/// be the ones the build was for; then every slot holding the level gives
/// up its key, which a refused transition puts back.
fn reload(
    rt: Arc<runtime::Runtime>,
    index: u32,
    source: String,
    sandbox: String,
) -> agent::sim::PreparedMapReload {
    agent::sim::PreparedMapReload::new(0, move || {
        if game::sandbox::get() != sandbox {
            return Err("the sandbox changed while the level was built; apply it again".into());
        }
        let (mut keys, retired) = {
            let mut mem = rt.memory();
            if mem.u32(map_slots::CURRENT).ok() != Some(index) {
                return Err("the active map cache slot changed".into());
            }
            let mut keys = map_slots::refresh_keys(&*mem, &source)?;
            let retired = keys.retire(&mut *mem);
            (keys, retired)
        };
        let runtime = Arc::downgrade(&rt);
        Ok(agent::sim::ReservedMapReload::new(
            || {},
            move || match runtime.upgrade() {
                Some(rt) => keys.restore(&mut *rt.memory()),
                None => Ok(()),
            },
        )
        .with_retirement(retired))
    })
}
