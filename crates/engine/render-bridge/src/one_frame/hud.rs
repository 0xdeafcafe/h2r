//! A local user's HUD in Rust: the work of `0x001917eb` and of the HUD
//! render it jumps to, `0x0013954b` (docs/engine/native-render/ui/native-hud-overlay.md,
//! "The HUD draw in Rust"). Neither guest body runs.
//!
//! | Guest | Rust |
//! |---|---|
//! | `0x001917eb`: the unit's navpoints (`0x0019188c`, `0x0024da7d`) and the messages (`0x0024cf66`) | the same tests, then the same calls |
//! | the teammates' markers `0x00192129` (their bitmap draw `0x0013e703` reached `0x00052040` and D3D) | [`markers`]: the walk and the calls, the quads the overlay's |
//! | HUD hidden (`HUD_SHOWN` false): `0x0013ac42` | the same |
//! | the player visibility gate and the HUD fade scale | [`fade`] reads the game engine's fade state and the caller stores the scale |
//! | `LAYER_BEGIN` `0x00044370` and `LAYER_END` `0x000445d0` (the restore-stipple `SetStipple`) | not made: the HUD's draws are the scene overlay's |
//! | the record (`0x0013992a`) and its definitions (`HUD_DEFINITIONS`) | the record fill, then [`native_hud::walk_definitions`] |
//! | the motion sensor's anchor and point (`0x0013a690`, `0x001396c7`, `0x0047ff40`) | the calls, the point in Rust ([`sensor_point`]), the render rows around it |
//! | the sensor (`HUD_SENSOR_DRAW`), the engine's HUD (`0x0015ea50`), the indicators (`0x00200462`), the training text (`0x001e6fe0`), the black overlay (`HUD_BLACK_OVERLAY`) | the calls: their draws are Rust's (the sensor, shader quads, strings and screen rectangles) |
//! | `[[0x00510c4c] + 0x1bc] = 0` | the same |
//!
//! The calls keep their frames under [`FRAME`] bytes of the entry's stack,
//! where the record and the sensor's point live.

use engine::light_constants::Fpu;
use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{HUD_BLACK_OVERLAY, HUD_SENSOR_DRAW, HUD_SHOWN};
use hooks::render_rows::{At, Records};
use sim_core::det::Fp;

use crate::native_hud::{self, definitions, walk};

mod fade;
mod markers;
pub(crate) use markers::GUEST_CALLS as MARKER_CALLS;

/// What the HUD did, by step (`render.scene`: `hud_<step>`): why it drew
/// nothing, or how far it went.
static STEPS: std::sync::Mutex<std::collections::BTreeMap<String, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn step(step: impl Into<String>) {
    *STEPS.lock().unwrap_or_else(|e| e.into_inner()).entry(step.into()).or_default() += 1;
}

/// `hud_<step>`: `frames` (a user's HUD asked for), `no_unit` and
/// `unit_not_shown` (the navpoints stop),
/// `hidden_camera_<kind>` (`HUD_SHOWN` false, with the user's camera
/// kind), `widgets_faded`, `widgets`, `record_fresh`,
/// `sensor`.
pub fn counters() -> Vec<(String, u64)> {
    STEPS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, &n)| (format!("hud_{k}"), n)).collect()
}

/// The user's camera kind (`+0xc` of its record in the table at
/// `0x004e8c44`, `0x140` bytes each: the camera update's address), or
/// `u32::MAX` when it does not read. `0x00155760` answers from it.
fn camera_kind(mem: &dyn GuestMemory, user: u32) -> u32 {
    mem.u32(0x004e_8c44u32.wrapping_add(user.wrapping_mul(0x140)).wrapping_add(0xc)).unwrap_or(u32::MAX)
}

/// The local user whose HUD is drawn.
const DRAW_USER: u32 = 0x004b_9ed8;
/// The HUD's gates: navpoints at `+0`, messages at `+2`.
const HUD_GATE: u32 = 0x0051_0c98;
/// The players' table: its data at `+0x44`, a player's record `0x21c` bytes.
const PLAYERS: u32 = 0x004e_8c24;
/// The UI globals' HUD scale (`f32`).
const UI_SCALE: u32 = 0x1d8;
/// The four users' HUD scales (`f32`).
const SCALES: u32 = 0x004e_69c0;
/// A record's sensor word: the sensor draws when it is -1.
const RECORD_SENSOR: u32 = 0x3c;
/// The screen slots' sensor offsets, two `i16` a slot.
const SENSOR_OFFSETS: u32 = 0x0047_ff40;
/// The sensor's anchor: bottom left.
const SENSOR_ANCHOR: u32 = 2;
/// The screen slot table the sensor's slot is looked up in.
const SENSOR_SLOTS: u32 = 4;
/// The layer `0x00044370` would open for the HUD; the record fill's EDI.
const HUD_LAYER: u32 = 0x18;

const USER_PLAYER: u32 = 0x0014_de70;
const USER_MODE: u32 = 0x0015_5760;
const NAVPOINTS: u32 = 0x0019_188c;
const NAVPOINT_LABELS: u32 = 0x0024_da7d;
const MESSAGES: u32 = 0x0024_cf66;
const HIDDEN: u32 = 0x0013_ac42;
/// Whether a game engine runs (`[0x0055e4d0 + 4 * [[0x004e9ae8] + 0xc14]]`
/// not null).
const ENGINE_RUNNING: u32 = 0x0015_dea0;
/// Whether the player's HUD shows through the engine's black overlay: 0
/// only when the player's spawn fade is full (1.0 or more); 1 with no
/// engine or no player.
const HUD_THROUGH_FADE: u32 = 0x0016_1b60;
const RECORD_FILL: u32 = 0x0013_992a;
const SENSOR_SHOWN: u32 = 0x0015_fef0;
const SENSOR_SLOT: u32 = 0x0013_a690;
const ANCHOR: u32 = 0x0013_96c7;
const ENGINE_HUD: u32 = 0x0015_ea50;
const INDICATORS: u32 = 0x0020_0462;
const TRAINING: u32 = 0x001e_6fe0;

pub(super) const GUEST_CALLS: &[u32] = &[
    USER_PLAYER,
    USER_MODE,
    NAVPOINTS,
    NAVPOINT_LABELS,
    MESSAGES,
    HUD_SHOWN.base,
    HIDDEN,
    ENGINE_RUNNING,
    HUD_THROUGH_FADE,
    RECORD_FILL,
    SENSOR_SHOWN,
    SENSOR_SLOT,
    ANCHOR,
    HUD_SENSOR_DRAW.base,
    ENGINE_HUD,
    INDICATORS,
    TRAINING,
    HUD_BLACK_OVERLAY.base,
];

/// Bytes under the entry's stack the HUD keeps: the record, the sensor's
/// anchor and point, and below them the walks' free stack.
pub(super) const FRAME: u32 = 0x300;
const RECORD_AT: u32 = 0x280;
const ANCHOR_AT: u32 = 0x290;
const POINT_AT: u32 = 0x298;

/// The render rows the HUD runs ([`At::Hud`] and the rest), as
/// `hooks::render_rows::run` runs them.
pub(super) type Rows<'a> = &'a (dyn Fn(At, &mut Records) + Send + Sync);

fn call(target: u32) -> GuestCall {
    GuestCall::new(target).reserve(FRAME)
}

/// `cvttss2si`: toward zero, out of range the integer indefinite.
fn truncate(v: f32) -> i32 {
    if v.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&v) {
        i32::MIN
    } else {
        v as i32
    }
}

/// The sensor's point (`0x00139630`..`0x0013967a`): the slot's offset plus
/// the anchor, less the window's top left, each truncated to `i16`.
pub(super) fn sensor_point(mem: &dyn GuestMemory, slot: u32, anchor: [f32; 2]) -> Result<[i16; 2], MemFault> {
    let at = SENSOR_OFFSETS.wrapping_add(slot.wrapping_mul(4));
    let offset = [m16(mem, at)?, m16(mem, at + 2)?];
    let window = scene_extract::hud::WINDOW;
    let corner = [m16(mem, window + 2)?, m16(mem, window)?];
    Ok([0, 1].map(|k| truncate(f32::from(offset[k]) + anchor[k] - f32::from(corner[k])) as i16))
}

fn m16(mem: &dyn GuestMemory, at: u32) -> Result<i16, MemFault> {
    mem.u16(at).map(|v| v as i16)
}

/// The HUD of the view at `view` for its user, inside the HUD's scope and
/// its [`At::Hud`] and [`At::HudEnd`] rows.
pub(super) async fn draw(cx: &Cx, view: u32, fpu: Fpu, rows: Rows<'_>) -> Result<(), EntryError> {
    let user = cx.read(|m| m.u32(DRAW_USER))?;
    step("frames");
    let stack = cx.entry().esp;
    let mut records = Records { base: view, count: user };
    cx.write(|m| native_hud::hud_scope(m, true, stack));
    rows(At::Hud, &mut records);
    let drawn = async {
        navpoints(cx, user, fpu).await?;
        render(cx, fpu, rows).await
    }
    .await;
    cx.write(|m| native_hud::hud_scope(m, false, stack));
    rows(At::HudEnd, &mut records);
    drawn
}

/// `0x001917eb` before its jump: the unit's navpoints, the teammates'
/// markers and the messages.
async fn navpoints(cx: &Cx, user: u32, fpu: Fpu) -> Result<(), EntryError> {
    let player = cx.call(call(USER_PLAYER).ecx(user)).await?.eax;
    if player == u32::MAX {
        step("no_unit");
        return Ok(());
    }
    if !cx.read(|m| fade::should_render(m, Datum(player), &mut Fp::modeled(fpu.mxcsr)))? {
        step("unit_not_shown");
        return Ok(());
    }
    let mode = cx.call(call(USER_MODE).eax(user)).await?.eax as u16;
    let index = (player & 0xffff).wrapping_mul(0x21c);
    let gate = cx.read(|m| m.u32(HUD_GATE))?;
    if cx.read(|m| m.u8(gate))? != 0 {
        let near = !matches!(mode, 2 | 3)
            && cx.read(|m| {
                let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
                m.u32(data.wrapping_add(0x2c).wrapping_add(index))
            })? != u32::MAX;
        cx.call(call(NAVPOINTS).ebx(u32::from(near)).esi(index).edi(user).args([user])).await?;
        if near {
            markers::teammates(cx, user, fpu).await?;
            cx.call(call(NAVPOINT_LABELS).ecx(user)).await?;
        }
    }
    let gate = cx.read(|m| m.u32(HUD_GATE))?;
    if cx.read(|m| m.u8(gate.wrapping_add(2)))? != 0 {
        cx.call(call(MESSAGES).args([user])).await?;
    }
    Ok(())
}

/// The HUD render `0x0013954b`.
async fn render(cx: &Cx, fpu: Fpu, rows: Rows<'_>) -> Result<(), EntryError> {
    if cx.call(call(HUD_SHOWN.base)).await?.eax as u8 == 0 {
        let user = cx.read(|m| m.u32(DRAW_USER))?;
        let kind = cx.read(|m| camera_kind(m, user));
        step(format!("hidden_camera_{kind:x}"));
        cx.call(call(HIDDEN).edx(user)).await?;
        return Ok(());
    }
    let user = cx.read(|m| m.u32(DRAW_USER))?;
    let player = cx.call(call(USER_PLAYER).ecx(user)).await?.eax;
    let scale = cx.read(|m| fade::fade_scale(m, user as i32, &mut Fp::modeled(fpu.mxcsr)))?;
    // `0x0013957a` and `0x00139296`: the scale times the UI's, kept for
    // users 0 to 3.
    cx.write(|m| {
        let ui = m.u32(definitions::UI)?;
        let scale = scale * m.f32(ui.wrapping_add(UI_SCALE))?;
        if (0..4).contains(&(user as i32)) {
            m.set_u32(SCALES + 4 * user, scale.to_bits())?;
        }
        Ok::<_, MemFault>(())
    })?;
    // `0x00139596`..`0x001395a9`: the widgets are left out only when an
    // engine runs and the player's view is faded to black.
    let engine = cx.call(call(ENGINE_RUNNING)).await?.eax as u8 != 0;
    let through_fade = engine && cx.call(call(HUD_THROUGH_FADE).ecx(player)).await?.eax as u8 != 0;
    if widgets_shown(engine, through_fade) {
        step("widgets");
        widgets(cx, user, player, fpu, rows).await?;
    } else {
        step("widgets_faded");
    }
    cx.call(call(HUD_BLACK_OVERLAY.base)).await?;
    cx.write(|m| {
        let ui = m.u32(definitions::UI)?;
        m.set_u32(ui.wrapping_add(definitions::UI_RECORD), 0)
    })?;
    Ok(())
}

/// Whether the HUD's widgets draw: with no engine, or when the player's
/// HUD shows through the engine's fade (`0x001395a7`'s `je` skips them on
/// a zero `HUD_THROUGH_FADE`). A multiplayer game's live player draws them.
fn widgets_shown(engine: bool, through_fade: bool) -> bool {
    !engine || through_fade
}

/// Word zero is the unit's HUD definition. Other producers keep the
/// current unit's record, including its weapon, navpoints and sensor.
fn select_unit_definition(
    mem: &mut dyn GuestMemory,
    record: u32,
    definition: Option<u32>,
) -> Result<(), MemFault> {
    if let Some(datum) = definition {
        mem.set_u32(record, datum)?;
    }
    Ok(())
}

/// The record, its definitions, the sensor and the HUD's other producers
/// (`0x001395af`..`0x0013969f`).
async fn widgets(cx: &Cx, user: u32, player: u32, fpu: Fpu, rows: Rows<'_>) -> Result<(), EntryError> {
    let esp = cx.entry().esp;
    let record = esp.wrapping_sub(RECORD_AT);
    cx.call(call(RECORD_FILL).eax(record).ebx(user).edi(HUD_LAYER).args([user])).await?;
    let fp = walk::Fp { mxcsr: fpu.mxcsr, control: fpu.x87_control };
    let free = esp.wrapping_sub(FRAME);
    cx.write(|m| {
        let definition = native_hud::host().and_then(|host| host.hud_unit_definition(&*m, user));
        select_unit_definition(m, record, definition)?;
        // The renderer reads the current map's textures. The guest's
        // record validation asks its own cache and can reject every frame.
        native_hud::walk_definitions(m, record, user, fp, free);
        step("record_fresh");
        Ok::<_, MemFault>(())
    })?;
    if cx.call(call(SENSOR_SHOWN).args([player])).await?.eax as u8 != 0
        && cx.read(|m| m.u16(record.wrapping_add(RECORD_SENSOR)))? == u16::MAX
    {
        step("sensor");
        let anchor = esp.wrapping_sub(ANCHOR_AT);
        let slot = cx.call(call(SENSOR_SLOT).args([SENSOR_SLOTS])).await?.eax;
        cx.call(call(ANCHOR).eax(SENSOR_ANCHOR).esi(anchor).edi(slot)).await?;
        let mut group = Records { base: anchor, count: SENSOR_ANCHOR };
        rows(At::HudSensor, &mut group);
        let point = esp.wrapping_sub(POINT_AT);
        cx.write(|m| {
            let at = [m.u32(anchor)?, m.u32(anchor + 4)?].map(f32::from_bits);
            let [x, y] = sensor_point(m, slot, at)?;
            m.set_u16(point, x as u16)?;
            m.set_u16(point + 2, y as u16)
        })?;
        if user != u32::MAX {
            cx.call(call(HUD_SENSOR_DRAW.base).eax(point).ecx(user)).await?;
        }
        rows(At::HudSensorEnd, &mut group);
    }
    cx.call(call(ENGINE_HUD).eax(user)).await?;
    cx.call(call(INDICATORS).eax(user).ebx(user)).await?;
    cx.call(call(TRAINING).eax(user).ebx(user)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game_shared::{ENGINES, FADE_TICKS, GAME, INDEX, ONE};
    use guest_layout::entry::{self, Regs};
    use guest_layout::global::GAME_TIME;
    use guest_layout::testing::FakeGuest;
    use std::sync::Mutex;

    const STACK: u32 = 0x0080_0000;
    const UI_GLOBALS: u32 = 0x0060_0000;
    const USER: u32 = 1;
    const ENGINE_STATE: u32 = 0x0065_0000;
    const ENGINE_SLOT: u32 = ENGINES + 4 * 2;
    const CLOCK: u32 = 0x0065_1000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x1000);
        g.put_u32(DRAW_USER, USER);
        g.put_u32(definitions::UI, UI_GLOBALS);
        g.put_f32(UI_GLOBALS + UI_SCALE, 0.5);
        g.put_u32(UI_GLOBALS + definitions::UI_RECORD, 0x1234);
        g.map(SCALES, 16);
        g.put_u32(GAME, ENGINE_STATE);
        g.put_u32(ENGINE_STATE + INDEX, 2);
        g.put_u32(ENGINE_SLOT, 0);
        g.put_f32(ONE, 1.0);
        g
    }

    fn set_fade(g: &mut FakeGuest, ticks: u8) {
        g.put_u32(ENGINE_SLOT, 1);
        g.put_u8(FADE_TICKS.at(USER), ticks);
        g.put_u32(GAME_TIME.base, CLOCK);
        g.put_f32(guest_layout::game::GameTime::SECONDS_PER_TICK.at(CLOCK), 1.0 / 32.0);
        g.put_f32(fade::FADE_RATE, 4.0);
    }

    /// Runs the HUD of view 0x5000 on `g`, capturing its calls and rows.
    fn run(g: FakeGuest, answer: impl Fn(u32) -> Regs) -> (Vec<GuestCall>, Vec<At>, FakeGuest) {
        run_with(g, |call, _| answer(call.target))
    }

    fn run_with(
        g: FakeGuest,
        answer: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs,
    ) -> (Vec<GuestCall>, Vec<At>, FakeGuest) {
        let rows: &'static Mutex<Vec<At>> = Box::leak(Box::new(Mutex::new(Vec::new())));
        let f = move |cx: Cx| -> guest_layout::entry::EntryFuture {
            Box::pin(async move {
                let fpu = Fpu { mxcsr: 0x1f80, x87_control: 0x27f };
                let record = |at: At, _: &mut Records| rows.lock().unwrap().push(at);
                draw(&cx, 0x5000, fpu, &record).await?;
                Ok(guest_layout::entry::Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, answer);
        assert!(run.result.is_ok());
        let rows = rows.lock().unwrap().clone();
        (run.calls, rows, run.guest)
    }

    fn targets(calls: &[GuestCall]) -> Vec<u32> {
        calls.iter().map(|c| c.target).collect()
    }

    fn al(v: u32) -> Regs {
        Regs { eax: v, ..Default::default() }
    }

    /// No D3D: neither the HUD's layer begin nor its end (whose
    /// restore-stipple branch called `SetStipple`) is called.
    const LAYER_BEGIN: u32 = 0x0004_4370;
    const LAYER_END: u32 = 0x0004_45d0;

    #[test]
    fn a_hidden_hud_is_counted_with_the_users_camera_kind() {
        let mut g = guest();
        g.put_u32(0x004e_8c44 + USER * 0x140 + 0xc, 0x0023_c110);
        let before = |name: &str| counters().into_iter().find(|(k, _)| k == name).map_or(0, |(_, n)| n);
        let hidden = before("hud_hidden_camera_23c110");
        let (_, _, _) = run(g, |t| match t {
            USER_PLAYER => al(u32::MAX),
            _ => al(0),
        });
        assert_eq!(before("hud_hidden_camera_23c110"), hidden + 1);
        assert!(before("hud_frames") >= 1);
    }

    #[test]
    fn a_hidden_hud_clears_its_record_and_draws_nothing() {
        let (calls, rows, _) = run(guest(), |t| match t {
            USER_PLAYER => al(u32::MAX),
            _ => al(0),
        });
        assert_eq!(targets(&calls), [USER_PLAYER, HUD_SHOWN.base, HIDDEN]);
        assert_eq!(calls[2].edx, Some(USER));
        assert_eq!(rows, [At::Hud, At::HudEnd]);
    }

    /// An engine runs and the player's view is faded to black
    /// (`HUD_THROUGH_FADE` 0): only the black overlay draws.
    #[test]
    fn a_faded_view_draws_only_the_black_overlay_and_no_layer() {
        let mut g = guest();
        set_fade(&mut g, 4);
        let (calls, rows, g) = run(g, |t| match t {
            USER_PLAYER => al(u32::MAX),
            HUD_SHOWN_ADDR | ENGINE_RUNNING => al(1),
            _ => al(0),
        });
        assert_eq!(
            targets(&calls),
            [
                USER_PLAYER,
                HUD_SHOWN.base,
                USER_PLAYER,
                ENGINE_RUNNING,
                HUD_THROUGH_FADE,
                HUD_BLACK_OVERLAY.base,
            ],
        );
        assert!(!targets(&calls).iter().any(|t| [LAYER_BEGIN, LAYER_END].contains(t)));
        assert!(calls.iter().all(|c| c.reserve == FRAME));
        assert_eq!(f32::from_bits(g.u32(SCALES + 4 * USER).unwrap()), 0.25);
        assert_eq!(g.u32(UI_GLOBALS + definitions::UI_RECORD).unwrap(), 0);
        assert_eq!(rows, [At::Hud, At::HudEnd]);
    }

    /// `0x00139596`..`0x001395a9`: the widgets are left out only with an
    /// engine and a faded view. A multiplayer game's live player (engine,
    /// HUD through the fade) draws them, as a campaign's does.
    #[test]
    fn the_widgets_draw_unless_an_engine_fades_the_view() {
        assert!(widgets_shown(false, false));
        assert!(widgets_shown(true, true));
        assert!(!widgets_shown(true, false));
    }

    /// Multiplayer draws the current record without consulting the guest's
    /// texture cache or displaying an older record.
    #[test]
    fn a_multiplayer_player_draws_the_current_record() {
        let mut g = guest();
        set_fade(&mut g, 8);
        let array = 0x0065_2000;
        let players = 0x0065_3000;
        let player = players + 3 * guest_layout::Player::SIZE;
        g.put_u32(PLAYERS, array);
        g.put_u32(array + guest_layout::datum::layout::DATA, players);
        g.put_u16(guest_layout::Player::LOCAL_USER.at(player), USER as u16);
        // The record names no definitions: the walk has nothing to read.
        let record = STACK - RECORD_AT;
        for word in 0..7 {
            g.put_u32(record + 4 * word, u32::MAX);
        }
        let stale = 0x004e_69d0 + USER * 0x270;
        g.put_u32(stale, 0xe002_0003);
        let (calls, rows, g) = run_with(g, |call, mem| match call.target {
            USER_PLAYER => al(0x0002_0003),
            HUD_SHOWN_ADDR | ENGINE_RUNNING | HUD_THROUGH_FADE => al(1),
            SENSOR_SHOWN => {
                assert_eq!(mem.u32(UI_GLOBALS + definitions::UI_RECORD).unwrap(), record);
                al(0)
            }
            _ => al(0),
        });
        // Full opacity blocks the player's navpoints.
        assert_eq!(
            targets(&calls),
            [
                USER_PLAYER,
                HUD_SHOWN.base,
                USER_PLAYER,
                ENGINE_RUNNING,
                HUD_THROUGH_FADE,
                RECORD_FILL,
                SENSOR_SHOWN,
                ENGINE_HUD,
                INDICATORS,
                TRAINING,
                HUD_BLACK_OVERLAY.base,
            ],
        );
        assert_eq!(calls[4].ecx, Some(0x0002_0003));
        assert_eq!(calls[5].eax, Some(record));
        assert_eq!(calls[6].args, [0x0002_0003]);
        assert_eq!(g.u32(stale).unwrap(), 0xe002_0003);
        assert_eq!(rows, [At::Hud, At::HudEnd]);
    }

    #[test]
    fn the_monitor_and_biped_walk_their_unit_hud_definition() {
        const HUD: u32 = 0xe001_0002;
        let mut g = guest();
        let record = STACK - RECORD_AT;
        for word in 0..7 {
            g.put_u32(record + 4 * word, u32::MAX);
        }

        assert!(definitions::walks(&g, record).is_empty());
        select_unit_definition(&mut g, record, Some(HUD)).unwrap();
        let monitor = definitions::walks(&g, record);
        assert_eq!(monitor.len(), 1);
        assert_eq!((monitor[0].datum, monitor[0].slot), (HUD, 0));

        // The biped's record already names its HUD.
        select_unit_definition(&mut g, record, None).unwrap();
        assert_eq!(definitions::walks(&g, record), monitor);
    }

    #[test]
    fn substituting_the_unit_hud_preserves_the_multiplayer_record() {
        const UNIT_HUD: u32 = 0xe001_0002;
        const SCOREBOARD: u32 = 0xe003_0004;
        let mut g = guest();
        let record = STACK - RECORD_AT;
        let state = [0x9a; scene_extract::hud::walk::RECORD_SIZE];
        g.write(record, &state).unwrap();
        for word in 0..7 {
            g.put_u32(record + 4 * word, u32::MAX);
        }
        g.put_u32(record + 6 * 4, SCOREBOARD);
        let before = scene_extract::hud::record(&g, record).unwrap();

        select_unit_definition(&mut g, record, Some(UNIT_HUD)).unwrap();

        let after = scene_extract::hud::record(&g, record).unwrap();
        assert_eq!(&after[4..], &before[4..]);
        let definitions = definitions::walks(&g, record);
        assert_eq!(
            definitions.iter().map(|d| (d.word, d.datum)).collect::<Vec<_>>(),
            [(6, SCOREBOARD), (0, UNIT_HUD)],
        );
    }

    const HUD_SHOWN_ADDR: u32 = HUD_SHOWN.base;

    #[test]
    fn the_navpoints_and_messages_come_before_the_render() {
        let mut g = guest();
        let gate = 0x0061_0000;
        g.put_u32(HUD_GATE, gate);
        g.put_u8(gate, 1);
        g.put_u8(gate + 2, 1);
        let unit = 0x0002_0003;
        let data = 0x0062_0000;
        g.put_u32(PLAYERS, 0x0063_0000);
        g.put_u32(0x0063_0000 + 0x44, data);
        g.put_u32(data + 0x2c + 3 * 0x21c, 7);
        // Multiplayer: the markers stop after the user's player.
        g.put_u32(0x004e_6948, 0x0064_0000).put_u32(0x0064_0008, 2);
        let (calls, _, _) = run(g, |t| match t {
            USER_PLAYER => al(unit),
            USER_MODE => al(1),
            _ => al(0),
        });
        assert_eq!(
            targets(&calls)[..6],
            [USER_PLAYER, USER_MODE, NAVPOINTS, USER_PLAYER, NAVPOINT_LABELS, MESSAGES],
        );
        assert_eq!(calls[2].ebx, Some(1));
        assert_eq!(calls[2].args, [USER]);
        assert_eq!(calls[5].args, [USER]);
        assert_eq!(targets(&calls)[6..], [HUD_SHOWN.base, HIDDEN]);
    }

    /// The point is the slot's offset plus the anchor, less the window's
    /// corner: the bottom right view of four.
    #[test]
    fn the_sensor_point_is_in_the_window() {
        let mut g = FakeGuest::new();
        let window = scene_extract::hud::WINDOW;
        for (i, v) in [240u16, 320, 480, 640].into_iter().enumerate() {
            g.put_u16(window + 2 * i as u32, v);
        }
        g.put_u16(SENSOR_OFFSETS + 4 * 2, 30u16).put_u16(SENSOR_OFFSETS + 4 * 2 + 2, (-40i16) as u16);
        assert_eq!(sensor_point(&g, 2, [350.5, 470.9]).unwrap(), [60, 190]);
        assert_eq!(truncate(f32::NAN), i32::MIN);
        assert_eq!(truncate(-1.9), -1);
    }
}
