//! The VR section's wide shot: the settings the Screenshot menu keeps, the
//! `vr.capture` it sends, and the two things a finished shot offers, Reveal
//! in Finder and Copy (docs/apps/studio/game-view.md, "Enable VR").
//!
//! The settings are remembered in `studio/vr-wide.json` in the agent
//! cache, read the first time the section needs them and written when a
//! setting changes.

use std::path::{Path, PathBuf};
use std::process::Command;

use agent_proto_vr::wide::{FOV_DEFAULT_DEG, FOV_MAX_DEG, FOV_MIN_DEG, Lens, PIXELS_MAX, Projection, SIDE_MAX, SIDE_MIN, SIZE_DEFAULT};
use agent_proto_vr::VrCaptureParams;
use serde_json::{Value, json};

use super::State;

/// The sizes the menu offers (the API takes any size the game allows).
pub const SIZES: [[u32; 2]; 4] = [[1920, 1080], [2560, 1440], [3840, 2160], [4096, 2048]];

/// What a wide shot is taken with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WideSettings {
    pub fov_deg: f32,
    pub projection: Projection,
    pub size: [u32; 2],
    /// Keep the horizon level.
    pub level: bool,
    /// Draw the HUD in the world panel.
    pub hud: bool,
}

impl Default for WideSettings {
    fn default() -> Self {
        Self { fov_deg: FOV_DEFAULT_DEG, projection: Projection::Fisheye, size: SIZE_DEFAULT, level: true, hud: false }
    }
}

impl WideSettings {
    /// These settings brought into what the game accepts: the field within
    /// the projection's reach, the size within the game's limits.
    pub fn clamped(mut self) -> Self {
        let max = self.projection.max_fov_deg().min(FOV_MAX_DEG);
        self.fov_deg = if self.fov_deg.is_finite() { self.fov_deg.clamp(FOV_MIN_DEG, max) } else { FOV_DEFAULT_DEG };
        self.size = self.size.map(|s| s.clamp(SIDE_MIN, SIDE_MAX));
        while u64::from(self.size[0]) * u64::from(self.size[1]) > PIXELS_MAX {
            self.size = self.size.map(|s| (s - s / 8).max(SIDE_MIN));
        }
        self
    }

    /// The `vr.capture` that takes the shot into `out`.
    pub fn params(&self, out: &Path) -> VrCaptureParams {
        VrCaptureParams {
            view: "wide".into(),
            out: Some(out.display().to_string()),
            fov_deg: Some(self.fov_deg),
            projection: Some(self.projection),
            size: Some(self.size),
            level: Some(self.level),
            hud: Some(self.hud),
            ..Default::default()
        }
    }

    /// The menu's line for these settings.
    pub fn summary(&self) -> String {
        format!("{} {:.0} deg, {}x{}", self.projection.name(), self.fov_deg, self.size[0], self.size[1])
    }

    /// `game.vr {op: capture, view: wide}` with any of the settings named;
    /// those left out keep `self`'s. An unreadable one is an error.
    pub fn with_args(mut self, args: &Value) -> Result<Self, String> {
        let get = |k: &str| args.get(k).filter(|v| !v.is_null());
        if let Some(v) = get("fov_deg") {
            self.fov_deg = v.as_f64().ok_or("fov_deg is a number of degrees")? as f32;
        }
        if let Some(v) = get("projection") {
            let name = v.as_str().ok_or("projection is a name")?;
            self.projection = Projection::parse(name).ok_or("projection is fisheye, stereographic, panini or rectilinear")?;
        }
        if let Some(v) = get("size") {
            let side = |i: usize| v.get(i).and_then(Value::as_u64).and_then(|s| u32::try_from(s).ok());
            self.size = match (v.as_array().map(Vec::len), side(0), side(1)) {
                (Some(2), Some(w), Some(h)) => [w, h],
                _ => return Err("size is [width, height] in pixels".into()),
            };
        }
        if let Some(v) = get("level") {
            self.level = v.as_bool().ok_or("level is true or false")?;
        }
        if let Some(v) = get("hud") {
            self.hud = v.as_bool().ok_or("hud is true or false")?;
        }
        // A range the game refuses is refused here, by the same rule.
        Lens::new(self.projection, self.fov_deg)?;
        if self.size.iter().any(|s| !(SIDE_MIN..=SIDE_MAX).contains(s)) || u64::from(self.size[0]) * u64::from(self.size[1]) > PIXELS_MAX {
            return Err(format!("size sides are {SIDE_MIN} to {SIDE_MAX} pixels, {PIXELS_MAX} in all"));
        }
        Ok(self)
    }

    pub fn to_json(&self) -> Value {
        json!({"fov_deg": self.fov_deg, "projection": self.projection.name(), "size": self.size, "level": self.level, "hud": self.hud})
    }

    /// Settings read back from [`Self::to_json`]; anything unreadable keeps
    /// its default, and the result is within what the game accepts.
    pub fn from_json(v: &Value) -> Self {
        let mut s = Self::default();
        if let Some(x) = v.get("fov_deg").and_then(Value::as_f64) {
            s.fov_deg = x as f32;
        }
        if let Some(p) = v.get("projection").and_then(Value::as_str).and_then(Projection::parse) {
            s.projection = p;
        }
        if let Some(a) = v.get("size").and_then(Value::as_array)
            && let [Some(w), Some(h)] = [0, 1].map(|i| a.get(i).and_then(Value::as_u64).and_then(|s| u32::try_from(s).ok()))
        {
            s.size = [w, h];
        }
        s.level = v.get("level").and_then(Value::as_bool).unwrap_or(s.level);
        s.hud = v.get("hud").and_then(Value::as_bool).unwrap_or(s.hud);
        s.clamped()
    }

    /// Where the settings are kept.
    pub fn file() -> PathBuf {
        agent_proto::cache_dir().join("studio").join("vr-wide.json")
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map_or_else(Self::default, |v| Self::from_json(&v))
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(&self.to_json())?)
    }
}

/// The program and arguments that show `path` in the system's file
/// manager, selected where it can be.
pub fn reveal_command(path: &Path) -> (&'static str, Vec<String>) {
    let shown = path.display().to_string();
    if cfg!(target_os = "macos") {
        ("open", vec!["-R".into(), shown])
    } else if cfg!(target_os = "windows") {
        ("explorer", vec![format!("/select,{shown}")])
    } else {
        ("xdg-open", vec![path.parent().map_or_else(|| ".".into(), |d| d.display().to_string())])
    }
}

/// The program and arguments that put the PNG at `path` on the clipboard as
/// a picture; `None` where the system has no command for it.
pub fn copy_command(path: &Path) -> Option<(&'static str, Vec<String>)> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    // The path rides as an argument of the script, never inside it.
    let script = "on run argv\nset the clipboard to (read (POSIX file (item 1 of argv)) as «class PNGf»)\nend run";
    Some(("osascript", vec!["-e".into(), script.into(), path.display().to_string()]))
}

fn run(program: &'static str, args: Vec<String>) -> Result<(), String> {
    let out = Command::new(program).args(&args).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

impl State {
    /// The wide shot's settings, read from disk the first time.
    pub fn wide(&mut self) -> WideSettings {
        if !self.wide_loaded {
            self.wide_loaded = true;
            self.wide = WideSettings::load_from(&WideSettings::file());
        }
        self.wide
    }

    /// Keeps `settings` for the next shot; [`Self::flush_wide`] writes them.
    pub fn set_wide(&mut self, settings: WideSettings) {
        let settings = settings.clamped();
        if self.wide() != settings {
            self.wide = settings;
            self.wide_dirty = true;
        }
    }

    /// Writes the settings a change left unwritten (a slider drag changes
    /// them every frame; the panel flushes once the mouse is up).
    pub fn flush_wide(&mut self) {
        if !std::mem::take(&mut self.wide_dirty) {
            return;
        }
        if let Err(why) = self.wide.save_to(&WideSettings::file()) {
            self.say(format!("The wide shot's settings were not saved: {why}"), true);
        }
    }

    /// Shows the shot on screen in the file manager.
    pub fn reveal_shot(&mut self) {
        let Some(path) = self.shot.as_ref().map(|s| s.path.clone()) else { return };
        let (program, args) = reveal_command(&path);
        match run(program, args) {
            Ok(()) => self.say(format!("Showing {}", path.display()), false),
            Err(why) => self.say(format!("Could not show the capture: {why}"), true),
        }
    }

    /// Puts the shot on the clipboard as a picture.
    pub fn copy_shot(&mut self) {
        let Some(path) = self.shot.as_ref().map(|s| s.path.clone()) else { return };
        let Some((program, args)) = copy_command(&path) else {
            self.say("Copy puts a picture on the clipboard on macOS only; Reveal shows the file", true);
            return;
        };
        match run(program, args) {
            Ok(()) => self.say("Copied the capture", false),
            Err(why) => self.say(format!("Could not copy the capture: {why}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_games() {
        let s = WideSettings::default();
        assert_eq!((s.fov_deg, s.projection, s.size, s.level, s.hud), (150.0, Projection::Fisheye, [2560, 1440], true, false));
        assert_eq!(s.clamped(), s);
        assert_eq!(s.summary(), "fisheye 150 deg, 2560x1440");
    }

    #[test]
    fn the_params_name_the_wide_view_and_pass_the_game_s_own_check() {
        let s = WideSettings { fov_deg: 120.0, projection: Projection::Panini, size: [1920, 1080], level: false, hud: true };
        let p = s.params(Path::new("/tmp/w.png"));
        assert_eq!(p.view, "wide");
        let shot = p.wide().unwrap().unwrap();
        assert_eq!((shot.lens.fov_deg, shot.lens.projection, shot.size, shot.level, shot.hud), (120.0, Projection::Panini, [1920, 1080], false, true));
        let sent = serde_json::to_value(&p).unwrap();
        assert_eq!(sent["out"], "/tmp/w.png");
        assert_eq!(sent["projection"], "panini");
    }

    #[test]
    fn a_setting_past_what_the_projection_reaches_is_brought_back() {
        let s = WideSettings { fov_deg: 200.0, projection: Projection::Rectilinear, size: [20000, 10], ..Default::default() }.clamped();
        assert_eq!(s.fov_deg, 170.0);
        assert_eq!(s.size, [8192, 16]);
        assert!(s.params(Path::new("x.png")).wide().is_ok());
        let nan = WideSettings { fov_deg: f32::NAN, ..Default::default() }.clamped();
        assert_eq!(nan.fov_deg, 150.0);
        // Both sides large: shrunk until the picture is within the game's pixel count.
        let big = WideSettings { size: [8192, 8192], ..Default::default() }.clamped();
        assert!(u64::from(big.size[0]) * u64::from(big.size[1]) <= PIXELS_MAX);
        assert!(big.params(Path::new("x.png")).wide().is_ok());
    }

    #[test]
    fn the_api_names_what_it_changes_and_keeps_the_rest() {
        let base = WideSettings { projection: Projection::Stereographic, ..Default::default() };
        let s = base.with_args(&json!({"op": "capture", "view": "wide", "fov_deg": 100, "size": [1000, 500]})).unwrap();
        assert_eq!((s.fov_deg, s.projection, s.size), (100.0, Projection::Stereographic, [1000, 500]));
        assert_eq!(base.with_args(&json!({})).unwrap(), base);
        for bad in [
            json!({"fov_deg": "wide"}),
            json!({"fov_deg": 50}),
            json!({"projection": "equirect"}),
            json!({"projection": "panini", "fov_deg": 180}),
            json!({"size": [100]}),
            json!({"size": [4, 4]}),
            json!({"size": [8192, 8192]}),
            json!({"level": 1}),
            json!({"hud": "yes"}),
        ] {
            assert!(base.with_args(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_settings_are_kept_between_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio").join("vr-wide.json");
        assert_eq!(WideSettings::load_from(&path), WideSettings::default(), "no file, the defaults");
        let s = WideSettings { fov_deg: 175.0, projection: Projection::Stereographic, size: [3840, 2160], level: false, hud: true };
        s.save_to(&path).unwrap();
        assert_eq!(WideSettings::load_from(&path), s);
        // A damaged file, or one with a value the game would refuse, is not trusted.
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(WideSettings::load_from(&path), WideSettings::default());
        std::fs::write(&path, br#"{"fov_deg": 500, "projection": "panini", "size": [1, 1], "level": 3}"#).unwrap();
        let read = WideSettings::load_from(&path);
        assert_eq!((read.fov_deg, read.size, read.level), (170.0, [16, 16], true));
    }

    #[test]
    fn reveal_and_copy_take_the_path_as_an_argument() {
        let path = Path::new("/tmp/a b/wide.png");
        let (program, args) = reveal_command(path);
        assert!(!program.is_empty());
        assert!(args.iter().any(|a| a.contains("a b")), "{args:?}");
        if cfg!(target_os = "macos") {
            assert_eq!((program, args[0].as_str()), ("open", "-R"));
            let (program, args) = copy_command(path).unwrap();
            assert_eq!(program, "osascript");
            assert_eq!(args.last().unwrap(), "/tmp/a b/wide.png");
            assert!(!args[1].contains("a b"), "the path is not in the script text");
        } else {
            assert!(copy_command(path).is_none());
        }
    }
}
