//! Builtins that write a block no store owns yet: the screen and player
//! effects, the fade, the letterbox, the training text, the physics and
//! lighting globals, the render flags, the kill-volume bit set, the HUD's
//! shown and help bytes (`0x2a0d70`, `0x2a2320`, `0x2a2b30`..`0x2a2be0`,
//! `0x2a9690`, `0x2a97c0`, `0x2aa5e0`, `0x2aa640`, `0x2aa7f0`..`0x2aadb0`, `0x2ab1a0`, `0x2ab370`, `0x2ac270`, `0x2ac400`,
//! `0x2ac700`, `0x2ac750`, `0x2ac9d0`, `0x2aca10`, `0x2aca30`). Each body
//! is checked against its evaluator's disassembly (`h2 disasm`); the
//! single-precision products are `mulss`, and a tick count is `fistp`
//! (nearest, ties to even).
//!
//! The guest adapter holds the offsets; each method names the field it
//! stands for. A render or effect system that takes a block over takes its
//! methods from here, and the bodies do not change.
use super::game::MODE_CAMPAIGN;
use super::{Body, Host, HostResult, Spec, VOID, answer};
use hs::vm::{Cell, fistp};

/// Degrees to radians (`[0x0045dc54]`), the player effect's rotation scale.
const RADIANS: f32 = f32::from_bits(0x3c8e_fa35);
/// One thirtieth (`[0x0045dc6c]`), the fade's seconds per authored tick.
const THIRTIETH: f32 = f32::from_bits(0x3d08_8889);
/// The gravity scale (`[0x004455d8]`).
const GRAVITY_SCALE: f32 = f32::from_bits(0x4085_7af5);
/// The longest ground-adhesion pause in seconds (`[0x0045dbf0]`).
const ADHESION_LIMIT: f32 = 5.0;
/// The object type bit of a projectile (type 5), the mask the walk uses.
const PROJECTILES: u32 = 1 << 5;
/// The ice cream flavours (`0x001df3e0` bounds its index by this).
const FLAVOURS: i32 = 15;

/// Blocks the builtins write.
pub trait WorldHost {
    /// Insert or update the object's cinematic shadow, or remove it when disabled.
    fn set_cinematic_shadow(&mut self, enabled: bool, object: u32, marker: u32, scale: f32) -> HostResult<()>;
    /// The cinematic block's shown byte (`[[0x00510c50] + 4]`).
    fn set_letterbox_shown(&mut self, shown: u8) -> HostResult<()>;
    /// `fade_out`: the fade colour (the player-control block `0x004e8c20`
    /// words `+8`, `+0xc`, `+0x10`), then the fade block (`[0x00510c5c]`):
    /// `+4` the ticks word, `+6` the byte 1, `+0` the start tick.
    fn start_fade_out(&mut self, colour: [u32; 3], ticks: u16, start: i32) -> HostResult<()>;
    /// The HUD's training text id (`[[0x0051e9c0] + 0x6c0]`).
    fn set_training_text(&mut self, id: u32) -> HostResult<()>;
    /// The HUD's shown byte (`[[0x00510c4c] + 0x1d2]`).
    fn set_hud_shown(&mut self, shown: u8) -> HostResult<()>;
    /// The help text's shown byte (`[[0x00510c98] + 1]`), the flag the HUD
    /// text draw reads before it draws the help message.
    fn set_help_text_shown(&mut self, shown: u8) -> HostResult<()>;
    /// The player effect's maximum translation (`[0x00510c5c]` `+8`,
    /// `+0xc`, `+0x10`), bits.
    fn set_player_effect_translation(&mut self, translation: [u32; 3]) -> HostResult<()>;
    /// The player effect's maximum rotation (`[0x00510c5c]` `+0x14`,
    /// `+0x18`, `+0x1c`), bits.
    fn set_player_effect_rotation(&mut self, rotation: [u32; 3]) -> HostResult<()>;
    /// The player effect's maximum rumble (`[[0x00502120] + 0x220]` and
    /// `+0x224`), bits.
    fn set_player_effect_rumble(&mut self, low: u32, high: u32) -> HostResult<()>;
    /// Start the player effect (`[0x00510c5c]`): `+0x20` the intensity bits,
    /// `+0x24` and `+0x26` the ticks, `+0x28` with bit 1 cleared and bit 0
    /// set.
    fn start_player_effect(&mut self, intensity: u32, ticks: u16) -> HostResult<()>;
    /// Stop it: `+0x24` and `+0x26` the ticks, `+0x28` bit 1 set.
    fn stop_player_effect(&mut self, ticks: u16) -> HostResult<()>;
    /// Start the cinematic screen effect (`[0x005093e0]`, nothing without
    /// it): its `0xac` bytes are cleared and `+0xad` set when `reset` or
    /// `+0xad` is clear; `+0xac` is set.
    fn start_screen_effect(&mut self, reset: bool) -> HostResult<()>;
    /// Stop it: the block's `0x3fc` bytes cleared (nothing without it), then
    /// `[0x004b569d]` set once when `[0x004b5690]` is not null.
    fn stop_screen_effect(&mut self) -> HostResult<()>;
    /// The ambience details byte (`[[0x004ed288] + 0x240]`).
    fn set_ambience_details(&mut self, on: u8) -> HostResult<()>;
    /// The bloom override's threshold (`[[0x005093e4] + 8]`), bits.
    fn set_bloom_threshold(&mut self, bits: u32) -> HostResult<()>;
    /// Its brightness (`+0xc`), bits.
    fn set_bloom_brightness(&mut self, bits: u32) -> HostResult<()>;
    /// The cinematic lightmap shadow byte (`0x00509415`).
    fn set_lightmap_shadows(&mut self, on: u8) -> HostResult<()>;
    /// The cache-block-for-a-frame byte (`0x004ea936`) set.
    fn block_cache_one_frame(&mut self) -> HostResult<()>;
    /// An ice cream flavour's byte (`0x004f55dc + index`).
    fn ice_cream_flavour(&mut self, index: i32) -> HostResult<u8>;
    /// The gravity scale (`[[0x0051e9c4]]`), bits.
    fn set_gravity(&mut self, bits: u32) -> HostResult<()>;
    /// The physics velocity frame (`[0x0051e9c4]` `+0xc`, `+0x10`, `+0x14`),
    /// bits.
    fn set_velocity_frame(&mut self, frame: [u32; 3]) -> HostResult<()>;
    /// The tick the character ground adhesion forces come back
    /// (`[[0x0051e9c4] + 0x18]`).
    fn set_adhesion_until(&mut self, tick: i32) -> HostResult<()>;
    /// The scene block's ambient light (`[0x004de2f4]` `+0x1c`, `+0x20`,
    /// `+0x24`), bits.
    fn set_ambient_light(&mut self, light: [u32; 3]) -> HostResult<()>;
    /// Set the kill-volume bit of trigger volume `volume`: the scenario's
    /// volume record (`+0x10c`, `0x44` apiece) names a kill index at `+0x40`
    /// (-1 none), and its bit in the set at `[0x0051e9c8]` (32 to a word) is
    /// raised.
    fn disable_kill_volume(&mut self, volume: i16) -> HostResult<()>;
    /// `cinematic_screen_effect_set_crossfade`: the screen effect block
    /// (`[0x005093e0]`, nothing without it) `+0x170` set to 1, `+0x174` the
    /// real at `[0x0045dbc0]`, `+0x178` the double at `[0x004858a0]` as a
    /// single and `+0x17c` that double plus the argument (`seconds`, bits), as
    /// a single.
    fn set_crossfade(&mut self, seconds: u32) -> HostResult<()>;
    /// `set_global_sound_environment`: six words (`+0x228`, `+0x22c`, `+0x230`,
    /// `+0x234`, `+0x238`, `+0x23c`) of the sound globals (`[0x004ed288]`).
    fn set_sound_environment(&mut self, cells: [u32; 6]) -> HostResult<()>;
    /// The help flash byte (`[0x005023f4]` `+0x1384`).
    fn help_flash_on(&mut self) -> HostResult<u8>;
    /// Store it.
    fn set_help_flash_on(&mut self, on: u8) -> HostResult<()>;
    /// The tick the flash started (`[0x005023f4]` `+0x1380`).
    fn set_help_flash_start(&mut self, tick: i32) -> HostResult<()>;
    /// The cinematic block's spawn-suppression byte (`[[0x00510c50] + 7]`).
    fn set_bsp_object_suppression(&mut self, on: u8) -> HostResult<()>;
    /// The breakable surface block's enable byte (`[[0x004ed280]]`).
    fn set_breakable_surfaces_enabled(&mut self, on: u8) -> HostResult<()>;
    /// `0x1080` words of -1 over the block, then one byte -1 after them
    /// (`rep stosd` then `stosb`).
    fn reset_breakable_surfaces(&mut self) -> HostResult<()>;
    /// The player-control block's byte `+5` (`[0x004e8c20]`).
    fn player_control_byte_5(&mut self) -> HostResult<u8>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_0d70, "kill_volume_disable", kill_volume_disable as Body),
    Spec::new(0x002a_2320, "cinematic_lighting_set_ambient_light", ambient_light),
    Spec::new(0x002a_2b30, "physics_set_gravity", set_gravity),
    Spec::new(0x002a_2b80, "physics_set_velocity_frame", set_velocity_frame),
    Spec::new(0x002a_2be0, "physics_disable_character_ground_adhesion_forces", disable_adhesion),
    Spec::new(0x002a_2c70, "breakable_surfaces_enable", breakable_surfaces_enable),
    Spec::new(0x002a_2cb0, "breakable_surfaces_reset", breakable_surfaces_reset),
    Spec::new(0x002a_9690, "fade_out", fade_out),
    Spec::new(0x002a_9910, "cinematic_suppress_bsp_object_creation", suppress_bsp_objects),
    Spec::new(0x002a_9bd0, "game_safe_to_speak", safe_to_speak),
    Spec::new(0x002a_a700, "enable_hud_help_flash", enable_help_flash),
    Spec::new(0x002a_a770, "hud_help_flash_restart", restart_help_flash),
    Spec::new(0x002a_97c0, "cinematic_show_letterbox", show_letterbox),
    Spec::new(0x002a_a5e0, "show_hud", show_hud),
    Spec::new(0x002a_a640, "show_hud_help_text", show_hud_help_text),
    Spec::new(0x002a_a7f0, "hud_set_training_text", set_training_text),
    Spec::new(0x002a_ac10, "player_effect_set_max_translation", effect_translation),
    Spec::new(0x002a_ac70, "player_effect_set_max_rotation", effect_rotation),
    Spec::new(0x002a_ace0, "player_effect_set_max_rumble", effect_rumble),
    Spec::new(0x002a_ad30, "player_effect_start", effect_start),
    Spec::new(0x002a_adb0, "player_effect_stop", effect_stop),
    Spec::new(0x002a_b1a0, "cinematic_screen_effect_start", screen_effect_start),
    Spec::new(0x002a_b370, "cinematic_screen_effect_stop", screen_effect_stop),
    Spec::new(0x002a_b270, "cinematic_screen_effect_set_crossfade", screen_effect_crossfade),
    Spec::new(0x002a_c270, "ice_cream_flavor_available", ice_cream_available),
    Spec::new(0x002a_c400, "cinematic_enable_ambience_details", ambience_details),
    Spec::new(0x002a_c700, "rasterizer_bloom_override_threshold", bloom_threshold),
    Spec::new(0x002a_c750, "rasterizer_bloom_override_brightness", bloom_brightness),
    Spec::new(0x002a_c9d0, "cache_block_for_one_frame", cache_block),
    Spec::new(0x002a_ca10, "cinematic_lightmap_shadow_disable", lightmap_shadow_disable),
    Spec::new(0x002a_ca30, "cinematic_lightmap_shadow_enable", lightmap_shadow_enable),
];

/// `0x002a0d70` (`kill_volume_disable`).
fn kill_volume_disable(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.disable_kill_volume(args[0].0 as u16 as i16)?;
    Ok(VOID)
}

/// `0x002a2320` (`cinematic_lighting_set_ambient_light`): the three reals
/// as they are.
fn ambient_light(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_ambient_light([args[0].0, args[1].0, args[2].0])?;
    Ok(VOID)
}

/// `0x002a2b30` (`physics_set_gravity`): the real times the scale.
fn set_gravity(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_gravity((f32::from_bits(args[0].0) * GRAVITY_SCALE).to_bits())?;
    Ok(VOID)
}

/// `0x002a2b80` (`physics_set_velocity_frame`).
fn set_velocity_frame(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_velocity_frame([args[0].0, args[1].0, args[2].0])?;
    Ok(VOID)
}

/// `0x002a2be0` (`physics_disable_character_ground_adhesion_forces`): the
/// seconds clamped to `0..=5` (`comiss`: a NaN and a negative zero stay),
/// times the tick rate, `fistp`, added to the tick.
fn disable_adhesion(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let seconds = f32::from_bits(args[0].0).clamp(0.0, ADHESION_LIMIT);
    let rate = f32::from(h.ticks_per_second()?);
    let now = h.game_time()?;
    h.set_adhesion_until(fistp(rate * seconds).wrapping_add(now))?;
    Ok(VOID)
}

/// `0x002a9690` (`fade_out`): the colour as given; the ticks word is the
/// count (a short) times 1/30 times the tick rate, `fistp`, low word.
fn fade_out(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let count = f32::from(args[3].0 as u16 as i16);
    let rate = f32::from(h.ticks_per_second()?);
    let now = h.game_time()?;
    let ticks = fistp((count * THIRTIETH) * rate) as u16;
    h.start_fade_out([args[0].0, args[1].0, args[2].0], ticks, now)?;
    Ok(VOID)
}

/// `0x002a97c0` (`cinematic_show_letterbox`).
fn show_letterbox(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_letterbox_shown(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002aa7f0` (`hud_set_training_text`).
fn set_training_text(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_training_text(args[0].0)?;
    Ok(VOID)
}

/// `0x002a2c70` (`breakable_surfaces_enable`): the argument byte stored as
/// it is.
fn breakable_surfaces_enable(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_breakable_surfaces_enabled(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a2cb0` (`breakable_surfaces_reset`).
fn breakable_surfaces_reset(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.reset_breakable_surfaces()?;
    Ok(VOID)
}

/// `0x002a9910` (`cinematic_suppress_bsp_object_creation`): the argument
/// byte stored at `+7` of the cinematic block.
fn suppress_bsp_objects(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_bsp_object_suppression(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a9bd0` (`game_safe_to_speak`): false while a projectile lives (the
/// object walk `0x000fa9a0` over type mask `1 << 5`, no flags, from index 0)
/// or the player-control block's byte `+5` is set; true otherwise.
fn safe_to_speak(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    if h.object_next(PROJECTILES, 0)?.is_some() {
        return Ok(answer(false));
    }
    Ok(answer(h.player_control_byte_5()? == 0))
}

/// `0x002aa700` (`enable_hud_help_flash`): turning the flash on while it is
/// off stamps its start tick; the byte is stored as given either way.
fn enable_help_flash(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let on = args[0].0 as u8;
    if on != 0 && h.help_flash_on()? == 0 {
        let now = h.game_time()?;
        h.set_help_flash_start(now)?;
    }
    h.set_help_flash_on(on)?;
    Ok(VOID)
}

/// `0x002aa770` (`hud_help_flash_restart`): a running flash starts again at
/// this tick.
fn restart_help_flash(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    if h.help_flash_on()? != 0 {
        let now = h.game_time()?;
        h.set_help_flash_start(now)?;
    }
    Ok(VOID)
}

/// `0x002aa5e0` (`show_hud`): `mov al,[eax]` stored at `+0x1d2` of the
/// block `[0x00510c4c]` names, and `al` answered over a zeroed slot.
fn show_hud(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let shown = args[0].0 as u8;
    h.set_hud_shown(shown)?;
    Ok(Cell(u32::from(shown)))
}

/// `0x002aa640` (`show_hud_help_text`): `mov al,[eax]` stored at `+1` of the
/// block `[0x00510c98]` names, and `al` answered over a zeroed slot.
fn show_hud_help_text(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let shown = args[0].0 as u8;
    h.set_help_text_shown(shown)?;
    Ok(Cell(u32::from(shown)))
}

/// `0x002aac10` (`player_effect_set_max_translation`): the three reals as
/// they are (`mov edx,[eax]`, `movss xmm1,[eax+4]`, `movss xmm0,[eax+8]`).
fn effect_translation(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_player_effect_translation([args[0].0, args[1].0, args[2].0])?;
    Ok(VOID)
}

/// `0x002aac70` (`player_effect_set_max_rotation`): degrees to radians.
fn effect_rotation(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let radians = |i: usize| (f32::from_bits(args[i].0) * RADIANS).to_bits();
    h.set_player_effect_rotation([radians(0), radians(1), radians(2)])?;
    Ok(VOID)
}

/// `0x002aace0` (`player_effect_set_max_rumble`).
fn effect_rumble(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_player_effect_rumble(args[0].0, args[1].0)?;
    Ok(VOID)
}

/// `0x002aad30` (`player_effect_start`): the seconds times the tick rate,
/// `fistp`, low word.
fn effect_start(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let rate = f32::from(h.ticks_per_second()?);
    h.start_player_effect(args[0].0, fistp(rate * f32::from_bits(args[1].0)) as u16)?;
    Ok(VOID)
}

/// `0x002aadb0` (`player_effect_stop`).
fn effect_stop(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let rate = f32::from(h.ticks_per_second()?);
    h.stop_player_effect(fistp(rate * f32::from_bits(args[0].0)) as u16)?;
    Ok(VOID)
}

/// `0x002ab1a0` (`cinematic_screen_effect_start`).
fn screen_effect_start(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.start_screen_effect(args[0].0 as u8 != 0)?;
    Ok(VOID)
}

/// `0x002ab270` (`cinematic_screen_effect_set_crossfade`): the real is read
/// whether or not there is a block.
fn screen_effect_crossfade(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_crossfade(args[0].0)?;
    Ok(VOID)
}

/// `0x002ab370` (`cinematic_screen_effect_stop`).
fn screen_effect_stop(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.stop_screen_effect()?;
    Ok(VOID)
}

/// `0x002ac270` (`ice_cream_flavor_available`): false outside `0..15` and
/// outside the campaign, else the flavour's byte.
fn ice_cream_available(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let index = args[0].0 as i32;
    if !(0..FLAVOURS).contains(&index) || h.game_mode()? != MODE_CAMPAIGN {
        return Ok(answer(false));
    }
    Ok(Cell(u32::from(h.ice_cream_flavour(index)?)))
}

/// `0x002ac400` (`cinematic_enable_ambience_details`).
fn ambience_details(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_ambience_details(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002ac700` (`rasterizer_bloom_override_threshold`).
fn bloom_threshold(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_bloom_threshold(args[0].0)?;
    Ok(VOID)
}

/// `0x002ac750` (`rasterizer_bloom_override_brightness`).
fn bloom_brightness(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_bloom_brightness(args[0].0)?;
    Ok(VOID)
}

/// `0x002ac9d0` (`cache_block_for_one_frame`).
fn cache_block(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.block_cache_one_frame()?;
    Ok(VOID)
}

/// `0x002aca10` (`cinematic_lightmap_shadow_disable`).
fn lightmap_shadow_disable(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_lightmap_shadows(0)?;
    Ok(VOID)
}

/// `0x002aca30` (`cinematic_lightmap_shadow_enable`).
fn lightmap_shadow_enable(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_lightmap_shadows(1)?;
    Ok(VOID)
}
