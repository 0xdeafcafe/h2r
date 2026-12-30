//! The Quest, through Android's own tools, on any computer that has them.
//! The app is signed with the computer's Android debug key by `apksigner`,
//! which alone reads it.

use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use device_link::pairing::{Listens, Where};

use crate::board::{Device, Holds, Kind, Reach};
use crate::build::{
    App, Job, Part, Receipt, commit, copy, file, image, key, make, pack, sources,
};
use crate::driver::{Awake, Driver};
use crate::made_of;
use crate::route::{By, Route};
use crate::tools::{Call, Fail, Stop, Tools};

pub const BUNDLE: &str = "com.h2recomp.quest.game";
const ACTIVITY: &str = "com.h2recomp.quest.game/android.app.NativeActivity";
const TRIPLE: &str = "aarch64-linux-android";
const BUILD_TOOLS: &str = "34.0.0";
const PLATFORM: &str = "android-34";
const NDK: &str = "27.0.12077973";
const CMAKE: &str = "3.22.1";
/// Where the app keeps what this computer gives it, in its private folder.
const SHARED: &str = "files/H2Link";

pub struct Quest;

/// Android's tools on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sdk {
    pub root: PathBuf,
    pub ndk: PathBuf,
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// A script of the SDK, which is a `.bat` on Windows.
fn script(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.bat")
    } else {
        name.to_owned()
    }
}

/// The NDK's folder of this computer's programs.
fn ndk_host() -> &'static str {
    if cfg!(windows) {
        "windows-x86_64"
    } else if cfg!(target_os = "macos") {
        // Its programs are for both processors.
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    }
}

impl Sdk {
    /// Where Android Studio and `sdkmanager` put it, unless the environment
    /// says otherwise.
    pub fn here() -> Self {
        let set = |key: &str| {
            std::env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = std::env::home_dir().unwrap_or_default();
        let root = set("ANDROID_HOME")
            .or_else(|| set("ANDROID_SDK_ROOT"))
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    set("LOCALAPPDATA")
                        .unwrap_or_else(|| home.join("AppData/Local"))
                        .join("Android/Sdk")
                } else if cfg!(target_os = "macos") {
                    home.join("Library/Android/sdk")
                } else {
                    home.join("Android/Sdk")
                }
            });
        let ndk = set("H2_ANDROID_NDK").unwrap_or_else(|| root.join("ndk").join(NDK));
        Self { root, ndk }
    }

    fn bin(&self) -> PathBuf {
        self.ndk
            .join("toolchains/llvm/prebuilt")
            .join(ndk_host())
            .join("bin")
    }

    fn build_tool(&self, name: &str) -> PathBuf {
        self.root.join("build-tools").join(BUILD_TOOLS).join(name)
    }

    fn jar(&self) -> PathBuf {
        self.root
            .join("platforms")
            .join(PLATFORM)
            .join("android.jar")
    }

    fn cmake(&self, name: &str) -> PathBuf {
        self.root
            .join("cmake")
            .join(CMAKE)
            .join("bin")
            .join(exe(name))
    }

    /// A tool of the NDK that reads what the game was built to.
    pub fn llvm(&self, name: &str) -> PathBuf {
        self.bin().join(exe(name))
    }

    /// `lldb-server` for the headset.
    pub fn lldb_server(&self) -> Option<PathBuf> {
        let clang = self
            .ndk
            .join("toolchains/llvm/prebuilt")
            .join(ndk_host())
            .join("lib/clang");
        let versions = fs::read_dir(clang).ok()?;
        versions
            .flatten()
            .map(|v| v.path().join("lib/linux/aarch64/lldb-server"))
            .find(|p| p.is_file())
    }

    /// What `sdkmanager` still has to install, by its own names.
    pub fn lacks(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut need = |there: bool, name: String| {
            if !there {
                out.push(name);
            }
        };
        need(self.jar().is_file(), format!("platforms;{PLATFORM}"));
        need(
            [exe("aapt2"), exe("zipalign"), script("apksigner")]
                .iter()
                .all(|t| self.build_tool(t).is_file()),
            format!("build-tools;{BUILD_TOOLS}"),
        );
        need(
            self.cmake("cmake").is_file() && self.cmake("ninja").is_file(),
            format!("cmake;{CMAKE}"),
        );
        need(
            self.clang().is_file()
                && self
                    .ndk
                    .join("build/cmake/android.toolchain.cmake")
                    .is_file(),
            format!("ndk;{NDK}"),
        );
        out
    }

    fn clang(&self) -> PathBuf {
        let name = "aarch64-linux-android32-clang";
        self.bin().join(if cfg!(windows) {
            format!("{name}.cmd")
        } else {
            name.to_owned()
        })
    }
}

/// `adb`, of the SDK or of the `PATH`.
pub fn adb(tools: &dyn Tools) -> Call {
    let own = Sdk::here().root.join("platform-tools").join(exe("adb"));
    match tools.find("adb") {
        Some(path) => Call::new(path),
        None if own.is_file() => Call::new(own),
        None => Call::new("adb"),
    }
}

fn on(job: &Job) -> Call {
    adb(job.tools).args(["-s", &job.device.id])
}

/// Opens the app, or brings the one that is open back.
fn open(job: &Job) -> Result<(), Fail> {
    let said = job.text(&on(job).args(["shell", "am", "start", "-W", "-n", ACTIVITY]))?;
    if said.contains("Error") {
        return Err(Fail::Said(said));
    }
    Ok(())
}

/// `run-as` lets a computer that is allowed onto the headset be the app, in
/// an app that is built to be debugged. A build for others is not.
fn as_app(job: &Job, how: &str, line: &str) -> Call {
    on(job).args([how, "run-as", BUNDLE, "sh", "-c", &format!("'{line}'")])
}

/// The headsets of `adb devices -l`: id, whether it is one that can be used,
/// and its product name as `adb` says it.
pub fn listed(text: &str) -> Vec<(String, Reach)> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (id, state) = (words.next()?, words.next()?);
            let reach = match state {
                // A headset that is reached by its address has a port in it.
                "device" if id.contains(':') || id.contains("._adb") => Reach::Network,
                "device" => Reach::Usb,
                "unauthorized" | "authorizing" => Reach::Untrusted,
                "offline" => Reach::Asleep,
                _ => return None,
            };
            Some((id.to_owned(), reach))
        })
        .collect()
}

/// The Quests that are here. A phone that is plugged in is none.
pub fn list(tools: &dyn Tools, stop: &Stop) -> Result<Vec<Device>, Fail> {
    let text = tools.run(&adb(tools).args(["devices", "-l"]), stop, &mut |_| {})?;
    let mut out = Vec::new();
    for (id, reach) in listed(&String::from_utf8_lossy(&text)) {
        let mut device = Device {
            name: "Quest".to_owned(),
            id,
            kind: Kind::Quest,
            model: String::new(),
            code: String::new(),
            os: String::new(),
            reach,
            holds: Holds::Unknown,
            never: None,
        };
        if reach.here() {
            let ask = "getprop ro.product.model; getprop ro.build.version.release; settings get global device_name";
            let said = tools.run(
                &adb(tools).args(["-s", &device.id, "shell", ask]),
                stop,
                &mut |_| {},
            )?;
            let said = String::from_utf8_lossy(&said).into_owned();
            let mut lines = said.lines().map(str::trim);
            let model = lines.next().unwrap_or_default();
            if !model.contains("Quest") {
                continue;
            }
            device.model = format!("Meta {model}");
            device.code = model.to_owned();
            device.os = lines
                .next()
                .filter(|v| !v.is_empty())
                .map(|v| format!("Android {v}"))
                .unwrap_or_default();
            device.name = lines
                .next()
                .filter(|n| !n.is_empty() && *n != "null")
                .unwrap_or(model)
                .to_owned();
        }
        out.push(device);
    }
    Ok(out)
}

/// The JDK's folder, for `apksigner`: a set one, or the one inside Android
/// Studio. Without either the tool finds its own.
fn java_home() -> Option<PathBuf> {
    let studio = if cfg!(target_os = "macos") {
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home"
    } else if cfg!(windows) {
        "C:/Program Files/Android/Android Studio/jbr"
    } else {
        "/opt/android-studio/jbr"
    };
    std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain([
            PathBuf::from(studio),
            PathBuf::from("/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home"),
            PathBuf::from("/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home"),
        ])
        .find(|home| home.join("bin").join(exe("java")).is_file())
}

pub fn with_java(call: Call) -> Call {
    match java_home() {
        Some(home) => call.env("JAVA_HOME", home),
        None => call,
    }
}

/// Android's installer: the SDK's own, or one on the `PATH`.
pub fn sdkmanager(tools: &dyn Tools, sdk: &Sdk) -> Option<Call> {
    let own = sdk
        .root
        .join("cmdline-tools/latest/bin")
        .join(script("sdkmanager"));
    let path = if own.is_file() {
        own
    } else {
        tools.find("sdkmanager")?
    };
    Some(with_java(Call::new(path)))
}

/// The JDK's tool for keys. It is never asked for a key, only to make one or
/// to say what a certificate is.
pub fn keytool(tools: &dyn Tools) -> Call {
    let own = java_home().map(|home| home.join("bin").join(exe("keytool")));
    match own
        .filter(|p| p.is_file())
        .or_else(|| tools.find("keytool"))
    {
        Some(path) => Call::new(path),
        None => Call::new("keytool"),
    }
}

/// Where the debug key is, which `apksigner` signs with.
pub fn keystore() -> PathBuf {
    std::env::home_dir()
        .unwrap_or_default()
        .join(".android/debug.keystore")
}

/// The manifest of the game's app out of the project's: what the viewer needs
/// and the game does not goes, and `aapt2` wants the name of the package.
fn manifest(of: &str) -> String {
    of.lines()
        .filter(|line| !line.contains("permission.PASSTHROUGH"))
        .map(|line| {
            line.replacen("<manifest ", &format!("<manifest package=\"{BUNDLE}\" "), 1)
                .replace("@string/app_name", "@string/game_name")
                .replacen(
                    "<application",
                    "<application android:extractNativeLibs=\"true\"",
                    1,
                )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What is in the app beside the game.
const AROUND: &[&str] = &[
    "ship/platform/quest/app/src",
    "ship/platform/quest/third_party",
];

impl Quest {
    fn app(out: &Path, receipt: Receipt) -> App {
        let pack = out.join("pack");
        App {
            id: receipt.app,
            commit: receipt.commit,
            path: out.join("h2.apk"),
            bundle: BUNDLE.to_owned(),
            module: Some((pack.join("libh2game.so"), pack.join("libh2game.so.stamp"))),
            cache: pack.join("bootcache"),
        }
    }

    /// All that an app is made of. Nothing where Git does not say.
    fn whole(job: &Job) -> Result<Option<String>, Fail> {
        let around = sources(job, AROUND)?;
        let (Some(game), Some(around)) = (made_of::game(job, "quest-host")?, around) else {
            return Ok(None);
        };
        let Ok(iso) = image(&job.iso()) else {
            return Ok(None);
        };
        Ok(Some(key([game.runtime.as_str(), &game.module, &around, &iso])))
    }

    /// The runtime, for the headset.
    fn runtime(&self, job: &Job, sdk: &Sdk, host: &Path) -> Result<(), Fail> {
        (job.told)("Building the game for the headset", None);
        let clang = sdk.clang();
        let target = job.places.root.join("target/quest-cross");
        // Rust links without the compiler's own library, and C built by the
        // NDK calls into it.
        let builtins = job.text(&Call::new(&clang).arg("-print-libgcc-file-name"))?;
        let sysroot = PathBuf::from(job.text(&Call::new("rustc").args(["--print", "sysroot"]))?);
        let has_std = sysroot
            .join("lib/rustlib")
            .join(TRIPLE)
            .join("lib")
            .is_dir();
        if !has_std
            && !sysroot
                .join("lib/rustlib/src/rust/library/Cargo.toml")
                .is_file()
        {
            return Err(Fail::Said(format!(
                "Rust has no library for the headset. Run: rustup target add {TRIPLE}"
            )));
        }
        let mut call = job
            .cargo()
            .args(["build", "--locked", "--target", TRIPLE, "--release"])
            .args(["-p", "quest-host", "--features", "link"])
            .arg("--target-dir")
            .arg(&target)
            .env("H2_ANDROID_NDK", &sdk.ndk)
            .env("CC_aarch64_linux_android", &clang)
            .env(
                "CXX_aarch64_linux_android",
                clang.to_string_lossy().replace("android32-clang", "android32-clang++"),
            )
            .env("AR_aarch64_linux_android", sdk.llvm("llvm-ar"))
            .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &clang)
            .env(
                "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS",
                format!(
                    "-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libquest_host.so -C link-arg={builtins}"
                ),
            );
        if !has_std {
            call = call
                .arg("-Zbuild-std=std,panic_abort")
                .env("RUSTC_BOOTSTRAP", "1");
        }
        job.follow(&call)?;
        copy(&target.join(TRIPLE).join("release/libquest_host.so"), host)
    }

    /// The APK, without the module: that goes over apart from it.
    fn package(&self, job: &Job, sdk: &Sdk, host: &Path, out: &Path, id: &str) -> Result<(), Fail> {
        let said = |e: std::io::Error| Fail::Said(format!("packing the app: {e}"));
        let quest = job.places.root.join("ship/platform/quest");
        let native = out.join("cmake");
        (job.told)("Building the app around it", None);
        if !native.join("build.ninja").is_file() {
            let toolchain = sdk.ndk.join("build/cmake/android.toolchain.cmake");
            let define = |key: &str, value: &Path| format!("-D{key}={}", value.display());
            job.follow(
                &Call::new(sdk.cmake("cmake"))
                    .arg("-S")
                    .arg(quest.join("app/src/main/cpp"))
                    .arg("-B")
                    .arg(&native)
                    .args(["-GNinja", "-DCMAKE_SYSTEM_NAME=Android"])
                    .args(["-DANDROID_ABI=arm64-v8a", "-DANDROID_PLATFORM=android-32"])
                    .args(["-DH2QUEST_PORT=8771", "-DH2QUEST_GAME=ON"])
                    .arg("-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON")
                    .arg(define("CMAKE_ANDROID_NDK", &sdk.ndk))
                    .arg(define("CMAKE_TOOLCHAIN_FILE", &toolchain))
                    .arg(define("CMAKE_MAKE_PROGRAM", &sdk.cmake("ninja")))
                    .arg(define("H2QUEST_HOST", host)),
            )?;
        }
        job.follow(
            &Call::new(sdk.cmake("cmake"))
                .arg("--build")
                .arg(&native)
                .args(["--target", "h2quest", "openxr_loader"]),
        )?;
        (job.told)("Signing the app", None);
        let stage = out.join("stage");
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage).map_err(said)?;
        let text =
            fs::read_to_string(quest.join("app/src/main/AndroidManifest.xml")).map_err(said)?;
        let manifest_path = stage.join("AndroidManifest.xml");
        fs::write(&manifest_path, manifest(&text)).map_err(said)?;
        let (res, apk) = (stage.join("res.zip"), stage.join("app.apk"));
        job.run(
            &Call::new(sdk.build_tool(&exe("aapt2")))
                .args(["compile", "--dir"])
                .arg(quest.join("app/src/main/res"))
                .arg("-o")
                .arg(&res),
        )?;
        job.run(
            &Call::new(sdk.build_tool(&exe("aapt2")))
                .args(["link", "-o"])
                .arg(&apk)
                .arg("-I")
                .arg(sdk.jar())
                .arg("--manifest")
                .arg(&manifest_path)
                .args(["--min-sdk-version", "32", "--target-sdk-version", "34"])
                // The device says it back, so it is known what is there.
                .args(["--version-code", "1", "--version-name", id])
                // For this person's own headset: `run-as` and a debugger.
                .arg("--debug-mode")
                .arg(&res),
        )?;
        let host_lib = stage.join("libquest_host.so");
        job.run(
            &Call::new(sdk.llvm("llvm-strip"))
                .args(["--strip-debug", "-o"])
                .arg(&host_lib)
                .arg(host),
        )?;
        let libs = [
            ("libh2quest.so", native.join("libh2quest.so")),
            (
                "libopenxr_loader.so",
                native.join("openxr/src/loader/libopenxr_loader.so"),
            ),
            ("libquest_host.so", host_lib),
        ];
        let files: Vec<(String, &Path)> = libs
            .iter()
            .map(|(name, path)| (format!("lib/arm64-v8a/{name}"), path.as_path()))
            .collect();
        crate::apk::add(&apk, &files).map_err(said)?;
        let (aligned, signed) = (stage.join("aligned.apk"), stage.join("signed.apk"));
        job.run(
            &Call::new(sdk.build_tool(&exe("zipalign")))
                .args(["-f", "4"])
                .arg(&apk)
                .arg(&aligned),
        )?;
        job.run(&with_java(
            Call::new(sdk.build_tool(&script("apksigner")))
                .args(["sign", "--ks"])
                .arg(keystore())
                // Every Android debug key has this one.
                .args(["--ks-pass", "pass:android", "--v4-signing-enabled", "false"])
                .arg("--out")
                .arg(&signed)
                .arg(&aligned),
        ))?;
        fs::rename(&signed, out.join("h2.apk")).map_err(said)?;
        let _ = fs::remove_dir_all(&stage);
        Ok(())
    }
}

impl Driver for Quest {
    fn check(&self, job: &Job) -> Result<(), Fail> {
        let lacks = Sdk::here().lacks();
        if !lacks.is_empty() && !cfg!(test) {
            return Err(Fail::Missing(lacks.join(", ")));
        }
        if !keystore().is_file() && !cfg!(test) {
            return Err(Fail::Missing("Android debug key".to_owned()));
        }
        let state = job.text(&on(job).arg("get-state"))?;
        if state == "device" {
            Ok(())
        } else {
            Err(Fail::Said(format!("device offline: {state}")))
        }
    }

    fn build(&self, job: &Job) -> Result<App, Fail> {
        let sdk = Sdk::here();
        let out = job.places.work.join("quest");
        let mut receipt = Receipt::read(job.places, "quest");
        let game = made_of::game(job, "quest-host")?;

        // Its own copy: a recipe that builds for others leaves another where
        // Cargo puts them, without the link.
        let host = out.join("libquest_host.so");
        receipt.runtime = make(
            job,
            &receipt.runtime,
            Part {
                key: game.as_ref().map(|g| key([g.runtime.as_str(), "link"])),
                leaves: &[&host],
                make: &|| self.runtime(job, &sdk, &host),
            },
        )?;
        receipt.write(job.places, "quest")?;

        let pack_dir = out.join("pack");
        let module = pack_dir.join("libh2game.so");
        let stamp = pack_dir.join("libh2game.so.stamp");
        let iso = image(&job.iso())?;
        receipt.module = make(
            job,
            &receipt.module,
            Part {
                key: game.as_ref().map(|g| key([g.module.as_str(), &iso])),
                leaves: &[&module, &stamp],
                make: &|| {
                    pack(
                        job,
                        "quest",
                        &pack_dir,
                        &[("H2_ANDROID_NDK", sdk.ndk.as_path())],
                    )
                },
            },
        )?;
        receipt.write(job.places, "quest")?;

        let around = sources(
            job,
            &[
                "ship/platform/quest/app/src",
                "ship/platform/quest/third_party",
            ],
        )?;
        let id = key([
            file(job, &host)?.as_str(),
            around.as_deref().unwrap_or_default(),
        ])[..16]
            .to_owned();
        let apk = out.join("h2.apk");
        let had: &str = if around.is_some() { &receipt.app } else { "" };
        let made = make(
            job,
            had,
            Part {
                key: Some(id.clone()),
                leaves: &[&apk],
                make: &|| self.package(job, &sdk, &host, &out, &id),
            },
        )?;
        if made != receipt.app || receipt.commit.is_empty() {
            receipt.commit = commit(job);
        }
        receipt.app = made;
        receipt.whole = Self::whole(job)?.unwrap_or_default();
        receipt.write(job.places, "quest")?;
        Ok(Self::app(&out, receipt))
    }

    fn current(&self, job: &Job) -> Result<Option<String>, Fail> {
        let receipt = Receipt::read(job.places, "quest");
        let whole = Self::whole(job)?;
        let same = whole.is_some_and(|w| w == receipt.whole);
        Ok((same && !receipt.app.is_empty()).then_some(receipt.app))
    }

    fn known(&self, job: &Job) -> Result<Option<App>, Fail> {
        let receipt = Receipt::read(job.places, "quest");
        let out = job.places.work.join("quest");
        Ok((!receipt.app.is_empty()).then(|| Self::app(&out, receipt)))
    }

    fn has(&self, job: &Job, app: &App) -> Result<bool, Fail> {
        let said = job.text(&on(job).args(["shell", "dumpsys", "package", BUNDLE]))?;
        Ok(said
            .lines()
            .filter_map(|l| l.trim().strip_prefix("versionName="))
            .any(|v| v == app.id))
    }

    fn install(&self, job: &Job, app: &App) -> Result<(), Fail> {
        let said = job.follow(&on(job).args(["install", "-r", "-d"]).arg(&app.path))?;
        let said = String::from_utf8_lossy(&said);
        // Some versions end well after a refusal.
        if said.contains("Failure [") {
            return Err(Fail::Said(said.into_owned()));
        }
        Ok(())
    }

    fn listens(&self) -> Listens {
        Listens::Inside
    }

    fn give(&self, job: &Job, _: &App, name: &str, bytes: &[u8]) -> Result<(), Fail> {
        // Over the connection itself: no file is left on the way.
        let line = format!("mkdir -p {SHARED} && cat > {SHARED}/{name}");
        let input = if bytes.is_empty() { &b"\n"[..] } else { bytes };
        job.run(&as_app(job, "exec-in", &line).input(input))
            .map(|_| ())
    }

    fn take(&self, job: &Job, _: &App, name: &str) -> Result<Vec<u8>, Fail> {
        job.run(&as_app(job, "exec-out", &format!("cat {SHARED}/{name}")))
    }

    fn start(&self, job: &Job, _: &App) -> Result<(), Fail> {
        job.run(&on(job).args(["shell", "am", "force-stop", BUNDLE]))?;
        open(job)
    }

    fn wake(&self, job: &Job) -> Result<Awake, Fail> {
        let id = &job.device.id;
        // One on the network is let go of when it sleeps, and comes back when
        // it is asked for. One on a cable is there or not.
        let network = id.contains(':');
        let state = || job.text(&on(job).arg("get-state"));
        let mut now = state();
        if network && !matches!(now.as_deref(), Ok("device")) {
            job.run(&adb(job.tools).args(["connect", id]))?;
            now = state();
        }
        match now?.as_str() {
            "device" => Ok(Awake {
                reach: if network { Reach::Network } else { Reach::Usb },
                tunnel: None,
            }),
            state => Err(Fail::Said(format!("device offline: {state}"))),
        }
    }

    fn runs(&self, job: &Job, _: &App) -> Result<bool, Fail> {
        // It fails where there is none, which is an answer.
        let said = job.text(&on(job).args(["shell", "pidof", BUNDLE, "||", "true"]))?;
        Ok(!said.trim().is_empty())
    }

    fn bring(&self, job: &Job, _: &App) -> Result<(), Fail> {
        open(job)
    }

    fn reach(&self, job: &Job, at: &Where) -> Result<Vec<Route>, Fail> {
        // One that is there is used again, or each start would leave one.
        let there = format!("tcp:{}", at.port);
        let list = job.text(&adb(job.tools).args(["forward", "--list"]))?;
        let old = list.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            let (id, here, to) = (words.next()?, words.next()?, words.next()?);
            (id == job.device.id && to == there).then(|| here.strip_prefix("tcp:"))?
        });
        let port = match old {
            Some(port) => port.to_owned(),
            None => job.text(&on(job).args(["forward", "tcp:0", &there]))?,
        };
        let port = port
            .parse()
            .map_err(|_| Fail::Said(format!("adb forward: {port}")))?;
        Ok(vec![Route {
            at: (Ipv4Addr::LOCALHOST, port).into(),
            by: By::Adb,
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::tests::with_job;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    #[test]
    fn headsets_are_listed_and_a_phone_is_none() {
        let tools = Acted::default()
            .says(
                "devices -l",
                "List of devices attached\n2G0YC1 device usb:1 product:eureka model:Quest_3\n\
                 192.168.1.9:5555 device product:x\nR5CT unauthorized usb:2\n\n",
            )
            .says("-s 2G0YC1 shell", "Quest 3\n14\nAlex's Quest\n")
            .says("-s 192.168.1.9:5555 shell", "Pixel 9\n16\nnull\n");
        let all = list(&tools, &Stop::default()).unwrap();
        assert_eq!(all.len(), 2);
        let quest = &all[0];
        assert_eq!(
            (
                quest.name.as_str(),
                quest.model.as_str(),
                quest.code.as_str()
            ),
            ("Alex's Quest", "Meta Quest 3", "Quest 3")
        );
        assert_eq!((quest.os.as_str(), quest.reach), ("Android 14", Reach::Usb));
        assert_eq!(
            all[1].reach,
            Reach::Untrusted,
            "it can't say what it is yet"
        );
    }

    #[test]
    fn the_games_manifest_is_the_projects_with_its_own_name() {
        let made = manifest(include_str!(
            "../../../../ship/platform/quest/app/src/main/AndroidManifest.xml"
        ));
        assert_eq!(
            made.matches(&format!("<manifest package=\"{BUNDLE}\" "))
                .count(),
            1
        );
        assert_eq!(made.matches("extractNativeLibs=\"true\"").count(), 1);
        assert!(made.contains("@string/game_name") && !made.contains("PASSTHROUGH"));
        assert!(
            !made.contains("debuggable"),
            "only aapt2's own switch says so"
        );
    }

    #[test]
    fn the_app_there_is_known_by_the_name_of_its_version() {
        let temp = Temp::new("quest-has");
        let app = App {
            id: "0123456789abcdef".into(),
            commit: String::new(),
            path: temp.0.join("h2.apk"),
            bundle: BUNDLE.into(),
            module: None,
            cache: temp.0.clone(),
        };
        let has = |said: &str| {
            let tools = Acted::default().says("dumpsys package", said);
            with_job(&temp, &tools, Kind::Quest, |job| Quest.has(job, &app)).unwrap()
        };
        assert!(has("  versionCode=1\n    versionName=0123456789abcdef\n"));
        assert!(!has("    versionName=0.1\n"));
        assert!(!has("Unable to find package"));
    }

    #[test]
    fn the_pairing_goes_over_the_connection_and_not_in_words() {
        let temp = Temp::new("quest-give");
        let app = App {
            id: String::new(),
            commit: String::new(),
            path: PathBuf::new(),
            bundle: BUNDLE.into(),
            module: None,
            cache: PathBuf::new(),
        };
        let tools = Acted::default().does(|call| {
            call.words().contains("exec-in").then(|| {
                assert_eq!(call.input, b"secret");
                Ok(Vec::new())
            })
        });
        with_job(&temp, &tools, Kind::Quest, |job| {
            Quest.give(job, &app, "pair.json", b"secret").unwrap();
        });
        assert_eq!(tools.asked("run-as com.h2recomp.quest.game"), 1);
        assert_eq!(tools.asked("secret"), 0);
    }

    #[test]
    fn a_refused_install_is_a_failure_whatever_the_tool_ends_with() {
        let temp = Temp::new("quest-install");
        let app = App {
            id: String::new(),
            commit: String::new(),
            path: temp.0.join("h2.apk"),
            bundle: BUNDLE.into(),
            module: None,
            cache: PathBuf::new(),
        };
        let tools =
            Acted::default().says("install", "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]");
        let said = with_job(&temp, &tools, Kind::Quest, |job| Quest.install(job, &app));
        assert!(matches!(said, Err(Fail::Said(s)) if s.contains("INCOMPATIBLE")));
    }
}
