//! The ported builtin bodies over an in-memory host: each is called by its
//! evaluator address, as the engine adapter calls it. The retail
//! behaviour they assert is the disassembly's; the differential
//! (`sim_bridge::sim_native::hs_differential::builtins`) checks the same
//! bodies against the lifted evaluators.
use super::*;
use hs::vm::Cell;
use std::collections::BTreeMap;

mod calls;
mod campaign;
mod cinematic_calls;
mod declared_calls;
mod cs_commands;
mod guest_calls;
mod hand_calls;
mod function_variables;
mod hud_timer;
mod scripted_bodies;

/// A host holding every field the bodies touch.
#[derive(Default)]
pub(super) struct Mock {
    mode: u32,
    difficulty: u16,
    coop: u8,
    playtest: u8,
    bsp: u16,
    time: i32,
    gate: bool,
    log: Vec<String>,
    flashlights: u8,
    flashlight_stamp: Option<i32>,
    save_level: i32,
    saving: u8,
    reverted: i32,
    objectives: [u32; 5],
    lists: BTreeMap<u32, Vec<u32>>,
    counts: BTreeMap<u32, u16>,
    health: BTreeMap<u32, object::Vitality>,
    shield_max: f32,
    seat: u16,
    rider_list: Option<u32>,
    action: [u32; 4],
    clock: i32,
    tick_seconds: f32,
    camera_settings: bool,
    titles: [(i16, i16); 4],
    frame_time: f64,
    focus: Option<f32>,
    blurs: Vec<(cinematic::BlurSide, [f32; 4])>,
    bitmaps: BTreeMap<u32, (u16, i32)>,
    environment_bitmap: Option<u32>,
    units: Vec<u32>,
    inside: Vec<(i32, u32)>,
    positions: BTreeMap<u32, [f32; 3]>,
    counts_of: Option<ai::Counts>,
    rate: i16,
    /// Body words by (object, offset); a checked access finds only `live` objects.
    body: BTreeMap<(u32, u32), u32>,
    live: Vec<u32>,
    /// Whether a command script is current, the bytes stored in it by
    /// offset, and whether its actor is moving.
    cs_current: bool,
    cs: BTreeMap<u32, Vec<u8>>,
    cs_moving: bool,
    /// The command script context words, and the threads parked.
    cs_words: Option<[u32; 2]>,
    parks: u32,
    flavours: [u8; 15],
    state_byte: u8,
    projectiles: Vec<u32>,
    sound_calls: Vec<sound::SoundCall>,
    class_targets: Vec<(u32, u32, u32)>,
    bsp_count: i32,
    bsp_pending: u8,
    campaign: campaign::State,
    help_flash: u8,
    hud_clock: super::hud_timer::Clock,
    hud_warning: i16,
    hud_offsets: (i16, i16),
    control_byte_5: u8,
    /// The function variable table: (owner, name) by slot; a slot not here is free.
    variables: BTreeMap<u32, (u32, u32)>,
}

impl Mock {
    fn note(&mut self, what: impl Into<String>) {
        self.log.push(what.into());
    }
}

impl game::GameHost for Mock {
    fn game_state_byte(&mut self) -> HostResult<u8> {
        Ok(self.state_byte)
    }
    fn game_mode(&mut self) -> HostResult<u32> {
        Ok(self.mode)
    }
    fn difficulty(&mut self) -> HostResult<u16> {
        Ok(self.difficulty)
    }
    fn cooperative(&mut self) -> HostResult<u8> {
        Ok(self.coop)
    }
    fn playtest(&mut self) -> HostResult<u8> {
        Ok(self.playtest)
    }
    fn bsp_index(&mut self) -> HostResult<u16> {
        Ok(self.bsp)
    }
    fn ticks_per_second(&mut self) -> HostResult<i16> {
        Ok(self.rate)
    }
    fn game_time(&mut self) -> HostResult<i32> {
        Ok(self.time)
    }
    fn time_gate(&mut self) -> HostResult<bool> {
        Ok(self.gate)
    }
    fn request_revert(&mut self) -> HostResult<()> {
        self.note("revert");
        Ok(())
    }
    fn flashlights_allowed(&mut self) -> HostResult<u8> {
        Ok(self.flashlights)
    }
    fn set_flashlights_allowed(&mut self, allowed: u8) -> HostResult<()> {
        self.flashlights = allowed;
        Ok(())
    }
    fn set_flashlight_stamp(&mut self, tick: i32) -> HostResult<()> {
        self.flashlight_stamp = Some(tick);
        Ok(())
    }
    fn save_level(&mut self) -> HostResult<i32> {
        Ok(self.save_level)
    }
    fn start_save(&mut self, level: i32, tick: i32) -> HostResult<()> {
        self.save_level = level;
        self.note(format!("save {level} at {tick}"));
        Ok(())
    }
    fn cancel_save(&mut self) -> HostResult<()> {
        self.save_level = 0;
        Ok(())
    }
    fn saving_byte(&mut self) -> HostResult<u8> {
        Ok(self.saving)
    }
    fn reverted_tick(&mut self) -> HostResult<i32> {
        Ok(self.reverted)
    }
    fn clear_objectives(&mut self) -> HostResult<()> {
        self.objectives = [0; 5];
        Ok(())
    }
    fn finish_objectives(&mut self, count: usize) -> HostResult<()> {
        self.objectives[..count].fill(2);
        Ok(())
    }
    fn set_scene_byte(&mut self, at: u32, value: u8) -> HostResult<()> {
        self.note(format!("scene {at:#x} {value}"));
        Ok(())
    }
    fn set_flashlight_mode(&mut self, value: u8) -> HostResult<()> {
        self.note(format!("flashlight mode {value}"));
        Ok(())
    }
    fn bsp_count(&mut self) -> HostResult<i32> {
        Ok(self.bsp_count)
    }
    fn bsp_switch_pending(&mut self) -> HostResult<u8> {
        Ok(self.bsp_pending)
    }
    fn set_bsp_switch(&mut self, bsp: u16, pending: u8) -> HostResult<()> {
        self.note(format!("bsp switch {bsp} {pending}"));
        Ok(())
    }
    fn clear_scripted_hud_messages(&mut self) -> HostResult<()> {
        self.note("clear scripted HUD messages");
        Ok(())
    }
    fn bsp_switch_notice(&mut self, bsp: u16, pending: u8) -> HostResult<()> {
        self.note(format!("bsp notice {bsp} {pending}"));
        Ok(())
    }
}

impl object::ObjectHost for Mock {
    fn object_next(&mut self, types: u32, cursor: u16) -> HostResult<Option<(u32, u16)>> {
        assert_eq!(types, 1 << 5);
        Ok(self.projectiles.iter().find(|&&o| (o & 0xffff) as u16 >= cursor).map(|&o| (o, (o & 0xffff) as u16 + 1)))
    }
    fn delete_object(&mut self, object: u32) -> HostResult<()> {
        self.note(format!("delete {object:#x}"));
        self.projectiles.retain(|&o| o != object);
        Ok(())
    }
    fn list_objects(&mut self, list: u32) -> HostResult<Vec<u32>> {
        Ok(self.lists.get(&list).cloned().unwrap_or_default())
    }
    fn list_count(&mut self, list: u32) -> HostResult<u16> {
        Ok(self.counts.get(&list).copied().unwrap_or(0))
    }
    fn object_health(&mut self, object: u32) -> HostResult<object::Vitality> {
        Ok(self.health.get(&object).copied().unwrap_or(object::Vitality::NoObject))
    }
    fn object_shield(&mut self, object: u32) -> HostResult<object::Vitality> {
        self.object_health(object)
    }
    fn device_position(&mut self, device: u32) -> HostResult<u32> {
        Ok(device ^ 0x3f80_0000)
    }
    fn device_group_value(&mut self, group: u32) -> HostResult<u32> {
        Ok(group ^ 0x4000_0000)
    }
    fn object_parent(&mut self, object: u32) -> HostResult<u32> {
        Ok(object + 1)
    }
    fn set_phantom_power(&mut self, object: u32, on: bool) -> HostResult<()> {
        self.note(format!("phantom {object:#x} {on}"));
        Ok(())
    }
    fn set_cannot_die(&mut self, object: u32, on: bool) -> HostResult<()> {
        self.note(format!("cannot_die {object:#x} {on}"));
        Ok(())
    }
    fn set_deleted_when_deactivated(&mut self, object: u32) -> HostResult<()> {
        self.note(format!("deleted {object:#x}"));
        Ok(())
    }
    fn set_hidden(&mut self, object: u32, hidden: bool) -> HostResult<()> {
        self.note(format!("hidden {object:#x} {hidden}"));
        Ok(())
    }
    fn shield_maximum(&mut self, _: u32) -> HostResult<u32> {
        Ok(self.shield_max.to_bits())
    }
    fn set_shield(&mut self, object: u32, bits: u32) -> HostResult<()> {
        self.note(format!("shield {object:#x} {}", f32::from_bits(bits)));
        Ok(())
    }
    fn set_shield_stun(&mut self, object: u32, ticks: u16) -> HostResult<()> {
        self.note(format!("stun {object:#x} {ticks:#x}"));
        Ok(())
    }
    fn new_list(&mut self, objects: &[u32]) -> HostResult<u32> {
        let handle = 0x7000 + self.lists.len() as u32;
        self.lists.insert(handle, objects.iter().rev().copied().collect());
        Ok(handle)
    }
    fn append_object(&mut self, list: u32, object: u32) -> HostResult<()> {
        self.lists.get_mut(&list).unwrap().insert(0, object);
        Ok(())
    }
    fn body_read(
        &mut self,
        object: u32,
        access: object::Access,
        at: u32,
        width: object::Width,
    ) -> HostResult<Option<u32>> {
        if matches!(access, object::Access::Checked(_)) && !self.live.contains(&object) {
            return Ok(None);
        }
        let word = self.body.get(&(object, at & !3)).copied().unwrap_or(0);
        let shift = (at & 3) * 8;
        Ok(Some(match width {
            object::Width::Byte => (word >> shift) & 0xff,
            object::Width::Short => (word >> shift) & 0xffff,
            object::Width::Long => word,
        }))
    }
    fn body_write(
        &mut self,
        object: u32,
        access: object::Access,
        at: u32,
        width: object::Width,
        value: u32,
    ) -> HostResult<bool> {
        if matches!(access, object::Access::Checked(_)) && !self.live.contains(&object) {
            return Ok(false);
        }
        let key = (object, at & !3);
        let word = self.body.get(&key).copied().unwrap_or(0);
        let shift = (at & 3) * 8;
        let (mask, value) = match width {
            object::Width::Byte => (0xffu32 << shift, (value & 0xff) << shift),
            object::Width::Short => (0xffffu32 << shift, (value & 0xffff) << shift),
            object::Width::Long => (u32::MAX, value),
        };
        self.body.insert(key, word & !mask | value);
        Ok(true)
    }
    fn object_position(&mut self, object: u32) -> HostResult<[u32; 3]> {
        Ok(self.positions.get(&object).copied().unwrap_or([0.0; 3]).map(f32::to_bits))
    }
}

impl player::PlayerHost for Mock {
    fn player_units(&mut self) -> HostResult<Vec<u32>> {
        Ok(self.units.clone())
    }
}

impl volume::VolumeHost for Mock {
    fn volume_holds(&mut self, volume: i32, object: u32) -> HostResult<bool> {
        Ok(self.inside.contains(&(volume, object)))
    }
}

fn slot(word: unit::ActionWord) -> usize {
    word as usize
}

impl unit::UnitHost for Mock {
    fn unit_riders(&mut self, unit: u32) -> HostResult<u32> {
        self.note(format!("unit riders {unit:#x}"));
        Ok(self.rider_list.unwrap_or(NONE))
    }
    fn unit_seat(&mut self, _: u32) -> HostResult<u16> {
        Ok(self.seat)
    }
    fn action_word(&mut self, word: unit::ActionWord) -> HostResult<u32> {
        Ok(self.action[slot(word)])
    }
    fn set_action_word(&mut self, word: unit::ActionWord, value: u32) -> HostResult<()> {
        self.action[slot(word)] = value;
        Ok(())
    }
    fn set_input_disabled(&mut self, disabled: u8) -> HostResult<()> {
        self.note(format!("input_disabled {disabled}"));
        Ok(())
    }
    fn set_movement_disabled(&mut self, disabled: u8) -> HostResult<()> {
        self.note(format!("movement_disabled {disabled}"));
        Ok(())
    }
    fn set_training_text_shown(&mut self, shown: u8) -> HostResult<()> {
        self.note(format!("training_text {shown}"));
        Ok(())
    }
    fn set_training_enabled(&mut self, enabled: u8) -> HostResult<()> {
        self.note(format!("training {enabled}"));
        Ok(())
    }
    fn reset_action_slots(&mut self) -> HostResult<()> {
        self.note("action slots reset");
        Ok(())
    }
}

impl ai::AiHost for Mock {
    fn set_dialogue_enabled(&mut self, enabled: u8) -> HostResult<()> {
        self.note(format!("dialogue {enabled}"));
        Ok(())
    }
    fn ai_counts(&mut self, _: u32, mode: i16) -> HostResult<ai::Counts> {
        self.note(format!("counts {mode}"));
        Ok(self.counts_of.unwrap_or(ai::Counts { sum: 0, members: 0, weighted: 0.0 }))
    }
    fn ai_first_unit(&mut self, ai: u32) -> HostResult<u32> {
        Ok(ai ^ 0x100)
    }
    fn ai_objects(&mut self, ai: u32) -> HostResult<Vec<u32>> {
        Ok(vec![ai, ai + 1])
    }
    fn ai_vehicle(&mut self, ai: u32) -> HostResult<u32> {
        Ok(ai + 2)
    }
    fn ai_vehicle_from_start(&mut self, ai: u32) -> HostResult<u32> {
        Ok(ai + 3)
    }
}

impl camera::CameraHost for Mock {
    fn camera_first_person(&mut self, unit: u32) -> HostResult<()> {
        self.note(format!("first person {unit:#x}"));
        Ok(())
    }
    fn reset_camera_settings(&mut self) -> HostResult<()> {
        self.note("settings reset");
        Ok(())
    }
    fn clear_camera_clock_words(&mut self) -> HostResult<()> {
        self.note("clock words");
        Ok(())
    }
    fn camera_clock(&mut self) -> HostResult<i32> {
        Ok(self.clock)
    }
    fn tick_seconds(&mut self) -> HostResult<u32> {
        Ok(self.tick_seconds.to_bits())
    }
    fn set_pvs_object(&mut self, object: u32) -> HostResult<()> {
        self.note(format!("pvs {object:#x}"));
        Ok(())
    }
    fn clear_pvs(&mut self) -> HostResult<()> {
        self.note("pvs clear");
        Ok(())
    }
    fn texture_camera_off(&mut self) -> HostResult<()> {
        self.note("texture camera off");
        Ok(())
    }
    fn has_camera_settings(&mut self) -> HostResult<bool> {
        Ok(self.camera_settings)
    }
    fn set_far_clip(&mut self, bits: u32) -> HostResult<()> {
        self.note(format!("far clip {}", f32::from_bits(bits)));
        Ok(())
    }
    fn set_near_clip(&mut self, bits: u32) -> HostResult<()> {
        self.note(format!("near clip {}", f32::from_bits(bits)));
        Ok(())
    }
    fn set_bloom_override(&mut self, enabled: u8) -> HostResult<()> {
        self.note(format!("bloom {enabled}"));
        Ok(())
    }
}

impl cinematic::CinematicHost for Mock {
    fn title_index(&mut self, slot: u8) -> HostResult<i16> {
        Ok(self.titles[usize::from(slot)].0)
    }
    fn set_title_index(&mut self, slot: u8, title: i16) -> HostResult<()> {
        self.titles[usize::from(slot)].0 = title;
        Ok(())
    }
    fn set_title_elapsed(&mut self, slot: u8, ticks: i16) -> HostResult<()> {
        self.titles[usize::from(slot)].1 = ticks;
        Ok(())
    }
    fn frame_time(&mut self) -> HostResult<f64> {
        Ok(self.frame_time)
    }
    fn set_focus(&mut self, focus: f32) -> HostResult<()> {
        self.focus = Some(focus);
        Ok(())
    }
    fn set_blur(&mut self, side: cinematic::BlurSide, from: f32, to: f32, start: f32, end: f32) -> HostResult<()> {
        self.blurs.push((side, [from, to, start, end]));
        Ok(())
    }
    fn bitmap_type(&mut self, bitmap: u32) -> HostResult<u16> {
        Ok(self.bitmaps[&bitmap].0)
    }
    fn bitmap_count(&mut self, bitmap: u32) -> HostResult<i32> {
        Ok(self.bitmaps[&bitmap].1)
    }
    fn set_environment_map_bitmap(&mut self, bitmap: u32) -> HostResult<()> {
        self.environment_bitmap = Some(bitmap);
        Ok(())
    }
    fn kill_recording(&mut self, unit: u32) -> HostResult<()> {
        self.note(format!("kill recording {unit:#x}"));
        Ok(())
    }
    fn set_in_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.note(format!("in cinematic {on}"));
        Ok(())
    }
    fn set_game_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.note(format!("game cinematic {on}"));
        Ok(())
    }
    fn set_render_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.note(format!("render cinematic {on}"));
        Ok(())
    }
    fn hud_fade(&mut self, target: u32, seconds: u32) -> HostResult<()> {
        self.note(format!("hud fade {} {}", f32::from_bits(target), f32::from_bits(seconds)));
        Ok(())
    }
    fn set_skip(&mut self, skipping: bool) -> HostResult<()> {
        self.note(format!("skip {skipping}"));
        Ok(())
    }
    fn set_letterbox_immediate(&mut self, shown: u8, amount: u32) -> HostResult<()> {
        self.note(format!("letterbox {shown} {}", f32::from_bits(amount)));
        Ok(())
    }
    fn start_outro(&mut self) -> HostResult<()> {
        self.note("outro");
        Ok(())
    }
}

impl sound::SoundHost for Mock {
    fn suppress_ambience_update_on_revert(&mut self) -> HostResult<()> {
        self.note("suppress ambience");
        Ok(())
    }
    fn sound_call(&mut self, call: sound::SoundCall) -> HostResult<()> {
        self.sound_calls.push(call);
        Ok(())
    }
    fn class_target(&mut self, word: u32, decibels: u32, seconds: u32) -> HostResult<()> {
        self.class_targets.push((word, decibels, seconds));
        Ok(())
    }
    /// A mock conversion: the bits plus one.
    fn gain_decibels(&mut self, gain: u32) -> u32 {
        gain.wrapping_add(1)
    }
    fn sound_word(&mut self, at: u32) -> HostResult<u32> {
        Ok(match at {
            sound::START_WORD => 0xaaaa,
            sound::CLASS_SECONDS => 0.5f32.to_bits(),
            // The command scripts' facing limits.
            0x0045_dfcc => 45.0f32.to_bits(),
            0x0045_dfc8 => 135.0f32.to_bits(),
            0x0045_dfc4 => (-135.0f32).to_bits(),
            0x004e_d288 => 0x9000,
            super::calls::TAG_ENTRIES => 0x1000,
            // Tag 0x1_0005's entry (`0x1000 + 5 * 16 + 8`): its data.
            0x1058 => 0x7000,
            _ => 0,
        })
    }
}

impl cs::CommandScriptHost for Mock {
    fn command_script_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool> {
        if self.cs_current {
            self.cs.insert(at, bytes.to_vec());
        }
        Ok(self.cs_current)
    }
    fn command_script_moving(&mut self) -> HostResult<bool> {
        Ok(self.cs_moving)
    }
    fn command_script_words(&mut self) -> HostResult<[u32; 2]> {
        Ok(self.cs_words.unwrap_or(if self.cs_current { [3, 5] } else { [NONE, NONE] }))
    }
    fn park_thread(&mut self) -> HostResult<()> {
        self.parks += 1;
        Ok(())
    }
}

impl world::WorldHost for Mock {
    fn set_cinematic_shadow(&mut self, enabled: bool, object: u32, marker: u32, scale: f32) -> HostResult<()> {
        self.note(format!("cinematic shadow {enabled} {object:#x} {marker:#x} {:#x}", scale.to_bits()));
        Ok(())
    }
    fn set_crossfade(&mut self, seconds: u32) -> HostResult<()> {
        self.note(format!("crossfade {seconds:#x}"));
        Ok(())
    }
    fn set_sound_environment(&mut self, cells: [u32; 6]) -> HostResult<()> {
        self.note(format!("environment {cells:x?}"));
        Ok(())
    }
    fn set_letterbox_shown(&mut self, shown: u8) -> HostResult<()> {
        self.note(format!("shown {shown}"));
        Ok(())
    }
    fn start_fade_out(&mut self, colour: [u32; 3], ticks: u16, start: i32) -> HostResult<()> {
        self.note(format!("fade {colour:x?} {ticks} at {start}"));
        Ok(())
    }
    fn set_training_text(&mut self, id: u32) -> HostResult<()> {
        self.note(format!("training {id}"));
        Ok(())
    }
    fn set_hud_shown(&mut self, shown: u8) -> HostResult<()> {
        self.note(format!("hud shown {shown}"));
        Ok(())
    }
    fn set_help_text_shown(&mut self, shown: u8) -> HostResult<()> {
        self.note(format!("help shown {shown}"));
        Ok(())
    }
    fn set_player_effect_translation(&mut self, translation: [u32; 3]) -> HostResult<()> {
        self.note(format!("translation {:?}", translation.map(f32::from_bits)));
        Ok(())
    }
    fn set_player_effect_rotation(&mut self, rotation: [u32; 3]) -> HostResult<()> {
        self.note(format!("rotation {:?}", rotation.map(f32::from_bits)));
        Ok(())
    }
    fn set_player_effect_rumble(&mut self, low: u32, high: u32) -> HostResult<()> {
        self.note(format!("rumble {low:#x} {high:#x}"));
        Ok(())
    }
    fn start_player_effect(&mut self, intensity: u32, ticks: u16) -> HostResult<()> {
        self.note(format!("effect {intensity:#x} {ticks}"));
        Ok(())
    }
    fn stop_player_effect(&mut self, ticks: u16) -> HostResult<()> {
        self.note(format!("effect stop {ticks}"));
        Ok(())
    }
    fn start_screen_effect(&mut self, reset: bool) -> HostResult<()> {
        self.note(format!("screen start {reset}"));
        Ok(())
    }
    fn stop_screen_effect(&mut self) -> HostResult<()> {
        self.note("screen stop");
        Ok(())
    }
    fn set_ambience_details(&mut self, on: u8) -> HostResult<()> {
        self.note(format!("ambience {on}"));
        Ok(())
    }
    fn help_flash_on(&mut self) -> HostResult<u8> {
        Ok(self.help_flash)
    }
    fn set_help_flash_on(&mut self, on: u8) -> HostResult<()> {
        self.help_flash = on;
        self.note(format!("flash {on}"));
        Ok(())
    }
    fn set_help_flash_start(&mut self, tick: i32) -> HostResult<()> {
        self.note(format!("flash start {tick}"));
        Ok(())
    }
    fn set_bsp_object_suppression(&mut self, on: u8) -> HostResult<()> {
        self.note(format!("suppress bsp objects {on}"));
        Ok(())
    }
    fn set_breakable_surfaces_enabled(&mut self, on: u8) -> HostResult<()> {
        self.note(format!("breakable {on}"));
        Ok(())
    }
    fn reset_breakable_surfaces(&mut self) -> HostResult<()> {
        self.note("breakable reset");
        Ok(())
    }
    fn player_control_byte_5(&mut self) -> HostResult<u8> {
        Ok(self.control_byte_5)
    }
    fn set_bloom_threshold(&mut self, bits: u32) -> HostResult<()> {
        self.note(format!("bloom threshold {bits:#x}"));
        Ok(())
    }
    fn set_bloom_brightness(&mut self, bits: u32) -> HostResult<()> {
        self.note(format!("bloom brightness {bits:#x}"));
        Ok(())
    }
    fn set_lightmap_shadows(&mut self, on: u8) -> HostResult<()> {
        self.note(format!("shadows {on}"));
        Ok(())
    }
    fn block_cache_one_frame(&mut self) -> HostResult<()> {
        self.note("cache block");
        Ok(())
    }
    fn ice_cream_flavour(&mut self, index: i32) -> HostResult<u8> {
        Ok(self.flavours[index as usize])
    }
    fn set_gravity(&mut self, bits: u32) -> HostResult<()> {
        self.note(format!("gravity {}", f32::from_bits(bits)));
        Ok(())
    }
    fn set_velocity_frame(&mut self, frame: [u32; 3]) -> HostResult<()> {
        self.note(format!("frame {frame:x?}"));
        Ok(())
    }
    fn set_adhesion_until(&mut self, tick: i32) -> HostResult<()> {
        self.note(format!("adhesion to {tick}"));
        Ok(())
    }
    fn set_ambient_light(&mut self, light: [u32; 3]) -> HostResult<()> {
        self.note(format!("ambient {light:x?}"));
        Ok(())
    }
    fn disable_kill_volume(&mut self, volume: i16) -> HostResult<()> {
        self.note(format!("kill volume {volume}"));
        Ok(())
    }
}

fn call(m: &mut Mock, evaluate: u32, args: &[u32]) -> u32 {
    let spec = lookup(evaluate).unwrap_or_else(|| panic!("no body at {evaluate:#x}"));
    let args: Vec<Cell> = args.iter().map(|&a| Cell(a)).collect();
    (spec.body)(m, &args).unwrap().0
}

#[test]
fn every_evaluator_has_one_body() {
    let mut seen = std::collections::BTreeSet::new();
    for s in specs() {
        assert!(seen.insert(s.evaluate), "{} repeats {:#x}", s.name, s.evaluate);
        assert!(s.evaluate >= 0x002a_0000 && s.evaluate < 0x002b_0000, "{} is outside the builtin range", s.name);
    }
    assert!(seen.len() >= 50);
}

#[test]
fn difficulty_reads_follow_the_mode() {
    let mut m = Mock { mode: 1, difficulty: 3, ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_8d30, &[]), 3);
    assert_eq!(call(&mut m, 0x002a_8d70, &[]), 3);
    m.difficulty = 0;
    assert_eq!(call(&mut m, 0x002a_8d30, &[]), 1, "below 2 reads as 1");
    assert_eq!(call(&mut m, 0x002a_8d70, &[]), 0, "the real read is raw");
    m.difficulty = 0xfffe;
    assert_eq!(call(&mut m, 0x002a_8d30, &[]), 1, "the comparison is signed");
    assert_eq!(call(&mut m, 0x002a_8d70, &[]), 0xfffe);
    m.mode = 2;
    m.difficulty = 3;
    assert_eq!(call(&mut m, 0x002a_8d30, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_8d70, &[]), 1);
}

#[test]
fn cooperative_needs_the_campaign_and_the_byte() {
    for (mode, coop, want) in [(1, 1, 1), (1, 0, 0), (2, 1, 0), (1, 7, 1)] {
        let mut m = Mock { mode, coop, ..Mock::default() };
        assert_eq!(call(&mut m, 0x002a_9a30, &[]), want, "mode {mode} byte {coop}");
    }
    let mut m = Mock { playtest: 9, bsp: 0xffff, ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_9a70, &[]), 9, "the playtest byte is as stored");
    assert_eq!(call(&mut m, 0x002a_95c0, &[]), 0xffff);
}

#[test]
fn saves_only_raise_the_level() {
    let mut m = Mock { time: 40, ..Mock::default() };
    call(&mut m, 0x002a_9c30, &[]);
    assert_eq!(m.log, ["save 1 at 40"]);
    call(&mut m, 0x002a_9c30, &[]);
    assert_eq!(m.log.len(), 1, "the same level is not taken again");
    m.time = 41;
    call(&mut m, 0x002a_9cd0, &[]);
    call(&mut m, 0x002a_9c90, &[]);
    assert_eq!(m.log, ["save 1 at 40", "save 3 at 41"], "a lower level leaves the higher");
    call(&mut m, 0x002a_c3a0, &[]);
    assert_eq!(m.save_level, 4);
    assert_eq!(call(&mut m, 0x002a_9d10, &[]), 1);
    call(&mut m, 0x002a_9c70, &[]);
    assert_eq!(call(&mut m, 0x002a_9d10, &[]), 0);
    m.saving = 2;
    assert_eq!(call(&mut m, 0x002a_9d10, &[]), 1, "the in-flight byte alone counts");
}

#[test]
fn reverted_is_this_tick() {
    let mut m = Mock { time: 10, reverted: 10, ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_9d40, &[]), 1);
    m.reverted = 9;
    assert_eq!(call(&mut m, 0x002a_9d40, &[]), 0);
    call(&mut m, 0x002a_9a10, &[]);
    assert_eq!(m.log, ["revert"]);
}

#[test]
fn flashlight_flag_stamps_only_on_change() {
    let mut m = Mock { time: 77, gate: true, flashlights: 1, ..Mock::default() };
    call(&mut m, 0x002a_9aa0, &[1]);
    assert_eq!(m.flashlight_stamp, None, "an unchanged byte touches nothing");
    call(&mut m, 0x002a_9aa0, &[0]);
    assert_eq!((m.flashlights, m.flashlight_stamp), (0, Some(77)));
    m.gate = false;
    call(&mut m, 0x002a_9aa0, &[1]);
    assert_eq!((m.flashlights, m.flashlight_stamp), (1, Some(0)), "no gate stamps 0");
    // The compare is on the byte, not on its truth: 2 differs from 1.
    call(&mut m, 0x002a_9aa0, &[2]);
    assert_eq!(m.flashlights, 2);
}

#[test]
fn objectives_finish_up_to_is_bounded() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_b810, &[1]);
    assert_eq!(m.objectives, [2, 2, 0, 0, 0]);
    call(&mut m, 0x002a_b810, &[(-1i32) as u32]);
    call(&mut m, 0x002a_b810, &[5]);
    assert_eq!(m.objectives, [2, 2, 0, 0, 0], "out of range changes nothing");
    call(&mut m, 0x002a_b810, &[4]);
    assert_eq!(m.objectives, [2; 5]);
    call(&mut m, 0x002a_b7a0, &[]);
    assert_eq!(m.objectives, [0; 5]);
}

#[test]
fn lists_answer_by_position() {
    let mut m = Mock::default();
    m.lists.insert(3, vec![10, 11, 12]);
    m.counts.insert(3, 3);
    for (index, want) in [(0i16, 10), (1, 11), (2, 12), (3, NONE), (-5, 10), (9, NONE)] {
        assert_eq!(call(&mut m, 0x002a_1010, &[3, index as u16 as u32]), want, "index {index}");
    }
    assert_eq!(call(&mut m, 0x002a_1010, &[NONE, 0]), NONE);
    assert_eq!(call(&mut m, 0x002a_1060, &[3]), 3);
    assert_eq!(call(&mut m, 0x002a_1060, &[NONE]), 0);
}

#[test]
fn vitality_answers_the_three_cases() {
    let mut m = Mock::default();
    m.health.insert(1, object::Vitality::Value(0x3f00_0000));
    m.health.insert(2, object::Vitality::Depleted);
    for evaluate in [0x002a_1a20, 0x002a_1a90] {
        assert_eq!(call(&mut m, evaluate, &[1]), 0x3f00_0000);
        assert_eq!(call(&mut m, evaluate, &[2]), 0);
        assert_eq!(call(&mut m, evaluate, &[3]), (-1.0f32).to_bits());
        assert_eq!(call(&mut m, evaluate, &[NONE]), (-1.0f32).to_bits());
    }
}

#[test]
fn device_and_parent_reads_treat_none_as_the_original_does() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_4850, &[NONE]), 0);
    assert_eq!(call(&mut m, 0x002a_4850, &[5]), 5 ^ 0x3f80_0000);
    assert_eq!(call(&mut m, 0x002a_1bd0, &[NONE]), NONE);
    assert_eq!(call(&mut m, 0x002a_1bd0, &[5]), 6);
    // The group read has no none test: the index alone.
    assert_eq!(call(&mut m, 0x002a_4910, &[NONE]), NONE ^ 0x4000_0000);
}

#[test]
fn object_stores_skip_none() {
    let mut m = Mock { shield_max: 4.0, ..Mock::default() };
    call(&mut m, 0x002a_1850, &[NONE, 1]);
    call(&mut m, 0x002a_1f90, &[NONE, 1]);
    call(&mut m, 0x002a_1e20, &[NONE]);
    call(&mut m, 0x002a_2580, &[NONE, 0x3f00_0000]);
    call(&mut m, 0x002a_2660, &[NONE]);
    assert!(m.log.is_empty());
    call(&mut m, 0x002a_1850, &[7, 0x0100]);
    call(&mut m, 0x002a_1f90, &[7, 1]);
    call(&mut m, 0x002a_1e20, &[7]);
    call(&mut m, 0x002a_2660, &[7]);
    assert_eq!(m.log, ["phantom 0x7 false", "cannot_die 0x7 true", "deleted 0x7", "stun 0x7 0x7fff"]);
}

#[test]
fn set_shield_clamps_the_fraction() {
    let mut m = Mock { shield_max: 4.0, ..Mock::default() };
    for (fraction, want) in [(0.5f32, "2"), (-3.0, "0"), (9.0, "4"), (1.0, "4")] {
        m.log.clear();
        call(&mut m, 0x002a_2580, &[1, fraction.to_bits()]);
        assert_eq!(m.log, [format!("shield 0x1 {want}")], "fraction {fraction}");
    }
    m.log.clear();
    call(&mut m, 0x002a_2580, &[1, f32::NAN.to_bits()]);
    assert_eq!(m.log, ["shield 0x1 NaN"], "NaN passes both tests");
}

#[test]
fn unit_in_vehicle_is_the_seat_word() {
    let mut m = Mock { seat: 0xffff, ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_3ce0, &[4]), 0);
    m.seat = 2;
    assert_eq!(call(&mut m, 0x002a_3ce0, &[4]), 1);
    assert_eq!(call(&mut m, 0x002a_3ce0, &[NONE]), 0);
}

#[test]
fn unit_set_seat_stores_past_the_bodys_signed_offset() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_41a0, &[NONE, 0x1234]), 0);
    assert!(m.body.is_empty(), "a none unit is skipped");
    // The offset short `+0x33e` is bits 16..32 of the word at `+0x33c`.
    m.body.insert((5, 0x33c), 0x0100_0000);
    call(&mut m, 0x002a_41a0, &[5, 0x0400_0042]);
    assert_eq!(m.body[&(5, 0x12c)], 0x0400_0042, "+0x100 then +0x2c");
    m.body.insert((5, 0x33c), 0xfff0_0000);
    call(&mut m, 0x002a_41a0, &[5, 7]);
    assert_eq!(m.body[&(5, 0x1c)], 7, "-0x10 is sign-extended");
}

#[test]
fn show_hud_and_its_help_text_store_and_answer_the_byte() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_a5e0, &[0x101]), 1);
    assert_eq!(call(&mut m, 0x002a_a5e0, &[0x100]), 0);
    assert_eq!(call(&mut m, 0x002a_a640, &[1]), 1);
    assert_eq!(call(&mut m, 0x002a_a640, &[0]), 0);
    assert_eq!(m.log, ["hud shown 1", "hud shown 0", "help shown 1", "help shown 0"]);
}

#[test]
fn player_effect_translation_stores_the_reals_as_they_are() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_ac10, &[0.5f32.to_bits(), (-2.0f32).to_bits(), 90.0f32.to_bits()]);
    assert_eq!(m.log, ["translation [0.5, -2.0, 90.0]"]);
}

#[test]
fn action_tests_read_and_latch_their_bits() {
    let mut m = Mock::default();
    m.action[1] = 0; // asked
    call(&mut m, 0x002a_9020, &[]);
    assert_eq!(m.action, [0; 4]);
    m.action[0] = unit::held::PRIMARY_TRIGGER | unit::held::MELEE | unit::held::LOOKSTICK_BACKWARD;
    assert_eq!(call(&mut m, 0x002a_9070, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_90a0, &[]), 0);
    assert_eq!(call(&mut m, 0x002a_9190, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_90d0, &[]), 0);
    assert_eq!(call(&mut m, 0x002a_9550, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_9520, &[]), 0);
    // accept and cancel ask: asked and latched take the bit.
    assert_eq!(call(&mut m, 0x002a_9200, &[]), 0);
    assert_eq!((m.action[1], m.action[2]), (4, 4));
    m.action[0] |= unit::held::CANCEL;
    assert_eq!(call(&mut m, 0x002a_9240, &[]), 1);
    assert_eq!((m.action[1], m.action[2]), (12, 12));
    // The look begins latch both look bits and hold their direction.
    call(&mut m, 0x002a_9470, &[]);
    assert_eq!(m.action[2], 12 | 0x3000);
    assert!(m.action[0] & unit::held::LOOK_UP != 0);
    call(&mut m, 0x002a_94b0, &[]);
    assert!(m.action[0] & unit::held::LOOK_DOWN != 0);
    call(&mut m, 0x002a_94f0, &[]);
    assert_eq!(m.action[2], 12);
}

#[test]
fn player_controls_store_their_bytes() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_8ee0, &[0]);
    call(&mut m, 0x002a_8ee0, &[1]);
    call(&mut m, 0x002a_8f30, &[0x0101]);
    assert_eq!(m.log, ["input_disabled 1", "input_disabled 0", "movement_disabled 1"]);
    assert_eq!(call(&mut m, 0x002a_8fc0, &[0]), 0);
    assert_eq!(m.action[3], 1);
    assert_eq!(call(&mut m, 0x002a_8fc0, &[1]), 1);
    assert_eq!(m.action[3], 0);
    m.log.clear();
    call(&mut m, 0x002a_a7a0, &[1]);
    call(&mut m, 0x002a_a840, &[0]);
    assert_eq!(m.log, ["training_text 1", "training 0"]);
}

#[test]
fn first_person_camera_keeps_the_whole_datum_and_ignores_none() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_8b80, &[0]);
    call(&mut m, 0x002a_8b80, &[0xe6ab_0001]);
    call(&mut m, 0x002a_8b80, &[NONE]);
    assert_eq!(m.log, ["first person 0x0", "first person 0xe6ab0001"]);
}

#[test]
fn camera_time_rounds_to_even_and_keeps_the_low_short() {
    let mut m = Mock { clock: 45, tick_seconds: 1.0 / 30.0, ..Mock::default() };
    // 45 * (1/30) * 30 is 45 to within a single's rounding.
    assert_eq!(call(&mut m, 0x002a_8bd0, &[]), 45);
    // A quarter second a tick: 7.5 rounds to 8, 22.5 to 22 (ties to even).
    m.tick_seconds = 0.25;
    m.clock = 1;
    assert_eq!(call(&mut m, 0x002a_8bd0, &[]), 8);
    m.clock = 3;
    assert_eq!(call(&mut m, 0x002a_8bd0, &[]), 22);
    m.clock = 70000;
    assert_eq!(call(&mut m, 0x002a_8bd0, &[]), 525_000 & 0xffff);
}

#[test]
fn camera_stores_follow_their_guards() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_8dc0, &[NONE]);
    call(&mut m, 0x002a_8dc0, &[9]);
    call(&mut m, 0x002a_8e70, &[]);
    call(&mut m, 0x002a_2f50, &[]);
    call(&mut m, 0x002a_b400, &[1.5f32.to_bits()]);
    assert_eq!(m.log, ["pvs clear", "pvs 0x9", "pvs clear", "texture camera off"], "no settings, no far clip");
    m.camera_settings = true;
    call(&mut m, 0x002a_b400, &[1.5f32.to_bits()]);
    call(&mut m, 0x002a_c620, &[1]);
    assert_eq!(&m.log[4..], ["far clip 1.5", "bloom 1"]);
}

#[test]
fn recording_kill_passes_the_full_unit_datum_and_returns_void() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_2e00, &[0xe001_0001]), VOID.0);
    assert_eq!(call(&mut m, 0x002a_2e00, &[NONE]), VOID.0);
    assert_eq!(m.log, ["kill recording 0xe0010001", "kill recording 0xffffffff"]);
}

#[test]
fn cinematic_and_misc_stores() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_9780, &[]);
    call(&mut m, 0x002a_97a0, &[]);
    call(&mut m, 0x002a_9810, &[1]);
    call(&mut m, 0x002a_9810, &[0x100]);
    call(&mut m, 0x002a_c3e0, &[]);
    call(&mut m, 0x002a_c9f0, &[]);
    call(&mut m, 0x002a_4dc0, &[1]);
    assert_eq!(
        m.log,
        ["skip true", "skip false", "letterbox 1 1", "letterbox 0 0", "outro", "suppress ambience", "dialogue 1"],
        "the letterbox byte is the argument's low byte"
    );
}

#[test]
fn cinematic_start_enters_in_the_retail_order() {
    let mut m = Mock { projectiles: vec![0x9_0001, 0x7_0003], ..Mock::default() };
    call(&mut m, 0x002a_9740, &[]);
    assert_eq!(
        m.log,
        [
            "scene 0x81 1",
            "scene 0x80 1",
            "input_disabled 1",
            "dialogue 0",
            "shown 1",
            "in cinematic true",
            "delete 0x90001",
            "delete 0x70003",
            "render cinematic true",
            "game cinematic true",
            "ambience 1",
            "shadows 0",
        ],
        "every projectile is deleted, in pool order, before the render bytes"
    );
}

#[test]
fn cinematic_start_skips_the_sweep_at_state_four() {
    let mut m = Mock { state_byte: 4, projectiles: vec![0x7_0003], ..Mock::default() };
    call(&mut m, 0x002a_9740, &[]);
    assert!(m.log.iter().all(|l| !l.starts_with("delete")));
    assert_eq!(m.projectiles, [0x7_0003]);
}

#[test]
fn cinematic_stop_leaves_in_the_retail_order() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_9760, &[]);
    assert_eq!(
        m.log,
        [
            "scene 0x81 0",
            "scene 0x80 0",
            "game cinematic false",
            "shown 0",
            "input_disabled 0",
            "dialogue 1",
            "in cinematic false",
            "settings reset",
            "render cinematic false",
            "clock words",
            "shadows 0",
        ]
    );
}

#[test]
fn players_lists_the_units_the_host_names() {
    let mut m = Mock { units: vec![0x10, 0x20], ..Mock::default() };
    let list = call(&mut m, 0x002a_0d10, &[]);
    assert_eq!(m.lists[&list], [0x20, 0x10], "each unit goes at the head");
}

#[test]
fn volume_tests_walk_to_the_first_none() {
    let mut m = Mock { inside: vec![(3, 0x10), (3, 0x20)], ..Mock::default() };
    m.lists.insert(1, vec![0x30, 0x10, NONE, 0x30]);
    m.lists.insert(2, vec![0x20, 0x10, NONE, 0x30]);
    m.lists.insert(3, vec![]);
    assert_eq!(call(&mut m, 0x002a_0e40, &[3, 0x10]), 1);
    assert_eq!(call(&mut m, 0x002a_0e40, &[3, NONE]), 0);
    assert_eq!(call(&mut m, 0x002a_0e40, &[0xffff_0003, 0x10]), 1, "the volume is a short");
    assert_eq!(call(&mut m, 0x002a_0ec0, &[3, 1]), 1, "the second object is inside");
    assert_eq!(call(&mut m, 0x002a_0ec0, &[4, 1]), 0);
    assert_eq!(call(&mut m, 0x002a_0f20, &[3, 1]), 0, "the first is outside");
    assert_eq!(call(&mut m, 0x002a_0f20, &[3, 2]), 1, "the walk ends at the none");
    for list in [3, NONE] {
        assert_eq!(call(&mut m, 0x002a_0ec0, &[3, list]), 0);
        assert_eq!(call(&mut m, 0x002a_0f20, &[3, list]), 1, "an empty list answers all");
    }
}

#[test]
fn distance_keeps_the_nearest_and_answers_minus_one_for_nothing() {
    let mut m = Mock::default();
    m.positions.insert(1, [0.0, 0.0, 0.0]);
    m.positions.insert(2, [3.0, 4.0, 0.0]);
    m.positions.insert(3, [0.0, 0.0, 1.0]);
    m.lists.insert(9, vec![2, 3, NONE, 1]);
    assert_eq!(f32::from_bits(call(&mut m, 0x002a_2820, &[9, 1])), 1.0);
    assert_eq!(f32::from_bits(call(&mut m, 0x002a_2820, &[NONE, 1])), -1.0);
    assert_eq!(f32::from_bits(call(&mut m, 0x002a_2820, &[9, NONE])), -1.0);
}

#[test]
fn ai_counts_follow_their_modes() {
    let mut m = Mock { counts_of: Some(ai::Counts { sum: 0x1_0003, members: 4, weighted: 6.0 }), ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_5940, &[1]), 3, "the sum is a short");
    assert_eq!(call(&mut m, 0x002a_5ad0, &[1]), 3);
    assert_eq!(f32::from_bits(call(&mut m, 0x002a_5a10, &[1])), 1.5);
    m.counts_of = Some(ai::Counts { sum: 0, members: 0, weighted: 5.0 });
    assert_eq!(call(&mut m, 0x002a_5a10, &[1]), 0, "no members answer 0");
    assert_eq!(m.log, ["counts 0", "counts 2", "counts 0", "counts 0"]);
}

#[test]
fn ai_references_pass_none_through() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_4e10, &[NONE]), NONE);
    assert_eq!(call(&mut m, 0x002a_4e10, &[0x40]), 0x140);
    assert_eq!(call(&mut m, 0x002a_5b30, &[NONE]), NONE);
    let list = call(&mut m, 0x002a_5b30, &[5]);
    assert_eq!(m.lists[&list], [6, 5]);
    assert_eq!(call(&mut m, 0x002a_5d70, &[5]), 7);
    assert_eq!(call(&mut m, 0x002a_5db0, &[5]), 8);
}

/// A body word of the mock's object.
fn flags(m: &Mock, object: u32, at: u32) -> u32 {
    m.body.get(&(object, at)).copied().unwrap_or(0)
}

#[test]
fn flag_setters_set_clear_and_skip_none() {
    let mut m = Mock { live: vec![1], ..Mock::default() };
    m.body.insert((1, 4), 0xffff_ffff);
    m.body.insert((1, 0x134), 0);
    call(&mut m, 0x002a_2140, &[1, 0]);
    assert_eq!(flags(&m, 1, 4), !0x8_0000);
    call(&mut m, 0x002a_2140, &[1, 1]);
    assert_eq!(flags(&m, 1, 4), 0xffff_ffff);
    call(&mut m, 0x002a_21e0, &[1, 0x100]);
    assert_eq!(flags(&m, 1, 4), 0xffff_ffff & !0x20_0000, "the low byte alone is the boolean: 0x100 is false");
    call(&mut m, 0x002a_21e0, &[1, 0x101]);
    assert_eq!(flags(&m, 1, 4), 0xffff_ffff);
    call(&mut m, 0x002a_3a80, &[1, 1]);
    assert_eq!(flags(&m, 1, 0x134), 0x8000_0000);
    call(&mut m, 0x002a_39c0, &[1, 0]);
    assert_eq!(flags(&m, 1, 0x134), 0x8000_1000, "0x002a39c0 sets on false");
    call(&mut m, 0x002a_39c0, &[1, 1]);
    assert_eq!(flags(&m, 1, 0x134), 0x8000_0000, "and clears on true");
    let before = m.body.clone();
    for evaluate in [0x002a_2140, 0x002a_39c0] {
        call(&mut m, evaluate, &[NONE, 1]);
    }
    assert_eq!(m.body, before, "none is skipped");
}

#[test]
fn checked_setters_need_a_live_object() {
    let mut m = Mock { live: vec![2], ..Mock::default() };
    m.body.insert((2, 0x1cc), 0);
    call(&mut m, 0x002a_46b0, &[2, 1]);
    call(&mut m, 0x002a_4a20, &[2, 1]);
    assert_eq!(flags(&m, 2, 0x1cc), 0x14);
    call(&mut m, 0x002a_46b0, &[2, 0]);
    assert_eq!(flags(&m, 2, 0x1cc), 0x4);
    call(&mut m, 0x002a_3e10, &[9, 1]);
    assert!(!m.body.contains_key(&(9, 0x134)), "a dead handle stores nothing");
    call(&mut m, 0x002a_3e10, &[2, 1]);
    assert_eq!(flags(&m, 2, 0x134), 0x2_0000);
}

#[test]
fn unit_reads_answer_their_none_values() {
    let mut m = Mock { live: vec![3], ..Mock::default() };
    m.body.insert((3, 0x138), 0x1234_0007);
    m.body.insert((3, 0x248), 0xaa);
    m.body.insert((3, 0x24c), 0xbb);
    assert_eq!(call(&mut m, 0x002a_3910, &[3]), 7, "a short");
    assert_eq!(call(&mut m, 0x002a_3910, &[4]), 0xffff);
    assert_eq!(call(&mut m, 0x002a_4270, &[3]), 0xaa);
    assert_eq!(call(&mut m, 0x002a_4270, &[4]), NONE);
    assert_eq!(call(&mut m, 0x002a_42c0, &[3]), 0xbb);
}

#[test]
fn shield_stun_rounds_like_fistp_and_clamps() {
    for (rate, seconds, want) in [(30i16, 1.0f32, 30u16), (30, 0.05, 2), (30, 0.049, 1), (30, -1.0, 0), (30, 1e9, 0), (30, 2000.0, 0x7ffe), (30, f32::NAN, 0)] {
        let mut m = Mock { rate, ..Mock::default() };
        call(&mut m, 0x002a_2610, &[1, seconds.to_bits()]);
        assert_eq!(m.log, [format!("stun 0x1 {want:#x}")], "{seconds}");
    }
}

#[test]
fn definitions_are_found_in_the_four_slots_and_the_hands() {
    let mut m = Mock::default();
    // The unit holds objects 10 and 11 in slots 1 and 3; 10 is definition 0x70.
    m.body.insert((5, 0x21c), 10);
    m.body.insert((5, 0x218), NONE);
    m.body.insert((5, 0x220), NONE);
    m.body.insert((5, 0x224), 11);
    m.body.insert((10, 0), 0x70);
    m.body.insert((11, 0), 0x71);
    assert_eq!(call(&mut m, 0x002a_4380, &[5, 0x71]), 1);
    assert_eq!(call(&mut m, 0x002a_4380, &[5, 0x72]), 0);
    assert_eq!(call(&mut m, 0x002a_4380, &[NONE, 0x71]), 0);
    assert_eq!(call(&mut m, 0x002a_4380, &[5, NONE]), 0);
    // Hands: the byte at +0x212 names slot 1, the byte at +0x213 is empty.
    m.body.insert((5, 0x210), 0xff01_0000);
    assert_eq!(call(&mut m, 0x002a_43e0, &[5, 0x70]), 1);
    assert_eq!(call(&mut m, 0x002a_43e0, &[5, 0x71]), 0);
    // Both hands: the second byte names slot 3 (object 11).
    m.body.insert((5, 0x210), 0x0301_0000);
    assert_eq!(call(&mut m, 0x002a_43e0, &[5, 0x71]), 1);
    assert_eq!(call(&mut m, 0x002a_43e0, &[NONE, 0x71]), 0);
}

#[test]
fn actor_references_follow_the_body() {
    let mut m = Mock::default();
    m.body.insert((6, 0xa8), 0x1 << 16);
    m.body.insert((6, 0x12c), 0x0007_0009);
    assert_eq!(call(&mut m, 0x002a_5cb0, &[6]), 0x8000_0009);
    assert_eq!(call(&mut m, 0x002a_5cb0, &[NONE]), 0xc3e7_03e7);
    m.body.insert((6, 0xa8), 0x2 << 16);
    assert_eq!(call(&mut m, 0x002a_5cb0, &[6]), 0xc3e7_03e7, "type 2 is neither biped nor vehicle");
    m.body.insert((6, 0xa8), 0);
    m.body.insert((6, 0x12c), NONE);
    assert_eq!(call(&mut m, 0x002a_5cb0, &[6]), 0xc3e7_03e7);
}

#[test]
fn byte_and_inverted_flag_setters() {
    let mut m = Mock::default();
    m.body.insert((1, 0x18), 0xffff_ffff);
    m.body.insert((1, 0xc0), 0);
    call(&mut m, 0x002a_1920, &[1, 0]);
    assert_eq!(flags(&m, 1, 0x18), 0xffff_ffff & !(2 << 8), "bit 1 of the byte +0x19");
    call(&mut m, 0x002a_19a0, &[1, 0]);
    assert_eq!(flags(&m, 1, 0x18), 0xffff_ffff & !(3 << 8));
    call(&mut m, 0x002a_1920, &[1, 1]);
    assert_eq!(flags(&m, 1, 0x18), 0xffff_ffff & !(1 << 8));
    call(&mut m, 0x002a_1b50, &[1, 0]);
    assert_eq!(flags(&m, 1, 0xc0), 0x80, "a false argument sets the bit");
    call(&mut m, 0x002a_1b50, &[1, 1]);
    assert_eq!(flags(&m, 1, 0xc0), 0);
}

#[test]
fn held_tests_and_global_bytes() {
    let mut m = Mock { action: [0x0000_0400, 0, 0, 0], ..Mock::default() };
    assert_eq!(call(&mut m, 0x002a_9280, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_9040, &[]), 0);
    m.action[slot(unit::ActionWord::Held)] = 0x0004_0000;
    assert_eq!(call(&mut m, 0x002a_93a0, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_91c0, &[]), 0);
    assert_eq!(m.action[slot(unit::ActionWord::Asked)], 1);
    assert_eq!(m.action[slot(unit::ActionWord::Latched)], 1);
    call(&mut m, 0x002a_8e90, &[]);
    call(&mut m, 0x002a_2060, &[]);
    call(&mut m, 0x002a_4660, &[0]);
    assert_eq!(call(&mut m, 0x002a_2ea0, &[0x1ff]), 0xff);
    assert_eq!(
        m.log,
        ["action slots reset", "scene 0x1 1", "scene 0x2 0", "scene 0x82 1", "flashlight mode 255"]
    );
}

#[test]
fn any_player_float_equal_to_one() {
    let mut m = Mock { units: vec![1, 2], ..Mock::default() };
    m.body.insert((1, 0x264), 1.5f32.to_bits());
    m.body.insert((2, 0x264), f32::NAN.to_bits());
    assert_eq!(call(&mut m, 0x002a_8f80, &[]), 0);
    m.body.insert((2, 0x264), 1.0f32.to_bits());
    assert_eq!(call(&mut m, 0x002a_8f80, &[]), 1);
    assert_eq!(call(&mut m, 0x002a_8fa0, &[]), 0, "the other field is separate");
    m.units.clear();
    assert_eq!(call(&mut m, 0x002a_8f80, &[]), 0);
}

#[test]
fn device_float() {
    let mut m = Mock::default();
    m.body.insert((5, 0x134), 0x3f80_0000);
    assert_eq!(call(&mut m, 0x002a_4780, &[5]), 0x3f80_0000);
    assert_eq!(call(&mut m, 0x002a_4780, &[NONE]), 0);
}

#[test]
fn command_script_flags_store_in_the_current_script_only() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_7e80, &[1]);
    assert!(m.cs.is_empty(), "no script is current");
    m.cs_current = true;
    call(&mut m, 0x002a_7e80, &[0x101]);
    call(&mut m, 0x002a_8410, &[0, 0x3f80_0000]);
    assert_eq!(m.cs[&0x5c], [1], "the byte is the argument's low byte");
    assert_eq!(m.cs[&0x6c], [0]);
    assert!(!m.cs.contains_key(&0x70), "the real follows only a set byte");
    call(&mut m, 0x002a_8410, &[1, 0x3f80_0000]);
    assert_eq!(m.cs[&0x70], 0x3f80_0000u32.to_le_bytes());
    call(&mut m, 0x002a_8640, &[1]);
    assert_eq!((m.cs[&0x7f][0], m.cs[&0x80][0]), (1, 1));
    call(&mut m, 0x002a_8640, &[0]);
    call(&mut m, 0x002a_86b0, &[1]);
    assert_eq!((m.cs[&0x7f][0], m.cs[&0x80][0]), (0, 1), "a clear byte leaves the looking byte");
    for (status, stored) in [(2u32, true), (0, true), (4, true), (5, false), (0xffff, false)] {
        m.cs.remove(&0x84);
        call(&mut m, 0x002a_88a0, &[status]);
        assert_eq!(m.cs.contains_key(&0x84), stored, "status {status:#x}");
    }
    call(&mut m, 0x002a_85e0, &[0xffff_fffe]);
    assert_eq!(m.cs[&0x7c], [0xfe, 0xff], "the word is stored as given");
    m.cs_moving = true;
    assert_eq!(call(&mut m, 0x002a_7240, &[]), 1);
}

#[test]
fn effect_ticks_are_the_rate_times_the_seconds_rounded_to_even() {
    let mut m = Mock { rate: 30, time: 77, ..Mock::default() };
    call(&mut m, 0x002a_9690, &[1, 2, 3, 60]);
    call(&mut m, 0x002a_ad30, &[0x42, 0.5f32.to_bits()]);
    call(&mut m, 0x002a_adb0, &[0.25f32.to_bits()]);
    call(&mut m, 0x002a_2be0, &[9.0f32.to_bits()]);
    call(&mut m, 0x002a_2be0, &[(-1.0f32).to_bits()]);
    assert_eq!(
        m.log,
        ["fade [1, 2, 3] 60 at 77", "effect 0x42 15", "effect stop 8", "adhesion to 227", "adhesion to 77"],
        "60 authored ticks at 30 a second, a half second, a quarter (7.5 to 8), the pause clamped to 5 s and to 0"
    );
}

#[test]
fn ice_cream_flavours_need_the_campaign_and_an_index_in_range() {
    let mut m = Mock { mode: 1, ..Mock::default() };
    m.flavours[3] = 9;
    assert_eq!(call(&mut m, 0x002a_c270, &[3]), 9);
    assert_eq!(call(&mut m, 0x002a_c270, &[15]), 0);
    assert_eq!(call(&mut m, 0x002a_c270, &[u32::MAX]), 0);
    m.mode = 2;
    assert_eq!(call(&mut m, 0x002a_c270, &[3]), 0);
}

#[test]
fn render_flags_and_blocks_take_the_argument() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_ca10, &[]);
    call(&mut m, 0x002a_ca30, &[]);
    call(&mut m, 0x002a_c9d0, &[]);
    call(&mut m, 0x002a_97c0, &[0x101]);
    call(&mut m, 0x002a_b1a0, &[0]);
    call(&mut m, 0x002a_b370, &[]);
    call(&mut m, 0x002a_0d70, &[0xffff_ffff]);
    assert_eq!(
        m.log,
        ["shadows 0", "shadows 1", "cache block", "shown 1", "screen start false", "screen stop", "kill volume -1"]
    );
}

#[test]
fn the_sound_starts_call_the_sound_system_with_the_evaluators_registers() {
    use sound::{SoundCall, SoundThen};
    let mut m = Mock::default();
    call(&mut m, 0x002a_9d70, &[7]);
    call(&mut m, 0x002a_9db0, &[1, 2, 3, 4]);
    call(&mut m, 0x002a_9e00, &[1, 2, 3]);
    call(&mut m, 0x002a_9e60, &[1, 2, 3, 40, 50]);
    call(&mut m, 0x002a_9ed0, &[1, 2, 3, 4]);
    let neg = u32::MAX;
    // `0x2a9d70` hands the tag to the cache request (`0x125f10`, `edx`).
    let mut predict = SoundCall::new(0x0012_5f10, SoundThen::Void);
    predict.edx = 7;
    let mut start = SoundCall::new(0x0018_9a50, SoundThen::Void);
    (start.edi, start.esi, start.eax, start.stack) = (1, 2, 4, vec![3]);
    let words = |tail: [u32; 4]| {
        let mut c = SoundCall::new(0x0018_9cd0, SoundThen::Void);
        c.stack = vec![1, 2, 3, tail[0], tail[1], tail[2], tail[3]];
        c
    };
    assert_eq!(
        m.sound_calls,
        [
            predict,
            start,
            words([0xaaaa, 0xaaaa, neg, 0]),
            words([41, 51, neg, 0]),
            words([0xaaaa, 0xaaaa, 4, 0]),
        ],
        "the predict requests the tag; the 3d start converts both gains"
    );
}

#[test]
fn the_sound_queries_and_stops_name_their_entry_and_answer() {
    use sound::{SoundCall, SoundThen};
    let mut m = Mock::default();
    call(&mut m, 0x002a_9f30, &[9]);
    call(&mut m, 0x002a_9f70, &[9, 5]);
    call(&mut m, 0x002a_9fe0, &[9]);
    call(&mut m, 0x002a_a020, &[9]);
    call(&mut m, 0x002a_a060, &[9, 8, 7]);
    call(&mut m, 0x002a_a0b0, &[9]);
    call(&mut m, 0x002a_a0f0, &[9, 8, 7]);
    call(&mut m, 0x002a_a140, &[9]);
    call(&mut m, 0x002a_a180, &[9]);
    let entries: Vec<(u32, SoundThen)> = m.sound_calls.iter().map(|c| (c.entry, c.then)).collect();
    assert_eq!(
        entries,
        [
            (0x18a1c0, SoundThen::Eax),
            (0x18a2f0, SoundThen::Time),
            (0x18a240, SoundThen::Eax),
            (0x18a380, SoundThen::Void),
            (0x189b20, SoundThen::Void),
            (0x18a3e0, SoundThen::Void),
            (0x18a430, SoundThen::Void),
            (0x18a4d0, SoundThen::Void),
            (0x18a530, SoundThen::Void),
        ]
    );
    let c = &m.sound_calls;
    assert_eq!((c[0].eax, c[1].edi, c[1].stack.clone()), (9, 9, vec![5]));
    assert_eq!((c[3].edx, c[4].edi, c[4].stack.clone(), c[6].stack.clone()), (9, 9, vec![8, 7], vec![9, 8, 7]));
    assert_eq!((c[7].edi, c[8].ebx), (9, 9));
    let _: &SoundCall = &c[0];
}

#[test]
fn a_looping_scale_or_flag_looks_the_loop_up_unless_the_tag_is_none() {
    use sound::SoundThen;
    let mut m = Mock::default();
    call(&mut m, 0x002a_a1c0, &[u32::MAX, 1.0f32.to_bits()]);
    call(&mut m, 0x002a_a240, &[u32::MAX, 1]);
    assert!(m.sound_calls.is_empty(), "a none tag skips the lookup");
    call(&mut m, 0x002a_a1c0, &[5, 2.0f32.to_bits()]);
    call(&mut m, 0x002a_a240, &[5, 0x100]);
    assert_eq!(
        m.sound_calls.iter().map(|c| (c.entry, c.stack.clone(), c.then)).collect::<Vec<_>>(),
        [
            (0x18d1c0, vec![5], SoundThen::LoopScale { scale: 2.0f32.to_bits() }),
            (0x18d1c0, vec![5], SoundThen::LoopFlag { on: false }),
        ],
        "the flag is the argument's low byte"
    );
}

#[test]
fn the_class_gains_set_targets_in_rust_over_half_the_ticks_in_seconds() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_a2c0, &[3, 10, 4]);
    call(&mut m, 0x002a_a330, &[3, 10, 0xfffe]);
    assert_eq!(m.class_targets, [(3, 11, 2.0f32.to_bits()), (3, 10, (-1.0f32).to_bits())]);
    assert!(m.sound_calls.is_empty());
    call(&mut m, 0x002a_a3a0, &[6, 0x101]);
    call(&mut m, 0x002a_a3f0, &[6]);
    assert_eq!((m.sound_calls[0].entry, m.sound_calls[0].ebx, m.sound_calls[0].stack.clone()), (0x221a20, 1, vec![6]));
    assert_eq!((m.sound_calls[1].entry, m.sound_calls[1].ebx), (0x225ef0, 6));
}

#[test]
fn object_hide_skips_none_and_takes_the_flag_byte() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_1610, &[NONE, 1]);
    assert!(m.log.is_empty());
    call(&mut m, 0x002a_1610, &[7, 0x0100]);
    call(&mut m, 0x002a_1610, &[7, 1]);
    assert_eq!(m.log, ["hidden 0x7 false", "hidden 0x7 true"]);
}

#[test]
fn damage_immunity_sets_the_word_bit_on_the_list_and_flagged_children() {
    let mut m = Mock::default();
    m.lists.insert(0x40, vec![1, 2, NONE, 9]);
    // Object 1 has children 3 (follows the parent) then 4 (does not).
    m.body.insert((1, 0x10), 3);
    m.body.insert((3, 4), 1 << 26);
    m.body.insert((3, 0xc), 4);
    m.body.insert((4, 0xc), NONE);
    m.body.insert((2, 0x10), NONE);
    m.body.insert((1, 0x108), 0x0001_0000);
    call(&mut m, 0x002a_20c0, &[0x40]);
    let word = |m: &Mock, o: u32| m.body.get(&(o, 0x108)).copied().unwrap_or(0);
    assert_eq!(word(&m, 1), 0x0001_0000 | 0x80 << 16, "the word at +0x10a keeps the bytes beside it");
    assert_eq!(word(&m, 2), 0x80 << 16);
    assert_eq!(word(&m, 3), 0x80 << 16);
    assert_eq!(word(&m, 4), 0, "a child without bit 26 is skipped");
    assert_eq!(word(&m, 9), 0, "a none node ends the walk");
    call(&mut m, 0x002a_2100, &[0x40]);
    assert_eq!((word(&m, 1), word(&m, 2), word(&m, 3)), (0x0001_0000, 0, 0));
    call(&mut m, 0x002a_20c0, &[NONE]);
}

#[test]
fn hud_cinematic_fade_hands_both_reals_to_the_fade() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_a590, &[1.0f32.to_bits(), 0.5f32.to_bits()]);
    assert_eq!(m.log, ["hud fade 1 0.5"]);
}

#[test]
fn switch_bsp_stores_a_request_and_cancels_the_current_one() {
    let mut m = Mock { bsp_count: 3, bsp: 1, mode: 1, ..Mock::default() };
    call(&mut m, 0x002a_9580, &[0xffff]);
    call(&mut m, 0x002a_9580, &[3]);
    call(&mut m, 0x002a_9580, &[1]);
    assert!(m.log.is_empty(), "negative, past the count, and the current one with nothing pending");
    call(&mut m, 0x002a_9580, &[2]);
    m.bsp_pending = 1;
    call(&mut m, 0x002a_9580, &[1]);
    assert_eq!(m.log, ["bsp switch 2 1", "bsp notice 2 1", "bsp switch 1 0", "bsp notice 1 0"]);
    m.log.clear();
    m.mode = 2;
    call(&mut m, 0x002a_9580, &[0]);
    assert_eq!(m.log, ["bsp switch 0 1"], "the notice is the campaign's");
}

#[test]
fn the_near_clip_is_stored_only_with_camera_settings() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_b3b0, &[2.5f32.to_bits()]);
    assert!(m.log.is_empty(), "no settings, no store");
    m.camera_settings = true;
    call(&mut m, 0x002a_b3b0, &[2.5f32.to_bits()]);
    assert_eq!(m.log, ["near clip 2.5"]);
}

#[test]
fn the_help_flash_stamps_its_start_when_it_turns_on_or_restarts_running() {
    let mut m = Mock { time: 77, ..Mock::default() };
    call(&mut m, 0x002a_a770, &[]);
    assert!(m.log.is_empty(), "a restart of a flash that is off does nothing");
    call(&mut m, 0x002a_a700, &[1]);
    assert_eq!(m.log, ["flash start 77", "flash 1"], "off to on stamps");
    m.log.clear();
    m.time = 90;
    call(&mut m, 0x002a_a700, &[1]);
    assert_eq!(m.log, ["flash 1"], "on to on keeps its start");
    call(&mut m, 0x002a_a770, &[]);
    assert_eq!(m.log, ["flash 1", "flash start 90"]);
    call(&mut m, 0x002a_a700, &[0x100]);
    assert_eq!(m.help_flash, 0, "the byte, not the word");
}

#[test]
fn the_spawn_suppression_and_breakable_surface_bytes_are_stored() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_9910, &[0x0101]);
    call(&mut m, 0x002a_2c70, &[0]);
    call(&mut m, 0x002a_2cb0, &[]);
    assert_eq!(m.log, ["suppress bsp objects 1", "breakable 0", "breakable reset"]);
}

#[test]
fn game_safe_to_speak_needs_no_projectile_and_a_clear_control_byte() {
    let mut m = Mock::default();
    assert_eq!(call(&mut m, 0x002a_9bd0, &[]), 1);
    m.control_byte_5 = 1;
    assert_eq!(call(&mut m, 0x002a_9bd0, &[]), 0, "the control byte holds it back");
    m.control_byte_5 = 0;
    m.projectiles = vec![0xe000_0004];
    assert_eq!(call(&mut m, 0x002a_9bd0, &[]), 0, "a projectile in flight");
}
