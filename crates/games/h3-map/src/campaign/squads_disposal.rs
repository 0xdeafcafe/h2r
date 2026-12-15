//! The five progress waits in Floodgate's independent AI disposal thread.
use super::*;
use crate::campaign::{scripts::Program, transition::Warehouse};

/// The dormant script that marks earlier groups disposable as the route advances.
pub const SCRIPT: &str = "gs_disposable_ai";

/// A positive control value releases the listed groups in order.
pub struct Step {
    /// The short control global the step waits on to exceed zero, such as `g_wh_obj_control`.
    pub control: &'static str,
    /// Squad group indices and names the step passes to `ai_disposable`.
    pub groups: Vec<(usize, &'static str)>,
}

/// Resolve the exact groups, including ancestors of groups that are only
/// referenced by this script. A truncated route keeps only installed waits.
pub fn read(
    mission: &Mission,
    program: &Program,
    plan: &Warehouse,
    last: usize,
) -> Result<(Allies, Vec<Step>)> {
    let bad = || invalid("unexpected Floodgate AI disposal sequence");
    let script = program.script(SCRIPT, "dormant")?;
    let main = program.script("mission_floodvoi", "startup")?;
    let startup = &program.scripts[main].root;
    if main != plan.startup
        || !startup
            .args
            .get(12)
            .is_some_and(|e| builtin(e, "wake", "void", 1) && e.wakes(script))
        || startup.walk().filter(|e| e.wakes(script)).count() != 1
    {
        return Err(bad());
    }
    let all = squad_groups(&mission.scenario.root)?;
    let body = &program.scripts[script].root;
    if body.ty != "void" || !program.scripts[script].parameters.is_empty() {
        return Err(bad());
    }
    let mut actions = body.args.iter();
    let mut steps = Vec::new();
    let mut parents = Vec::new();
    for (section, control, names) in [
        (
            plan.switch.to,
            "g_wh_obj_control",
            &["gr_wt_flood", "gr_wt_marines"][..],
        ),
        (
            plan.lakebed.switch.to,
            "g_lb_obj_control",
            &["gr_wh_flood"][..],
        ),
        (
            plan.factory.switch.to,
            "g_fb_obj_control",
            &["gr_lb_flood"][..],
        ),
        (
            plan.lake_a.switch.to,
            "g_la_obj_control",
            &["gr_fb_flood"][..],
        ),
        (
            plan.floodship.switch.to,
            "g_fs_obj_control",
            &["gr_la_flood"][..],
        ),
    ] {
        let wait = actions.next().ok_or_else(bad)?;
        if !builtin(wait, "sleep_until", "void", 1)
            || !builtin(&wait.args[0], ">", "boolean", 2)
            || wait.args[0].args[1].short() != Some(0)
        {
            return Err(bad());
        }
        let lhs = &wait.args[0].args[0];
        let Kind::Global(index) = lhs.kind else {
            return Err(bad());
        };
        if lhs.ty != "short"
            || !lhs.named(control)
            || !program
                .globals
                .get(index)
                .is_some_and(|g| g.name == control && g.root.short() == Some(0))
        {
            return Err(bad());
        }
        let mut groups = Vec::new();
        for &name in names {
            let action = actions.next().ok_or_else(bad)?;
            if !builtin(action, "ai_disposable", "void", 2)
                || action.args[1].ty != "boolean"
                || !matches!(action.args[1].kind, Kind::Literal(v) if v >> 24 == 1)
            {
                return Err(bad());
            }
            let arg = &action.args[0];
            let Kind::Literal(id) = arg.kind else {
                return Err(bad());
            };
            let index = (id & 0xffff) as usize;
            if id >> 16 != 0x4000
                || arg.ty != "ai"
                || !arg.named(name)
                || all.get(index).is_none_or(|g| g.name != name)
            {
                return Err(bad());
            }
            if section <= last {
                parents.push(i16::try_from(index).map_err(|_| bad())?);
                groups.push((index, name));
            }
        }
        if section <= last {
            steps.push(Step { control, groups });
        }
    }
    let groups = ancestors(&all, parents)?;
    if actions.next().is_some() || groups.iter().any(|g| g.objective != -1) {
        return Err(bad());
    }
    Ok((
        Allies {
            groups,
            squads: Vec::new(),
        },
        steps,
    ))
}
