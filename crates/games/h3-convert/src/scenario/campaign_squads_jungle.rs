//! First Jungle Walk encounter, between tv_jw_03 and the following sleep.
//! H2's squad-wide upgrade and difficulty counts cannot express H3's
//! mutually exclusive starts. Split just the affected fireteams instead.
use super::*;
use h3_map::campaign::squads::Condition::{Always, AtMostPlayers, HeroicOrHigher, Solo};

const COV: &str = "sq_jw_u_cov_01";
const HARD: &str = "sq_jw_u_cov_01_heroic";
const COMMON: &str = "sq_jw_u_cov_01_grunts";
const BONUS: &str = "sq_jw_u_grunts_01";
const PHANTOMS: [&str; 2] = ["sq_jw_phantom_01", "sq_jw_phantom_05"];

pub(super) fn phantom(s: &Squad) -> bool {
    PHANTOMS.contains(&s.name.as_str())
}

/// Bind all four Jungle Walk calls after the three Chief's Crater calls.
/// The caller must export the vehicles as well as both infantry palettes.
pub fn combine(opening: &Allies, jungle: &Allies) -> Result<Allies> {
    if opening.squads.len() != 3 || jungle.squads.len() != 4 {
        return Err(invalid("expected three Crater and four Jungle Walk squads"));
    }
    let all = merge(opening, jungle)?;
    validate(&all.squads)?;
    dependencies(&all)?;
    Ok(all)
}

/// Select the ground encounter explicitly when the Phantom vehicle or
/// pilot command scripts are unavailable. Validate the original calls first.
pub fn combine_ground(opening: &Allies, jungle: &Allies) -> Result<Allies> {
    let mut all = combine(opening, jungle)?;
    all.squads.retain(|s| !phantom(s));
    all.groups.retain(|g| g.index != 7);
    Ok(all)
}

impl Bindings<'_> {
    /// Whether these bindings include the tv_jw_03 encounter.
    pub fn has_jungle_walk(&self) -> bool {
        self.placements.len() > 3
    }

    /// Placement-only conversion. Command-script indices belong to the H3
    /// script table and must never be copied into H2's unrelated table.
    pub fn jungle_walk_losses(&self) -> &'static [&'static str] {
        const GROUND: &str = "unlinked Grunt command scripts cs_jw_grunt_01, _02, _05, _06 and _07";
        const POSE: &str =
            "Jungle Walk AI objectives, task migration and starting roll are not converted";
        match self.jungle_len() {
            5 => &[
                GROUND,
                POSE,
                "omitted sq_jw_phantom_01 and sq_jw_phantom_05 with their pilots and flight scripts",
            ],
            7 => &[
                GROUND,
                POSE,
                "Phantom starts only, unlinked flight scripts cs_jw_phantom_01 and cs_jw_phantom_05",
            ],
            _ => &[],
        }
    }

    /// Resolve both H2 indices, including starts split across H2 squads.
    pub fn starting_location(&self, key: (usize, usize, usize)) -> Option<(i16, i16)> {
        let &(base, squad) = self.placements.iter().find(|(_, s)| s.index == key.0)?;
        let location = *self.starts.get(&key)?;
        let offset = if substation::dock(squad) {
            // Unmasked starts have the lower-difficulty row as their
            // canonical location. The turret exists only in the upper pool.
            match (key.1, key.2) {
                (0 | 1, _) => 0,
                (2, 0) => 2,
                (2, _) => 1,
                _ => return None,
            }
        } else if path_b::split(squad).is_some() {
            i16::try_from(key.2).ok()?
        } else if split_floodgate(squad) {
            i16::try_from(key.1).ok()?
        } else if squad.name == COV || grunt::captain(squad).is_some() {
            match (key.1, key.2) {
                (0, 0) => 0,
                (0, 1) => 1,
                (1, _) => 2,
                _ => return None,
            }
        } else {
            0
        };
        Some((base.checked_add(offset)?, location))
    }
}

// Validate masks, scripts and counts before expanding any destination rows.
// Palette references are resolved from the source, never from a unit name.
pub(super) fn validate<'a>(source: impl IntoIterator<Item = &'a Squad>) -> Result<()> {
    let squads: Vec<_> = source.into_iter().collect();
    let mut ids = BTreeSet::new();
    let mut expressions = BTreeSet::new();
    let crater = [
        ("sq_johnson_marines", Always),
        ("sq_arbiter", Solo),
        ("sq_marines", AtMostPlayers(2)),
    ];
    let flights = [(PHANTOMS[0], Always), (PHANTOMS[1], Always)];
    let ground = [(COV, Always), (BONUS, HeroicOrHigher)];
    let pilots = match squads.len() {
        5 => &[][..],
        7 => &flights[..],
        _ => return Err(invalid("incomplete Jungle Walk branch")),
    };
    let selected = crater.iter().chain(pilots).chain(&ground);
    for (s, &(name, condition)) in squads.iter().zip(selected) {
        if s.name != name
            || s.condition != condition
            || s.expression.is_none()
            || !ids.insert(s.index)
            || !expressions.insert(s.expression)
        {
            return Err(invalid(format!("invalid Sierra placement for {name}")));
        }
    }
    for s in &squads[3..] {
        let (flags, parent, scripts): (u32, i16, &[&[i16]]) = match s.name.as_str() {
            "sq_jw_phantom_01" => (32, 7, &[&[378]]),
            "sq_jw_phantom_05" => (38, 7, &[&[382]]),
            COV => (0, 10, &[&[-1, -1], &[-1, 126, 127, -1]]),
            BONUS => (0, 10, &[&[121, 122, 125]]),
            _ => return Err(invalid("unexpected Jungle Walk squad")),
        };
        if s.flags != flags
            || s.parent != parent
            || s.team != 0
            || s.zone != 1
            || s.trigger != 0
            || s.objective != 3
            || s.task != -1
            || s.fireteams.len() != scripts.len()
        {
            return Err(invalid(format!(
                "unexpected Jungle Walk squad fields for {}",
                s.name
            )));
        }
        for (i, (t, &scripts)) in s.fireteams.iter().zip(scripts).enumerate() {
            let brute = s.name == COV && i == 0;
            if t.index != i
                || t.script != -1
                || t.place_on != 0
                || t.major_upgrade != if brute { 4 } else { 0 }
                || t.count as usize != if brute { 1 } else { scripts.len() }
                || t.starts.len() != scripts.len()
                || t.loadout.vehicle.is_some() != phantom(s)
                || t.loadout.character.is_none()
                || t.loadout.primary.is_some() == phantom(s)
                || t.activity != 0
                || !t.activity_name.is_empty()
                || !t.loadout.vehicle_variant.is_empty()
            {
                return Err(invalid(format!(
                    "unsupported Jungle Walk fireteam {} in {}",
                    i, s.name
                )));
            }
            for (j, (start, &script)) in t.starts.iter().zip(scripts).enumerate() {
                let mask = if brute { [3, 12][j] } else { 0 };
                let seat = if s.name == PHANTOMS[0] { 3 } else { 0 };
                if start.index != j
                    || start.script != script
                    || start.bsp != 1
                    || start.place_on != mask
                    || start.seat != seat
                    || start.loadout.vehicle.is_some()
                    || !start.loadout.vehicle_variant.is_empty()
                    || start.loadout.primary.is_some() != (brute && j == 1)
                    || start.activity != 0
                    || start.activity_variant != 0
                    || !start.activity_name.is_empty()
                    || !start.roll.is_finite()
                {
                    return Err(invalid(format!(
                        "unsupported Jungle Walk start {} in {}/{}",
                        j, s.name, i
                    )));
                }
            }
        }
    }
    Ok(())
}

// The first destination bears the original squad name. The other two are
// separate H2 rows so upgrade=all applies only to the Brute and the four
// common Grunts have a single stable set of location indices on every mode.
pub(super) fn rows(s: &Squad, jungle: bool) -> Vec<(&str, &[Fireteam], u16)> {
    if jungle && s.name == COV {
        vec![
            (COV, &s.fireteams[..1], 3),
            (HARD, &s.fireteams[..1], 12),
            (COMMON, &s.fireteams[1..], 0),
        ]
    } else {
        vec![(&s.name, &s.fireteams, 0)]
    }
}

pub(in super::super) fn heroic(nodes: &mut super::super::fade::Syntax) -> (usize, usize) {
    // Xbox H2 descriptors 17 (>=) and 468 (game_difficulty_get, not
    // game_difficulty_get_real). Both operands use enum type 44.
    let (statement, head) = nodes.typed_call(2, "if", 4);
    let test = heroic_test(nodes);
    nodes.link(head, test);
    (statement, test)
}

pub(in super::super) fn heroic_test(nodes: &mut super::super::fade::Syntax) -> usize {
    let (test, compare) = nodes.typed_call(17, ">=", 5);
    let (difficulty, _) = nodes.typed_call(468, "game_difficulty_get", 44);
    let token = nodes.token("heroic");
    let bound = nodes.push(44, 44, 9, token, 2);
    nodes.link(compare, difficulty);
    nodes.link(difficulty, bound);
    test
}

/// Append precisely the Jungle Walk placement run after the caller's gate.
pub(in super::super) fn append_jungle_walk(
    nodes: &mut super::super::fade::Syntax,
    mut previous: usize,
    bindings: &Bindings<'_>,
) -> Result<usize> {
    let selected = &bindings.placements[..bindings.jungle_len()];
    if !matches!(selected.len(), 5 | 7) || bindings.squads.len() != bindings.placements.len() {
        return Err(invalid("missing Jungle Walk bindings"));
    }
    let mut next = 0;
    for &(target, s) in selected {
        if target != next || bindings.squads.get(&s.index) != Some(&target) {
            return Err(invalid(format!(
                "inconsistent Sierra placement index for {}",
                s.name
            )));
        }
        next += if s.name == COV { 3 } else { 1 };
    }
    validate(selected.iter().map(|&(_, s)| s))?;
    for &(target, s) in &selected[3..] {
        let statement = match s.name.as_str() {
            COV => {
                let (branch, test) = heroic(nodes);
                let high = place(nodes, target + 1, HARD);
                let low = place(nodes, target, COV);
                nodes.link(test, high);
                nodes.link(high, low);
                nodes.link(previous, branch);
                previous = branch;
                place(nodes, target + 2, COMMON)
            }
            BONUS => {
                let (branch, test) = heroic(nodes);
                let extra = place(nodes, target, BONUS);
                nodes.link(test, extra);
                branch
            }
            _ => place(nodes, target, &s.name),
        };
        nodes.link(previous, statement);
        previous = statement;
    }
    Ok(previous)
}
