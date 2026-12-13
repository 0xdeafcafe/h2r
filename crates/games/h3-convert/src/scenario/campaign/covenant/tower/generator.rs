//! The third tower's lift, upper encounter, save and generator.
//! The return remains disabled until the crash encounter can run.
use super::*;
use third::{COMMAND, DEFENDERS, Third};

pub(super) struct Link<'a> {
    plan: Third<'a>,
    squads: [i16; 3],
}

pub(super) fn lift<'a>(p: &'a Third<'_>) -> Lift<'a> {
    Lift {
        names: &third::DEVICES,
        devices: &p.devices,
        flags: &third::FLAGS,
        lift: p.lift,
        group: third::LIFT,
        flag: p.flag,
        global: third::FLAG,
        slot: FLAG_SLOT + 1,
        volume: third::TESTS[2],
        test: p.tests[2],
    }
}

pub(super) fn bind<'a>(plan: Third<'a>, rows: &squads::Bindings<'_>) -> Result<Link<'a>> {
    let mut squads = [-1; 3];
    for (i, s) in plan.actors.squads.iter().enumerate() {
        squads[i] = *rows
            .squads
            .get(&s.index)
            .ok_or_else(|| invalid("unbound third tower defender"))?;
    }
    Ok(Link { plan, squads })
}

fn position(t: &mut Thread<'_>, p: &Lift<'_>, i: usize, threshold: f32, poll: u32) {
    let button = atom(t.n, 60, 54, p.names[i], p.devices[i] as u32);
    let value = call(t.n, 257, "device_get_position", 6, &[button]);
    let limit = atom(t.n, 6, 6, "", threshold.to_bits());
    let (op, name) = if i == 0 { (17, ">=") } else { (15, ">") };
    let ready = call(t.n, op, name, 5, &[value, limit]);
    t.wait(ready, poll);
}

impl Link<'_> {
    fn actor(&self, n: &mut Syntax, i: usize) -> usize {
        atom(n, 19, 19, DEFENDERS[i], self.squads[i] as u32)
    }

    fn count(&self, t: &mut Thread<'_>, alive: bool) {
        // Don't count the other squads in the parent. All three placements
        // must have produced actors before zero can mean a clear room.
        let (op, name, poll) = if alive { (15, ">", 1) } else { (18, "<=", 5) };
        let checks = [0, 1, 2].map(|i| {
            let actor = self.actor(t.n, i);
            let value = call(t.n, 326, "ai_living_count", 7, &[actor]);
            let zero = atom(t.n, 7, 7, "", 0);
            call(t.n, op, name, 5, &[value, zero])
        });
        let all = call(t.n, 5, "and", 5, &checks);
        t.wait(all, poll);
    }

    fn command(&self, n: &mut Syntax, p: &Lift<'_>) -> usize {
        let mut cs = Thread::new(n);
        let yes = atom(cs.n, 5, 5, "", 1);
        cs.action(441, "cs_enable_targeting", &[yes]);
        position(&mut cs, p, 0, 0.8, 10);
        let bounds = [0, 40].map(|v| atom(cs.n, 7, 7, "", v));
        let delay = call(cs.n, 124, "random_range", 7, &bounds);
        cs.action(19, "sleep", &[delay]);
        // H2 ai_combat_status_alert is short 2.
        let alert = atom(cs.n, 7, 7, "", 2);
        cs.action(447, "cs_force_combat_status", &[alert]);
        for i in 0..3 {
            let actor = self.actor(cs.n, i);
            let players = call(cs.n, 28, "players", 31, &[]);
            let zero = atom(cs.n, 7, 7, "", 0);
            let player = call(cs.n, 37, "list_get", 50, &[players, zero]);
            cs.action(305, "ai_magically_see_object", &[actor, player]);
        }
        cs.root
    }

    pub(super) fn append(
        &self,
        n: &mut Syntax,
        scripts: &mut Block,
        globals: &mut Block,
        crash: &aftermath::Link,
    ) -> Result<()> {
        let p = lift(&self.plan);
        let at = globals.bytes.len();
        if scripts.bytes.len() != 20 * 0x28 || at != p.slot as usize * 0x28 {
            return Err(invalid("unexpected third lift script base"));
        }
        globals.bytes.resize(at + 0x28, 0);
        name32(globals, at, p.global)?;
        let off = atom(n, 5, 5, "", 0);
        globals
            .put_u16(at + 0x20, 5)
            .put_u32(at + 0x24, fade::datum(off));

        let mut setup = Thread::new(n);
        setup.setup(&p, 2);
        let setup = setup.root;
        let cycle = control(n, &p, self.plan.control, 4)?;

        let mut upper = Thread::new(n);
        upper.volume((self.plan.tests[0], third::TESTS[0]), 5);
        crash.object(&mut upper, 8, true);
        let lower = atom(upper.n, 10, 10, "lock_c01_saves", 19);
        upper.action(20, "sleep_forever", &[lower]);
        upper.wake("lock_c02_saves", 23);
        for (name, index) in DEFENDERS.into_iter().zip(self.squads) {
            let place = squads::place_count(upper.n, index, name, None);
            upper.add(place);
        }
        for i in 0..3 {
            let actor = self.actor(upper.n, i);
            let command = atom(upper.n, 21, 21, COMMAND, 24);
            upper.action(365, "cs_run_command_script", &[actor, command]);
        }
        self.count(&mut upper, true);
        self.count(&mut upper, false);
        upper.save();
        for i in [5, 2] {
            upper.device(&p, i, 254, "device_set_power", 1.);
        }
        position(&mut upper, &p, 5, 0., 1);
        upper.device(&p, 2, 263, "device_operates_automatically_set", 0.);
        upper.device(&p, 2, 256, "device_set_position", 0.);
        position(&mut upper, &p, 2, 0., 1);
        let second = atom(upper.n, 8, 8, "", 1);
        upper.action(752, "objectives_finish_up_to", &[second]);
        let global = flag(upper.n, &p, true);
        let on = atom(upper.n, 5, 5, "", 1);
        upper.action(4, "set", &[global, on]);
        crash.run(&mut upper, &p, self.plan.tests[0]);
        let upper = upper.root;

        let mut saves = Thread::new(n);
        let entered =
            checkpoint::volume_test(saves.n, (third::TESTS[1], self.plan.tests[1] as u16));
        let safe = call(saves.n, 585, "game_safe_to_save", 5, &[]);
        let both = call(saves.n, 5, "and", 5, &[entered, safe]);
        saves.action(21, "sleep_until", &[both]);
        saves.save();
        let saves = saves.root;
        let command = self.command(n, &p);
        append_scripts(
            scripts,
            vec![
                ("lock_c_elevator_setup", 1, setup),
                ("lock_c_elevator_control", 1, cycle),
                ("lockc02_start", 1, upper),
                ("lock_c02_saves", 1, saves),
                (COMMAND, 5, command),
            ],
        )
    }
}
