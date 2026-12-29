//! Screen 0xda keeps the retail checkpoint reader, asynchronous completion
//! and co-op player selection. Its four-byte list records hold an action
//! at +2; retail allocates three, and its widgets scroll over the array.
use std::sync::Arc;

use guest_layout::datum::DatumArray;
use guest_layout::entry::{EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use guest_layout::view::ui::{self, Screen};
use hooks::{Builder, Flow};

use super::{ID_BASE, LEVEL_SELECT_LOADER, Picker, State};
use crate::campaigns::{
    CampaignProgress, RETAIL_CAMPAIGN, RunSettings, SELECTED_CAMPAIGN, SELECTED_MAP,
};
use crate::layout_glue::ReadGm;
use crate::ui_kit::ids;
use crate::{level_boot as boot, skulls};
use content::campaign_list::Built;

pub const GUEST_CALLS: &[u32] = &[
    points::TEXT_SET.base,
    points::CAMPAIGN_LEVEL_LOOKUP.base,
    0x0016_3890,
];

const IDS: ids::Family = ids::family("campaign actions");
pub const STRINGS: [(u32, &str); 3] = [
    (IDS.id(0), "New Game"),
    (IDS.id(1), "Select Level"),
    (IDS.id(2), "Resume"),
];
pub const RESTORE_CHECKPOINT: u32 = 0x0054_e7cc;
const DIFFICULTY: u32 = 0x0054_e7c8;
pub(super) const DIFFICULTY_LOADER: u32 = 0x002b_b3ed;
const START_LOADER: u32 = 0x002b_1467;

const CHECKPOINT: u16 = 0;
const COOP: u16 = 2;
const COOP_FRESH: u16 = 4;
const NEW: u16 = 5;
const SELECT: u16 = 6;
const LAST_LEVEL: u16 = 7;

pub fn options_capacity(name: u32, n: u32) -> u32 {
    if name == 0x0045_af70 && n == 3 { 4 } else { n }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Resume {
    map: u32,
    difficulty: u16,
    checkpoint: bool,
}

fn resume(game: &Built, progress: &CampaignProgress) -> Option<Resume> {
    let (level, same) = progress.resumed(game)?;
    Some(Resume {
        map: level.map_id,
        difficulty: progress.difficulty.unwrap_or(1).min(3),
        checkpoint: progress.checkpoint && same,
    })
}

/// Retail accepts a checkpoint only with exactly one signed-in slot
/// (0x18fada). A slot whose name is unreadable never inherits "default".
fn player(m: &dyn GuestMemory) -> Option<(String, bool)> {
    use skulls::{LOCAL_PLAYERS, SLOT_SIGNED_IN, SLOT_STRIDE, SLOTS};
    let mut slots = (0..LOCAL_PLAYERS)
        .filter(|i| m.u32(SLOTS + i * SLOT_STRIDE).unwrap_or(0) & SLOT_SIGNED_IN != 0);
    let Some(slot) = slots.next() else {
        return Some((skulls::DEFAULT_PROFILE.into(), false));
    };
    Some((skulls::slot_name(&ReadGm(m), slot)?, slots.next().is_none()))
}

fn profile_resume(s: &State, m: &dyn GuestMemory) -> Option<Resume> {
    let (profile, solo) = player(m)?;
    let mut saved = selected_resume(s, &profile)?;
    saved.checkpoint &= solo;
    Some(saved)
}

pub fn refresh_saves(s: &State, m: &dyn GuestMemory) {
    s.refresh_saves(m);
}

pub fn cancel_resume(s: &State) {
    s.selection.runs().clear();
}

/// The level-select confirmation calls the same writer as the confirmed
/// launch. Only 0x18f0a0 has the actual launch options in ESI.
pub fn last_level(c: &mut hooks::Call, s: &State) -> Result<Flow, runtime::GuestFault> {
    let map = c.cpu.eax;
    let game = crate::campaigns::campaign_of(&s.built, map);
    if c.ctx.runtime().memory().u32(c.cpu.esp)? == 0x0018_f0b7 {
        let mem = c.ctx.runtime().memory();
        let difficulty = mem.u16(c.cpu.esi + boot::OPT_DIFFICULTY)?;
        let restore = mem.u8(RESTORE_CHECKPOINT)? != 0;
        s.selection
            .set(game.map_or(RETAIL_CAMPAIGN, |g| g.campaign_id));
        let profiles = skulls::profiles_or_default(&*mem).0;
        let mut runs = s.selection.runs();
        runs.launch = match profiles.as_slice() {
            [owner] if difficulty <= 3 => Some((owner.clone(), map, difficulty)),
            _ => None,
        };
        drop(runs);
        if let Some(game) = game {
            let level = game.levels.iter().find(|l| l.map_id == map).unwrap();
            let settings = RunSettings::capture(&*mem);
            drop(mem);
            for p in profiles {
                s.progress
                    .record_launch(&p, &game.key, level, difficulty, restore, &settings);
            }
        }
    }
    if game.is_some() {
        c.ret(0).map(Flow::Return)
    } else {
        Ok(Flow::Continue)
    }
}

fn queued(m: &dyn GuestMemory, options: u32) -> Option<(u32, u32, u16)> {
    if options == 0 || m.u32(options).ok()? != boot::MODE_CAMPAIGN {
        return None;
    }
    Some((
        m.u32(options + boot::OPT_CAMPAIGN).ok()?,
        m.u32(options + boot::OPT_MAP).ok()?,
        m.u16(options + boot::OPT_DIFFICULTY).ok()?,
    ))
}

/// Writes the difficulty the campaign sets for the mission being queued
/// into its options. Every console of a co-op game does it from its own copy
/// of the campaign, which joining compared with the host's
/// (`crate::coop_live::Lobby::fingerprint_of`).
fn set_difficulty(s: &State, m: &mut dyn GuestMemory, options: u32) {
    let Some((_, map, chosen)) = queued(m, options) else {
        return;
    };
    let Some(set) = s.setup_of(map).and_then(|s| s.difficulty).filter(|d| *d != chosen) else {
        return;
    };
    let name = |d: u16| content::campaign_list::DIFFICULTIES.get(usize::from(d)).copied().unwrap_or("?");
    match m.set_u16(options + boot::OPT_DIFFICULTY, set) {
        Ok(()) => logging::info!(
            target: "campaigns", "the campaign sets this mission to {} (chosen: {})", name(set), name(chosen)
        ),
        Err(e) => logging::warn!(
            target: "campaigns", "the campaign's difficulty {} was not set: {e:?}", name(set)
        ),
    }
}

/// The skulls the campaign turns on for the mission being queued, as indices
/// of `skulls::SKULLS`. They are on with whatever the start itself applies,
/// on every console of a co-op game.
pub fn mission_skulls(m: &dyn GuestMemory, options: u32) -> Vec<usize> {
    let setup = queued(m, options).and_then(|(_, map, _)| super::setup_of(map));
    setup.map_or_else(Vec::new, |s| s.skulls)
}

/// Called by the skulls feature at OPTIONS_QUEUE. The standard start
/// path applies both engine and custom skulls and resets the pickup tracker.
pub fn resume_skulls(m: &dyn GuestMemory, options: u32, profiles: &[String]) -> Option<Vec<u8>> {
    saved_skulls(super::PREPARED.get()?, m, options, profiles)
}

fn saved_skulls(
    s: &State,
    m: &dyn GuestMemory,
    options: u32,
    profiles: &[String],
) -> Option<Vec<u8>> {
    let (game, map, difficulty) = queued(m, options)?;
    let runs = s.selection.runs();
    let keys = runs
        .matching(profiles, game, map, difficulty)?
        .skulls
        .as_ref()?;
    keys.iter()
        .map(|key| u8::try_from(skulls::index_of(key)?).ok())
        .collect()
}

fn selected_resume(s: &State, profile: &str) -> Option<Resume> {
    let game = s
        .built
        .iter()
        .find(|b| b.campaign_id == s.selection.campaign())?;
    resume(game, &s.progress.get(profile, &game.key)?)
}

fn actions(retail: bool, retail_checkpoint: bool, saved: Option<Resume>, coop: u16) -> Vec<u16> {
    let first = if retail {
        retail_checkpoint.then_some(CHECKPOINT)
    } else {
        saved.map(|s| if s.checkpoint { CHECKPOINT } else { LAST_LEVEL })
    };
    first.into_iter().chain([NEW, SELECT, coop]).collect()
}

fn confirmation(mut rows: Vec<u16>, coop: bool) -> Vec<u16> {
    if coop {
        rows.retain(|a| matches!(*a, COOP | COOP_FRESH));
    } else if matches!(rows.first(), Some(&CHECKPOINT | &LAST_LEVEL)) {
        rows.truncate(1);
    }
    rows
}

/// Native actions (checkpoint and co-op) continue through 0x2b166d.
fn solo_route(
    action: u16,
    game: u32,
    built: &[Built],
    saved: Option<Resume>,
) -> Option<(u32, Option<u32>, Option<u16>)> {
    match action {
        SELECT => Some((LEVEL_SELECT_LOADER, None, None)),
        NEW => {
            let first = if game == RETAIL_CAMPAIGN {
                1
            } else {
                built
                    .iter()
                    .find(|g| g.campaign_id == game)?
                    .missions()
                    .first()?
                    .map_id
            };
            Some((DIFFICULTY_LOADER, Some(first), None))
        }
        LAST_LEVEL => {
            let r = saved?;
            Some((START_LOADER, Some(r.map), Some(r.difficulty)))
        }
        _ => None,
    }
}

pub fn action(m: &dyn GuestMemory, list: u32, row: i16) -> Result<Option<u16>, MemFault> {
    let array = DatumArray::at(m.u32(list + 0x70)?);
    array
        .get_absolute(m, i32::from(row))?
        .map(|at| m.u16(at + 2))
        .transpose()
}

pub fn label(action: u16) -> Option<&'static str> {
    match action {
        CHECKPOINT | LAST_LEVEL => Some("resume"),
        NEW => Some("new_game"),
        SELECT => Some("select_level"),
        COOP | COOP_FRESH => Some("co_op"),
        _ => None,
    }
}

pub fn checkpoint_selection(c: &mut hooks::Call, s: &State) -> Result<(), runtime::GuestFault> {
    let mut m = c.ctx.runtime().memory();
    if let Some(saved) = profile_resume(s, &*m) {
        m.set_u32(SELECTED_CAMPAIGN, s.selection.campaign())?;
        m.set_u32(SELECTED_MAP, saved.map)?;
    }
    Ok(())
}

/// Called before the list is handed to its screen. Retail has just
/// populated consecutive rows, so keep their salts, adding at most two.
fn fill(m: &mut dyn GuestMemory, list: u32, rows: &[u16]) -> Result<(), MemFault> {
    let array = DatumArray::at(m.u32(list + 0x70)?);
    if array.header_field(m, guest_layout::datum::layout::MAXIMUM_COUNT)? < rows.len() as i32 {
        return Ok(());
    }
    // Remove surplus native records too. Relabeling just row zero leaves
    // the other actions selectable and the widget count unchanged.
    while let Some(last) = array.last_datum(m)? {
        if usize::from(last.index()) < rows.len() {
            break;
        }
        array.delete(m, last)?;
    }
    for (i, &action) in rows.iter().enumerate() {
        let i = i as i32;
        let at = match array.get_absolute(m, i)? {
            Some(at) => at,
            None => {
                if array.new_datum_at_absolute(m, i)?.is_none() {
                    break;
                }
                array.element_addr(m, i)?
            }
        };
        m.set_u16(at + 2, action)?;
    }
    Ok(())
}

pub fn hooks(b: &mut Builder, state: &Arc<State>) {
    crate::campaigns::checkpoint::hooks(b, state);
    let s = Arc::clone(state);
    b.raw().after(
        &points::CAMPAIGN_OPTIONS_LIST,
        "actions for the selected game",
        move |c| {
            let mut m = c.ctx.runtime().memory();
            let list = c.cpu.eax;
            let retail = s.selection.campaign() == RETAIL_CAMPAIGN;
            let native_checkpoint = action(&*m, list, 0) == Ok(Some(CHECKPOINT));
            let legacy = native_checkpoint && crate::campaigns::legacy_checkpoint::recover(&s, &*m);
            let saved = profile_resume(&s, &*m);
            let coop = if retail {
                action(&*m, list, if native_checkpoint { 2 } else { 1 })
                    .ok()
                    .flatten()
                    .unwrap_or(COOP_FRESH)
            } else if saved.is_some() {
                COOP
            } else {
                COOP_FRESH
            };
            let rows = actions(retail, native_checkpoint && !legacy, saved, coop);
            let rows = confirmation(rows, super::confirm_coop());
            if let Err(e) = fill(&mut *m, list, &rows) {
                logging::warn!(target: "campaigns", "could not populate Campaign Options: {e:?}");
            }
            Ok(())
        },
    );

    // Slot 17 (0x24bb60) uses slot 19's result to walk the embedded
    // widgets. Only the separate datum array grows for the Resume row.
    b.raw().after(
        &points::CAMPAIGN_OPTION_ITEM_COUNT,
        "limit linked items to the constructed widgets",
        |c| {
            c.cpu.eax = (c.cpu.eax as i32).min(ui::CAMPAIGN_OPTIONS_ITEMS as i32) as u32;
            Ok(())
        },
    );

    let s = Arc::clone(state);
    let picker = Picker::new(&s.built);
    b.raw().before(
        &points::CAMPAIGN_OPTION_TEXT,
        "game title and action labels",
        move |c| {
            let item = c.arg_u32("item").unwrap_or(0);
            let id = {
                let m = c.ctx.runtime().memory();
                crate::speaker_row::item_row(&*m, item)
                    .and_then(|r| action(&*m, c.cpu.ecx, r).ok().flatten())
            };
            // Use retail's localized labels for the two native actions.
            let label = match id {
                Some(NEW) => IDS.id(0),
                Some(SELECT) => IDS.id(1),
                Some(LAST_LEVEL) => IDS.id(2),
                Some(CHECKPOINT) => 0x1400_0425,
                Some(COOP) => 0x1500_0427,
                Some(COOP_FRESH) => 0x0400_0423,
                _ => return Ok(Flow::Continue),
            };
            let Some(row) = picker
                .rows
                .iter()
                .position(|r| r.0 == s.selection.campaign())
            else {
                return Ok(Flow::Continue);
            };
            let screen = Screen::at(c.cpu.ecx - ui::LIST);
            c.answer_async(move |cx| -> EntryFuture {
                Box::pin(async move {
                    cx.call(
                        GuestCall::new(points::TEXT_SET.base)
                            .edi(screen.header())
                            .esi(screen.addr)
                            .args([ID_BASE + 1 + row as u32]),
                    )
                    .await?;
                    crate::list_class::draw_texts(&cx, item, vec![(0, label)]).await?;
                    Ok(Ret::new(1, 8))
                })
            })
        },
    );

    // 0x2b18df is the only caller. The native description widget chooses
    // its localized hint by action code, independently of the A handler.
    b.raw().after(
        &points::CAMPAIGN_OPTION_HELP,
        "hint for the focused action",
        |c| {
            c.cpu.eax = match c.cpu.eax as u16 {
                NEW => 1,
                SELECT => 3,
                LAST_LEVEL => u32::from(CHECKPOINT),
                _ => return Ok(()),
            };
            Ok(())
        },
    );

    let s = Arc::clone(state);
    b.raw().before(
        &points::CAMPAIGN_OPTION_CHOSEN,
        "open the selected game's action",
        move |c| {
            let game = s.selection.campaign();
            let (loader, map, restart) = {
                let mut m = c.ctx.runtime().memory();
                let Some(choice) = crate::layout_glue::chosen_row(&*m, c.cpu.esp)
                    .and_then(|r| action(&*m, c.cpu.ecx, r).ok().flatten())
                else {
                    return Ok(Flow::Continue);
                };
                cancel_resume(&s);
                if choice == CHECKPOINT {
                    if let Some((profile, true)) = player(&*m) {
                        s.selection.runs().reading =
                            Some((profile, game));
                    }
                    return Ok(Flow::Continue);
                }
                let saved = (choice == LAST_LEVEL)
                    .then(|| profile_resume(&s, &*m))
                    .flatten();
                let Some((loader, map, difficulty)) = solo_route(choice, game, &s.built, saved)
                else {
                    return Ok(Flow::Continue);
                };
                if let Some(map) = map {
                    m.set_u32(SELECTED_CAMPAIGN, game)?;
                    m.set_u32(SELECTED_MAP, map)?;
                }
                if let Some(d) = difficulty {
                    m.set_u32(DIFFICULTY, u32::from(d))?;
                    m.set_u8(RESTORE_CHECKPOINT, 0)?;
                }
                let restart = if choice == LAST_LEVEL {
                    player(&*m).and_then(|(profile, _)| {
                        let run = s.saved_run(&profile, game)?;
                        (Some(run.map) == map).then_some((profile, run))
                    })
                } else {
                    None
                };
                (loader, map, restart)
            };
            let state = Arc::clone(&s);
            c.answer_async(move |cx| -> EntryFuture {
                Box::pin(async move {
                    if let Some(map) = map {
                        let record = cx
                            .call(
                                GuestCall::new(points::CAMPAIGN_LEVEL_LOOKUP.base)
                                    .args([game, map]),
                            )
                            .await?
                            .eax;
                        if record == 0 {
                            logging::info!(
                                target: "campaigns", "no start record for campaign {game} map {map:#x}"
                            );
                            return Ok(Ret::new(0, 8));
                        }
                        if let Some((profile, run)) = restart {
                            if !cx.read(player).is_some_and(|(name, _)| name == profile) {
                                return Ok(Ret::new(0, 8));
                            }
                            state.selection.runs().begin(profile, game, run);
                        }
                        // The level-select press preloads the scenario at 0x2c514d.
                        cx.call(GuestCall::new(0x0016_3890).args([record + 8, 0]))
                            .await?;
                    }
                    crate::list_class::open_retail(&cx, cx.arg(0)?, &[], loader).await?;
                    Ok(Ret::new(0, 8))
                })
            })
        },
    );

    let s = Arc::clone(state);
    b.raw().before(
        &points::PROFILE_LAST_MAP,
        "continue in this campaign",
        move |c| {
            let mut m = c.ctx.runtime().memory();
            let game = s.selection.campaign();
            if game == RETAIL_CAMPAIGN || !matches!(m.u32(c.cpu.esp)?, 0x0019_9aab | 0x002c_5004) {
                return Ok(Flow::Continue);
            }
            let map = profile_resume(&s, &*m).map(|r| r.map).or_else(|| {
                s.built
                    .iter()
                    .find(|b| b.campaign_id == game)?
                    .missions()
                    .first()
                    .map(|l| l.map_id)
            });
            let Some(map) = map else {
                return Ok(Flow::Continue);
            };
            m.set_u32(SELECTED_CAMPAIGN, game)?;
            drop(m);
            c.cpu.eax = map;
            c.ret(0).map(Flow::Return)
        },
    );
    let s = Arc::clone(state);
    b.raw().before(
        &points::LOBBY_SET_MAP,
        "carry the map's campaign into co-op",
        move |c| {
            let mut mem = c.ctx.runtime().memory();
            if mem.u32(c.cpu.esp + 4)? == RETAIL_CAMPAIGN
                && let Some(game) = crate::campaigns::campaign_of(&s.built, c.cpu.esi)
            {
                mem.set_u32(c.cpu.esp + 4, game.campaign_id)?;
            }
            Ok(Flow::Continue)
        },
    );

    let s = Arc::clone(state);
    b.raw().before(
        &points::PROFILE_CHECKPOINT_SET,
        "keep checkpoint presence per game",
        move |c| {
            let key = s.key_of_campaign(s.selection.campaign());
            let slot = c.arg_u32("slot").unwrap_or(u32::MAX);
            let captured = {
                let mem = c.ctx.runtime().memory();
                skulls::slot_name(&*mem, slot).map(|name| (name, RunSettings::capture(&*mem)))
            };
            let launch = s.selection.runs().launch.clone();
            if let Some((name, settings)) = captured
                && let Some((owner, map, difficulty)) = launch
                && owner == name
                && s.key_of(map) == key
            {
                if let Some(key) = key {
                    s.progress.record_checkpoint(&name, key, Some(&settings));
                } else {
                    s.progress
                        .retail_checkpoint(&name, map, difficulty, settings);
                }
            }
            if key.is_none() {
                return Ok(Flow::Continue);
            }
            c.ret(4).map(Flow::Return)
        },
    );

    // A legacy header on a removable device can still arrive through the
    // retail filename. Preserve the native error path (0x2b182a) for it.
    let s = Arc::clone(state);
    b.raw().before(
        &points::CAMPAIGN_CHECKPOINT_POLL,
        "validate the checkpoint's game",
        move |c| {
            let list = c.cpu.ecx;
            let mut m = c.ctx.runtime().memory();
            if m.u8(list + 0x220)? != 0
                && m.u8(list + 0x224)? != 0
                && m.u8(list + 0x226)? != 0
                && !complete_read(&s, &*m, list + 0x330)
            {
                m.set_u8(list + 0x226, 0)?;
            }
            Ok(Flow::Continue)
        },
    );

    let s = Arc::clone(state);
    b.raw().before(
        &points::OPTIONS_QUEUE,
        "release a previous campaign mix",
        move |c| {
            let mut m = c.ctx.runtime().memory();
            let resumed = {
                let mut runs = s.selection.runs();
                let found = queued(&*m, c.cpu.eax)
                    .and_then(|(game, map, difficulty)| {
                        runs.matching(&skulls::profiles_or_default(&*m).0, game, map, difficulty)
                    })
                    .is_some();
                if !found {
                    runs.clear();
                }
                found
            };
            // A saved run keeps the difficulty it was started on.
            if !resumed {
                set_difficulty(&s, &mut *m, c.cpu.eax);
            }
            Ok(Flow::Continue)
        },
    )
    // Retire a stale Resume before map-slots compares the active mix.
    // Skulls runs last and reads only a matching choice.
    .first();

    // The retail reader/writer has finished constructing a 256-byte path.
    // The queue copies it into its job, before the UI can change games.
    let paths: Vec<_> = state
        .built
        .iter()
        .map(|game| {
            (
                game.campaign_id,
                crate::campaigns::legacy_checkpoint::filename(&game.key),
            )
        })
        .collect();
    let paths = Arc::new(paths);
    for (point, caller) in [
        (&points::CHECKPOINT_QUEUE_READ, 0x0021_7506),
        (&points::CHECKPOINT_QUEUE_WRITE, 0x0021_7576),
    ] {
        let s = Arc::clone(state);
        let paths = Arc::clone(&paths);
        b.raw()
            .before(point, "the selected game's checkpoint file", move |c| {
                let Some((_, name)) = paths.iter().find(|p| p.0 == s.selection.campaign()) else {
                    return Ok(Flow::Continue);
                };
                let mut m = c.ctx.runtime().memory();
                if m.u32(c.cpu.esp)? != caller {
                    return Ok(Flow::Continue);
                }
                let mut path = m.read::<256>(c.cpu.eax)?;
                if scope_checkpoint(&mut path, name) {
                    m.write(c.cpu.eax, path)?;
                    return Ok(Flow::Continue);
                }
                logging::warn!(target: "campaigns", "invalid profile checkpoint path for {name}");
                drop(m);
                c.cpu.eax = 0;
                c.ret(20).map(Flow::Return)
            });
    }
}

/// The native poll owns checkpoint validation and difficulty. A saved
/// override belongs only to the player and campaign that queued this read.
fn complete_read(s: &State, m: &dyn GuestMemory, header: u32) -> bool {
    let game = s.selection.campaign();
    let owner = m.u32(header + 0x144).unwrap_or(u32::MAX);
    if game == RETAIL_CAMPAIGN && owner > 1 && owner != u32::MAX {
        return false;
    }
    let reading = s.selection.runs().reading.take();
    let Some((profile, requested)) = reading else {
        return true;
    };
    if requested != game || player(m) != Some((profile.clone(), true)) {
        return false;
    }
    let Some(run) = s.saved_run(&profile, game).filter(|r| r.checkpoint) else {
        return game == RETAIL_CAMPAIGN;
    };
    if game != RETAIL_CAMPAIGN {
        // Numeric ids change as new missions are installed. Check the
        // scoped file against the stable scenario before remapping its id.
        let Some(level) = s
            .built
            .iter()
            .find(|g| g.campaign_id == game)
            .and_then(|g| g.levels.iter().find(|l| l.map_id == run.map))
        else {
            return false;
        };
        if !m
            .cstr(header + 0x14c, boot::OPT_PATH_LEN as usize)
            .is_ok_and(|path| path.eq_ignore_ascii_case(level.scenario.as_bytes()))
        {
            return false;
        }
    } else if m.u32(header + 0x148) != Ok(run.map) {
        // Retail owns this save. Leave a changed file's options to it.
        return true;
    }
    if run
        .difficulty
        .is_none_or(|d| m.u16(header + 0x25a) == Ok(d))
    {
        s.selection.runs().begin(profile, game, run);
    }
    true
}

fn scope_checkpoint(path: &mut [u8; 256], name: &str) -> bool {
    let Some(end) = path.iter().position(|&b| b == 0) else {
        return false;
    };
    let Some(dir) = path[..end].strip_suffix(b"auxilary.bin") else {
        return false;
    };
    let start = dir.len();
    let Some(dest) = path.get_mut(start..=start + name.len()) else {
        return false;
    };
    dest[..name.len()].copy_from_slice(name.as_bytes());
    dest[name.len()] = 0;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn confirmation_keeps_only_the_requested_action_unless_the_save_is_missing() {
        for coop in [COOP, COOP_FRESH] {
            let missing = actions(true, false, None, coop);
            assert_eq!(confirmation(missing.clone(), false), missing);
            assert_eq!(confirmation(missing, true), [coop]);
            let retail = actions(true, true, None, coop);
            assert_eq!(confirmation(retail.clone(), false), [CHECKPOINT]);
            assert_eq!(confirmation(retail, true), [coop]);
            for checkpoint in [true, false] {
                let saved = Resume {
                    map: 5,
                    difficulty: 1,
                    checkpoint,
                };
                let imported = actions(false, false, Some(saved), coop);
                assert_eq!(confirmation(imported.clone(), true), [coop]);
                assert_eq!(
                    confirmation(imported, false),
                    [if checkpoint { CHECKPOINT } else { LAST_LEVEL }]
                );
            }
        }
    }

    #[test]
    fn new_game_opens_difficulty_and_resume_skips_it() {
        let s = super::super::tests::state();
        let game = &s.built[0];
        let route = |a, g, r| solo_route(a, g, &s.built, r);
        let saved = Resume {
            map: game.levels[1].map_id,
            difficulty: 3,
            checkpoint: false,
        };
        assert_eq!(
            route(SELECT, game.campaign_id, None),
            Some((LEVEL_SELECT_LOADER, None, None))
        );
        assert_eq!(
            route(NEW, game.campaign_id, Some(saved)),
            Some((DIFFICULTY_LOADER, Some(game.levels[0].map_id), None))
        );
        assert_eq!(
            route(NEW, RETAIL_CAMPAIGN, None),
            Some((DIFFICULTY_LOADER, Some(1), None))
        );
        assert_eq!(
            route(LAST_LEVEL, game.campaign_id, Some(saved)),
            Some((START_LOADER, Some(saved.map), Some(3)))
        );
        for native in [CHECKPOINT, COOP, COOP_FRESH] {
            assert_eq!(route(native, RETAIL_CAMPAIGN, None), None);
        }
    }

    #[test]
    fn resume_is_scoped_to_the_game_and_profile_across_launches() {
        let s = super::super::tests::state();
        let game = &s.built[0];
        let first = &game.levels[0];
        let second = &game.levels[1];
        s.selection.set(game.campaign_id);
        assert_eq!(
            actions(false, true, selected_resume(&s, "Chief"), COOP_FRESH),
            [NEW, SELECT, COOP_FRESH]
        );
        s.progress.launched("Chief", &game.key, second, 3, false);
        let saved = selected_resume(&s, "Chief").unwrap();
        assert_eq!(
            saved,
            Resume {
                map: second.map_id,
                difficulty: 3,
                checkpoint: false
            }
        );
        assert_eq!(actions(false, true, Some(saved), COOP)[0], LAST_LEVEL);
        s.progress.checkpoint_saved("Chief", &game.key);
        s.progress.launched("Chief", &game.key, second, 3, true);
        assert!(selected_resume(&s, "Chief").unwrap().checkpoint);
        assert_eq!(selected_resume(&s, "Arbiter"), None);
        s.selection.set(RETAIL_CAMPAIGN);
        assert_eq!(selected_resume(&s, "Chief"), None);
        assert_eq!(
            actions(true, false, Some(saved), COOP_FRESH),
            [NEW, SELECT, COOP_FRESH]
        );
        assert_eq!(
            actions(true, true, None, COOP),
            [CHECKPOINT, NEW, SELECT, COOP]
        );
        s.selection.set(game.campaign_id);
        assert_eq!(
            actions(false, false, selected_resume(&s, "Chief"), COOP)[0],
            CHECKPOINT
        );
        s.progress.launched("Chief", &game.key, first, 1, false);
        assert_eq!(
            selected_resume(&s, "Chief"),
            Some(Resume {
                map: first.map_id,
                difficulty: 1,
                checkpoint: false
            })
        );
    }

    #[test]
    fn old_progress_uses_normal_and_current_progress_follows_the_map_basename() {
        let s = super::super::tests::state();
        let mut game = s.built[0].clone();
        let id = game.levels[0].map_id;
        let legacy: CampaignProgress =
            toml::from_str(&format!("last = {id}\nfinished = [-1,-1,-1,-1]")).unwrap();
        assert_eq!(
            resume(&game, &legacy),
            Some(Resume {
                map: id,
                difficulty: 1,
                checkpoint: false
            })
        );
        let current = CampaignProgress {
            last_map: Some(game.levels[0].map.clone()),
            ..legacy
        };
        game.levels[0].map_id = 9999;
        assert_eq!(resume(&game, &current).unwrap().map, 9999);
        game.levels.remove(0);
        assert_eq!(resume(&game, &current), None);
    }

    #[test]
    fn expanding_the_retail_array_preserves_the_first_handle_and_exposes_four_actions() {
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x2000).put_u32(0x1070, 0x2000);
        let array = DatumArray::at(0x2000);
        array
            .initialize_contiguous(&mut m, 0x1100, 4, 4, 2, 0)
            .unwrap();
        array.make_valid(&mut m).unwrap();
        let first = array.new_datum(&mut m).unwrap().unwrap();
        fill(&mut m, 0x1000, &[CHECKPOINT, NEW, SELECT, COOP]).unwrap();
        assert!(array.try_get(&m, first).unwrap().is_some());
        let rows: Vec<_> = (0..4)
            .map(|i| action(&m, 0x1000, i).unwrap().unwrap())
            .collect();
        assert_eq!(rows, [CHECKPOINT, NEW, SELECT, COOP]);
        assert_eq!(action(&m, 0x1000, 4).unwrap(), None);
        fill(&mut m, 0x1000, &[COOP]).unwrap();
        assert!(array.try_get(&m, first).unwrap().is_some());
        assert_eq!(action(&m, 0x1000, 0), Ok(Some(COOP)));
        assert_eq!(action(&m, 0x1000, 1), Ok(None));
        assert_eq!(array.last_datum(&m).unwrap(), Some(first));
    }

    #[test]
    fn a_halo2_checkpoint_links_only_the_confirmation_widget() {
        use guest_layout::datum::layout::ACTIVE_COUNT;
        use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, Runtime, guest::Permissions};

        let list = ui::ListHandler::at(0x1000);
        let array = DatumArray::at(0x2000);
        let mut m = Guest::new();
        m.map_zeroed(list.addr, 0x2000, Permissions::RW).unwrap();
        let callback = 0x9000;
        m.map_zeroed(callback, 0x1000, Permissions::RX).unwrap();
        list.set_rows(&mut m, array.addr).unwrap();
        let press = list.press(0x208);
        press.set_target(&mut m, list.addr).unwrap();
        press.set_function(&mut m, callback).unwrap();
        array
            .initialize_contiguous(&mut m, 0x1400, 4, 4, 2, 0)
            .unwrap();
        array.make_valid(&mut m).unwrap();
        // The native constructor returns the handler with three saved-game actions.
        fill(&mut m, list.addr, &[CHECKPOINT, 1, COOP]).unwrap();
        let rt = Runtime::new(m, Dispatch::default());
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 2);
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry
            .add(&super::super::Campaigns {
                state: Arc::new(super::super::tests::state()),
                picker: Arc::new(|| 0),
            })
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let mut after = |point: &'static points::Point, eax| {
            let mut cpu = CpuAbi {
                ecx: list.addr,
                eax,
                ..Default::default()
            };
            if let Some(chain) = plan.chains.get(&point.base) {
                for hook in chain.after.iter().rev() {
                    if let hooks::Run::After(f) = &hook.run {
                        f(&mut hooks::Call {
                            cpu: &mut cpu,
                            ctx: &mut ctx,
                            addr: point.base,
                            point,
                        })
                        .unwrap();
                    }
                }
            }
            cpu.eax
        };
        assert_eq!(after(&points::CAMPAIGN_OPTION_ITEM_COUNT, 2), 2);
        after(&points::CAMPAIGN_OPTIONS_LIST, list.addr);
        // Slot 19's original body reads the active count. Slot 17 walks that
        // many items and propagates the player mask to each one's children.
        let rows = array.header_field(&*rt.memory(), ACTIVE_COUNT).unwrap();
        assert_eq!(rows, 1);
        let widgets = after(&points::CAMPAIGN_OPTION_ITEM_COUNT, rows as u32);
        let mut m = rt.memory();
        for i in 0..widgets {
            let item = list.item(i).addr;
            m.set_u16(item + 8, 1).unwrap();
            let child = m.u32(item + 0x14).unwrap();
            if child != 0 {
                m.set_u16(child + 8, 1)
                    .expect("press callback reached as a widget");
            }
        }
        assert_eq!(widgets, 1);
        assert_eq!(press.function(&*m), Ok(callback));
        assert!(matches!(
            action(&*m, list.addr, 0),
            Ok(Some(CHECKPOINT | COOP))
        ));
        assert_eq!(action(&*m, list.addr, 1), Ok(None));
        drop(m);
        assert_eq!(after(&points::CAMPAIGN_OPTION_ITEM_COUNT, 4), 3);
    }

    #[test]
    fn a_checkpoint_restores_only_its_owners_skulls_and_temporary_campaign_mix() {
        use crate::sandbox;
        let _guard = sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let previous = sandbox::get();
        sandbox::set("halo2");
        let s = super::super::tests::state();
        let game = &s.built[0];
        let id = game.campaign_id;
        let level = &game.levels[0];
        s.selection.set(id);
        s.progress.record_launch(
            "C",
            &game.key,
            level,
            2,
            false,
            &RunSettings {
                skulls: Some(vec!["skulls.iron".into(), "skulls.low_gravity".into()]),
                sandbox: Some("native".into()),
            },
        );
        s.progress.checkpoint_saved("C", &game.key);
        let mut m = FakeGuest::new();
        let header = 0x1000;
        let options = header + 0x130;
        m.put_u32(skulls::SLOTS, skulls::SLOT_SIGNED_IN)
            .put(skulls::SLOTS + skulls::SLOT_NAME, b"C\0\0\0")
            .put_u32(options, boot::MODE_CAMPAIGN)
            .put_u32(options + boot::OPT_CAMPAIGN, id)
            .put_u32(options + boot::OPT_MAP, level.map_id)
            .put_u16(options + boot::OPT_DIFFICULTY, 2)
            .put(options + boot::OPT_PATH, level.scenario.as_bytes());
        s.selection.runs().reading = Some(("C".into(), id));
        m.put_u8(options + boot::OPT_PATH, b'?');
        assert!(!complete_read(&s, &m, header));
        m.put(options + boot::OPT_PATH, level.scenario.as_bytes());
        s.selection.runs().reading = Some(("D".into(), id));
        assert!(!complete_read(&s, &m, header));
        assert_eq!(sandbox::get(), "halo2");
        s.selection.runs().reading = Some(("C".into(), id));
        assert!(complete_read(&s, &m, header));
        assert_eq!(sandbox::get(), "native");
        let profile = ["C".to_owned()];
        let restored = saved_skulls(&s, &m, options, &profile).unwrap();
        assert_eq!(restored, [11, 16]);
        let (flags, _) = skulls::coop_start(Some(boot::MODE_CAMPAIGN), &restored).unwrap();
        assert!(flags[11]);
        assert_eq!(crate::coop_live::ours_of(&restored), [16]);
        assert_eq!(saved_skulls(&s, &m, options, &["D".into()]), None);
        assert_eq!(
            saved_skulls(&s, &m, options, &["C".into(), "D".into()]),
            None
        );
        m.put_u32(options + boot::OPT_MAP, level.map_id + 1);
        assert_eq!(saved_skulls(&s, &m, options, &profile), None);
        m.put_u32(options + boot::OPT_MAP, level.map_id);
        cancel_resume(&s);
        assert_eq!(saved_skulls(&s, &m, options, &profile), None);
        assert_eq!(sandbox::get(), "halo2");
        s.selection.runs().reading = Some(("C".into(), id));
        assert!(complete_read(&s, &m, header));
        sandbox::set("halo3");
        cancel_resume(&s);
        assert_eq!(sandbox::get(), "halo3", "keep a subsequent user change");
        sandbox::set(&previous);
    }

    #[test]
    fn a_missions_difficulty_is_written_into_the_queued_options() {
        let mut s = super::super::tests::state();
        s.built[0].levels[0].setup.difficulty = Some(3);
        let (id, map, other) =
            (s.built[0].campaign_id, s.built[0].levels[0].map_id, s.built[0].levels[1].map_id);
        let options = 0x1000;
        let start = |mode: u32, map: u32| {
            let mut m = FakeGuest::new();
            m.put_u32(options, mode)
                .put_u32(options + boot::OPT_CAMPAIGN, id)
                .put_u32(options + boot::OPT_MAP, map)
                .put_u16(options + boot::OPT_DIFFICULTY, 1);
            set_difficulty(&s, &mut m, options);
            m.u16(options + boot::OPT_DIFFICULTY).unwrap()
        };
        assert_eq!(start(boot::MODE_CAMPAIGN, map), 3);
        assert_eq!(start(boot::MODE_CAMPAIGN, other), 1, "it sets nothing there");
        assert_eq!(start(boot::MODE_CAMPAIGN + 1, map), 1, "not a campaign");
    }

    #[test]
    fn capture_records_the_campaign_axes_and_actual_live_flags() {
        use crate::sandbox;
        use vfs::level_map::Mix;
        let _guard = sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let previous = sandbox::get();
        let mut mix = Mix::uniform("halo3");
        mix.campaign = "halo1".into();
        mix.gameplay = "native".into();
        mix.characters = "halo2".into();
        mix.campaign_overrides.hud = Some("halo3".into());
        mix.campaign_overrides.gameplay = Some("halo2".into());
        mix.campaign_overrides.bipeds = Some("native".into());
        mix.campaign_overrides.vehicles = Some("halo2".into());
        mix.campaign_overrides.weapons = Some("halo3".into());
        sandbox::set(&mix.id());
        let mut m = FakeGuest::new();
        assert!(RunSettings::capture(&m).skulls.is_none());
        m.put_u8(skulls::FLAGS + 11, 1);
        let saved = RunSettings::capture(&m);
        sandbox::set(&previous);
        assert_eq!(saved.sandbox, Some(mix.for_campaign().id()));
        let restored = Mix::parse(saved.sandbox.as_deref().unwrap()).unwrap().for_campaign();
        assert_eq!(restored, mix.for_campaign());
        let keys = saved.skulls.unwrap();
        assert!(keys.iter().any(|k| k == "skulls.iron"));
        assert!(!keys.iter().any(|k| k == "skulls.blind"));
    }

    #[test]
    fn checkpoint_reads_and_writes_keep_the_profile_directory() {
        let mut buf = [0u8; 256];
        let old = br"T:\profile\auxilary.bin";
        buf[..old.len()].copy_from_slice(old);
        assert!(scope_checkpoint(&mut buf, "cp-example.bin"));
        assert_eq!(
            &buf[..buf.iter().position(|&ch| ch == 0).unwrap()],
            br"T:\profile\cp-example.bin"
        );
        assert!(!scope_checkpoint(&mut buf, "other.bin"));
    }
}
