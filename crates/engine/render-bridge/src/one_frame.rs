//! Build the views consumed by the native frame graph.

mod alternate;
mod attachments;
mod effects;
mod game;
mod hud;
mod late;
mod lights;
mod main_vis;
pub(crate) mod menu;
mod tail;
mod upkeep;

/// The texture camera's own bit in a view index (`game::texture_camera`).
pub(crate) use game::texture_camera::VIEW_BIT;

use engine::light_constants::Fpu;
use engine::view_records::{self as vr, Float};
use guest_layout::entry::{Cx, EntryError, Ret};
use guest_layout::points;
use hooks::Builder;
use engine::frame_ledger::{self as ledger, Step as Ft};
use hooks::render_rows::{self, At, Records};
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

/// A step of the main view's world pass, in the order [`MAIN_STEPS`] runs
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Reset,
    PoseGather,
    Gather,
    FirstPersonEffects,
    MainEffects,
    Attachments,
    LightFlares,
}

/// The order the main view's world pass runs. Both effects updates read the
/// visibility struct the gather publishes, so neither may precede it: the
/// struct's block is the physics heap's between frames, and the rows left
/// there name windows past the block.
const MAIN_STEPS: [Step; 7] = [
    Step::Reset,
    Step::PoseGather,
    Step::Gather,
    Step::FirstPersonEffects,
    Step::MainEffects,
    Step::Attachments,
    Step::LightFlares,
];

/// The HUD's steps for `render.scene` (`hud_<step>`).
pub fn hud_counters() -> Vec<(String, u64)> {
    hud::counters()
}

/// The main view's effects update for `render.scene`
/// (`scene_effect_*`).
pub fn effect_counters() -> Vec<(String, u64)> {
    effects::counters()
}

/// `render_views`' frame counter (`0x004ba034`, incremented at its
/// entry), which the tick reads.
pub const FRAME_COUNTER: u32 = 0x004b_a034;

/// Whether this frame's texture camera picture is in render target `0x12`
/// (`game::texture_camera`): what a cinematic screen's layer 3 samples as
/// engine texture 18, instead of the rasterizer default.
pub fn texture_camera_live() -> bool {
    game::texture_camera::live()
}

/// The scene's view index for the guest's `VIEW_INDEX` (`game::texture_camera::scene_view`).
pub fn scene_view(index: u32) -> u32 {
    game::texture_camera::scene_view(index)
}

/// Sets the texture camera's drawing flag, for tests of what files by view.
#[cfg(test)]
pub(crate) fn set_texture_view_for_test(on: bool) {
    game::texture_camera::set_drawing(on);
}

/// The local users from the Rust-owned player globals: guest memory's copy
/// is not kept once the sim owns the players.
fn sim_locals() -> vr::Locals {
    use guest_layout::Off;
    sim_bridge::frame_world::with_players(|state| {
        let m = sim_players::PlayersMem::new(state);
        let globals = guest_layout::global::PLAYER_GLOBALS
            .pointer(&m)
            .expect("one_frame: unreadable player globals pointer");
        let Some(globals) = globals else {
            return vr::Locals::NONE;
        };
        let word = |o: u32| Off::<u32>::new(o).read(&m, globals).expect("one_frame: unreadable player globals");
        vr::Locals {
            count: Off::<u16>::new(8).read(&m, globals).expect("one_frame: unreadable local user count") as i16,
            players: [0, 1, 2, 3].map(|i| word(0xc + 4 * i)),
        }
    })
}

async fn draw_record(
    cx: &Cx,
    addr: u32,
    fpu: Fpu,
    rows: hud::Rows<'_>,
    rt: &runtime::Runtime,
    cpu: &CpuAbi,
) -> Result<(), EntryError> {
    if cx.read(|m| m.u32(addr))? != 0 {
        let _t = ledger::time(Ft::Alternate);
        return alternate::draw(cx, addr, fpu).await;
    }
    texture_camera(cx, addr, fpu, rows, rt, cpu).await?;
    game_view(cx, addr, fpu, rows, rt, cpu, false).await
}

/// `0x00025820` for a game record: the texture camera's view, then its
/// colour copied into target `0x12` (`game::texture_camera`).
async fn texture_camera(
    cx: &Cx,
    addr: u32,
    fpu: Fpu,
    rows: hud::Rows<'_>,
    rt: &runtime::Runtime,
    cpu: &CpuAbi,
) -> Result<(), EntryError> {
    use game::texture_camera as camera;
    let t = ledger::time(Ft::TextureCamera);
    let wanted = cx.write(camera::wanted)?;
    let frame = match wanted {
        Some(wanted) => camera::frame(cx, wanted).await?,
        None => None,
    };
    if let Some(frame) = frame {
        let record = cx.write(|m| camera::build_record(m, addr, &frame))?;
        camera::set_drawing(true);
        // The view's own steps are timed as the game's.
        drop(t);
        let drawn = game_view(cx, record, fpu, rows, rt, cpu, true).await;
        camera::set_drawing(false);
        drawn?;
        let _t = ledger::time(Ft::TextureCamera);
        cx.write(camera::copy_to_target)?;
        return Ok(cx.write(camera::end)?);
    }
    camera::set_live(false);
    Ok(cx.write(camera::end)?)
}

/// `0x0002b790`: one game record's view, the texture camera's (`texture`)
/// or the game's own.
async fn game_view(
    cx: &Cx,
    addr: u32,
    fpu: Fpu,
    rows: hud::Rows<'_>,
    rt: &runtime::Runtime,
    cpu: &CpuAbi,
    texture: bool,
) -> Result<(), EntryError> {
    let t = ledger::time(Ft::Environment);
    game::environment(cx, addr).await?;
    drop(t);
    if cx.read(|m| game::drawn(m, addr))? {
        let stack = cx.entry().esp;
        let t = ledger::time(Ft::OpenView);
        let (key, camera) = cx.write(|m| game::open_view(m, addr, fpu, stack, texture))?;
        drop(t);
        let t = ledger::time(Ft::SceneSetup);
        let set_up = game::scene_setup(cx, addr, fpu).await?;
        drop(t);
        if set_up {
            // 0x2bd0f calls the loading draw before the world passes. Its AL
            // skips those passes; the HUD, fade and controller widgets follow.
            if !cx.write(|m| game::loading_view(m, key, camera))? {
                let mut visible = None;
                let mut first_person = 0;
                for step in MAIN_STEPS {
                    let _t = ledger::time(match step {
                        Step::Reset => Ft::Reset,
                        Step::PoseGather | Step::FirstPersonEffects => Ft::FirstPerson,
                        Step::Gather => Ft::Gather,
                        Step::MainEffects => Ft::MainEffects,
                        Step::Attachments => Ft::Attachments,
                        Step::LightFlares => Ft::LightFlares,
                    });
                    match step {
                        // The main view's list resets (0x40ec0..0x40ed8), which the
                        // first person's effects queue after in the original.
                        Step::Reset => cx.write(effects::reset_lists)?,
                        // The pose gather (0x3d2c0) runs after the first-person reset.
                        Step::PoseGather => crate::native_first_person::frame_prepare(cx).await?,
                        Step::Gather => visible = Some(cx.write(|m| game::gather_view(m, key, camera))?),
                        // The first person's effects (0x3fdf0 -> 0x174220(1)) read the
                        // struct the gather just published, and queue their sorted
                        // entries ahead of the main view's.
                        Step::FirstPersonEffects => {
                            crate::native_first_person::frame_effects(cx).await?;
                            first_person = cx.read(effects::sorted_end)?;
                        }
                        // The visibility pass's effects (0x40f18), after the clusters
                        // are marked: each system's per-view update queues its
                        // locations in the sorted list.
                        Step::MainEffects => effects::update(cx).await?,
                        // The attachment walk (0x40f04): each visible object's lens
                        // and light-volume attachments, submitted to the flares.
                        Step::Attachments => {
                            let gathered = visible.as_ref().expect("one_frame: the gather precedes the attachments");
                            attachments::submit(cx, &gathered.objects).await?;
                        }
                        // The late pass's light flares (0x2c340 at 0x2c15f), with
                        // the scene passes' third argument: each visible light's
                        // lens and light volume, then the sky's flares. After the
                        // attachments, before the flare query and the sorted draw.
                        Step::LightFlares => {
                            let gathered = visible.as_ref().expect("one_frame: the gather precedes the light flares");
                            let handles = cx.read(|m| {
                                Ok::<_, guest_layout::memory::MemFault>(if late::gate(m)? {
                                    Some(crate::native_lights::visible_handles(m, gathered.start, &gathered.clusters, &gathered.clip))
                                } else {
                                    None
                                })
                            })?;
                            if let Some(handles) = handles {
                                lights::submit(cx, &handles).await?;
                            }
                        }
                    }
                }
                let visible = visible.expect("one_frame: the main view gathers");
                // Headless (no GPU world host): the view gathers and its
                // effects update, but nothing is lit or drawn.
                if crate::native_world::has_host() {
                    let t = ledger::time(Ft::Lighting);
                    let records = game::sample_lighting(rt, cpu, &visible.objects, stack);
                    drop(t);
                    let t = ledger::time(Ft::DrawView);
                    cx.write(|m| game::draw_view(m, key, camera, fpu, stack, &visible, records.as_ref()))?;
                    drop(t);
                    let _t = ledger::time(Ft::EffectsDraw);
                    // The sorted dispatch's particle entries (0x1e370 ->
                    // 0x173c90): each makes its particle walk (0x175610).
                    effects::draw(cx, key.view, first_person, fpu).await?;
                }
            }
            let t = ledger::time(Ft::Player);
            alternate::player(cx, addr, fpu, rows).await?;
            drop(t);
        }
        let _t = ledger::time(Ft::AfterRecord);
        cx.write(game::pop_context)?;
    }
    if texture {
        return Ok(());
    }
    let _t = ledger::time(Ft::AfterRecord);
    Ok(cx.write(game::after_record)?)
}

/// The object copy is still private here. A pose write outside it faults,
/// including when the guest still holds an older copy of the same object.
struct PosePool<'a>(sim_objects::PoolMemMut<'a>);

impl guest_layout::GuestMemory for PosePool<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        guest_layout::Mem::read_bytes(&self.0, addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::Fault> {
        guest_layout::MemMut::write_bytes(&mut self.0, addr, data)
    }
}

fn pose_world(
    rt: &runtime::Runtime,
    guest: &dyn guest_layout::GuestMemory,
    world: &mut sim_bridge::frame_world::FrameWorld,
) {
    let _t = ledger::time(Ft::RowsStart);
    render_rows::run_poses(rt, guest, &mut PosePool(sim_objects::PoolMemMut::new(&mut world.objects)));
}

fn game_views(cpu: &mut CpuAbi, ctx: &mut ExecCtx, at: u32) -> Result<TransferAbi, GuestFault> {
    let float = Float {
        mxcsr: cpu.mxcsr,
        x87_control: cpu.x87.control,
        x87_tag: cpu.x87.tag,
    };
    let rt = std::sync::Arc::clone(ctx.runtime());
    let mut frame_cpu = *cpu;
    let sample_cpu = *cpu;
    let fpu = Fpu {
        mxcsr: cpu.mxcsr,
        x87_control: cpu.x87.control,
    };
    hooks::entry::start_with(cpu, ctx, at, |cx| {
        Box::pin(async move {
            // The frame reads its own copy of the sim's tables: the guest
            // arena as the last tick left it (a frame before the first tick,
            // or after guest writes outside one, reads it fresh, as the tick
            // does), with the poses the guest dirtied since the tick's end
            // built before the view records go below the entry stack and
            // before anything reads a pose (docs/engine/sim-bridge/sim-render-split.md,
            // "2. Node matrices", "The frame reads its own tables").
            let t = ledger::time(Ft::Import);
            sim_bridge::frame_world::FrameWorld::import(&cx).await?;
            drop(t);
            let mut world = sim_bridge::frame_world::FrameWorld::copy_timed();
            let frame = std::sync::Arc::get_mut(&mut world).expect("fresh frame copy");
            cx.read(|guest| pose_world(&rt, guest, frame));
            let _world = world.install();
            let t = ledger::time(Ft::ViewRecords);
            let call = cx.write(|m| {
                let built = vr::build(m, float, sim_locals())
                    .unwrap_or_else(|why| panic!("one_frame: view records: {}", why.name()));
                built
                    .proposal
                    .apply(m)
                    .expect("one_frame: unwritable view records");
                built.call
            });
            drop(t);
            let t = ledger::time(Ft::Begin);
            let suspended = upkeep::suspend_pool(&cx).await?;
            let result = async {
                upkeep::game_begin(&cx, &call).await?;
                let mut records = Records {
                    base: vr::RECORDS,
                    count: call.eax,
                };
                crate::frame_wait::begin_views();
                drop(t);
                let timed = |step, at, r: &mut Records| {
                    let _t = ledger::time(step);
                    render_rows::run(&rt, at, r);
                };
                timed(Ft::RowsStart, At::Start, &mut records);
                let result = async {
                    for i in 0..records.count {
                        let mut view = Records {
                            base: records.base + i * vr::RECORD_SIZE,
                            count: 1,
                        };
                        timed(Ft::RowsView, At::View, &mut view);
                        let rows = |at: At, r: &mut Records| render_rows::run(&rt, at, r);
                        let drawn = draw_record(&cx, view.base, fpu, &rows, &rt, &sample_cpu).await;
                        timed(Ft::RowsViewEnd, At::ViewEnd, &mut view);
                        drawn?;
                    }
                    let _t = ledger::time(Ft::Tail);
                    cx.write(|m| tail::finish(m, &mut frame_cpu))?;
                    cx.write(upkeep::finish)?;
                    Ok::<_, EntryError>(())
                }
                .await;
                timed(Ft::RowsEnd, At::End, &mut records);
                result
            }
            .await;
            if suspended {
                let _t = ledger::time(Ft::Tail);
                cx.write(upkeep::resume_pool)?;
            }
            cx.write(|m| m.set_u32(upkeep::VIEW_MODE, 0))?;
            result?;
            Ok(Ret::new(0, 0))
        })
    })
}

pub const GUEST_CALLS: &[u32] = &[upkeep::CACHE_RELEASE];
/// The main view's effects update's calls.
pub const EFFECT_CALLS: &[u32] = engine::render::light_gather::first_person_effects::GUEST_CALLS;
/// The sorted particle entries' draw calls (`effects::draw`).
pub const EFFECT_DRAW_CALLS: &[u32] = effects::GUEST_CALLS;
/// The object attachment walk's call (`attachments::submit`).
pub const ATTACHMENT_CALLS: &[u32] = &[attachments::SUBMIT];
/// The late pass's light flares' calls (`lights::submit`).
pub const LIGHT_FLARE_CALLS: &[u32] = lights::GUEST_CALLS;

/// Places the four entries, each replacing its guest body.
pub fn install(b: &mut Builder) {
    b.raw()
        .implement(
            &points::RENDER_GAME_VIEWS,
            "one_frame: the game views",
            game_views,
        )
        .replaces_guest();
    b.calls_guest_slice(GUEST_CALLS);
    b.calls_guest_slice(EFFECT_CALLS);
    b.calls_guest_slice(EFFECT_DRAW_CALLS);
    b.calls_guest_slice(ATTACHMENT_CALLS);
    b.calls_guest_slice(LIGHT_FLARE_CALLS);
    b.calls_guest_slice(alternate::GUEST_CALLS);
    b.calls_guest_slice(hud::GUEST_CALLS);
    b.calls_guest_slice(hud::MARKER_CALLS);
    b.calls_guest_slice(game::GUEST_CALLS);
    menu::install(b);
    b.raw()
        .implement_async(
            &points::RENDER_SIDE_VIEW,
            "one_frame: the side view",
            |cx| Box::pin(game::side(cx)),
        )
        .replaces_guest();
}

#[cfg(test)]
mod order {
    use super::{MAIN_STEPS, Step};

    #[test]
    fn native_extraction_reads_the_posed_frame_and_leaves_the_tick_alone() {
        use guest_layout::{Object, testing::FakeGuest};
        use sim_bridge::frame_world::FrameWorld;
        use std::sync::Arc;

        const BODY: u32 = 0x20000;
        const OFFSET: usize = 0x200;
        const POSITION: usize = OFFSET + 0x28;
        let mut body = vec![0; OFFSET + frame_scene::NODE_MATRIX_SIZE];
        let size = Object::NODES_SIZE.offset as usize;
        body[size..size + 2].copy_from_slice(&(frame_scene::NODE_MATRIX_SIZE as u16).to_le_bytes());
        let offset = Object::NODES_OFFSET.offset as usize;
        body[offset..offset + 2].copy_from_slice(&(OFFSET as u16).to_le_bytes());
        let mut tick = sim_objects::ObjectTable::default();
        let handle = tick
            .alloc(sim_objects::ObjectRecord {
                body_addr: BODY,
                body_size: body.len() as u16,
                body,
                ..Default::default()
            })
            .unwrap();
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry
            .add(&hooks::from_fn("pose-test", |b| {
                b.render_poses("move one node", move |_, pool| {
                    assert!(pool.set_f32(0x1000, 1.0).is_err());
                    let (_, body) =
                        guest_layout::view::objects::get(pool, guest_layout::DatumHandle(handle.raw()))
                            .unwrap()
                            .unwrap();
                    pool.set_f32(body.addr + POSITION as u32, 7.0).unwrap();
                });
                Ok(())
            }))
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let mut dispatch = runtime::Dispatch::default();
        dispatch.set_plan_data(Arc::new(plan.render_rows));
        let rt = runtime::Runtime::new(runtime::Guest::new(), dispatch);
        let mut frame = FrameWorld {
            objects: tick.frame_copy(),
            players: Default::default(),
        };
        let guest = FakeGuest::new();
        super::pose_world(&rt, &guest, &mut frame);
        let _installed = Arc::new(frame).install();
        for _ in 0..2 {
            crate::sim_view::with_sim_owned(&guest, |mem| {
                struct Read<'a>(&'a dyn guest_layout::GuestMemory);
                impl scene_extract::GuestRead for Read<'_> {
                    fn read_u32(&self, addr: u32) -> Option<u32> {
                        self.0.u32(addr).ok()
                    }
                    fn with_sim_objects(&self, f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
                        crate::sim_view::with_objects_of(self.0, f)
                    }
                }
                let drawn = scene_extract::layout::objects::read_object_unlit(&Read(mem), handle.raw()).unwrap();
                assert_eq!(drawn.nodes[0].position[0], 7.0);
            });
        }
        assert_eq!(
            tick.get(handle).unwrap().body[POSITION..POSITION + 4],
            0.0f32.to_le_bytes()
        );
    }

    fn at(step: Step) -> usize {
        MAIN_STEPS.iter().position(|&s| s == step).unwrap()
    }

    #[test]
    fn the_effects_run_after_the_gather_publishes_the_visibility_struct() {
        assert!(at(Step::Gather) < at(Step::FirstPersonEffects));
        assert!(at(Step::Gather) < at(Step::MainEffects));
        assert!(at(Step::Reset) < at(Step::FirstPersonEffects));
        assert!(at(Step::PoseGather) < at(Step::FirstPersonEffects));
        assert!(at(Step::FirstPersonEffects) < at(Step::MainEffects));
        assert!(at(Step::Gather) < at(Step::Attachments));
        assert!(at(Step::Attachments) < at(Step::LightFlares));
    }
}
