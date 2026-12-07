// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

#[cfg(feature = "desktop")]
use std::fs;
#[cfg(feature = "desktop")]
use std::io::Read;
#[cfg(feature = "desktop")]
use std::path::{Path, PathBuf};

#[cfg(feature = "desktop")]
use anyhow::Context;
use anyhow::{Result, bail};
#[cfg(feature = "desktop")]
use xiso::Xiso;
// The disc and output helpers h2-tools shares (crates/apps/cli-common).
#[cfg(feature = "desktop")]
use cli_common::{default_disc, is_disc, load_xbe, open_iso, repo_root, safe_out};

// mem-watch tags allocations, except under dhat, which needs the allocator.
#[cfg(not(feature = "dhat-heap"))]
#[global_allocator]
static ALLOCATOR: mem_watch::TaggedAllocator = mem_watch::TaggedAllocator;

use cmd_dev::agent_cmd;
mod sim_cmd;
use cmd_dev::sim_store_cmd;
use cmd_dev::film_cmd;
mod theater_cmd;
mod tools;
#[cfg(feature = "desktop")]
mod completion;
#[cfg(feature = "desktop")]
use cmd::bitmap;
#[cfg(feature = "desktop")]
mod render_census;
mod boot_cmd;
use cmd_dev::mem_cmd;
#[cfg(feature = "desktop")]
use cmd_drive::bots_nav;
#[cfg(feature = "desktop")]
use cmd_drive::bots_test_cmd;
#[cfg(feature = "desktop")]
use cmd_drive::coop_probe_cmd;
#[cfg(feature = "desktop")]
use cmd_drive::coop_test_cmd;
#[cfg(feature = "desktop")]
use cmd_dev::emit_cache;
#[cfg(feature = "desktop")]
use cmd_dev::emit_output;
#[cfg(feature = "desktop")]
mod pogo_cmd;
#[cfg(feature = "desktop")]
mod flood_pod_cmd;
#[cfg(all(unix, feature = "desktop"))]
use cmd_drive::follow;
#[cfg(all(unix, feature = "desktop"))]
use cmd_drive::watch;
#[cfg(feature = "desktop")]
mod fonts;
#[cfg(feature = "desktop")]
mod ghidra;
#[cfg(feature = "desktop")]
mod graph;
#[cfg(feature = "desktop")]
mod port;
#[cfg(feature = "desktop")]
use cmd_h1::h1_cmd;
#[cfg(feature = "desktop")]
use cmd_dev::parity;
#[cfg(feature = "desktop")]
use cmd_h1::h1_import;
#[cfg(feature = "desktop")]
use cmd_h1::h3_store_import;
use cmd_host::host_cmd;
#[cfg(all(unix, feature = "desktop"))]
#[cfg(feature = "desktop")]
use cmd_live::lighting;
use cmd::live_accounts;
#[cfg(feature = "desktop")]
use cmd_live::live_admin;
#[cfg(feature = "desktop")]
use cmd_live::live_art;
#[cfg(feature = "desktop")]
use cmd_live::live_cmd;
#[cfg(feature = "desktop")]
use cmd_live::live_halo1;
#[cfg(feature = "desktop")]
use cmd_live::live_mappack;
#[cfg(feature = "desktop")]
use cmd_live::live_mod_capture;
#[cfg(feature = "desktop")]
use cmd_live::live_mods;
#[cfg(feature = "desktop")]
use cmd_live::live_query;
#[cfg(feature = "desktop")]
use cmd_live::live_recovery;
#[cfg(feature = "desktop")]
use cmd_dev::lockstep_cmd;
#[cfg(feature = "desktop")]
use cmd_live::mappack_cmd;
#[cfg(feature = "desktop")]
mod maps;
#[cfg(feature = "desktop")]
mod firefight_kits;
#[cfg(feature = "desktop")]
mod import_cmd;
mod package_prepare;
#[cfg(feature = "desktop")]
use cmd_dev::store_prepare;
#[cfg(feature = "desktop")]
use cmd_host::server_map;
#[cfg(feature = "desktop")]
use cmd_dev::movies_cmd;
#[cfg(feature = "desktop")]
mod play_cloud;
#[cfg(feature = "desktop")]
mod lightmap_bake;
#[cfg(feature = "desktop")]
mod play_cmd;
#[cfg(feature = "desktop")]
mod play_rebake;
#[cfg(feature = "desktop")]
mod vr_cmd;
#[cfg(feature = "desktop")]
use cmd::play_session;
#[cfg(all(feature = "desktop", target_os = "macos"))]
mod mac_app;
#[cfg(feature = "desktop")]
mod play_live;
#[cfg(feature = "desktop")]
mod settings_cmd;
#[cfg(feature = "desktop")]
use cmd_live::forge_looks;
#[cfg(feature = "desktop")]
use cmd::tunnel;
#[cfg(feature = "desktop")]
mod ui;
#[cfg(feature = "desktop")]
use cmd::web_build;

#[cfg(not(feature = "desktop"))]
const USAGE: &str = "usage: h2 <command>

  serve <disc> --system-link --host-light
                          run a light host with the agent API
  host run --lease ID ... run a dedicated match for a Live lease
  host pack ...           run several leased matches in one container
  theater open URL                 Open the linked film page in the game
  theater play FILM --render-every 0
                          replay a host film headlessly
  film stat FILE          report a stats container's keyframes
  film stat --fields FILE...
                          report each action field's change rate and stored bytes
  mem postmortem [--pid N | FILE]  explain a recorded process memory increase
  sim <run|batch|compare> run or compare bot matches
  agent <call>            call a running game's agent API
  rules, variants, ...    the offline tools, run in h2-tools beside h2
                          (docs/apps/h2-tools/cli-tools.md)";

#[cfg(feature = "desktop")]
const USAGE: &str = "usage: h2 <command> [disc]

  complete [--tag-index FILE] [--repo DIR] -- WORD...  print shell completion candidates
  build <disc> [--arch TARGET]  lift, emit and compile the whole XBE (docs/runtime/boot.md)
  run <disc>              build if needed, then boot it natively on the kernel HLE
  play <disc>             build if needed, then play it in a window (docs/apps/app/app.md)
  vr [--level MAP] [--range]  VR play: play with the VR defaults, the headset route and the
                          motion recording saved on exit (docs/extensions/game/vr-head-look.md)
  mem postmortem [--pid N | FILE]  explain a recorded process memory increase
  server-map strip|verify ORIGINAL.map SERVER.map
  serve <disc>            run headless with the agent API; --system-link [--host-light]
                          (docs/extensions/agent/agent-api.md)
  theater play FILM       watch a film in its own window (docs/live/theater-state/theater.md)
  agent <call>            call a running game's agent API: status, count, query,
                          object, counters, wait, pause/step in a `-` script
  studio <call>           call h2-editor's agent API (the open window, or
                          `h2-editor --serve`): maps, tags, placements,
                          variants, playlists, UI screens (docs/apps/studio/agent-api/agent-api.md)
  lab <command>           run levels on another Mac over the LAN: replays, frame
                          stats, profiles (`h2 lab --help`, docs/apps/cli/lab.md)
  play --follow <disc>    play, rebuilding each new commit of master in the
                          background; F5 restarts into it (docs/apps/app/app.md)
  settings list|get|set   our settings (field of view, frame rate, ...) in
                          <data>/settings.toml (docs/formats/settings/settings-menu.md)
  sim run <match.toml>    a bot match without rendering, faster than real time,
                          ending in a JSON report (docs/live/sim-bench/sim.md)
  sim batch <batch.toml>  many matches in parallel, A/B tuning compared;
                          sim compare <dir> prints the comparison again
  lockstep <a> <b>        compare two H2_LOCKSTEP traces; exit 1 if they differ
                          (docs/extensions/game/high-framerate.md)
  film stat FILE          report a stats container's keyframes
  film stat --fields FILE...
                          report each action field's change rate and stored bytes
  coop-probe diff <a> <b> compare two H2_COOP_PROBE hash logs: first tick and pool
                          that differ (docs/live/coop/live-coop.md section 9)
  coop test [--auto]      co-op over Live on this Mac: a Live server, two
                          accounts that are friends, two game windows, one
                          log and a checklist (docs/live/coop/live-coop.md section 12)
  play <disc> --live      play signed in to Xbox Live at live.forbes.red (or
                          --live-server URL, or --live-local for a service in
                          the process; offline without one; docs/live/live.md)
  rules, variants, maps, tags, tag, firefight, map testbuild, testmap,
  forge build|check, package check|build, collision, superbounce, siege, hud, object,
  strings, effect, lights, shader, hs, extract-shaders
                          the offline map, tag and script tools: h2 runs
                          h2-tools beside it with the same words (`h2-tools
                          --help` lists them; docs/apps/h2-tools/cli-tools.md)
  maps install [--data DIR] [--disc disc.iso]
                          write the content offers for installed map packages
  info                    title, sections, libraries
  ls                      files on the disc
  pogo kit MAP [--out FILE]  add the pogo stick to a disc multiplayer map and
                          say what it took; pogo models [--out DIR] writes
                          the three looks as OBJ files (content/pogo/README.md)
  flood-pod kit MAP [--out FILE]  add Firefight's Flood pod to a disc
                          multiplayer map and say what it took; flood-pod
                          model [--out DIR] writes its mesh as an OBJ file
                          (content/flood-pod/README.md)
  forge looks [--disc <iso>] [--json]  the models a Forge monitor can look like
  bitmap <map> <tag>      decode a bitmap tag to PNG (--image N --out DIR --mips)
  bitmap --all <map>      bulk decode check of every bitmap in a map
  render-census <map|all> the content the native renderer refuses, per map and combined
                          (docs/engine/native-render/world/render-census.md)
  bots nav <map|all>      build the bots' nav mesh and walls into <data>/bots
                          (docs/live/bots/bots.md)
  bots test               Clankers in a Live custom game, unattended: a local
                          server, the menus pressed, a verdict (--count N, --map,
                          --keep, --timeout; docs/live/bots/bots.md, Testing)
  bots verdict <bots.log> print a bots test's verdict again
  lighting <map>          lighting/atmosphere summary; --bsp N; --page N --out DIR
  lighting split <map>    compare retail and reconstructed lamp-on/off lightmap pages
  lighting rays           time the light bake's GPU tracer; writes a dated note entry
  lighting measure [PATH] count baked bundles: populated texels, rectangles, sun share (read-only)
  lighting --all          validate disc lighting and print the per-BSP lighting census
                          (optional <map> for one map)
  sound <map> <tag>       export a snd! tag to WAV; --all <map> validates every sound
                          (options --out DIR, --disc <iso>)
  font <font> <text> --out <png>
                          render text with a /maps/fonts file; --all validates every font
                          (options --color RRGGBB[AA], --force, --disc <iso>)
  import [--disc DIR] [--list] [--yes]
                          show what disc/ holds and its state (new, stale, up to date)
                          in a full-screen picker, and import what is picked; --yes
                          imports everything stale, --list prints it (docs/apps/cli/import.md)
  import halo2 [iso] [--data DIR] [--no-mappack]
                          the Halo 2 tag extract (only what moved) and the Map Pack
  import halo1 [iso] [--ce DIR]... [--data DIR] [--disc H2ISO] [--force]
                          import the Halo 1 disc (default disc/halo1.iso) and Custom
                          Edition maps into the tag store: every asset once and each
                          level as a scenario; `h2 play` does it by itself when
                          halo1.iso is next to the disc (docs/games/h1/asset-store.md)
  import halo3 [iso] [--map NAME]... [--data DIR] [--force] [--dry-run]
                          import Halo 3's bitmaps and structure BSPs (default disc/halo3.iso,
                          map guardian) into the tag store under halo3 (docs/games/h3/import.md)
  parity <h1.iso> <data root> <case> <socket>   compare a running level with its Halo 1 source
  h1 info <iso|map> [map] Halo 1 map header, tag index and tag counts by group
  h1 tags <iso|map> [map] [--group G]
                          Halo 1 map's tags (docs/games/h1/assets/map-format.md)
  h1 bitmap <iso|map> [map] <tag> --out DIR [--mips]
                          Halo 1 bitmap's images as PNGs (docs/games/h1/assets/bitmaps.md)
  import-mappack <iso> [--data DIR]
                          install the Multiplayer Map Pack disc's maps into the
                          emulated hard disk (docs/formats/content/map-pack.md)
  package prepare [--disc ISO] [--data DIR] [--force] [--no-halo1] [--no-halo3] [--no-mappack]
                          run the packages' convert items (the Halo 1, Halo 3 and Map
                          Pack discs beside the game disc), as h2 play, run and serve do
                          before they boot (docs/apps/studio/studio-redesign.md)
  movies <iso> [--out DIR] [--ffmpeg PATH] [--force]
                          convert the Bink movies to MP4 with your own ffmpeg
                          (optional; exit 3 if ffmpeg is missing, 4 if unusable)
  ui <map> <screen tag>   print a wgit screen's widget tree (no localized text);
                          --all <map|all> validates every UI tag (option --disc <iso>)
  anim <map> <jmad tag>   animation graph summary; --anim NAME for one animation,
                          --json PATH to dump sampled transforms; --all validates the disc
  extract [disc] [out-dir] [--force]
                          copy every file off the disc (default disc/extracted)
  extract-xbe [disc] [out] [--force]
                          just default.xbe (default disc/default.xbe). With two
                          arguments it is <disc> <out>: the output comes LAST
  (Output is never written over an existing file without --force, and never
  over the disc being read, a .iso/.xiso or anything holding a disc image.)
  disasm <addr> [count]   decode instructions at a virtual address
  analyze [--functions <out.txt>] [--against <ghidra-functions.tsv>] [--explain <addr>]...
                          function discovery and coverage
  analyze --prune-report [--replaced <entries.txt>] [--libraries [--declared <entries.txt>]] [--why <addr>]...
                          TSV of what leaving the replaced entries out of the lift
                          would drop (docs/recompiler/emit/lift-pruning.md); drops nothing.
                          --libraries drops each library section whose entries
                          from kept code are all replaced or declared, and
                          lists the entries that keep the others
                          --why prints only the chain from <addr> back to the
                          root that keeps it, or what drops it
  fpstats [--root <addr>]...
                          floating-point and SIMD instruction mix, control-word
                          writes, compare idioms and x87 stack-depth walk;
                          --root adds starting points for its reachability split
  symbols [--list] [--no-xcheck] [--db <dir>]
                          identify statically linked XDK library functions
                          (needs scripts/setup-xbsymboldb.sh)
  ghidra export [--out <json>] [--xbe <default.xbe>] [--no-symbols] [--db <dir>]
                          everything the repo knows about the image as JSON for
                          Ghidra (default disc/ghidra/h2-knowledge.json;
                          docs/apps/cli/ghidra.md)
  ghidra build [--project <dir>] [--json <json>] [--gzf <file>] [--no-symbols] [--db <dir>] [--verbose]
                          import default.xbe into the Ghidra project if it lacks it,
                          analyse, apply the JSON and write disc/ghidra/h2.gzf
  graph build <xbe|iso> | callers|callees <fn> | path <a> <b> | reach <fn> | touches <region|addr>
        | regions | boundary <set> | vital | dead | clusters | core | cut <set>   [--json] [--direct] [--db <file>]
                          the image's call and global-data graph in SQLite, and
                          queries over it (docs/apps/cli/graph.md; `h2 graph` lists options)
  port plumb <cluster id> [--check] [--json] [--db <file>] [--ports <dir>]
                          rewrite a draft port's plumbing (calls across the cut, guest
                          calls, raw field access) into its one form and write the
                          cluster's registration rows (docs/apps/cli/port.md)
  lift [--stats] [--histogram] [--run-entry] [--dump <addr>]...
                          lower discovered functions to IR: coverage (--stats,
                          the default), mnemonic counts, one function's IR, or
                          interpret from the entry to the first kernel call
  emit [--out <dir>] [--abi-header <h2abi.h>] [--no-build] [--run-entry]
       [--arch host|all|arm64|x86_64|tvos|ios|windows|x86_64-linux] [--jobs N] [--no-emit-cache]
       [--allow-repo-output] [--passes <spec>]
                          generate C and compile the host's objects (default out:
                          $TMPDIR/h2gen); --arch all builds both architectures;
                          --run-entry runs the entry through the generated code
                          repository output requires --allow-repo-output
                          (objects: H2_OBJ_CACHE or <out>/obj; H2_OBJ_CACHE_MAX
                          caps it, default 4G, off keeps all, dropping least
                          recently used; H2_OPT, H2_DEBUG);
                          --passes picks the IR passes (default H2_PASSES, else
                          default): default, all (precise faults), none,
                          names, -name, comma-separated

  live serve [--db URL] [--listen ADDR] [--data DIR] [--id HOST] [--private]
             [--invite-only] [--tls-cert PEM --tls-key PEM | --insecure-http]
                          run the Xbox Live service (docs/live/live.md)
  live account create <gamertag> [--server URL] [--invite CODE]
  live account import <file> [--server URL]
  live account list [--server URL]
  live motd set <line>... [--header TEXT] | --file PATH
  live invite create [--days N]
  live assets extract [--disc PATH] [--out DIR]
                          decode the stats site's art from your disc
  live q <what> [--json|--jsonl]
                          query it: accounts, account, presence, games, game,
                          events [--follow], keys, verify, health
                          `h2 live --help` for details

  profile <scenario> [--out DIR] [--seconds S] [--timeline FILE] ...   (--features perf)
                          sample a benchmark scenario: guest-aware folded stacks,
                          top-N table, optional Chrome/Perfetto timeline (docs/tools/perf/profiling.md)
  bench [run|list|compare] [--out DIR] [--only PATTERN] ...   (--features perf)
                          repeatable benchmarks as JSON; compare flags regressions

[disc] is an .iso or a default.xbe. Without it, h2 uses $H2_DISC, then the
first .iso in the repo's disc/ folder.";

#[cfg(all(feature = "desktop", feature = "perf"))]
fn perf_cmd(cmd: &str, args: Vec<String>) -> Result<()> {
    let code = match cmd {
        "profile" => perf_cli::profile(args)?,
        _ => perf_cli::bench(args)?,
    };
    std::process::exit(code);
}

#[cfg(all(feature = "desktop", not(feature = "perf")))]
fn perf_cmd(cmd: &str, _: Vec<String>) -> Result<()> {
    bail!(
        "h2 {cmd} needs the perf feature: cargo run --release -p cli --features perf -- {cmd} ..."
    )
}

// Heap profiling (docs/tools/perf/profiling.md, "Heap profile"): every allocation
// goes through dhat, which writes dhat-heap.json when `main` returns.
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

fn main() -> Result<()> {
    // The zero of the launch's step times (`launch:` line, load.timeline's
    // boot load).
    timeline::launch::begin();
    // The tag definitions, before any command reads one.
    boot::install_tag_definitions();
    // The game's map bases for `h2 live mod-capture`, which reaches them
    // without depending on the game.
    #[cfg(feature = "desktop")]
    let _ = live_mod_capture::MAP_BASES.set(live_mod_capture::MapBases {
        map_pack_file: boot::map_bases::map_pack_file,
        gate: boot::map_bases::gate,
    });
    let mut args = std::env::args().skip(1);
    let command = args.next();
    if matches!(command.as_deref(), Some("-h" | "--help")) {
        println!("{USAGE}");
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    if command.as_deref() == Some("complete") {
        return completion::run(&args.collect::<Vec<_>>());
    }
    // Before anything logs: H2_LOG, the ring `log.read` reads, H2_LOG_JSON.
    logging::init();
    #[cfg(feature = "dhat-heap")]
    let _heap = dhat::Profiler::new_heap();
    // Before any command builds, stamps or analyses the image.
    boot::register_image_entries();
    // Live presence says which build this is (docs/extensions/game/game-options.md 3).
    #[cfg(feature = "desktop")]
    boot::live_glue::set_build(app::BuildInfo::baked().sha);
    #[cfg(all(feature = "desktop", target_os = "macos"))]
    if command.as_deref().is_none_or(|s| s.starts_with("-psn_"))
        && let Some(resources) = mac_app::resources(&std::env::current_exe()?)
    {
        return mac_app::play(&resources);
    }
    let Some(cmd) = command else {
        bail!("{USAGE}")
    };
    let rest: Vec<String> = args.collect();
    // The offline map, tag and script tools run in h2-tools (tools.rs).
    if tools::forwards(&cmd, &rest) {
        return tools::run(cmd, rest);
    }
    let args = rest.into_iter();
    match cmd.as_str() {
        "mem" => mem_cmd::run(&args.collect::<Vec<_>>()),
        "serve" => boot_cmd::run(&cmd, args.collect()),
        "sim" => sim_cmd::run(args.collect()),
        "host" => host_cmd::run(args.collect()),
        "theater" => theater_cmd::run(args.collect()),
        "film" => film_cmd::run(args.collect()),
                "agent" => agent_cmd::run(args.collect()),
        #[cfg(feature = "desktop")]
        _ => desktop_command(cmd, args),
        #[cfg(not(feature = "desktop"))]
        _ => bail!("{USAGE}"),
    }
}

#[cfg(feature = "desktop")]
fn desktop_command(cmd: String, mut args: impl Iterator<Item = String>) -> Result<()> {
    if cmd == "lighting" {
        let args: Vec<String> = args.collect();
        // A bake reads the maps as the game serves them: this binary boots
        // the game to its files first (lightmap_bake.rs).
        if args.first().is_some_and(|a| a == "lightmaps") {
            return lightmap_bake::run(args[1..].to_vec());
        }
        return lighting::run(args);
    }
    if cmd == "server-map" {
        return server_map::run(args.collect());
    }
    // The other `maps` commands run in h2-tools (tools::forwards).
    if cmd == "pogo" {
        return pogo_cmd::run(args.collect());
    }
    if cmd == "flood-pod" {
        return flood_pod_cmd::run(args.collect());
    }
    if cmd == "maps" {
        return maps::install(&args.skip(1).collect::<Vec<_>>());
    }
    if cmd == "font" {
        return fonts::run(args.collect());
    }
    if cmd == "ghidra" {
        return ghidra::run(args.collect());
    }
    if cmd == "graph" {
        return graph::run(args.collect());
    }
    if cmd == "port" {
        return port::run(args.collect());
    }
    if cmd == "movies" {
        std::process::exit(movies_cmd::run(args.collect()));
    }
    if cmd == "import" {
        let args: Vec<String> = args.collect();
        let r = match args.first().map(String::as_str) {
            Some("halo2") => import_cmd::run_halo2(&args[1..]),
            Some("halo1" | "halo3") => h1_cmd::run_import(args.clone()),
            _ => import_cmd::run(args.clone()),
        };
        refresh_store_levels(&args);
        return r;
    }
    if cmd == "parity" {
        return parity::run(args.collect());
    }
    if cmd == "h1" {
        return h1_cmd::run(args.collect());
    }
    if cmd == "import-mappack" {
        return mappack_cmd::run(args.collect());
    }
    // The other `package` commands run in h2-tools (tools::forwards).
    if cmd == "package" {
        return package_prepare::run(args.skip(1).collect());
    }
    if cmd == "bots" {
        let args: Vec<String> = args.collect();
        if matches!(args.first().map(String::as_str), Some("test" | "verdict")) {
            return bots_test_cmd::run(args);
        }
        return bots_nav::run(args);
    }
    if cmd == "play" {
        return play_cmd::run(args.collect());
    }
    #[cfg(feature = "desktop")]
    if cmd == "vr" {
        return vr_cmd::run(args.collect());
    }
    if cmd == "settings" {
        return settings_cmd::run(args.collect());
    }
    if cmd == "live" {
        return live_cmd::run(args.collect());
    }
    if cmd == "lockstep" {
        std::process::exit(lockstep_cmd::run(args.collect())?);
    }
    if cmd == "coop" {
        return coop_test_cmd::run(args.collect());
    }
    if cmd == "coop-probe" {
        std::process::exit(coop_probe_cmd::run(args.collect())?);
    }
    if cmd == "studio" {
        return studio_proto::cli::run("h2 studio", args.collect());
    }
    // `forge build|check` run in h2-tools (tools::forwards).
    if cmd == "forge" {
        return forge_looks::run(args.skip(1).collect());
    }
    if matches!(cmd.as_str(), "build" | "run") {
        return boot_cmd::run(&cmd, args.collect());
    }
    if cmd == "bitmap" {
        return bitmap::run(args.collect());
    }
    if cmd == "render-census" {
        return render_census::run(args.collect());
    }
    if cmd == "ui" {
        return ui::run(args.collect());
    }
    if cmd == "profile" || cmd == "bench" {
        return perf_cmd(&cmd, args.collect());
    }
    let mut positional = Vec::new();
    let mut functions_out = None;
    let mut against = None;
    let mut explain = Vec::new();
    let mut prune_report = false;
    let mut replaced = None;
    let mut libraries = false;
    let mut declared = None;
    let mut why = Vec::new();
    let mut list = false;
    let mut no_xcheck = false;
    let mut db_dir = None;
    let mut force = false;
    let mut lift_opts = LiftOpts::default();
    let mut roots = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--functions" => {
                functions_out = Some(PathBuf::from(
                    args.next().context("--functions needs a path")?,
                ))
            }
            "--explain" => explain.push(args.next().context("--explain needs an address")?),
            "--prune-report" => prune_report = true,
            "--replaced" => {
                replaced = Some(PathBuf::from(
                    args.next().context("--replaced needs a path")?,
                ))
            }
            "--libraries" => libraries = true,
            "--declared" => {
                declared = Some(PathBuf::from(
                    args.next().context("--declared needs a path")?,
                ))
            }
            "--why" => why.push(args.next().context("--why needs an address")?),
            "--against" => {
                against = Some(PathBuf::from(
                    args.next().context("--against needs a path")?,
                ))
            }
            "--list" => list = true,
            "--force" => force = true,
            "--no-xcheck" => no_xcheck = true,
            "--root" => roots.push(args.next().context("--root needs an address")?),
            "--db" => db_dir = Some(PathBuf::from(args.next().context("--db needs a path")?)),
            "--stats" => lift_opts.stats = true,
            "--histogram" => lift_opts.histogram = true,
            "--run-entry" => lift_opts.run_entry = true,
            "--out" => {
                lift_opts.out = Some(PathBuf::from(args.next().context("--out needs a path")?))
            }
            "--abi-header" => {
                lift_opts.abi_header = Some(PathBuf::from(
                    args.next().context("--abi-header needs a path")?,
                ))
            }
            "--no-build" => lift_opts.no_build = true,
            "--arch" => {
                lift_opts.arch = Some(
                    args.next()
                        .context("--arch needs a target")?,
                )
            }
            "--jobs" => {
                let n: usize = args
                    .next()
                    .context("--jobs needs a positive count")?
                    .parse()
                    .context("--jobs needs a positive count")?;
                if n == 0 {
                    bail!("--jobs needs a positive count");
                }
                lift_opts.jobs = Some(n);
            }
            "--no-emit-cache" => lift_opts.no_emit_cache = true,
            "--allow-repo-output" => lift_opts.allow_repo_output = true,
            "--passes" => lift_opts.passes = Some(args.next().context("--passes needs a spec")?),
            "--dump" => lift_opts
                .dump
                .push(args.next().context("--dump needs an address")?),
            "-h" | "--help" => bail!("{USAGE}"),
            _ => positional.push(PathBuf::from(a)),
        }
    }
    // Commands take at most this many arguments of their own; one more in
    // front of them is the disc.
    let own = match cmd.as_str() {
        "extract" | "extract-xbe" => 1,
        "disasm" => 2,
        _ => 0,
    };
    let disc = if positional.len() > own {
        let p = positional.remove(0);
        if !is_disc(&p) {
            bail!("{} is not an .iso or .xbe file\n\n{USAGE}", p.display());
        }
        p
    } else {
        default_disc()?
    };
    match (cmd.as_str(), positional.as_slice()) {
        ("info", []) => info(&disc),
        ("ls", []) => ls(&disc),
        ("extract", [out]) => extract(&disc, out, force),
        ("extract", []) => extract(&disc, &repo_root().join("disc/extracted"), force),
        ("extract-xbe", [out]) => extract_xbe(&disc, out, force),
        ("extract-xbe", []) => extract_xbe(&disc, &repo_root().join("disc/default.xbe"), force),
        ("analyze", []) if prune_report => {
            run_prune_report(&disc, replaced.as_deref(), libraries.then_some(declared.as_deref()), &why)
        }
        ("analyze", []) => run_analyze(&disc, functions_out, against, &explain, force),
        ("fpstats", []) => run_fpstats(&disc, &roots),
        ("symbols", []) => run_symbols(&disc, list, !no_xcheck, db_dir),
        ("lift", []) => run_lift(&disc, &lift_opts),
        ("emit", []) => run_emit(&disc, &lift_opts),
        ("disasm", [addr]) => disasm(&disc, addr, None),
        ("disasm", [addr, n]) => disasm(&disc, addr, Some(n)),
        _ => bail!("{USAGE}"),
    }
}

#[cfg(feature = "desktop")]
fn info(path: &Path) -> Result<()> {
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let c = &x.certificate;
    println!("title      {} ({:08X})", c.title_name, c.title_id);
    println!(
        "build      {:?}, cert version {}, regions {:#x}",
        x.kind, c.version, c.game_regions
    );
    println!(
        "base       {:#010x}, image size {:#x}",
        x.base, x.size_of_image
    );
    println!("entry      {:#010x}", x.entry);
    println!(
        "thunks     {:#010x} ({} kernel imports)",
        x.kernel_thunk,
        x.kernel_imports()?.len()
    );
    println!("\nsections");
    for s in &x.sections {
        let kind = if analyze::is_code_section(s) {
            "code"
        } else {
            "data"
        };
        println!(
            "  {:<10} {:#010x} {:>9} {} {kind}",
            s.name, s.va, s.vsize, s.flags
        );
    }
    println!("\nlibraries");
    for l in &x.libraries {
        println!("  {:<8} {}.{}.{}", l.name, l.major, l.minor, l.build);
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn ls(path: &Path) -> Result<()> {
    let mut iso = open_iso(path)?;
    for e in iso.entries()? {
        if e.is_dir {
            println!("{:>12}  {}/", "", e.path);
        } else {
            println!("{:>12}  {}", e.size, e.path);
        }
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn extract(path: &Path, out: &Path, force: bool) -> Result<()> {
    let mut iso = open_iso(path)?;
    extract_to(&mut iso, path, out, force)
}

#[cfg(feature = "desktop")]
fn extract_to<R: Read + std::io::Seek>(
    iso: &mut Xiso<R>,
    path: &Path,
    out: &Path,
    force: bool,
) -> Result<()> {
    let entries = iso.entries()?;
    if out.is_file() {
        bail!(
            "{} is a file, not an output directory (is the argument order <disc> <out-dir>?)",
            out.display()
        );
    }
    let dir = safe_out::OutDir::new(out, force)?.protecting(path);
    for e in &entries {
        // Paths come from the disc: refuse anything that could escape `out`.
        let rel = e.path.trim_start_matches('/');
        if rel
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.contains('\\'))
        {
            bail!("refusing unsafe path on disc: {:?}", e.path);
        }
        let comps: Vec<String> = rel.split('/').map(str::to_string).collect();
        if e.is_dir {
            dir.create_dir(&comps)
                .with_context(|| format!("creating {}", e.path))?;
            continue;
        }
        // Streams straight into the guarded temp file; published only when whole.
        dir.write_with(&comps, |f| {
            iso.copy_to(e, f)
                .map(drop)
                .map_err(|x| std::io::Error::other(x.to_string()))
        })
        .with_context(|| format!("writing {}", e.path))?;
    }
    println!("extracted {} entries to {}", entries.len(), out.display());
    Ok(())
}

/// Write one file through the guarded [`safe_out::OutDir`]: no overwrite
/// without `force`, never the disc being read, never a disc image.
#[cfg(feature = "desktop")]
fn write_guarded(dest: &Path, source: &Path, force: bool, bytes: &[u8]) -> Result<()> {
    safe_out::guard_target(dest, Some(source))?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .with_context(|| format!("{} is not a file path", dest.display()))?
        .to_string();
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    safe_out::OutDir::new(parent, force)?
        .protecting(source)
        .write(&[name], bytes)
        .map_err(|e| anyhow::anyhow!("{e}"))
        .with_context(|| format!("writing {}", dest.display()))?;
    Ok(())
}

#[cfg(feature = "desktop")]
fn disasm(disc: &Path, addr: &Path, count: Option<&PathBuf>) -> Result<()> {
    let parse = |p: &Path| -> Result<u32> {
        let s = p.to_string_lossy();
        u32::from_str_radix(s.trim_start_matches("0x"), 16).with_context(|| format!("bad hex: {s}"))
    };
    let va = parse(addr)?;
    let n: usize = count
        .map(|c| c.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(20);
    let data = load_xbe(disc)?;
    let x = xbe::Xbe::parse(&data)?;
    let s = x
        .section_containing(va)
        .with_context(|| format!("{va:#x} is not in any section"))?;
    let avail = (s.va + s.raw_size.min(s.vsize)).saturating_sub(va) as usize;
    let bytes = x.bytes_at(va, avail)?;
    for line in graph::brief::disasm_lines(bytes, va, n, &|_: &iced_x86::Instruction| None) {
        println!("{line}");
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn extract_xbe(disc: &Path, out: &Path, force: bool) -> Result<()> {
    // Check before doing any work, so a swapped argument costs nothing.
    safe_out::guard_target(out, Some(disc))?;
    let data = load_xbe(disc)?;
    write_guarded(out, disc, force, &data)?;
    println!("wrote {} ({} bytes)", out.display(), data.len());
    Ok(())
}

#[cfg(feature = "desktop")]
fn run_symbols(path: &Path, list: bool, xcheck: bool, db_dir: Option<PathBuf>) -> Result<()> {
    use std::collections::BTreeSet;
    use symbols::Kind;
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let dir = db_dir.unwrap_or_else(|| symbols::default_db_dir(&repo_root()));
    let r = symbols::identify(&x, &dir)?;
    let starts: Option<BTreeSet<u32>> = if xcheck {
        Some(analyze::analyze(&x)?.functions.keys().copied().collect())
    } else {
        None
    };

    println!("linked libraries");
    for l in &x.libraries {
        println!("  {:<10} {}.{}.{}", l.name, l.major, l.minor, l.build);
    }
    if !r.unscanned_libraries.is_empty() {
        println!(
            "  (no signature database for: {})",
            r.unscanned_libraries.join(", ")
        );
    }
    println!("\nlibrary     found  candidates  ltcg  ambiguous  on-start  off-start");
    let mut total = 0;
    for (lib, (n, amb, ltcg)) in &r.counts() {
        let (mut on, mut off) = (0, 0);
        if let Some(st) = &starts {
            for m in r
                .matches
                .iter()
                .filter(|m| m.library == *lib && m.kind == Kind::Function)
            {
                if st.contains(&m.va) {
                    on += 1
                } else {
                    off += 1
                }
            }
        }
        let cand = r.candidate_symbols.get(lib).copied().unwrap_or(0);
        let (a, b) = if starts.is_some() {
            (on.to_string(), off.to_string())
        } else {
            ("-".into(), "-".into())
        };
        println!("{lib:<10} {n:>6} {cand:>11} {ltcg:>5} {amb:>10} {a:>9} {b:>10}");
        total += n;
    }
    println!("{:<10} {total:>6}", "total");
    if let Some(st) = &starts {
        let uniq: BTreeSet<u32> = r
            .matches
            .iter()
            .filter(|m| m.kind == Kind::Function)
            .map(|m| m.va)
            .collect();
        let on = uniq.iter().filter(|v| st.contains(v)).count();
        let shared = r
            .matches
            .iter()
            .filter(|m| m.shared)
            .map(|m| m.va)
            .collect::<BTreeSet<_>>()
            .len();
        println!(
            "{shared} addresses carry more than one name (weak signatures from different library flavours)"
        );
        println!(
            "\n{} distinct addresses identified: {} are `h2 analyze` function starts, {} are not",
            uniq.len(),
            on,
            uniq.len() - on
        );
    }
    println!(
        "{} signature tasks never ran (they reference a symbol that was not found); {} table entries named a missing signature, {} loose matches dropped",
        r.unresolved_tasks, r.missing_sigs, r.dropped_ambiguous
    );
    if list {
        println!("\nunresolved references (tasks waiting on each):");
        for (n, c) in &r.missing_refs {
            println!("  {n} {c}");
        }
        println!();
        for m in &r.matches {
            let flag = starts.as_ref().map_or("", |s| {
                if s.contains(&m.va) {
                    ""
                } else {
                    " [not a function start]"
                }
            });
            println!(
                "{:#010x} {:<9} {:<5} {}{}{}{}{}",
                m.va,
                m.library,
                m.xdk_version,
                m.name,
                if m.ltcg { " (ltcg)" } else { "" },
                if m.ambiguous { " (ambiguous)" } else { "" },
                if m.shared { " (shared)" } else { "" },
                flag
            );
        }
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn run_fpstats(path: &Path, roots: &[String]) -> Result<()> {
    let roots = roots
        .iter()
        .map(|r| {
            u32::from_str_radix(r.trim_start_matches("0x"), 16)
                .with_context(|| format!("bad hex: {r}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let a = analyze::analyze(&x)?;
    print!("{}", analyze::fpstats::fpstats(&x, &a, &roots)?);
    Ok(())
}

/// `h2 analyze --prune-report`: slice 1 of docs/recompiler/emit/lift-pruning.md.
/// The replaced list is hand-given until the plan names its replaced points.
#[cfg(feature = "desktop")]
fn run_prune_report(
    path: &Path,
    replaced: Option<&Path>,
    libraries: Option<Option<&Path>>,
    why: &[String],
) -> Result<()> {
    let why = why.iter().map(|s| parse_hex(s)).collect::<Result<Vec<_>>>()?;
    let read_list = |file: Option<&Path>| -> Result<std::collections::BTreeMap<u32, String>> {
        match file {
            Some(file) => {
                let text = fs::read_to_string(file)
                    .with_context(|| format!("reading {}", file.display()))?;
                analyze::prune::parse_replaced(&text)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))
            }
            None => Ok(Default::default()),
        }
    };
    let replaced = read_list(replaced)?;
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let a = analyze::analyze(&x)?;
    let graph = analyze::prune::Graph::build(&x, &a);
    let mut audit = None;
    let keep = match libraries {
        Some(declared) => {
            let declared = read_list(declared)?;
            let cut = analyze::prune::keep_libraries(
                &graph,
                &replaced.keys().copied().collect(),
                &declared.keys().copied().collect(),
                &Default::default(),
                emit::pruned::COLD,
                &analyze::prune::libraries(&x),
            );
            audit = Some(cut.audit);
            cut.keep
        }
        None => analyze::prune::keep_in(
            &graph,
            &replaced.keys().copied().collect(),
            &Default::default(),
        ),
    };
    if !why.is_empty() {
        for va in why {
            print!("{}", analyze::prune::why(&graph, &keep, va));
        }
        return Ok(());
    }
    print!(
        "{}",
        analyze::prune::report(&graph, &keep, &replaced, emit::SHARD_SHIFT)
    );
    if let Some(audit) = audit {
        print!("{}", analyze::prune::report_libraries(&audit));
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn run_analyze(
    path: &Path,
    functions_out: Option<PathBuf>,
    against: Option<PathBuf>,
    explain: &[String],
    force: bool,
) -> Result<()> {
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let a = analyze::analyze(&x)?;
    if !explain.is_empty() {
        // Per byte: ? unknown, I instruction start, i instruction body, d data.
        for e in explain {
            let va = u32::from_str_radix(e.trim_start_matches("0x"), 16)
                .with_context(|| format!("bad hex: {e}"))?;
            for row in 0..4u32 {
                let start = va.wrapping_sub(16) + row * 16;
                let mut line = format!("{start:#010x} ");
                let mut owners = std::collections::BTreeSet::new();
                for v in start..start + 16 {
                    let (c, o) = a.claim(v).unwrap_or((' ', None));
                    line.push(if v == va { '[' } else { ' ' });
                    line.push(c);
                    owners.extend(o);
                }
                let owners: Vec<String> = owners
                    .iter()
                    .map(|o| {
                        format!(
                            "{o:#x}{}",
                            a.functions
                                .get(o)
                                .map_or(String::new(), |f| format!("({:?})", f.source))
                        )
                    })
                    .collect();
                println!("{line}  {}", owners.join(" "));
            }
            if let Some(f) = a.functions.get(&va) {
                println!(
                    "  function start, found by {:?}, returns: {}",
                    f.source, f.returns
                );
            }
            if a.labels.contains(&va) {
                println!("  label (address-taken code inside a function)");
            }
            println!();
        }
        return Ok(());
    }
    print!("{a}");
    if let Some(out) = functions_out {
        let mut s = String::new();
        for f in a.functions.values() {
            s.push_str(&format!(
                "{:#010x} {:<10} {:?}\n",
                f.start, f.section, f.source
            ));
        }
        write_guarded(&out, path, force, s.as_bytes())?;
        println!("wrote {} functions to {}", a.functions.len(), out.display());
    }
    if let Some(tsv) = against {
        let text =
            fs::read_to_string(&tsv).with_context(|| format!("reading {}", tsv.display()))?;
        let theirs = analyze::compare::parse_ghidra_tsv(&text);
        println!(
            "\ncompared with {} ({} functions)",
            tsv.display(),
            theirs.len()
        );
        print!("{}", analyze::compare::compare(&a, &theirs));
    }
    Ok(())
}

#[cfg(feature = "desktop")]
#[derive(Default)]
struct LiftOpts {
    stats: bool,
    histogram: bool,
    run_entry: bool,
    dump: Vec<String>,
    out: Option<PathBuf>,
    abi_header: Option<PathBuf>,
    no_build: bool,
    arch: Option<String>,
    jobs: Option<usize>,
    no_emit_cache: bool,
    allow_repo_output: bool,
    passes: Option<String>,
}

#[cfg(feature = "desktop")]
fn parse_hex(s: &str) -> Result<u32> {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).with_context(|| format!("bad hex: {s}"))
}

#[cfg(feature = "desktop")]
fn run_lift(path: &Path, opts: &LiftOpts) -> Result<()> {
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let a = analyze::analyze(&x)?;
    let lifter = lift::Lifter::new(&a, &x)?;
    for d in &opts.dump {
        let va = parse_hex(d)?;
        let f = lifter
            .lift(va)
            .with_context(|| format!("no discovered function at {va:#x}"))?;
        print!("{f}");
    }
    if opts.histogram {
        let h = lifter.histogram();
        let total: usize = h.iter().map(|(_, n)| n).sum();
        println!("{total} distinct instructions, {} mnemonics", h.len());
        let mut running = 0;
        for (m, n) in &h {
            running += n;
            println!(
                "{m:<16} {n:>8} {:>6.2}% {:>6.2}%",
                100.0 * *n as f64 / total as f64,
                100.0 * running as f64 / total as f64
            );
        }
    }
    if opts.run_entry {
        let run =
            lift::harness::run_to_kernel(&x, &lifter, 1_000_000).map_err(anyhow::Error::msg)?;
        println!(
            "{} steps, {} distinct instructions: {:x?}",
            run.steps, run.executed, run.stop
        );
        let regs = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];
        for (n, v) in regs.iter().zip(run.cpu.gpr) {
            println!("  {n} = {v:#010x}");
        }
        println!(
            "  eflags = {:#010x} (defined {:#x})",
            run.cpu.eflags, run.cpu.flags_valid
        );
        let esp = run.cpu.gpr[4];
        for i in 0..11 {
            let v = run.mem.read_u32(esp + 4 * i).unwrap_or(0);
            println!(
                "  [esp+{:#04x}] = {v:#010x}{}",
                4 * i,
                if i == 0 { "  (return address)" } else { "" }
            );
        }
    }
    if opts.stats || (!opts.histogram && !opts.run_entry && opts.dump.is_empty()) {
        print!("{}", lifter.stats());
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn run_emit(path: &Path, opts: &LiftOpts) -> Result<()> {
    use std::time::Instant;
    let arches = emit::compile::architectures(opts.arch.as_deref())?;
    if opts.run_entry && !opts.no_build && !arches.contains(&emit::compile::Arch::host()) {
        bail!("--run-entry requires the host architecture (use --arch host or all)");
    }
    let total = Instant::now();
    let out = opts
        .out
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("h2gen"));
    // Validate both locations before even creating the output lock file.
    let out = emit_output::location(&out, opts.allow_repo_output)?;
    let object_cache =
        emit_output::location(&emit::compile::obj_dir(&out), opts.allow_repo_output)?;
    let _transaction = emit_output::OutputLock::acquire(&out)?;
    emit_output::reject_symlinks(&object_cache)?;
    let data = load_xbe(path)?;
    let x = xbe::Xbe::parse(&data)?;
    let src = out.join("src");
    let passes = match &opts.passes {
        Some(spec) => emit::opt::Passes::parse(spec).map_err(anyhow::Error::msg)?,
        None => emit::opt::Passes::from_env().map_err(anyhow::Error::msg)?,
    };
    let t = Instant::now();
    let codegen = emit::Codegen::from_env().map_err(anyhow::Error::msg)?;
    // The passes and code generation choices change the C, so they are part
    // of the key.
    let cache_key = emit_cache::key(
        &data,
        &std::env::current_exe()?,
        &emit_cache::settings(&passes, codegen),
    )?;
    // Tracing is explicitly requested analysis work, even on a cache hit.
    let reuse = !opts.no_emit_cache
        && std::env::var_os("H2_TRACE").is_none()
        && emit_cache::valid(&out, &cache_key);
    println!(
        "emit cache: {:.3}s, {}",
        t.elapsed().as_secs_f64(),
        if reuse { "hit" } else { "miss" }
    );
    if !reuse {
        emit_cache::invalidate(&out)?;
        let t = Instant::now();
        let (a, _) = boot::analyze_cached(&x, None)?;
        println!("analyze: {:.3}s", t.elapsed().as_secs_f64());
        let t = Instant::now();
        // What the lift leaves out (docs/recompiler/emit/lift-pruning.md).
        let prune = boot::prune::plan(&x, &a)?;
        let owners = emit::plan_image(&a, &x, passes, prune.as_ref().map(|p| &p.keep))?;
        println!(
            "lift + plan: {:.3}s ({passes:?})",
            t.elapsed().as_secs_f64()
        );
        let table = prune.as_ref().map(|p| p.table(&x, &a, &owners));
        if let (Some(p), Some(table)) = (&prune, &table) {
            println!("{}", p.summary(table));
        }
        let t = Instant::now();
        let w = emit::write_module_with(&owners, &src, codegen)?;
        emit::pruned::write_c(&src, table.as_ref())?;
        println!(
            "emit: {:.3}s, {} owners, {} files ({} rewritten), {:.1} MB of C, {} entries, {} resumes, {} branch/fall-through/case exits into other entries, {} loop back-edges",
            t.elapsed().as_secs_f64(),
            w.owners,
            w.files.len(),
            w.written,
            w.bytes as f64 / 1e6,
            w.entries,
            w.resumes,
            w.entry_exits,
            w.back_edges
        );
        let o = w.opt;
        println!(
            "passes: {} of {} flag writes dead, {} lazy, {} pure statements removed",
            o.dead_flags, o.flag_writes, o.lazy_flags, o.dead_stmts
        );
        let t = Instant::now();
        emit_cache::record(&out, &cache_key)?;
        println!("emit cache record: {:.3}s", t.elapsed().as_secs_f64());
    }
    if opts.no_build {
        println!("total: {:.3}s", total.elapsed().as_secs_f64());
        return Ok(());
    }
    if let Some(header) = opts.abi_header.clone().or_else(|| std::env::var_os("H2ABI_HEADER").map(PathBuf::from)) {
        emit::compile::install_header(&src, &header)?;
    } else {
        boot::install_abi_header(&src)?;
    }
    let jobs = opts.jobs.unwrap_or_else(emit::compile::default_jobs);
    // An object directory of this output's own (no `H2_OBJ_CACHE`) is nobody
    // else's cache: only the objects this build links stay. A shared cache
    // keeps its LRU cap, since other outputs and worktrees read it.
    let cache_max = if std::env::var_os("H2_OBJ_CACHE").is_none_or(|v| v.is_empty()) {
        Some(0)
    } else {
        emit::compile::obj_cache_max()?
    };
    let mut host = None;
    let mut built = std::collections::HashSet::new();
    let compiler = emit::compile::compiler()?;
    for arch in arches {
        let b = emit::compile::build_in(&src, &out, &object_cache, arch, jobs, &compiler)?;
        println!(
            "{:<7} {} compiled, {} cached, {:.3}s clang, {:.3}s cache ({jobs} jobs); objects {:.1} MB",
            arch.name(),
            b.compiled,
            b.reused,
            b.compile_secs,
            b.cache_secs,
            b.object_bytes as f64 / 1e6
        );
        built.extend(b.cache_objects.iter().cloned());
        if arch == emit::compile::Arch::host() {
            host = Some(b);
        }
    }
    if let Some(max) = cache_max {
        let dir = &object_cache;
        let p = emit::compile::prune_obj_cache(dir, max, &built)?;
        println!(
            "object cache {}: removed {} ({:.1} MB), {:.1} MB kept (cap {:.1} MB)",
            dir.display(),
            p.removed,
            p.freed as f64 / 1e6,
            p.kept as f64 / 1e6,
            max as f64 / 1e6
        );
    }
    if opts.run_entry {
        let b = host.context("no host build")?;
        let dylib = out.join("libh2gen-host").with_extension(std::env::consts::DLL_EXTENSION);
        let t = Instant::now();
        emit::compile::host_dylib(&b, &src, &[("bridge.c", emit::host::BRIDGE)], &dylib)?;
        println!("host bridge + link: {:.3}s", t.elapsed().as_secs_f64());
        let (cpu, transfer, ctx) = emit_run_entry(&x, &dylib)?;
        println!("{transfer:x?}");
        for (n, v) in ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"]
            .iter()
            .zip(cpu.gpr)
        {
            println!("  {n} = {v:#010x}");
        }
        println!(
            "  eflags = {:#010x} (defined {:#x}), events {:?}",
            cpu.eflags, cpu.eflags_defined, ctx.events
        );
    }
    println!("total: {:.3}s", total.elapsed().as_secs_f64());
    Ok(())
}

/// Run the image's entry through a generated host dylib, with the same
/// initial state as the interpreter harness.
#[cfg(feature = "desktop")]
fn emit_run_entry(
    x: &xbe::Xbe,
    dylib: &Path,
) -> Result<(emit::host::CpuAbi, emit::host::TransferAbi, emit::host::Ctx)> {
    let (mut cpu, mut ctx) = emit::host::entry_state(x).map_err(anyhow::Error::msg)?;
    // SAFETY: the dylib was just built from this crate's output.
    let g = unsafe { emit::host::Generated::load(dylib) }.map_err(anyhow::Error::msg)?;
    let start = emit::host::TransferAbi::new(emit::host::JUMP, emit::host::ENTRY, x.entry);
    let (t, _) = g.run(&mut cpu, &mut ctx, start, 1_000_000);
    Ok((cpu, t, ctx))
}

#[cfg(all(feature = "desktop", test))]
mod tests {
    use super::*;

    /// Read + Seek over an image that records its largest single read.
    struct Spy {
        inner: std::io::Cursor<Vec<u8>>,
        max_read: std::rc::Rc<std::cell::Cell<usize>>,
    }
    impl Read for Spy {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.max_read.set(self.max_read.get().max(buf.len()));
            self.inner.read(buf)
        }
    }
    impl std::io::Seek for Spy {
        fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(to)
        }
    }

    fn dirent(left: u16, right: u16, sector: u32, size: u32, attr: u8, name: &str) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(left.to_le_bytes());
        v.extend(right.to_le_bytes());
        v.extend(sector.to_le_bytes());
        v.extend(size.to_le_bytes());
        v.push(attr);
        v.push(name.len() as u8);
        v.extend(name.as_bytes());
        while v.len() % 4 != 0 {
            v.push(0xFF);
        }
        v
    }

    const BIG: usize = 1 << 20;

    /// A tiny XISO: `/big` (1 MiB patterned file) and an empty directory `/empty`.
    fn tiny_xiso() -> Vec<u8> {
        let mut img = vec![0u8; 40 * 2048 + BIG];
        img[0x10000..0x10014].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        img[0x10014..0x10018].copy_from_slice(&33u32.to_le_bytes());
        img[0x10018..0x1001C].copy_from_slice(&2048u32.to_le_bytes());
        let big = dirent(0, 5, 40, BIG as u32, 0, "big");
        assert_eq!(big.len(), 20);
        let empty = dirent(0, 0, 34, 0, 0x10, "empty");
        let mut root = [big, empty].concat();
        root.resize(2048, 0xFF);
        img[33 * 2048..34 * 2048].copy_from_slice(&root);
        for (i, b) in img[40 * 2048..].iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        img
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-main-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn extract_streams_files_and_creates_empty_directories() {
        let d = scratch("extract");
        let max_read = std::rc::Rc::new(std::cell::Cell::new(0));
        let spy = Spy {
            inner: std::io::Cursor::new(tiny_xiso()),
            max_read: max_read.clone(),
        };
        let mut iso = Xiso::open(spy).unwrap();
        let out = d.join("out");
        extract_to(&mut iso, &d.join("disc.xiso"), &out, false).unwrap();
        // Empty directories are created.
        assert!(out.join("empty").is_dir());
        // File contents are right...
        let got = fs::read(out.join("big")).unwrap();
        assert_eq!(got.len(), BIG);
        assert!(got.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
        // ...and arrived in small reads, never as one whole-file buffer.
        assert!(
            max_read.get() <= 64 << 10,
            "largest read was {} bytes",
            max_read.get()
        );
        // Re-extracting over existing files needs --force.
        assert!(extract_to(&mut iso, &d.join("disc.xiso"), &out, false).is_err());
        extract_to(&mut iso, &d.join("disc.xiso"), &out, true).unwrap();
        fs::remove_dir_all(d).unwrap();
    }
}

/// After `h2 import halo1|halo3` (which writes level manifests, refused
/// levels or not): the levels step of `h2 import`'s Finishing, so the next
/// launch serves the imported levels (docs/apps/cli/import.md, "Finishing").
fn refresh_store_levels(args: &[String]) {
    if !matches!(args.first().map(String::as_str), Some("halo1" | "halo3")) {
        return;
    }
    let data = args
        .windows(2)
        .find(|w| w[0] == "--data")
        .map_or_else(content::store::default_data_root, |w| std::path::PathBuf::from(&w[1]));
    match boot::finish_stamp::refresh_levels(&data, boot::store_status::build_levels_index) {
        Ok(n) => eprintln!("import: store levels index rebuilt ({n} tags)"),
        Err(e) => eprintln!("import: store levels index not rebuilt: {e}; run `h2 import`"),
    }
}
