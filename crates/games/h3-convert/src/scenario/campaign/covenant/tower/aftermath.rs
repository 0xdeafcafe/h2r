//! Run the source gameplay branch with films off. The exit becomes
//! eligible during the aftermath, before the separate combat wait.
use super::*;
use crash::{Crash, NAMES};

type Row = (i16, String);
pub(super) struct Link {
    waves: [Vec<Row>; 5],
    exterior: usize,
    lower: std::ops::Range<usize>,
    objects: [usize; 9],
    debris: Vec<(usize, String)>,
    handoff: fade::Transition,
}

pub(super) fn bind(
    root: &Block,
    plan: &Crash<'_>,
    rows: &squads::Bindings<'_>,
    lower: std::ops::Range<usize>,
) -> Result<Link> {
    let mut waves: [Vec<Row>; 5] = Default::default();
    for (i, s) in plan.actors.squads.iter().enumerate() {
        for (j, team) in s.fireteams.iter().enumerate() {
            let (id, location) = rows
                .starting_location((s.index, team.index, 0))
                .ok_or_else(|| invalid("missing Flood team"))?;
            if id < 0 || location != 0 || waves[i].iter().any(|v| v.0 == id) {
                return Err(invalid("merged Covenant Flood quotas"));
            }
            waves[i].push((id, squads::floodgate_name(s, j)));
        }
    }
    for (i, &id) in plan.objects.iter().enumerate() {
        let kind = if matches!(i, 3 | 5..=7) {
            BlockKind::Scenery
        } else {
            BlockKind::Machines
        };
        check_placement(root, id, NAMES[i], kind, matches!(i, 5..=7))?;
    }
    let stride = OBJECT_NAME_STRIDE as usize;
    let names = table(root, OBJECT_NAMES, stride)?;
    let mut debris = Vec::new();
    for i in &plan.chunks {
        let name = format!("flood_chunks_{i}");
        let mut hits = names
            .chunks_exact(stride)
            .enumerate()
            .filter(|(_, n)| n.starts_with(name.as_bytes()) && n[name.len()] == 0);
        let (Some((id, _)), None) = (hits.next(), hits.next()) else {
            return Err(invalid(format!("missing or ambiguous crash debris {name}")));
        };
        check_placement(root, id, &name, BlockKind::Scenery, true)?;
        debris.push((id, name));
    }
    let handoff = fade::handoff(&lower_body(plan.handoff, &[]))?;
    Ok(Link {
        waves,
        lower,
        exterior: plan.exterior,
        objects: plan.objects,
        debris,
        handoff,
    })
}

fn protect(t: &mut Thread<'_>, on: bool) {
    let players = call(t.n, 28, "players", 31, &[]);
    let yes = atom(t.n, 5, 5, "", u32::from(on));
    t.action(313, "ai_disregard", &[players, yes]);
    let players = call(t.n, 28, "players", 31, &[]);
    let (op, name) = if on {
        (90, "object_cannot_take_damage")
    } else {
        (91, "object_can_take_damage")
    };
    t.action(op, name, &[players]);
}

impl Link {
    fn power_down(&self, t: &mut Thread<'_>, i: usize) {
        let device = atom(t.n, 60, 54, NAMES[i], self.objects[i] as u32);
        let zero = atom(t.n, 6, 6, "", 0);
        t.action(254, "device_set_power", &[device, zero]);
    }
    pub(super) fn object(&self, t: &mut Thread<'_>, i: usize, create: bool) {
        let (op, name, ty) = if create {
            (46, "object_create", 56)
        } else {
            (52, "object_destroy", 50)
        };
        let arg = atom(t.n, 56, ty, NAMES[i], self.objects[i] as u32);
        t.action(op, name, &[arg]);
    }
    fn place(&self, t: &mut Thread<'_>, i: usize) {
        for (id, name) in &self.waves[i] {
            let p = squads::place_count(t.n, *id, name, None);
            t.add(p);
        }
    }
    pub(super) fn run(&self, t: &mut Thread<'_>, p: &Lift<'_>, init: usize) {
        for i in 0..3 {
            self.power_down(t, i)
        }
        protect(t, true);
        t.delay(10);
        let yes = atom(t.n, 5, 5, "", 1);
        t.action(558, "cinematic_show_letterbox", &[yes]);
        t.delay(5);
        let colour = [0; 3].map(|v| atom(t.n, 6, 6, "", v));
        let ticks = atom(t.n, 7, 7, "", 30);
        t.action(553, "fade_out", &[colour[0], colour[1], colour[2], ticks]);
        t.delay(30);
        t.action(554, "cinematic_start", &[]);
        let camera = atom(t.n, 5, 5, "", 1);
        t.action(449, "camera_control", &[camera]);
        let off = atom(t.n, 5, 5, "", 0);
        t.action(474, "player_enable_input", &[off]);
        t.delay(1);

        // lockc02_start, non-cinematic branch. No player teleport.
        self.place(t, 0);
        self.place(t, 1);
        for (id, name) in &self.debris {
            let arg = atom(t.n, 56, 56, name, *id as u32);
            t.action(46, "object_create", &[arg]);
        }
        let glass = atom(t.n, 56, 50, NAMES[3], self.objects[3] as u32);
        let window = t.marker("window");
        let destroyed = atom(t.n, 48, 48, "destroyed", 4);
        t.action(111, "object_set_region_state", &[glass, window, destroyed]);
        self.power_down(t, 4);
        t.tail = fade::append_handoff(t.n, t.tail, &self.handoff);
        let off = atom(t.n, 5, 5, "", 0);
        t.action(558, "cinematic_show_letterbox", &[off]);
        let on = atom(t.n, 5, 5, "", 1);
        t.action(474, "player_enable_input", &[on]);
        protect(t, false);
        let mobile = atom(t.n, 5, 5, "", 0);
        t.action(475, "player_disable_movement", &[mobile]);
        t.save();

        self.object(t, 4, false);
        self.object(t, 5, true);
        t.wake("lock_c_exit", 25);
        self.object(t, 6, true);
        self.object(t, 7, false);
        t.wake("objective_3_set", 26);
        t.action(591, "game_save_immediate", &[]);
        t.delay(90);
        // This is a separate thread from the exit transfer. The retail
        // condition accepts lift movement even with defenders alive.
        let elevator = atom(t.n, 60, 54, p.names[0], p.devices[0] as u32);
        let value = call(t.n, 257, "device_get_position", 6, &[elevator]);
        let one = atom(t.n, 6, 6, "", 1f32.to_bits());
        let down = call(t.n, 16, "<", 5, &[value, one]);
        let mut checks = Vec::new();
        for (id, name) in self.waves[..2].iter().flatten() {
            let squad = atom(t.n, 19, 19, name, *id as u32);
            let count = call(t.n, 330, "ai_nonswarm_count", 7, &[squad]);
            let zero = atom(t.n, 7, 7, "", 0);
            checks.push(call(t.n, 18, "<=", 5, &[count, zero]));
        }
        let none = call(t.n, 5, "and", 5, &checks);
        let either = call(t.n, 6, "or", 5, &[down, none]);
        t.action(21, "sleep_until", &[either]);
        t.volume((init, third::TESTS[0]), 5);
        for (id, name) in self.waves[..2].iter().flatten() {
            let squad = atom(t.n, 19, 19, name, *id as u32);
            let yes = atom(t.n, 5, 5, "", 1);
            t.action(299, "ai_disposable", &[squad, yes]);
        }
        t.save();
        self.place(t, 2);
        t.wake(crash::REINFORCEMENT, 27);
        t.volume((self.exterior, crash::VOLUME), 5);
        // The exit overlaps commit 165. Let that transfer publish the
        // destination before placing the outdoor starts on BSP 5.
        t.active(self.lower.clone());
        self.place(t, 4);
    }

    pub(super) fn append(&self, n: &mut Syntax, scripts: &mut Block, route: &Route) -> Result<()> {
        if scripts.bytes.len() != 25 * 0x28 {
            return Err(invalid("unexpected crash script base"));
        }
        let mut exit = Thread::new(n);
        exit.active(route.summit.clone());
        exit.switch((165, crash::EXIT), route.exit);
        let exit = exit.root;
        let mut next = Thread::new(n);
        next.delay(30);
        let index = atom(next.n, 8, 8, "", 2);
        next.action(751, "objectives_show_up_to", &[index]);
        let next = next.root;
        // Only the first placement precedes the two task-count gates.
        // Do not approximate the Marine task by counting its squad group.
        let mut reinforcement = Thread::new(n);
        reinforcement.delay(120);
        self.place(&mut reinforcement, 3);
        reinforcement.delay(220);
        append_scripts(
            scripts,
            vec![
                ("lock_c_exit", 1, exit),
                ("objective_3_set", 1, next),
                (crash::REINFORCEMENT, 1, reinforcement.root),
            ],
        )
    }
}
