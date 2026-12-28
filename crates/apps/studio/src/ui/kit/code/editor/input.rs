use std::cell::RefCell;

use code_edit::{Buffer, Language, Motion, Selection};
use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui, sys};

use super::{Command, Editor, Response, paint};
use crate::app::rules_edit::Choice;
use crate::ui::{interact, kit};

#[derive(Clone, Copy)]
pub(super) struct Modifiers {
    pub command: bool,
    word: bool,
    mac: bool,
    alt: bool,
    shift: bool,
    ctrl: bool,
}

impl Modifiers {
    pub fn read(ui: &Ui) -> Self {
        let io = ui.io();
        let mac = io.config_macosx_behaviors();
        Self {
            command: if mac { io.key_super() } else { io.key_ctrl() },
            word: if mac { io.key_alt() } else { io.key_ctrl() },
            alt: io.key_alt(),
            shift: io.key_shift(),
            ctrl: io.key_ctrl(),
            mac,
        }
    }
}

pub(super) struct Keys<'a> {
    ui: &'a Ui,
    modifiers: Modifiers,
    menu: Option<Command>,
}

impl<'a> Keys<'a> {
    pub fn new(ui: &'a Ui, modifiers: Modifiers, menu: Option<Command>) -> Self {
        Self { ui, modifiers, menu }
    }

    fn key(&self, key: Key) -> bool {
        self.ui.is_key_pressed_with_repeat(key, false)
    }

    fn repeat(&self, key: Key) -> bool {
        self.ui.is_key_pressed_with_repeat(key, true)
    }

    fn command(&self) -> Option<Command> {
        let m = self.modifiers;
        self.menu.or_else(|| {
            if !m.command || m.alt {
                return None;
            }
            if self.key(Key::Z) {
                Some(if m.shift { Command::Redo } else { Command::Undo })
            } else if self.key(Key::Y) {
                Some(Command::Redo)
            } else if self.key(Key::A) {
                Some(Command::SelectAll)
            } else if self.key(Key::F) || self.key(Key::H) {
                Some(Command::Find)
            } else if self.key(Key::X) {
                Some(Command::Cut)
            } else if self.key(Key::C) {
                Some(Command::Copy)
            } else if self.key(Key::V) {
                Some(Command::Paste)
            } else {
                None
            }
        })
    }

    fn direction(&self) -> Option<Motion> {
        let m = self.modifiers;
        if self.repeat(Key::LeftArrow) {
            Some(if m.mac && m.command { Motion::LineStart } else if m.word { Motion::WordLeft } else { Motion::Left })
        } else if self.repeat(Key::RightArrow) {
            Some(if m.mac && m.command { Motion::LineEnd } else if m.word { Motion::WordRight } else { Motion::Right })
        } else if self.repeat(Key::UpArrow) {
            Some(if m.mac && m.command { Motion::Start } else { Motion::Up })
        } else if self.repeat(Key::DownArrow) {
            Some(if m.mac && m.command { Motion::End } else { Motion::Down })
        } else if self.repeat(Key::Home) {
            Some(if m.command { Motion::Start } else { Motion::LineStart })
        } else if self.repeat(Key::End) {
            Some(if m.command { Motion::End } else { Motion::LineEnd })
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Drag {
    Text(usize),
    Column { row: usize, column: usize },
    Overview,
}

impl Editor {
    pub(super) fn mouse(
        &mut self,
        ui: &Ui,
        geometry: &paint::Geometry,
        hovered: bool,
        clicked: bool,
        mouse: [f32; 2],
        modifiers: Modifiers,
        response: &mut Response,
    ) {
        let io = ui.io();
        if hovered {
            if modifiers.shift {
                self.scroll[0] -= io.mouse_wheel() * geometry.cell * 8.0;
            } else {
                self.scroll[1] -= io.mouse_wheel() * geometry.lh * 3.0;
            }
            self.scroll[0] -= io.mouse_wheel_h() * geometry.cell * 8.0;
            self.clamp_scroll(geometry);
            if geometry.over_source(mouse) {
                ui.set_mouse_cursor(Some(MouseCursor::TextInput));
            }
        }
        let mut geometry = *geometry;
        geometry.scroll = self.scroll;

        if clicked {
            self.completions.clear();
            self.choice = 0;
            if mouse[0] >= geometry.end {
                self.drag = Some(Drag::Overview);
            } else if let Some(line) = geometry.line_at(&self.layout, mouse[1]) {
                let at = geometry.byte(&self.layout, &self.buffer, mouse);
                if self.stops && geometry.over_stop(mouse) {
                    // The paint takes the press, where the stop is drawn.
                } else if geometry.over_fold(mouse) && self.buffer.is_foldable(line) {
                    self.buffer.toggle_fold(line);
                    self.layout.invalidate();
                } else if modifiers.command && geometry.over_source(mouse) {
                    let symbol = geometry.symbol_byte(&self.layout, &self.buffer, mouse);
                    response.definition = Some(symbol);
                    self.buffer.jump(symbol);
                } else if geometry.on_source_row(&self.layout, mouse[1]) {
                    let clicks = ui.get_mouse_clicked_count(MouseButton::Left);
                    let range = if clicks >= 3 || mouse[0] < geometry.code {
                        let start = self.buffer.line_start(line);
                        let end = if line + 1 == self.buffer.line_count() {
                            self.buffer.text().len()
                        } else {
                            self.buffer.line_start(line + 1)
                        };
                        Some(start..end)
                    } else if clicks == 2 {
                        Some(self.buffer.word_at(at))
                    } else {
                        None
                    };
                    let anchor = range.as_ref().map_or_else(
                        || if modifiers.shift { self.buffer.primary().anchor } else { at },
                        |r| r.start,
                    );
                    let head = range.as_ref().map_or(at, |r| r.end);
                    self.buffer.set_cursors(vec![Selection { anchor, head }]);
                    self.drag = if modifiers.alt {
                        Some(Drag::Column { row: line, column: geometry.mouse_column(mouse[0]) })
                    } else {
                        Some(Drag::Text(anchor))
                    };
                }
            }
        }

        if !ui.is_mouse_down(MouseButton::Left) {
            self.drag = None;
            return;
        }
        if matches!(self.drag, Some(Drag::Overview)) {
            let percent = ((mouse[1] - geometry.min[1]) / geometry.height()).clamp(0.0, 1.0);
            self.scroll[1] = self.layout.max_scroll(&geometry) * percent;
            return;
        }
        let Some(drag) = self.drag.filter(|_| ui.is_mouse_dragging(MouseButton::Left)) else { return };
        let dt = io.delta_time().min(0.1);
        let edge = |value: f32, from: f32, to: f32| (value - value.clamp(from, to)).clamp(-300.0, 300.0);
        let visible = geometry.height();
        self.scroll[1] += edge(mouse[1], geometry.min[1], geometry.min[1] + visible) * dt * 10.0;
        self.scroll[0] += edge(mouse[0], geometry.code, geometry.end) * dt * 10.0;
        self.clamp_scroll(&geometry);
        geometry.scroll = self.scroll;
        let head = geometry.byte(&self.layout, &self.buffer, mouse);
        match drag {
            Drag::Text(anchor) => self.buffer.set_cursors(vec![Selection { anchor, head }]),
            Drag::Column { row, column } => {
                let line = self.buffer.line_of(head);
                let current = geometry.mouse_column(mouse[0]);
                let lo = row.min(line);
                let hi = row.max(line);
                let lines = self.buffer.visible_lines();
                let start = lines.partition_point(|&line| line < lo);
                let end = lines.partition_point(|&line| line <= hi);
                let selection = |&line: &usize| Selection {
                    anchor: paint::byte_at_column(&self.buffer, line, column),
                    head: paint::byte_at_column(&self.buffer, line, current),
                };
                let mut cursors: Vec<_> = lines[start..end].iter().map(selection).collect();
                if line >= row {
                    cursors.rotate_right(1);
                }
                self.buffer.set_cursors(cursors);
            }
            Drag::Overview => {}
        }
        crate::perf::keep_drawing("editor drag");
    }

    pub(super) fn keys(
        &mut self,
        ui: &Ui,
        keys: &mut Keys<'_>,
        language: &dyn Language,
        fixes: &[Choice],
        page: usize,
        response: &mut Response,
    ) -> bool {
        let m = keys.modifiers;
        let enter = keys.key(Key::Enter) || keys.key(Key::KeypadEnter);
        let visible = if fixes.is_empty() { self.visible_completions() } else { Vec::new() };
        let count = if fixes.is_empty() { visible.len() } else { fixes.len() };
        if keys.key(Key::Escape) {
            if self.search.open {
                self.search.open = false;
            } else if count > 0 {
                response.close_fixes = !fixes.is_empty();
                self.completions.clear();
            } else if self.buffer.cursors().len() > 1 {
                self.buffer.jump(self.buffer.primary().head);
            } else {
                self.keyboard = false;
                super::focus::leave_text();
            }
            return false;
        }
        if m.command && enter {
            response.check = true;
            return false;
        }
        if count > 0 {
            self.choice = self.choice.min(count - 1);
            if keys.repeat(Key::UpArrow) {
                self.choice = (self.choice + count - 1) % count;
                self.follow_choice = true;
                return false;
            }
            if keys.repeat(Key::DownArrow) {
                self.choice = (self.choice + 1) % count;
                self.follow_choice = true;
                return false;
            }
            if enter || keys.key(Key::Tab) {
                let which = if fixes.is_empty() { visible[self.choice] } else { self.choice };
                self.accept(which, fixes, response);
                return true;
            }
        }
        if let Some(command) = keys.command() {
            self.completions.clear();
            response.close_fixes = !fixes.is_empty();
            return self.command(ui, command, keys.key(Key::H) || m.alt);
        }
        if self.search.open && keys.key(Key::F3) {
            return self.search.next(&mut self.buffer, m.shift);
        }
        if m.ctrl && !m.alt && keys.key(Key::Space) {
            let open = self.completions.is_empty();
            self.complete(language, None, open);
            if !open {
                self.completions.clear();
            }
            discard_characters(ui);
            return false;
        }
        if m.command && keys.key(Key::Period) {
            self.completions.clear();
            self.choice = 0;
            self.follow_choice = true;
            response.fixes = true;
            discard_characters(ui);
            return false;
        }
        if kit::rename::pressed(ui) {
            response.rename = true;
            return false;
        }
        if self.stops && keys.key(Key::F9) {
            response.stop = Some(self.buffer.line_of(self.buffer.primary().head));
            return false;
        }
        if keys.key(Key::F12) {
            response.definition = Some(self.buffer.primary().head);
            return false;
        }
        if m.shift && m.alt && !m.command && keys.key(Key::F) {
            response.format = true;
            discard_characters(ui);
            return false;
        }
        let before = self.buffer.revision();
        let caret = self.buffer.primary().head;
        if m.command && keys.key(Key::D) {
            self.buffer.select_next();
        } else if m.command && keys.key(Key::Slash) {
            self.buffer.comment(language.line_comment());
        } else if m.command && m.shift && keys.key(Key::K) {
            self.buffer.delete_lines();
        } else if m.command && (m.alt || m.shift) && (keys.key(Key::LeftBracket) || keys.key(Key::RightBracket)) {
            let line = self.buffer.line_of(caret);
            let close = keys.key(Key::LeftBracket);
            if self.buffer.is_foldable(line) && close != self.buffer.is_folded(line) {
                self.buffer.toggle_fold(line);
                self.layout.invalidate();
            }
        } else if m.alt && !m.command && m.shift && keys.repeat(Key::DownArrow) {
            self.buffer.duplicate_lines();
        } else if m.alt && !m.command && !m.shift && (keys.repeat(Key::UpArrow) || keys.repeat(Key::DownArrow)) {
            self.buffer.move_lines(keys.repeat(Key::UpArrow));
        } else if keys.repeat(Key::PageUp) || keys.repeat(Key::PageDown) {
            let motion = if keys.repeat(Key::PageUp) { Motion::Up } else { Motion::Down };
            for _ in 0..page {
                self.buffer.move_cursors(motion, m.shift);
            }
        } else if let Some(motion) = keys.direction() {
            self.buffer.move_cursors(motion, m.shift);
        } else if keys.repeat(Key::Backspace) || keys.repeat(Key::Delete) {
            self.buffer.delete(keys.repeat(Key::Backspace), m.word);
            self.complete(language, None, false);
        } else if enter && !m.command && !m.ctrl {
            self.buffer.newline(language.pairs());
            self.completions.clear();
        } else if keys.key(Key::Tab) && !m.command && !m.ctrl {
            self.buffer.indent(m.shift);
        } else if (!m.command && !m.ctrl) || (!m.mac && m.ctrl && m.alt) {
            let words = take_characters(ui);
            if words.is_empty() {
                return false;
            }
            self.buffer.type_text(&words, language.pairs(), (ui.time() * 1000.0) as u64);
            self.complete(language, words.chars().last(), false);
            response.close_fixes = !fixes.is_empty();
            return true;
        }

        if self.buffer.revision() != before || self.buffer.primary().head != caret {
            response.close_fixes = !fixes.is_empty();
            true
        } else {
            false
        }
    }

    pub(super) fn complete(&mut self, language: &dyn Language, typed: Option<char>, manual: bool) {
        let open = !self.completions.is_empty();
        if !open {
            self.completion_filter = None;
        }
        self.completion_manual = manual || (open && self.completion_manual);
        self.completions = language.completion_menu(self.buffer.text(), self.buffer.primary().head, typed, self.completion_manual, open);
        self.choice = 0;
        self.follow_choice = true;
    }

    pub(super) fn context_menu(
        &mut self,
        ui: &Ui,
        language: &dyn Language,
        over: bool,
        at: [f32; 2],
        response: &mut Response,
    ) {
        use kit::menu::{self, MenuRow};
        use kit::tips::Bound;
        const ID: &str = "##source-actions";
        if over && ui.is_mouse_clicked(MouseButton::Right) {
            menu::open_here(ui, ID);
        } else if self.keyboard && (ui.is_key_pressed(Key::Menu) || (ui.io().key_shift() && ui.is_key_pressed(Key::F10))) {
            menu::open_at(ui, ID, Some(kit::popup_anchor::Rect { min: at, max: at }));
        }
        let Some(_popup) = menu::here(ui, ID) else { return };
        let selected = self.buffer.cursors().iter().any(|cursor| !cursor.is_empty());
        let no_selection = (!selected).then_some("Select some source text first");
        let line = self.buffer.line_of(self.buffer.primary().head);
        for (command, label, key, why) in [
            (Command::Undo, "Undo", "Cmd+Z", (!self.buffer.can_undo() && !self.buffer.owner_steps(true)).then_some("No source edits to undo")),
            (Command::Redo, "Redo", "Shift+Cmd+Z", (!self.buffer.can_redo() && !self.buffer.owner_steps(false)).then_some("No source edits to redo")),
            (Command::Cut, "Cut", "Cmd+X", no_selection),
            (Command::Copy, "Copy", "Cmd+C", no_selection),
            (Command::Paste, "Paste", "Cmd+V", None),
            (Command::SelectAll, "Select All", "Cmd+A", None),
            (Command::Find, "Find and replace…", "Cmd+F", None),
        ] {
            if MenuRow::new(label, label).key(Bound::Own(key)).off(why).show(ui) {
                self.command(ui, command, command == Command::Find);
                self.focus_next = command != Command::Find;
                return;
            }
        }
        menu::rule(ui);
        let mut used = false;
        let mut row = |label: &'static str, does, key, why| {
            let hit = MenuRow::new(label, label).does(does).key(Bound::Own(key)).off(why).show(ui);
            used |= hit;
            hit
        };
        let fold = if self.buffer.is_folded(line) { "Expand block" } else { "Collapse block" };
        if row(fold, "Show or hide the body of this block", "Cmd+Option+[", (!self.buffer.is_foldable(line)).then_some("There is no foldable block here")) {
            self.buffer.toggle_fold(line);
            self.layout.invalidate();
        }
        if row("Toggle comment", "Comment or uncomment the selected lines", "Cmd+/", language.line_comment().is_empty().then_some("This source has no line comment marker")) {
            self.buffer.comment(language.line_comment());
        }
        if row("Duplicate line", "Copy the selected lines below themselves", "Shift+Option+Down", None) {
            self.buffer.duplicate_lines();
        }
        if row("Move lines up", "Move the selected lines up", "Option+Up", (line == 0).then_some("This is the first line")) {
            self.buffer.move_lines(true);
        }
        if row("Move lines down", "Move the selected lines down", "Option+Down", (line + 1 >= self.buffer.line_count()).then_some("This is the last line")) {
            self.buffer.move_lines(false);
        }
        if row("Delete line", "Delete the selected lines", "Shift+Cmd+K", self.buffer.text().is_empty().then_some("The source is empty")) {
            self.buffer.delete_lines();
        }
        if row("Select next occurrence", "Add the next occurrence to the selection", "Cmd+D", None) {
            self.buffer.select_next();
        }
        if row("Complete", "Show completions at the cursor", "Ctrl+Space", None) {
            self.complete(language, None, true);
        }
        if row("Format", "Lay out the source in its standard form", "Shift+Option+F", None) {
            response.format = true;
        }
        if row("Go to definition", "Go where this name is declared", "F12", None) {
            response.definition = Some(self.buffer.primary().head);
        }
        self.focus_next |= used;
    }

    pub(super) fn command(&mut self, ui: &Ui, command: Command, replace: bool) -> bool {
        match command {
            Command::Undo | Command::Redo => {
                let undo = command == Command::Undo;
                if self.buffer.owner_steps(undo) {
                    self.beyond = Some(undo);
                } else if undo {
                    self.buffer.undo();
                } else {
                    self.buffer.redo();
                }
            }
            Command::Find => {
                if self.finder {
                    self.asked = Some(replace);
                } else {
                    self.search.begin(&self.buffer, replace);
                }
                return false;
            }
            Command::SelectAll => {
                self.buffer.set_cursors(vec![Selection { anchor: 0, head: self.buffer.text().len() }]);
                return false;
            }
            Command::Paste => {
                if let Some(mut text) = interact::system_text(ui) {
                    // Host clipboard text uses CRLF on Windows.
                    if text.contains('\r') {
                        text = text.replace("\r\n", "\n").replace('\r', "\n");
                    }
                    text.retain(|ch| ch != '\0');
                    self.buffer.insert(&text);
                }
            }
            Command::Copy | Command::Cut => {
                let mut ranges: Vec<_> = self.buffer.cursors().iter().map(|cursor| cursor.range())
                    .filter(|range| !range.is_empty()).collect();
                ranges.sort_by_key(|range| range.start);
                if ranges.is_empty() {
                    return false;
                }
                let text = ranges.iter().map(|range| &self.buffer.text()[range.clone()]).collect::<Vec<_>>().join("\n");
                interact::set_system_text(ui, &text);
                if command == Command::Cut {
                    self.buffer.insert("");
                }
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
struct Owner {
    context: usize,
    frame: usize,
    id: u32,
    undo: bool,
    redo: bool,
    selection: bool,
}

#[derive(Default)]
struct EditMenu {
    owner: Option<Owner>,
    commands: Vec<(usize, usize, u32, Command)>,
}

thread_local! {
    static MENU: RefCell<EditMenu> = RefCell::default();
}

pub(crate) struct MenuEdit {
    pub off: Option<&'static str>,
}

fn current_owner() -> Option<Owner> {
    // SAFETY: this reads the current context on its own UI thread.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        let g = ctx.as_ref()?;
        MENU.with_borrow(|menu| {
            let owner = menu.owner?;
            if owner.context != ctx as usize {
                return None;
            }
            let fresh = (g.FrameCount as usize).saturating_sub(owner.frame) <= 1;
            let source = g.NavId == owner.id && (g.ActiveId == 0 || g.ActiveId == owner.id);
            (fresh && (source || menu_has_focus(g))).then_some(owner)
        })
    }
}

fn menu_has_focus(context: &sys::ImGuiContext) -> bool {
    // SAFETY: the live context owns its navigation window.
    let child_menu = unsafe { context.NavWindow.as_ref() }
        .is_some_and(|window| window.Flags & sys::ImGuiWindowFlags_ChildMenu != 0);
    child_menu && (context.ActiveId == 0 || context.ActiveId != context.InputTextState.ID)
}

pub(crate) fn end_frame(ui: &Ui) {
    // Carry the owner while a menu is open. An owner that disappears with a
    // tab change, or yields to a different field, expires after this frame.
    let frame = ui.frame_count();
    let live = current_owner().filter(|owner| {
        // SAFETY: current_owner verified the current context on this thread.
        let context = unsafe { &*sys::igGetCurrentContext() };
        menu_has_focus(context) || (owner.frame == frame && context.ActiveId == owner.id)
    });
    MENU.with_borrow_mut(|menu| {
        menu.owner = live.map(|owner| Owner { frame, ..owner });
        menu.commands.retain(|&(_, queued, _, _)| frame.saturating_sub(queued) <= 1);
    });
}

pub(crate) fn text_owner() -> bool {
    current_owner().is_some_and(|owner| {
        // SAFETY: current_owner found a live context on this thread.
        unsafe { (*sys::igGetCurrentContext()).ActiveId == owner.id }
    })
}

pub(crate) fn menu_edit(command: Command, run: bool) -> Option<MenuEdit> {
    let owner = current_owner()?;
    let off = match command {
        Command::Undo if !owner.undo => Some("No source edits to undo"),
        Command::Redo if !owner.redo => Some("No source edits to redo"),
        Command::Copy | Command::Cut if !owner.selection => Some("Select some source text first"),
        _ => None,
    };
    if run && off.is_none() {
        // SAFETY: current_owner verified this context belongs to the canvas.
        let frame = unsafe { (*sys::igGetCurrentContext()).FrameCount as usize };
        MENU.with_borrow_mut(|menu| menu.commands.push((owner.context, frame, owner.id, command)));
        crate::perf::keep_drawing("editor menu");
    }
    Some(MenuEdit { off })
}

pub(super) fn register(ui: &Ui, id: u32, buffer: &Buffer) {
    // SAFETY: the source canvas belongs to this UI thread's context.
    let context = unsafe { sys::igGetCurrentContext() } as usize;
    MENU.with_borrow_mut(|menu| {
        menu.owner = Some(Owner {
            context,
            frame: ui.frame_count(),
            id,
            undo: buffer.can_undo() || buffer.owner_steps(true),
            redo: buffer.can_redo() || buffer.owner_steps(false),
            selection: buffer.cursors().iter().any(|cursor| cursor.anchor != cursor.head),
        });
    });
}

pub(super) fn take_menu(id: u32) -> Option<Command> {
    // SAFETY: the source canvas belongs to this UI thread's context.
    let context = unsafe { sys::igGetCurrentContext() } as usize;
    MENU.with_borrow_mut(|menu| {
        let index = menu.commands.iter().position(|&(ctx, _, who, _)| ctx == context && who == id)?;
        Some(menu.commands.remove(index).3)
    })
}

pub(super) fn focus(id: u32) {
    // SAFETY: only called in the source canvas's current window.
    unsafe {
        let window = sys::igGetCurrentWindow();
        sys::igFocusWindow(window, sys::ImGuiFocusRequestFlags_UnlessBelowModal);
        let context = sys::igGetCurrentContext();
        if (*context).NavWindow != window {
            return;
        }
        if (*context).ActiveId != id {
            sys::igClearActiveID();
        }
        sys::igSetFocusID(id, window);
    }
}

pub(super) fn another_item_active(id: u32) -> bool {
    // SAFETY: reads the current ImGui context while drawing its canvas.
    unsafe {
        let active = (*sys::igGetCurrentContext()).ActiveId;
        active != 0 && active != id
    }
}

pub(super) fn claim(id: u32, allow_overlap: bool) {
    // SAFETY: the canvas is the focused item in the context's current window.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if (*ctx).ActiveId != id {
            sys::igSetActiveID(id, sys::igGetCurrentWindow());
        }
        (*ctx).ActiveIdAllowOverlap = allow_overlap;
        sys::igSetActiveIdUsingAllKeyboardKeys();
        (*ctx).WantTextInputNextFrame = 1;
    }
}

pub(super) fn ime(at: [f32; 2], line_height: f32) {
    // SAFETY: this is the same context-local platform IME request used by
    // InputText. The backend moves its candidate window to the given caret.
    unsafe {
        let ctx = &mut *sys::igGetCurrentContext();
        let viewport = sys::igGetWindowViewport();
        if let Some(viewport) = viewport.as_ref() {
            ctx.PlatformImeData = sys::ImGuiPlatformImeData {
                WantVisible: true,
                WantTextInput: true,
                InputPos: sys::ImVec2 { x: at[0], y: at[1] - line_height },
                InputLineHeight: line_height,
                ViewportId: viewport.ID,
            };
        }
    }
}

fn discard_characters(ui: &Ui) {
    let _ = take_characters(ui);
}

fn take_characters(ui: &Ui) -> String {
    ui.with_bound_context(|| {
        // SAFETY: the focused canvas consumes ImGui's committed character
        // queue on the UI thread, exactly once, including platform IME input.
        unsafe {
            let input = &mut (*sys::igGetIO_Nil()).InputQueueCharacters;
            if input.Size <= 0 {
                return String::new();
            }
            let words = std::slice::from_raw_parts(input.Data, input.Size as usize)
                .iter().filter_map(|&ch| char::from_u32(u32::from(ch)))
                .filter(|&ch| !ch.is_control()).collect();
            input.Size = 0;
            words
        }
    })
}
