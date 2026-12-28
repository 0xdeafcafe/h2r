//! Which buttons of the Touch controllers a pad sample of the game
//! (`vr.hands`) has down, for the VR page's "press it on the controller"
//! (docs/apps/studio/design/vr.md, "Controls"). What each button does is
//! `workspace::vr_tuning::Controls`.
use agent_proto_vr::VrPad;
use workspace::vr_tuning::Input;

/// The trigger depth at which a trigger counts as pressed.
const TRIGGER_DOWN: f32 = 0.7;

/// The `pad.b` bit of an input; none for a trigger, which is read by how
/// far it is pulled.
fn bit(input: Input) -> Option<u16> {
    Some(match input {
        Input::A => 1,
        Input::B => 2,
        Input::X => 4,
        Input::Y => 8,
        Input::LeftGrip => 16,
        Input::RightGrip => 32,
        Input::LeftStick => 256,
        Input::RightStick => 512,
        Input::LeftTrigger | Input::RightTrigger | Input::Nothing => return None,
    })
}

/// The inputs `pad` has down, or had since the last read.
pub fn pressed(pad: &VrPad) -> Vec<Input> {
    let bits = pad.b | pad.edge;
    let down = |input: &Input| match input {
        Input::LeftTrigger => pad.lt >= TRIGGER_DOWN,
        Input::RightTrigger => pad.rt >= TRIGGER_DOWN,
        other => bit(*other).is_some_and(|b| bits & b != 0),
    };
    Input::ALL.into_iter().filter(down).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_sample_names_the_inputs_it_has_down() {
        let pad = VrPad { b: 1 | 256, edge: 32, lt: 0.2, rt: 0.9, ..VrPad::default() };
        assert_eq!(pressed(&pad), [Input::A, Input::RightGrip, Input::LeftStick, Input::RightTrigger]);
        assert!(pressed(&VrPad::default()).is_empty());
        let all: Vec<u16> = Input::ALL.into_iter().filter_map(bit).collect();
        assert_eq!(all.iter().fold(0, |a, b| a | b).count_ones() as usize, all.len(), "each has a bit of its own");
    }
}
