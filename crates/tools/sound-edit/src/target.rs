//! The game's sound a project is made for: which tag and take it is saved
//! over, and what the tag then says of how it is heard. The package build
//! writes it (`workspace::sound`).
use serde::{Deserialize, Serialize};

use crate::mixdown::{GAME_RATES, Output};

/// The furthest a distance may be, world units.
const FURTHEST: f64 = 10_000.0;
/// The most a pitch may differ, cents: two octaves.
const BEND: i16 = 2_400;

/// The longest a sound that is heard now and then waits, seconds.
const LONGEST: f64 = 3_600.0;

/// Where a project goes. A setting left out keeps what the sound has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The tag's path (`sound\weapons\rifle\fire`).
    pub tag: String,
    /// The pitch range, and which of its permutations.
    #[serde(default)]
    pub range: usize,
    #[serde(default)]
    pub permutation: usize,
    /// `tag` is a looping sound (`lsnd`), and the parts go into the sounds
    /// this track of it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looping: Option<Looping>,
    /// A sound class, by name or number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// At its loudest up to the first, silent past the second: world units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<[f64; 2]>,
    /// How much lower and higher it may play each time, cents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_cents: Option<[i16; 2]>,
    /// The kind that supplied the starting values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SoundKind>,
    /// The reference sound on the disc from which the kind was filled in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind_reference: Option<String>,
    /// The rate and channel layout the package should write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<GameFormat>,
    /// The lowest and highest gain the game draws, dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<[f64; 2]>,
    /// Labels to save as consecutive permutations, in timeline order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<u64>,
    /// A looping sound's detail is heard once in so many seconds, from the
    /// first to the second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<[f64; 2]>,
    /// When a detail is heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

/// While which of a looping sound's two ways a detail of it is heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    #[default]
    Always,
    /// Until a script asks for the alternate.
    Usual,
    Alternate,
}

/// Which sounds of a looping sound: those of a track, for as it usually goes
/// or for when a script asks for the alternate, or one that does not go
/// round.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Looping {
    #[serde(default)]
    pub track: usize,
    #[serde(default)]
    pub alternate: bool,
    /// The one sound the track plays when its alternate goes back to what it
    /// usually plays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub way_out: bool,
    /// The detail of that number: a sound of no track, heard now and then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<usize>,
}

impl Looping {
    pub fn track(track: usize, alternate: bool) -> Self {
        Looping { track, alternate, ..Looping::default() }
    }

    pub fn way_out(track: usize) -> Self {
        Looping { way_out: true, ..Looping::track(track, true) }
    }

    pub fn detail(n: usize) -> Self {
        Looping { detail: Some(n), ..Looping::default() }
    }

    /// Whether it has a loop, with what is before and after it. The others
    /// are one sound.
    pub fn goes_round(&self) -> bool {
        !self.way_out && self.detail.is_none()
    }

    fn check(&self) -> Result<(), String> {
        if self.detail.is_some() && *self != Looping::detail(self.detail.unwrap_or_default()) {
            return Err("a detail is of the whole looping sound, and of no track".into());
        }
        if self.way_out && !self.alternate {
            return Err("way_out is the way out of a track's alternate: say alternate too".into());
        }
        Ok(())
    }
}

impl Target {
    pub fn new(tag: &str) -> Self {
        Target {
            tag: tag.to_owned(),
            ..Target::default()
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let t = &self.tag;
        if t.trim().is_empty()
            || t.starts_with(['/', '\\'])
            || t.contains("..")
            || t.contains(['\0', ':'])
        {
            return Err(format!("{t:?} is not a sound's path"));
        }
        self.looping.map_or(Ok(()), |l| l.check())?;
        if (self.every.is_some() || self.when.is_some()) && self.looping.is_none_or(|l| l.detail.is_none()) {
            return Err("every and when are of a looping sound's detail, which this does not go into".into());
        }
        self.every.map_or(Ok(()), check_every)?;
        self.distance.map_or(Ok(()), check_distance)?;
        self.pitch_cents.map_or(Ok(()), check_pitch)?;
        self.volume_db.map_or(Ok(()), check_volume)?;
        self.format.map_or(Ok(()), GameFormat::check)?;
        if !self.labels.is_empty() && self.looping.is_some() {
            return Err("save the loop from its loop marks. Label takes are of individual sounds".into());
        }
        if self.labels.iter().enumerate().any(|(i, label)| self.labels[..i].contains(label)) {
            return Err("use each label once".into());
        }
        Ok(())
    }
}

fn check_every([low, high]: [f64; 2]) -> Result<(), String> {
    if low.is_finite() && low >= 0.0 && low <= high && high > 0.0 && high <= LONGEST {
        Ok(())
    } else {
        Err(format!("every {low} to {high} s: the shorter first, up to {LONGEST}"))
    }
}

pub(crate) fn check_distance([near, far]: [f64; 2]) -> Result<(), String> {
    if near.is_finite() && near >= 0.0 && near < far && far <= FURTHEST {
        Ok(())
    } else {
        Err(format!(
            "distance {near} to {far}: the first is less than the second, both from 0 to {FURTHEST}"
        ))
    }
}

pub(crate) fn check_pitch([low, high]: [i16; 2]) -> Result<(), String> {
    if low <= high && low >= -BEND && high <= BEND {
        Ok(())
    } else {
        Err(format!(
            "pitch_cents {low} to {high}: the lower first, both within {BEND}"
        ))
    }
}

/// Sound categories presented in the game destination picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    Gun,
    Footstep,
    Speech,
    Loop,
    Door,
    Impact,
    Ambience,
    Music,
    Ui,
}

impl SoundKind {
    pub const ALL: [Self; 9] = [
        Self::Gun,
        Self::Footstep,
        Self::Speech,
        Self::Loop,
        Self::Door,
        Self::Impact,
        Self::Ambience,
        Self::Music,
        Self::Ui,
    ];

    /// The sound classes eligible to supply this kind's settings.
    pub fn classes(self) -> &'static [&'static str] {
        match self {
            Self::Gun => &["weapon_fire"],
            Self::Footstep => &["unit_footsteps"],
            Self::Speech => &["unit_dialog", "mission_dialog", "cinematic_dialog", "cortana_mission", "cortana_cinematic"],
            Self::Loop => &["object_looping", "vehicle_engine", "device_machinery", "device_stationary", "weapon_idle"],
            Self::Door => &["device_door"],
            Self::Impact => &["object_impacts", "projectile_impact", "vehicle_collision", "particle_impacts"],
            Self::Ambience => &["ambient_nature", "ambient_machinery"],
            Self::Music => &["music", "cinematic_music"],
            Self::Ui => &["ui", "game_event"],
        }
    }
}

/// A rate and channel layout for the game's Xbox ADPCM writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameFormat {
    pub rate: u32,
    pub channels: u16,
}

impl GameFormat {
    pub fn check(self) -> Result<(), String> {
        if GAME_RATES.contains(&self.rate) && (1..=2).contains(&self.channels) {
            Ok(())
        } else {
            Err("Game sound format needs 22,050, 32,000 or 44,100 Hz and mono or stereo".into())
        }
    }

    pub fn output(self) -> Output {
        Output { rate: self.rate, channels: self.channels, dither: true }
    }
}

pub(crate) fn check_volume([low, high]: [f64; 2]) -> Result<(), String> {
    let edge = crate::edit::MAX_GAIN_DB;
    if (-edge..=edge).contains(&low) && (low..=edge).contains(&high) {
        Ok(())
    } else {
        Err(format!("volume: lowest and highest first, both within {edge} dB"))
    }
}
