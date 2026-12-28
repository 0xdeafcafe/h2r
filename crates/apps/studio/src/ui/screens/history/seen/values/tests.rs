use std::sync::Arc;

use crate::app::App;
use crate::app::past::{Ask, Sides};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::past_sample as sample;

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap();
    h.frames(app, 2).unwrap();
}

#[test]
fn wide_history_pairs_align_and_restore_the_original_value_index() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.past = sample::day("harder");
    let thing = &mut Arc::make_mut(app.past.details.get_mut("harder").unwrap()).things[0];
    thing.values[0].off = Some("Undo the whole level's edit".into());
    thing.values[1].undone = true;
    app.open_page("history").unwrap();
    h.frames(&mut app, 4).unwrap();

    let rect = |n, cell| h.scene.find(&format!("###history-value-{n}-cell-{cell}")).unwrap().0;
    let [before, after] = [rect(0, 1), rect(0, 2)];
    assert!(before[2] <= after[0]);
    assert_eq!(before[0], rect(1, 1)[0]);
    assert_eq!(after[0], rect(1, 2)[0]);
    assert_eq!(before[1], rect(2, 1)[1]);
    assert!(rect(2, 1)[0] > after[2]);
    assert!(h.scene.items.iter().any(|item| item.label == "14###history-value-0-cell-1"));
    assert!(h.scene.items.iter().any(|item| item.label == "18###history-value-0-cell-2"));

    click(&mut h, &mut app, "###history-value-0");
    click(&mut h, &mut app, "###history-value-1");
    assert_eq!(app.past.asked, None);
    click(&mut h, &mut app, "###history-value-2");
    assert_eq!(app.past.asked, Some(Ask::UndoValue { key: "harder".into(), thing: 0, value: 2 }));
}

#[test]
fn a_waiting_thing_without_pictures_shows_its_values_and_disables_restore() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1000.0, 700.0], 1.0).unwrap();
    let mut app = App::new();
    app.past = sample::waiting();
    app.past.page.thing = 1;
    let thing = &mut Arc::make_mut(app.past.details.get_mut("outpost").unwrap()).things[1];
    thing.sides = Sides::None;
    for value in &mut thing.values {
        value.off = Some("Put this back after it is kept".into());
    }
    app.open_page("history").unwrap();
    h.frames(&mut app, 4).unwrap();

    let before = h.scene.find("nothing###history-value-0-cell-1").unwrap().0;
    let after = h.scene.find("-41.2, 18.0, 2.1###history-value-0-cell-2").unwrap().0;
    let next = h.scene.find("###history-value-1-cell-1").unwrap().0;
    assert!(before[2] <= after[0]);
    assert_eq!(before[0], next[0]);
    assert!(next[1] > before[1]);
    click(&mut h, &mut app, "###history-value-0");
    assert_eq!(app.past.asked, None);
}
