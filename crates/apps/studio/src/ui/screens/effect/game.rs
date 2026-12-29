//! One trial target for this document and game epoch. Preview, picking
//! and editing never send a play command to the simulation.
use super::{Cx, Film, Open, TagId, bar, size, space};
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::{field::Combo, menu, tabs, menu::MenuRow, tips::Tip, words};
use crate::ui::screens::tag::try_it;

#[derive(Default)]
pub(super) struct Trial {
    pub game: bool,
    needs: bool,
    epoch: Option<u64>,
    point: Option<[[f32; 3]; 2]>,
    marker: bool,
    source: Option<TagId>,
    instance: Option<u32>,
    name: Option<String>,
    why: Option<&'static str>,
}

impl Trial {
    pub(super) fn show(&mut self, game: bool) {
        self.game = game;
        self.needs = false;
    }

    fn follow(&mut self, epoch: Option<u64>, source: Option<TagId>, objects: &[u32]) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.point = None;
            self.instance = None;
            self.why = None;
        }
        if self.source != source || self.instance.is_some_and(|id| !objects.contains(&id)) {
            self.source = source;
            self.instance = None;
            self.name = None;
        }
    }

    pub(super) fn show_menu(&mut self, ui: &dear_imgui_rs::Ui, app: &crate::app::App, open: &Open, from: Option<TagId>) {
        let off = if !app.game_paired() {
            Some("Connect a running game in desktop Studio")
        } else {
            try_it::targets(app, from).is_none().then_some("Open this same level in the game and wait for its objects")
        };
        menu::rule(ui);
        if MenuRow::from_label("Preview###effect-local").does("Show the local picture and its editable clock").radio(!self.game && !self.needs).show(ui) {
            self.show(false);
        }
        if MenuRow::from_label("In the game###effect-live").does("Pick a target in the running level").radio(self.game && !self.needs).off(off).show(ui) {
            self.show(true);
        }
        let tags = app.shown_tags();
        let count = open.needs.iter().filter(|(_, id)| !id.is_some_and(|t| tags.resident(t))).count()
            + usize::from(!tags.resident(open.tag));
        let note = if count > 0 { format!("{count} missing") } else { String::new() };
        if MenuRow::from_label("Dependencies###effect-needs").does("Show which tags are missing from the level").note(&note).radio(self.needs).show(ui) {
            self.needs = !self.needs;
        }
    }

    /// The bar over the game's picture. Answers where to play it, and which
    /// way it points, when that is pressed.
    pub(super) fn tools(&mut self, ui: &dear_imgui_rs::Ui) -> Option<[[f32; 3]; 2]> {
        const WHERE: [(&str, &str); 2] = [("Preview", "The local picture and its clock"), ("In the game", "The picture of the running level")];
        if tabs::switch(ui, "effect-where", &WHERE, 1) == Some(0) {
            self.show(false);
        }
        bar::gap(ui);
        // The extra hash keeps the ID of this former text button.
        let play = Tool::new("#effect-play-here", Icon::Play, "Play here", "Plays it once in the game, at the point you picked. It ends by itself")
            .off(self.off())
            .show(ui);
        bar::gap(ui);
        bar::word(ui, "At");
        let tip = Tip::new("At", "Where in the running level it is: a point you press in the picture, or a marker of a live object");
        let place = self.place().unwrap_or_else(|| "Nowhere yet".to_owned());
        Combo::new("effect-target", tip, &place, size::FORM_INLINE_MIN).bar().icon(Icon::Target).list(ui, || {
            for (id, words, does, marker) in [
                ("effect-at-point", "Pick a point", "Press a wall or the ground in the game's picture", false),
                ("effect-at-marker", "Use a marker\u{2026}", "Goes with a named point of a live object", true),
            ] {
                if MenuRow::new(id, words).does(does).radio(self.marker == marker).show(ui) {
                    self.marker = marker;
                    self.why = None;
                    ui.close_current_popup();
                }
            }
        });
        self.point.filter(|_| play)
    }

    /// Why it can't be played yet.
    fn off(&self) -> Option<&'static str> {
        if self.marker {
            return Some("The game plays an effect at a point, not on a marker. Choose Pick a point under At");
        }
        self.point.is_none().then_some("Press a wall or the ground in the picture first")
    }

    /// Where it is, in words, once that is said.
    fn place(&self) -> Option<String> {
        if self.marker {
            return self.instance.and(self.name.clone());
        }
        self.point.map(|[[a, b, c], _]| format!("{a:.2}, {b:.2}, {c:.2}"))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area, open: &Open, film: &mut Film) -> Option<Area> {
        if !self.needs && !self.game {
            return Some(area);
        }
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        dock.gap(space::ICON);
        let tags = cx.app.shown_tags();
        let missing: Vec<_> = open.needs.iter().filter(|(_, id)| !id.is_some_and(|t| tags.resident(t))).collect();
        let root = !tags.resident(open.tag);
        let count = missing.len() + usize::from(root);
        let pair = cx.app.game_paired();
        let targets = pair.then(|| try_it::targets(cx.app, film.from)).flatten();
        let off = if !pair { Some("Connect a running game in desktop Studio") }
            else { targets.is_none().then_some("Open this same level in the game and wait for its objects") };
        let (epoch, objects) = targets.unzip();
        let objects = objects.unwrap_or_default();
        self.follow(epoch, film.from, &objects);
        self.game &= off.is_none();
        if self.needs {
            if count > 0 {
                dock.top(size::BUTTON, |_| try_it::offer_play(cx));
            }
            dock.rest().scroll(ui, "effect-residency", |column| {
                if count == 0 { column.put(|_| words::body(ui, "The level has this effect and all its references.")); }
                if root { column.put(|_| words::warning(ui, "The effect itself needs a level build.")); }
                for (i, (key, id)) in missing.iter().enumerate() {
                    let path = key.split_once(':').map_or(key.as_str(), |(_, p)| p);
                    let name = crate::app::tag_tree::leaf(path).replace('_', " ");
                    let reason = if id.is_none() { "Bring into the level" } else { "Build and reload" };
                    column.band(size::ROW, |_| {
                        bar::stated(ui, &format!("effect-ref-{i}"), &Tip::new(&name, key), &format!("{name}   {reason}"));
                    });
                }
            });
            return None;
        }
        if !self.game { return Some(area); }
        if self.marker {
            film.refresh_markers(cx.app);
            let names = film.markers();
            dock.top(size::PANE_TOOLS, |row| self.markers(ui, row.width(), &objects, &names));
        }
        let status = dock.cut(Edge::Bottom, Len::Is(size::ROW));
        dock.fill(|picture| {
            match try_it::level_point(cx, picture.size(), !self.marker) {
                Ok(Some(point)) => { self.point = Some(point); self.why = None; }
                Ok(None) => {
                    if self.why.is_some_and(|s| s.starts_with("Waiting") || s.contains("closed")) { self.why = None; }
                }
                Err(why) => { self.point = None; self.why = Some(why); }
            }
        });
        if !self.marker {
            status.draw(ui, |_| {
                if let Some(why) = self.why {
                    words::muted(ui, why);
                } else if let Some([[a, b, c], _]) = self.point {
                    words::body(ui, format!("Level point   {a:.2}, {b:.2}, {c:.2}"));
                } else {
                    words::muted(ui, "Pick a wall or the ground. Moving objects are ignored.");
                }
            });
        }
        None
    }

    fn markers(&mut self, ui: &dear_imgui_rs::Ui, width: f32, objects: &[u32], names: &[String]) {
        let ids: Vec<_> = objects.iter().map(|id| format!("Object {id}")).collect();
        let labels: Vec<_> = ids.iter().map(String::as_str).collect();
        let markers: Vec<_> = names.iter().map(String::as_str).collect();
        let w = ((width - space::WORD) / 2.0).clamp(size::VALUE_ROW_INLINE, size::FORM_LABEL_W);
        bar::action_group(ui, |row| {
            let i = self.instance.and_then(|id| objects.iter().position(|o| *o == id)).unwrap_or(ids.len());
            let tip = Tip::new("Live object", "Choose a live copy of the object in Fired from");
            let off = objects.is_empty().then_some("Choose a tag in Fired from that has a live object in this level");
            if let Some(n) = row.item(w, |ui| Combo::new("effect-instance", tip, labels.get(i).copied().unwrap_or("Choose object"), w)
                .bar().off(off).choose(ui, &labels, i)) {
                self.instance = Some(objects[n]);
            }
            let i = markers.iter().position(|m| Some(*m) == self.name.as_deref()).unwrap_or(names.len());
            if i == names.len() { self.name = None; }
            let tip = Tip::new("Marker", "Attach to this named point on the live object");
            let off = self.instance.is_none().then_some("Choose an object first").or(names.is_empty().then_some("No markers loaded for this object"));
            if let Some(n) = row.item(w, |ui| Combo::new("effect-marker", tip, markers.get(i).copied().unwrap_or("Choose marker"), w)
                .bar().off(off).choose(ui, &markers, i)) {
                self.name = Some(names[n].clone());
            }
        });
    }
}

#[test]
fn it_plays_at_a_point_alone() {
    let mut trial = Trial::default();
    assert!(trial.off().unwrap().contains("Press a wall"));
    trial.point = Some([[1.0, 2.0, 3.0], [0.0, 0.0, 1.0]]);
    assert_eq!(trial.off(), None);
    trial.marker = true;
    assert!(trial.off().unwrap().contains("not on a marker"));
}

#[test]
fn epoch_and_object_loss_release_the_target() {
    let mut trial = Trial { epoch: Some(1), point: Some([[0.0; 3]; 2]), source: Some(TagId(7)),
        instance: Some(9), name: Some("muzzle".into()), ..Trial::default() };
    trial.follow(Some(1), Some(TagId(7)), &[9]);
    assert!(trial.name.is_some());
    trial.follow(Some(1), Some(TagId(7)), &[]);
    assert!(trial.instance.is_none() && trial.name.is_none());
    assert!(trial.point.is_some());
    trial.follow(Some(2), Some(TagId(7)), &[9]);
    assert!(trial.point.is_none() && trial.instance.is_none());
}
