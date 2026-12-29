//! Level select lists every installed mission. Only the list's UI lookups
//! see redacted records. Confirmation re-enters the native press exactly
//! once, preserving checkpoint handling, difficulty and co-op selection.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use content::campaign_list as cl;
use guest_layout::datum::DatumArray;
use guest_layout::entry::{EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::{Builder, Flow};

use super::{Region, State};
use crate::campaigns::LEVEL_ARRAY;
use crate::ui_kit::picker::{self, Pick};

#[derive(Default)]
struct Visit {
    lobby: bool,
    campaign: u32,
    locked: Vec<(u32, usize)>,
    confirmed: Option<Press>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    campaign: u32,
    list: u32,
    datum: u32,
    map: u32,
}

impl Visit {
    fn ordinal(&self, map: u32) -> Option<usize> {
        self.locked.iter().find(|x| x.0 == map).map(|x| x.1)
    }

    fn needs_warning(&mut self, press: Press) -> bool {
        self.confirmed.take() != Some(press)
            && self.campaign == press.campaign
            && self.ordinal(press.map).is_some()
    }
}

/// The rows of `ids` not reached yet, with their numbers. `films` hold no
/// progress of their own: each opens once every mission before it is done.
fn locked(ids: &[u32], films: &[u32], finished: i32) -> Vec<(u32, usize)> {
    let missions: Vec<u32> = ids.iter().copied().filter(|id| !films.contains(id)).collect();
    let reached = crate::campaign_info::reached(&missions, [i64::from(finished); 4]).reached;
    let open = |map: u32| {
        if films.contains(&map) {
            let mut before = missions.iter().filter(|&&id| id < map);
            return before.all(|&id| i64::from(id) <= i64::from(finished));
        }
        missions[..reached].contains(&map)
    };
    ids.iter()
        .copied()
        .enumerate()
        .filter(|&(_, map)| !open(map))
        .map(|(i, map)| (map, i + 1))
        .collect()
}

fn read_fault(f: MemFault) -> runtime::GuestFault {
    runtime::GuestFault {
        addr: f.addr,
        len: f.len as usize,
        access: runtime::guest::Access::Read,
        reason: runtime::guest::FaultReason::Unmapped,
    }
}

fn map_at(m: &dyn GuestMemory, array: u32, row: u16) -> Result<Option<u32>, MemFault> {
    DatumArray::at(array)
        .get_absolute(m, i32::from(row))?
        .map(|at| m.u32(at + 4))
        .transpose()
}

fn missions(m: &dyn GuestMemory, lobby: bool) -> Result<Vec<u32>, MemFault> {
    let array = m.u32(LEVEL_ARRAY)?;
    let mut ids = Vec::new();
    for row in 0..cl::MAX_LEVELS {
        let Some(map) = map_at(m, array, row as u16)? else {
            break;
        };
        // The co-op constructor excludes the solo introduction.
        if !lobby || map >= 0x69 {
            ids.push(map);
        }
    }
    Ok(ids)
}

fn hidden(campaign: u32, map: u32, number: usize) -> Vec<u8> {
    let level = cl::BuiltLevel {
        map: String::new(),
        map_id: map,
        names: std::array::from_fn(|_| format!("Mission {number:02}")),
        descriptions: Default::default(),
        picture: None,
        scenario: String::new(),
        setup: cl::Setup::default(),
        film: false,
    };
    cl::ui_level_record(campaign, &level, [cl::FREE; 2])
}

fn warning(visit: Arc<Mutex<Visit>>, press: Press) -> Pick {
    let accepted = Arc::new(AtomicBool::new(false));
    let choice = Arc::clone(&accepted);
    let mut pick = Pick::new(
        "Not unlocked yet",
        vec!["Cancel".into(), "Continue".into()],
        0,
        "You haven't unlocked this mission yet. Are you sure you want to play it?",
        Arc::new(move |i| {
            choice.store(i == 1, Ordering::SeqCst);
            format!("campaigns: early mission choice {i}")
        }),
    );
    pick.show_current = false;
    pick.after(Arc::new(move |cx, _| {
        let visit = Arc::clone(&visit);
        let proceed = accepted.swap(false, Ordering::SeqCst);
        Box::pin(async move {
            if !proceed {
                return Ok(());
            }
            // The picker has closed. Its callback has a fresh player chain.
            // Never retain pointers into the first press's guest stack.
            let chain = cx.arg(0)?;
            let row = cx.entry().esp.wrapping_sub(4);
            let current = cx.read(|m| map_at(m, m.u32(press.list + 0x70)?, press.datum as u16))?;
            {
                let mut v = visit.lock().unwrap_or_else(|e| e.into_inner());
                if current != Some(press.map)
                    || v.campaign != press.campaign
                    || v.ordinal(press.map).is_none()
                {
                    return Ok(());
                }
                cx.write(|m| m.set_u32(row, press.datum))?;
                v.confirmed = Some(press);
            }
            let result = cx
                .call(
                    GuestCall::new(points::LEVEL_SELECT_CHOSEN.base)
                        .ecx(press.list)
                        .args([chain, row])
                        .reserve(4),
                )
                .await;
            visit.lock().unwrap_or_else(|e| e.into_inner()).confirmed = None;
            result?;
            Ok(())
        })
    }))
}

pub(super) fn hooks(b: &mut Builder, state: &Arc<State>) {
    let visit = Arc::new(Mutex::new(Visit::default()));
    let v = Arc::clone(&visit);
    b.raw()
        .before(&points::LEVEL_SELECT_NEW, "begin mission list", move |c| {
            *v.lock().unwrap_or_else(|e| e.into_inner()) = Visit {
                lobby: super::stack(c, 1).is_some_and(|x| x as u8 != 0),
                ..Visit::default()
            };
            Ok(Flow::Continue)
        });

    let s = Arc::clone(state);
    let v = Arc::clone(&visit);
    b.raw().after(
        &points::PROGRESS_MAX,
        "show all installed missions",
        move |c| {
            if !s.selection.building() {
                return Ok(());
            }
            let campaign = s.selection.campaign();
            let m = c.ctx.runtime().memory();
            let finished = if let Some(key) = s.key_of_campaign(campaign) {
                s.progress
                    .max(&crate::skulls::profiles_or_default(&*m).0, key)
            } else {
                c.cpu.eax as i32
            };
            let mut v = v.lock().unwrap_or_else(|e| e.into_inner());
            v.campaign = campaign;
            let ids = missions(&*m, v.lobby).map_err(read_fault)?;
            let films: Vec<u32> = s
                .built
                .iter()
                .flat_map(|b| &b.levels)
                .filter(|l| l.film)
                .map(|l| l.map_id)
                .collect();
            v.locked = locked(&ids, &films, finished);
            // Only the native constructor's loop bound changes.
            c.cpu.eax = i32::MAX as u32;
            Ok(())
        },
    );

    let v = Arc::clone(&visit);
    b.raw().before(
        &points::CAMPAIGN_LEVEL_UI,
        "mask unreached mission details",
        move |c| {
            // Constructor art preload, row title, focused card.
            let mut m = c.ctx.runtime().memory();
            if !matches!(m.u32(c.cpu.esp)?, 0x2c4f84 | 0x2c506b | 0x2c51cc) {
                return Ok(Flow::Continue);
            }
            let map = m.u32(c.cpu.esp + 4)?;
            let v = v.lock().unwrap_or_else(|e| e.into_inner());
            let Some(number) = v.ordinal(map) else {
                return Ok(Flow::Continue);
            };
            m.write_bytes(Region::HIDDEN, &hidden(v.campaign, map, number), 1)?;
            drop(m);
            c.cpu.eax = Region::HIDDEN;
            c.ret(4).map(Flow::Return)
        },
    );

    // In the level card update, the description lookup follows the
    // picture lookup. ESI holds the live bitmap widget, EBP the UI record.
    // A null override alone would show the tag's default multiplayer art.
    b.raw()
        .before(&points::ITEM_TEXT, "hide the locked mission picture", |c| {
            let mut m = c.ctx.runtime().memory();
            if c.cpu.esi != 0 && m.u32(c.cpu.esp)? == 0x2c51eb {
                let visible = c.cpu.ebp != Region::HIDDEN;
                m.set_u8(c.cpu.esi + 0x6e, u8::from(visible))?;
                if !visible {
                    // Skip the bitmap lookup at 0x2c51f1 for a hidden row.
                    c.cpu.esi = 0;
                }
            }
            Ok(Flow::Continue)
        });

    let s = Arc::clone(state);
    b.raw().before(
        &points::LEVEL_SELECT_CHOSEN,
        "confirm an unreached mission",
        move |c| {
            let list = c.cpu.ecx;
            let m = c.ctx.runtime().memory();
            let datum = m.u32(m.u32(c.cpu.esp + 8)?)?;
            let Some(map) = map_at(&*m, m.u32(list + 0x70)?, datum as u16).map_err(read_fault)?
            else {
                return Ok(Flow::Continue);
            };
            drop(m);
            let press = Press {
                campaign: s.selection.campaign(),
                list,
                datum,
                map,
            };
            if !visit
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .needs_warning(press)
            {
                return Ok(Flow::Continue);
            }
            let pick = warning(Arc::clone(&visit), press);
            c.answer_async(move |cx| -> EntryFuture {
                Box::pin(async move {
                    if let Some(screen) = picker::offer_list(pick) {
                        crate::list_class::open(&cx, cx.arg(0)?, screen).await?;
                    }
                    Ok(Ret::new(0, 8))
                })
            })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_in_installed_maps_and_progress_keep_the_next_mission_visible() {
        let maps = [1, 101, 105, 302, 803];
        assert_eq!(locked(&maps, &[], -1), [(101, 2), (105, 3), (302, 4), (803, 5)]);
        assert_eq!(locked(&maps, &[], 101), [(302, 4), (803, 5)]);
        assert!(locked(&maps, &[], 302).is_empty());
        assert!(locked(&[0x2001], &[], -1).is_empty());
        assert!(locked(&[], &[], -1).is_empty());
    }

    #[test]
    fn a_film_first_does_not_lock_the_first_mission_and_one_last_waits_for_the_end() {
        let (maps, films) = ([1, 2, 3, 4], [1, 4]);
        assert_eq!(locked(&maps, &films, -1), [(3, 3), (4, 4)]);
        assert_eq!(locked(&maps, &films, 2), [(4, 4)]);
        assert!(locked(&maps, &films, 3).is_empty());
        // Only a film installed.
        assert!(locked(&[4], &films, -1).is_empty());
    }

    #[test]
    fn the_solo_intro_is_absent_from_coop_mission_numbers() {
        use guest_layout::datum::layout;
        use guest_layout::testing::FakeGuest;
        let mut m = FakeGuest::new();
        let array = 0x600000;
        let data = array + 0x100;
        m.map(LEVEL_ARRAY, 4).put_u32(LEVEL_ARRAY, array);
        m.map(array, 0x200)
            .put_u32(array + layout::ELEMENT_SIZE, 8)
            .put_u32(array + layout::HIGH_WATER, 4)
            .put_u32(array + layout::DATA, data);
        for (i, map) in [1, 101, 105, 301].into_iter().enumerate() {
            let at = data + i as u32 * 8;
            m.put_u16(at, 0x8000).put_u32(at + 4, map);
        }
        let solo = missions(&m, false).unwrap();
        let coop = missions(&m, true).unwrap();
        assert_eq!(solo, [1, 101, 105, 301]);
        assert_eq!(coop, [105, 301]);
        assert_eq!(locked(&coop, &[], -1), [(301, 2)]);
        assert_eq!(map_at(&m, array, 3).unwrap(), Some(301));
        assert_eq!(map_at(&m, array, 4).unwrap(), None);
    }

    #[test]
    fn hidden_rows_keep_ids_without_art_names_or_descriptions_in_any_language() {
        let record = hidden(3, 0x2002, 2);
        assert_eq!(
            cl::read_ui_level(&record),
            Some((3, 0x2002, [cl::FREE; 2], "Mission 02".into()))
        );
        for name in record[cl::UI_LEVEL_NAMES..cl::UI_LEVEL_DESCRIPTIONS].chunks_exact(64) {
            assert!(name[20..].iter().all(|&x| x == 0));
            assert_eq!(name, &record[cl::UI_LEVEL_NAMES..cl::UI_LEVEL_NAMES + 64]);
        }
        assert!(record[cl::UI_LEVEL_DESCRIPTIONS..].iter().all(|&x| x == 0));
    }

    #[test]
    fn cancel_is_default_and_confirmation_applies_to_only_one_specific_press() {
        let press = Press {
            list: 700,
            campaign: 2,
            datum: 0x10001,
            map: 0x1002,
        };
        let mut v = Visit {
            campaign: 2,
            locked: vec![(press.map, 2)],
            ..Visit::default()
        };
        assert!(!v.needs_warning(Press {
            map: 0x1001,
            ..press
        }));
        assert!(v.needs_warning(press));
        v.confirmed = Some(press);
        assert!(v.needs_warning(Press { list: 800, ..press }));
        assert!(v.needs_warning(press));
        v.confirmed = Some(press);
        assert!(!v.needs_warning(press));
        assert!(v.needs_warning(press));
        let visit = Arc::new(Mutex::new(v));
        let pick = warning(visit.clone(), press);
        assert_eq!(pick.values[pick.current], "Cancel");
        assert!(!pick.show_current);
        (pick.set)(pick.current);
        assert!(visit.lock().unwrap().needs_warning(press));
    }
}
