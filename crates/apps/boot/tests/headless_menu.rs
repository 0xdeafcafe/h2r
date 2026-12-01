//! A run with no renderer (`h2 run`) boots to the main menu and stays
//! there: the menus' lists are left out with no host
//! (`render_bridge::native_hud::menu_list`), so no bitmap widget's guest
//! draw reaches the D3D screen quad `0x00052040` and its
//! `D3D_MakeRequestedSpace` gap, which stopped the run as the main menu
//! loaded.
//!
//! Needs the disc and a fast-tier module built from it, so it is ignored
//! by default. The module defaults to the one `h2 run --tier fast` builds:
//!
//! ```sh
//! H2_TIER=fast target/release/h2 build disc/halo2.iso --tier fast
//! cargo xtask test -p boot --disc -E 'test(headless_menu)'
//! ```
//!
//! `H2_BOOT_DYLIB` names another module.

use std::path::PathBuf;

/// Presents to run: the main menu is up by 480 (`examples/menu_cpu.rs`);
/// the gap stopped the run at the menu's first bitmap widget.
const PRESENTS: u64 = 600;

#[test]
#[ignore = "needs $H2_DISC and a fast-tier module ($H2_BOOT_DYLIB or $TMPDIR/h2boot/fast)"]
fn a_headless_run_stays_on_the_main_menu() {
    let dylib = std::env::var_os("H2_BOOT_DYLIB")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("h2boot").join("fast").join(boot::DYLIB));
    let Some(disc) = std::env::var_os("H2_DISC").map(PathBuf::from) else {
        eprintln!("skipping: set H2_DISC");
        return;
    };
    assert!(dylib.exists(), "no module at {}: build it with `h2 build --tier fast`", dylib.display());
    // The headless boot has named gaps of its own (no fonts for the cache
    // progress); this test is about the D3D gap, which panics whatever
    // H2_GAPS says. SAFETY: set before any thread starts.
    unsafe { std::env::set_var("H2_GAPS", "log") };
    let image = std::env::var_os("H2_XBE").map_or_else(|| disc.clone(), PathBuf::from);
    let xbe = boot::read_xbe(&image).unwrap();
    let data = std::env::temp_dir().join(format!("boot-headless-menu-{}", std::process::id()));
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
    let host = boot::Host {
        trace_limit: Some(16),
        between_slices: Some(Box::new(|_| boot::presents::presents() < PRESENTS)),
        ..boot::Host::default()
    };
    let r = boot::run_hosted(&xbe, &dylib, &opts, host);
    let _ = std::fs::remove_dir_all(&data);
    let r = r.unwrap();
    assert_eq!(r.outcome, "HostStop");
    assert!(boot::presents::presents() >= PRESENTS);
}
