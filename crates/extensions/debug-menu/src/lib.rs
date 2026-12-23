//! Our in-game debug menu (docs/extensions/debug-menu/debug-menu.md). The retail game
//! has none; this one is ours, drawn by the host over the game. Its first
//! page, Cheats, is the debug build's own Cheats menu.
//!
//! * [`model`]: rows, sections and the navigation state machine. Every
//!   value comes from an agent call and every change is one, so the menu
//!   and `h2 agent` read and change the same registries.
//! * [`sources`]: the sections (Cheats, Player, World, Game, Time, View,
//!   Perf, Settings, Dev and their sub-pages), each over agent methods, and the
//!   status header.
//! * [`gate`]: the input side: the open chords, gestures, hold-repeat,
//!   and hiding pads from the game while the menu is open.
//! * [`layout`]: the lines the overlay draws.
//! * [`Shared`]: the menu behind a lock, for the input thread (the gate),
//!   the window (keys and drawing) and the agent connection ([`Rpc`]).

pub mod gate;
pub mod layout;
pub mod model;
pub mod sources;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use timeline::host_clock::Instant;

use serde_json::Value;

pub use gate::Gate;
pub use layout::{Line, Tone};
pub use model::{Action, Answer, Call, Device, Edit, Menu, Nav, OnOk, Row, Section, Setter, Toast};

/// Where the menu's calls go: the agent API, in process.
pub trait Rpc: Send {
    /// Sends call `id`.
    fn send(&mut self, id: u64, call: &Call);
    /// The answers that came since the last look.
    fn recv(&mut self) -> Vec<(u64, Result<Value, String>)>;
}

/// The window's keys for the menu (docs/extensions/debug-menu/debug-menu.md "Keyboard").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Opens and closes it (Backquote).
    Toggle,
    Nav(Nav),
    /// A printable key: a letter of the search (`f` stars a row and `/`
    /// starts the search, until it has started).
    Char(char),
    /// Space: selects, or is a letter of the search once it has started.
    Space,
    /// Backspace: erases a letter of the search, or goes back.
    Erase,
}

impl Key {
    /// A key held down repeats (the others act once per press).
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Key::Nav(Nav::Up | Nav::Down | Nav::Left | Nav::Right | Nav::PageUp | Nav::PageDown)
                | Key::Erase
        )
    }
}

/// What [`Shared`] guards.
pub struct Inner {
    pub menu: Menu,
    rpc: Option<Box<dyn Rpc>>,
    epoch: Instant,
    /// The menu's generation when the window last drew it.
    drawn: Option<u64>,
    /// What the gate saw at its last filter ([`Shared::gate_report`]).
    gate: gate::GateReport,
}

impl Inner {
    /// Answers in, stale pages listed, calls out. With no agent connected
    /// every call fails at once, saying so.
    pub fn pump(&mut self, now: Duration) {
        if let Some(rpc) = &mut self.rpc {
            for (id, r) in rpc.recv() {
                self.menu.answer(id, r, now);
            }
        }
        self.menu.tick(now);
        for (id, call) in self.menu.take_outbox() {
            match &mut self.rpc {
                Some(rpc) => rpc.send(id, &call),
                None => self.menu.answer(
                    id,
                    Err("no agent in this game (the menu needs its host methods)".into()),
                    now,
                ),
            }
        }
    }
}

/// The menu shared between threads. Cloning shares it.
#[derive(Clone)]
pub struct Shared(Arc<Mutex<Inner>>);

impl Default for Shared {
    fn default() -> Self {
        let mut menu = Menu::default();
        menu.set_header(crate::sources::header());
        Self::new(menu)
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("open", &self.is_open())
            .finish()
    }
}

impl Shared {
    pub fn new(menu: Menu) -> Self {
        Shared(Arc::new(Mutex::new(Inner {
            menu,
            rpc: None,
            epoch: Instant::now(),
            drawn: None,
            gate: gate::GateReport::default(),
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Time since it was made: the menu's clock.
    pub fn now(&self) -> Duration {
        self.lock().epoch.elapsed()
    }

    /// Connects the agent; until then calls fail at once.
    pub fn connect(&self, rpc: Box<dyn Rpc>) {
        self.lock().rpc = Some(rpc);
    }

    pub fn is_open(&self) -> bool {
        self.lock().menu.is_open()
    }

    /// The gate for the input manager.
    pub fn gate(&self) -> Gate {
        Gate::new(self.clone())
    }

    /// Whether the menu is open, and each pad's state in the gate as of
    /// its last filter (`h2 agent hostpads`).
    pub fn gate_report(&self) -> (bool, gate::GateReport) {
        let g = self.lock();
        (g.menu.is_open(), g.gate.clone())
    }

    /// A key from the window; true when the menu took it (so the game
    /// must not get it).
    pub fn key(&self, k: Key) -> bool {
        let mut g = self.lock();
        let now = g.epoch.elapsed();
        g.menu.set_device(Device::Keyboard);
        match k {
            Key::Toggle => g.menu.toggle(now),
            _ if !g.menu.is_open() => return false,
            Key::Nav(n) => g.menu.nav(n, now),
            Key::Char(c) => g.menu.type_char(c, now),
            Key::Space if g.menu.typing() => g.menu.type_char(' ', now),
            Key::Space => g.menu.nav(Nav::Select, now),
            Key::Erase => g.menu.erase(now),
        }
        g.pump(now);
        true
    }

    /// Adds a section to the first page ([`Menu::add_section`]).
    pub fn add_section(&self, s: Section) {
        self.lock().menu.add_section(s);
    }

    /// The overlay's lines while open; while closed, the last result's
    /// toast for its few seconds, else `None`. Pumps the agent connection
    /// first, so answers show without input.
    pub fn lines(&self) -> Option<Vec<Line>> {
        self.lines_with(&[])
    }

    /// [`lines`](Shared::lines), with the window's own `notices` inside
    /// the open menu ([`layout::lines_with`]). While closed they are not
    /// added: the window draws them itself.
    pub fn lines_with(&self, notices: &[Line]) -> Option<Vec<Line>> {
        let mut g = self.lock();
        let now = g.epoch.elapsed();
        g.pump(now);
        let open = g.menu.is_open();
        g.drawn = Some(g.menu.generation());
        if open {
            return Some(layout::lines_with(&g.menu, notices));
        }
        let toast = layout::toast_lines(&g.menu);
        (!toast.is_empty()).then_some(toast)
    }

    /// Whether the window should draw again: what it shows changed since
    /// [`lines`](Shared::lines), or calls are out and the menu is open.
    pub fn needs_redraw(&self) -> bool {
        let mut g = self.lock();
        let now = g.epoch.elapsed();
        g.pump(now);
        g.drawn != Some(g.menu.generation()) || (g.menu.is_open() && g.menu.waiting())
    }
}

#[cfg(test)]
mod tests;
