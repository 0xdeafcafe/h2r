//! The page's grid, a small one that can be tried: it does what the grid
//! answers, as a screen does.

use dear_imgui_rs::Ui;

use crate::ui::kit::grid::{Cell, Cells, Grid, GridHit, Heading, Place, Slide, Spot, Takes};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens as t;

const CHOICES: [&str; 4] = ["None", "base", "minor", "major"];
const PARTS: [&str; 8] = [
    "hull",
    "bumper",
    "windshield",
    "lf_wheel",
    "rf_wheel",
    "lb_wheel",
    "rb_wheel",
    "turret",
];

fn share(value: f32) -> String {
    format!("{value}%")
}

/// What it holds: a share for each part, and a choice for each look.
pub(in crate::ui::kit) struct Table {
    pub(in crate::ui::kit) cells: Cells,
    pub(in crate::ui::kit) shares: Vec<f32>,
    pub(in crate::ui::kit) looks: Vec<(String, Vec<usize>)>,
    pub(in crate::ui::kit) wide: f32,
    worn: usize,
    copied: usize,
    picked_row: usize,
}

impl Default for Table {
    fn default() -> Self {
        let look = |name: &str, all| (name.to_owned(), vec![all; PARTS.len()]);
        Self {
            cells: Cells::default(),
            shares: vec![50.0, 5.0, 5.0, 12.5, 12.5, 12.5, 12.5, 0.0],
            looks: vec![look("default", 1), look("damaged", 2), look("patrol", 1)],
            wide: 120.0,
            worn: 0,
            copied: 1,
            picked_row: 0,
        }
    }
}

impl Table {
    fn cell(&self, Spot { row, col }: Spot) -> Cell {
        match col {
            0 => Cell {
                words: PARTS[row].into(),
                icon: Some(Icon::Crate),
                does: "A part of the thing".into(),
                ..Cell::default()
            },
            1 => {
                let slides = Slide {
                    value: self.shares[row],
                    ends: [0.0, 100.0],
                    step: 0.5,
                    words: share,
                };
                let warn = (self.shares[row] == 0.0).then(|| "It has no health".into());
                Cell {
                    words: share(self.shares[row]),
                    does: "Its share of the whole".into(),
                    takes: Takes::Words,
                    slides: Some(slides),
                    warn,
                    ..Cell::default()
                }
            }
            _ => {
                let of = self.looks[col - 2].1[row];
                let off = (row == 7).then(|| "The turret is not part of a look".into());
                Cell {
                    words: CHOICES[of].into(),
                    dim: col > 2 && of == self.looks[0].1[row],
                    lit: of == 3,
                    does: "What the look wears".into(),
                    takes: Takes::Choice,
                    off,
                    ..Cell::default()
                }
            }
        }
    }

    fn act(&mut self, hit: GridHit) {
        let picked: Vec<Spot> = self.cells.picked().collect();
        let wear = |table: &mut Vec<(String, Vec<usize>)>, choice: usize| {
            for s in picked.iter().filter(|s| s.col > 1 && s.row != 7) {
                table[s.col - 2].1[s.row] = choice;
            }
        };
        match hit {
            GridHit::Chose(n) => wear(&mut self.looks, n),
            GridHit::Clear => wear(&mut self.looks, 0),
            GridHit::Paste => wear(&mut self.looks, self.copied),
            GridHit::Copy => {
                let Spot { row, col } = self.cells.at();
                self.copied = if col > 1 {
                    self.looks[col - 2].1[row]
                } else {
                    self.copied
                };
            }
            GridHit::Typed(words) => {
                if let Ok(value) = words.trim_end_matches('%').trim().parse::<f32>() {
                    picked
                        .iter()
                        .filter(|s| s.col == 1)
                        .for_each(|s| self.shares[s.row] = value.clamp(0.0, 100.0));
                }
            }
            GridHit::Slid(value) => self.shares[self.cells.at().row] = value,
            GridHit::Head(col) => self.worn = col.saturating_sub(2),
            GridHit::Renamed(col, name) => self.looks[col - 2].0 = name.trim().to_owned(),
            GridHit::Width(_, wide) => self.wide = wide,
            GridHit::Add => {
                let of = self.looks[self.worn].1.clone();
                self.looks.push(("new".into(), of));
                self.cells.name(self.looks.len() + 1, "new");
            }
            GridHit::Moved | GridHit::Carried(_) => {}
        }
    }
}

pub(super) fn draw(ui: &Ui, table: &mut Table) {
    super::heading(
        ui,
        "Grid: arrows and Shift pick cells, type to change them, drag a share, F2 names a look",
    );
    let still = |words: &str, does: &str, width| Heading {
        words: words.into(),
        does: does.into(),
        width,
        ..Heading::default()
    };
    let mut heads = vec![
        still("Part", "The parts of the thing", 136.0),
        still("Health", "Each part's share", 88.0),
    ];
    heads.extend(
        table
            .looks
            .iter()
            .enumerate()
            .map(|(n, (name, _))| Heading {
                words: name.clone(),
                does: "A look. A press wears it".into(),
                icon: (n == 0).then_some(Icon::Star),
                width: table.wide,
                ends: [80.0, 240.0],
                on: n == table.worn,
                renames: true,
                marks: false,
            }),
    );
    let mut cells = std::mem::take(&mut table.cells);
    let menu = |place: Place| {
        let words = if matches!(place, Place::Head(_)) {
            "Wear it"
        } else {
            "Same in every look"
        };
        MenuRow::new("kit-grid-one", words)
            .does("One of the page's commands")
            .show(ui);
    };
    let full = (table.looks.len() >= 6).then_some("There is no room for another");
    let hit = Grid {
        id: "kit-grid",
        rows: PARTS.len(),
        heads: &heads,
        cell: &|spot| table.cell(spot),
        choices: &|_| CHOICES.map(str::to_owned).to_vec(),
        held: 2,
        menu: Some(&menu),
        add: Some(("New look", "Makes a look like the one worn", full)),
    }
    .show(ui, &mut cells, [640.0, t::size::BAND + 6.0 * t::size::row()]);
    table.cells = cells;
    if let Some(hit) = hit {
        table.act(hit);
    }

    super::heading(ui, "Table of parts");
    if let Some(layout) = row::Table::data(ui, "##kit-table-of-parts", 2, [0.0; 2]) {
        layout.column("Part", None);
        layout.column("Its health", None);
        layout.head(&[1]);
        for (i, part) in PARTS.iter().take(2).enumerate() {
            layout.row(t::size::row());
            layout.next_cell();
            let tip = Tip::new(part, "Picks the part across the whole row");
            let label = format!("{part}###kit-table-part-{i}");
            if layout.pick(&label, &tip, table.picked_row == i, t::size::row()) {
                table.picked_row = i;
            }
            layout.next_cell();
            crate::ui::kit::row::cell_right(ui, &share(table.shares[i]));
        }
    }
}
