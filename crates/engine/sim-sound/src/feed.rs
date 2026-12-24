//! The host's side of the sound events. A [`TableHost`] hears each event
//! after the sim has made it and can change nothing the sim reads: the
//! table's state is the same with any host.

use crate::events::TableEvent;
use crate::instances::{SourceParams, TagIndex};
use crate::spatial::SourceSpace;
use sim_world::Handle;

/// One local listener's frame (sound globals `+0x88`, `0x48` bytes a
/// user): forward `+0xc`, left `+0x18`, up `+0x24`, position `+0x30`, in
/// world units with z up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ear {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub left: [f32; 3],
    pub up: [f32; 3],
}

/// What the host reads once a frame beside the events: the tick, the
/// active listeners and where each running sound plays now
/// ([`crate::instances::Sounds::sources`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub tick: u32,
    pub ears: [Option<Ear>; 4],
    pub sources: Vec<(Handle, SourceParams)>,
    /// Current channel mix. An unreadable row mutes the voice.
    pub gains: Vec<(Handle, Option<ChannelMix>)>,
    /// Each local player's unit and every object whose parent chain reaches
    /// one (its held weapons), as object datums.
    pub local_objects: Vec<u32>,
    /// How many local players there are.
    pub local_players: u8,
}

/// Which speaker a table sound plays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    /// The main output only.
    Main,
    /// The controller's speaker.
    Pad,
}

/// Where a one-shot goes, from its class and owner (no names). Only with
/// one local player: with more, every pad would hear every player's sounds.
///
/// | Sound | Output |
/// |---|---|
/// | music or cinematic music | main |
/// | owned by the local player, class not weapon fire or a projectile's | pad |
/// | not owned, class game event or ui, not the announcer's | pad |
/// | anything else | main |
pub fn pad_output(class: u8, owner_is_announcer: bool, owned_by_local: bool, local_players: u8) -> Pad {
    use crate::class::{CINEMATIC_MUSIC, GAME_EVENT, MUSIC, PROJECTILE_DETONATION, PROJECTILE_FLYBY, PROJECTILE_IMPACT, UI, WEAPON_FIRE};
    if local_players != 1 || matches!(class, MUSIC | CINEMATIC_MUSIC) {
        return Pad::Main;
    }
    if owned_by_local {
        let loud = matches!(class, WEAPON_FIRE | PROJECTILE_IMPACT | PROJECTILE_DETONATION | PROJECTILE_FLYBY);
        return if loud { Pad::Main } else { Pad::Pad };
    }
    if matches!(class, GAME_EVENT | UI) && !owner_is_announcer {
        return Pad::Pad;
    }
    Pad::Main
}

impl Scene {
    /// Each frame, the world source picks the nearest active listener
    /// (0x1281da, 0x127d61). The panner projects into that row (0x129afb).
    pub fn heard(&self, source: &SourceParams) -> Heard {
        if SourceSpace::decode((source.0[0] >> 24) as u8) != SourceSpace::World {
            return heard(source, None);
        }
        let point = [3, 4, 5].map(|i| f32::from_bits(source.0[i]));
        let column = (source.0[0] >> 16) as u8 != 0;
        let mut nearest = f32::MAX;
        let mut listener = None;
        for ear in self.ears.iter().flatten() {
            let [dx, dy, dz] = [0, 1, 2].map(|i| ear.position[i] - point[i]);
            // 0x127e20 counts only listeners inside a column's height.
            let squared = if column {
                if !(0.0 <= dz && dz <= f32::from_bits(source.0[12])) {
                    continue;
                }
                dx * dx + dy * dy
            } else {
                (dz * dz + dy * dy) + dx * dx
            };
            if squared < nearest {
                nearest = squared;
                listener = Some(ear);
            }
        }
        if listener.is_none() && source.flags() & 0x900 != 0 {
            listener = self.ears.iter().flatten().next();
        }
        heard(source, listener)
    }
}

/// A channel's current gain, pitch and routing inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelMix {
    pub db: f32,
    /// Cents relative to this recording, including the instance's pitch draw.
    pub pitch: f32,
    pub distance: [f32; 2],
    pub flat: Option<FlatMix>,
    /// Per-channel stereo effect-send trim from the driver panner, also
    /// available to positioned stereo voices.
    pub stereo_send_db: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatMix {
    pub speakers: bool,
    pub front_pair: bool,
    /// Stereo playback type 1 selects the ambient panner (class +0x4c).
    pub ambient: bool,
    pub surround: bool,
    pub untrimmed_stereo: bool,
    pub common_db: f32,
    pub room_db: f32,
    pub panner_gains: [f32; 12],
    pub side_bins: [u32; 3],
}

impl FlatMix {
    /// Stereo send trim at panner `+0x18` (the array starts at `+4`).
    pub fn stereo_send_db(&self) -> f32 {
        self.panner_gains[(0x18 - 4) / 4]
    }
}

/// The host's side of the table's events (docs/engine/sim-sound/sound-instances.md,
/// "Mixer feed"). Each frame the service hands it the events since the
/// last frame, in the order the table made them, then the scene: the
/// guest frame's order (`0x125b40`: the loops' update, the instances'
/// ends, the sources, the channels and streams). Nothing it does reaches
/// the table.
pub trait TableHost: Send {
    fn event(&mut self, event: &TableEvent);
    fn frame(&mut self, scene: &Scene);
    /// A frame whose vectors can move to a playback worker.
    fn submit(&mut self, scene: Scene) {
        self.frame(&scene);
    }
    /// The twelve dwords of the `DSI3DL2LISTENER` the listener's sound
    /// environment sets for the I3DL2 send (`0x21ece0`), given each frame
    /// the environment is marked. The host keeps what it last applied.
    fn environment(&mut self, _reverb: [u32; 12]) {}
    /// `sound_impulse_predict` (`0x125f10`): `tag`'s first permutation of its
    /// first range is wanted soon. The host reads ahead of the start;
    /// nothing the sim reads changes.
    fn prefetch(&mut self, _tag: TagIndex, _range: i8, _permutation: i8) {}
    /// A started sound's custom playback, read from its tag data after its
    /// `Started` event: the filter, the LFOs and the DSP effect the host
    /// applies to its voice.
    fn playback(&mut self, _handle: Handle, _fx: &PlaybackFx) {}
    /// The table was emptied with no events (a map's create or drop):
    /// every voice goes at once.
    fn clear(&mut self) {}
    /// The host's `feed.*` counters, by name.
    fn counters(&self) -> Vec<(&'static str, u64)> {
        Vec::new()
    }
    /// The table sounds the host plays, for `audio.voices`: each one with a
    /// voice in its mixer, and those whose clip is still decoding.
    fn voices(&self) -> Vec<FeedVoice> {
        Vec::new()
    }
}

/// What plays a table sound on the host's mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedKind {
    /// A buffer of the decoded clip: a one-shot.
    Buffer,
    /// A stream fed chunk by chunk: a loop's track, or a one-shot whose
    /// clip was still decoding past the late limit.
    Stream,
    /// Its clip is decoding: nothing plays yet.
    Waiting,
}

/// One table sound on the host's mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedVoice {
    /// The mixer's id of the buffer or stream that plays it (`audio.voices`
    /// `id`); none while its clip decodes.
    pub voice: Option<u32>,
    /// The mixer's id of the mix-in that places it, when it is positioned.
    pub bus: Option<u32>,
    pub kind: FeedKind,
    /// The sound's table handle.
    pub handle: u32,
    /// The sound's tag datum, and the range and permutation the table drew.
    pub tag: u32,
    pub range: i8,
    pub permutation: i8,
    /// The loop that holds it and the track in that loop, for a loop's sound.
    pub looping: Option<(u32, u8)>,
    /// Why the host holds its voice at the floor (-10000 mB), if it does:
    /// `"no level"` (the frame gave no channel gain for it), `"no listener"`
    /// (a world sound nobody hears) or `"faded"` (a stop's fade ran out).
    pub silent: Option<&'static str>,
    /// The mixer output it plays on: `"main"`, `"both"` or `"side"` (the
    /// controller's speaker).
    pub output: &'static str,
}

/// The headless table host: hears nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullTableHost;

impl TableHost for NullTableHost {
    fn event(&mut self, _: &TableEvent) {}
    fn frame(&mut self, _: &Scene) {}
}

/// How the host hears a source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// Not positioned: space 0, or an unknown space. Played as it is.
    Flat,
    /// At this place, in the listener's right, up and front axes.
    At([f32; 3]),
    /// A world source with no listener to hear it from. Retail's listener
    /// pick (`0x127d00`) answers -1 for it and the sound is stopped (the
    /// gate refuses it at its start), so it makes no sound. Played flat it
    /// would sit at the head, the origin of every listener's space.
    Silent,
}

/// Where a source plays (`0x129aa0`'s spaces, `0x12abe0`'s position).
///
/// | Space (word 0 bits 24 to 27) | Position |
/// |---|---|
/// | 0, or unknown | [`Heard::Flat`] |
/// | 1, world | words 3 to 5 (word 0 byte 2 is 0), or words 3 and 4 at the listener's height (byte 2 is 1), less the listener; with no listener [`Heard::Silent`] |
/// | 2, listener | words 3 to 5 as forward, left and up |
pub fn heard(source: &SourceParams, ear: Option<&Ear>) -> Heard {
    let w = |i: usize| f32::from_bits(source.0[i]);
    match SourceSpace::decode((source.0[0] >> 24) as u8) {
        SourceSpace::World => {
            let Some(ear) = ear else { return Heard::Silent };
            let p = match (source.0[0] >> 16) as u8 as i8 {
                0 => [w(3), w(4), w(5)],
                1 => [w(3), w(4), ear.position[2]],
                _ => return Heard::Flat,
            };
            let r = [p[0] - ear.position[0], p[1] - ear.position[1], p[2] - ear.position[2]];
            let dot = |a: [f32; 3]| r[0] * a[0] + r[1] * a[1] + r[2] * a[2];
            Heard::At([-dot(ear.left), dot(ear.up), dot(ear.forward)])
        }
        SourceSpace::Listener => Heard::At([-w(4), w(5), w(3)]),
        SourceSpace::Plain | SourceSpace::Other(_) => Heard::Flat,
    }
}

/// [`heard`]'s place, `None` for a sound that is not positioned or not heard.
pub fn heard_at(source: &SourceParams, ear: Option<&Ear>) -> Option<[f32; 3]> {
    match heard(source, ear) {
        Heard::At(p) => Some(p),
        Heard::Flat | Heard::Silent => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(space: u32, kind: u32, p: [f32; 3]) -> SourceParams {
        let mut s = SourceParams::default();
        s.0[0] = (space << 24) | (kind << 16);
        for (i, v) in p.into_iter().enumerate() {
            s.0[3 + i] = v.to_bits();
        }
        s
    }

    const EAR: Ear = Ear { position: [10.0, 0.0, 2.0], forward: [1.0, 0.0, 0.0], left: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };

    #[test]
    fn a_world_source_is_heard_where_it_is_from_the_listener() {
        // Ahead 5, to the left 3, above 1: right is minus left.
        assert_eq!(heard_at(&source(1, 0, [15.0, 3.0, 3.0]), Some(&EAR)), Some([-3.0, 1.0, 5.0]));
        // Byte 2 is 1: at the listener's height.
        assert_eq!(heard_at(&source(1, 1, [15.0, 3.0, 9.0]), Some(&EAR)), Some([-3.0, 0.0, 5.0]));
        assert_eq!(heard_at(&source(1, 0, [15.0, 3.0, 3.0]), None), None, "no listener: not positioned");
    }

    #[test]
    fn a_world_source_with_no_listener_is_silent_not_flat() {
        assert_eq!(heard(&source(1, 0, [0.0; 3]), None), Heard::Silent);
        assert_eq!(heard(&source(1, 1, [0.0; 3]), None), Heard::Silent);
        // A flat (2D) source needs no listener and is never silenced here.
        assert_eq!(heard(&source(0, 0, [0.0; 3]), None), Heard::Flat);
        assert_eq!(heard(&source(3, 0, [0.0; 3]), None), Heard::Flat);
    }

    #[test]
    fn nothing_sits_at_the_head_unless_its_source_does() {
        // A world source at the world origin is far from a listener that is not there.
        let Heard::At(p) = heard(&source(1, 0, [0.0; 3]), Some(&EAR)) else { panic!("positioned") };
        assert!((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() > 9.0, "{p:?}");
        // It is at the head only when the listener is at it.
        let here = Ear { position: [0.0; 3], ..EAR };
        assert_eq!(heard(&source(1, 0, [0.0; 3]), Some(&here)), Heard::At([0.0, 0.0, 0.0]));
    }

    #[test]
    fn a_listener_source_is_forward_left_up_and_space_0_is_not_positioned() {
        assert_eq!(heard_at(&source(2, 0, [4.0, 1.0, -1.0]), None), Some([-1.0, -1.0, 4.0]));
        assert_eq!(heard_at(&source(0, 0, [4.0, 1.0, -1.0]), Some(&EAR)), None);
        assert_eq!(heard_at(&source(3, 0, [4.0, 1.0, -1.0]), Some(&EAR)), None);
    }
}

/// One playback parameter (`sound_playback_parameter_definition`, 16
/// bytes): the value over the sound's scale from `scale[0]` to `scale[1]`,
/// plus `random[0]` and a draw of up to `random[1]` either way
/// (`0x219880`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackParam {
    pub scale: [f32; 2],
    pub random: [f32; 2],
}

/// A playback filter row (`0x48` bytes): type (0 parametric EQ, 1 DLS2,
/// 2 both), width, then left frequency, left gain, right frequency, right
/// gain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilterRow {
    pub kind: u32,
    pub width: i32,
    pub params: [PlaybackParam; 4],
}

/// The GP DSP effect a sound's effect template names, with its parameters
/// as the game writes them (docs/platform/audio/dsp-effects.md).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DspEffectParams {
    /// `sfx_mono_distortion` (DSP effect 1): level, pre frequency, pre gain,
    /// pre Q, post frequency, post gain, post Q.
    MonoDistortion([f32; 7]),
}

/// A DSP effect and the mix bin the voice sends to it on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectSend {
    pub bin: u32,
    pub effect: DspEffectParams,
    /// The playback row's 3D radio flag. The host centres this radio send.
    pub radio_3d: bool,
}

/// A sound's custom playback (`0x222770`): the rows its tag's playback and
/// its custom row name, and the seed their variance draws from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackFx {
    pub seed: u32,
    pub filter: Option<FilterRow>,
    /// Delay, frequency, pitch modulation.
    pub pitch_lfo: Option<[PlaybackParam; 3]>,
    /// Delay, frequency, cutoff modulation, gain modulation.
    pub filter_lfo: Option<[PlaybackParam; 4]>,
    pub effect: Option<EffectSend>,
}

impl PlaybackFx {
    pub fn is_empty(&self) -> bool {
        self.filter.is_none() && self.pitch_lfo.is_none() && self.filter_lfo.is_none() && self.effect.is_none()
    }
}

#[cfg(test)]
mod pad_tests {
    use super::*;
    use crate::class::*;

    #[test]
    fn local_effects_go_to_the_pad_but_music_gunfire_and_projectiles_stay_on_main() {
        assert_eq!(pad_output(18, false, true, 1), Pad::Pad);
        for class in [MUSIC, CINEMATIC_MUSIC, WEAPON_FIRE, PROJECTILE_IMPACT, PROJECTILE_DETONATION, PROJECTILE_FLYBY] {
            assert_eq!(pad_output(class, false, true, 1), Pad::Main, "class {class}");
        }
    }

    #[test]
    fn an_unowned_game_event_or_ui_sound_goes_to_the_pad() {
        assert_eq!(pad_output(UI, false, false, 1), Pad::Pad);
        assert_eq!(pad_output(GAME_EVENT, false, false, 1), Pad::Pad);
        assert_eq!(pad_output(18, false, false, 1), Pad::Main);
        assert_eq!(pad_output(33, false, false, 1), Pad::Main);
    }

    #[test]
    fn the_announcer_stays_on_main() {
        assert_eq!(pad_output(UI, true, false, 1), Pad::Main);
        assert_eq!(pad_output(GAME_EVENT, true, false, 1), Pad::Main);
    }

    #[test]
    fn nothing_goes_to_a_pad_without_exactly_one_local_player() {
        for players in [0, 2, 4] {
            assert_eq!(pad_output(18, false, true, players), Pad::Main);
            assert_eq!(pad_output(UI, false, false, players), Pad::Main);
        }
    }
}
