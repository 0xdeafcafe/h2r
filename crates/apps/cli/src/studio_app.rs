//! `ick.app`: the macOS bundle that puts Studio in the Dock
//! (docs/apps/cli/building.md, "ick in the Dock").
//!
//! `h2 update` writes it to `~/Applications/ick.app` (`--app-dir` picks
//! another folder): an Info.plist, a copy of the installed `h2studio` as
//! the bundle's program, a start script, and ick's icon (`app_icon::ick`
//! uses the bundled portrait unless overridden). macOS gives notifications,
//! and the bundle's name, only to a program that is inside the bundle.
//!
//! The program hands a start from the Dock to the script
//! (`studio::dock_start`), the script execs the installed `h2 studio`, which
//! gets the game ready, and that execs the bundle's program again
//! ([`editor`]): one process and one Dock tile. A reinstall swaps the new
//! bundle in at the same path, so a Dock pin, which follows the path, stays.
//! `h2 update --dock` pins it once.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use crate::update_cmd::EDITOR_BIN;

/// The bundle's folder name, and so the Dock's label.
pub(crate) const APP_NAME: &str = "ick.app";
/// The game's bundle is `red.forbes.h2recomp.mac` (ship/platform/macos).
pub(crate) const BUNDLE_ID: &str = "red.forbes.h2recomp.ick";
/// The product's name (crates/apps/studio/src/brand.rs, PRODUCT): the cli
/// does not link the editor crate.
const PRODUCT: &str = "ick";
/// Set by the start script to the bundle's path. Studio then leaves the Dock
/// tile's icon to the bundle instead of setting the plated game icon, and
/// `h2 studio` runs the bundle's program ([`editor`]).
pub(crate) const APP_ENV: &str = "H2_STUDIO_APP";
/// The bundle's program, which is also its CFBundleExecutable.
const PROGRAM: &str = "Contents/MacOS/ick";
/// The start script (`studio::dock_start::SCRIPT`).
const START: &str = "Contents/Resources/start";
/// What the bundle was made from ([`made_from`]).
const MADE_FROM: &str = "Contents/Resources/made-from";
/// The environment a launch from the Dock lacks and `h2 studio` reads:
/// the image's build settings, so Studio checks the same image the shell's
/// `h2 play` and `h2 update` built, and where the disc and data are.
const RECORDED_ENV: &[&str] =
    &["H2_OPT", "H2_DEBUG", "H2_CPU", "H2_TIER", "H2_DISC", "H2_IMAGE", "H2_DATA", "H2_OBJ_CACHE"];
/// The iconset's PNGs: `iconutil` names each representation by file name.
const ICONSET: &[(&str, u32)] = &[
    ("icon_16x16", 16),
    ("icon_16x16@2x", 32),
    ("icon_32x32", 32),
    ("icon_32x32@2x", 64),
    ("icon_128x128", 128),
    ("icon_128x128@2x", 256),
    ("icon_256x256", 256),
    ("icon_256x256@2x", 512),
    ("icon_512x512", 512),
    ("icon_512x512@2x", 1024),
];
const LSREGISTER: &str =
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// `~/Applications`, where the app goes without `--app-dir`.
pub(crate) fn default_dir(home: Option<&Path>) -> Result<PathBuf> {
    Ok(home.context("HOME is not set; give the folder: --app-dir DIR")?.join("Applications"))
}

/// The bundle's Info.plist.
pub(crate) fn info_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>{PRODUCT}</string>
    <key>CFBundleIdentifier</key>
    <string>{BUNDLE_ID}</string>
    <key>CFBundleName</key>
    <string>{PRODUCT}</string>
    <key>CFBundleDisplayName</key>
    <string>{PRODUCT}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>Record a sound for a map, or a voice, and talk in a game.</string>
    <key>NSCameraUsageDescription</key>
    <string>Use your camera to record movement for character animation.</string>
    <key>NSCameraUseContinuityCameraDeviceType</key>
    <true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>Connect to the game on your own devices, such as an Apple TV or an iPhone.</string>
</dict>
</plist>
"#
    )
}

/// A word for `sh`, in single quotes.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// [`START`]: exec `h2 studio` from the folder it was installed in, with the
/// recorded environment. No arguments are passed on: Launch Services may add
/// its own (`-psn_…`), which `h2 studio` would take for an API call. Output
/// goes to `~/Library/Logs/ick.log`, as a Dock launch has no terminal.
pub(crate) fn launcher(h2: &Path, app: &Path, env: &[(String, String)]) -> String {
    let mut s = String::from(
        "#!/bin/sh\n\
         # ick.app's start, written by h2 update (crates/apps/cli/src/studio_app.rs).\n\
         # Studio runs in this process: exec h2 studio, which execs the app's own program.\n",
    );
    s += &format!("h2={}\n", sh_quote(&h2.to_string_lossy()));
    s += &format!("export {APP_ENV}={}\n", sh_quote(&app.to_string_lossy()));
    for (k, v) in env {
        s += &format!("export {k}={}\n", sh_quote(v));
    }
    s += r#"if [ ! -x "$h2" ]; then
  /usr/bin/osascript -e 'on run argv' -e 'display alert "ick can’t start" message ("There is no h2 at " & item 1 of argv & ". Run h2 update to install it again.")' -e 'end run' "$h2"
  exit 1
fi
mkdir -p "$HOME/Library/Logs"
cd "$HOME" || exit 1
exec "$h2" studio >"$HOME/Library/Logs/ick.log" 2>&1
"#;
    s
}

/// [`RECORDED_ENV`]'s values in `lookup`. The clang object cache falls back
/// to the one `h2 update` uses, so a Dock launch shares it.
pub(crate) fn recorded_env(lookup: impl Fn(&str) -> Option<OsString>, obj_cache: Option<&Path>) -> Vec<(String, String)> {
    RECORDED_ENV
        .iter()
        .filter_map(|&k| {
            let v = lookup(k)
                .filter(|v| !v.is_empty())
                .map(|v| v.to_string_lossy().into_owned())
                .or_else(|| if k == "H2_OBJ_CACHE" { obj_cache.map(|p| p.to_string_lossy().into_owned()) } else { None })?;
            Some((k.to_owned(), v))
        })
        .collect()
}

/// The CFBundleIdentifier in an Info.plist's XML.
fn plist_bundle_id(plist: &str) -> Option<&str> {
    let (_, rest) = plist.split_once("<key>CFBundleIdentifier</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    Some(rest.split_once("</string>")?.0.trim())
}

/// `h2` and the `h2studio` beside it, by its length and when it was written.
/// The bundle's own copy is signed again, so it can't be compared itself.
fn made_from(h2: &Path) -> Result<String> {
    let editor = h2.with_file_name(EDITOR_BIN);
    let meta = std::fs::metadata(&editor)
        .with_context(|| format!("no {EDITOR_BIN} beside {}; ick.app holds a copy of it (h2 update installs it)", h2.display()))?;
    let written = meta.modified()?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    Ok(format!("{}\n{EDITOR_BIN} {} {written}\n", h2.display(), meta.len()))
}

/// The icon, as one number: a changed logo makes a new bundle.
fn icon_mark() -> Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    app_icon::ick::png(128).map_err(anyhow::Error::msg)?.hash(&mut hash);
    Ok(format!("icon {:016x}\n", hash.finish()))
}

/// Whether the bundle at `app` is what [`build`] would make: a running ick
/// says it is out of date whenever its program is replaced, so one that is
/// the same is left alone.
fn current(app: &Path, made: &str, start: &str) -> bool {
    let holds = |at: &str, text: &str| std::fs::read_to_string(app.join(at)).is_ok_and(|t| t == text);
    app.join(PROGRAM).is_file() && holds(MADE_FROM, made) && holds(START, start) && holds("Contents/Info.plist", &info_plist())
}

/// The program `h2 studio` runs, started for `app` ([`APP_ENV`]): the
/// bundle's own, so macOS takes the process for ick.app. `None` is the
/// `h2studio` beside `h2`, for an app that was made for another `h2`.
///
/// An `h2studio` installed since without the app (`h2 update --no-app`) is
/// newer than the bundle's copy: `renew` writes the bundle again first.
pub(crate) fn editor(app: &Path, h2: &Path, renew: impl FnOnce() -> Result<()>) -> Option<PathBuf> {
    let made = std::fs::read_to_string(app.join(MADE_FROM)).ok()?;
    let now = made_from(h2).ok()?;
    if made.lines().next() != now.lines().next() {
        return None;
    }
    if !made.starts_with(&now)
        && let Err(e) = renew()
    {
        eprintln!("ick.app has an older ick and could not be written again, so this one runs outside it: {e:#}");
        return None;
    }
    Some(app.join(PROGRAM)).filter(|p| p.is_file())
}

/// [`editor`] for this process, which the bundle's start script made.
pub(crate) fn editor_here(h2: &Path) -> Option<PathBuf> {
    let app = PathBuf::from(std::env::var_os(APP_ENV).filter(|v| !v.is_empty())?);
    editor(&app, h2, || {
        let dir = app.parent().context("ick.app is in no folder")?;
        install(h2, dir, &recorded_env(|k| std::env::var_os(k), None)).map(|_| ())
    })
}

/// Write `<dir>/ick.app` for the `h2` at `h2`, replacing the one there in
/// one rename. Whether it was written: one that is current stays. Refuses a
/// different app at that path.
pub(crate) fn install(h2: &Path, dir: &Path, env: &[(String, String)]) -> Result<bool> {
    // As `h2 studio` names itself, to know its own app again.
    let h2 = &h2.canonicalize().with_context(|| format!("finding {}", h2.display()))?;
    let app = dir.join(APP_NAME);
    if app.exists() {
        let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap_or_default();
        ensure!(
            plist_bundle_id(&plist) == Some(BUNDLE_ID),
            "another app is installed at {}; move it, or give another folder with --app-dir",
            app.display()
        );
    }
    let (made, start) = (made_from(h2)? + &icon_mark()?, launcher(h2, &app, env));
    if current(&app, &made, &start) {
        return Ok(false);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stage = dir.join(format!(".{APP_NAME}.update"));
    remove_if_present(&stage)?;
    let built = build(&stage, &h2.with_file_name(EDITOR_BIN), &made, &start);
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(e);
    }
    swap_in(&stage, &app)?;
    // Launch Services reads the new icon and Info.plist now, not at the
    // next login.
    let _ = Command::new(LSREGISTER).arg("-f").arg(&app).status();
    Ok(true)
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", path.display())),
        _ => Ok(()),
    }
}

/// The bundle in `stage`, ad-hoc signed: Gatekeeper and the Dock take it, and
/// the program's signature has the bundle's identifier.
fn build(stage: &Path, editor: &Path, made: &str, start: &str) -> Result<()> {
    let contents = stage.join("Contents");
    let (macos, resources) = (contents.join("MacOS"), contents.join("Resources"));
    std::fs::create_dir_all(&macos)?;
    std::fs::create_dir_all(&resources)?;
    std::fs::write(contents.join("Info.plist"), info_plist())?;
    std::fs::write(contents.join("PkgInfo"), "APPL????")?;
    let program = stage.join(PROGRAM);
    // With its permissions; on APFS the copy shares the file's blocks.
    std::fs::copy(editor, &program).with_context(|| format!("copying {} into the app", editor.display()))?;
    std::fs::write(stage.join(START), start)?;
    std::fs::write(stage.join(MADE_FROM), made)?;
    write_icns(&resources.join("AppIcon.icns"))?;
    let status = Command::new("codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(stage)
        .status()
        .context("running codesign")?;
    ensure!(status.success(), "codesign {} failed ({status})", stage.display());
    Ok(())
}

/// Use the same icon as About and the unbundled Dock tile at each
/// iconset size in a temporary folder, then run `iconutil`.
fn write_icns(out: &Path) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("ick-icon-{}", std::process::id()));
    let set = tmp.join("AppIcon.iconset");
    remove_if_present(&tmp)?;
    std::fs::create_dir_all(&set)?;
    let result = (|| {
        for &(name, px) in ICONSET {
            std::fs::write(set.join(format!("{name}.png")), app_icon::ick::png(px).map_err(anyhow::Error::msg)?)?;
        }
        let status = Command::new("iconutil")
            .args(["-c", "icns"])
            .arg(&set)
            .arg("-o")
            .arg(out)
            .status()
            .context("running iconutil")?;
        ensure!(status.success(), "iconutil failed ({status})");
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Put `stage` at `app`: an atomic swap when `app` exists, so the path never
/// goes missing, then the old bundle (now at `stage`) is deleted.
fn swap_in(stage: &Path, app: &Path) -> Result<()> {
    if !app.exists() {
        return std::fs::rename(stage, app).with_context(|| format!("moving the new app to {}", app.display()));
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let from = std::ffi::CString::new(stage.as_os_str().as_bytes())?;
        let to = std::ffi::CString::new(app.as_os_str().as_bytes())?;
        // SAFETY: two NUL-terminated paths that outlive the call.
        if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(std::io::Error::last_os_error()).with_context(|| format!("swapping in {}", app.display()));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let old = app.with_file_name(format!(".{APP_NAME}.old"));
        remove_if_present(&old)?;
        std::fs::rename(app, &old)?;
        std::fs::rename(stage, app)?;
        std::fs::rename(&old, stage)?;
    }
    remove_if_present(stage)
}

/// `file:///…/ick.app/`, as the Dock stores a tile's location.
pub(crate) fn file_url(path: &Path) -> String {
    let mut s = String::from("file://");
    for &b in path.to_string_lossy().trim_end_matches('/').as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s.push('/');
    s
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `defaults read com.apple.dock persistent-apps` (`listing`)
/// already has a tile for `app`. Tiles store a file URL
/// (`_CFURLStringType` 15) or, in older ones, a plain path (type 0).
pub(crate) fn dock_has(listing: &str, app: &Path) -> bool {
    let want = app.to_string_lossy();
    let want = want.trim_end_matches('/');
    listing.lines().any(|line| {
        let Some((key, value)) = line.trim().split_once('=') else { return false };
        if key.trim().trim_matches('"') != "_CFURLString" {
            return false;
        }
        let value = value.trim().trim_end_matches(';').trim().trim_matches('"');
        let path = match value.strip_prefix("file://") {
            Some(rest) => percent_decode(rest.strip_prefix("localhost").unwrap_or(rest)),
            None => value.to_owned(),
        };
        path.trim_end_matches('/') == want
    })
}

/// The tile `defaults write com.apple.dock persistent-apps -array-add`
/// takes for `app`.
pub(crate) fn dock_tile(app: &Path) -> String {
    let url = file_url(app).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<dict><key>tile-data</key><dict><key>file-data</key><dict>\
         <key>_CFURLString</key><string>{url}</string>\
         <key>_CFURLStringType</key><integer>15</integer>\
         </dict></dict><key>tile-type</key><string>file-tile</string></dict>"
    )
}

/// What [`pin`] did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pinned {
    Already,
    Added,
    WouldAdd,
}

/// Add `app` to the Dock's kept apps unless a tile for it is there, then
/// restart the Dock so it shows. Never adds a second tile.
pub(crate) fn pin(app: &Path, dry_run: bool) -> Result<Pinned> {
    let out = Command::new("defaults")
        .args(["read", "com.apple.dock", "persistent-apps"])
        .output()
        .context("running defaults read")?;
    // A Dock that was never changed has no key yet: no tiles.
    if dock_has(&String::from_utf8_lossy(&out.stdout), app) {
        return Ok(Pinned::Already);
    }
    if dry_run {
        return Ok(Pinned::WouldAdd);
    }
    if !app.exists() {
        bail!("{} is not installed; run h2 update first", app.display());
    }
    let status = Command::new("defaults")
        .args(["write", "com.apple.dock", "persistent-apps", "-array-add"])
        .arg(dock_tile(app))
        .status()
        .context("running defaults write")?;
    ensure!(status.success(), "defaults write com.apple.dock failed ({status})");
    let _ = Command::new("killall").arg("Dock").status();
    Ok(Pinned::Added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plist_names_ick_and_runs_its_program() {
        let p = info_plist();
        assert_eq!(PROGRAM, format!("Contents/MacOS/{PRODUCT}"));
        // A bundled program that opens the microphone without it is killed.
        assert!(p.contains("<key>NSMicrophoneUsageDescription</key>"));
        assert_eq!(plist_bundle_id(&p), Some(BUNDLE_ID));
        assert!(BUNDLE_ID.starts_with("red.forbes.h2recomp."), "the game's prefix");
        for (k, v) in [
            ("CFBundleExecutable", "<string>ick</string>"),
            ("CFBundleName", "<string>ick</string>"),
            ("CFBundleDisplayName", "<string>ick</string>"),
            ("CFBundleIconFile", "<string>AppIcon</string>"),
            ("LSMinimumSystemVersion", "<string>13.0</string>"),
            ("LSApplicationCategoryType", "<string>public.app-category.developer-tools</string>"),
            ("NSHighResolutionCapable", "<true/>"),
            ("NSCameraUsageDescription", "<string>Use your camera to record movement for character animation.</string>"),
            ("NSCameraUseContinuityCameraDeviceType", "<true/>"),
            // Without it macOS has nothing to ask the person with, and what
            // ick sends to a device on the same network may go nowhere.
            ("NSLocalNetworkUsageDescription", "<string>Connect to the game on your own devices, such as an Apple TV or an iPhone.</string>"),
        ] {
            let (_, rest) = p.split_once(&format!("<key>{k}</key>")).unwrap_or_else(|| panic!("{k}"));
            assert!(rest.trim_start().starts_with(v), "{k}");
        }
        assert_eq!(plist_bundle_id("<plist><dict></dict></plist>"), None);
    }

    #[test]
    fn the_launcher_execs_the_recorded_h2_studio_with_its_environment() {
        let env = vec![("H2_OPT".to_owned(), "2".to_owned()), ("H2_DISC".to_owned(), "/discs/it's.iso".to_owned())];
        let s = launcher(Path::new("/Users/me/.cargo/bin/h2"), Path::new("/Users/me/Applications/ick.app"), &env);
        assert!(s.starts_with("#!/bin/sh\n"));
        assert!(s.contains("\nh2='/Users/me/.cargo/bin/h2'\n"));
        assert!(s.contains("\nexport H2_STUDIO_APP='/Users/me/Applications/ick.app'\n"));
        assert!(s.contains("\nexport H2_OPT='2'\n"));
        assert!(s.contains(r"export H2_DISC='/discs/it'\''s.iso'"), "{s}");
        // One process: exec, no arguments passed on, no `&`.
        assert!(s.contains("\nexec \"$h2\" studio >"));
        assert!(!s.contains("\"$@\"") && !s.contains(" &\n"));
    }

    #[test]
    fn recorded_env_keeps_set_values_and_defaults_the_object_cache() {
        let lookup = |k: &str| match k {
            "H2_OPT" => Some(OsString::from("2")),
            "H2_TIER" => Some(OsString::new()),
            "H2_STUDIO_AGENT" => Some(OsString::from("x")),
            _ => None,
        };
        let env = recorded_env(lookup, Some(Path::new("/c/obj")));
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert_eq!(env, vec![pair("H2_OPT", "2"), pair("H2_OBJ_CACHE", "/c/obj")]);
        let set = |k: &str| (k == "H2_OBJ_CACHE").then(|| OsString::from("/mine"));
        assert_eq!(recorded_env(set, Some(Path::new("/c/obj"))), vec![pair("H2_OBJ_CACHE", "/mine")]);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-ick-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A bundle as [`build`] leaves it, but for the icon and the signature.
    fn bundle(app: &Path, h2: &Path, start: &str) {
        for at in [PROGRAM, START] {
            std::fs::create_dir_all(app.join(at).parent().unwrap()).unwrap();
        }
        std::fs::write(app.join(PROGRAM), "signed").unwrap();
        std::fs::write(app.join(START), start).unwrap();
        std::fs::write(app.join(MADE_FROM), made_from(h2).unwrap() + "icon 1\n").unwrap();
        std::fs::write(app.join("Contents/Info.plist"), info_plist()).unwrap();
    }

    #[test]
    fn h2_studio_runs_the_apps_own_program_and_renews_an_older_one() {
        let dir = scratch("editor");
        let (h2, app) = (dir.join("h2"), dir.join(APP_NAME));
        std::fs::write(dir.join(EDITOR_BIN), "one").unwrap();
        let never = || -> Result<()> { panic!("it is current") };
        // An app from before it held its program.
        assert_eq!(editor(&app, &h2, never), None);
        bundle(&app, &h2, "s");
        assert_eq!(editor(&app, &h2, never), Some(app.join(PROGRAM)));
        // Another h2 than the app's own, as a checkout's in ick's terminal.
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(EDITOR_BIN), "one").unwrap();
        assert_eq!(editor(&app, &other.join("h2"), never), None);
        // Installed since without the app.
        std::fs::write(dir.join(EDITOR_BIN), "another").unwrap();
        let mut renewed = false;
        let renew = || {
            renewed = true;
            bundle(&app, &h2, "s");
            Ok(())
        };
        assert_eq!(editor(&app, &h2, renew), Some(app.join(PROGRAM)));
        assert!(renewed);
        std::fs::write(dir.join(EDITOR_BIN), "a third one").unwrap();
        assert_eq!(editor(&app, &h2, || bail!("no codesign")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_app_that_is_the_same_is_left_alone() {
        let dir = scratch("current");
        let (h2, app) = (dir.join("h2"), dir.join(APP_NAME));
        std::fs::write(dir.join(EDITOR_BIN), "one").unwrap();
        let made = made_from(&h2).unwrap() + "icon 1\n";
        assert!(!current(&app, &made, "start"));
        bundle(&app, &h2, "start");
        assert!(current(&app, &made, "start"));
        assert!(!current(&app, &made, "another disc"));
        assert!(!current(&app, &made.replace("icon 1", "icon 2"), "start"));
        std::fs::remove_file(app.join(PROGRAM)).unwrap();
        assert!(!current(&app, &made, "start"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_app_is_not_made_without_the_editor() {
        let why = made_from(Path::new("/nonexistent/h2")).unwrap_err();
        assert!(format!("{why:#}").contains("no h2studio beside"), "{why:#}");
    }

    /// `defaults read com.apple.dock persistent-apps`, trimmed.
    const LISTING: &str = r#"(
        {
        GUID = 1906435410;
        "tile-data" =         {
            "bundle-identifier" = "com.apple.Safari";
            "file-data" =             {
                "_CFURLString" = "file:///Applications/Safari.app/";
                "_CFURLStringType" = 15;
            };
            "file-label" = Safari;
        };
        "tile-type" = "file-tile";
    },
        {
        GUID = 2235127396;
        "tile-data" =         {
            "file-data" =             {
                "_CFURLString" = "file:///Users/me/My%20Apps/ick.app/";
                "_CFURLStringType" = 15;
            };
        };
        "tile-type" = "file-tile";
    },
        {
        "tile-data" =         {
            "file-data" =             {
                "_CFURLString" = "/Users/me/Old/ick.app";
                "_CFURLStringType" = 0;
            };
        };
    }
)"#;

    #[test]
    fn the_dock_check_finds_the_app_by_path() {
        assert!(dock_has(LISTING, Path::new("/Users/me/My Apps/ick.app")));
        assert!(dock_has(LISTING, Path::new("/Users/me/Old/ick.app/")));
        assert!(dock_has(LISTING, Path::new("/Applications/Safari.app")));
        assert!(!dock_has(LISTING, Path::new("/Users/me/Applications/ick.app")));
        assert!(!dock_has(LISTING, Path::new("/Users/me/My Apps/ick.app/Contents")));
        assert!(!dock_has("", Path::new("/Users/me/Applications/ick.app")));
    }

    #[test]
    fn a_new_tile_is_found_by_the_check() {
        let app = Path::new("/Users/me/My Apps & More/ick.app");
        assert_eq!(file_url(app), "file:///Users/me/My%20Apps%20%26%20More/ick.app/");
        let tile = dock_tile(app);
        assert!(tile.contains("<string>file:///Users/me/My%20Apps%20%26%20More/ick.app/</string>"), "{tile}");
        assert!(tile.contains("<key>_CFURLStringType</key><integer>15</integer>"));
        // How `defaults read` prints that tile back.
        let read = format!("\"_CFURLString\" = \"{}\";", file_url(app));
        assert!(dock_has(&read, app));
    }
}
