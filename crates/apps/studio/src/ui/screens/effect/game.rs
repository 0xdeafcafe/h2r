//! One trial target for this document and game epoch. Preview, picking
//! and editing never send a play command to the simulation.
use super::{Cx, Film, Open, TagId, bar, end_at, size, space};
use crate::ui::kit::{button::Button, field::Combo, tips::Tip, touch::scroll, words};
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

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: &Open, film: &mut Film) -> bool {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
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
        let label = if count > 0 { format!("Missing ({count})") } else { "Dependencies".into() };
        bar::action_group(ui, |row| {
            if row.show(Button::new("effect-local", "Preview", "Show the local picture and its editable clock").tone(
                if !self.game && !self.needs { super::Tone::Primary } else { super::Tone::Ghost })) {
                self.game = false;
                self.needs = false;
            }
            if row.show(Button::new("effect-live", "In the game", "Pick a target in the running level").off(off)
                .tone(if self.game && !self.needs { super::Tone::Primary } else { super::Tone::Ghost })) {
                self.game = true;
                self.needs = false;
            }
            if row.show(Button::new("effect-needs", &label, "Show which tags are missing from the level")) {
                self.needs = !self.needs;
            }
        });
        let mut top = y + size::BUTTON + space::ICON;
        ui.set_cursor_screen_pos([x, top]);
        cx.room[1] = (cx.room[1] - (top - y)).max(1.0);
        if self.needs {
            if count > 0 {
                try_it::offer_play(cx);
            }
            scroll(ui, "effect-residency", [cx.room[0], (cx.room[1] - size::BUTTON - space::WORD).max(1.0)], || {
                if count == 0 { words::body(ui, "The level has this effect and all its references."); }
                if root { words::warning(ui, "The effect itself needs a level build."); }
                for (i, (key, id)) in missing.iter().enumerate() {
                    let path = key.split_once(':').map_or(key.as_str(), |(_, p)| p);
                    let name = crate::app::tag_tree::leaf(path).replace('_', " ");
                    let reason = if id.is_none() { "Bring into the level" } else { "Build and reload" };
                    let at = ui.cursor_screen_pos();
                    bar::stated(ui, &format!("effect-ref-{i}"), &Tip::new(&name, key), &format!("{name}   {reason}"));
                    end_at(ui, [at[0], at[1] + size::ROW]);
                }
            });
            return true;
        }
        if !self.game { return false; }
        let no = Some("The game cannot play or stop an individual effect yet");
        bar::action_group(ui, |row| {
            let label = if self.marker { "Pick a point" } else { "Use a marker" };
            if row.show(Button::new("effect-target", label, "Switch between the level surface and a live object")) {
                self.marker = !self.marker;
                self.why = None;
            }
            row.show(Button::new("effect-play-here", "Play here", "Start at the chosen target").off(no));
            row.show(Button::new("effect-replay", "Replay", "Restart at the same target").off(no));
            row.show(Button::new("effect-stop", "Stop", "End this burst").off(no));
        });
        top += size::BUTTON + space::ICON;
        ui.set_cursor_screen_pos([x, top]);
        if self.marker {
            film.refresh_markers(cx.app);
            let names = film.markers();
            self.markers(cx, &objects, &names);
        } else if let Some([[a, b, c], _]) = self.point {
            words::body(ui, format!("Level point   {a:.2}, {b:.2}, {c:.2}"));
        } else {
            words::muted(ui, "Pick a wall or the ground. Moving objects are ignored.");
        }
        top += size::PANE_TOOLS;
        ui.set_cursor_screen_pos([x, top]);
        let room = [cx.room[0], (cx.room[1] - (top - y) - size::ROW).max(1.0)];
        match try_it::level_point(cx, room, !self.marker) {
            Ok(Some(point)) => { self.point = Some(point); self.why = None; }
            Ok(None) => {
                if self.why.is_some_and(|s| s.starts_with("Waiting") || s.contains("closed")) { self.why = None; }
            }
            Err(why) => { self.point = None; self.why = Some(why); }
        }
        if let Some(why) = self.why {
            ui.set_cursor_screen_pos([x, top + room[1]]);
            words::muted(ui, why);
        }
        true
    }

    fn markers(&mut self, cx: &Cx<'_, '_>, objects: &[u32], names: &[String]) {
        let ids: Vec<_> = objects.iter().map(|id| format!("Object {id}")).collect();
        let labels: Vec<_> = ids.iter().map(String::as_str).collect();
        let markers: Vec<_> = names.iter().map(String::as_str).collect();
        let w = ((cx.room[0] - space::WORD) / 2.0).clamp(60.0, 204.0);
        bar::action_group(cx.ui, |row| {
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
