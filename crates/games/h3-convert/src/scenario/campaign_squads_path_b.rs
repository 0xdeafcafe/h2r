//! Sierra Path B. The ridge sniper belongs to Substation. The next two
//! pools draw without replacement and count attempts, including a selected
//! start that is unavailable on the current difficulty.
use super::super::{
    checkpoint,
    fade::{Syntax, datum, wake},
};
use super::*;
use h3_map::campaign::{
    scripts::JungleRoute,
    squads::{GRUNT_CAMP, PATH_A, PATH_B, SUBSTATION},
};

const PRIOR: usize = GRUNT_CAMP.len() + PATH_A.len() + SUBSTATION.len();
const CONTROL: &str = "g_pb_obj_control";
type Row<'a> = (i16, &'a Squad);

pub(super) fn split(s: &Squad) -> Option<&'static str> {
    match s.name.as_str() {
        "sq_ba_jackal_02" => Some("sq_ba_jackal_02_heroic"),
        "sq_ba_jackal_03" => Some("sq_ba_jackal_03_heroic"),
        "sq_pb_jackal_06" => Some("sq_pb_jackal_06_heroic"),
        "sq_pb_jackal_07" => Some("sq_pb_jackal_07_heroic"),
        "sq_pb_jackal_13" => Some("sq_pb_jackal_13_heroic"),
        _ => None,
    }
}

pub(super) fn validate(rows: &[Squad]) -> Result<()> {
    if rows.len() != PATH_B.len() {
        return Err(invalid("incomplete Path B Jackal pools"));
    }
    for (i, (s, label)) in rows.iter().zip(PATH_B).enumerate() {
        let condition = if i < 3 {
            Condition::HeroicOrHigher
        } else {
            Condition::Always
        };
        let masks: &[u16] = if split(s).is_some() {
            &[3, 12]
        } else if label == "sq_pb_jackal_14" {
            &[12]
        } else {
            &[0]
        };
        if s.name != label
            || s.condition != condition
            || s.expression.is_none()
            || s.parent != 38
            || s.objective != 14
            || s.fireteams.len() != 1
            || s.fireteams[0].count != 1
            || s.fireteams[0].starts.iter().any(|start| start.bsp != 6)
            || !s.fireteams[0]
                .starts
                .iter()
                .map(|start| start.place_on)
                .eq(masks.iter().copied())
        {
            return Err(invalid(format!("invalid Path B binding for {label}")));
        }
    }
    Ok(())
}

/// Add both randomized pools after the Substation ridge encounter.
pub fn combine_path_b(station: &Allies, path: &Allies) -> Result<Allies> {
    let first = grunt::prefix(&station.squads)?;
    jungle::validate(&station.squads[..first])?;
    if station.squads.len() != first + PRIOR {
        return Err(invalid("Path B requires Substation"));
    }
    validate(&path.squads)?;
    let all = merge(station, path)?;
    dependencies(&all)?;
    Ok(all)
}

impl Bindings<'_> {
    pub fn has_path_b(&self) -> bool {
        self.placements.len() == self.jungle_len() + PRIOR + PATH_B.len() || self.has_ambush()
    }
}

pub(super) fn pick(n: &mut Syntax, prev: usize, row: Row<'_>) -> usize {
    let (target, squad) = row;
    if let Some(name) = split(squad) {
        let (branch, test) = heroic(n);
        let high = place(n, target + 1, name);
        let low = place(n, target, &squad.name);
        n.link(prev, branch);
        n.link(test, high);
        n.link(high, low);
        branch
    } else if squad.name == "sq_pb_jackal_14" {
        // Unlike 02..04 the source checks difficulty at the start, after
        // selection. A low-difficulty draw still spends one attempt.
        let (branch, test) = heroic(n);
        n.link(prev, branch);
        grunt::spawn(n, test, row);
        branch
    } else {
        grunt::spawn(n, prev, row)
    }
}

pub(super) fn schedule(
    n: &mut Syntax,
    prev: usize,
    scripts: &mut Block,
    globals: &mut Block,
    bindings: &Bindings<'_>,
    route: &JungleRoute,
    names: &[&str],
) -> Result<()> {
    let rows = bindings.wave(bindings.jungle_len() + PRIOR, &PATH_B)?;
    let control = grunt::counter(n, globals, CONTROL, 0)?;
    let slot = (scripts.bytes.len() / 0x28) as u32;
    let arrive = checkpoint::volume_wait(n, prev, names, "tv_enc_path_b", &route.path_b_entrance)?;
    let entered = wake(n, arrive, "enc_path_b", slot);
    let (entry, head) = n.typed_call(0, "begin", 4);
    let (save, _) = n.typed_call(588, "game_save", 4);
    n.link(head, save);
    let started = wake(n, save, "ai_pb_jackal_spawn", slot + 1);
    let tail = substation::sleep(n, started, 1);
    checkpoint::direct_steps(
        n,
        tail,
        names,
        &route.path_b,
        CONTROL,
        control,
        |_, last, _| Ok(last),
    )?;

    let (spawn, mut tail) = n.typed_call(0, "begin", 4);
    for (name, pool, easy, high, highest) in [
        ("g_pb_first_remaining", &rows[..8], 1, 3, 5),
        ("g_pb_second_remaining", &rows[8..], 4, 5, 6),
    ] {
        let quota = grunt::counter(n, globals, name, easy)?;
        tail = grunt::difficulty_count(
            n,
            tail,
            name,
            quota,
            &[(2, "heroic", high), (3, "legendary", highest)],
        );
        tail = grunt::random_wave(n, tail, name, quota, pool);
        if name == "g_pb_first_remaining" {
            tail = substation::sleep(n, tail, 1);
        }
    }
    for (name, root) in [("enc_path_b", entry), ("ai_pb_jackal_spawn", spawn)] {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, 1)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, datum(root));
    }
    if bindings.has_ambush() {
        ambush::schedule(n, entered, scripts, globals, bindings, route, names)?;
    }
    Ok(())
}
