//! The hand on every control (docs/apps/studio/ui-hits.md). A page is built
//! with no graphics card and an invented level; every part it drew that has a
//! tip is pressed, typed in, dragged and picked from, each time from the same
//! state; and what came out is written down with its values ([`heard`]).
//! That is the page's table, a file beside this one. What the call then does
//! is the edit crates' to prove.
//!
//! Over every page: a part that is on sends something or changes what is
//! shown, one that is off does neither and says why, nothing is sent twice and
//! nothing panics. [`EXCEPT`] lists what breaks that, each with its reason.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use dear_imgui_rs::{Key, MouseButton, sys};
use spark_guide::look::{self, Control};

use super::{Headless, ONE_CONTEXT};
use crate::app::App;
use heard::{self, By, Sent};
use crate::ui::kit::pointed;

mod keys;
mod pages;

use pages::Page;

/// Tall, so that little of a pane is scrolled out of sight.
const SIZE: [f32; 2] = [1720.0, 2000.0];
/// How many parts that do the same in the same pane are pressed: a list's
/// rows differ by what they name.
const ALIKE: usize = 3;
/// How many things of one list are picked.
const PICKS: usize = 8;
/// What is typed in every field: in reach of most ranges, and not the same in
/// degrees and radians.
const TYPED: &str = "30";

/// What may break the rule: the page, the control's id and why it is right.
/// One that no longer does fails the page, so the list only shrinks.
const EXCEPT: &[(&str, &str, &str)] = &[];

/// A place of its own for a page's data, emptied for each build.
struct Room(PathBuf);

impl Room {
    fn new(page: &str) -> Self {
        Self(std::env::temp_dir().join(format!("h2studio-hits-{page}-{}", std::process::id())))
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
        std::fs::create_dir_all(self.0.join("data/studio")).unwrap();
        // Guilty Spark moves and speaks by himself.
        std::fs::write(self.0.join("data/studio/spark.json"), br#"{"speaks":"off"}"#).unwrap();
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a page does with no hand on it: its polls.
#[derive(Default)]
struct Idle {
    same: BTreeSet<Sent>,
    /// Called every frame with values of the moment.
    names: BTreeSet<String>,
    /// Windows with something moving in them.
    moving: BTreeSet<String>,
}

impl Idle {
    fn of(frames: &[Vec<Sent>], pictures: &[BTreeMap<String, u64>]) -> Self {
        let mut idle = Self::default();
        let mut values = BTreeMap::<&str, BTreeSet<&str>>::new();
        for sent in frames.iter().flatten() {
            idle.same.insert(sent.clone());
            if sent.by == By::Call {
                values.entry(&sent.name).or_default().insert(&sent.values);
            }
        }
        idle.names = values.into_iter().filter(|(_, v)| v.len() > 1).map(|(n, _)| n.to_owned()).collect();
        for two in pictures.windows(2) {
            idle.moving.extend(changed(&two[0], &two[1]));
        }
        idle
    }

    fn has(&self, sent: &Sent) -> bool {
        self.same.contains(sent) || self.names.contains(&sent.name)
    }
}

/// What came of one press, one word or one drag.
#[derive(Default)]
struct Came {
    sent: Vec<Sent>,
    twice: Vec<Sent>,
    /// What the log says after it, and what it wrote to a file.
    said: Vec<String>,
    /// The windows that look different after it.
    shows: BTreeSet<String>,
    /// What the list or the dialog it opened has in it.
    opened: Vec<Thing>,
    /// It left a field with the keyboard in it.
    types: bool,
}

impl Came {
    fn nothing(&self) -> bool {
        self.sent.is_empty() && self.said.is_empty() && self.shows.is_empty() && self.opened.is_empty() && !self.types
    }
}

/// A thing in an open list.
#[derive(Clone, Debug, PartialEq)]
struct Thing {
    label: String,
    rect: [f32; 4],
}

impl Thing {
    fn words(&self) -> &str {
        let shown = self.label.split("##").next().unwrap_or_default().trim();
        if shown.is_empty() { self.label.trim_start_matches('#') } else { shown }
    }
}

/// How a thing is asked for.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Press,
    Right,
}

/// Nothing a page starts leaves its own folder: every folder of the user's is
/// in `room`, no program can be started, and no file, notice, secret or
/// clipboard of the machine is reached. A press on Install or on Show in
/// Finder is safe on the machine of whoever runs this.
fn alone(room: &Path) {
    let none = room.join("nothing-here");
    let home = room.join("home");
    std::fs::create_dir_all(&home).unwrap();
    // SAFETY: the tests take turns (`ONE_CONTEXT`), and nextest gives each a process.
    unsafe {
        for name in ["PATH", "SHELL"] {
            std::env::set_var(name, &none);
        }
        for name in ["HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "H2_CACHE_ROOT", "H2_CONFIG_ROOT"] {
            std::env::set_var(name, &home);
        }
    }
    host_shell::keep_apart();
    // The device builds look in Homebrew's folders whatever the PATH is.
    #[cfg(target_os = "macos")]
    {
        let mut most = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: reads and lowers a limit of this process alone.
        unsafe {
            assert_eq!(libc::getrlimit(libc::RLIMIT_NPROC, &mut most), 0);
            most.rlim_cur = 0;
            assert_eq!(libc::setrlimit(libc::RLIMIT_NPROC, &most), 0);
        }
        assert!(std::process::Command::new("/usr/bin/true").spawn().is_err(), "a page could start a program: nothing is pressed");
    }
}

struct Hand<'p> {
    page: &'p Page,
    room: Room,
    /// None only while a panic is being cleared up.
    h: Option<Headless>,
    app: Box<App>,
    idle: Idle,
    /// As the page was built.
    screen: Vec<Control>,
    clean: bool,
    builds: usize,
    /// The lists a right press opened, each picked from once.
    menus: Vec<Vec<String>>,
    /// What each frame since the last look sent.
    frames: Vec<Vec<Sent>>,
}

/// The windows drawn last, each with a sum of its triangles. Tips come and go
/// with the pointer and are left out.
fn picture() -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    // SAFETY: between two frames of the one context; the last frame's lists
    // stay until the next begins.
    unsafe {
        let Some(data) = sys::igGetDrawData().as_ref() else { return out };
        for i in 0..data.CmdLists.Size as usize {
            let list = &**data.CmdLists.Data.add(i);
            if list._OwnerName.is_null() || list.VtxBuffer.Size == 0 {
                continue;
            }
            let name = std::ffi::CStr::from_ptr(list._OwnerName).to_string_lossy();
            if name.contains("Tooltip") || name.contains("toast") {
                continue;
            }
            let vertices = std::slice::from_raw_parts(list.VtxBuffer.Data, list.VtxBuffer.Size as usize);
            let sum = vertices.iter().fold(0xcbf2_9ce4_8422_2325_u64, |sum, v| {
                [v.pos.x.to_bits(), v.pos.y.to_bits(), v.uv.x.to_bits(), v.uv.y.to_bits(), v.col]
                    .into_iter()
                    .fold(sum, |sum, part| (sum ^ u64::from(part)).wrapping_mul(0x0100_0000_01b3))
            });
            *out.entry(name.into_owned()).or_default() ^= sum;
        }
    }
    out
}

/// The windows that differ, by their short names. One that came or went counts.
fn changed(before: &BTreeMap<String, u64>, after: &BTreeMap<String, u64>) -> BTreeSet<String> {
    let names = before.keys().chain(after.keys());
    names.filter(|name| before.get(*name) != after.get(*name)).map(|name| look::window(name).to_owned()).collect()
}

/// The words of every small file in `folder`, by its name from there.
fn files(folder: &Path) -> BTreeMap<String, String> {
    fn walk(at: &Path, from: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, from, out);
            } else if entry.metadata().is_ok_and(|m| m.len() < 256 * 1024)
                && let Ok(words) = std::fs::read_to_string(&path)
            {
                let name = path.strip_prefix(from).unwrap_or(&path).display().to_string().replace('\\', "/");
                out.insert(name, words);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(folder, folder, &mut out);
    out
}

/// The lines that differ between two readings of the files, six at most: what
/// a press that no call names wrote.
fn wrote(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, now) in after {
        let was = before.get(name).map(String::as_str).unwrap_or_default();
        if was == now {
            continue;
        }
        let had: BTreeSet<_> = was.lines().collect();
        let new = now.lines().filter(|line| !had.contains(line)).map(str::trim).take(6);
        out.extend(new.map(|line| format!("writes {name}: {}", line.chars().take(160).collect::<String>())));
    }
    out.extend(before.keys().filter(|name| !after.contains_key(*name)).map(|name| format!("removes {name}")));
    out.truncate(6);
    out
}

fn inside(rect: [f32; 4], [x, y]: [f32; 2]) -> bool {
    x >= rect[0] && x < rect[2] && y >= rect[1] && y < rect[3]
}

fn area(rect: [f32; 4]) -> f32 {
    (rect[2] - rect[0]) * (rect[3] - rect[1])
}

/// Where a press on `control` lands on it, and not on a smaller part over it.
fn point(control: &Control, all: &[Control]) -> [f32; 2] {
    let [x0, y0, x1, y1] = control.rect;
    let over: Vec<_> = all.iter().filter(|c| c.key != control.key && area(c.rect) < area(control.rect)).map(|c| c.rect).collect();
    let at = |fx: f32, fy: f32| [x0 + (x1 - x0) * fx, y0 + (y1 - y0) * fy];
    for fy in [0.5, 0.25, 0.75] {
        for fx in [0.5, 0.25, 0.75, 0.1, 0.9] {
            let p = at(fx, fy);
            if !over.iter().any(|rect| inside(*rect, p)) {
                return p;
            }
        }
    }
    at(0.5, 0.5)
}

impl<'p> Hand<'p> {
    fn on(page: &'p Page) -> Result<Self> {
        let room = Room::new(page.name);
        room.clear();
        alone(&room.0);
        let mut hand = Self {
            page,
            room,
            h: Some(Headless::blind(SIZE)?),
            app: Box::new(App::new()),
            idle: Idle::default(),
            screen: Vec::new(),
            clean: false,
            builds: 0,
            menus: Vec::new(),
            frames: Vec::new(),
        };
        hand.build()?;
        Ok(hand)
    }

    fn h(&mut self) -> &mut Headless {
        self.h.as_mut().expect("a window")
    }

    fn frame(&mut self) -> Result<()> {
        self.h.as_mut().expect("a window").frame(&mut self.app, 1.0 / 60.0)?;
        let mut sent = heard::so_far();
        // What is asked of the game without a method of its own.
        let asked = std::mem::take(&mut self.app.pairing.requests);
        if sent.is_empty() {
            sent.extend(asked.iter().map(|r| Sent { by: By::Game, name: String::new(), values: format!("{r:?}") }));
        }
        self.frames.push(sent);
        Ok(())
    }

    fn frames(&mut self, n: usize) -> Result<()> {
        for _ in 0..n {
            self.frame()?;
        }
        Ok(())
    }

    /// The page as it opens, whatever was done to it.
    fn build(&mut self) -> Result<()> {
        heard::stop();
        self.builds += 1;
        self.room.clear();
        self.app = Box::new((self.page.app)(&self.room.0));
        self.app.no_window = true;
        self.app.pairing.game_never = true;
        self.app.pairing.level_view.enabled = false;
        let h = self.h.as_mut().expect("a window");
        // SAFETY: between two frames of the one context. The page begins with
        // no list open, no field in hand and nothing scrolled.
        unsafe {
            if sys::igGetCurrentContext().as_ref().is_some_and(|ctx| ctx.OpenPopupStack.Size > 0) {
                sys::igClosePopupToLevel(0, false);
            }
            sys::igClearActiveID();
            if let Some(ctx) = sys::igGetCurrentContext().as_ref() {
                for i in 0..ctx.Windows.Size as usize {
                    if let Some(window) = (*ctx.Windows.Data.add(i)).as_mut() {
                        window.Scroll.x = 0.0;
                        window.Scroll.y = 0.0;
                    }
                }
            }
        }
        let mut studio = Headless::studio(h.studio.fonts());
        // The icons and pictures are the same ones.
        std::mem::swap(&mut studio.map_list, &mut h.studio.map_list);
        h.studio = studio;
        h.api = crate::api::Api::new();
        h.api.window = true;
        h.mouse = [-1.0e4, -1.0e4];
        h.ctx.io_mut().add_mouse_pos_event([-1.0e4, -1.0e4]);
        self.frames(3)?;
        self.page.go.run(&mut self.app).map_err(|why| anyhow!("{} does not open: {why}", self.page.name))?;
        self.settle()?;
        let _ = pointed::mute();
        self.frames.clear();
        heard::listen();
        let mut pictures = Vec::new();
        for _ in 0..4 {
            self.frame()?;
            pictures.push(picture());
        }
        self.idle = Idle::of(&std::mem::take(&mut self.frames), &pictures);
        self.screen.clone_from(&self.app.spark.screen);
        self.clean = true;
        Ok(())
    }

    /// Until the same parts are drawn a few frames running.
    fn settle(&mut self) -> Result<()> {
        let started = Instant::now();
        let (mut last, mut still) = (Vec::new(), 0);
        while still < 4 {
            self.frame()?;
            let now: Vec<_> = self.app.spark.screen.iter().map(|c| (c.id.clone(), c.off.clone(), c.rect.map(|v| v as i32))).collect();
            still = if now == last && self.app.loading().is_none() { still + 1 } else { 0 };
            last = now;
            if still == 0 {
                if started.elapsed() > Duration::from_secs(10) {
                    bail!("{} never settles", self.page.name);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    }

    /// The control as the last frame drew it, scrolled into sight.
    fn find(&mut self, id: &str) -> Result<Control> {
        let now = |hand: &Self| hand.app.spark.screen.iter().find(|c| c.id == id).cloned();
        let found = now(self).with_context(|| format!("{id} is not there when the page opens again"))?;
        if !found.hidden {
            return Ok(found);
        }
        pointed::bring_again(&found);
        self.frames(3)?;
        now(self).filter(|c| !c.hidden).with_context(|| format!("{id} cannot be scrolled into sight"))
    }

    fn button(&mut self, button: MouseButton, down: bool) -> Result<()> {
        self.h().button(button, down);
        self.frame()
    }

    fn point_at(&mut self, at: [f32; 2]) -> Result<()> {
        let h = self.h();
        h.mouse = at;
        h.ctx.io_mut().add_mouse_pos_event(at);
        self.frame()
    }

    /// What a hand does at `at`, and what came of it. The pointer rests there
    /// before and after, so that nothing it does alone counts.
    fn act(&mut self, at: [f32; 2], does: impl FnOnce(&mut Self) -> Result<()>) -> Result<Came> {
        self.point_at(at)?;
        self.frame()?;
        self.frames.clear();
        let mut pictures = Vec::new();
        for _ in 0..3 {
            self.frame()?;
            pictures.push(picture());
        }
        let resting = Idle::of(&std::mem::take(&mut self.frames), &pictures);
        let before = pictures.pop().unwrap_or_default();
        let lists = crate::probe::popups();
        let (kept, log) = (files(&self.room.0), self.app.log().len());
        does(self)?;
        self.point_at(at)?;
        self.frames(3)?;
        let frames = std::mem::take(&mut self.frames);
        // A page that opened a dialog reads it every frame from then on.
        let tail: BTreeSet<_> = frames.last().into_iter().flatten().filter(|s| s.by == By::Call).cloned().collect();
        let mut came = Came::default();
        for frame in &frames {
            let mut once = BTreeSet::new();
            for sent in frame {
                if self.idle.has(sent) || resting.has(sent) || tail.contains(sent) {
                    continue;
                }
                if !once.insert(sent) {
                    came.twice.push(sent.clone());
                } else if !came.sent.contains(sent) {
                    came.sent.push(sent.clone());
                }
            }
        }
        came.said = self.app.log().iter().skip(log).filter(|line| !line.debug).map(|line| format!("says {:?}", line.status.text())).collect();
        came.said.extend(wrote(&kept, &files(&self.room.0)));
        came.shows = changed(&before, &picture());
        came.shows.retain(|name| !self.idle.moving.contains(name) && !resting.moving.contains(name));
        // SAFETY: reads the one context's state between two frames.
        came.types = unsafe { (*sys::igGetIO_Nil()).WantTextInput };
        let open: Vec<_> = crate::probe::popups().into_iter().filter(|name| !lists.contains(name)).collect();
        came.opened = self.things(&open);
        self.clean &= came.nothing();
        Ok(came)
    }

    /// What can be pressed in `windows`, top to bottom.
    fn things(&self, windows: &[String]) -> Vec<Thing> {
        let scene = &self.h.as_ref().expect("a window").scene;
        let mut out: Vec<Thing> = Vec::new();
        for item in &scene.items {
            let held = windows.iter().any(|w| item.window == *w || item.window.starts_with(&format!("{w}/")));
            let thing = Thing { label: item.label.clone(), rect: item.rect };
            if held && item.label != item.window && !thing.words().is_empty() && area(item.rect) > 1.0
                && !out.iter().any(|t| t.rect == thing.rect)
            {
                out.push(thing);
            }
        }
        out.sort_by(|a, b| (a.rect[1], a.rect[0]).partial_cmp(&(b.rect[1], b.rect[0])).expect("finite"));
        out
    }

    /// The control, on the page as it opens, with its window in front.
    fn reach(&mut self, id: &str) -> Result<[f32; 2]> {
        if !self.clean {
            self.build()?;
        }
        let control = self.find(id)?;
        if let Some(name) = pointed::window_of(&control).and_then(|name| std::ffi::CString::new(name).ok()) {
            // Else a first press in a pane is seen to put the keyboard there.
            // SAFETY: between two frames of the one context.
            unsafe { sys::igFocusWindow(sys::igFindWindowByName(name.as_ptr()), 0) };
            self.frames(2)?;
        }
        Ok(point(&self.find(id)?, &self.app.spark.screen))
    }

    fn press(&mut self, id: &str, how: How) -> Result<Came> {
        let at = self.reach(id)?;
        let button = if how == How::Press { MouseButton::Left } else { MouseButton::Right };
        self.act(at, |hand| {
            hand.button(button, true)?;
            hand.button(button, false)
        })
    }

    /// [`TYPED`] over what the field had, and Enter.
    fn types(&mut self, id: &str) -> Result<Came> {
        let at = self.reach(id)?;
        self.act(at, |hand| {
            hand.button(MouseButton::Left, true)?;
            hand.button(MouseButton::Left, false)?;
            hand.frames(2)?;
            let command = if cfg!(target_os = "macos") { Key::ModSuper } else { Key::ModCtrl };
            for (key, down) in [(command, true), (Key::A, true), (Key::A, false), (command, false)] {
                hand.h().ctx.io_mut().add_key_event(key, down);
                hand.frame()?;
            }
            hand.h().type_text(TYPED);
            hand.frames(2)?;
            for down in [true, false] {
                hand.h().ctx.io_mut().add_key_event(Key::Enter, down);
                hand.frame()?;
            }
            Ok(())
        })
    }

    fn drags(&mut self, id: &str) -> Result<Came> {
        let at = self.reach(id)?;
        self.act(at, |hand| {
            hand.button(MouseButton::Left, true)?;
            for step in 1..=6 {
                hand.point_at([at[0] + 10.0 * step as f32, at[1]])?;
            }
            hand.button(MouseButton::Left, false)
        })
    }

    /// Opens the list again and picks `thing` from it.
    fn picks(&mut self, id: &str, how: How, thing: &Thing) -> Result<Option<Came>> {
        let opened = self.press(id, how)?.opened;
        let Some(again) = opened.iter().find(|t| t.label == thing.label) else { return Ok(None) };
        let [x0, y0, x1, y1] = again.rect;
        self.act([(x0 + x1) * 0.5, (y0 + y1) * 0.5], |hand| {
            hand.button(MouseButton::Left, true)?;
            hand.button(MouseButton::Left, false)
        })
        .map(Some)
    }

    /// Everything a hand can do with one control, and what is wrong with it.
    fn control(&mut self, control: &Control, row: &mut Row) -> Result<()> {
        let id = control.id.as_str();
        let press = self.press(id, How::Press)?;
        row.came("press", &press);
        if !control.off.is_empty() {
            if !press.sent.is_empty() || !press.said.is_empty() {
                row.fault("is off, and still sends");
            }
            if !press.shows.is_empty() || !press.opened.is_empty() {
                row.fault("is off, and still changes what is shown");
            }
            return Ok(());
        }
        let mut nothing = press.nothing();
        if press.types {
            let typed = self.types(id)?;
            row.came(&format!("type {TYPED}"), &typed);
        }
        if press.types || nothing {
            let drag = self.drags(id)?;
            // Text is picked out by a drag, which is no news of a field.
            if !drag.sent.is_empty() || !press.types {
                nothing &= drag.nothing();
                row.came("drag right", &drag);
            }
        }
        self.list(id, How::Press, &press.opened, row)?;
        let menu = self.press(id, How::Right)?;
        if menu.opened.is_empty() {
            if !menu.sent.is_empty() {
                row.came("right press", &menu);
            }
        } else {
            let names: Vec<_> = menu.opened.iter().map(|t| t.words().to_owned()).collect();
            nothing = false;
            if !self.menus.contains(&names) {
                self.menus.push(names);
                self.list(id, How::Right, &menu.opened, row)?;
            }
        }
        if nothing {
            row.fault("does nothing");
        }
        Ok(())
    }

    fn list(&mut self, id: &str, how: How, things: &[Thing], row: &mut Row) -> Result<()> {
        let of = if how == How::Press { "pick" } else { "right press, pick" };
        for thing in things.iter().take(PICKS) {
            if let Some(came) = self.picks(id, how, thing)? {
                row.came(&format!("{of} {:?}", thing.words()), &came);
            }
        }
        if things.len() > PICKS {
            let _ = writeln!(row.lines, "    and {} more to pick", things.len() - PICKS);
        }
        Ok(())
    }

    /// The window anew, after a panic in the middle of a frame.
    fn recover(&mut self) -> Result<()> {
        heard::stop();
        // SAFETY: the context is left where the panic did, and never used again.
        unsafe { sys::igSetCurrentContext(std::ptr::null_mut()) };
        std::mem::forget(self.h.take());
        self.h = Some(Headless::blind(SIZE)?);
        self.build()
    }
}

/// A control's part of the table.
struct Row {
    id: String,
    lines: String,
    faults: Vec<String>,
    room: PathBuf,
}

impl Row {
    fn new(control: &Control, room: &Path) -> Self {
        let mut lines = format!("{}\n", control.id);
        if !control.off.is_empty() {
            let _ = writeln!(lines, "    off: {}", control.off);
        }
        Self { id: control.id.clone(), lines, faults: Vec::new(), room: room.to_owned() }
    }

    fn fault(&mut self, why: &str) {
        self.faults.push(why.to_owned());
    }

    fn came(&mut self, did: &str, came: &Came) {
        if !came.twice.is_empty() {
            self.faults.push(format!("{did} sends twice: {}", came.twice[0]));
        }
        let mut said = Vec::new();
        // A drag sends the same call again with each step: the last one.
        for (i, sent) in came.sent.iter().enumerate() {
            let head = |s: &Sent| (s.by, s.name.clone(), s.values.split([' ', '(', '{']).next().unwrap_or_default().to_owned());
            if !came.sent.get(i + 1).is_some_and(|next| head(next) == head(sent)) {
                said.push(sent.to_string());
            }
        }
        if !came.opened.is_empty() {
            let names: Vec<_> = came.opened.iter().take(PICKS).map(Thing::words).collect();
            said.push(format!("opens {}{}", names.join(" | "), if came.opened.len() > PICKS { " | \u{2026}" } else { "" }));
        }
        if said.is_empty() {
            said.extend(came.said.iter().cloned());
        }
        if said.is_empty() && came.types {
            said.push("takes the keyboard".to_owned());
        }
        if said.is_empty() && !came.shows.is_empty() {
            said.push(format!("shows in {}", came.shows.iter().map(String::as_str).collect::<Vec<_>>().join(", ")));
        }
        if said.is_empty() {
            said.push("nothing".to_owned());
        }
        for said in said {
            let _ = writeln!(self.lines, "    {did} -> {}", tidy(&said, &self.room));
        }
    }
}

/// The page's own folder, and the machine's, without where they are.
fn tidy(words: &str, room: &Path) -> String {
    let room = room.display().to_string();
    words.replace(&format!("/private{room}"), "<room>").replace(&room, "<room>").replace('\n', " ")
}

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/headless/hits/tables")
}

/// The table of `page` is the one that is kept. `H2_UI_HITS=write` keeps this
/// one; otherwise it is printed whole, to be read and kept.
fn compare(page: &str, table: &str) -> Vec<String> {
    let kept = tables().join(format!("{page}.txt"));
    if std::env::var_os("H2_UI_HITS").is_some_and(|v| v == "write") {
        std::fs::create_dir_all(tables()).unwrap();
        std::fs::write(&kept, table).unwrap();
        return Vec::new();
    }
    let old = std::fs::read_to_string(&kept).unwrap_or_default().replace("\r\n", "\n");
    if old == table {
        return Vec::new();
    }
    println!("==== {page}.txt\n{table}==== end of {page}.txt");
    let (was, is): (BTreeSet<_>, BTreeSet<_>) = (old.lines().collect(), table.lines().collect());
    let mut out = vec![format!("the table of {page} is not the one kept ({}): H2_UI_HITS=write keeps it", kept.display())];
    out.extend(was.difference(&is).take(20).map(|line| format!("  - {line}")));
    out.extend(is.difference(&was).take(20).map(|line| format!("  + {line}")));
    out
}

/// Presses every control of `page` and looks at what came of it.
fn every_control_of(page: &Page) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    let ids = |page: &Page| -> BTreeSet<String> {
        let hand = Hand::on(page).unwrap_or_else(|why| panic!("{}: {why:#}", page.name));
        hand.screen.iter().map(|c| c.id.clone()).collect()
    };
    let shared = page.beside.map(|go| ids(&Page { go, beside: None, ..*page }));
    let mut hand = Hand::on(page).unwrap_or_else(|why| panic!("{}: {why:#}", page.name));
    let mine = |c: &Control| shared.as_ref().is_none_or(|ids| ids.contains(&c.id) == page.shared);
    let (mut table, mut faults) = (format!("{}\n\n", page.title), Vec::new());
    let mut alike = BTreeMap::<(String, String), usize>::new();
    let mut pressed = 0;
    for control in hand.screen.clone().iter().filter(|c| mine(c)) {
        // The kit's own name for a list's rows: what they do is the same.
        let seen = alike.entry((control.window.clone(), control.does.clone())).or_default();
        *seen += 1;
        if *seen > ALIKE && control.off.is_empty() && !control.does.is_empty() {
            continue;
        }
        pressed += 1;
        let mut row = Row::new(control, &hand.room.0);
        match catch_unwind(AssertUnwindSafe(|| hand.control(control, &mut row))) {
            Ok(Ok(())) => {}
            Ok(Err(why)) => {
                row.fault(&format!("{why:#}"));
                hand.clean = false;
            }
            Err(why) => {
                let words = why.downcast_ref::<String>().map(String::as_str).or_else(|| why.downcast_ref::<&str>().copied());
                row.fault(&format!("panics: {}", words.unwrap_or("with no words")));
                hand.recover().unwrap_or_else(|why| panic!("{}: after {} panicked: {why:#}\n{table}", page.name, row.id));
            }
        }
        table.push_str(&row.lines);
        faults.extend(row.faults.into_iter().map(|why| (row.id.clone(), tidy(&why, &hand.room.0))));
    }
    for ((window, does), n) in alike.iter().filter(|((_, does), n)| **n > ALIKE && !does.is_empty()) {
        let _ = writeln!(table, "{window}: {} more that say {does:?}", n - ALIKE);
    }
    faults.extend(pointed::mute().into_iter().collect::<BTreeSet<_>>().into_iter().map(|name| (name, "is off, and says no reason".to_owned())));
    eprintln!("{}: {pressed} controls, {} builds, {:.1} s", page.name, hand.builds, started.elapsed().as_secs_f32());
    heard::stop();
    assert!(pressed > 0, "{} drew nothing to press", page.name);
    let known = |id: &str| EXCEPT.iter().any(|(p, i, _)| *p == page.name && *i == id);
    let mut wrong: Vec<_> = faults.iter().filter(|(id, _)| !known(id)).map(|(id, why)| format!("{id} {why}")).collect();
    for (_, id, why) in EXCEPT.iter().filter(|(p, id, _)| *p == page.name && !faults.iter().any(|(i, _)| i == id)) {
        wrong.push(format!("{id} is right again: take it off EXCEPT ({why})"));
    }
    wrong.extend(compare(page.name, &table));
    assert!(wrong.is_empty(), "{}:\n{}", page.title, wrong.join("\n"));
}
