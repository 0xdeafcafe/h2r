//! Lower scripted platoon actions into the level's Halo 2 orders and squads.

use crate::ai::control::{Action, Control, Platoon};
use h1_tags::ai_slots::{
    CONTROL, CONTROL_TOKEN, ManeuverEdge, Operation as RuntimeOperation, PlatoonRule,
    PlatoonTrigger, Registry, encode_words,
};
use hs::{Datum, Node};

use super::{CALL, Compiler, GLOBAL, New, definition, h2t};
use crate::scripts::{Result, aicontrol, catalog::types, invalid};

fn switch_name(platoon: Platoon) -> String {
    format!("h1_maneuver_{}_{}", platoon.encounter, platoon.index)
}

fn encode_follow_geometry(control: &Control) -> Result<String> {
    use h1_tags::ai_slots::migration as wire;

    let mut blocks = String::new();
    let mut directory = String::with_capacity(wire::DIRECTORY);
    for group in 0..wire::GROUPS {
        let Some(encounter) = control.automatic_encounters.get(&(group as u16)) else {
            encode_words(&mut directory, [0; 6]);
            continue;
        };
        let offset = |len: usize| -> Result<[u16; 2]> {
            let value = u32::try_from(wire::DIRECTORY + len)
                .map_err(|_| invalid("AI follow coordinates exceed the script string table"))?;
            Ok([(value >> 16) as u16, value as u16])
        };
        let count = |len: usize| -> Result<u16> {
            u16::try_from(len).map_err(|_| invalid("too many AI follow rows in an encounter"))
        };
        let [hi, lo] = offset(blocks.len())?;
        encode_words(
            &mut directory,
            [hi, lo, count(encounter.destinations.len())?],
        );
        for d in &encounter.destinations {
            wire::Route {
                squad: d.squad.unwrap_or(u16::MAX),
                orders: d.orders.unwrap_or([u16::MAX; 2]),
                posture_squad: d.platoon_member.unwrap_or(u16::MAX),
                defending: d.defending,
                masks: d.masks,
            }
            .append(&mut blocks);
        }
        let [hi, lo] = offset(blocks.len())?;
        encode_words(
            &mut directory,
            [hi, lo, count(encounter.firing_positions.len())?],
        );
        for &(group, point) in &encounter.firing_positions {
            wire::point(&mut blocks, group, point);
        }
    }
    directory.push_str(&blocks);
    Ok(directory)
}

impl Compiler<'_> {
    pub(super) fn install_maneuver_switches(&mut self) -> Result<()> {
        let Some(control) = self.ai_control else {
            return Ok(());
        };
        for &platoon in &control.switches {
            let index = self.declare_maneuver_state(&switch_name(platoon), true)?;
            self.maneuver_switches.insert(platoon, index);
        }
        if self.has_runtime_control() {
            for rule in &control.platoon_rules {
                if rule.can_arm {
                    let platoon = rule.platoon;
                    let name = format!("h1_latch_{}_{}", platoon.encounter, platoon.index);
                    let index = self.declare_maneuver_state(&name, false)?;
                    self.maneuver_latches.insert(platoon, index);
                }
            }
        }
        Ok(())
    }

    fn declare_maneuver_state(&mut self, name: &str, initial: bool) -> Result<u16> {
        let index = self.out.globals.len();
        if index >= hs::MAX_DEFINITIONS {
            return Err(invalid("too many globals for maneuver state"));
        }
        if self
            .t
            .globals
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(name))
        {
            return Err(invalid(format!("global name collision: {name}")));
        }
        let root = self.global_constant(h2t::BOOLEAN, i32::from(initial));
        self.out
            .globals
            .push(definition(name, h2t::BOOLEAN, 0, root, index)?);
        Ok(index as u16)
    }

    fn maneuver_switch(&mut self, platoon: Platoon) -> Option<Datum> {
        let index = *self.maneuver_switches.get(&platoon)?;
        let string = self.intern(switch_name(platoon).as_bytes());
        Some(self.push(New {
            opcode: h2t::BOOLEAN,
            ty: h2t::BOOLEAN,
            flags: GLOBAL,
            string,
            data: u32::from(index),
        }))
    }

    fn ai_literal(&mut self, index: u16) -> Result<Datum> {
        let ty = self.ty(types::AI)?;
        let token = format!("h1_squad_{index}");
        Ok(self.literal(ty, ty, u32::from(index), token.as_bytes()))
    }

    pub(super) fn ai_control(
        &mut self,
        name: &str,
        args: &[Datum],
        expected: u16,
    ) -> Result<Option<Datum>> {
        if let Some(op) = aicontrol::runtime_operation(name)
            && aicontrol::runtime_target(self.h2, op).is_some()
        {
            if op == RuntimeOperation::ExpireSquadTimers
                && let Some(control) = self.ai_control
                && let [reference] = args
                && let Some(request) = aicontrol::request(name, self.t.node(*reference)?, self.t)
                && let Some(actions) = control.actions.get(&request)
            {
                return self
                    .emit_actions(control, actions, args, expected)
                    .map(Some);
            }
            if matches!(
                op,
                RuntimeOperation::Teleport | RuntimeOperation::TeleportUnsupported
            ) && self.ai_control.is_some()
            {
                return self.teleport_control(op, args, expected).map(Some);
            }
            return self.runtime_control(op, args, expected).map(Some);
        }
        match name {
            "ai_allow_dormant"
                if self.h2.builtins.contains_key("ai_force_active")
                    && self.h2.builtins.contains_key("not") =>
            {
                let [subject, allow] = args else {
                    return Err(invalid("ai_allow_dormant arity"));
                };
                let subject = self.expr(*subject, self.ty(types::AI)?)?;
                let allow = self.expr(*allow, h2t::BOOLEAN)?;
                let force = self.control_call("not", h2t::BOOLEAN, &[allow])?;
                return self
                    .control_call("ai_force_active", expected, &[subject, force])
                    .map(Some);
            }
            // The Xbox Halo 1 evaluator (0x000ed620) only returns void.
            // This editor operation has no runtime side effects to port.
            "ai_reconnect" if args.is_empty() && self.h2.builtins.contains_key("begin") => {
                return self.control_call("begin", expected, &[]).map(Some);
            }
            _ => {}
        }
        let Some(control) = self.ai_control else {
            return Ok(None);
        };
        let Some(&first) = args.first() else {
            return Ok(None);
        };
        let Some(request) = aicontrol::request(name, self.t.node(first)?, self.t) else {
            return Ok(None);
        };
        if self.has_runtime_control() {
            if let Some(platoons) = control.maneuver_requests.get(&request) {
                let mut indices = String::new();
                encode_words(
                    &mut indices,
                    platoons
                        .iter()
                        .filter_map(|id| self.maneuver_latches.get(id).copied()),
                );
                let indices = self.control_string(&indices);
                let value = self.number(h2t::BOOLEAN, 1);
                return self
                    .runtime_control_call(
                        RuntimeOperation::SetManeuver,
                        &[indices, value],
                        expected,
                    )
                    .map(Some);
            }
            if request.operation == crate::ai::control::Operation::ManeuverEnable
                && let Some(actions) = control.actions.get(&request)
            {
                let [_, value] = args else {
                    return Err(invalid("ai_maneuver_enable arity"));
                };
                let mut indices = String::new();
                encode_words(
                    &mut indices,
                    actions.iter().filter_map(|action| match action {
                        Action::Enable(id) => self.maneuver_switches.get(id).copied(),
                        _ => None,
                    }),
                );
                let indices = self.control_string(&indices);
                let value = self.expr(*value, h2t::BOOLEAN)?;
                return self
                    .runtime_control_call(
                        RuntimeOperation::SetManeuver,
                        &[indices, value],
                        expected,
                    )
                    .map(Some);
            }
        }
        let Some(actions) = control.actions.get(&request) else {
            return Ok(None);
        };
        // Setting many platoons requires a scalar argument so lowering
        // through several native assignments can't repeat a side effect.
        if request.operation == crate::ai::control::Operation::ManeuverEnable
            && let [_, enable] = args
            && actions.len() > 1
            && !self.t.node(*enable)?.atom()
        {
            return Ok(None);
        }
        if actions.len() < 2 || request.operation == crate::ai::control::Operation::ManeuverEnable {
            return self
                .emit_actions(control, actions, args, expected)
                .map(Some);
        }
        // Repeated encounter calls share one static body. New definitions
        // are appended after the original script indices.
        let (index, name) = if let Some(&(index, ref name)) = self.ai_scripts.get(&request) {
            (index, name.clone())
        } else {
            let index = self.out.scripts.len();
            let index = u16::try_from(index)
                .ok()
                .filter(|&i| i < 0x7fff)
                .ok_or_else(|| invalid("too many scripts for encounter controls"))?;
            let name = format!("h1_ai_{}", self.ai_scripts.len());
            if self
                .t
                .scripts
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&name))
            {
                return Err(invalid(format!("script name collision: {name}")));
            }
            let root = self.emit_actions(control, actions, args, h2t::VOID)?;
            self.out
                .scripts
                .push(definition(&name, 3, h2t::VOID, root, usize::from(index))?);
            self.ai_scripts.insert(request, (index, name.clone()));
            (index, name)
        };
        Ok(Some(self.call(
            index,
            super::SCRIPT_CALL,
            expected,
            name.as_bytes(),
            &[],
        )))
    }

    fn emit_actions(
        &mut self,
        control: &Control,
        actions: &[Action],
        args: &[Datum],
        expected: u16,
    ) -> Result<Datum> {
        if matches!(
            actions.first(),
            Some(Action::Migrate {
                platoon: Some(_),
                ..
            })
        ) && self.has_runtime_control()
        {
            let mut routes = String::new();
            for &action in actions {
                let Action::Migrate {
                    from,
                    to,
                    platoon: Some(platoon),
                } = action
                else {
                    return Err(invalid("mixed maneuver and ordinary migration actions"));
                };
                ManeuverEdge {
                    from,
                    to,
                    enabled_by: self.maneuver_switches.get(&platoon).copied(),
                }
                .append_to(&mut routes);
            }
            let offset = self.intern(routes.as_bytes());
            let operand = self.literal(h2t::STRING, h2t::STRING, offset, routes.as_bytes());
            return self.runtime_control_call(RuntimeOperation::Maneuver, &[operand], expected);
        }
        let mut expressions = Vec::with_capacity(actions.len());
        let ty = if actions.len() == 1 {
            expected
        } else {
            h2t::VOID
        };
        for &action in actions {
            let expr = match action {
                Action::SetOrder { squad, order } => {
                    let squad = self.ai_literal(squad)?;
                    let order_ty = self
                        .h2
                        .type_index("ai_orders")
                        .ok_or_else(|| invalid("Halo 2 ai_orders type unknown"))?;
                    let token = format!("h1_order_{order}");
                    let order = self.literal(
                        order_ty,
                        order_ty,
                        0xffff_0000 | u32::from(order),
                        token.as_bytes(),
                    );
                    self.control_call("ai_set_orders", ty, &[squad, order])?
                }
                Action::Migrate { from, to, platoon } => {
                    let from = self.ai_literal(from)?;
                    let to = self.ai_literal(to)?;
                    // A platoon only needs storage if a script can disable it.
                    if let Some(platoon) = platoon
                        && control.switches.contains(&platoon)
                        && let Some(enabled) = self.maneuver_switch(platoon)
                    {
                        let migrate = self.control_call("ai_migrate", h2t::VOID, &[from, to])?;
                        self.control_call("if", ty, &[enabled, migrate])?
                    } else {
                        self.control_call("ai_migrate", ty, &[from, to])?
                    }
                }
                Action::Enable(platoon) => {
                    let [_, value] = args else {
                        return Err(invalid("ai_maneuver_enable arity"));
                    };
                    let flag = self
                        .maneuver_switch(platoon)
                        .ok_or_else(|| invalid("missing maneuver switch"))?;
                    let enable = self.expr(*value, h2t::BOOLEAN)?;
                    self.control_call("set", ty, &[flag, enable])?
                }
                Action::ExpireTimer {
                    squad,
                    reveal_players,
                } => {
                    let squad = self.ai_literal(squad)?;
                    if self.has_runtime_control() {
                        self.runtime_control_call(
                            RuntimeOperation::ExpireSquadTimers,
                            &[squad],
                            ty,
                        )?
                    } else {
                        let reveal = self.number(h2t::BOOLEAN, i32::from(reveal_players));
                        self.runtime_control_call(
                            RuntimeOperation::TimerExpire,
                            &[squad, reveal],
                            ty,
                        )?
                    }
                }
                Action::Spawn(squad) => {
                    let squad = self.ai_literal(squad)?;
                    let count = self.number(h2t::SHORT, 1);
                    self.control_call("ai_place_counted", ty, &[squad, count])?
                }
            };
            expressions.push(expr);
        }
        if let [only] = expressions.as_slice() {
            Ok(*only)
        } else {
            self.control_call("begin", expected, &expressions)
        }
    }

    pub(super) fn control_call(&mut self, name: &str, ty: u16, args: &[Datum]) -> Result<Datum> {
        let function = self
            .h2
            .builtins
            .get(name)
            .ok_or_else(|| invalid(format!("Halo 2 {name} unknown")))?;
        Ok(self.call(
            function.index,
            CALL,
            ty,
            aicontrol::retail_name(name).as_bytes(),
            args,
        ))
    }

    fn has_runtime_control(&self) -> bool {
        self.h2
            .builtins
            .get("ai_magically_see_players")
            .is_some_and(|b| b.index == CONTROL)
    }

    fn runtime_control(
        &mut self,
        op: RuntimeOperation,
        args: &[Datum],
        expected: u16,
    ) -> Result<Datum> {
        let mut parameters = op.parameters();
        if op.registry().is_some() {
            parameters = &parameters[..parameters.len() - 1];
        }
        if args.len() != parameters.len() {
            return Err(invalid(format!("wrong arity for {op:?}")));
        }
        let mut compiled = Vec::with_capacity(args.len());
        for (&arg, &ty) in args.iter().zip(parameters) {
            let node = *self.t.node(arg)?;
            let literal = if ty == h1_tags::ai_slots::ACTOR_TYPE
                && node.atom()
                && !node.global()
                && self.h1.type_name(node.opcode())? == "actor_type"
            {
                // Halo 2 preserves Halo 1's actor-type enumerators.
                let text = self.t.string_bytes(node.string_offset())?.to_vec();
                self.literal(ty, ty, node.data(), &text)
            } else {
                self.expr(arg, ty)?
            };
            compiled.push(literal);
        }
        if let Some(registry) = op.registry() {
            let base = self.registry_base(registry)?;
            compiled.push(self.number(h2t::LONG, i32::from(base)));
        }
        self.runtime_control_call(op, &compiled, expected)
    }

    fn teleport_control(
        &mut self,
        op: RuntimeOperation,
        args: &[Datum],
        expected: u16,
    ) -> Result<Datum> {
        let [reference] = args else {
            return Err(invalid("teleport argument count"));
        };
        let reference = self.expr(*reference, self.ty(types::AI)?)?;
        let base = self.registry_base(Registry::TeleportStarts)?;
        let base = self.number(h2t::LONG, i32::from(base));
        let operation = if op == RuntimeOperation::Teleport {
            RuntimeOperation::TeleportReserved
        } else {
            RuntimeOperation::TeleportUnsupportedReserved
        };
        self.runtime_control_call(operation, &[reference, base], expected)
    }

    fn registry_words(&self, registry: Registry) -> usize {
        if registry == Registry::TeleportStarts {
            return 1 + self.ai_control.map_or(0, |control| {
                control
                    .teleport_starts
                    .values()
                    .map(|starts| 1 + 2 * starts.len().div_ceil(32))
                    .sum::<usize>()
            });
        }
        usize::from(registry.words())
    }

    fn registry_base(&mut self, registry: Registry) -> Result<u16> {
        if let Some(&(_, base)) = self.ai_registries.iter().find(|(r, _)| *r == registry) {
            return Ok(base);
        }
        // Conversations and maneuver switches share this table. Allocate
        // these cells now so that later families can append their own.
        let start = self.out.globals.len();
        let base = u16::try_from(start).map_err(|_| invalid("global count"))?;
        if start + self.registry_words(registry) > hs::MAX_DEFINITIONS {
            return Err(invalid("converted AI state exceeds the Halo 2 global pool"));
        }
        let mut words = Vec::with_capacity(self.registry_words(registry));
        if registry == Registry::TeleportStarts {
            let empty = Default::default();
            let pools = self
                .ai_control
                .map_or(&empty, |control| &control.teleport_starts);
            words.push(pools.len() as u32);
            for (&squad, starts) in pools {
                let count = u16::try_from(starts.len())
                    .map_err(|_| invalid("too many AI starts in a squad"))?;
                words.push(u32::from(squad) << 16 | u32::from(count));
                for block in starts.chunks(32) {
                    let preferred = block
                        .iter()
                        .enumerate()
                        .fold(0u32, |mask, (index, required)| {
                            mask | (u32::from(*required) << index)
                        });
                    words.extend([preferred, u32::MAX >> (32 - block.len())]);
                }
            }
        } else {
            for index in 0..registry.words() {
                let initial =
                    if registry == Registry::Follow && index >= h1_tags::ai_slots::FOLLOW_WORDS {
                        let word = (index - h1_tags::ai_slots::FOLLOW_WORDS)
                            % h1_tags::ai_slots::MIGRATION_WORDS;
                        self.ai_control.map_or(0, |control| {
                            control
                                .automatic_migration
                                .range(word * 32..(word + 1) * 32)
                                .fold(0u32, |bits, &id| bits | 1 << (id % 32))
                                as i32
                        })
                    } else {
                        registry.initial(index)
                    };
                words.push(initial as u32);
            }
        }
        for (offset, value) in words.into_iter().enumerate() {
            self.declare_state_word(&format!("h1_ai_state_{}", start + offset), value)?;
        }
        self.ai_registries.push((registry, base));
        Ok(base)
    }

    pub(super) fn install_ai_ticks(&mut self) -> Result<(Option<u32>, Option<u16>)> {
        let mut teleport_base = None;
        let mut hook_state = u32::MAX;
        for (registry, base) in std::mem::take(&mut self.ai_registries) {
            if let Some(shift) = registry.hook_shift() {
                hook_state = (hook_state & !(0xffff << shift)) | (u32::from(base) << shift);
            }
            if registry == Registry::TeleportStarts
                && self
                    .ai_control
                    .is_some_and(|control| !control.teleport_starts.is_empty())
            {
                teleport_base = Some(base);
            }
            let Some(operation) = registry.tick() else {
                continue;
            };
            let name = format!("h1_ai_tick_{base}");
            if self
                .t
                .scripts
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&name))
            {
                return Err(invalid(format!("script name collision: {name}")));
            }
            let base = self.number(h2t::LONG, i32::from(base));
            let root = if operation == RuntimeOperation::FollowTick
                && let Some(control) = self.ai_control
                && !control.automatic_encounters.is_empty()
            {
                let encoded = encode_follow_geometry(control)?;
                // This is metadata in the script string section. The VM
                // evaluates its integer offset, never the data as a token.
                let offset = self.intern(encoded.as_bytes());
                let payload = self.number(h2t::LONG, offset as i32);
                self.runtime_control_call(
                    RuntimeOperation::FollowWithSourcePositions,
                    &[base, payload],
                    h2t::VOID,
                )?
            } else {
                self.runtime_control_call(operation, &[base], h2t::VOID)?
            };
            self.out.scripts.push(definition(
                &name,
                2,
                h2t::VOID,
                root,
                self.out.scripts.len(),
            )?);
        }
        Ok((
            (hook_state != u32::MAX).then_some(hook_state),
            teleport_base,
        ))
    }

    pub(super) fn install_perception_state(&mut self) -> Result<()> {
        use std::fmt::Write;

        let Some(control) = self.ai_control else {
            return Ok(());
        };
        if !self.has_runtime_control()
            || (control.uncover.is_empty()
                && control.combat_timers.is_empty()
                && control.weapon_reports.is_empty())
        {
            return Ok(());
        }
        // Two sections: character uncover rules, then weapon report
        // loudness rows. The references run weapons first, so the
        // character rows keep the trailing slot the runtime anchors on.
        // The second word's high bit marks the two-section table; a
        // table from before the weapon section has a one-word header,
        // and the runtime tells them apart by the bit.
        let weapons = 0x8000_0000u32 | control.weapon_reports.len() as u32;
        let mut data = format!("{:08x}{:08x}", control.uncover.len(), weapons);
        for rule in control.uncover.values() {
            let [seconds, damage] = rule.requirements;
            write!(data, "{:08x}{:08x}", seconds.to_bits(), damage.to_bits())
                .expect("write to String");
        }
        for (weapon, loudness) in &control.weapon_reports {
            write!(data, "{:08x}", loudness.to_bits()).expect("write to String");
            self.out
                .references
                .push((h1_map::Group::new(b"weap"), weapon.clone()));
        }
        for rule in control.uncover.values() {
            // These trailing references are normal scenario tag fixups.
            // The fresh map writer can change the actual character datum.
            self.out
                .references
                .push((h1_map::Group::new(b"char"), rule.character.clone()));
        }
        let offset = self.intern(data.as_bytes());
        self.declare_state_word(h1_tags::ai_slots::PERCEPTION_STATE, offset)
    }

    pub(super) fn install_combat_timers(&mut self) -> Result<Option<u32>> {
        use h1_tags::ai_slots::timers;

        let Some(control) = self.ai_control else {
            return Ok(None);
        };
        if !self.has_runtime_control() || control.combat_timers.is_empty() {
            return Ok(None);
        }
        let rows = control
            .combat_timers
            .iter()
            .map(|(&id, timer)| (id, timer.flags, timer.seconds));
        let mut words =
            timers::build(rows).ok_or_else(|| invalid("too many squads for combat timers"))?;
        for block in 0..timers::BLOCKS as u16 {
            let mask = control
                .guard_baselines
                .range(block * 32..(block + 1) * 32)
                .fold(0u32, |mask, index| mask | 1 << (index % 32));
            words.push(mask);
        }
        let base = self.out.globals.len();
        if base + words.len() >= hs::MAX_DEFINITIONS {
            return Err(invalid("converted AI timers exceed the Halo 2 global pool"));
        }
        for (offset, value) in words.into_iter().enumerate() {
            self.declare_state_word(&format!("h1_ai_timer_{offset}"), value)?;
        }
        let name = "h1_ai_timer_tick";
        if self
            .t
            .scripts
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(name))
        {
            return Err(invalid(format!("script name collision: {name}")));
        }
        let argument = self.number(h2t::LONG, base as i32);
        let root =
            self.runtime_control_call(RuntimeOperation::TimerTick, &[argument], h2t::VOID)?;
        self.out.scripts.push(definition(
            name,
            2,
            h2t::VOID,
            root,
            self.out.scripts.len(),
        )?);
        Ok(Some(base as u32))
    }

    pub(super) fn declare_state_word(&mut self, name: &str, value: u32) -> Result<()> {
        if self.out.globals.len() >= hs::MAX_DEFINITIONS {
            return Err(invalid("converted AI state exceeds the Halo 2 global pool"));
        }
        if self
            .t
            .globals
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(name))
        {
            return Err(invalid(format!("global name collision: {name}")));
        }
        let root = self.global_constant(h2t::LONG, value as i32);
        self.out.globals.push(definition(
            name,
            h2t::LONG,
            0,
            root,
            self.out.globals.len(),
        )?);
        Ok(())
    }

    pub(super) fn install_platoon_tick(&mut self) -> Result<()> {
        let Some(control) = self.ai_control else {
            return Ok(());
        };
        if !self.has_runtime_control() || control.platoon_rules.is_empty() {
            return Ok(());
        }
        let mut rules = String::new();
        for rule in &control.platoon_rules {
            let trigger = |trigger: &crate::ai::control::Trigger| PlatoonTrigger {
                condition: trigger.condition,
                squads: trigger.squads.clone(),
            };
            PlatoonRule {
                latch: self.maneuver_latches.get(&rule.platoon).copied(),
                enabled_by: self.maneuver_switches.get(&rule.platoon).copied(),
                maneuver_flags: rule.maneuver_flags,
                members: rule.members.clone(),
                change: rule.change.as_ref().map(trigger),
                maneuver: rule.maneuver.as_ref().map(trigger),
                orders: rule.orders.clone(),
                routes: rule.routes.clone(),
            }
            .append_to(&mut rules);
        }
        if rules.len() > h1_tags::ai_slots::MAX_PLATOON_TEXT {
            return Err(invalid(
                "converted AI platoon table exceeds its argument size",
            ));
        }
        let name = "h1_ai_platoon_tick";
        if self
            .t
            .scripts
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(name))
        {
            return Err(invalid(format!("script name collision: {name}")));
        }
        // Metadata in the script string section, as the follow geometry:
        // the VM evaluates its integer offset, never the table as a token,
        // which b40's would outgrow (`hs::scenario::MAX_TOKEN_BYTES`).
        let offset = self.intern(format!("{:04x}{rules}", rules.len()).as_bytes());
        let argument = self.number(h2t::LONG, offset as i32);
        let root =
            self.runtime_control_call(RuntimeOperation::PlatoonTick, &[argument], h2t::VOID)?;
        self.out.scripts.push(definition(
            name,
            2,
            h2t::VOID,
            root,
            self.out.scripts.len(),
        )?);
        Ok(())
    }

    fn control_string(&mut self, literal: &str) -> Datum {
        let offset = self.intern(literal.as_bytes());
        self.literal(h2t::STRING, h2t::STRING, offset, literal.as_bytes())
    }

    fn runtime_control_call(
        &mut self,
        op: RuntimeOperation,
        args: &[Datum],
        expected: u16,
    ) -> Result<Datum> {
        let call = self.call(op.slot(), CALL, expected, CONTROL_TOKEN.as_bytes(), args);
        let head = Datum(self.out.nodes[call.slot()].data());
        let mut wire = self.out.nodes[head.slot()].encode();
        wire[16..20].copy_from_slice(&op.marker().to_le_bytes());
        self.out.nodes[head.slot()] = Node::decode(&wire)?;
        Ok(call)
    }
}
