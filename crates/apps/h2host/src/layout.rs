//! Where the tvOS, iOS, Xbox (UWP) and Quest apps find and keep things.
//!
//! The bundle is read-only: the trimmed disc (`disc/`, a directory of the
//! disc's files, served by `vfs::DirDiscBackend`), the generated module (an
//! embedded framework, with its build stamp beside the binary) and the
//! boot cache's analysis, so the first launch need not analyse the XBE.
//! Caches (the boot cache, built pipelines) go under the app's Caches
//! directory. The hard disk, saves and settings go under Documents where
//! the platform has one that lasts (iOS, docs/apps/h2host/ios.md); tvOS has none, so
//! there they go in Caches too, which tvOS may purge (docs/apps/h2host/tvos.md).
//! Quest installs the module in the APK. Its disc, stamp and caches live
//! under the app's files directory (docs/apps/h2host/quest.md).

use std::path::{Path, PathBuf};

/// The generated module's framework inside the bundle (its `-install_name`
/// is `@rpath/h2game.framework/h2game`, emit::compile::Arch::install_name).
pub const FRAMEWORK: &str = "Frameworks/h2game.framework/h2game";

/// The generated module in the Xbox app's package (crates/apps/uwp-host,
/// docs/apps/uwp-host/xbox.md): a DLL at the package root, its stamp beside it as
/// `h2game.dll.stamp`.
pub const DLL: &str = "h2game.dll";

/// The Quest APK's library under lib/arm64-v8a.
pub const ANDROID_MODULE: &str = "libh2game.so";

/// The disc files the app bundles (`xiso::subset_matches` patterns): the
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

/// The device an app bundle is packed for (`examples/pack.rs`).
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

    /// Include the whole campaign by default on Quest.
    pub fn default_maps(self) -> crate::maps::Maps {
        match self {
            Self::Quest => crate::maps::Maps::All,
            _ => crate::maps::Maps::Demo,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The disc, mounted as D:.
    pub disc: PathBuf,
    /// The generated module.
    pub module: PathBuf,
    /// The build stamp. Android keeps this separate from installed libraries.
    pub stamp: PathBuf,
    /// The boot cache shipped in the bundle (read-only).
    pub bundled_cache: PathBuf,
    /// Hard-disk storage, settings and saves (`RunOpts::data_root`).
    pub data: PathBuf,
    /// The boot cache used at run time (`H2_BOOT_CACHE`), writable.
    pub boot_cache: PathBuf,
}

impl Layout {
    /// `bundle` is the app bundle (`Bundle.main.bundlePath`), `caches` the
    /// app's Caches directory and `documents` its Documents directory, when
    /// that persists (iOS; `None` on tvOS, where saves live in Caches).
    pub fn new(bundle: &Path, caches: &Path, documents: Option<&Path>) -> Self {
        Self {
            disc: bundle.join("disc"),
            module: bundle.join(FRAMEWORK),
            stamp: bundle.join(FRAMEWORK).with_added_extension("stamp"),
            bundled_cache: bundle.join("bootcache"),
            data: documents.unwrap_or(caches).join("h2data"),
            boot_cache: caches.join("h2boot-cache"),
        }
    }

    /// The Xbox app's places: `package` is the installed package (read-only:
    /// `Package.Current.InstalledLocation`), `local` the app's LocalFolder
    /// (`ApplicationData.Current.LocalFolder`), which lasts across launches
    /// and updates, so the hard disk, saves and both caches go there.
    pub fn for_package(package: &Path, local: &Path) -> Self {
        Self {
            disc: package.join("disc"),
            module: package.join(DLL),
            stamp: package.join(DLL).with_added_extension("stamp"),
            bundled_cache: package.join("bootcache"),
            data: local.join("h2data"),
            boot_cache: local.join("h2boot-cache"),
        }
    }

    /// `files` is NativeActivity's externalDataPath. Android installs the
    /// executable module in ApplicationInfo.nativeLibraryDir, while the
    /// disc and matching stamp arrive via ship/platform/quest/push-game.sh.
    pub fn for_android(files: &Path, native_library_dir: &Path) -> Self {
        Self {
            disc: files.join("disc"),
            module: native_library_dir.join(ANDROID_MODULE),
            stamp: files.join(ANDROID_MODULE).with_added_extension("stamp"),
            bundled_cache: files.join("bootcache"),
            data: files.join("h2data"),
            boot_cache: files.join("h2boot-cache"),
        }
    }

    /// What is missing from the bundle, in words; empty when it is whole.
    pub fn missing(&self) -> Vec<String> {
        let mut v = Vec::new();
        if !self.disc.is_dir() {
            v.push(format!("no disc directory at {}", self.disc.display()));
        }
        if !self.module.is_file() {
            v.push(format!("no generated module at {}", self.module.display()));
        }
        if !self.stamp.is_file() {
            v.push(format!("no module stamp at {}", self.stamp.display()));
        }
        v
    }

    /// Creates the writable directories and copies the bundled boot cache
    /// into the writable one, skipping files already there. Returns how
    /// many files were copied.
    ///
    /// It also copies the bundle's hard-disk seed (the map pack's packages
    /// from a `maps=all` build, [`crate::maps`]) into the data root, file by
    /// file, so a tvOS purge of Caches is undone at the next launch.
    pub fn prepare(&self) -> std::io::Result<usize> {
        std::fs::create_dir_all(&self.data)?;
        std::fs::create_dir_all(&self.boot_cache)?;
        let seeded =
            crate::maps::seed(&self.bundled_cache.join(crate::maps::SEED_DIR), &self.data)?;
        if seeded > 0 {
            eprintln!(
                "h2host: {seeded} hard-disk file(s) seeded into {}",
                self.data.display()
            );
        }
        let mut copied = 0;
        let Ok(entries) = std::fs::read_dir(&self.bundled_cache) else {
            return Ok(0);
        };
        // Top-level files only: the seed directory is not boot cache.
        for e in entries.flatten() {
            let to = self.boot_cache.join(e.file_name());
            if e.path().is_file() && !to.exists() {
                std::fs::copy(e.path(), &to)?;
                copied += 1;
            }
        }
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(Platform::Quest.default_maps(), crate::maps::Maps::All);
        for p in [Platform::Tvos, Platform::Ios, Platform::Xbox] {
            assert_eq!(p.default_maps(), crate::maps::Maps::Demo);
        }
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
    fn paths_are_bundle_relative_and_writes_go_to_caches() {
        let l = Layout::new(Path::new("/b/H2.app"), Path::new("/c/Caches"), None);
        assert_eq!(l.disc, Path::new("/b/H2.app/disc"));
        assert_eq!(
            l.module,
            Path::new("/b/H2.app/Frameworks/h2game.framework/h2game")
        );
        assert_eq!(l.bundled_cache, Path::new("/b/H2.app/bootcache"));
        assert_eq!(l.data, Path::new("/c/Caches/h2data"));
        assert_eq!(l.boot_cache, Path::new("/c/Caches/h2boot-cache"));
    }

    #[test]
    fn the_xbox_package_holds_the_dll_and_local_state_holds_the_writes() {
        let l = Layout::for_package(Path::new("/pkg"), Path::new("/local"));
        assert_eq!(l.disc, Path::new("/pkg/disc"));
        assert_eq!(l.module, Path::new("/pkg/h2game.dll"));
        assert_eq!(l.bundled_cache, Path::new("/pkg/bootcache"));
        assert_eq!(l.data, Path::new("/local/h2data"));
        assert_eq!(l.boot_cache, Path::new("/local/h2boot-cache"));
        let b = temp("xbox");
        let l = Layout::for_package(&b, &b.join("local"));
        std::fs::create_dir_all(b.join("disc")).unwrap();
        std::fs::write(b.join("h2game.dll"), b"").unwrap();
        std::fs::write(b.join("h2game.dll.stamp"), b"x").unwrap();
        assert!(l.missing().is_empty());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn quest_loads_only_the_installed_library_and_reads_the_pushed_stamp() {
        let b = temp("quest");
        let files = b.join("files");
        let libs = b.join("lib/arm64");
        let l = Layout::for_android(&files, &libs);
        assert_eq!(l.module, libs.join(Platform::Quest.packed_module()));
        assert_eq!(l.disc, files.join("disc"));
        assert_eq!(l.bundled_cache, files.join("bootcache"));
        assert_eq!(l.data, files.join("h2data"));
        assert_eq!(l.boot_cache, files.join("h2boot-cache"));
        assert_eq!(l.stamp, files.join("libh2game.so.stamp"));
        std::fs::create_dir_all(&l.disc).unwrap();
        std::fs::create_dir_all(&libs).unwrap();
        std::fs::write(files.join(ANDROID_MODULE), b"wrong location").unwrap();
        std::fs::write(libs.join("libh2game.so.stamp"), b"wrong location").unwrap();
        assert_eq!(l.missing().len(), 2);
        std::fs::write(&l.module, b"installed").unwrap();
        std::fs::write(&l.stamp, b"pushed").unwrap();
        assert!(l.missing().is_empty());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn with_documents_the_hard_disk_persists_and_caches_stay_in_caches() {
        let l = Layout::new(
            Path::new("/b/H2.app"),
            Path::new("/c/Caches"),
            Some(Path::new("/d/Documents")),
        );
        assert_eq!(l.data, Path::new("/d/Documents/h2data"));
        assert_eq!(l.boot_cache, Path::new("/c/Caches/h2boot-cache"));
        assert_eq!(l.disc, Path::new("/b/H2.app/disc"));
    }

    #[test]
    fn a_whole_bundle_has_nothing_missing() {
        let b = temp("bundle");
        let l = Layout::new(&b, &b.join("caches"), None);
        assert_eq!(l.missing().len(), 3);
        std::fs::create_dir_all(b.join("disc")).unwrap();
        std::fs::create_dir_all(b.join("Frameworks/h2game.framework")).unwrap();
        std::fs::write(&l.module, b"").unwrap();
        assert_eq!(
            l.missing(),
            [format!("no module stamp at {}.stamp", l.module.display())]
        );
        std::fs::write(b.join("Frameworks/h2game.framework/h2game.stamp"), b"x").unwrap();
        assert!(l.missing().is_empty());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn prepare_seeds_the_boot_cache_once_and_keeps_newer_files() {
        let b = temp("seed");
        let l = Layout::new(&b, &b.join("caches"), None);
        assert_eq!(l.prepare().unwrap(), 0, "no bundled cache is fine");
        assert!(l.data.is_dir() && l.boot_cache.is_dir());
        std::fs::create_dir_all(&l.bundled_cache).unwrap();
        std::fs::write(l.bundled_cache.join("analysis-x.h2a"), b"bundled").unwrap();
        assert_eq!(l.prepare().unwrap(), 1);
        assert_eq!(
            std::fs::read(l.boot_cache.join("analysis-x.h2a")).unwrap(),
            b"bundled"
        );
        std::fs::write(l.boot_cache.join("analysis-x.h2a"), b"written at run time").unwrap();
        assert_eq!(l.prepare().unwrap(), 0);
        assert_eq!(
            std::fs::read(l.boot_cache.join("analysis-x.h2a")).unwrap(),
            b"written at run time"
        );
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn prepare_seeds_the_hard_disk_from_the_bundle_and_not_the_boot_cache() {
        let b = temp("hdd");
        let l = Layout::new(&b, &b.join("caches"), Some(&b.join("documents")));
        let pkg = "disk/Partition1/TDATA/4D530064/$c/4d53006400000101/example.map";
        let seeded = l.bundled_cache.join(crate::maps::SEED_DIR).join(pkg);
        std::fs::create_dir_all(seeded.parent().unwrap()).unwrap();
        std::fs::write(&seeded, b"a map").unwrap();
        std::fs::write(l.bundled_cache.join("analysis-x.h2a"), b"bundled").unwrap();
        assert_eq!(l.prepare().unwrap(), 1, "the count is boot cache files");
        assert_eq!(std::fs::read(l.data.join(pkg)).unwrap(), b"a map");
        assert!(l.data.starts_with(b.join("documents")));
        assert!(!l.boot_cache.join(crate::maps::SEED_DIR).exists());
        let _ = std::fs::remove_dir_all(&b);
    }
}
