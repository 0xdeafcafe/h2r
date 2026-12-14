//! The second flight chooses cargo by real difficulty. The third
//! flies only on Heroic and Legendary, after the position-four save.
use super::*;

pub(super) fn difficulty(test: &Expr, high: bool) -> bool {
    let (op, name, raw) = if high {
        (">=", "heroic", 0x2ffff)
    } else {
        ("<=", "normal", 0x1ffff)
    };
    test.builtin(op)
        && matches!(test.args.as_slice(), [get, bound]
        if get.builtin("game_difficulty_get_real") && get.args.is_empty()
            && bound.named(name) && bound.kind == Kind::Literal(raw))
}

pub(super) fn drops(
    p: &Program,
    branch: &Expr,
    calls: &mut Vec<(usize, Condition, TagId)>,
) -> Result<()> {
    let [low, normal, other] = branch.args.as_slice() else {
        return Err(bad());
    };
    let [high, heroic] = other.args.as_slice() else {
        return Err(bad());
    };
    if !branch.builtin("if")
        || !difficulty(low, false)
        || !other.builtin("if")
        || !difficulty(high, true)
        || !normal.builtin("begin")
        || !heroic.builtin("begin")
        || heroic.args.len() != 5
        || !builtin(&heroic.args[0], "game_save", "void", 0)
    {
        return Err(bad());
    }
    let helper = p.script("ai_trickle_via_phantom", "static")?;
    for (sequence, offset, condition) in [
        (normal.args.as_slice(), 3, Condition::NormalOrLower),
        (&heroic.args[1..], 5, Condition::HeroicOrHigher),
    ] {
        if sequence.len() != 4 {
            return Err(bad());
        }
        for (j, pair) in sequence.chunks_exact(2).enumerate() {
            let rider = RIDERS[offset + j];
            if pair[0].kind != Kind::Call(helper)
                || !matches!(pair[0].args.as_slice(),[a,b] if actor(a,PILOTS[3],true)&&actor(b,rider,false))
                || !sleep(&pair[1], 90)
            {
                return Err(bad());
            }
            calls.push((rider.0, condition, pair[0].id));
        }
    }
    Ok(())
}

pub(super) fn continuation(p: &Program, b: &[Expr]) -> Result<()> {
    // return_path checks the sole writers of both completion flags and
    // the zone and mission dependencies. Also bind the carrier operands
    // here, since these scripts issue commands to a specific pilot.
    let extra = b[40].arg(1)?;
    if !builtin(&b[32], "game_save", "void", 0)
        || !builtin(&b[38], "game_save", "void", 0)
        || !difficulty(b[40].arg(0)?, true)
        || !builtin(&b[40], "if", "void", 2)
        || !extra.builtin("begin")
        || extra.args.len() != 6
        || !matches!(b[39].args.as_slice(),[a,v] if a.named(POSITION)&&v.short()==Some(4))
        || !b[39].builtin("set")
    {
        return Err(bad());
    }
    for (ship, cmd) in [(3, &b[35]), (4, extra.arg(3)?)] {
        let index = p.script(PATH[ship], "command_script")?;
        if !cmd.builtin("cs_run_command_script")
            || !matches!(cmd.args.as_slice(),[a,s] if actor(a,PILOTS[ship],true) && s.kind==Kind::Script(index))
        {
            return Err(bad());
        }
    }
    for reset in [&b[33], extra.arg(0)?] {
        if !reset.builtin("set")
            || !matches!(reset.args.as_slice(),[a,v]if global(p,a,READY)&&boolean(v,false))
        {
            return Err(bad());
        }
    }
    let fewer = |e: &Expr, name: &str, id, limit| {
        e.builtin("<")
            && matches!(e.args.as_slice(),[count,v] if v.short()==Some(limit)
            && count.builtin("ai_living_count") && matches!(count.args.as_slice(),[group] if group.named(name)
                && group.kind==Kind::Literal(0x40000000u32|id)))
    };
    if !builtin(&b[34], "sleep_until", "void", 2)
        || !fewer(b[34].arg(0)?, REINFORCEMENTS, 4u32, 6)
        || b[34].arg(1)?.short() != Some(5)
        || !builtin(&b[37], "sleep_until", "void", 1)
        || !b[37].arg(0)?.builtin("and")
        || !matches!(b[37].arg(0)?.args.as_slice(),[count,flag] if fewer(count,COVENANT,2u32,4)&&global(p,flag,LOSING))
        || !builtin(&b[41], "sleep_until", "void", 1)
        || !fewer(b[41].arg(0)?, COVENANT, 2u32, 1)
        || !b[45].builtin("set")
        || !matches!(b[45].args.as_slice(),[a,v]if global(p,a,DONE)&&boolean(v,true))
    {
        return Err(bad());
    }
    Ok(())
}

// The pilot squads sit outside these groups. Missing a nested group
// would make the battle appear clear while its soldiers are alive.
pub(super) fn verify_groups(m: &Mission) -> Result<()> {
    let sc = fields(&m.scenario.root);
    for (group, members, children) in [
        (0, &[2, 3, 4][..], &[][..]),
        (1, &[5, 6][..], &[][..]),
        (2, &[167, 177, 178][..], &[0, 1, 4][..]),
        (4, &[8, 9, 10, 11, 12, 13, 118][..], &[][..]),
    ] {
        if !sc
            .block("squads")?
            .iter()
            .enumerate()
            .filter(|(_, row)| row.int("parent_squad_group_index") == Some(group))
            .map(|(i, _)| i)
            .eq(members.iter().copied())
            || !sc
                .block("squad_groups")?
                .iter()
                .enumerate()
                .filter(|(_, row)| row.int("parent_index") == Some(group))
                .map(|(i, _)| i)
                .eq(children.iter().copied())
        {
            return Err(bad());
        }
    }
    Ok(())
}
