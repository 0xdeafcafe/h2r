//! Links between the level's strings and the picture above the table.
//! Shared by the desktop and browser builds that include Menus and HUD.

use super::{STRING, Strings};
use crate::app::App;
use crate::app::menus::MenusAction;
use crate::app::menus::places::name_of;
use crate::app::pieces::Front;
use crate::ui::kit::bar;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::glyphs;
use crate::ui::screens::parts::{opens, says};
use crate::ui::shell::Cx;
use tags::say::Say;

impl Strings {
    /// Let the preview bar change languages too. A change made in the
    /// table wins until it has reached the preview.
    pub(super) fn follow_request(&mut self, cx: &mut Cx<'_, '_>) {
        if !cx.app.of_menus(cx.page) {
            return;
        }
        let dock = &cx.app.menus.typed.dock;
        if dock.reveal {
            self.find.clone_from(&dock.query);
            self.language = dock.language.parse().ok();
        } else if let Some(language) = self.language
            && language.code() != self.of.language && language != cx.app.menus.language
        {
            cx.app.run_menus(MenusAction::Say(Say::In(language)));
        } else {
            self.language = Some(cx.app.menus.language);
        }
    }

    pub(super) fn sync_dock(&mut self, app: &mut App) {
        let Some(Ok(lines)) = &self.lines else { return };
        let Some(map) = self.of.map.as_deref() else { return };
        let dock = &mut app.menus.typed.dock;
        if std::mem::take(&mut dock.reveal) && map == dock.map {
            self.on = lines.iter().find(|line| Some(&line.id) == dock.id.as_ref())
                .map(|line| (line.id.clone(), line.tag.clone()));
            self.go = true;
            self.bands.words = true;
            if self.on.is_some() {
                self.field.type_next();
            }
        }
        dock.query.clone_from(&self.find);
        dock.language.clone_from(&self.of.language);
        let picked = self.line();
        let same = dock.map == map && dock.id.as_deref() == picked.map(|line| line.id.as_str());
        if !same || dock.rev != app.tags.rev() || picked.is_some() && app.menus_string_index_changed() {
            let uses = picked.map(|line| app.menus_string_uses(map, &line.id)).unwrap_or_default();
            let dock = &mut app.menus.typed.dock;
            dock.rev = app.tags.rev();
            dock.map = map.to_owned();
            dock.id = picked.map(|line| line.id.clone());
            dock.name = picked.map(|line| line.name.clone());
            dock.uses = uses;
            dock.showing = None;
        }
        let front = app.menus_picked();
        let dock = &mut app.menus.typed.dock;
        if !dock.showing.and_then(|n| dock.uses.get(n)).is_some_and(|usage| Some(&usage.front) == front.as_ref()) {
            dock.showing = dock.uses.iter().position(|usage| Some(&usage.front) == front.as_ref());
        }
    }

    pub(super) fn used_by(&mut self, cx: &mut Cx<'_, '_>) {
        let dock = &cx.app.menus.typed.dock;
        if !cx.app.of_menus(cx.page) || dock.uses.is_empty() || self.on.as_ref().map(|(id, _)| id) != dock.id.as_ref() {
            return;
        }
        let count = dock.uses.len().to_string();
        if !opens(cx.ui, "string-uses", "Used by", &count, &mut self.bands.uses) {
            return;
        }
        let mut go = None;
        for (n, usage) in dock.uses.iter().enumerate() {
            let name = name_of(&usage.front);
            let icon = if usage.front.is_hud() { Icon::Target } else { Icon::Picture };
            let detail = usage.piece.as_ref().map(|piece| format!("Opens the preview and selects {piece}"));
            let hit = Row::new(&format!("string-use-{n}"), &name).list().icon(icon)
                .note(usage.state).selected(dock.showing == Some(n), cx.focused)
                .does(detail.as_deref().unwrap_or("Shows a sample of the prompt on this HUD")).show(cx.ui);
            if hit.clicked || hit.opened {
                go = Some(n);
            }
        }
        if let Some(n) = go {
            self.wrong = cx.app.menus_preview_string(n).err();
            cx.show_pane(STRING);
        }
        says(cx.ui, crate::ui::kit::feedback::Level::Info, "Shown in the game when the level reloads.");
    }

    /// The game draws item prompts separately from a HUD's own widgets.
    /// This sample uses the same draft and font as the table. A direct
    /// text piece already carries the edit in the rendered picture.
    pub(in crate::ui::screens) fn sample(&mut self, cx: &mut Cx<'_, '_>, front: &Front, picture: Area) {
        self.ready(cx);
        let dock = &cx.app.menus.typed.dock;
        let Some(usage) = dock.showing.and_then(|n| dock.uses.get(n)) else { return };
        if &usage.front != front || usage.piece.is_some() || cx.app.shapes.on || !front.is_hud() {
            return;
        }
        let state = usage.state;
        let Some(line) = self.line() else { return };
        let say = if cx.app.menus.ids {
            line.name.clone()
        } else {
            cx.app.string_drafts.get(&self.of.key(&line.id)).unwrap_or(&line.text).to_owned()
        };
        if picture.height() < 3.0 * size::ROW || picture.width() < size::LABEL_W || !matches!(cx.app.menus_seen(front), Some(Ok(_))) {
            return;
        }
        let ui = cx.ui;
        let sheet = self.icons.sheet(cx);
        let words = say.lines().next().unwrap_or_default();
        let body = picture.pad(Pad::sides(space::EDGE, 0.0));
        let width = super::side::line_width(ui, sheet, words).min(body.width());
        let prompt = body.rows(&[Len::Part { share: 0.61, least: 0.0, most: f32::MAX }, Len::REST], 0.0).pop().expect("two preview rows");
        prompt.stick(Stick::Top, [width + 2.0 * space::EDGE, size::TOOL]).draw(ui, |strip| {
            bar::glass(ui, strip.size());
            let words_area = strip.pad(Pad::sides(space::EDGE, 0.0));
            glyphs::words(ui, sheet, words_area.corners().0, words_area.height(), words_area.width(), t::TEXT, words);
        });
        let caption = picture.pad(Pad { top: size::TOOLBAR + space::GROUP, ..Pad::all(space::ICON) });
        crate::ui::screens::parts::on_glass(ui, "string-sample", caption.corners().0, None, &[(state, t::TEXT)]);
    }
}
