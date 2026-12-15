//! `ick.app`: the macOS bundle that puts Studio in the Dock
//! (docs/apps/cli/building.md, "ick in the Dock").
//!
//! `h2 update` writes it to `~/Applications/ick.app` (`--app-dir` picks
//! another folder): an Info.plist, a launcher script, and an icon drawn
//! from the product's wordmark in Inter SemiBold, the editor's title font.
//! The launcher execs the installed `h2 studio`, which execs `h2studio`,
//! so the editor runs in the process Launch Services started for the
//! bundle: one Dock tile, under the bundle's name and icon. A reinstall
//! swaps the new bundle in at the same path, so a Dock pin, which follows
//! the path, stays. `h2 update --dock` pins it once.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};
use anyhow::{Context, Result, bail, ensure};

/// The bundle's folder name, and so the Dock's label.
pub(crate) const APP_NAME: &str = "ick.app";
/// The game's bundle is `red.forbes.h2recomp.mac` (ship/platform/macos).
pub(crate) const BUNDLE_ID: &str = "red.forbes.h2recomp.ick";
/// The product's name (crates/apps/studio/src/brand.rs, PRODUCT): the cli
/// does not link the editor crate.
const PRODUCT: &str = "ick";
/// Set by the launcher to the bundle's path. Studio then leaves the Dock
/// tile's icon to the bundle instead of setting the plated game icon.
pub(crate) const APP_ENV: &str = "H2_STUDIO_APP";
/// The environment a launch from the Dock lacks and `h2 studio` reads:
/// the image's build settings, so Studio checks the same image the shell's
/// `h2 play` and `h2 update` built, and where the disc and data are.
const RECORDED_ENV: &[&str] =
    &["H2_OPT", "H2_DEBUG", "H2_CPU", "H2_TIER", "H2_DISC", "H2_IMAGE", "H2_DATA", "H2_OBJ_CACHE"];
/// The title font (crates/apps/studio/src/theme.rs).
const FONT: &[u8] = include_bytes!("../../studio/assets/fonts/Inter-SemiBold.ttf");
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
</dict>
</plist>
"#
    )
}

/// A word for `sh`, in single quotes.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// `Contents/MacOS/ick`: exec `h2 studio` from the folder it was installed
/// in, with the recorded environment. No arguments are passed on: Launch
/// Services may add its own (`-psn_…`), which `h2 studio` would take for an
/// API call. Output goes to `~/Library/Logs/ick.log`, as a Dock launch has
/// no terminal.
pub(crate) fn launcher(h2: &Path, app: &Path, env: &[(String, String)]) -> String {
    let mut s = String::from(
        "#!/bin/sh\n\
         # ick.app's launcher, written by h2 update (crates/apps/cli/src/studio_app.rs).\n\
         # Studio runs in this process: exec h2 studio, which execs h2studio.\n",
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

/// Write `<dir>/ick.app` for the `h2` at `h2`, replacing the one there in
/// one rename. Refuses a different app at that path.
pub(crate) fn install(h2: &Path, dir: &Path, env: &[(String, String)]) -> Result<PathBuf> {
    let app = dir.join(APP_NAME);
    if app.exists() {
        let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap_or_default();
        ensure!(
            plist_bundle_id(&plist) == Some(BUNDLE_ID),
            "another app is installed at {}; move it, or give another folder with --app-dir",
            app.display()
        );
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stage = dir.join(format!(".{APP_NAME}.update"));
    remove_if_present(&stage)?;
    let built = build(&stage, h2, &app, env);
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(e);
    }
    swap_in(&stage, &app)?;
    // Launch Services reads the new icon and Info.plist now, not at the
    // next login.
    let _ = Command::new(LSREGISTER).arg("-f").arg(&app).status();
    Ok(app)
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", path.display())),
        _ => Ok(()),
    }
}

/// The bundle in `stage`, ad-hoc signed so Gatekeeper and the Dock take it.
fn build(stage: &Path, h2: &Path, app: &Path, env: &[(String, String)]) -> Result<()> {
    let contents = stage.join("Contents");
    let (macos, resources) = (contents.join("MacOS"), contents.join("Resources"));
    std::fs::create_dir_all(&macos)?;
    std::fs::create_dir_all(&resources)?;
    std::fs::write(contents.join("Info.plist"), info_plist())?;
    std::fs::write(contents.join("PkgInfo"), "APPL????")?;
    let exe = macos.join(PRODUCT);
    std::fs::write(&exe, launcher(h2, app, env))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))?;
    }
    write_icns(&resources.join("AppIcon.icns"))?;
    let status = Command::new("codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(stage)
        .status()
        .context("running codesign")?;
    ensure!(status.success(), "codesign {} failed ({status})", stage.display());
    Ok(())
}

/// The iconset rendered into a temporary folder, then `iconutil`.
fn write_icns(out: &Path) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("ick-icon-{}", std::process::id()));
    let set = tmp.join("AppIcon.iconset");
    remove_if_present(&tmp)?;
    std::fs::create_dir_all(&set)?;
    let result = (|| {
        for &(name, px) in ICONSET {
            std::fs::write(set.join(format!("{name}.png")), encode_png(px, &render_icon(px))?)?;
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

/// The icon at `size` px square, straight RGBA8: the wordmark on a dark
/// plate, on Apple's icon grid (an 824 plate on a 1024 canvas, corner
/// radius 185), in Studio's colours (theme.rs `BG`, `TEXT`).
pub(crate) fn render_icon(size: u32) -> Vec<u8> {
    let s = size as f32 / 1024.0;
    let (c, half, radius) = (size as f32 / 2.0, 412.0 * s, 185.0 * s);
    let (top, bottom) = ([32.0, 37.0, 46.0], [18.0, 21.0, 26.0]);
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let t = (y as f32 + 0.5) / size as f32;
        let plate: [f32; 3] = std::array::from_fn(|i| top[i] + (bottom[i] - top[i]) * t);
        for x in 0..size {
            // Signed distance to the rounded square, for an antialiased edge.
            let (qx, qy) = ((x as f32 + 0.5 - c).abs() - half + radius, (y as f32 + 0.5 - c).abs() - half + radius);
            let d = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius;
            let cover = (0.5 - d).clamp(0.0, 1.0);
            let o = ((y * size + x) * 4) as usize;
            for i in 0..3 {
                px[o + i] = plate[i].round() as u8;
            }
            px[o + 3] = (cover * 255.0).round() as u8;
        }
    }
    let font = FontRef::try_from_slice(FONT).expect("Inter SemiBold parses");
    // The wordmark fills 56% of the plate's width, centred on its ink.
    for glyph in wordmark(&font, 824.0 * s * 0.56, (c, c)) {
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let b = outline.px_bounds();
        outline.draw(|gx, gy, cover| {
            let (x, y) = (b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64);
            if x < 0 || y < 0 || x >= size as i64 || y >= size as i64 {
                return;
            }
            let o = ((y as u32 * size + x as u32) * 4) as usize;
            let cover = cover.clamp(0.0, 1.0);
            for i in 0..3 {
                px[o + i] = (px[o + i] as f32 + (236.0 - px[o + i] as f32) * cover).round() as u8;
            }
        });
    }
    px
}

/// The product's glyphs, kerned, scaled so their ink is `width` px wide and
/// centred on `centre`.
fn wordmark(font: &FontRef<'_>, width: f32, centre: (f32, f32)) -> Vec<Glyph> {
    let layout = |px: f32, origin: (f32, f32)| -> Vec<Glyph> {
        let scale = PxScale::from(px);
        let sf = font.as_scaled(scale);
        let (mut x, mut prev) = (origin.0, None);
        let mut out = Vec::new();
        for ch in PRODUCT.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            out.push(id.with_scale_and_position(scale, point(x, origin.1)));
            x += sf.h_advance(id);
            prev = Some(id);
        }
        out
    };
    // Measure the ink at a large size, where pixel rounding is negligible.
    const REF: f32 = 1000.0;
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for g in layout(REF, (0.0, 0.0)) {
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            lo = (lo.0.min(b.min.x), lo.1.min(b.min.y));
            hi = (hi.0.max(b.max.x), hi.1.max(b.max.y));
        }
    }
    let k = width / (hi.0 - lo.0);
    let origin = (centre.0 - (lo.0 + hi.0) / 2.0 * k, centre.1 - (lo.1 + hi.1) / 2.0 * k);
    layout(REF * k, origin)
}

fn encode_png(size: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header()?;
    w.write_image_data(rgba)?;
    w.finish()?;
    Ok(out)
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
    fn the_plist_names_ick_and_runs_its_launcher() {
        let p = info_plist();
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

    #[test]
    fn the_icon_is_a_plate_with_the_wordmark_and_a_clear_margin() {
        for size in [16, 64, 256] {
            let px = render_icon(size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            let at = |x: u32, y: u32| &px[((y * size + x) * 4) as usize..][..4];
            assert_eq!(at(0, 0)[3], 0, "corner outside the plate at {size}");
            assert_eq!(at(size / 2, size / 4)[3], 255, "plate at {size}");
            let lit = px.chunks(4).filter(|p| p[0] > 80 && p[3] == 255).count();
            assert!(lit > 0, "the wordmark is drawn at {size}");
        }
        let png = encode_png(32, &render_icon(32)).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
