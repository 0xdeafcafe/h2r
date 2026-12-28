use super::*;
use crate::app::App;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::kit::page::{WHOLE, cells::Table, sample_cells, show_part};

const COLS: [usize; 2] = [8, 5];

fn at(row: usize, col: usize) -> Spot {
    Spot { row, col }
}

#[test]
fn the_cursor_goes_by_cell_and_shift_grows_the_box() {
    let mut c = Cells::default();
    c.step([1, 0], false, COLS);
    c.step([0, 1], false, COLS);
    assert_eq!((c.at(), c.alone()), (at(1, 1), true));
    c.step([2, 0], true, COLS);
    c.step([0, 1], true, COLS);
    assert_eq!((c.rows(), c.cols()), (1..=3, 1..=2));
    assert_eq!(c.picked().count(), 6);
    assert!(c.holds(at(2, 1)) && !c.holds(at(4, 1)));
    // It stops at the last row and column.
    c.step([100, 100], false, COLS);
    assert_eq!((c.at(), c.alone()), (at(7, 4), true));
    c.fit(3, 2);
    assert_eq!(c.at(), at(2, 1));
}

#[test]
fn up_from_the_first_row_goes_to_the_headings() {
    let mut c = Cells::default();
    c.step([0, 2], false, COLS);
    c.step([-1, 0], false, COLS);
    assert_eq!(c.heading(), Some(2));
    c.step([0, 1], false, COLS);
    assert_eq!(c.heading(), Some(3));
    c.step([1, 0], false, COLS);
    assert_eq!((c.heading(), c.at()), (None, at(0, 3)));
    // A grid with no rows has only its headings.
    c.fit(0, 5);
    assert_eq!(c.heading(), Some(3));
}

#[test]
fn a_column_is_brought_into_sight_past_the_held_ones() {
    // Two held to 200, a room of 400.
    assert_eq!(in_sight(0.0, 200.0, 100.0, 200.0, 400.0), 0.0);
    assert_eq!(in_sight(0.0, 500.0, 100.0, 200.0, 400.0), 200.0);
    assert_eq!(in_sight(250.0, 300.0, 100.0, 200.0, 400.0), 100.0);
    // One wider than the room shows its left.
    assert_eq!(in_sight(0.0, 300.0, 300.0, 200.0, 400.0), 100.0);
}

#[test]
fn a_dragged_number_goes_by_its_step_and_keeps_its_ends() {
    assert_eq!(slid(50.0, 20.0, [0.0, 100.0], 0.5), 60.0);
    assert_eq!(slid(50.0, 0.3, [0.0, 100.0], 0.5), 50.0);
    assert_eq!(slid(50.0, 900.0, [0.0, 100.0], 0.5), 100.0);
}

#[test]
fn grid_cells_keep_the_table_metrics_and_inks() {
    assert_eq!((size::ROW, size::BAND, space::EDGE), (20.0, 24.0, 8.0));
    assert_eq!(
        CELL_LINE.map(|channel| (channel * 255.0).round() as u8),
        [0x2e, 0x2e, 0x31, 0xff]
    );
    let dim = Cell {
        dim: true,
        ..Cell::default()
    };
    assert_eq!(cell_inks(&dim, false), [t::DIM; 2]);
    assert_eq!(cell_inks(&dim, true), [t::ON_SELECTED, t::ON_SELECTED_NOTE]);
    let disabled = Cell {
        off: Some("Read only".into()),
        lit: true,
        ..dim
    };
    assert_eq!(cell_inks(&disabled, true), [t::DISABLED; 2]);
}

#[test]
fn a_read_only_cell_stays_selected_without_opening_for_edit() {
    let heads = [Heading::default()];
    let cell = |_| Cell {
        takes: Takes::Choice,
        numbers: true,
        off: Some("Read only".into()),
        ..Cell::default()
    };
    let grid = Grid {
        id: "read-only",
        rows: 1,
        heads: &heads,
        cell: &cell,
        choices: &|_| vec![],
        held: 0,
        menu: None,
        add: None,
    };
    let mut state = Cells::default();
    state.put(Spot::default(), false);
    grid.open(&mut state, None);
    grid.open(&mut state, Some("5".into()));
    assert!(state.typing.is_none() && state.list.is_none());
    assert!(state.holds(Spot::default()));
}

fn page() -> (Headless, App) {
    let mut h = Headless::new(WHOLE, 1.0).unwrap();
    let mut app = App::new();
    app.open_page("kit").unwrap();
    show_part(4);
    sample_cells(|c| *c = Table::default());
    h.step(&mut app, &Step::Wait(3)).unwrap();
    (h, app)
}

fn run(h: &mut Headless, app: &mut App, steps: impl IntoIterator<Item = Step>) {
    for step in steps {
        h.step(app, &step).unwrap();
    }
}

fn click(what: &str) -> Step {
    Step::Click(what.into(), Button::Left)
}

#[test]
fn a_cell_is_picked_then_opened_and_its_choice_typed() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (mut h, mut app) = page();
    run(&mut h, &mut app, [click("###kit-grid-1-3@20,10")]);
    assert_eq!(sample_cells(|c| c.cells.at()), at(1, 3));
    assert_eq!(
        sample_cells(|c| c.looks[1].1[1]),
        2,
        "a click only picks it"
    );
    // Typing opens the list with the words in its search.
    run(
        &mut h,
        &mut app,
        [
            Step::Type("ma".into()),
            Step::Wait(3),
            Step::Type("j".into()),
            Step::Key(Key::Enter, 1),
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.looks[1].1[1]), 3);
    // A second click opens the list to pick from.
    run(
        &mut h,
        &mut app,
        [
            click("###kit-grid-at@20,10"),
            Step::Wait(2),
            click("###menu-kit-grid-choice-0"),
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.looks[1].1[1]), 0);
}

#[test]
fn a_number_is_told_from_a_name() {
    assert!(["25", "25%", ".5", "0"].iter().all(|w| is_number(w)));
    assert!(["", "base", "-", "inf", "%"].iter().all(|w| !is_number(w)));
}

#[test]
fn a_box_of_cells_takes_one_value() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (mut h, mut app) = page();
    run(
        &mut h,
        &mut app,
        [
            Step::Hover("###kit-grid-0-2@20,10".into()),
            Step::Down,
            Step::Move("###kit-grid-2-3@20,10".into()),
            Step::Up,
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.cells.picked().count()), 6);
    run(&mut h, &mut app, [Step::Key(Key::Delete, 1)]);
    assert_eq!(
        sample_cells(|c| (c.looks[0].1[..4].to_vec(), c.looks[1].1[..4].to_vec())),
        (vec![0, 0, 0, 1], vec![0, 0, 0, 2])
    );
}

#[test]
fn dragging_with_modifiers_keeps_gaps_and_escape_restores_the_picks() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (mut h, mut app) = page();
    run(&mut h, &mut app, [click("###kit-grid-0-2@20,10")]);
    h.hold(Key::ModShift, true);
    run(&mut h, &mut app, [
        Step::Hover("###kit-grid-2-2@20,10".into()),
        Step::Down,
        Step::Move("###kit-grid-2-3@20,10".into()),
        Step::Up,
    ]);
    h.hold(Key::ModShift, false);
    assert_eq!(sample_cells(|c| c.cells.picked().collect::<Vec<_>>()), [at(0, 2), at(2, 2), at(2, 3)]);
    // Control and a press is the other button on a Mac.
    h.hold(Key::ModSuper, true);
    run(&mut h, &mut app, [
        Step::Hover("###kit-grid-1-2@20,10".into()),
        Step::Down,
        Step::Move("###kit-grid-2-2@20,10".into()),
    ]);
    assert_eq!(sample_cells(|c| c.cells.picked().collect::<Vec<_>>()), [at(0, 2), at(1, 2), at(2, 3)]);
    run(&mut h, &mut app, [Step::Key(Key::Escape, 1), Step::Up]);
    h.hold(Key::ModSuper, false);
    assert_eq!(sample_cells(|c| c.cells.picked().collect::<Vec<_>>()), [at(0, 2), at(2, 2), at(2, 3)]);
}

#[test]
fn a_share_is_dragged_and_typed_and_a_press_elsewhere_keeps_it() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (mut h, mut app) = page();
    run(
        &mut h,
        &mut app,
        [
            Step::Hover("###kit-grid-0-1@20,10".into()),
            Step::Down,
            Step::Move("###kit-grid-at@60,10".into()),
            Step::Up,
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.shares[0]), 70.0);
    run(
        &mut h,
        &mut app,
        [
            Step::Type("4".into()),
            Step::Wait(3),
            Step::Type("2".into()),
            Step::Wait(1),
            click("###kit-grid-2-1@20,10"),
        ],
    );
    assert_eq!(sample_cells(|c| (c.shares[0], c.shares[2])), (42.0, 5.0));
    assert_eq!(
        sample_cells(|c| c.cells.at()),
        at(2, 1),
        "the press still picks its cell"
    );
    // Escape puts it back.
    run(
        &mut h,
        &mut app,
        [
            Step::Type("9".into()),
            Step::Wait(3),
            Step::Key(Key::Escape, 1),
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.shares[2]), 5.0);
}

#[test]
fn a_new_column_waits_for_its_name() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (mut h, mut app) = page();
    run(
        &mut h,
        &mut app,
        [
            click("##kit-grid-add"),
            Step::Wait(3),
            Step::Type("scout".into()),
            Step::Key(Key::Enter, 1),
            Step::Wait(2),
        ],
    );
    assert_eq!(sample_cells(|c| c.looks[3].0.clone()), "scout");
}
