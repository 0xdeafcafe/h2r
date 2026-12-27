//! The page's table whose rows each hold a choice: one that is made, one
//! that is still to be made, and one in a row that is selected.

use dear_imgui_rs::Ui;

use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, ChoiceRow, Column};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;

const HIS: [&str; 4] = ["pelvis", "l_hand", "l_index1", "l_ring1"];

pub(super) fn draw(ui: &Ui) {
    super::heading(ui, "Table with a choice in each row");
    let columns = [
        Column { title: "From wave.glb", width: 180.0, right: false },
        Column { title: "To the marine", width: 196.0, right: false },
        Column { title: "Because", width: 0.0, right: false },
    ];
    scroll(ui, "##kit-choices", [604.0, size::BAND + 3.0 * size::ROW + 2.0], || {
        row::table_head(ui, "kit-choices-head", &columns, None);
        for (n, (from, to, why)) in [("Hips", Some(0), "Same place"), ("LeftHandPinky1", None, "No such finger"), ("LeftHand", Some(1), "Same name")].into_iter().enumerate() {
            let row = ChoiceRow {
                icon: Icon::Bone,
                columns: &columns,
                cells: &[from, "", why],
                at: 1,
                asks: to.is_none(),
                selected: n == 2,
                focused: true,
            };
            row.show(ui, &format!("kit-choice-{n}"), |w, ink| {
                let id = format!("kit-choice-{n}-to");
                let tip = Tip::new("Which bone it is", "The marine's bone that does what this one does");
                let combo = Combo::new(&id, tip, to.map_or("pick one...", |n| HIS[n]), w).ink(ink).cell();
                let combo = if to.is_some() { combo.icon(Icon::Bone) } else { combo };
                combo.choose(ui, &HIS, to.unwrap_or(HIS.len()));
            });
        }
    });
}
