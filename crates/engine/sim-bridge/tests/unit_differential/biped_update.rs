//! The outer `dd360` differential stops at the four movement kernels, fall
//! impact, the seat update and exit, the state 3 turn and the post-state
//! query on both sides. Their sim_biped differentials compare the bodies
//! and nested calls against the XBE. Other calls, guest frames and objects
//! use BipedCalls.

use guest_layout::entry::{Cx, EntryFuture, GuestCall, Ret};
use sim_bridge::sim_biped::BipedCalls;
use sim_objects::ObjectTable;
use sim_objects::biped::{BipedHost, update};
use sim_objects::biped_leaves::KindIds;

pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.arg(0)?;
        let mut host = Outer {
            live: BipedCalls::new(cx.clone(), object),
            cx,
        };
        let did = update::update(&mut host, object).await;
        host.live.finish();
        Ok(Ret::new(u32::from(did), 4))
    })
}

struct Outer {
    live: BipedCalls,
    cx: Cx,
}

impl Outer {
    // These seeded stubs only inspect the arguments and request words
    // already on the guest stack. None reads or mutates an object.
    async fn movement<const N: usize>(&mut self, target: u32, args: [u32; N]) -> bool {
        let regs = self.cx.call(GuestCall::new(target).args(args)).await.expect("movement stub");
        regs.eax as u8 != 0
    }
}

macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) $(-> $result:ty)?;)*) => {
        $(async fn $name(&mut self, $($arg: $ty),*) $(-> $result)? {
            self.live.$name($($arg),*).await
        })*
    };
}

impl BipedHost for Outer {
    async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32) {
        // e4554 (walking), e466a (fall) and e4d75 (animation) all use
        // marker slot 2. The outer comparison checks the kind and weight
        // even when the effect would fail the impact kernel's gates.
        let impact = GuestCall::new(0xe4d90).edx(2).args([object, kind, weight]);
        self.cx.call(impact).await.expect("fall impact stub");
    }

    async fn facing_update(&mut self, object: u32, record: u32) -> bool {
        self.movement(0xe01d0, [object, record]).await // dd671
    }

    async fn movement_input(&mut self, object: u32, out: u32) {
        self.movement(0xdc5c0, [object, out]).await; // dd67e
    }

    async fn movement_step(&mut self, object: u32, record: u32, out: u32, _: &KindIds) -> bool {
        self.movement(0xe24f0, [object, record, out]).await // dd6a6
    }

    async fn state3_step(&mut self, object: u32) -> bool {
        self.movement(0xe0ef0, [object]).await // dd6b9
    }

    // BipedCalls runs these four as kernels in place; the lifted `dd360`
    // still calls them, so both sides stop at the seeded stubs. Their own
    // differentials are `sim_biped::callees_tests`.
    async fn seat_update(&mut self, object: u32) {
        self.live.guest("seat update stub", GuestCall::new(0xe3380).args([object])).await;
    }

    async fn seat_exit(&mut self, object: u32) {
        self.live.guest("seat exit stub", GuestCall::new(0xe3700).eax(object)).await;
    }

    async fn state3_turn(&mut self, object: u32) {
        self.live.guest("state 3 turn stub", GuestCall::new(0xe3910).eax(object)).await;
    }

    async fn post_state(&mut self, object: u32) -> bool {
        self.live.guest("post state stub", GuestCall::new(0x113e40).eax(object)).await.eax as u8 != 0
    }

    fn read8(&self, addr: u32) -> u8 {
        self.live.read8(addr)
    }
    fn read16(&self, addr: u32) -> u16 {
        self.live.read16(addr)
    }
    fn read32(&self, addr: u32) -> u32 {
        self.live.read32(addr)
    }
    fn write8(&mut self, addr: u32, v: u8) {
        self.live.write8(addr, v)
    }
    fn write16(&mut self, addr: u32, v: u16) {
        self.live.write16(addr, v)
    }
    fn write32(&mut self, addr: u32, v: u32) {
        self.live.write32(addr, v)
    }
    fn table(&self) -> &ObjectTable {
        self.live.table()
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        self.live.table_mut()
    }
    fn frame(&mut self, bytes: u32) -> u32 {
        self.live.frame(bytes)
    }

    forward! {
        action_callback(callback: u32, object: u32, index: u32) -> bool;
        request_handler(handler: u32, object: u32, request: [u32; 8]) -> (u8, u32);
        enter_state(object: u32, state: u32);
        animation_start(block: u32, name: u32, args: [u32; 5]) -> u8;
        channels_reset(object: u32);
        block_busy(block: u32) -> bool;
        object_rate(object: u32, rate: u32);
        channels_update(object: u32);
        timer_unwake(object: u32);
        root_velocity(object: u32) -> [u32; 3];
        look_marker(object: u32, body: u32, matrices: u32, name: u32, position: [u32; 3]) -> (bool, [u32; 3]);
        look_clamp(object: u32, aim: [u32; 3]) -> [u32; 3];
        crouch_rate(actor: u32, actors: u32, rate: u32) -> u32;
        jump(object: u32, body: u32) -> bool;
        contact_accepts(contact: u32) -> u32;
        contact_notice(object: u32, contact: u32);
        contact_target(object: u32) -> bool;
        root(object: u32) -> u32;
        ai_hook(object: u32) -> bool;
        damage_packet(object: u32, effect: u32, record: u32);
        velocity_at(object: u32, out: u32);
        set_velocity(object: u32, linear: u32);
        clamp_velocity(object: u32, velocity: u32);
        settle(object: u32);
        wake(object: u32);
        wake_for_post(object: u32);
        component_update(component: u32, object: u32) -> bool;
        world_position(object: u32, out: u32);
        physics_step(record: u32, out: u32, state: u32);
        contact_shape(object: u32, key: u32) -> Option<u32>;
        landing_gate(component: u32, speed: u32) -> bool;
        contact_orient(vector: u32, basis: u32);
        actor_speed(actor: u32) -> u32;
        collision_query(flags: u32, start: u32, delta: u32, out: u32) -> bool;
        stuck_report(object: u32);
        world_matrix(object: u32, out: u32);
        physics_prepare(record: u32, state: u32, supported: bool, args: [u32; 10]);
        body_velocity(index: u32, component: u32, out: u32);
        normalize(vector: u32) -> u32;
        move_vectors(out: u32, up: u32, state: u32, forward: u32);
        animation_request(object: u32, record: u32, out: u32);
        animation_ready(object: u32, request: u32, name: u32) -> bool;
        entity_event(entity: u32, flags: u32);
        unit_animation(object: u32, request: u32) -> bool;
    }
}
