//! `card` items: the camera a Halo 1 level's menu picture is rendered from
//! (docs/games/h1/level-cards.md).
//!
//! One `<stem>.card.yaml` per level of the store, in the `halo1` package
//! (`content/halo1/cards/`). Studio's `card.render` builds the level from
//! the tag store under its native sandbox ([`build_native`]) and renders
//! this camera at [`CARD_SIZE`]; `h2 h1 cards` writes the PNG to each of
//! [`destinations`].
//!
//! ```yaml
//! level: bloodgulch            # the file's stem
//! eye: [110.1, -173.3, 5.2]    # world units
//! look_at: [65.9, -118.0, 1.4] # or yaw/pitch, degrees (Halo's facing; pitch up)
//! fov: 60                      # vertical, degrees (default 60)
//! lighting: game               # Studio's view.lighting mode (default game)
//! ```
//!
//! [`default_camera`] makes a card from a level's player spawns and BSP
//! bounds (`h2 h1 cards --init`): a campaign level looks out from its
//! first start; a multiplayer level looks across the spawns' centre from
//! the spawn farthest out that faces it, lifted above the floor.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::build::{Failure, Loaded};
use crate::builders::Job;
use crate::level_sandbox::{BuiltFile, NATIVE, build_file, level_ref, target_of};
use crate::sandbox::{Resolved, Sandbox, resolve};

pub use level_store::LevelKind;

/// A card file's suffix.
pub const SUFFIX: &str = ".card.yaml";
/// The rendered picture: four times the UI's 220x207 card.
pub const CARD_SIZE: [u32; 2] = [880, 828];
/// The vertical field of view when a card names none, in degrees.
pub const DEFAULT_FOV: f32 = 60.0;
/// The campaign folder Halo 1's levels are under (`<data>/campaigns/halo1`).
pub const CAMPAIGN_KEY: &str = "halo1";
/// A multiplayer package's picture (`h2 h1 convert` and the import name it).
pub const PREVIEW_FILE: &str = "preview.png";
/// A Halo 1 player's eye above its feet, in world units.
pub const EYE: f32 = 0.62;

/// Where the camera looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Aim {
    /// At a point.
    LookAt([f32; 3]),
    /// Along a facing: yaw from +x towards +y, pitch up; degrees.
    Angles { yaw: f32, pitch: f32 },
}

/// One level's card camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CardCamera {
    /// The level's store stem (lower case).
    pub level: String,
    pub eye: [f32; 3],
    pub aim: Aim,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// Studio's Lighting mode id (`game`, `flat`, ...); `None` is `game`.
    pub lighting: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    level: String,
    eye: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look_at: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pitch: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fov: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lighting: Option<String>,
}

/// Studio's orbit camera for a card: the target, the angles it is seen
/// from (radians; pitch above 0 looks down), the distance and the
/// vertical field of view (radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
}

fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

impl CardCamera {
    /// Reads `<stem>.card.yaml`'s text; `file` names it in errors and its
    /// stem must be the card's `level`.
    pub fn parse(file: &str, text: &str) -> Result<Self, String> {
        let raw: Raw = serde_yaml_ng::from_str(text).map_err(|e| format!("{file}: {e}"))?;
        Self::from_raw(file, raw)
    }

    /// A card from JSON (`card.render`'s `camera`), checked as a file is.
    pub fn from_json(v: &serde_json::Value) -> Result<Self, String> {
        let raw: Raw = serde_json::from_value(v.clone()).map_err(|e| format!("camera: {e}"))?;
        Self::from_raw("camera", raw)
    }

    fn from_raw(file: &str, raw: Raw) -> Result<Self, String> {
        let name = file.rsplit('/').next().unwrap_or(file);
        if let Some(stem) = name.strip_suffix(SUFFIX)
            && !stem.eq_ignore_ascii_case(&raw.level)
        {
            return Err(format!("{file}: `level: {}` must be {stem:?}, the file's name", raw.level));
        }
        if raw.level.is_empty() {
            return Err(format!("{file}: level is empty"));
        }
        if !finite(&raw.eye) {
            return Err(format!("{file}: eye is not three numbers"));
        }
        let aim = match (raw.look_at, raw.yaw, raw.pitch) {
            (Some(t), None, None) => {
                if !finite(&t) {
                    return Err(format!("{file}: look_at is not three numbers"));
                }
                let d = sub(t, raw.eye);
                if len(d) < 1e-3 {
                    return Err(format!("{file}: look_at is the eye"));
                }
                Aim::LookAt(t)
            }
            (None, Some(yaw), pitch) => {
                let pitch = pitch.unwrap_or(0.0);
                if !finite(&[yaw, pitch]) || !(-89.0..=89.0).contains(&pitch) {
                    return Err(format!("{file}: pitch is -89..89 degrees"));
                }
                Aim::Angles { yaw, pitch }
            }
            (Some(_), _, _) => return Err(format!("{file}: look_at or yaw/pitch, not both")),
            (None, None, _) => return Err(format!("{file}: look_at or yaw (and pitch) says where it looks")),
        };
        let fov = raw.fov.unwrap_or(DEFAULT_FOV);
        if !(10.0..=120.0).contains(&fov) {
            return Err(format!("{file}: fov is 10..120 degrees, not {fov}"));
        }
        Ok(Self {
            level: raw.level.to_ascii_lowercase(),
            eye: raw.eye,
            aim,
            fov,
            lighting: raw.lighting,
        })
    }

    /// The card as its file's text.
    pub fn to_yaml(&self) -> String {
        let r = |v: f32| (v * 100.0).round() / 100.0;
        let v3 = |v: [f32; 3]| format!("[{}, {}, {}]", r(v[0]), r(v[1]), r(v[2]));
        let mut s = format!(
            "# {}'s menu picture camera (docs/games/h1/level-cards.md).\n\
             # Made by `h2 h1 cards --init` from the level's player spawns and BSP\n\
             # bounds; edit freely.\n\
             level: {}\neye: {}\n",
            self.level,
            self.level,
            v3(self.eye)
        );
        match self.aim {
            Aim::LookAt(t) => s.push_str(&format!("look_at: {}\n", v3(t))),
            Aim::Angles { yaw, pitch } => {
                s.push_str(&format!("yaw: {}\npitch: {}\n", r(yaw), r(pitch)))
            }
        }
        s.push_str(&format!("fov: {}\n", r(self.fov)));
        if let Some(l) = &self.lighting {
            s.push_str(&format!("lighting: {l}\n"));
        }
        s
    }

    /// The point looked at: `look_at`, or ten units along the facing.
    pub fn target(&self) -> [f32; 3] {
        match self.aim {
            Aim::LookAt(t) => t,
            Aim::Angles { yaw, pitch } => {
                let (sy, cy) = yaw.to_radians().sin_cos();
                let (sp, cp) = pitch.to_radians().sin_cos();
                add(self.eye, [10.0 * cy * cp, 10.0 * sy * cp, 10.0 * sp])
            }
        }
    }

    /// Studio's orbit camera with this eye and aim
    /// (`scenario_edit::geometry::Camera`: forward is
    /// `[-cos yaw cos pitch, -sin yaw cos pitch, -sin pitch]`).
    pub fn orbit(&self) -> Orbit {
        let target = self.target();
        let d = sub(target, self.eye);
        let distance = len(d);
        let f = [d[0] / distance, d[1] / distance, d[2] / distance];
        let pitch = (-f[2]).clamp(-1.0, 1.0).asin();
        let yaw = (-f[1]).atan2(-f[0]);
        Orbit {
            target,
            yaw,
            pitch,
            distance,
            fov_y: self.fov.to_radians(),
        }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn len(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// A player spawn: where, and its facing (radians from +x towards +y).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spawn {
    pub position: [f32; 3],
    pub facing: f32,
}

/// The card a level gets with none written: see the module's page.
/// `bounds` are its BSPs' world bounds (`[x min, x max, y min, y max, z
/// min, z max]`); the lift above a multiplayer spawn stays under the
/// smallest one holding the spawn. `None` with no spawns.
pub fn default_camera(
    level: &str,
    kind: LevelKind,
    spawns: &[Spawn],
    bounds: &[[f32; 6]],
) -> Option<CardCamera> {
    let first = spawns.first()?;
    let looking_out = |s: &Spawn| CardCamera {
        level: level.to_ascii_lowercase(),
        eye: add(s.position, [0.0, 0.0, EYE + 0.3]),
        aim: Aim::Angles {
            yaw: s.facing.to_degrees(),
            pitch: -5.0,
        },
        fov: DEFAULT_FOV,
        lighting: None,
    };
    if kind == LevelKind::Campaign {
        return Some(looking_out(first));
    }
    let n = spawns.len() as f32;
    let mean = |i: usize| spawns.iter().map(|s| s.position[i]).sum::<f32>() / n;
    let centre = [mean(0), mean(1), mean(2)];
    // The spawn farthest out, weighed by how much it faces the centre.
    let mut best: Option<(&Spawn, f32, f32)> = None;
    for s in spawns {
        let (dx, dy) = (centre[0] - s.position[0], centre[1] - s.position[1]);
        let dist = dx.hypot(dy);
        if dist < 1e-3 {
            continue;
        }
        let cos = (s.facing.cos() * dx + s.facing.sin() * dy) / dist;
        let score = dist * (1.0 + cos) / 2.0;
        if best.is_none_or(|(_, b, _)| score > b) {
            best = Some((s, score, dist));
        }
    }
    let Some((s, _, dist)) = best else {
        return Some(looking_out(first));
    };
    let lift = (0.15 * dist).clamp(0.5, 4.0);
    let mut z = s.position[2] + EYE + lift;
    let p = s.position;
    let top = bounds
        .iter()
        .filter(|b| (b[0]..=b[1]).contains(&p[0]) && (b[2]..=b[3]).contains(&p[1]) && (b[4]..=b[5]).contains(&p[2]))
        .map(|b| b[5])
        .reduce(f32::min);
    if let Some(top) = top
        && z > top - 0.25
    {
        z = (p[2] + EYE).max(top - 0.25);
    }
    Some(CardCamera {
        level: level.to_ascii_lowercase(),
        eye: [p[0], p[1], z],
        aim: Aim::LookAt([centre[0], centre[1], centre[2] + EYE]),
        fov: DEFAULT_FOV,
        lighting: None,
    })
}

/// Where a level's picture goes under `data_root`. A campaign level: its
/// card, `campaigns/halo1/cards/<level>.png`. A multiplayer map:
/// `preview.png` in its store level's folder
/// (`tags/halo1/levels/<level>/`), which the map list reads as the
/// level's package (`game_core::new_maps`).
pub fn destinations(data_root: &Path, level: &str, kind: LevelKind) -> Vec<PathBuf> {
    let level = level.to_ascii_lowercase();
    match kind {
        LevelKind::Campaign => vec![
            data_root
                .join("campaigns")
                .join(CAMPAIGN_KEY)
                .join(content::names::CARDS_DIR)
                .join(format!("{level}.png")),
        ],
        LevelKind::Multiplayer => vec![
            content::store::tags_root(data_root)
                .join("halo1")
                .join("levels")
                .join(&level)
                .join(PREVIEW_FILE),
        ],
    }
}

/// Every card of the set, by level, a later package's over an earlier
/// one's; with the item's problems.
pub fn cards_of(set: &[Loaded]) -> (Vec<CardCamera>, Vec<String>) {
    let mut out: Vec<CardCamera> = Vec::new();
    let mut problems = Vec::new();
    for p in set {
        for item in &p.package.manifest.items {
            if item.kind != content::package::Kind::Card {
                continue;
            }
            let source = item.source.as_deref().unwrap_or("");
            let Some(bytes) = p.files.get(source) else {
                problems.push(format!("{}: {source}: not in the package", p.package.manifest.package.id));
                continue;
            };
            let card = std::str::from_utf8(bytes)
                .map_err(|e| format!("{source}: not text: {e}"))
                .and_then(|t| CardCamera::parse(source, t));
            match card {
                Ok(c) => {
                    out.retain(|o| o.level != c.level);
                    out.push(c);
                }
                Err(e) => problems.push(format!("{}: {e}", p.package.manifest.package.id)),
            }
        }
    }
    out.sort_by(|a, b| a.level.cmp(&b.level));
    (out, problems)
}

/// The set's sandbox tables (its `sandbox` items).
pub fn sandboxes_of(set: &[Loaded]) -> Result<Vec<Sandbox>, String> {
    let mut out = Vec::new();
    for p in set {
        for item in &p.package.manifest.items {
            if item.kind != content::package::Kind::Sandbox {
                continue;
            }
            let source = item.source.as_deref().unwrap_or("");
            let text = p
                .files
                .get(source)
                .and_then(|b| std::str::from_utf8(b).ok())
                .ok_or_else(|| format!("{}: {source}: not in the package", p.package.manifest.package.id))?;
            out.push(Sandbox::parse(source, text).map_err(|e| e.to_string())?);
        }
    }
    Ok(out)
}

/// The set's sandboxes resolved against the store at `store`.
pub fn resolved_sandboxes(store: &Path, set: &[Loaded]) -> Result<Resolved, String> {
    let keys: BTreeSet<_> = tags::repo::TagRepo::open(store)
        .map_err(|e| format!("the store at {}: {e}", store.display()))?
        .scan()
        .map_err(|e| format!("the store at {}: {e}", store.display()))?
        .into_iter()
        .collect();
    resolve(sandboxes_of(set)?, &keys).map_err(|e| e.to_string())
}

/// A card's level as the store's Halo 1 entry: cards are Halo 1's, and a
/// bare stem a retail map also has (`beavercreek`) would read the retail
/// manifest (docs/apps/app/level-boot.md, "A name the disc and the store
/// both have").
pub fn halo1_level(level: &str) -> String {
    if level_store::key::split_qualified(level).is_some() { level.to_owned() } else { format!("halo1/{level}") }
}

/// The kind of a card's level in the store at `store`: `Ok(None)` when the
/// store has no Halo 1 entry of that stem, an error naming why when it has
/// one that does not read (an entry this build cannot parse, such as a
/// newer import's source kind; no Halo 2 base manifest). Such a level is
/// in the store, and `card.list` says why rather than "not in the store".
pub fn store_kind(store: &Path, level: &str) -> Result<Option<LevelKind>, String> {
    let level = halo1_level(level);
    let entry = level_store::LevelEntry::find(store, &level).map_err(|e| format!("{level}: {e}"))?;
    if entry.is_none() {
        return Ok(None);
    }
    let l = level_ref(store, &level)?;
    if l.halo1.is_none() {
        return Ok(None);
    }
    Ok(Some(match l.cache_type {
        map::CacheType::Campaign => LevelKind::Campaign,
        _ => LevelKind::Multiplayer,
    }))
}

/// What a card renders: level `level` of the store at `store` built under
/// its native sandbox from the set's tables, and its kind.
pub fn build_native(
    store: &Path,
    set: &[Loaded],
    level: &str,
) -> Result<(BuiltFile, Option<LevelKind>), String> {
    let sandboxes = resolved_sandboxes(store, set)?;
    let l = level_ref(store, &halo1_level(level))?;
    let target = target_of(NATIVE, &l, &sandboxes)?;
    let kind = l.halo1.is_some().then_some(match l.cache_type {
        map::CacheType::Campaign => LevelKind::Campaign,
        _ => LevelKind::Multiplayer,
    });
    Ok((build_file(store, &sandboxes, &l, &target)?, kind))
}

// ---- the item ----

fn read(job: &Job<'_>) -> Result<CardCamera, Failure> {
    if job.item.kind != content::package::Kind::Card {
        return Err("not a card item".into());
    }
    if job.item.tag.is_some() {
        return Err("a card item adds no tag: drop `tag`".into());
    }
    let source = job.item.source.as_deref().unwrap_or("");
    if !source.ends_with(SUFFIX) {
        return Err(format!("{source}: a card file ends in {SUFFIX}").into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    Ok(CardCamera::parse(source, text)?)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: `h2 h1 cards` reads the set's cards. The
/// item is read again so a build stops on a bad one.
pub fn apply(_cx: &mut crate::build::Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
