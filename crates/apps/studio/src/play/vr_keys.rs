//! The VR editor's key map: which Touch controller input drives which game
//! action (docs/apps/studio/vr-editor.md, "Keys").
//!
//! * A **slot** is one row of the headset's control map
//!   (`input_hands::headset::BINDINGS`): an action and the Touch input that
//!   drives it. Ten of the rows can move; the Menu rows (Start, and left grip
//!   with Menu for Back) belong to the headset app and are not listed.
//! * A rebind puts a slot on an input. The slot that held that input takes
//!   the one the first slot leaves, so every input still drives one action.
//! * The map is `content/vr/bindings.yaml`: `slot: input` lines under a
//!   `bindings:` key, read and written here, every other line and comment
//!   kept on a save. A slot the file does not name keeps its factory input.
//! * An input is read off the pad the game holds (`vr.hands`): [`pressed`]
//!   names the inputs a pad sample has down.
use agent_proto_vr::VrPad;
use serde_json::{Value, json};

/// A Touch input that can be rebound: its id, the name a row shows, and the
/// `pad.b` bit it sets (0 for the triggers, which ride `lt` and `rt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub id: &'static str,
    pub name: &'static str,
    pub bit: u16,
}

/// The inputs a slot may take, in the order the picker lists them.
pub const INPUTS: [Input; 10] = [
    Input { id: "a", name: "A", bit: 1 },
    Input { id: "b", name: "B", bit: 2 },
    Input { id: "x", name: "X", bit: 4 },
    Input { id: "y", name: "Y", bit: 8 },
    Input { id: "left_grip", name: "Left grip", bit: 16 },
    Input { id: "right_grip", name: "Right grip", bit: 32 },
    Input { id: "left_stick", name: "Left stick click", bit: 256 },
    Input { id: "right_stick", name: "Right stick click", bit: 512 },
    Input { id: "left_trigger", name: "Left trigger", bit: 0 },
    Input { id: "right_trigger", name: "Right trigger", bit: 0 },
];

/// One action the map moves: its id, the row's name, what it does and the
/// input the headset ships it on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub factory: &'static str,
}

/// The slots, in `headset::BINDINGS` order.
pub const SLOTS: [Slot; 10] = [
    Slot { id: "jump", name: "Jump", does: "jump", factory: "a" },
    Slot { id: "crouch", name: "Crouch", does: "crouch", factory: "b" },
    Slot { id: "fire", name: "Fire", does: "fire", factory: "right_trigger" },
    Slot { id: "reload", name: "Reload, use", does: "reload, use, pick up or grab a Grunt", factory: "right_grip" },
    Slot { id: "melee", name: "Melee", does: "melee", factory: "right_stick" },
    Slot { id: "grenade", name: "Grenade", does: "throw a grenade, or fire the left weapon dual wielding", factory: "left_trigger" },
    Slot { id: "switch_weapon", name: "Switch weapon", does: "switch weapons, hold to pick up a second weapon", factory: "left_grip" },
    Slot { id: "flashlight", name: "Flashlight", does: "flashlight or active camo", factory: "x" },
    Slot { id: "switch_grenades", name: "Grenade type", does: "change grenade type", factory: "y" },
    Slot { id: "crouch_alt", name: "Crouch (stick)", does: "crouch, from the left stick", factory: "left_stick" },
];

pub fn input(id: &str) -> Option<Input> {
    INPUTS.iter().copied().find(|i| i.id == id)
}

pub fn slot(id: &str) -> Option<Slot> {
    SLOTS.iter().copied().find(|s| s.id == id)
}

/// The trigger depth at which a trigger counts as pressed.
const TRIGGER_DOWN: f32 = 0.7;

/// The inputs a pad sample has down: a held bit or one pressed since the
/// last sample (`edge`), and a trigger past [`TRIGGER_DOWN`].
pub fn pressed(pad: &VrPad) -> Vec<&'static str> {
    let bits = pad.b | pad.edge;
    INPUTS
        .iter()
        .filter(|i| match i.id {
            "left_trigger" => pad.lt >= TRIGGER_DOWN,
            "right_trigger" => pad.rt >= TRIGGER_DOWN,
            _ => bits & i.bit != 0,
        })
        .map(|i| i.id)
        .collect()
}

/// Which input drives each slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMap {
    inputs: [&'static str; 10],
}

impl Default for KeyMap {
    fn default() -> Self {
        Self { inputs: SLOTS.map(|s| s.factory) }
    }
}

impl KeyMap {
    /// The input a slot is on.
    pub fn get(&self, slot_id: &str) -> Option<&'static str> {
        SLOTS.iter().position(|s| s.id == slot_id).map(|i| self.inputs[i])
    }

    /// The slot an input drives.
    pub fn slot_of(&self, input_id: &str) -> Option<&'static str> {
        self.inputs.iter().position(|i| *i == input_id).map(|i| SLOTS[i].id)
    }

    /// Whether every slot is on its factory input.
    pub fn is_factory(&self) -> bool {
        *self == Self::default()
    }

    /// Whether `slot_id` is off its factory input.
    pub fn changed(&self, slot_id: &str) -> bool {
        slot(slot_id).is_some_and(|s| self.get(slot_id) != Some(s.factory))
    }

    /// Puts a slot on an input; the slot that held it takes the input the
    /// first one leaves. The slot it swapped with, when there was one.
    pub fn bind(&mut self, slot_id: &str, input_id: &str) -> Result<Option<&'static str>, String> {
        let at = SLOTS
            .iter()
            .position(|s| s.id == slot_id)
            .ok_or_else(|| format!("no slot {slot_id:?}: {}", SLOTS.map(|s| s.id).join(", ")))?;
        let to = input(input_id)
            .ok_or_else(|| format!("no input {input_id:?}: {}", INPUTS.map(|i| i.id).join(", ")))?;
        let from = self.inputs[at];
        if from == to.id {
            return Ok(None);
        }
        let other = self.inputs.iter().position(|i| *i == to.id);
        self.inputs[at] = to.id;
        if let Some(o) = other {
            self.inputs[o] = from;
            return Ok(Some(SLOTS[o].id));
        }
        Ok(None)
    }

    /// One slot back on its factory input (swapping with the slot that has
    /// taken it), or every slot.
    pub fn reset(&mut self, slot_id: Option<&str>) -> Result<(), String> {
        match slot_id {
            None => *self = Self::default(),
            Some(id) => {
                let factory = slot(id).ok_or_else(|| format!("no slot {id:?}"))?.factory;
                self.bind(id, factory)?;
            }
        }
        Ok(())
    }

    /// For `vr.editor.status` and the wire: `{slot: input}`.
    pub fn json(&self) -> Value {
        let mut o = serde_json::Map::new();
        for (s, i) in SLOTS.iter().zip(self.inputs) {
            o.insert(s.id.to_owned(), json!(i));
        }
        Value::Object(o)
    }

    /// The rows for the status: slot, name, input, and whether it moved.
    pub fn rows(&self) -> Vec<Value> {
        SLOTS
            .iter()
            .zip(self.inputs)
            .map(|(s, i)| {
                json!({
                    "slot": s.id, "name": s.name, "does": s.does, "input": i,
                    "input_name": input(i).map(|x| x.name), "factory": s.factory,
                    "changed": i != s.factory,
                })
            })
            .collect()
    }

    /// Reads a map from `text`: the `slot: input` lines under `bindings:`.
    /// A slot the text does not name keeps its factory input; a line that
    /// names an unknown slot or input, or puts two slots on one input, is
    /// an error that names the line.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut inputs: [Option<&'static str>; 10] = [None; 10];
        let mut inside = false;
        for (n, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim_end();
            if line.trim().is_empty() {
                continue;
            }
            if !line.starts_with(' ') && !line.starts_with('\t') {
                inside = line.trim() == "bindings:";
                continue;
            }
            if !inside {
                continue;
            }
            let (key, value) = line
                .trim()
                .split_once(':')
                .ok_or_else(|| format!("line {}: expected `slot: input`", n + 1))?;
            let (key, value) = (key.trim(), value.trim());
            let at = SLOTS
                .iter()
                .position(|s| s.id == key)
                .ok_or_else(|| format!("line {}: no slot {key:?}", n + 1))?;
            let to = input(value).ok_or_else(|| format!("line {}: no input {value:?}", n + 1))?;
            inputs[at] = Some(to.id);
        }
        // A slot left out keeps its factory input, unless another slot took it.
        let mut map = Self { inputs: SLOTS.map(|s| s.factory) };
        for (i, set) in inputs.iter().enumerate() {
            if let Some(id) = set {
                map.inputs[i] = id;
            }
        }
        for (i, a) in map.inputs.iter().enumerate() {
            if map.inputs[i + 1..].contains(a) {
                return Err(format!("two slots are on {a}: each input drives one slot"));
            }
        }
        Ok(map)
    }

    /// `text` with its `bindings:` block replaced by this map, every other
    /// line and comment kept; a new file when `text` is empty.
    pub fn render(&self, text: &str) -> String {
        let block: Vec<String> = SLOTS
            .iter()
            .zip(self.inputs)
            .map(|(s, i)| format!("  {}: {i}", s.id))
            .collect();
        if text.trim().is_empty() {
            return format!(
                "# The VR button map: which Touch input drives each action.\n# Inputs: {}\nformat: 1\nbindings:\n{}\n",
                INPUTS.map(|i| i.id).join(", "),
                block.join("\n")
            );
        }
        let mut out = Vec::new();
        let mut skipping = false;
        let mut wrote = false;
        for line in text.lines() {
            let top = !line.starts_with(' ') && !line.starts_with('\t') && !line.trim().is_empty();
            if top {
                skipping = line.trim() == "bindings:";
                if skipping {
                    out.push(line.to_owned());
                    out.extend(block.iter().cloned());
                    wrote = true;
                    continue;
                }
            }
            if !skipping {
                out.push(line.to_owned());
            }
        }
        if !wrote {
            out.push("bindings:".into());
            out.extend(block);
        }
        out.join("\n") + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factory_map_is_the_headsets_own() {
        let m = KeyMap::default();
        assert_eq!(m.get("jump"), Some("a"));
        assert_eq!(m.get("fire"), Some("right_trigger"));
        assert_eq!(m.get("crouch_alt"), Some("left_stick"));
        assert!(m.is_factory());
        // Every input drives exactly one slot.
        for i in INPUTS {
            assert_eq!(SLOTS.iter().filter(|s| s.factory == i.id).count(), 1, "{}", i.id);
        }
    }

    #[test]
    fn a_rebind_swaps_with_the_slot_that_held_the_input() {
        let mut m = KeyMap::default();
        assert_eq!(m.bind("jump", "x").unwrap(), Some("flashlight"));
        assert_eq!((m.get("jump"), m.get("flashlight")), (Some("x"), Some("a")));
        assert!(m.changed("jump") && m.changed("flashlight") && !m.changed("fire"));
        assert_eq!(m.bind("jump", "x").unwrap(), None, "already there");
        assert!(m.bind("nope", "x").is_err() && m.bind("jump", "nope").is_err());
    }

    #[test]
    fn reset_puts_one_slot_or_all_back() {
        let mut m = KeyMap::default();
        m.bind("jump", "x").unwrap();
        m.bind("fire", "left_grip").unwrap();
        m.reset(Some("jump")).unwrap();
        assert_eq!((m.get("jump"), m.get("flashlight")), (Some("a"), Some("x")));
        assert!(m.changed("fire"));
        m.reset(None).unwrap();
        assert!(m.is_factory());
        assert!(m.reset(Some("nope")).is_err());
    }

    #[test]
    fn a_pad_sample_names_the_inputs_it_has_down() {
        let pad = VrPad { b: 1 | 32, edge: 512, rt: 0.9, lt: 0.2, ..Default::default() };
        assert_eq!(pressed(&pad), ["a", "right_grip", "right_stick", "right_trigger"]);
        assert!(pressed(&VrPad::default()).is_empty());
    }

    #[test]
    fn the_file_round_trips_and_keeps_what_else_it_holds() {
        let mut m = KeyMap::default();
        m.bind("jump", "x").unwrap();
        let fresh = m.render("");
        assert_eq!(KeyMap::parse(&fresh).unwrap(), m);
        let text = "# mine\nformat: 1\nbindings:\n  jump: b\nnotes: kept\n";
        let edited = m.render(text);
        assert!(edited.starts_with("# mine\nformat: 1\nbindings:\n"));
        assert!(edited.ends_with("notes: kept\n"));
        assert_eq!(KeyMap::parse(&edited).unwrap(), m);
        assert_eq!(edited.matches("jump:").count(), 1);
    }

    #[test]
    fn a_file_that_does_not_read_names_its_line() {
        assert!(KeyMap::parse("bindings:\n  jump: nowhere\n").unwrap_err().contains("line 2"));
        assert!(KeyMap::parse("bindings:\n  nothing: a\n").unwrap_err().contains("no slot"));
        assert!(KeyMap::parse("bindings:\n  jump: b\n").unwrap_err().contains("two slots"));
        assert!(KeyMap::parse("").unwrap().is_factory());
    }
}
