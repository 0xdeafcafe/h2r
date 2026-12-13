//! Convert the encounter in one transaction. Progress predicates and
//! placement calls share the very same H2 squad indices.
use super::super::{
    BSP, BSPS, Converted, Opening, invalid,
    opening_threads::{table, word},
    squads,
};
use super::*;
#[path = "convoy.rs"]
mod convoy;
#[path = "wraith.rs"]
mod wraith;
use crate::scenario::Unmapped;
use fade::Syntax;
use h3_map::campaign::squads::{Storm, read_storm};
use std::collections::BTreeSet;
use tags::repo::TagKey;

pub(super) const SAVE: &str = "faa_saves";
pub(super) const CLOSE: &str = "lake_a_big_door_closer";
pub(super) const CHECK: &str = "vol_lake_a_doorcheck";

/// Install The Storm's linked encounters only on a complete three-section
/// conversion. A failed character, group or vehicle dependency changes no rows.
pub fn schedule_storm<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = factory_a(map, mission, &program)?;
    let lake = lake::read(map, mission, &program, &plan)?;
    let root = &converted.root;
    let rows = table(root, 0x130, 14)?;
    if opening.zone_index != 0
        || opening.members != mission.zone_members(0)?
        || table(root, BSPS, BSP)?.len() != 3 * BSP
        || rows.len() != 14
        || word(rows, 0) != 38
        || word(rows, 2) != 0
        || word(rows, 4) != 1
        || trigger_names(root)?.get(51) != Some(&CHECK)
        || trigger_names(root)?.get(67) != Some(&wraith::PLATFORM)
    {
        return Err(invalid("Storm encounters require the linked lake crossing"));
    }
    require_machine(root, 76, "factory_a_middle02")?;
    let source = read_storm(map, mission, &program)?;
    let mut candidate = converted.clone();
    let combat = Combat::bind(&mut candidate, &source, written)?;
    link(
        &mut candidate.root,
        &program,
        opening.script_pitch,
        &plan,
        true,
        Some(&lake),
        Some(&combat),
    )?;
    for why in [
        "Storm convoy uses the vehicle goal centre for approach. Native H3 formation, abort on vehicle exit and the final Factory A combat-dependent order are unlinked",
        "Storm tank room reinforcements, task orders and button-pusher commands are unlinked",
        "Storm Lake A has no air reinforcements, targeting assignments, Banshee flight orders or Factory B dispatch",
    ] {
        candidate.report.unmapped.push(Unmapped {
            key: candidate.key.clone(),
            why: why.into(),
            dropped: false,
            count: 1,
        });
    }
    *converted = candidate;
    Ok(())
}

pub(super) struct Combat<'a> {
    source: &'a Storm,
    bindings: squads::Bindings<'a>,
    driver: u32,
    crew: [u32; 2],
}

impl<'a> Combat<'a> {
    pub(super) fn bind(
        converted: &mut Converted,
        source: &'a Storm,
        written: &BTreeSet<TagKey>,
    ) -> Result<Self> {
        convoy::install(converted, &source.convoy, written)?;
        let bindings = squads::write_storm(converted, &source.actors, written)?;
        if bindings.placements.len() != 13
            || bindings
                .placements
                .iter()
                .enumerate()
                .any(|(i, (id, _))| *id != i as i16)
        {
            return Err(invalid("unexpected Storm placement order"));
        }
        let hog = &source.actors.squads[0];
        let (squad, location) = bindings
            .starting_location((hog.index, 0, 0))
            .ok_or_else(|| invalid("missing convoy vehicle start"))?;
        if hog.fireteams[0].starts[0].name != "driver" || hog.fireteams[0].starts.len() != 1 {
            return Err(invalid("unexpected convoy driver start"));
        }
        let driver = 0xc000_0000 | ((squad as u32) << 16) | location as u32;
        let crew = |index| {
            let (squad, member) = bindings
                .starting_location((source.actors.squads[9].index, 0, index))
                .ok_or_else(|| invalid("missing Lake A crew member"))?;
            Ok::<_, crate::Error>(0xc000_0000 | ((squad as u32) << 16) | member as u32)
        };
        let crew = [crew(0)?, crew(1)?];
        Ok(Self {
            crew,
            source,
            bindings,
            driver,
        })
    }

    // The H2 predicate takes a string ID and walks the vehicle's child
    // seats. Only vehicle_load_magic uses a scenario seat-mask table.
    pub(super) fn gunner(&self, n: &mut Syntax) -> usize {
        let (test, args) = n.typed_call(223, "vehicle_test_seat_list", 5);
        let (hog, start) = n.typed_call(340, "ai_vehicle_get_from_starting_location", 52);
        let name = n.token("intro_hog/driver");
        let driver = n.push(19, 19, 9, name, self.driver);
        let label = n.token("warthog_g");
        let seat = n.push(11, 11, 9, label, 0);
        n.0.string_id((seat * 20 + 16) as u32, "warthog_g");
        let (players, _) = n.typed_call(28, "players", 31);
        n.link(args, hog);
        n.link(start, driver);
        n.link(hog, seat);
        n.link(seat, players);
        test
    }

    fn place(&self, n: &mut Syntax, tail: usize, slot: usize) -> usize {
        let (target, s) = self.bindings.placements[slot];
        let call = squads::place_count(n, target, &s.name, None);
        n.link(tail, call);
        call
    }

    pub(super) fn convoy(&self, n: &mut Syntax, mut tail: usize) -> usize {
        for i in 0..4 {
            tail = self.place(n, tail, i);
        }
        let (target, s) = self.bindings.placements[4];
        // Select one branch before its first yield. A join or disconnect
        // during the one-tick seat transfers cannot repeat placement.
        let mut first = None;
        for (i, &amount) in self.source.marines.iter().enumerate() {
            let (branch, head) = n.typed_call(2, "if", 4);
            let (equal, args) = n.typed_call(13, "=", 5);
            let (count, list) = n.typed_call(38, "list_count", 7);
            let (players, _) = n.typed_call(28, "players", 31);
            let expected = n.push(7, 7, 9, u32::MAX, i as u32 + 1);
            let place = squads::place_count(n, target, &s.name, Some(amount));
            n.link(tail, branch);
            n.link(head, equal);
            n.link(args, count);
            n.link(list, players);
            n.link(count, expected);
            let (body, begin) = n.typed_call(0, "begin", 4);
            n.link(equal, body);
            n.link(begin, place);
            convoy::board(n, place, &self.source.convoy.loads[i]);
            first.get_or_insert(branch);
            tail = body;
        }
        convoy::start(n, first.unwrap())
    }

    pub(super) fn navigation(&self, n: &mut Syntax) -> Vec<(&'static str, u16, usize)> {
        convoy::scripts(n, &self.source.convoy)
    }

    pub(super) fn cleanup(&self, n: &mut Syntax, tail: usize) -> usize {
        convoy::cleanup(n, tail)
    }

    pub(super) fn drive(&self, n: &mut Syntax, tail: usize) -> usize {
        convoy::factory_start(n, tail)
    }

    pub(super) fn infantry(&self, n: &mut Syntax, mut tail: usize) -> usize {
        for slot in 5..9 {
            tail = self.place(n, tail, slot);
        }
        tail
    }

    pub(super) fn checkpoint(&self, n: &mut Syntax) -> usize {
        let (thread, head) = n.typed_call(0, "begin", 4);
        let (gate, condition) = n.typed_call(21, "sleep_until", 4);
        let (all, mut prev) = n.typed_call(5, "and", 5);
        n.link(head, gate);
        n.link(condition, all);
        // A failed placement must not appear to be a cleared encounter.
        // Spawn count survives a kill before the player reaches vol_faa.
        for &(index, s) in &self.bindings.placements[5..9] {
            for (op, name, cmp, token) in [
                (334, "ai_spawn_count", 15, ">"),
                (326, "ai_living_count", 18, "<="),
            ] {
                let (test, left) = n.typed_call(cmp, token, 5);
                let (count, args) = n.typed_call(op, name, 7);
                let string = n.token(&s.name);
                let squad = n.push(19, 19, 9, string, index as u32);
                let zero = n.push(7, 7, 9, u32::MAX, 0);
                n.link(prev, test);
                n.link(left, count);
                n.link(args, squad);
                n.link(count, zero);
                prev = test;
            }
        }
        save(n, gate);
        thread
    }

    pub(super) fn lake(&self, n: &mut Syntax, mut tail: usize) {
        for (offset, &ticks) in self.source.pauses.iter().enumerate() {
            let placed = self.place(n, tail, 9 + offset);
            tail = delay(n, placed, ticks);
        }
        let saved = save(n, tail);
        let closer = fade::wake(n, saved, CLOSE, 8);
        let captain = self.place(n, closer, 12);
        let (first, source) = self.bindings.placements[12];
        let infantry = squads::place_count(n, first + 1, &squads::floodgate_name(source, 1), None);
        n.link(captain, infantry);
        wraith::finish(n, infantry, self.crew, self.source.settle);
    }

    pub(super) fn middle_group(&self) -> u32 {
        self.source.middle_group
    }
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(
    converted: &Converted,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    program: &Program,
    plan: &FactoryA,
    lake: &lake::LakeEntry,
    bytes: &[u8],
) {
    let source = read_storm(map, mission, program).unwrap();
    assert_eq!(source.marines, [6, 5, 4, 3]);
    assert_eq!(source.pauses, [1, 1, 1]);
    assert_eq!(source.settle, 90);
    assert_eq!(
        source
            .actors
            .squads
            .iter()
            .map(|s| s.index)
            .collect::<Vec<_>>(),
        [1, 2, 3, 87, 0, 150, 151, 4, 5, 17, 19, 20, 15]
    );
    let mut full = converted.clone();
    let mut keys = squads::storm_keys(&source.actors).unwrap();
    assert!(Combat::bind(&mut full, &source, &BTreeSet::new()).is_err());
    assert!(Combat::bind(&mut full, &source, &keys).is_err());
    keys.extend(convoy::keys());
    let combat = Combat::bind(&mut full, &source, &keys).unwrap();
    link(
        &mut full.root,
        program,
        pitch,
        plan,
        true,
        Some(lake),
        Some(&combat),
    )
    .unwrap();
    let seats = table(&full.root, 0x228, 8).unwrap();
    assert_eq!(
        seats
            .chunks_exact(8)
            .map(|r| word(r, 4))
            .collect::<Vec<_>>(),
        [7, 2, 1, 4, 2, 1]
    );
    assert_eq!(source.convoy.points.each_ref().map(Vec::len), [6, 5]);
    assert_eq!(
        source.convoy.loads.each_ref().map(Vec::len),
        [16, 15, 14, 14]
    );
    let rows = table(&full.root, 0x160, 0x74).unwrap();
    assert_eq!(rows.len(), 14 * 0x74);
    for (i, count) in [(5, 3), (6, 2), (9, 2), (10, 1), (11, 2), (12, 1), (13, 4)] {
        assert_eq!(word(rows, i * 0x74 + 0x2c), count);
    }
    assert_eq!(word(rows, 5 * 0x74 + 0x40), 2);
    for players in 1..=4 {
        factory::verify(&full.root, bytes, Some(players));
    }
}
