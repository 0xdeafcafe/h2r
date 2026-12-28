//! Whether the machine has room for a game nobody has asked for yet
//! (docs/apps/studio/level-view.md, "What needs the game"): numbers in, a
//! reason to wait out.

use std::time::{Duration, Instant};

use host_shell::Machine;

const GIB: u64 = 1 << 30;

/// Memory that has to be free, whatever the machine: a game with a level
/// in, and what it takes to read one.
pub const FREE: u64 = 4 * GIB;
/// And of the machine's own, so that a big one keeps its room.
pub const FREE_PART: u64 = 4;
/// Busier than this over all its cores, the machine has work.
pub const LOAD: f32 = 0.5;
/// How long nothing has been touched.
pub const STILL: Duration = Duration::from_secs(8);
/// How long the whole picture of the level has been there.
pub const WHOLE: Duration = Duration::from_secs(10);

/// What the user is doing in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    /// When the mouse or a key last did something.
    last: Option<Instant>,
    /// A button is held, a drag is under way or a field takes text.
    busy: bool,
}

impl Hand {
    /// Once a frame.
    pub fn note(&mut self, now: Instant, touched: bool, busy: bool) {
        if touched || busy || self.last.is_none() {
            self.last = Some(now);
        }
        self.busy = busy;
    }

    /// A key went down: typing, whatever takes it.
    pub fn key(&mut self, now: Instant) {
        self.last = Some(now);
    }

    /// When the hand last did something; `now` while a button is held or a
    /// field takes text. None before the first frame.
    pub fn touched(&self, now: Instant) -> Option<Instant> {
        if self.busy { Some(now) } else { self.last }
    }

    fn still(&self, now: Instant) -> bool {
        !self.busy && self.last.is_none_or(|at| now.saturating_duration_since(at) >= STILL)
    }
}

/// Why the machine has no room for another game now. What the system does
/// not say is no reason.
pub fn full(machine: &Machine) -> Option<&'static str> {
    let memory = &machine.memory;
    if machine.short_of_memory() {
        return Some("The machine is short of memory");
    }
    let least = memory.total.map_or(FREE, |total| FREE.max(total / FREE_PART));
    if memory.free.is_some_and(|free| free < least) {
        return Some("The machine has too little memory free");
    }
    machine.load.is_some_and(|load| load > LOAD).then_some("The machine is busy")
}

/// Why the game does not warm up now; `whole` is how long the level's whole
/// picture has been on show.
pub fn warm_up(machine: &Machine, hand: &Hand, whole: Option<Duration>, now: Instant) -> Option<&'static str> {
    if whole.is_none_or(|t| t < WHOLE) {
        return Some("The level's picture has just come");
    }
    if !hand.still(now) {
        return Some("You are working");
    }
    if machine.power.saving {
        return Some("The machine saves power");
    }
    if machine.power.battery {
        return Some("The machine runs from its battery");
    }
    full(machine)
}

/// The most matches that are ever played at once.
const MATCHES: usize = 8;

/// How many matches with no picture there is room for at once, one at the
/// least: on half of the cores, and in the memory over what the machine
/// keeps free. `each` is what one was seen to hold; before one was seen it
/// is taken to need what a game with a picture does. A machine with no
/// room plays them one after the other.
pub fn matches(machine: &Machine, each: Option<u64>) -> usize {
    if full(machine).is_some() {
        return 1;
    }
    let most = (machine.cores as usize / 2).clamp(1, MATCHES);
    let Some(free) = machine.memory.free else { return most.min(2) };
    let each = each.unwrap_or(FREE).max(1);
    usize::try_from(free.saturating_sub(FREE) / each).unwrap_or(most).clamp(1, most)
}

/// Has `cmd` and what it starts ask for the processor after whoever works in
/// the window.
pub fn politely(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        const NICE: i32 = 10;
        // SAFETY: one system call between fork and exec, which takes numbers
        // alone.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        /// `BELOW_NORMAL_PRIORITY_CLASS`.
        const BELOW_NORMAL: u32 = 0x4000;
        std::os::windows::process::CommandExt::creation_flags(cmd, BELOW_NORMAL);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = cmd;
}

/// How long a game that nothing needs stays.
pub const UNUSED: Duration = Duration::from_secs(5 * 60);
/// The same on a machine that is short of memory.
pub const PRESSED: Duration = Duration::from_secs(20);

/// How long nothing has to have needed the game before it ends.
pub fn lets_go_after(machine: &Machine) -> Duration {
    if machine.short_of_memory() { PRESSED } else { UNUSED }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use host_shell::{Heat, Memory, Power, Pressure};

    pub(in crate::play) fn quiet() -> Machine {
        Machine {
            cores: 10,
            load: Some(0.1),
            memory: Memory { total: Some(32 * GIB), free: Some(20 * GIB), pressure: Pressure::Normal },
            power: Power::default(),
            heat: Heat::Fine,
        }
    }

    fn off(machine: Machine) -> Option<&'static str> {
        let now = Instant::now();
        warm_up(&machine, &Hand::default(), Some(WHOLE), now)
    }

    #[test]
    fn a_quiet_machine_with_room_warms_the_game() {
        assert_eq!(off(quiet()), None);
        // What a system does not say is no reason to wait.
        assert_eq!(off(Machine { cores: 4, ..Machine::default() }), None);
    }

    #[test]
    fn a_machine_with_work_or_little_room_does_not() {
        assert!(off(Machine { load: Some(0.8), ..quiet() }).is_some());
        assert!(off(Machine { power: Power { battery: true, ..Power::default() }, ..quiet() }).is_some());
        assert!(off(Machine { power: Power { saving: true, ..Power::default() }, ..quiet() }).is_some());
        let memory = |total, free, pressure| Machine { memory: Memory { total: Some(total * GIB), free: Some(free * GIB), pressure }, ..quiet() };
        assert!(off(memory(32, 20, Pressure::High)).is_some());
        assert!(off(memory(8, 3, Pressure::Normal)).is_some(), "the least there has to be");
        assert!(off(memory(64, 10, Pressure::Normal)).is_some(), "a quarter of a big one");
        assert_eq!(off(memory(8, 4, Pressure::Normal)), None);
    }

    #[test]
    fn as_many_matches_are_played_as_there_is_room_for() {
        let with = |cores, free| Machine { cores, memory: Memory { free: Some(free * GIB), ..quiet().memory }, ..quiet() };
        assert_eq!(matches(&with(10, 20), None), 4, "each taken to be a whole game");
        assert_eq!(matches(&with(10, 20), Some(GIB)), 5, "half of the cores");
        assert_eq!(matches(&with(32, 30), Some(GIB)), MATCHES);
        assert_eq!(matches(&with(1, 30), Some(GIB)), 1);
        assert_eq!(matches(&with(10, 2), Some(GIB)), 1, "no room: one after the other");
        assert_eq!(matches(&Machine { load: Some(0.9), ..quiet() }, Some(GIB)), 1);
        assert_eq!(matches(&Machine { cores: 8, ..Machine::default() }, None), 2, "a system that does not say");
    }

    /// Never while the user drags or types, nor right after, nor before the
    /// picture they look at is whole.
    #[test]
    fn the_user_goes_first() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let asks = |hand: &Hand, now| warm_up(&quiet(), hand, Some(WHOLE), now);
        let mut hand = Hand::default();
        hand.note(at(0), true, false);
        assert!(asks(&hand, at(1)).is_some());
        assert_eq!(asks(&hand, at(20)), None);
        hand.note(at(30), false, true);
        assert!(asks(&hand, at(300)).is_some(), "a drag held for minutes");
        hand.note(at(299), false, true);
        hand.note(at(300), false, false);
        assert!(asks(&hand, at(303)).is_some(), "just let go");
        assert_eq!(asks(&hand, at(310)), None);
        assert!(warm_up(&quiet(), &Hand::default(), Some(Duration::from_secs(1)), t0).is_some());
        assert!(warm_up(&quiet(), &Hand::default(), None, t0).is_some());
    }

    #[test]
    fn a_machine_short_of_memory_lets_the_game_go_sooner() {
        let mut machine = quiet();
        assert_eq!(lets_go_after(&machine), UNUSED);
        machine.memory.pressure = Pressure::High;
        assert_eq!(lets_go_after(&machine), PRESSED);
    }
}
