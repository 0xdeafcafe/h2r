//! Which Touch input drives each game action (docs/platform/input/input.md,
//! "Headset controllers"): the `controls` of the `vr-tuning` item. `foot` has
//! every action. A vehicle and two weapons at once each name only what they
//! have elsewhere, and take the rest from `foot`.
//!
//! `input_hands::headset` presses the actions, and Studio's VR page edits them.
//! The Menu button is the headset app's: Start and Back are not here.

use serde::{Deserialize, Serialize};

/// A button, trigger, grip or stick click of a Touch controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    A,
    B,
    X,
    Y,
    LeftGrip,
    RightGrip,
    LeftStick,
    RightStick,
    LeftTrigger,
    RightTrigger,
    /// The action is on no button.
    Nothing,
}

impl Input {
    /// Every input there is to press.
    pub const ALL: [Input; 10] = [
        Input::A,
        Input::B,
        Input::X,
        Input::Y,
        Input::LeftGrip,
        Input::RightGrip,
        Input::LeftStick,
        Input::RightStick,
        Input::LeftTrigger,
        Input::RightTrigger,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
            Self::X => "x",
            Self::Y => "y",
            Self::LeftGrip => "left_grip",
            Self::RightGrip => "right_grip",
            Self::LeftStick => "left_stick",
            Self::RightStick => "right_stick",
            Self::LeftTrigger => "left_trigger",
            Self::RightTrigger => "right_trigger",
            Self::Nothing => "nothing",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::LeftGrip => "Left grip",
            Self::RightGrip => "Right grip",
            Self::LeftStick => "Left stick click",
            Self::RightStick => "Right stick click",
            Self::LeftTrigger => "Left trigger",
            Self::RightTrigger => "Right trigger",
            Self::Nothing => "No button",
        }
    }

    pub fn parse(id: &str) -> Option<Input> {
        Self::ALL.into_iter().chain([Self::Nothing]).find(|i| i.id() == id)
    }
}

macro_rules! acts {
    ($($act:ident $field:ident $name:literal $does:literal $ships:ident;)*) => {
        /// Something a player does with a button.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Act { $($act,)* }

        impl Act {
            pub const ALL: [Act; [$(Act::$act),*].len()] = [$(Act::$act),*];

            pub fn id(self) -> &'static str {
                match self { $(Self::$act => stringify!($field),)* }
            }

            pub fn name(self) -> &'static str {
                match self { $(Self::$act => $name,)* }
            }

            /// What it does in the game, as a sentence goes on.
            pub fn does(self) -> &'static str {
                match self { $(Self::$act => $does,)* }
            }
        }

        /// The input each action is on.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct Keys { $(pub $field: Input,)* }

        impl Default for Keys {
            fn default() -> Self {
                Self { $($field: Input::$ships,)* }
            }
        }

        impl Keys {
            pub fn get(&self, act: Act) -> Input {
                match act { $(Act::$act => self.$field,)* }
            }

            pub fn put(&mut self, act: Act, input: Input) {
                match act { $(Act::$act => self.$field = input,)* }
            }
        }

        /// What one place has elsewhere than `foot`.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct Own { $(#[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<Input>,)* }

        impl Own {
            pub fn get(&self, act: Act) -> Option<Input> {
                match act { $(Act::$act => self.$field,)* }
            }

            pub fn put(&mut self, act: Act, input: Option<Input>) {
                match act { $(Act::$act => self.$field = input,)* }
            }
        }
    };
}

acts! {
    Jump jump "Jump" "jump" A;
    Reload reload "Reload, use" "reload, use or pick up" B;
    Fire fire "Fire" "fire" RightGrip;
    Melee melee "Melee" "hit with the weapon" RightTrigger;
    Zoom zoom "Zoom" "zoom" RightStick;
    Grenade grenade "Grenade" "throw a grenade, or fire the left weapon of two" LeftGrip;
    SwitchWeapon switch_weapon "Switch weapon" "switch weapons, or hold to pick up a second one" LeftTrigger;
    Flashlight flashlight "Flashlight" "flashlight, or active camouflage" X;
    SwitchGrenades switch_grenades "Grenade type" "change the grenade type" Y;
    Crouch crouch "Crouch" "crouch" LeftStick;
}

impl Act {
    pub fn parse(id: &str) -> Option<Act> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// Where the player is, as far as the buttons go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Foot,
    /// In any seat of a vehicle, or at a turret.
    Vehicle,
    /// On foot with a weapon in each hand.
    Dual,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Foot, Place::Vehicle, Place::Dual];

    pub fn id(self) -> &'static str {
        match self {
            Self::Foot => "foot",
            Self::Vehicle => "vehicle",
            Self::Dual => "dual",
        }
    }

    pub fn parse(id: &str) -> Option<Place> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

/// The whole map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub foot: Keys,
    pub vehicle: Own,
    pub dual: Own,
}

impl Controls {
    /// The buttons in force at `place`.
    pub fn at(&self, place: Place) -> Keys {
        let own = match place {
            Place::Foot => return self.foot,
            Place::Vehicle => &self.vehicle,
            Place::Dual => &self.dual,
        };
        let mut keys = self.foot;
        for act in Act::ALL {
            if let Some(input) = own.get(act) {
                keys.put(act, input);
            }
        }
        keys
    }

    /// Whether `place` has `act` on a button of its own.
    pub fn is_own(&self, place: Place, act: Act) -> bool {
        match place {
            Place::Foot => false,
            Place::Vehicle => self.vehicle.get(act).is_some(),
            Place::Dual => self.dual.get(act).is_some(),
        }
    }

    /// Put `act` on `input` at `place`. A place that ends up with what `foot`
    /// has names it no longer.
    pub fn put(&mut self, place: Place, act: Act, input: Input) {
        let same = self.foot.get(act) == input;
        let own = (!same).then_some(input);
        match place {
            Place::Foot => self.foot.put(act, input),
            Place::Vehicle => self.vehicle.put(act, own),
            Place::Dual => self.dual.put(act, own),
        }
    }

    /// Put `act` on `input`, and what was there on the button it leaves.
    /// The actions that went there.
    pub fn swap(&mut self, place: Place, act: Act, input: Input) -> Vec<Act> {
        let keys = self.at(place);
        let from = keys.get(act);
        if from == input {
            return Vec::new();
        }
        let there = if input == Input::Nothing { Vec::new() } else { keys.on(input) };
        self.put(place, act, input);
        for other in &there {
            self.put(place, *other, from);
        }
        there
    }

    /// `act` at `place` as it is shipped: where `foot` has it, or on foot
    /// where the headset ships it.
    pub fn reset(&mut self, place: Place, act: Act) {
        match place {
            Place::Foot => self.foot.put(act, Keys::default().get(act)),
            Place::Vehicle => self.vehicle.put(act, None),
            Place::Dual => self.dual.put(act, None),
        }
    }
}

impl Keys {
    /// What `input` does.
    pub fn on(&self, input: Input) -> Vec<Act> {
        Act::ALL.into_iter().filter(|a| self.get(*a) == input).collect()
    }

    /// The buttons that do more than one thing at once.
    pub fn clashes(&self) -> Vec<(Input, Vec<Act>)> {
        Input::ALL.into_iter().map(|i| (i, self.on(i))).filter(|(_, acts)| acts.len() > 1).collect()
    }

    /// The actions nothing does.
    pub fn off(&self) -> Vec<Act> {
        self.on(Input::Nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_input_ships_with_one_action() {
        let keys = Keys::default();
        assert!(Input::ALL.into_iter().all(|i| keys.on(i).len() == 1));
        assert!(keys.clashes().is_empty() && keys.off().is_empty());
        for i in Input::ALL {
            assert_eq!(Input::parse(i.id()), Some(i));
            // `y` is written in quotes.
            assert_eq!(serde_yaml_ng::to_string(&i).unwrap().trim().trim_matches('\''), i.id(), "the file has the same word");
        }
        assert!(Act::ALL.into_iter().all(|a| Act::parse(a.id()) == Some(a)));
        assert!(Place::ALL.into_iter().all(|p| Place::parse(p.id()) == Some(p)));
    }

    #[test]
    fn a_vehicle_has_the_buttons_of_foot_but_for_its_own() {
        let mut c = Controls::default();
        c.put(Place::Vehicle, Act::Jump, Input::LeftStick);
        assert_eq!(c.at(Place::Vehicle).get(Act::Jump), Input::LeftStick);
        assert_eq!(c.at(Place::Foot).get(Act::Jump), Input::A);
        assert_eq!(c.at(Place::Vehicle).clashes(), [(Input::LeftStick, vec![Act::Jump, Act::Crouch])]);
        assert!(c.is_own(Place::Vehicle, Act::Jump) && !c.is_own(Place::Dual, Act::Jump));
        // What foot moves, the vehicle follows, but for that one.
        c.put(Place::Foot, Act::Fire, Input::RightTrigger);
        assert_eq!(c.at(Place::Vehicle).get(Act::Fire), Input::RightTrigger);
        c.put(Place::Vehicle, Act::Jump, Input::A);
        assert_eq!(c.vehicle, Own::default(), "as on foot is no setting of its own");
    }

    #[test]
    fn a_swap_leaves_no_clash_and_goes_back() {
        let mut c = Controls::default();
        assert_eq!(c.swap(Place::Foot, Act::Fire, Input::RightTrigger), [Act::Melee]);
        assert_eq!((c.foot.get(Act::Fire), c.foot.get(Act::Melee)), (Input::RightTrigger, Input::RightGrip));
        assert!(c.foot.clashes().is_empty());
        assert!(c.swap(Place::Foot, Act::Fire, Input::RightTrigger).is_empty(), "it is there");
        c.swap(Place::Foot, Act::Fire, Input::RightGrip);
        assert_eq!(c, Controls::default());
        assert!(c.swap(Place::Foot, Act::Zoom, Input::Nothing).is_empty());
        assert_eq!(c.foot.off(), [Act::Zoom]);
        c.reset(Place::Foot, Act::Zoom);
        assert_eq!(c, Controls::default());
    }

    #[test]
    fn a_file_names_only_what_it_changes() {
        let c: Controls = serde_yaml_ng::from_str("foot:\n  fire: right_trigger\nvehicle:\n  jump: nothing\n").unwrap();
        assert_eq!((c.foot.fire, c.foot.jump, c.vehicle.jump), (Input::RightTrigger, Input::A, Some(Input::Nothing)));
        assert!(serde_yaml_ng::from_str::<Controls>("foot:\n  fly: a\n").is_err());
        assert!(serde_yaml_ng::from_str::<Controls>("foot:\n  fire: c\n").is_err());
        assert_eq!(serde_yaml_ng::from_str::<Controls>(&serde_yaml_ng::to_string(&c).unwrap()).unwrap(), c);
    }
}
