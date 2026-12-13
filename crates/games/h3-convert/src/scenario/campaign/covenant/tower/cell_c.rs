//! The two zone dispatches run beside the player's Hornet thread. No
//! trigger, timer or missing task is treated as proof that AI are dead.
use super::*;
use h3_map::campaign::squads::cell_c::{CellC, NAMES, VOLUMES};

pub(super) const DISPATCH: &str = "cell_c_dispatch";
const SHORE: &str = "cellc_start";
const LOCK: &str = "lockc_start";
const SAVES: &str = "lock_c01_saves";

pub(super) struct Link {
    squads: [i16; 15],
    volumes: [usize; 8],
}
pub(super) fn bind(cell: CellC, rows: &squads::Bindings<'_>) -> Result<Link> {
    let mut squads = [-1; 15];
    for (i, s) in cell.actors.squads.iter().enumerate() {
        squads[i] = *rows
            .squads
            .get(&s.index)
            .ok_or_else(|| invalid("missing Cell C squad"))?;
    }
    Ok(Link {
        squads,
        volumes: cell.volumes,
    })
}

impl Link {
    fn test(&self, n: &mut Syntax, i: usize) -> usize {
        checkpoint::volume_test(n, (VOLUMES[i], self.volumes[i] as u16))
    }
    fn wait(&self, t: &mut Thread<'_>, i: usize) {
        let test = self.test(t.n, i);
        t.action(21, "sleep_until", &[test]);
    }
    fn place(&self, t: &mut Thread<'_>, i: usize) {
        let action = squads::place_count(t.n, self.squads[i], NAMES[i], None);
        t.add(action);
    }
    fn living(&self, n: &mut Syntax, i: usize) -> usize {
        let arg = atom(n, 19, 19, NAMES[i], self.squads[i] as u32);
        let count = call(n, 326, "ai_living_count", 7, &[arg]);
        let one = atom(n, 7, 7, "", 1);
        call(n, 17, ">=", 5, &[count, one])
    }
    pub(super) fn append(&self, n: &mut Syntax, scripts: &mut Block, route: &Route) -> Result<()> {
        if scripts.bytes.len() != 16 * 0x28 {
            return Err(invalid("unexpected Cell C script base"));
        }
        let mut dispatch = Thread::new(n);
        dispatch.active(route.water.clone());
        dispatch.wake(SHORE, 17);
        dispatch.active(route.interior.clone());
        dispatch.wake(LOCK, 18);
        dispatch.switch((40, "zone_set:set_cell_c_int02"), route.rise);
        let dispatch = dispatch.root;

        let mut shore = Thread::new(n);
        let coop = call(shore.n, 569, "game_is_cooperative", 5, &[]);
        let solo = call(shore.n, 25, "not", 5, &[coop]);
        let save = call(shore.n, 588, "game_save", 4, &[]);
        shore.action(2, "if", &[solo, save]);
        shore.delay(1);
        for i in 0..4 {
            self.place(&mut shore, i)
        }
        self.wait(&mut shore, 0);
        self.place(&mut shore, 4);
        shore.delay(60);
        let entry = self.test(shore.n, 1);
        let left = self.living(shore.n, 13);
        let right = self.living(shore.n, 14);
        let either = call(shore.n, 6, "or", 5, &[entry, left, right]);
        shore.wait(either, 5);
        self.place(&mut shore, 5);
        self.place(&mut shore, 6);
        shore.save();
        let shore = shore.root;

        let mut lock = Thread::new(n);
        self.wait(&mut lock, 2);
        lock.wake("lock_c_elevator_setup", 20);
        lock.wake("lock_c_elevator_control", 21);
        self.wait(&mut lock, 3);
        lock.wake(SAVES, 19);
        self.wait(&mut lock, 4);
        for i in 7..11 {
            lock.delay(1);
            self.place(&mut lock, i);
        }
        let front = self.test(lock.n, 5);
        let side = self.test(lock.n, 6);
        let either = call(lock.n, 6, "or", 5, &[front, side]);
        lock.action(21, "sleep_until", &[either]);
        self.place(&mut lock, 11);
        self.place(&mut lock, 12);
        lock.wake("lockc02_start", 22);
        let lock = lock.root;

        // Only the recurring, volume-qualified request is independent
        // of task counts. The post-combat request needs both AI tasks.
        let entered = self.test(n, 7);
        let safe = call(n, 585, "game_safe_to_save", 5, &[]);
        let ready = call(n, 5, "and", 5, &[entered, safe]);
        let poll = atom(n, 7, 7, "", 5);
        let wait = call(n, 21, "sleep_until", 4, &[ready, poll]);
        let save = call(n, 588, "game_save", 4, &[]);
        let period = atom(n, 7, 7, "", 2700);
        let pause = call(n, 19, "sleep", 4, &[period]);
        let repeat = atom(n, 5, 5, "", 0);
        let body = call(n, 0, "begin", 5, &[wait, save, pause, repeat]);
        let saves = call(n, 21, "sleep_until", 4, &[body]);
        append_scripts(
            scripts,
            vec![
                (DISPATCH, 1, dispatch),
                (SHORE, 1, shore),
                (LOCK, 1, lock),
                (SAVES, 1, saves),
            ],
        )
    }
}
