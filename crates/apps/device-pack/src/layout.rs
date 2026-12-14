//! Device module names, targets and bundle validation.
use std::path::Path;

/// The generated module's framework inside the bundle (its `-install_name`
/// is `@rpath/h2game.framework/h2game`, emit::compile::Arch::install_name).
pub const FRAMEWORK: &str = "Frameworks/h2game.framework/h2game";

/// The generated module in the Xbox app's package (crates/apps/uwp-host,
/// docs/apps/uwp-host/xbox.md): a DLL at the package root, its stamp beside it as
/// `h2game.dll.stamp`.
pub const DLL: &str = "h2game.dll";

/// The Quest APK's library under lib/arm64-v8a.
pub const ANDROID_MODULE: &str = "libh2game.so";

/// Check a packed module against the selected cross target, XBE and generator
/// before packaging it. The packer registers the same instruction entries
/// as the app and points the boot cache at this bundle before calling.
pub fn check_module(module: &Path, xbe: &[u8], analysis: Option<&Path>) -> anyhow::Result<()> {
    let present = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
    anyhow::ensure!(
        present(module) && recomp::dylib_current(xbe, module),
        "missing or stale game module at {} for this disc and platform. Rebuild with module=build.",
        module.display()
    );
    anyhow::ensure!(
        analysis.is_some_and(present),
        "missing boot analysis for this disc. Unset H2_TRACE and rebuild with module=build."
    );
    Ok(())
}

/// Disc files for `maps=demo` (`xiso::subset_matches` patterns): the
/// XBE, the menu, the shared maps, The Heretic (`00a_introduction`),
/// Zanzibar, the fonts, the dashboard media and the intro movie. About
/// 1 GB of the disc's 7 GB; the other levels and multiplayer maps are left
/// out, and choosing one stops the game (docs/apps/h2host/tvos.md, "Known gaps").
pub const DISC_FILES: &[&str] = &[
    "default.xbe",
    "maps/mainmenu.map",
    "maps/shared.map",
    "maps/single_player_shared.map",
    "maps/00a_introduction.map",
    "maps/zanzibar.map",
    "maps/fonts/",
    "media/",
    "bink/intro_60.bik",
];

/// The device an app bundle is packed for (`device-pack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Tvos,
    Ios,
    /// The UWP app on an Xbox in Dev Mode (crates/apps/uwp-host): the module is
    /// [`DLL`], cross-built with `H2_EMIT_TARGET=windows`.
    Xbox,
    /// The standalone Android app. The streamed viewer needs no disc.
    Quest,
}

impl Platform {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "tvos" => Some(Platform::Tvos),
            "ios" => Some(Platform::Ios),
            "xbox" => Some(Platform::Xbox),
            "quest" => Some(Platform::Quest),
            _ => None,
        }
    }

    /// `H2_EMIT_TARGET` for the module (emit::compile::Arch::target_from).
    pub fn emit_target(self) -> &'static str {
        match self {
            Platform::Tvos => "tvos",
            Platform::Ios => "ios",
            Platform::Xbox => "windows",
            Platform::Quest => "android",
        }
    }

    /// Apple and Quest installs include all disc content unless the caller asks for the demo.
    pub fn default_maps(self) -> crate::maps::Maps {
        match self {
            Self::Tvos | Self::Ios | Self::Quest => crate::maps::Maps::All,
            Self::Xbox => crate::maps::Maps::Demo,
        }
    }

    /// The generated module's path in the packer's output.
    pub fn packed_module(self) -> &'static str {
        match self {
            Self::Tvos | Self::Ios => "h2game.framework/h2game",
            Self::Xbox => DLL,
            Self::Quest => ANDROID_MODULE,
        }
    }

    /// Whether the module goes in an Apple framework.
    pub fn uses_framework(self) -> bool {
        matches!(self, Self::Tvos | Self::Ios)
    }

    /// The module framework's `Info.plist`. Its minimum OS matches
    /// emit's `TVOS_DEPLOYMENT_TARGET` / `IOS_DEPLOYMENT_TARGET`. `None`
    /// for Xbox and Quest.
    pub fn framework_plist(self) -> Option<String> {
        let (platform, min) = match self {
            Platform::Tvos => ("AppleTVOS", "17.0"),
            Platform::Ios => ("iPhoneOS", "17.0"),
            Platform::Xbox | Platform::Quest => return None,
        };
        Some(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleExecutable</key>
	<string>h2game</string>
	<key>CFBundleIdentifier</key>
	<string>red.forbes.h2recomp.h2game</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>h2game</string>
	<key>CFBundlePackageType</key>
	<string>FMWK</string>
	<key>CFBundleShortVersionString</key>
	<string>0.1</string>
	<key>CFBundleVersion</key>
	<string>1</string>
	<key>CFBundleSupportedPlatforms</key>
	<array>
		<string>{platform}</string>
	</array>
	<key>MinimumOSVersion</key>
	<string>{min}</string>
</dict>
</plist>
"#
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let base = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let p = base.join(format!("h2-host-layout-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn the_bundled_disc_holds_the_menu_the_shared_maps_and_two_levels() {
        let picked = |p: &str| xiso::subset_matches(p, false, DISC_FILES);
        for p in [
            "/default.xbe",
            "/maps/mainmenu.map",
            "/maps/shared.map",
            "/maps/single_player_shared.map",
            "/maps/00a_introduction.map",
            "/maps/zanzibar.map",
            "/maps/fonts/font_table.txt",
            "/media/Sound.xsb",
        ] {
            assert!(picked(p), "{p}");
        }
        for p in [
            "/maps/01a_tutorial.map",
            "/maps/ascension.map",
            "/bink/credits_60.bik",
            "/bink/attract_60.bik",
        ] {
            assert!(!picked(p), "{p}");
        }
        assert!(xiso::subset_matches("/maps", true, DISC_FILES));
    }

    #[test]
    fn each_platform_packs_its_own_target_and_framework_plist() {
        assert_eq!(Platform::parse("tvos"), Some(Platform::Tvos));
        assert_eq!(Platform::parse("ios"), Some(Platform::Ios));
        assert_eq!(Platform::parse("xbox"), Some(Platform::Xbox));
        assert_eq!(Platform::parse("quest"), Some(Platform::Quest));
        assert_eq!(Platform::parse("macos"), None);
        assert_eq!(Platform::Xbox.emit_target(), "windows");
        assert!(!Platform::Xbox.uses_framework());
        assert!(Platform::Tvos.uses_framework() && Platform::Ios.uses_framework());
        assert_eq!(Platform::Tvos.emit_target(), "tvos");
        assert_eq!(Platform::Ios.emit_target(), "ios");
        let tv = Platform::Tvos.framework_plist().unwrap();
        let ios = Platform::Ios.framework_plist().unwrap();
        assert_eq!(Platform::Xbox.framework_plist(), None);
        assert_eq!(Platform::Quest.framework_plist(), None);
        assert_eq!(Platform::Quest.emit_target(), "android");
        assert!(!Platform::Quest.uses_framework());
        for p in [Platform::Tvos, Platform::Ios, Platform::Quest] {
            assert_eq!(p.default_maps(), crate::maps::Maps::All);
        }
        assert_eq!(Platform::Xbox.default_maps(), crate::maps::Maps::Demo);
        assert_eq!(Platform::Xbox.packed_module(), DLL);
        assert_eq!(Platform::Ios.packed_module(), "h2game.framework/h2game");
        assert!(tv.contains("<string>AppleTVOS</string>") && !tv.contains("iPhoneOS"));
        assert!(ios.contains("<string>iPhoneOS</string>") && !ios.contains("AppleTVOS"));
        for p in [&tv, &ios] {
            assert!(p.contains("<string>FMWK</string>") && p.contains("<string>h2game</string>"));
            assert!(p.contains("<key>MinimumOSVersion</key>\n\t<string>17.0</string>"));
        }
    }

    #[test]
    fn a_cached_framework_needs_the_same_disc_and_a_bundled_analysis() {
        let b = temp("framework");
        let module = b.join("h2game");
        let stamp = module.with_added_extension("stamp");
        let cache = b.join("analysis.h2a");
        let xbe = b"XBEH synthetic";
        crate::register_image_entries();
        std::fs::write(&module, b"library").unwrap();
        std::fs::write(&stamp, recomp::build_stamp(xbe)).unwrap();
        assert!(check_module(&module, xbe, Some(&cache)).is_err());
        std::fs::write(&cache, b"analysis").unwrap();
        check_module(&module, xbe, Some(&cache)).unwrap();
        assert!(check_module(&module, b"XBEH different", Some(&cache)).is_err());
        std::fs::write(&module, b"").unwrap();
        assert!(check_module(&module, xbe, Some(&cache)).is_err());
        std::fs::write(&module, b"library").unwrap();
        std::fs::write(&stamp, b"other target").unwrap();
        assert!(check_module(&module, xbe, Some(&cache)).is_err());
        std::fs::remove_dir_all(b).unwrap();
    }
}
