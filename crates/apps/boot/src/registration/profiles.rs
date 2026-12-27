//! The registry boot hands the plan, per profile, built with no game
//! running: the plan tests' cases (`registration::tests`) and the lift's
//! replaced list ([`replaced_entries`], docs/recompiler/emit/lift-pruning.md). Each
//! step mirrors `run_hosted_with_live`; a registration that fails here
//! panics, as the same boot would refuse it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hooks::points::Point;

use super::{AgentSource, CoreInputs, LateInputs, register_core_film, register_late_for_profile};
use crate::lockstep_glue;

/// The function entries in `entries` whose guest bodies no boot profile
/// runs, so the lift may leave them out (docs/recompiler/emit/lift-pruning.md, "The
/// replaced list"): [`hooks::Plan::replaced`] in the windowed game, Theater
/// playback and the headless host, each with default switches. One image
/// serves all three, so an entry kept in any of them is kept.
pub fn replaced_entries(entries: &BTreeSet<u32>) -> BTreeMap<u32, &'static Point> {
    hooks::replaced_in_every(&profile_plans(), entries)
}

/// Addresses where a direct generated call could bypass a hook or a guest
/// replacement in the windowed game, Theater playback or the headless host.
pub fn hooked_entries() -> BTreeSet<u32> {
    profile_plans()
        .iter()
        .flat_map(|plan| plan.chains.keys().chain(plan.replaced_at.keys()).copied())
        .collect()
}

/// Declared replacement candidates with each entry's replacing feature,
/// and the guest functions the on features' Rust calls in any profile.
/// The builder filters candidates against discovered function entries.
/// These are the inputs boot registers for the build
/// (`recomp::register_lift_replaced`, docs/recompiler/emit/lift-pruning.md).
pub fn lift_replaced() -> emit::pruned::Replaced {
    lift_replaced_of(&profile_plans())
}

/// [`lift_replaced`] from plans already built.
fn lift_replaced_of(plans: &[hooks::Plan]) -> emit::pruned::Replaced {
    let candidates = plans
        .iter()
        .flat_map(|p| p.chains.keys().chain(p.replaced_at.keys()).copied())
        .collect();
    let feature = |addr: u32| {
        plans
            .iter()
            .find_map(|p| {
                let hooked = p.chains.get(&addr).and_then(|chain| chain.implement.as_ref()).map(|h| h.feature);
                hooked.or_else(|| p.replaced_at.get(&addr).map(|&(_, f)| f))
            })
            .unwrap_or("?")
    };
    let mut entries: BTreeMap<_, _> = hooks::replaced_in_every(plans, &candidates)
        .into_iter()
        .map(|(entry, p)| {
            let root = emit::pruned::Root { entry, point: p.name.to_owned(), feature: feature(entry).to_owned() };
            (entry, root)
        })
        .collect();
    // Audio overrides also cover individual entries in retained libraries.
    // XNet's link query lives in .text, outside the XNET section. Boot
    // installs the same override for network, offline and film playback.
    let (individual, declared): (BTreeMap<_, _>, _) = host_answers().into_iter().partition(|(_, root)| {
        root.feature == "host:dsound" || (root.feature == "host:live" && root.entry == XNET_LINK_STATUS)
    });
    entries.extend(individual);
    use crate::{constant_getters as getters, deleting, exception_callbacks as eh, static_initializers as statics};
    use crate::{static_lifetime as crt, table_outputs as outputs};

    let mut add = |entry, point: &str, feature: &str| {
        let root = emit::pruned::Root { entry, point: point.into(), feature: feature.into() };
        assert!(entries.insert(entry, root).is_none(), "duplicate table callback {entry:#x}");
    };
    statics::entries().chain(statics::DIRECT_SOUND).for_each(|a| add(a, statics::NAME, statics::FEATURE));
    getters::ENTRIES.iter().copied().for_each(|a| add(a, getters::NAME, getters::FEATURE));
    eh::entries().for_each(|a| add(a, eh::NAME, eh::FEATURE));
    eh::cleanups::entries().for_each(|a| add(a, eh::cleanups::NAME, eh::cleanups::FEATURE));
    crt::entries().for_each(|a| add(a, crt::NAME, crt::FEATURE));
    outputs::ENTRIES.iter().copied().for_each(|a| add(a, outputs::NAME, outputs::FEATURE));
    deleting::entries().for_each(|a| add(a, deleting::NAME, deleting::FEATURE));
    for family in crate::CALLBACK_FAMILIES.iter() {
        for &entry in &family.entries {
            add(entry, family.name, family.feature);
        }
    }

    let mut calls = profile_calls(plans);
    // A native callback may itself be the target of another family.
    // Resolve these edges only after every entry has been registered.
    let mut retain = |target| {
        if !entries.contains_key(&target) {
            calls.insert(target);
        }
    };
    eh::targets().for_each(&mut retain);
    eh::cleanups::targets().for_each(&mut retain);
    crt::targets().for_each(&mut retain);
    deleting::targets().for_each(&mut retain);
    for family in crate::CALLBACK_FAMILIES.iter() {
        family.targets.iter().copied().for_each(&mut retain);
    }
    emit::pruned::Replaced { entries, calls, declared, gap_audit: Some(RETAIL_GAPS) }
}

pub(super) fn profile_calls(plans: &[hooks::Plan]) -> BTreeSet<u32> {
    // A resume keeps the function it lies in, even when its caller is replaced.
    let resumes = plans.iter().flat_map(|p| p.chains.values()).flat_map(|c| c.hooks()).flat_map(|h| {
        let (resume, generated) = h.continuation_sites();
        resume.iter().chain(generated).copied().collect::<Vec<_>>()
    });
    plans.iter().flat_map(|p| p.calls_guest.keys().copied()).chain(resumes)
        .chain([dsound::xwma::INPUT_CALLBACK, XHV_DPC]).collect()
}

// voice::hle::register resolves this original before installing its wrapper.
// The voice crate is optional on hosts without local devices.
const XHV_DPC: u32 = 0x0033_2f4c;

pub(super) const XNET_LINK_STATUS: u32 = 0x0036_c47d;

// Retail only. The transform drivers at 355708/3559f8 call the four
// kernels 35fba0/360710/3612c0/361e30 directly. Their only computed
// transfers use the four short-transform tables at 465298..4652d8.
// Neither those tables nor any other image pointer names these four
// unused variants or their four nested gap discoveries. See the audio
// keep-set test in prune_check.rs and lift-pruning.md, "Cold ranges".
const RETAIL_GAPS: emit::pruned::GapAudit = emit::pruned::GapAudit {
    image: 0x9c29_1757_4228_0993,
    entries: &[
        0x0036_29e0,
        0x0036_3450, 0x0036_3fde, 0x0036_403e,
        0x0036_4070,
        0x0036_4ae0, 0x0036_566e, 0x0036_56ce,
        // Alternate copy, fill, bit reversal, arithmetic and transform
        // kernels with no outside entry. Keep the padded FFTs referenced
        // by the short-transform tables and the shared tail at 366465.
        0x0035_c290, 0x0035_c4eb, 0x0035_c8f1, 0x0035_ca5e, 0x0035_cbc0, 0x0035_cccb,
        0x0035_eb50, 0x0035_edd0, 0x0035_f0d0, 0x0035_f170, 0x0035_f240, 0x0035_f320,
        0x0035_f480, 0x0035_f6d0, 0x0035_f990, 0x0036_5790, 0x0036_6230, 0x0036_667e,
        0x0036_6c12, 0x0036_6c83, 0x0036_6d3e, 0x0036_6eb4, 0x0036_6f4d, 0x0036_6f9d,
        0x0036_ae9b, 0x0036_ba60, 0x0036_bcb0, 0x0036_bfa0, 0x0036_c360,
        // Alignment inside a function. The short jump skips the entire
        // 9 or 12 byte fill, including the suffix found by the gap scan.
        0x0003_6dee, 0x0004_2b6e, 0x0005_894e, 0x0006_9bce, 0x0007_826e, 0x0007_b1ae,
        0x0008_166e, 0x0008_170e, 0x0008_429e, 0x0009_a7fe, 0x0009_e2ce, 0x000b_ed0e,
        0x000d_6d9e, 0x000d_89ce, 0x000f_611b, 0x000f_ba2b, 0x0011_3a6e, 0x0014_121e,
        0x0014_ef8e, 0x0015_859e, 0x0015_8ece, 0x0015_ed1b, 0x0016_23ae, 0x0017_026b,
        0x0017_b98e, 0x0017_bc8e, 0x0018_4c5e, 0x0018_576e, 0x0018_57be, 0x0019_8b7e,
        0x001b_483e, 0x001c_612e, 0x001d_3f7e, 0x001e_53fe, 0x001e_f56e, 0x001f_294e,
        0x001f_39fb, 0x0020_0bae, 0x0020_741e, 0x0020_f7ce, 0x0021_2c9e, 0x0022_2ece,
        0x0022_7e0b, 0x0022_cb3e, 0x0023_b59e, 0x0024_2f2e, 0x0024_58ae, 0x0024_5ace,
        0x0026_ff0e, 0x0027_084e, 0x0027_683e, 0x0027_6a6e, 0x0029_3e3e, 0x002b_df3e,
        0x002c_1fee, 0x002c_ed9e, 0x002d_7e2e, 0x002d_89ee, 0x002e_42ee, 0x002e_59ce,
        0x002f_a64e, 0x0030_a82b, 0x0031_875e, 0x0031_87fe, 0x0034_9f0e, 0x0034_a47e,
        0x0034_af2e, 0x003f_6a6e, 0x003f_911e, 0x003f_ec4e,
        // SIMD loop padding after unconditional branches. The jump skips
        // MOV EDI,EDI or ADD EAX,0. Neither is a callable entry.
        0x0035_bbeb, 0x0035_be5b, 0x0035_bf0e, 0x0035_bf9b, 0x0035_c056, 0x0035_c0eb,
        0x0035_c1c3, 0x0035_c21b, 0x0035_c2fb, 0x0035_c32b, 0x0035_c426, 0x0035_c77b,
        0x0035_c826, 0x0035_c8b3, 0x0035_c96e, 0x0035_ca03, 0x0035_cade, 0x0035_caeb,
        0x0035_cb43, 0x0035_cc2b, 0x0035_cc5b, 0x0035_cd56, 0x0036_11de, 0x0036_28fe,
        0x0036_585e, 0x0036_5c7b, 0x0036_b2be, 0x0036_b6fe, 0x0036_bddb, 0x0036_c19b,
        // Fill after RET, before a separate retained function entry.
        0x0035_53df, 0x0035_c53b, 0x0035_cec2, 0x0035_d032, 0x0035_e992, 0x0036_5c1b,
        0x0036_6dfb,
    ],
};

/// The three retail audits in declaration order. The image tests restore
/// each group separately to check the exact bodies it excludes.
#[cfg(test)]
pub(super) fn gap_groups(entries: &[u32]) -> (&[u32], &[u32], &[u32]) {
    let (transforms, rest) = entries.split_at(8);
    let (variants, alignment) = rest.split_at(29);
    assert_eq!(alignment.len(), 107);
    (transforms, variants, alignment)
}

/// One hook (or tick or render row) of the boot plans, with where the
/// feature's code declared it: what `h2 zword export` writes as a guest
/// address's Rust owner (docs/apps/cli/zword.md).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HookRow {
    pub addr: u32,
    pub point: &'static str,
    pub feature: &'static str,
    pub label: &'static str,
    /// `observe_before`, `before`, `implement`, `after`, `observe_after`;
    /// `tick_` and the kind for a tick row; `render_row`;
    /// `replaces_guest_at` for a function replaced with no hook.
    pub kind: String,
    /// The hook is marked `replaces_guest`.
    pub replaces_guest: bool,
    /// `crates/...rs:line` of the builder call, when the plan records one.
    pub source: Option<String>,
    /// The boot profiles whose plan holds it: `window`, `playback`, `host`.
    pub profiles: Vec<&'static str>,
}

/// What the three boot plans say about the guest, built once.
pub struct PlanFacts {
    pub hooks: Vec<HookRow>,
    /// The points the plans' chains name, by address.
    pub points: Vec<&'static Point>,
    pub replaced: emit::pruned::Replaced,
    /// The guest callees each feature declares, as (feature, address)
    /// (`Plan::calls_by_feature`), merged across profiles.
    pub feature_calls: Vec<(String, u32)>,
    /// (caller, callee) pairs of the tick table ([`tick_edges`]).
    pub tick_edges: Vec<(u32, u32)>,
}

/// The guest edges the engine's tick table makes: the game tick calls each
/// row's entry and the envelope's, and a `World` row's body calls the guest
/// functions it declares (`Callee`). The graph (`h2 graph`) adds these as
/// `declared` edges, so a path from the tick reaches a row's callees.
pub fn tick_edges() -> Vec<(u32, u32)> {
    use engine::sim_tick::{ENVELOPE_TABLE, SYSTEMS};
    let tick = hooks::points::GAME_TICK.base;
    let mut out = BTreeSet::new();
    for row in SYSTEMS.iter().chain(ENVELOPE_TABLE) {
        if row.entry != tick {
            out.insert((tick, row.entry));
        }
        for c in row.callees() {
            // A dynamic callee (entry 0, a type slot) has no fixed address.
            if c.entry != row.entry && c.entry != 0 {
                out.insert((row.entry, c.entry));
            }
        }
    }
    out.into_iter().collect()
}

/// `file:line` of a builder call, relative to the repository.
fn declared_at(loc: &std::panic::Location<'_>) -> String {
    let file = loc.file().replace('\\', "/");
    let file = file.find("crates/").map_or(file.as_str(), |i| &file[i..]);
    format!("{file}:{}", loc.line())
}

/// The hooks, tick rows, render rows and replaced-with-no-hook functions of
/// the windowed game's, Theater playback's and the headless host's plans
/// (default switches), merged across profiles, and the lift's replaced list.
pub fn plan_facts() -> PlanFacts {
    let plans = profile_plans();
    let names = ["window", "playback", "host"];
    let mut merged: BTreeMap<(u32, &'static str, &'static str, String, bool, Option<String>), (&'static str, BTreeSet<&'static str>)> =
        BTreeMap::new();
    let mut points: BTreeMap<(u32, &'static str), &'static Point> = BTreeMap::new();
    for (plan, profile) in plans.iter().zip(names) {
        let mut add = |addr: u32,
                       point: &'static Point,
                       feature: &'static str,
                       label: &'static str,
                       kind: String,
                       replaces: bool,
                       source: Option<String>| {
            points.insert((point.base, point.name), point);
            merged
                .entry((addr, feature, label, kind, replaces, source))
                .or_insert((point.name, BTreeSet::new()))
                .1
                .insert(profile);
        };
        for chain in plan.chains.values() {
            for h in chain.hooks() {
                add(
                    chain.addr,
                    chain.point,
                    h.feature,
                    h.label,
                    h.kind().as_str().to_owned(),
                    h.replaces_guest(),
                    Some(declared_at(h.source)),
                );
            }
        }
        for row in &plan.tick_rows {
            add(
                hooks::points::GAME_TICK.base,
                &hooks::points::GAME_TICK,
                row.feature,
                row.label,
                format!("tick_{}", row.run.kind().as_str()),
                false,
                Some(declared_at(row.source)),
            );
        }
        for row in &plan.render_rows {
            add(
                hooks::points::RENDER_GAME_VIEWS.base,
                &hooks::points::RENDER_GAME_VIEWS,
                row.feature,
                row.label,
                "render_row".to_owned(),
                false,
                Some(declared_at(row.source)),
            );
        }
        for (&addr, &(point, feature)) in &plan.replaced_at {
            add(addr, point, feature, "", "replaces_guest_at".to_owned(), true, None);
        }
    }
    let hooks = merged
        .into_iter()
        .map(|((addr, feature, label, kind, replaces_guest, source), (point, profiles))| HookRow {
            addr,
            point,
            feature,
            label,
            kind,
            replaces_guest,
            source,
            profiles: profiles.into_iter().collect(),
        })
        .collect();
    let feature_calls: BTreeSet<(String, u32)> =
        plans.iter().flat_map(|p| p.calls_by_feature.iter().map(|&(f, a)| (f.to_owned(), a))).collect();
    PlanFacts {
        hooks,
        points: points.into_values().collect(),
        replaced: lift_replaced_of(&plans),
        feature_calls: feature_calls.into_iter().collect(),
        tick_edges: tick_edges(),
    }
}

/// Words of data that equal a library function's address and are no
/// pointer: a number in a table, text, or an exception scope table's handler
/// of code that goes with the library. Nothing enters these addresses, so a
/// library whose only remaining entries are these is dropped whole; one
/// reached anyway stops with `Event::Pruned`, naming it
/// (docs/recompiler/emit/lift-pruning.md, "Library cuts"). Each says where the word is.
const LIBRARY_DATA_WORDS: &[(u32, &str)] = &[
    // Bink: the filter and handler of a `__try` scope table in `.rdata`
    // (`0x43bf30`) that the Bink function around them sets up; and a number in
    // a table of 24-bit values at `0x43de04`.
    (0x003e_ab06, "Bink SEH filter (scope table 0x43bf30)"),
    (0x003e_ab0c, "Bink SEH handler (scope table 0x43bf30)"),
    (0x003e_cb00, "number in the .rdata table at 0x43de04"),
    // D3D8: numbers in `.rdata`: a table of 24-bit values (`0x43cf44`), the
    // pixel-format sizes `0x400000` (the words at `0x413ab4`, `0x414064` and
    // four more are `{ size, name }` rows), and a field of a struct beside
    // strings (`0x4456dc`).
    (0x003f_c930, "number in the .rdata table at 0x43cf44"),
    (0x0040_0000, "4 MB size in the .rdata rows at 0x413ab4"),
    (0x0040_0380, "number in the .rdata struct at 0x4456dc"),
    // XPP: numbers in the `.rdata` tables at `0x43df0c` and `0x43cca8`, UTF-16
    // text at `0x416f88` (`"JA"`), and the immediate `0x40c400`, a value the
    // debug print `0x216c70` is given from `0x148c9d`.
    (0x0040_a3dd, "number in the .rdata table at 0x43df0c"),
    (0x0040_c8b2, "number in the .rdata table at 0x43cca8"),
    (0x0040_ff8c, "UTF-16 text at 0x416f88"),
    (0x0040_c3f7, "value 0x40c400 passed to the debug print 0x216c70"),
];

/// Library entries the host answers in every boot, by the override of the
/// layer that owns them: the Bink API ([`bink_hle`]), the D3D entries
/// (`render_bridge::guest_entries`) and the XAPI input, memory unit and
/// device-type statics ([`xapi`]), DirectSound and WMA ([`dsound`]), the XHV
/// FFTs ([`engine::voice_transform`]), Live and [`LIBRARY_DATA_WORDS`]. Boot refuses a switch
/// that leaves one without its override ([`check_host_answers`]).
pub fn host_answers() -> BTreeMap<u32, emit::pruned::Root> {
    use bink_hle::addr::*;
    let mut out = BTreeMap::new();
    let mut add = |entry: u32, point: &str, who: &str| {
        out.entry(entry).or_insert_with(|| emit::pruned::Root {
            entry,
            point: point.to_owned(),
            feature: format!("{}{who}", emit::pruned::HOST_PREFIX),
        });
    };
    for (entry, point) in [
        (BINK_SET_SOUND_SYSTEM, "BinkSetSoundSystem"),
        (BINK_OPEN, "BinkOpen"),
        (BINK_WAIT, "BinkWait"),
        (BINK_SET_MIX_BINS, "BinkSetMixBins"),
        (BINK_SET_MIX_BIN_VOLUMES, "BinkSetMixBinVolumes"),
        (BINK_SET_MEMORY, "BinkSetMemory"),
        (BINK_COPY_TO_BUFFER, "BinkCopyToBuffer"),
        (BINK_DO_FRAME, "BinkDoFrame"),
        (BINK_NEXT_FRAME, "BinkNextFrame"),
        (BINK_CLOSE, "BinkClose"),
        // Only BinkSetSoundSystem's argument; the HLE never calls it back.
        (BINK_OPEN_DIRECT_SOUND, "Bink DirectSound opener (BinkSetSoundSystem's callback)"),
    ] {
        add(entry, point, "bink");
    }
    for &(entry, point, _) in render_bridge::guest_entries::ENTRIES {
        add(entry, point, "d3d");
    }
    for e in dsound::overrides::ENTRIES.iter().chain(dsound::register::XMO_ENTRIES) {
        add(e.va, e.name, "dsound");
    }
    for (entry, point, _) in dsound::xwma::ENTRIES {
        add(entry, point, "dsound");
    }
    for kernel in engine::voice_transform::KERNELS {
        add(kernel.entry, kernel.name, "dsound");
    }
    for o in xapi::register::OVERRIDES {
        add(o.addr, o.name, "xapi");
    }
    for &(entry, point) in xapi::register::STATICS {
        add(entry, point, "xapi");
    }
    for &(entry, point) in LIBRARY_DATA_WORDS {
        add(entry, point, "data");
    }
    // XOnline and XNet: the Live boundary's overrides and library answers
    // (every boot installs them, over a disabled `Hle` with Live off:
    // `live_glue::install_offline`) and their library-table, `XON_RD` and
    // coincident data words (`declared`).
    for e in live_hle::entries::ENTRIES {
        add(e.va, e.name, "live");
    }
    for &(entry, point) in live_hle::LIBRARY_ANSWERS {
        add(entry, point, "live");
    }
    for &entry in super::declared::XTLID_WORDS.iter() {
        add(entry, ".XTLID word", "data");
    }
    for &entry in super::declared::XON_RD_WORDS.iter() {
        add(entry, "XON_RD code pointer", "data");
    }
    for &entry in super::declared::COINCIDENT_OWNERS.iter() {
        add(entry, "coincident data word", "data");
    }
    out
}

/// The layers of the host that answer [`host_answers`], as this boot has
/// them.
#[derive(Clone, Copy, Debug)]
pub struct HostAnswers {
    /// The Bink HLE (not `--no-bink`).
    pub bink: bool,
    /// The D3D entries (not `--no-d3d`).
    pub d3d: bool,
    /// DirectSound and the native WMA decoder (not `--no-dsound`).
    pub dsound: bool,
    /// The XAPI overrides (not `--no-xapi`).
    pub xapi: bool,
}

/// Boot's check of a pruned module's host roots: each entry the lift cut as
/// answered by the host needs its layer in this boot, or the entry would
/// stop with `Event::Pruned`. Refuses naming the entry and the switch,
/// before any guest code runs.
pub fn check_host_answers(roots: &[emit::pruned::Root], host: HostAnswers) -> anyhow::Result<()> {
    let missing: Vec<String> = roots
        .iter()
        .filter_map(|r| {
            let who = r.feature.strip_prefix(emit::pruned::HOST_PREFIX)?;
            let on = match who {
                "bink" => host.bink,
                "d3d" => host.d3d,
                "dsound" => host.dsound,
                "xapi" => host.xapi,
                _ => true,
            };
            (!on).then(|| format!("{} ({:#010x}): --no-{who}", r.point, r.entry))
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "the lift left out library code this boot would run: {}. Drop the switch, or rebuild with H2_LIFT_PRUNE=0",
        missing.join("; ")
    )
}

/// Boot's check of a pruned module against this boot's plan: every root
/// the lift cut must still be replaced, or the left-out body could be
/// reached. Refuses naming the point and its feature, before any guest
/// code runs (docs/recompiler/emit/lift-pruning.md, "Boot safety").
pub fn check_pruned(roots: &[emit::pruned::Root], plan: &hooks::Plan) -> anyhow::Result<()> {
    // Host roots are answered by overrides, not plan hooks: `check_host_answers`.
    let roots: Vec<&emit::pruned::Root> =
        roots.iter().filter(|r| !r.feature.starts_with(emit::pruned::HOST_PREFIX)).collect();
    let entries: BTreeSet<u32> = roots.iter().map(|r| r.entry).collect();
    let live = plan.replaced(&entries);
    let missing: Vec<String> = roots
        .iter()
        .filter(|r| !live.contains_key(&r.entry))
        .map(|r| {
            let why = match plan.features.iter().find(|f| f.id == r.feature) {
                Some(f) => match &f.off {
                    Some(why) => format!("{} is off ({why})", r.feature),
                    None => format!("{} no longer replaces it", r.feature),
                },
                None => format!("{} is not in this boot's plan", r.feature),
            };
            format!("{} ({:#010x}): {why}", r.point, r.entry)
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "the lift left out guest code this boot would run: {}. Turn the feature back on, or rebuild with H2_LIFT_PRUNE=0",
        missing.join("; ")
    )
}

/// The boot profiles the lift's plan is cut for, by name: the windowed
/// game, Theater playback and the headless host, each with default
/// switches.
pub(super) fn profile_cases() -> [(&'static str, Case); 3] {
    let window = Case { coop_live: true, telemetry: false, ..Case::full("") };
    let playback = Case { replaying: true, ..window.clone() };
    let host = Case {
        light: true,
        takeover: false,
        host_lobby: true,
        telemetry: false,
        ..Case::full("")
    };
    [("window", window), ("playback", playback), ("host", host)]
}

/// The windowed game's, Theater playback's and the headless host's plans,
/// each with default switches.
pub(super) fn profile_plans() -> Vec<hooks::Plan> {
    profile_cases()
        .iter()
        .map(|(_, case)| {
            registry(case)
                .build(&hooks::Base)
                .unwrap_or_else(|c| panic!("{case:?}: the plan refused: {} conflicts: {c:#?}", c.len()))
        })
        .collect()
}

/// What a boot has, from nothing (a headless run with no settings) to
/// everything a test can stand in for.
#[derive(Clone, Debug)]
pub(crate) struct Case {
    /// `H2_FEATURES`.
    pub switches: String,
    /// A default settings store: skulls, aim assist, the Halo 1 options, the
    /// Clankers page and the multiplayer skulls need one.
    pub settings: bool,
    /// A backend drawing at the native 1x resolution.
    #[cfg(feature = "gpu")]
    pub drawing: bool,
    /// The XAPI layer: bots and the Clankers page.
    pub xapi: bool,
    /// A mounted VFS: map slots, our skulls' map reads.
    pub vfs: bool,
    /// Telemetry to a file.
    pub telemetry: bool,
    /// `H2_LEVEL` / `H2_PERF_FROM=level`: the level-boot hooks.
    pub level: bool,
    /// The debug menu's local agent: our cheats.
    pub agent: bool,
    /// `H2_LOCKSTEP`: the tick observer.
    pub lockstep: bool,
    /// `H2_COOP_PROBE`.
    pub coop_probe: bool,
    /// Signed in to Live: co-op over Live's armed hooks (`coop-live`), as
    /// boot adds them when there is a Live HLE and no `H2_COOP_PROBE`.
    pub coop_live: bool,
    /// The Theater page and film link, installed as boot's `Theater::install`
    /// does (`theater-texts`, `theater-link`).
    pub theater: bool,
    /// Signed in to a Live service (a test Live HLE): the join link, the
    /// browser, the map pack rotation and the rest of Live's registrations.
    /// Boot's own co-op arming then comes from `register_late`, so
    /// `coop_live` adds nothing.
    pub live: bool,
    /// A window: the lab takeover takes requests (`AgentGlue::configure_takeover`,
    /// needs `agent`). Its dialog is planned with `xapi` alone
    /// (`registration::lab_takeover`).
    pub takeover: bool,
    /// The light host: the viewer skips, the native sim, `sim-frame`, no
    /// window (so no drawing, takeover or return to the menu) and no
    /// non-player Live features.
    pub light: bool,
    /// The dedicated lobby (`H2_HOST_LOBBY=1` on a light host with an
    /// agent), added as `host_lobby::install` does.
    pub host_lobby: bool,
    /// Theater's playback child: boot's `replaying`, which decides the
    /// non-player features and Forge with no film or a film's header
    /// (`registration::non_player`, `registration::local_forge`).
    pub replaying: bool,
    /// A DirectSound device (`agent-audio`), when `host_parts`.
    pub audio: bool,
    /// The host parts the plan tests leave out and a played game has: the
    /// Video screen's list classes (a model from the settings store), the
    /// agent's controller routes (XAPI pads) and its looping-sound monitor.
    /// Only the sim rig turns it on, so the lift's profiles stay as they are.
    pub host_parts: bool,
    /// A sim session on this match file (`h2 sim run <file>`): boot's
    /// `Sim::install_with_audio`, so `sim-metrics` and its hooks are in the
    /// plan. Used with `light`, as a sim run is.
    pub sim: Option<PathBuf>,
}

impl Case {
    pub fn none(switches: &str) -> Case {
        Case {
            switches: switches.to_owned(),
            settings: false,
            #[cfg(feature = "gpu")]
            drawing: false,
            xapi: false,
            vfs: false,
            telemetry: false,
            level: false,
            agent: false,
            lockstep: false,
            coop_probe: false,
            coop_live: false,
            theater: false,
            live: false,
            takeover: false,
            light: false,
            host_lobby: false,
            replaying: false,
            audio: false,
            host_parts: false,
            sim: None,
        }
    }

    /// The boot that recorded `inputs`: what the game had, nothing else
    /// (the lift's `window` profile has every Live and co-op feature a
    /// signed-in game might add, which a played game without them lacks).
    pub fn from_inputs(inputs: &crate::plan_inputs::PlanInputs) -> Case {
        Case {
            settings: inputs.settings,
            #[cfg(feature = "gpu")]
            drawing: inputs.drawing,
            xapi: inputs.xapi,
            vfs: inputs.vfs,
            telemetry: inputs.telemetry,
            level: inputs.level,
            agent: inputs.agent,
            lockstep: inputs.lockstep,
            coop_probe: inputs.coop_probe,
            // Boot arms co-op over Live only with a Live HLE, and
            // `register_late` does it then.
            coop_live: false,
            theater: inputs.theater,
            live: inputs.live,
            takeover: inputs.takeover,
            light: inputs.light,
            host_lobby: false,
            replaying: inputs.replaying,
            audio: inputs.audio,
            host_parts: true,
            ..Case::none(&inputs.switches)
        }
    }

    /// Everything a test can supply except the runs that exclude each other
    /// (lockstep, the co-op probe and the light host).
    pub fn full(switches: &str) -> Case {
        Case {
            settings: true,
            #[cfg(feature = "gpu")]
            drawing: true,
            xapi: true,
            vfs: true,
            telemetry: true,
            level: true,
            agent: true,
            theater: true,
            live: true,
            takeover: true,
            ..Case::none(switches)
        }
    }
}

/// The registry boot would hand the plan for `case`, from the same
/// registration functions.
pub(crate) fn registry(case: &Case) -> hooks::Registry {
    // Registering reads settings pages from the `ui` package's docs
    // (`game_core::h1_options::page`); a plan made before the boot reads
    // the package set (`h2 play`'s prune plan) installs the same docs first.
    crate::packages::install_set_ui_docs();
    registry_for_profile(case, super::compiled_render_hooks())
}

fn live_config() -> live_hle::LiveConfig {
    live_hle::LiveConfig {
        enabled: true,
        server_url: Some("https://live.example".into()),
        ..Default::default()
    }
}

fn no_library(_: &Path) -> Result<Box<dyn crate::theater_ui::adapter::Library>, String> {
    Err("no film library in a test".into())
}

/// A sink for the render aspect's layout, standing in for the device.
#[cfg(feature = "gpu")]
struct NoDevice;

#[cfg(feature = "gpu")]
impl crate::render_aspect::UiLayoutSink for NoDevice {
    fn set_projection_factor(&self, _: f32) {}
    fn set_fit(&self, _: &mut runtime::Guest, _: Option<gfx::external::UiFit>) {}
}

pub(crate) fn registry_for_profile(case: &Case, profile: film::RenderHooks) -> hooks::Registry {
    registry_with_film(case, profile, None)
}

/// [`registry_for_profile`] for a boot that records `film`.
pub(crate) fn registry_with_film(
    case: &Case,
    profile: film::RenderHooks,
    film: Option<Arc<crate::theater::Session>>,
) -> hooks::Registry {
    let rt = Arc::new(runtime::Runtime::new(
        runtime::Guest::new(),
        runtime::Dispatch::default(),
    ));
    registry_over(case, profile, film, &rt, None)
}

/// The registry of the game that saved a fixture: its recorded plan inputs
/// (`crate::plan_inputs`, in the snapshot's build key) as the [`Case`] the
/// plan tests use, with every feature built over `rt`: the sim rig's plan
/// (`crate::sim_rig`, docs/apps/boot/sim-rig.md). `pins` is the saved game's
/// allocation table: every feature's guest allocations land where it
/// recorded them (`hooks::Registry::pin_layout`).
pub(crate) fn rig_registry(
    rt: &Arc<runtime::Runtime>,
    inputs: &crate::plan_inputs::PlanInputs,
    pins: Option<Vec<hooks::arena::Pin>>,
) -> Result<hooks::Registry, String> {
    hooks::Switches::parse(&inputs.switches)?;
    let film = inputs.film.map(rig_film);
    Ok(registry_over(&Case::from_inputs(inputs), super::compiled_render_hooks(), film, rt, pins))
}

/// A recording session standing in for the saved game's: it decides the
/// plan's film hooks (`player_features`, the Live telemetry hooks) and
/// writes nothing before a game starts.
fn rig_film(film: crate::plan_inputs::Film) -> Arc<crate::theater::Session> {
    let dir = std::env::temp_dir().join(format!("h2-sim-rig-film-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory for the rig's film");
    let opts = crate::RunOpts {
        disc: PathBuf::new(),
        data_root: dir.clone(),
        max_slices: 1,
        xapi: true,
        transfers_per_slice: 5000,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        movies: crate::movies_glue::Movies::Off,
    };
    let facts = crate::theater::Facts {
        stamp: "sim-rig".into(),
        title_id: 2,
        epoch: 0,
        light: false,
        bots: false,
        address: "127.0.0.1:3074".into(),
        live_service: film.live_service,
        telemetry_hooks: live_proto::film::TelemetryHooks::UNIFIED,
        render_hooks: super::compiled_render_hooks(),
        player_features: film.player_features,
    };
    let session = crate::theater::Session::open(Some(dir.join("rig.h2film")), None, facts, b"xbe", &opts)
        .expect("the rig's film opens")
        .expect("the rig's film records");
    let _ = std::fs::remove_dir_all(&dir);
    session
}

/// [`registry_with_film`] with its features built over `rt`.
fn registry_over(
    case: &Case,
    profile: film::RenderHooks,
    film: Option<Arc<crate::theater::Session>>,
    rt: &Arc<runtime::Runtime>,
    pins: Option<Vec<hooks::arena::Pin>>,
) -> hooks::Registry {
    let rt = Arc::clone(rt);
    let settings = case
        .settings
        .then(|| Arc::new(settings::Store::defaults(crate::setting_defs::ALL)));
    let mut features = hooks::Registry::new(super::profile_switches(
        hooks::Switches::parse(&case.switches).unwrap(),
        case.light,
    ));
    if let Some(pins) = pins {
        features.pin_layout(pins);
    }
    let nowhere = Path::new("");
    let live = case
        .live
        .then(|| live_hle::Hle::new(live_config()).unwrap());
    // Boot's order: the Theater first, then the core registrations.
    let theater = case.theater.then(|| {
        let theater = crate::theater_ui::Theater::default();
        theater
            .install(
                &mut features,
                nowhere,
                crate::theater::Installation::new(&[], Vec::new(), PathBuf::new()),
                &live.as_ref().map(|_| live_config()).unwrap_or_default(),
                live.clone(),
                no_library,
            )
            .unwrap();
        theater
    });
    // Boot's film decisions, from the same functions (lib.rs).
    let non_player = super::non_player(film.as_deref(), case.replaying, case.light, false);
    let local_forge = super::local_forge(
        features.switches(),
        film.as_deref(),
        case.replaying,
        case.light,
        case.lockstep,
    );
    let telemetry = if case.replaying {
        Ok(crate::telemetry::TelemetryConfig::playback())
    } else if case.telemetry {
        Ok(crate::telemetry::TelemetryConfig::file(
            std::env::temp_dir().join("h2-registration-test.telemetry"),
        ))
    } else {
        Ok(crate::telemetry::TelemetryConfig::default())
    };
    // Boot always prepares a map catalogue (the retail list when the menu's
    // is unread), and `map-select` installs only over one.
    if case.host_parts {
        crate::map_select::prepare(crate::map_select::Catalogue::default());
    }
    let core = register_core_film(
        &mut features,
        CoreInputs {
            games: super::GAMES,
            theater: theater.clone(),
            rt: &rt,
            telemetry,
            vfs: case.vfs.then(|| Arc::new(Mutex::new(vfs::Vfs::new()))),
            // Boot's Video screen model (settings store, platform rows).
            model: case
                .host_parts
                .then(|| settings.clone())
                .flatten()
                .map(|store| {
                    Arc::new(
                        crate::video_screen::model(
                            store,
                            crate::video_screen::Switches {
                                forge_body: local_forge,
                                ..crate::video_screen::Switches::PLATFORM
                            },
                        )
                        .expect("the video screen's model"),
                    )
                }),
            campaigns: None,
            settings: settings.clone(),
            live: live.clone(),
            data_root: nowhere,
            packages: nowhere,
            level: None,
            show_campaign_loading: !case.light,
            level_local_profile: !case.light,
            perf_level: case.level,
            bots: case.xapi,
        },
        film.clone(),
        non_player,
        None,
    )
    .unwrap();
    // The window's drawing device: the render aspect (a light host has none).
    #[cfg(feature = "gpu")]
    let windowed = case.drawing && !case.light;
    #[cfg(feature = "gpu")]
    if windowed {
        crate::render_aspect::install(
            &mut features,
            Arc::new(|| (640, 480)),
            !case.lockstep,
            Arc::new(|| 0),
            Arc::new(NoDevice),
        )
        .unwrap();
    }
    // Boot's render stream: every rendering session, lockstep's included.
    if !case.light {
        crate::render_rng::install(&mut features).unwrap();
        crate::render_scratch::install(&mut features).unwrap();
        crate::flare_store::install(&mut features).unwrap();
        #[cfg(feature = "gpu")]
        crate::auto_rebake::install(&mut features).unwrap();
        crate::frame_items::install(&mut features).unwrap();
    }
    let lockstep = lockstep_glue::Config {
        trace: case
            .lockstep
            .then(|| PathBuf::from("h2-registration-test.lockstep")),
        ticks: true,
        record: None,
        replay: None,
    };
    #[cfg(feature = "gpu")]
    let lockstep_on = lockstep.enabled();
    let mut late = register_late_for_profile(
        &mut features,
        LateInputs {
            games: super::GAMES,
            level_water: Some(game::registration::LevelWater::new(|_| Default::default())),
            #[cfg(feature = "gpu")]
            output: windowed.then(|| std::sync::Arc::new(|| crate::setting_defs::GUEST_FRAME) as crate::run_opts::NativeSize),
            #[cfg(feature = "gpu")]
            viewer_lod: None,
            #[cfg(feature = "gpu")]
            world_line_present: None,
            rt: &rt,
            lockstep,
            agent: if case.agent {
                AgentSource::Recording
            } else {
                AgentSource::None
            },
            allow_bot_add: !case.light || core.bots_on,
            plan_agent_routes: case.host_parts && case.xapi,
            host_light: case.light,
            playback: case.replaying,
            xa: None,
            coop_probe: case.coop_probe.then(|| {
                crate::coop_probe::parse(|k| (k == "H2_COOP_PROBE").then(|| "1".to_owned()))
                    .unwrap()
                    .unwrap()
            }),
            live: live.clone(),
            settings,
            map_gate: None,
            disc: nowhere,
            data_root: nowhere,
        },
        profile,
    )
    .unwrap();
    // Boot's Live branch (registration.rs): the armed co-op hooks, unless
    // the probe holds them. With a Live HLE `register_late` made them.
    if case.coop_live && !case.coop_probe && live.is_none() {
        crate::coop_probe::install_live(&rt, &mut features, nowhere).unwrap();
    }
    // What `run_hosted_with_live` adds after `register_late`, in its order.
    if local_forge {
        crate::forge_glue::install(
            &mut features,
            late.agent.as_ref(),
            None,
            nowhere,
            None,
            live.clone(),
        )
        .unwrap();
    }
    if let Some(a) = &mut late.agent {
        // Boot's decision, from the same function (lib.rs): pads plan the
        // dialog, and `takeover` is the window that takes requests.
        let window = case.takeover && !case.light;
        let takeover = super::lab_takeover(super::TakeoverInputs {
            window,
            d3d: true,
            xapi: case.xapi,
            lockstep: case.lockstep,
            host_light: case.light,
            sim: false,
            replaying: case.replaying,
        });
        a.configure_takeover(&mut features, window, takeover.plan, takeover.accept)
            .unwrap();
        // The VR headset offer, planned as boot plans it; no adb watcher
        // in a test plan.
        if takeover.plan {
            game::vr_headset::install(&mut features, &a.agent, None, false).unwrap();
        }
    }
    if let (Some(theater), Some(a)) = (&theater, &late.agent) {
        theater.connect(&a.agent);
    }
    // The agent's looping-sound monitor, with a DirectSound device
    // (`run_hosted_with_live`, after the takeover and the Theater).
    if case.host_parts && case.audio && late.agent.is_some() {
        crate::dsound_glue::add_loop_agent_feature(&mut features).unwrap();
    }
    // Every profile runs the Rust simulation (`run_hosted_with_live`).
    features
        .add(&sim_bridge::sim_native::SimNative::new(&rt))
        .unwrap();
    features
        .add(&sim_bridge::sim_lightmap::LightmapStore)
        .unwrap();
    super::register_viewer_skips(&mut features, case.light).unwrap();
    if case.light {
        assert!(
            features
                .add(&sim_bridge::sim_frame::SimFrame::new(0).host())
                .unwrap(),
            "light host requires sim-frame"
        );
    }
    // Boot's frame step, after sim-frame: render_frame_and_present as Rust
    // (a light host's sim-frame owns the point).
    #[cfg(feature = "gpu")]
    if !case.light {
        features
            .add(&render_bridge::render_frame::RenderFrame::default())
            .unwrap();
    }
    if let Some(a) = &late.agent {
        crate::host_metrics::install(&mut features, &a.agent, case.light).unwrap();
        if case.light && case.host_lobby {
            features
                .add(&crate::host_lobby::planned_feature(live.clone()))
                .unwrap();
        }
    }
    #[cfg(feature = "gpu")]
    if windowed && !lockstep_on && film.as_ref().is_none_or(|f| f.player_features()) {
        features
            .add(&crate::return_to_menu::ReturnToMenu(Arc::new(|_| {})))
            .unwrap();
    }
    // Boot's film branch: the session's observer.
    if let Some(film) = &film {
        assert!(
            features
                .add(&crate::theater::Observer(
                    film.clone(),
                    late.agent.as_ref().map(|a| a.agent.clone()),
                ))
                .unwrap(),
            "theater-film feature is disabled"
        );
    }
    // Boot's sim session, after the other registrations (`run_hosted_with_live`).
    if let Some(file) = &case.sim {
        let matched = sim_bench::config::load_match(file)
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        crate::sim_glue::Sim::new(file.clone(), matched, None)
            .install_with_audio(&mut features, None, None)
            .unwrap();
    }
    features
}

/// Synchronous exports hold the runtime memory guard. A direct site call
/// cannot run a plan hook, suspend, or enter a second memory guard.
pub fn synchronous_export_targets() -> BTreeSet<u32> {
    let plans = profile_plans();
    screen_bridge::FAMILIES.iter()
        .chain(physics_bridge::FAMILIES.iter())
        .chain(std::iter::once(&sim_bridge::boundary::FAMILY))
        .flat_map(|family| family.sites.iter())
        .filter(|s| s.resumes.is_empty() && plans.iter().all(|p| {
            !p.chains.contains_key(&s.entry) && !p.replaced_at.contains_key(&s.entry)
        }))
        .map(|s| s.entry)
        .collect()
}
