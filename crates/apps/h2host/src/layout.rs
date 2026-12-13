//! Where the tvOS, iOS, Xbox (UWP) and Quest apps find and keep things.
//!
//! The bundle is read-only: the extracted disc (`disc/`, a directory of the
//! disc's files, served by `vfs::DirDiscBackend`), the generated module (an
//! embedded framework, with its build stamp beside the binary) and the
//! boot cache's analysis, so the first launch need not analyse the XBE.
//! Apple apps without a bundled disc mount Games/halo2.iso directly from
//! Documents (iOS/iPadOS) or Caches (tvOS). Executable code stays in the app.
//! Caches (the boot cache, built pipelines) go under the app's Caches
//! directory. The hard disk, saves and settings go under Documents where
//! the platform has one that lasts (iOS, docs/apps/h2host/ios.md); tvOS has none, so
//! there they go in Caches too, which tvOS may purge (docs/apps/h2host/tvos.md).
//! Quest installs the module in the APK. Its disc, stamp and caches live
//! under the app's files directory (docs/apps/h2host/quest.md).

use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};

/// The generated module's framework inside the bundle (its `-install_name`
/// is `@rpath/h2game.framework/h2game`, emit::compile::Arch::install_name).
pub const FRAMEWORK: &str = "Frameworks/h2game.framework/h2game";

/// The generated module in the Xbox app's package (crates/apps/uwp-host,
/// docs/apps/uwp-host/xbox.md): a DLL at the package root, its stamp beside it as
/// `h2game.dll.stamp`.
pub const DLL: &str = "h2game.dll";

/// The Quest APK's library under lib/arm64-v8a.
pub const ANDROID_MODULE: &str = "libh2game.so";

// Files exposes Documents to other apps. A package may only supply the
// title's own offers, with no links redirecting a copy into user data.
fn offers(root: &Path) -> std::io::Result<PathBuf> {
    let path = vfs::Config::new(root, 0x4D53_0064)
        .title_data_dir()
        .join(vfs::CONTENT_DIR);
    for p in path.ancestors().take_while(|p| p.starts_with(root)) {
        if p.is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("package path is a link: {}", p.display()),
            ));
        }
    }
    Ok(path)
}

/// Check a framework against the selected cross target, XBE and generator
/// before Xcode signs it. The packer registers the same instruction entries
/// as the app and points the boot cache at this bundle before calling.
pub fn check_framework(module: &Path, xbe: &[u8], analysis: Option<&Path>) -> anyhow::Result<()> {
    let present = |path: &Path| std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
    anyhow::ensure!(
        present(module) && boot::dylib_current(xbe, module),
        "missing or stale framework at {} for this disc and platform. Rebuild with module=build.",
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The disc, mounted as D:.
    pub disc: PathBuf,
    /// The Apple import directory, only when the disc lives outside the app.
    pub external_games: Option<PathBuf>,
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
        let root = documents.unwrap_or(caches);
        let bundled = bundle.join("disc");
        let external_games = (!bundled.join("default.xbe").is_file()).then(|| root.join("Games"));
        Self {
            disc: external_games
                .as_ref()
                .map_or(bundled, |games| games.join("halo2.iso")),
            external_games,
            module: bundle.join(FRAMEWORK),
            stamp: bundle.join(FRAMEWORK).with_added_extension("stamp"),
            bundled_cache: bundle.join("bootcache"),
            data: root.join("h2data"),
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
            external_games: None,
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
            external_games: None,
            module: native_library_dir.join(ANDROID_MODULE),
            stamp: files.join(ANDROID_MODULE).with_added_extension("stamp"),
            bundled_cache: files.join("bootcache"),
            data: files.join("h2data"),
            boot_cache: files.join("h2boot-cache"),
        }
    }

    /// Make a destination for Files or a cable transfer, even before the first
    /// launch with a disc. Do not create it for an incomplete app installation.
    pub fn prepare_import(&self) -> anyhow::Result<()> {
        if let Some(games) = &self.external_games
            && self.module.is_file()
            && self.stamp.is_file()
        {
            ensure!(!games.is_symlink(), "Games must be a folder, not a link.");
            std::fs::create_dir_all(games).context("creating the Games folder")?;
            if let Err(error) = self.activate_incoming(games) {
                if !self.disc.is_file() || self.disc.is_symlink() {
                    return Err(error.context("Could not install Halo 2. Check the disc transfer, then retry or reopen the app."));
                }
                eprintln!("h2host: keeping the installed disc: {error:#}");
            }
        }
        Ok(())
    }

    /// Files and devicectl publish a decimal byte count last. Never touch
    /// the active ISO until the transfer has finished and its XBE matches
    /// the *installed* framework. Both files are on the same volume.
    fn activate_incoming(&self, games: &Path) -> anyhow::Result<()> {
        let incoming = games.join("Incoming");
        ensure!(!incoming.is_symlink(), "Incoming must be a folder.");
        let marker = incoming.join("ready");
        if !marker.try_exists()? {
            return Ok(());
        }
        let meta = std::fs::symlink_metadata(&marker)?;
        ensure!(
            meta.is_file() && meta.len() <= 64,
            "Invalid transfer marker."
        );
        let contents = std::fs::read_to_string(&marker)?;
        let value = contents.trim();
        ensure!(
            !matches!(value, "pending" | "0" | ""),
            "Wait for the ISO transfer to finish."
        );
        let expected = value
            .parse::<u64>()
            .context("Invalid disc size in Incoming/ready.")?;
        let iso = incoming.join("halo2.iso");
        let file = std::fs::symlink_metadata(&iso)?;
        ensure!(
            file.is_file() && expected > 0 && file.len() == expected,
            "Incomplete transfer: received {} of {expected} bytes.",
            file.len()
        );
        let xbe = Self::external_xbe(&iso)?;
        boot::register_image_entries();
        ensure!(
            boot::dylib_current(&xbe, &self.module),
            "This ISO does not match the installed game build."
        );
        // Move only offers here. The guest worker reads imported levels
        // from this transfer only once the installed ISO has passed checks.
        // The sender replaces Incoming as a unit before each transfer.
        crate::maps::move_offers(
            &offers(&incoming.join(crate::maps::SEED_DIR))?,
            &offers(&games.join(crate::maps::SEED_DIR))?,
        )?;
        std::fs::rename(&iso, &self.disc)?;
        std::fs::rename(marker, incoming.join("accepted"))?;
        Ok(())
    }

    /// The desktop loader also accepts a bare XBE. An imported game must be
    /// a mountable disc, including the menu, before the shell starts.
    pub fn read_xbe(&self) -> anyhow::Result<Vec<u8>> {
        if self.external_games.is_none() {
            return boot::read_xbe(&self.disc);
        }
        Self::external_xbe(&self.disc)
            .context("Can't read Games/halo2.iso. Copy the full Halo 2 disc image again and retry.")
    }

    fn external_xbe(path: &Path) -> anyhow::Result<Vec<u8>> {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        let mut iso = xiso::Xiso::open(std::io::BufReader::new(file))?;
        let entries = iso.entries()?;
        for entry in &entries {
            let (offset, len) = iso.file_range(entry);
            ensure!(
                len == 0 || offset + len <= size,
                "incomplete ISO at {}",
                entry.path
            );
        }
        let find = |path: &str| {
            entries
                .iter()
                .find(|e| !e.is_dir && e.size != 0 && e.path.eq_ignore_ascii_case(path))
        };
        find("/maps/mainmenu.map").context("missing maps/mainmenu.map")?;
        let xbe = find("/default.xbe").context("missing default.xbe")?;
        Ok(iso.read(xbe)?)
    }

    /// What is missing from the installation, in words.
    pub fn missing(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.external_games.is_some() {
            if !self.disc.is_file() || self.disc.is_symlink() {
                v.push(
                    "Copy the matching Halo 2 disc image to Games/halo2.iso, then retry or reopen the app."
                        .into(),
                );
            }
        } else if !self.disc.is_dir() {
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
    /// into the writable one, skipping complete files already there. Returns how
    /// many files were copied.
    pub fn prepare(&self) -> std::io::Result<usize> {
        std::fs::create_dir_all(&self.data)?;
        std::fs::create_dir_all(&self.boot_cache)?;
        let mut copied = 0;
        let entries = match std::fs::read_dir(&self.bundled_cache) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        // Top-level files only: the seed directory is not boot cache.
        for e in entries {
            let e = e?;
            let to = self.boot_cache.join(e.file_name());
            if !e.file_type()?.is_file() {
                continue;
            }
            let len = e.metadata()?.len();
            if std::fs::symlink_metadata(&to).is_ok_and(|m| m.is_file() && m.len() >= len) {
                continue;
            }
            crate::maps::copy_atomic(&e.path(), &to, None)?;
            copied += 1;
        }
        Ok(copied)
    }

    /// Install title offers and explicitly marked, converted game data
    /// before mounting the hard disk. The guest worker handles large copies
    /// so the UIKit main thread never scans a tag repository.
    pub fn install_content(&self) -> std::io::Result<usize> {
        let source = self.bundled_cache.join(crate::maps::SEED_DIR);
        let dest = offers(&self.data)?;
        let mut copied = crate::maps::seed(&offers(&source)?, &dest)?;
        if let Some(games) = &self.external_games {
            let external = offers(&games.join(crate::maps::SEED_DIR))?;
            copied += crate::maps::seed(&external, &dest)?;
            let incoming = games.join("Incoming");
            if !games.is_symlink()
                && !incoming.is_symlink()
                && !incoming.join("ready").try_exists()?
                && std::fs::symlink_metadata(incoming.join("accepted")).is_ok_and(|m| m.is_file())
            {
                copied += crate::maps::imports::install(&incoming.join(crate::maps::SEED_DIR), &self.data)?;
            }
        } else {
            copied += crate::maps::imports::install(&source, &self.data)?;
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
        boot::register_image_entries();
        std::fs::write(&module, b"library").unwrap();
        std::fs::write(&stamp, boot::build_stamp(xbe)).unwrap();
        assert!(check_framework(&module, xbe, Some(&cache)).is_err());
        std::fs::write(&cache, b"analysis").unwrap();
        check_framework(&module, xbe, Some(&cache)).unwrap();
        assert!(check_framework(&module, b"XBEH different", Some(&cache)).is_err());
        std::fs::write(&stamp, b"other target").unwrap();
        assert!(check_framework(&module, xbe, Some(&cache)).is_err());
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn tvos_uses_the_external_iso_in_caches_when_no_disc_is_bundled() {
        let l = Layout::new(Path::new("/b/H2.app"), Path::new("/c/Caches"), None);
        assert_eq!(l.disc, Path::new("/c/Caches/Games/halo2.iso"));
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
        assert_eq!(l.disc, Path::new("/d/Documents/Games/halo2.iso"));
    }

    #[test]
    fn a_whole_bundle_has_nothing_missing() {
        let b = temp("bundle");
        let l = Layout::new(&b, &b.join("caches"), None);
        assert_eq!(l.missing().len(), 3);
        std::fs::create_dir_all(b.join("disc")).unwrap();
        std::fs::write(b.join("disc/default.xbe"), b"XBEH").unwrap();
        let l = Layout::new(&b, &b.join("caches"), None);
        assert_eq!(l.disc, b.join("disc"));
        assert!(l.external_games.is_none());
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

    // A minimal XDVDFS image: root and maps directories plus two files.
    fn test_iso(xbe: &[u8]) -> Vec<u8> {
        fn record(buf: &mut [u8], name: &[u8], sector: u32, size: u32, dir: bool) {
            buf[4..8].copy_from_slice(&sector.to_le_bytes());
            buf[8..12].copy_from_slice(&size.to_le_bytes());
            buf[12] = if dir { 0x10 } else { 0 };
            buf[13] = name.len() as u8;
            buf[14..14 + name.len()].copy_from_slice(name);
        }
        const S: usize = xiso::SECTOR as usize;
        let mut iso = vec![0; 37 * S];
        let desc = &mut iso[32 * S..];
        desc[..20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        desc[20..24].copy_from_slice(&33u32.to_le_bytes());
        desc[24..28].copy_from_slice(&64u32.to_le_bytes());
        record(
            &mut iso[33 * S..],
            b"default.xbe",
            35,
            xbe.len() as u32,
            false,
        );
        iso[33 * S + 2] = 8; // right child at 8 * 4
        record(&mut iso[33 * S + 32..], b"maps", 34, 32, true);
        record(&mut iso[34 * S..], b"mainmenu.map", 36, S as u32, false);
        iso[35 * S..35 * S + xbe.len()].copy_from_slice(xbe);
        iso
    }

    #[test]
    fn external_import_checks_the_completed_transfer_before_replacing_the_iso() {
        use std::fs;
        let b = temp("incoming");
        let docs = b.join("Documents");
        let games = docs.join("Games");
        let incoming = games.join("Incoming");
        let l = Layout::new(&b, &b.join("caches"), Some(&docs));
        let xbe = b"XBEH test";
        boot::register_image_entries();
        fs::create_dir_all(l.module.parent().unwrap()).unwrap();
        fs::write(&l.module, b"framework").unwrap();
        fs::write(&l.stamp, boot::build_stamp(xbe)).unwrap();
        l.prepare_import().unwrap();
        assert!(games.is_dir());
        assert!(l.missing()[0].contains("Games/halo2.iso"));
        fs::create_dir_all(&incoming).unwrap();
        let staged = incoming.join("halo2.iso");
        let marker = incoming.join("ready");
        let offer = "h2data/disk/Partition1/TDATA/4D530064/$c/offer/map";
        fs::create_dir_all(incoming.join(offer).parent().unwrap()).unwrap();
        fs::write(incoming.join(offer), b"offer").unwrap();
        fs::write(incoming.join("h2data/settings.toml"), b"ignored").unwrap();
        crate::maps::imports::tests::fixture(&incoming.join("h2data"), "halo1");
        let iso = test_iso(xbe);
        fs::write(&staged, &iso).unwrap();
        l.prepare_import().unwrap();
        assert!(!l.disc.exists(), "no marker yet");
        fs::write(&marker, "pending\n").unwrap();
        assert!(l.prepare_import().is_err());
        assert!(!l.disc.exists(), "transfer in progress");
        fs::write(&marker, "123").unwrap();
        assert!(l.prepare_import().is_err());
        fs::write(&l.disc, b"previous").unwrap();
        l.prepare_import().unwrap();
        assert_eq!(fs::read(&l.disc).unwrap(), b"previous");
        fs::write(&marker, iso.len().to_string()).unwrap();
        fs::write(&staged, test_iso(b"wrong disc")).unwrap();
        l.prepare_import().unwrap();
        assert_eq!(fs::read(&l.disc).unwrap(), b"previous");
        assert!(!games.join(offer).exists());
        assert_eq!(l.install_content().unwrap(), 0, "failed disc did not activate levels");
        fs::write(&staged, &iso).unwrap();
        l.prepare_import().unwrap();
        assert!(!staged.exists() && !marker.exists());
        assert_eq!(fs::read(games.join(offer)).unwrap(), b"offer");
        assert!(!games.join("h2data/settings.toml").exists());
        assert!(!docs.join(offer).exists());
        assert!(!l.data.join("tags").exists(), "no level copy on UIKit");
        assert!(l.install_content().unwrap() > 1);
        assert!(l.data.join("tags/halo1/levels/test.toml").is_file());
        assert!(!l.data.join("settings.toml").exists());
        assert_eq!(fs::read(docs.join(offer)).unwrap(), b"offer");
        assert_eq!(l.read_xbe().unwrap(), xbe);
        fs::write(&l.disc, &iso[..iso.len() - 1]).unwrap();
        assert!(l.read_xbe().is_err(), "menu cut short");
        fs::write(&l.disc, xbe).unwrap();
        assert!(l.read_xbe().is_err(), "bare XBE");
        fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn external_offers_only_feed_the_external_install() {
        use std::fs;
        let b = temp("external-offers");
        let docs = b.join("Documents");
        let pkg = "disk/Partition1/TDATA/4D530064/$c/offer/extra.map";
        let source = docs.join("Games/h2data").join(pkg);
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, b"map").unwrap();
        fs::write(docs.join("Games/h2data/settings.toml"), b"foreign").unwrap();
        let l = Layout::new(&b, &b.join("caches"), Some(&docs));
        assert_eq!(l.install_content().unwrap(), 1);
        assert_eq!(fs::read(l.data.join(pkg)).unwrap(), b"map");
        assert!(!l.data.join("settings.toml").exists());
        fs::create_dir_all(b.join("disc")).unwrap();
        fs::write(b.join("disc/default.xbe"), b"XBEH bundled").unwrap();
        fs::write(&source, b"changed").unwrap();
        let l = Layout::new(&b, &b.join("caches"), Some(&docs));
        assert_eq!(l.install_content().unwrap(), 0);
        assert_eq!(fs::read(l.data.join(pkg)).unwrap(), b"map");
        fs::remove_dir_all(&b).unwrap();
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
        std::fs::write(l.boot_cache.join("analysis-x.h2a"), b"cut").unwrap();
        assert_eq!(l.prepare().unwrap(), 1, "repair an interrupted copy");
        std::fs::write(l.boot_cache.join("analysis-x.h2a"), b"written at run time").unwrap();
        assert_eq!(l.prepare().unwrap(), 0);
        assert_eq!(
            std::fs::read(l.boot_cache.join("analysis-x.h2a")).unwrap(),
            b"written at run time"
        );
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn install_content_seeds_only_the_titles_offers_on_the_worker() {
        let b = temp("hdd");
        let l = Layout::new(&b, &b.join("caches"), Some(&b.join("documents")));
        let pkg = "disk/Partition1/TDATA/4D530064/$c/4d53006400000101/example.map";
        let seeded = l.bundled_cache.join(crate::maps::SEED_DIR).join(pkg);
        std::fs::create_dir_all(seeded.parent().unwrap()).unwrap();
        std::fs::write(&seeded, b"a map").unwrap();
        std::fs::write(l.bundled_cache.join("analysis-x.h2a"), b"bundled").unwrap();
        let seed = l.bundled_cache.join(crate::maps::SEED_DIR);
        let save = "disk/Partition1/UDATA/profile";
        for root in [&seed, &l.data] {
            std::fs::create_dir_all(root.join(save).parent().unwrap()).unwrap();
        }
        std::fs::write(seed.join(save), b"stale").unwrap();
        std::fs::write(seed.join("settings.toml"), b"wrong device").unwrap();
        std::fs::write(l.data.join(save), b"player").unwrap();
        assert_eq!(
            l.prepare().unwrap(),
            1,
            "only the boot cache on the UI thread"
        );
        assert!(!l.data.join(pkg).exists());
        assert_eq!(l.install_content().unwrap(), 1);
        assert_eq!(l.install_content().unwrap(), 0);
        assert_eq!(std::fs::read(l.data.join(pkg)).unwrap(), b"a map");
        assert_eq!(std::fs::read(l.data.join(save)).unwrap(), b"player");
        assert!(!l.data.join("settings.toml").exists());
        assert!(l.data.starts_with(b.join("documents")));
        assert!(!l.boot_cache.join(crate::maps::SEED_DIR).exists());
        let _ = std::fs::remove_dir_all(&b);
    }
}
