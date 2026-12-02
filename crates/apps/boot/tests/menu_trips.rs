//! The runner's trips on the main menu (docs/runtime/runner-trips.md): a
//! headless run boots to the menu, keeps the trip targets over the next
//! presents, and writes the counts and the busiest targets, named by their
//! overrides, to `$TMPDIR/h2-menu-trips.txt`.
//!
//! Needs the disc. The module is `$H2_BOOT_DYLIB`, else the one `h2 run`
//! uses under `$TMPDIR/h2boot` for `H2_TIER` (clang's unless it says
//! `fast`), built first when it is missing or stale:
//!
//! ```sh
//! H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj H2_DISC=disc/halo2.iso cargo xtask test -p boot --disc -E 'test(menu_trips)'
//! ```

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The menu is up by 480 presents (`headless_menu`); the census is kept
/// from there to `END`.
const START: u64 = 480;
const END: u64 = 600;

#[derive(Default)]
struct Seen {
    at_start: Option<runtime::trips::Counts>,
    report: String,
}

#[test]
#[ignore = "needs $H2_DISC"]
fn menu_trips_disc() {
    let Some(disc) = std::env::var_os("H2_DISC").map(PathBuf::from) else {
        eprintln!("skipping: set H2_DISC");
        return;
    };
    // SAFETY: set before any thread starts.
    unsafe { std::env::set_var("H2_GAPS", "log") };
    let image = std::env::var_os("H2_XBE").map_or_else(|| disc.clone(), PathBuf::from);
    let xbe = boot::read_xbe(&image).unwrap();
    // The module `h2 run` uses for `H2_TIER` (clang's by default, the fast
    // tier's for `fast`), built here when it is missing or from another
    // image or generator.
    let dylib = match std::env::var_os("H2_BOOT_DYLIB") {
        Some(p) => PathBuf::from(p),
        None => {
            let out = std::env::temp_dir().join("h2boot");
            boot::register_image_entries();
            let choice = recomp::tier::Choice::from_env().unwrap();
            let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
            let plan = recomp::tier::prepare(&xbe, &disc, &out, choice, jobs, false).unwrap();
            eprintln!("menu_trips: {} module {}", plan.tier.name(), plan.dylib.display());
            plan.dylib
        }
    };
    assert!(dylib.exists(), "no module at {}", dylib.display());
    let data = std::env::temp_dir().join(format!("boot-menu-trips-{}", std::process::id()));
    let opts = boot::RunOpts {
        disc,
        data_root: data.clone(),
        max_slices: 10_000_000,
        xapi: true,
        transfers_per_slice: 50_000_000,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        movies: boot::movies_glue::Movies::Off,
    };
    let seen = Arc::new(Mutex::new(Seen::default()));
    let hook = Arc::clone(&seen);
    let host = boot::Host {
        trace_limit: Some(16),
        between_slices: Some(Box::new(move |k| {
            let presents = boot::presents::presents();
            let Some(rt) = k.runtime_handle() else { return true };
            let mut seen = hook.lock().unwrap();
            if presents >= START && seen.at_start.is_none() {
                rt.record_trip_targets(true);
                seen.at_start = Some(rt.trips());
            }
            if presents < END {
                return true;
            }
            let before = seen.at_start.unwrap_or_default();
            let now = rt.trips();
            let mut out = format!("trips over presents {START}..{presents}\n");
            for (i, name) in runtime::trips::NAMES.iter().enumerate() {
                let _ = writeln!(out, "{name:>10} {}", now[i] - before[i]);
            }
            out.push_str("\ncount trip target name\n");
            for (trip, target, n) in rt.trip_targets(60) {
                let name = rt.read_dispatch(|d| d.override_name(target).map(str::to_owned));
                let _ = writeln!(out, "{n} {} {target:#010x} {}", trip.name(), name.unwrap_or_default());
            }
            seen.report = out;
            false
        })),
        ..boot::Host::default()
    };
    let r = boot::run_hosted(&xbe, &dylib, &opts, host);
    let _ = std::fs::remove_dir_all(&data);
    let r = r.unwrap();
    assert_eq!(r.outcome, "HostStop");
    let report = std::mem::take(&mut seen.lock().unwrap().report);
    assert!(!report.is_empty(), "the run ended before {END} presents");
    let out = std::env::temp_dir().join("h2-menu-trips.txt");
    std::fs::write(&out, &report).unwrap();
    eprintln!("{report}");
}
