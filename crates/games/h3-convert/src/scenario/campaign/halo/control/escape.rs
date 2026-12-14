//! Activation's gameplay branch and the first escape door. The voice and
//! objective waits run independently of the live mission dispatch.
use super::*;

impl Writer<'_> {
    fn await_position(&mut self, door: usize, position: f32) {
        let wait = self.command(21, "sleep_until");
        let (test, args) = self.call(wait, 13, "=", 5);
        let (get, head) = self.call(args, 257, "device_get_position", 6);
        self.machine(head, door, 54);
        self.real(get, position);
        self.poll(test, 0);
    }

    fn after_activation(&mut self) {
        self.sleep(1);
        let teams = ["", "player", "human", "covenant"];
        for (op, name) in [(310, "ai_allegiance_remove"), (309, "ai_allegiance")] {
            for (left, right) in [(3, 1), (1, 3), (2, 1), (1, 2), (3, 2), (2, 3)] {
                let head = self.command(op, name);
                let first = self.literal(head, 45, 45, teams[left], 0xffff_0000 | left as u32);
                self.literal(first, 45, 45, teams[right], 0xffff_0000 | right as u32);
            }
            self.sleep(1);
        }
        self.device(3, 258, 0.);
        let head = self.command(2, "if");
        let branch = self.tail;
        let (test, arg) = self.call(head, 25, "not", 5);
        self.call(arg, 569, "game_is_cooperative", 5);
        let (solo, body) = self.call(test, 0, "begin", 4);
        self.tail = body;
        self.place(2);
        for (op, name) in [(293, "ai_cannot_die"), (317, "ai_force_active")] {
            let head = self.command(op, name);
            let ai = self.literal(head, 19, 19, SQUADS[2], self.room.actors[2] as u32);
            self.literal(ai, 5, 5, "", 1);
        }
        self.tail = solo;
        self.device(2, 254, 1.);
        self.tail = branch;
        self.sleep(120);
    }

    pub(super) fn escape(&mut self, slot: u32) -> usize {
        self.after_activation();
        self.tail = fade::wake(self.n, self.tail, THREADS_OUT[1], slot);
        // Only insertion zero is linked. Reaching the activation tail is
        // cin_johnson_dead. Keep the independent Spark count live, even
        // though this script never places the combat Monitor itself.
        let wait = self.command(21, "sleep_until");
        let (test, arg) = self.call(wait, 16, "<", 5);
        let (count, head) = self.call(arg, 326, "ai_living_count", 7);
        self.squad(head, 3);
        self.literal(count, 7, 7, "", 1);
        self.poll(test, 0);
        self.tail = save(self.n, self.tail);
        self.tail = checkpoint::objective(self.n, self.tail, GLOBALS[1], CONTROL, 70, false);
        self.await_position(3, 0.);
        for i in [4, 5] {
            self.device(i, 258, 1.);
            self.device(i, 254, 0.);
        }
        self.tail = fade::wake(self.n, self.tail, THREADS_OUT[2], slot + 1);
        self.device(2, 256, 1.);
        self.await_position(2, 1.);
        self.device(2, 254, 0.);

        // Co-op has already powered the door. Never let a late dialogue
        // wake re-energise it after the full-travel lock.
        let (revive, head) = self.n.typed_call(0, "begin", 4);
        self.tail = head;
        for ticks in [120, 10, 10] {
            self.sleep(ticks);
        }
        let head = self.command(2, "if");
        let (solo, arg) = self.call(head, 25, "not", 5);
        self.call(arg, 569, "game_is_cooperative", 5);
        self.tail = solo;
        self.device(2, 254, 1.);
        revive
    }
}
