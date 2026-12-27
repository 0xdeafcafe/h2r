//! macOS. AppKit, Foundation and UserNotifications are reached by name with
//! `msg_send!`.

use std::ffi::{CStr, OsStr};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use block2::{Block, RcBlock};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{ClassType, Encode, Encoding, MainThreadMarker, define_class, msg_send};
use objc2_foundation::{NSObject, NSString, ns_string};

use crate::device::Rgba;
use crate::look::Look;
use crate::notice::{self, Notice, Standing};
use crate::progress::Progress;

// The classes are looked up by name, so nothing else names the framework to
// the linker.
#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

pub(crate) fn apple_keys() -> bool {
    true
}

// ---------- how the system is set to look ----------

pub(crate) fn look() -> Look {
    Look { reduced_motion: reduced_motion().unwrap_or(false), dark: dark(), accent: accent() }
}

fn reduced_motion() -> Option<bool> {
    // SAFETY: both are plain getters of NSWorkspace, callable from any thread.
    unsafe {
        let workspace: Option<Retained<AnyObject>> = msg_send![class(c"NSWorkspace")?, sharedWorkspace];
        let on: Bool = msg_send![&*workspace?, accessibilityDisplayShouldReduceMotion];
        Some(on.as_bool())
    }
}

/// The setting is there only while it is Dark.
fn dark() -> Option<bool> {
    // SAFETY: NSUserDefaults answers from any thread; the value is an
    // NSString or nil.
    unsafe {
        let defaults: Option<Retained<AnyObject>> = msg_send![class(c"NSUserDefaults")?, standardUserDefaults];
        let style: Option<Retained<NSString>> = msg_send![&*defaults?, stringForKey: ns_string!("AppleInterfaceStyle")];
        Some(style.is_some_and(|s| s.to_string().eq_ignore_ascii_case("dark")))
    }
}

fn accent() -> Option<[u8; 3]> {
    // SAFETY: class methods answering an NSColor and an NSColorSpace. The
    // components are read once the colour is in sRGB, where each has a CGFloat.
    unsafe {
        let colour: Option<Retained<AnyObject>> = msg_send![class(c"NSColor")?, controlAccentColor];
        let space: Option<Retained<AnyObject>> = msg_send![class(c"NSColorSpace")?, sRGBColorSpace];
        let colour: Option<Retained<AnyObject>> = msg_send![&*colour?, colorUsingColorSpace: &*space?];
        let colour = colour?;
        let red: f64 = msg_send![&*colour, redComponent];
        let green: f64 = msg_send![&*colour, greenComponent];
        let blue: f64 = msg_send![&*colour, blueComponent];
        Some([red, green, blue].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
    }
}

// ---------- pictures of devices ----------

/// NSRect: where it starts, and how big it is.
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect([f64; 4]);

const TWO: [Encoding; 2] = [Encoding::Double, Encoding::Double];

// SAFETY: an NSRect is a point and a size of two CGFloats each, which lie as
// four doubles in a row.
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Encoding::Struct("CGPoint", &TWO), Encoding::Struct("CGSize", &TWO)]);
}

/// The icon macOS has for the type of the model `code`, which is what the
/// Finder shows for one that is connected.
pub(crate) fn device_picture(code: &str, side: u32) -> Option<Rgba> {
    let len = side as usize * side as usize * 4;
    let (wide, bytes) = (isize::try_from(side).ok()?, isize::try_from(side * 4).ok()?);
    // SAFETY: class methods of UTType and NSWorkspace that answer from any
    // thread, with objects or nil. The bitmap owns its pixels, `len` of them
    // as it was asked to be made, and lives until they are copied. The
    // drawing goes to a context of this thread that is put back after.
    let mut pixels = autoreleasepool(|_| unsafe {
        let none: Option<&AnyObject> = None;
        let kind: Option<Retained<AnyObject>> = msg_send![
            class(c"UTType")?,
            typeWithTag: &*NSString::from_str(code),
            tagClass: ns_string!("com.apple.device-model-code"),
            conformingToType: none
        ];
        let kind = kind?;
        // A type made up on the spot is of a model macOS doesn't know, and
        // its icon is a blank sheet of paper.
        let made_up: Bool = msg_send![&*kind, isDynamic];
        if made_up.as_bool() {
            return None;
        }
        let workspace: Option<Retained<AnyObject>> = msg_send![class(c"NSWorkspace")?, sharedWorkspace];
        let icon: Option<Retained<AnyObject>> = msg_send![&*workspace?, iconForContentType: &*kind];
        let icon = icon?;
        let bitmap: Allocated<AnyObject> = msg_send![class(c"NSBitmapImageRep")?, alloc];
        let planes: *mut *mut u8 = std::ptr::null_mut();
        let bitmap: Option<Retained<AnyObject>> = msg_send![
            bitmap,
            initWithBitmapDataPlanes: planes,
            pixelsWide: wide,
            pixelsHigh: wide,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: Bool::YES,
            isPlanar: Bool::NO,
            colorSpaceName: ns_string!("NSDeviceRGBColorSpace"),
            bytesPerRow: bytes,
            bitsPerPixel: 32isize
        ];
        let bitmap = bitmap?;
        let contexts = class(c"NSGraphicsContext")?;
        let context: Option<Retained<AnyObject>> = msg_send![contexts, graphicsContextWithBitmapImageRep: &*bitmap];
        let context = context?;
        let _: () = msg_send![contexts, saveGraphicsState];
        let _: () = msg_send![contexts, setCurrentContext: &*context];
        let _: () = msg_send![&*icon, drawInRect: Rect([0.0, 0.0, f64::from(side), f64::from(side)])];
        let _: () = msg_send![&*context, flushGraphics];
        let _: () = msg_send![contexts, restoreGraphicsState];
        let data: *mut u8 = msg_send![&*bitmap, bitmapData];
        (!data.is_null()).then(|| std::slice::from_raw_parts(data, len).to_vec())
    })?;
    crate::device::straight(&mut pixels);
    pixels.chunks_exact(4).any(|p| p[3] > 0).then_some(Rgba { size: [side; 2], pixels })
}

// ---------- notices ----------

/// What UserNotifications last answered: 0 when it hasn't, then its own
/// UNAuthorizationStatus and one.
static ANSWERED: AtomicU8 = AtomicU8::new(0);
const DENIED: u8 = 2;

/// The process's notification centre. macOS has one only for a process that
/// runs inside an app bundle: asking for it in any other raises an exception,
/// so the bundle is looked for first.
fn centre() -> Option<Retained<AnyObject>> {
    static BUNDLED: OnceLock<bool> = OnceLock::new();
    let bundled = BUNDLED.get_or_init(|| {
        let Some(bundle) = class(c"NSBundle") else { return false };
        // SAFETY: mainBundle answers for every process; its identifier is an
        // NSString or nil.
        unsafe {
            let bundle: Option<Retained<AnyObject>> = msg_send![bundle, mainBundle];
            let id: Option<Retained<NSString>> = bundle.and_then(|b| msg_send![&*b, bundleIdentifier]);
            id.is_some()
        }
    });
    if !bundled {
        return None;
    }
    // SAFETY: the process has a bundle, so the class method answers.
    unsafe { msg_send![class(c"UNUserNotificationCenter")?, currentNotificationCenter] }
}

pub(crate) fn notices() -> Standing {
    let Some(centre) = centre() else {
        return Standing::Lacking(
            "macOS gives notifications only to an app, and this ick was not started from ick.app. A note at the foot of the window and the Dock icon tell you instead",
        );
    };
    match ANSWERED.load(Ordering::Relaxed) {
        0 => {
            // Not asked again until it answers.
            ANSWERED.store(1, Ordering::Relaxed);
            let read = RcBlock::new(|settings: *mut AnyObject| {
                if settings.is_null() {
                    return;
                }
                // SAFETY: the handler is given a UNNotificationSettings.
                let status: isize = unsafe { msg_send![settings, authorizationStatus] };
                ANSWERED.store(u8::try_from(status).unwrap_or(0).saturating_add(1), Ordering::Relaxed);
            });
            // SAFETY: the centre copies the block and runs it once.
            unsafe {
                let _: () = msg_send![&*centre, getNotificationSettingsWithCompletionHandler: &*read];
            }
            Standing::Unasked
        }
        1 => Standing::Unasked,
        DENIED => Standing::Refused,
        _ => Standing::Allowed,
    }
}

pub(crate) fn ask_notices() {
    ask_then(None);
}

/// Asks for notices, and shows `then` when they are allowed. macOS puts the
/// question once ever, and answers from what was said after that.
fn ask_then(then: Option<(u32, Notice)>) {
    const SOUND_AND_ALERT: usize = 2 | 4;
    let Some(centre) = centre() else { return };
    let answered = RcBlock::new(move |granted: Bool, _error: *mut AnyObject| {
        ANSWERED.store(if granted.as_bool() { 3 } else { DENIED }, Ordering::Relaxed);
        if let Some((n, notice)) = then.filter(|_| granted.as_bool()) {
            post(n, notice);
        }
    });
    // SAFETY: the centre copies the block and runs it once.
    unsafe {
        let _: () = msg_send![&*centre, requestAuthorizationWithOptions: SOUND_AND_ALERT, completionHandler: &*answered];
    }
}

pub(crate) fn show_notice(n: u32, notice: Notice) -> Result<(), &'static str> {
    if notices() == Standing::Allowed {
        post(n, notice)
    } else {
        ask_then(Some((n, notice)))
    }
    Ok(())
}

fn post(n: u32, notice: Notice) {
    let send = || -> Option<()> {
        let centre = centre()?;
        // SAFETY: the content's setters copy NSStrings; the request takes the
        // content, and a nil trigger shows it now; the handler may be nil.
        unsafe {
            let content: Retained<AnyObject> = msg_send![class(c"UNMutableNotificationContent")?, new];
            let _: () = msg_send![&*content, setTitle: &*NSString::from_str(notice.title)];
            let _: () = msg_send![&*content, setBody: &*NSString::from_str(notice.words)];
            let id = NSString::from_str(&n.to_string());
            let trigger: *mut AnyObject = std::ptr::null_mut();
            let request: Retained<AnyObject> = msg_send![class(c"UNNotificationRequest")?, requestWithIdentifier: &*id, content: &*content, trigger: trigger];
            let _: () = msg_send![&*centre, setDelegate: delegate()];
            let done: Option<&Block<dyn Fn(*mut AnyObject)>> = None;
            let _: () = msg_send![&*centre, addNotificationRequest: &*request, withCompletionHandler: done];
        }
        Some(())
    };
    let _ = send();
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass, and this one has no state.
    #[unsafe(super = NSObject)]
    #[name = "H2HostShellNotices"]
    struct Delegate;

    impl Delegate {
        /// A notice was pressed: macOS brings the app forward by itself.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn received(&self, _centre: &AnyObject, response: &AnyObject, done: &Block<dyn Fn()>) {
            // SAFETY: a UNNotificationResponse has its notification, which has
            // the request it was made from, whose identifier is ours.
            let id: Retained<NSString> = unsafe {
                let notification: Retained<AnyObject> = msg_send![response, notification];
                let request: Retained<AnyObject> = msg_send![&*notification, request];
                msg_send![&*request, identifier]
            };
            if let Ok(n) = id.to_string().parse() {
                notice::was_pressed(n);
            }
            done.call(());
        }
    }
);

/// The centre does not keep its delegate, so it lives as long as the process.
fn delegate() -> &'static AnyObject {
    struct Kept(Retained<Delegate>);
    // SAFETY: it has no state, and what it calls takes its own locks.
    unsafe impl Send for Kept {}
    // SAFETY: as above.
    unsafe impl Sync for Kept {}
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let kept = KEPT.get_or_init(|| {
        // SAFETY: +new on our own class.
        Kept(unsafe { msg_send![Delegate::class(), new] })
    });
    let delegate: &NSObject = &kept.0;
    delegate
}

// ---------- the Dock ----------

fn app() -> Option<Retained<AnyObject>> {
    // AppKit's application is the main thread's.
    MainThreadMarker::new()?;
    // SAFETY: on the main thread, a class method answering the application.
    unsafe { msg_send![class(c"NSApplication")?, sharedApplication] }
}

pub(crate) fn nudge() {
    /// NSInformationalRequest: the icon jumps once.
    const ONCE: usize = 10;
    if let Some(app) = app() {
        // SAFETY: takes an NSRequestUserAttentionType, answers its number.
        let _: isize = unsafe { msg_send![&*app, requestUserAttention: ONCE] };
    }
}

/// The badge on the Dock icon: `42%`, or a dot for a job with no measure.
pub(crate) fn progress(now: Option<Progress>) {
    let Some(app) = app() else { return };
    let label = now.map(|p| p.percent().map_or_else(|| "\u{2026}".to_owned(), |n| format!("{n}%")));
    let label = label.map(|l| NSString::from_str(&l));
    // SAFETY: the application's NSDockTile copies the label; nil takes the
    // badge away.
    unsafe {
        let tile: Retained<AnyObject> = msg_send![&*app, dockTile];
        let _: () = msg_send![&*tile, setBadgeLabel: label.as_deref()];
    }
}

// ---------- awake ----------

/// An activity NSProcessInfo keeps for us, which ends as this is dropped.
pub(crate) struct Awake(Option<Retained<AnyObject>>);

// SAFETY: the token is opaque, and NSProcessInfo begins and ends activities
// from any thread.
unsafe impl Send for Awake {}

fn process() -> Option<Retained<AnyObject>> {
    // SAFETY: the shared NSProcessInfo, from any thread.
    unsafe { msg_send![class(c"NSProcessInfo")?, processInfo] }
}

pub(crate) fn stay_awake(why: &'static str) -> Awake {
    /// NSActivityUserInitiated: no sleep while idle, and no App Nap.
    const USER_INITIATED: u64 = 0x00ff_ffff | (1 << 20);
    let begin = || -> Option<Retained<AnyObject>> {
        // SAFETY: options are an NSActivityOptions, the reason is copied, and
        // the answer is the token `endActivity:` takes.
        unsafe { msg_send![&*process()?, beginActivityWithOptions: USER_INITIATED, reason: &*NSString::from_str(why)] }
    };
    Awake(begin())
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let (Some(token), Some(process)) = (&self.0, process()) {
            // SAFETY: the token this began with, ended once.
            unsafe {
                let _: () = msg_send![&*process, endActivity: &**token];
            }
        }
    }
}

// ---------- files ----------

pub(crate) fn open(target: &str) -> Result<(), String> {
    crate::files::run("/usr/bin/open", &[OsStr::new(target)])
}

pub(crate) fn reveal(path: &Path) -> Result<(), String> {
    crate::files::run("/usr/bin/open", &[OsStr::new("-R"), path.as_os_str()])
}

pub(crate) mod pictures {
    use super::*;

    const PNG: &str = "public.png";
    const TIFF: &str = "public.tiff";
    /// `NSBitmapImageFileTypePNG`.
    const AS_PNG: usize = 4;

    fn general() -> Option<Retained<AnyObject>> {
        // SAFETY: a class method with no arguments that answers the shared
        // pasteboard.
        unsafe { msg_send![class(c"NSPasteboard")?, generalPasteboard] }
    }

    pub(crate) fn count() -> Option<isize> {
        let board = general()?;
        // SAFETY: a plain getter of an NSInteger.
        Some(unsafe { msg_send![&*board, changeCount] })
    }

    pub(crate) fn put(png: &[u8]) -> Option<isize> {
        let board = general()?;
        let data = class(c"NSData")?;
        // SAFETY: NSData copies the `png.len()` bytes at the pointer, which
        // `png` keeps alive for the call.
        unsafe {
            let data: Retained<AnyObject> = msg_send![data, dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(), length: png.len()];
            let _: isize = msg_send![&*board, clearContents];
            let _: Bool = msg_send![&*board, setData: &*data, forType: &*NSString::from_str(PNG)];
        }
        count()
    }

    /// The bytes of an NSData.
    fn bytes(data: &AnyObject) -> Vec<u8> {
        // SAFETY: `data` is an NSData: `bytes` points at `length` bytes for as
        // long as it lives, and they are copied here.
        unsafe {
            let len: usize = msg_send![data, length];
            let at: *const std::ffi::c_void = msg_send![data, bytes];
            if at.is_null() || len == 0 { Vec::new() } else { std::slice::from_raw_parts(at.cast::<u8>(), len).to_vec() }
        }
    }

    pub(crate) fn take() -> Option<Vec<u8>> {
        let board = general()?;
        // SAFETY: each call answers an object or nil, as its header says.
        unsafe {
            let png: Option<Retained<AnyObject>> = msg_send![&*board, dataForType: &*NSString::from_str(PNG)];
            if let Some(png) = png {
                return Some(bytes(&png));
            }
            let tiff: Option<Retained<AnyObject>> = msg_send![&*board, dataForType: &*NSString::from_str(TIFF)];
            let tiff = tiff?;
            let rep: Option<Retained<AnyObject>> = msg_send![class(c"NSBitmapImageRep")?, imageRepWithData: &*tiff];
            let none: Retained<AnyObject> = msg_send![class(c"NSDictionary")?, dictionary];
            let png: Option<Retained<AnyObject>> = msg_send![&*rep?, representationUsingType: AS_PNG, properties: &*none];
            Some(bytes(&*png?))
        }
    }
}

/// The login Keychain, through `/usr/bin/security`. A value never goes on the
/// command line, which a list of processes shows: `security -i` reads its
/// command from stdin.
pub(crate) mod vault {
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn security() -> Command {
        let mut command = Command::new("/usr/bin/security");
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    pub(crate) fn read(service: &str, account: &str) -> Option<String> {
        let out = security().args(["find-generic-password", "-s", service, "-a", account, "-w"]).stdout(Stdio::piped()).output().ok()?;
        let text = std::str::from_utf8(&out.stdout).ok()?.trim();
        (out.status.success() && !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())).then(|| text.to_owned())
    }

    /// `security`'s status for "the item could not be found".
    const NOT_FOUND: i32 = 44;

    /// The item's secret, or no text when `secret` is not asked for.
    pub(crate) fn find(service: &str, secret: bool) -> Result<Option<String>, String> {
        let mut command = security();
        command.args(["find-generic-password", "-s", service]);
        if secret {
            command.arg("-w").stdout(Stdio::piped());
        }
        let out = command.output().map_err(|e| format!("could not run `security` ({:?})", e.kind()))?;
        match out.status.code() {
            Some(0) => Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned())),
            Some(NOT_FOUND) => Ok(None),
            code => Err(format!("`security find-generic-password -s {service}` exited with {}", code.map_or_else(|| "a signal".to_owned(), |c| c.to_string()))),
        }
    }

    pub(crate) fn keep(service: &str, account: &str, secret: &str) -> Result<(), String> {
        let failed = || "Could not keep the sign-in in the Keychain".to_owned();
        let mut child = security().arg("-i").stdin(Stdio::piped()).spawn().map_err(|_| failed())?;
        let sent = child.stdin.take().is_some_and(|mut stdin| writeln!(stdin, "add-generic-password -U -s {service} -a {account} -w {secret}").is_ok());
        let done = child.wait().is_ok();
        // The command's own status says nothing when it reads stdin: read it
        // back.
        if sent && done && read(service, account).as_deref() == Some(secret) { Ok(()) } else { Err(failed()) }
    }

    pub(crate) fn forget(service: &str, account: &str) -> Result<(), String> {
        let status = security().args(["delete-generic-password", "-s", service, "-a", account]).status().map_err(|_| "Could not reach the Keychain".to_owned())?;
        // Nothing to delete is as good as deleted.
        if status.success() || read(service, account).is_none() { Ok(()) } else { Err("Could not remove the sign-in from the Keychain".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test runs outside any bundle, as a terminal's `h2 studio` does: it
    /// must be told so, and never reach the call that raises.
    #[test]
    fn an_unbundled_process_has_no_notices_and_says_why() {
        assert!(matches!(notices(), Standing::Lacking(_)));
        assert!(crate::can(crate::Offer::Notices).is_err());
        assert!(notice::show("job:1", Notice { title: "A", words: "B" }).is_err());
    }

    /// The picture is the model's own, on nothing, and two models have two.
    #[test]
    fn a_device_macos_knows_has_its_picture() {
        let of = |code| device_picture(code, 64).unwrap_or_else(|| panic!("{code}"));
        let (tv, phone) = (of("AppleTV14,1"), of("iPhone17,1"));
        assert_eq!((tv.size, tv.pixels.len()), ([64, 64], 64 * 64 * 4));
        assert_eq!(tv.pixels[3], 0, "its corner is clear");
        assert_ne!(tv, phone);
    }

    #[test]
    fn the_machine_is_kept_awake_and_let_go() {
        let awake = stay_awake("A test");
        assert!(awake.0.is_some());
        drop(awake);
    }

    #[test]
    fn the_systems_settings_are_read() {
        assert!(look().dark.is_some());
    }
}
