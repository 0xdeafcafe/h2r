# Co-op roster census: the player representations and bipeds of every campaign map

Evidence for [live-coop-clankers.md](../live-coop-clankers.md).

## 2026-12-02: the census

Read offline, on the owner's disc (`disc/halo2.iso`), with
`scripts/coop-roster-census.py`: tag names and tagrefs only; no tag
bytes were read or kept, nothing was built or run. Cross-checked
against `h2 tags <map> bipd` and the ignored h1-convert test
`every_disc_map_names_its_player_bipeds_there`
(crates/games/h1-convert/tests/h2_globals.rs), which asserts the count
the tables below print.

### Player representations

Every campaign map's game globals carry **four** player representation
elements (`matg+0x138`, `0xbc` each); exactly one is filled and two are
free everywhere:

| map | [0] | [1] | [2] | [3] |
|---|---|---|---|---|
| 00a, 01a, 01b, 03a, 03b, 05a, 05b, 07a, 07b | chief | none | none | none |
| 04a, 04b, 06a, 06b, 08a, 08b | none | dervish | none | none |

The filled element carries its character's unit, first-person hands and
body (`masterchief\fp`, `dervish\fp`); the free elements are zeroed, so
element 2 is a scratch slot every console can write per spawn.

### Bipeds by map

Short names under `objects\characters\`; the roster table writes these.
Chief is on every map; dervish on 01b, 04a, 04b, 06a, 06b, 07a, 08a
and 08b only.

| map | bipeds beside the heroes |
|---|---|
| 00a | elite, marine, brute, tartarus, prophet_minor, truth, mercy, regret_holo |
| 01a | marine, crewman, marine_massive |
| 01b | elite, elite_ranger, marine, marine_female, miranda, lord_hood, grunt, jackal, hunter, bugger, brute, cortana, **dervish** |
| 03a | elite, marine, miranda, grunt, jackal, bugger, hunter |
| 03b | elite, marine, marine_female, crewman, miranda, lord_hood, grunt, jackal |
| 04a | elite, dervish, heretic, heretic_leader, heretic_grunt, grunt, jackal, brute, truth, mercy, sentinel_aggressor |
| 04b | elite, dervish, heretic, heretic_leader, heretic_grunt, grunt, brute, monitor, sentinel_aggressor, floodcombat_elite, floodcarrier |
| 05a | elite, elite_ranger, marine, marine_female, crewman, miranda, grunt, jackal, bugger |
| 05b | elite, elite_ranger, marine, marine_female, miranda, grunt, jackal, hunter, bugger, cortana, regret |
| 06a | elite, dervish, marine, miranda, grunt, jackal, brute, monitor, truth, mercy, sentinel_aggressor, sentinel_constructor, floodcombat_elite, floodcombat_human, floodcarrier |
| 06b | elite, dervish, marine, miranda, brute, sentinel_aggressor, floodcombat_elite, floodcombat_human, floodcarrier |
| 07a | elite, elite_ranger, **dervish**, marine, miranda, grunt, jackal, hunter, bugger, brute, prophet_minor, truth, mercy, monitor, cortana, gravemind, flood_infection, floodregret |
| 07b | elite, marine, grunt, jackal, bugger, brute, mercy, cortana, flood_infection, flood_juggernaut, floodcarrier, floodcombat_elite, floodcombat_human |
| 08a | elite, dervish, miranda, grunt, jackal, hunter, bugger, brute, monitor |
| 08b | elite, dervish, marine, marine_massive, miranda, lord_hood, grunt, jackal, hunter, bugger, brute, tartarus, monitor, cortana |

Reproduce: `scripts/coop-roster-census.py [disc/halo2.iso] [--bipds]`,
or `h2 tags <map> bipd` a map at a time.
