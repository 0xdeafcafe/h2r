//! Cursor pictures, the headset pointer and button prompts share a package
//! and one undo history. Only the active view's inspector is in the pane.
mod buttons;
mod inspector;
mod list;
mod preview;

use crate::app::App;
use crate::app::controls::{View, glyphs};
use crate::app::map_pack::Picture;
use crate::app::shell::{LinkPage, Page};
use crate::ui::interact;
use crate::ui::kit::card::Shown;
use crate::ui::kit::control_canvas::{self as canvas, Edit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::{bar, button, feedback, tabs};
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, Status};
use content::controls::CursorSet;
use dear_imgui_rs::{Key, MouseButton, Ui};
use std::collections::BTreeMap;
use std::sync::Arc;

const LEFT: &str = "controls-sets";
const RIGHT: &str = "controls-properties";
const COPY: &str = "Choose New set to make an editable copy first.";

#[derive(Default)]
pub(crate) struct Controls {
    preview: preview::Preview,
    buttons: buttons::Buttons,
    list: list::List,
    inspector: inspector::Inspector,
    frame: Option<usize>,
    art: BTreeMap<(usize, bool), (Vec<u8>, Arc<Picture>)>,
    last_cursor: View,
}

fn bare(ui: &Ui) -> bool {
    let io = ui.io();
    super::model::free(ui) && !io.key_super() && !io.key_ctrl() && !io.key_alt() && !ui.is_any_item_active()
}

fn place(set: &mut CursorSet, pressed: bool, hot: [u32; 2]) {
    if set.same {
        set.hot = [hot; 2];
    } else {
        set.hot[usize::from(pressed)] = hot;
    }
}

impl Controls {
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        if self.frame.replace(cx.ui.frame_count()) == Some(cx.ui.frame_count()) {
            return;
        }
        let app = &mut *cx.app;
        if let Err(why) = app.controls_open(app.controls.view) {
            app.controls.error = Some(why);
        }
        if cx.ui.is_key_pressed_with_repeat(Key::Escape, false) {
            app.controls_cancel();
            if app.controls.ready() {
                app.controls.error = None;
            }
        }
        app.controls_poll();
        app.controls.hover = None;
        app.controls.over_picture = false;
        if !cx.ui.is_mouse_down(MouseButton::Left) && !cx.ui.is_any_item_active() {
            app.controls.settle();
        }
        if app.controls.view != View::Buttons {
            self.last_cursor = app.controls.view;
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.focused || !bare(ui) || !cx.app.controls.ready() || cx.app.controls.listening {
            return;
        }
        let hit = |k| ui.is_key_pressed_with_repeat(k, false);
        let app = &mut *cx.app;
        for (key, view) in [(Key::Key1, View::Screen), (Key::Key2, View::Headset), (Key::Key3, View::Buttons)] {
            if hit(key) {
                app.controls.error = app.controls_open(view).err();
            }
        }
        if hit(Key::N) {
            self.list.start(app, true, false);
            cx.show_pane(LEFT);
            return;
        }
        if hit(Key::F2) {
            self.list.start(app, false, false);
            cx.show_pane(LEFT);
            return;
        }
        if hit(Key::Delete) {
            app.controls.error = app.controls_delete().err();
        }
        match app.controls.view {
            View::Headset if hit(Key::B) => app.controls.both ^= true,
            View::Buttons if hit(Key::C) => app.controls.compare ^= true,
            View::Buttons if hit(Key::P) => {
                if app.controls.stock() {
                    app.controls.error = Some(COPY.into());
                } else {
                    app.controls_listen();
                }
            }
            _ => {}
        }
    }

    fn texture(&mut self, cx: &mut Cx<'_, '_>, index: usize, pressed: bool) -> Option<Shown> {
        let set = cx.app.controls.cursor_at(index);
        let src = if pressed { &set.pressed } else { &set.rest };
        let key = (index, pressed);
        if self.art.get(&key).is_none_or(|(bytes, _)| bytes != src) {
            let (width, height, rgba) = content::map_list::decode_image(src).ok()?;
            self.art.insert(key, (src.clone(), Arc::new(Picture { width: width as u32, height: height as u32, rgba })));
        }
        let pic = &self.art.get(&key)?.1;
        let texture = cx.studio.map_list.picture(cx.gpu, &format!("controls/art/{index}/{pressed}"), pic)?;
        Some((texture, [pic.width, pic.height]))
    }

    fn desktop(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let [w, h] = area.size();
        let gap = space::CURSOR_PICTURES.min(w * 0.1);
        let selector = size::field() + space::edge();
        let canvas = size::CURSOR_CANVAS;
        let menu = size::CURSOR_PREVIEW;
        let scale = ((w - gap) / (canvas + menu[0]))
            .min((h - selector) / canvas.max(menu[1]))
            .clamp(0.0, 1.0);
        let side = (canvas * scale).floor();
        let [menu_w, menu_h] = menu.map(|d| (d * scale).floor());
        if side < 1.0 || menu_h < 1.0 {
            return;
        }
        let pictures_h = side.max(menu_h);
        let pair = area.stick(Stick::Centre, [side + gap + menu_w, pictures_h + 2.0 * selector]);
        let mut dock = Dock::new(ui, pair);
        dock.top(selector, |_| Self::desktop_state(cx));
        let mut pictures = Dock::new(ui, dock.rest().stick(Stick::Top, [pair.width(), pictures_h]));
        pictures.gap(gap).left(Len::Is(side), |canvas| {
            canvas.stick(Stick::Centre, [side; 2]).draw(ui, |canvas| self.hot_spot(cx, canvas.width()));
        });
        let pressed = cx.app.controls.pressed;
        let set = cx.app.controls.cursor_set().clone();
        pictures.fill(|preview| {
            preview.stick(Stick::TopLeft, [menu_w, menu_h]).draw(ui, |preview| {
                self.preview.draw(cx, &set, pressed, None, false, preview.size());
            });
        });
    }

    fn desktop_state(cx: &mut Cx<'_, '_>) {
        if let Some(i) = tabs::named(
            cx.ui,
            "controls-state",
            &["controls-rest", "controls-pressed"],
            &[("Rest", "Edit the cursor with the button up"), ("Pressed", "Edit the cursor with the button down")],
            usize::from(cx.app.controls.pressed),
        ) {
            cx.app.controls.pressed = i == 1;
        }
    }

    fn hot_spot(&mut self, cx: &mut Cx<'_, '_>, side: f32) {
        let ui = cx.ui;
        let pressed = cx.app.controls.pressed;
        let image = self.texture(cx, cx.app.controls.cursor, pressed);
        let mut set = cx.app.controls.cursor_set().clone();
        let hot = set.hot[usize::from(pressed && !set.same)];
        let (over, edit) = canvas::canvas(ui, image.map(|p| p.0), side, hot, cx.app.controls.stock().then_some(COPY));
        cx.app.controls.over_picture = over;
        match edit {
            Some(Edit::Place(to)) => {
                place(&mut set, pressed, to);
                cx.app.controls.error = cx.app.controls_drag(set.clone(), ui.is_mouse_down(MouseButton::Left)).err();
            }
            Some(Edit::Replace) => cx.app.controls_replace(),
            Some(Edit::Make) => cx.app.controls_make(),
            None => (),
        }
    }

    fn view(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        match cx.app.controls.view {
            View::Screen => self.desktop(cx, area.pad(Pad::all(space::LEVEL_CARD_INSET))),
            View::Headset => {
                area.draw(cx.ui, |area| {
                    let d = &cx.app.controls;
                    let (set, vr, both, pressed) = (d.cursor_set().clone(), d.headset(), d.both, d.pressed);
                    self.preview.draw(cx, &set, pressed, Some(&vr), both, area.size());
                });
            }
            View::Buttons => {
                area.draw(cx.ui, |area| {
                    cx.room = area.size();
                    self.buttons.draw(cx, false);
                });
            }
        }
    }
}

impl Screen for Controls {
    fn id(&self) -> &'static str {
        "controls"
    }

    fn shows(&self, _: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Controls)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let sets = match app.controls.view {
            View::Screen | View::Headset => "Cursor sets",
            View::Buttons => "Button sets",
        };
        vec![Pane::new(LEFT, sets, Icon::List, Place::Left), Pane::new(RIGHT, "Properties", Icon::Info, Place::Right)]
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        (id == RIGHT && app.controls.view == View::Buttons).then(|| glyphs::name(app.controls.unit).to_owned())
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(LEFT),
            Place::Right => Some(RIGHT),
            _ => None,
        }
    }

    fn bars(&self, _: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let ui = cx.ui;
        let app = &mut *cx.app;
        let right = match app.controls.view {
            View::Headset => button::switch_width(ui, "Both eyes"),
            View::Buttons => button::switch_width(ui, "Compare all"),
            View::Screen => 0.0,
        };
        bar::tools(ui, "controls-more", cx.room[0], right, |end, _| {
            if matches!(end, bar::End::Right) {
                if right > 0.0 {
                    match app.controls.view {
                        View::Headset => {
                            button::check(
                                ui,
                                "controls-both",
                                &Tip::new("Both eyes", "Show the same aim from the two eye positions").key(Bound::Own("B")),
                                &mut app.controls.both,
                                false,
                                None,
                            );
                        }
                        View::Buttons => {
                            button::check(
                                ui,
                                "controls-compare",
                                &Tip::new("Compare all", "Show every controller in a column").key(Bound::Own("C")),
                                &mut app.controls.compare,
                                false,
                                None,
                            );
                        }
                        _ => (),
                    }
                }
                return;
            }
            let buttons = app.controls.view == View::Buttons;
            if let Some(i) = tabs::named(
                ui,
                "controls-kind",
                &["controls-cursors", "controls-buttons"],
                &[("Cursors", "Edit pointers for the screen and headset"), ("Buttons", "Edit the controller pictures and bindings (3)")],
                usize::from(buttons),
            ) {
                app.controls.error = app.controls_open(if i == 0 { self.last_cursor } else { View::Buttons }).err();
            }
            if app.controls.view != View::Buttons {
                bar::gap(ui);
                if let Some(i) = tabs::named(
                    ui,
                    "controls-where",
                    &["controls-screen", "controls-headset"],
                    &[("Screen", "Place the click point on a menu (1)"), ("Headset", "Aim at a menu panel in the headset (2)")],
                    usize::from(app.controls.view == View::Headset),
                ) {
                    app.controls.error = app.controls_open(if i == 0 { View::Screen } else { View::Headset }).err();
                }
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        self.keys(cx);
        let ui = cx.ui;
        layout::column_wide(ui, cx.room[0], |column| {
            if let Some(why) = cx.app.controls.error.as_ref() {
                column.put(|width| feedback::explain(ui, Level::Warning, why, width));
            }
            if cx.app.controls.ready() {
                column.put(|width| {
                    self.view(cx, Area::here(ui, [width, ui.content_region_avail()[1]]));
                });
            }
        });
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        if !cx.app.controls.ready() {
            return;
        }
        self.keys(cx);
        if id == LEFT {
            self.sets(cx);
        } else if id == RIGHT {
            match cx.app.controls.view {
                View::Screen => self.inspector.cursor(cx),
                View::Headset => self.inspector.headset(cx),
                View::Buttons => self.buttons.draw(cx, true),
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        let hint = match app.controls.view {
            View::Headset => "Drag to aim at the menu. Hold Space to press.",
            _ if app.controls.stock() => COPY,
            View::Screen => "Drag the hot spot. Drop a new picture on the canvas.",
            View::Buttons if app.controls.listening => "Press a control on your controller. Escape stops listening.",
            View::Buttons => "Drop a picture on a button to replace it.",
        };
        Status { hint: hint.into(), ..Default::default() }
    }
}
