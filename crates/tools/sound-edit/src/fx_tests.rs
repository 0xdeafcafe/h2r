use super::*;

#[test]
fn a_chain_is_text_and_back() {
    let mut chain = Chain::from(vec![
        Effect::Gain { db: -3.0 },
        Effect::Reverse,
        Effect::Speed { factor: 2.0 },
    ]);
    chain.slots[0].on = false;
    let text = serde_yaml_ng::to_string(&chain).unwrap();
    assert_eq!(
        serde_yaml_ng::from_str::<Chain>(&text).unwrap(),
        chain,
        "{text}"
    );
    // What is left out has its default.
    let read: Chain = serde_yaml_ng::from_str("- effect: {kind: high_pass, hz: 120}").unwrap();
    assert_eq!(
        read,
        Chain::from(vec![Effect::HighPass {
            hz: 120.0,
            slope: 12
        }])
    );
    assert!(serde_yaml_ng::from_str::<Chain>("- effect: {kind: gain, db: 1, q: 2}").is_err());
}

#[test]
fn only_speed_changes_the_length_and_only_when_on() {
    let mut chain = Chain::from(vec![
        Effect::Speed { factor: 2.0 },
        Effect::Pitch { semitones: 7.0 },
        Effect::Reverse,
    ]);
    assert_eq!((chain.frames(1001), chain.reversed()), (501, true));
    chain.slot_mut(0).unwrap().on = false;
    chain.slot_mut(2).unwrap().on = false;
    assert_eq!((chain.frames(1001), chain.reversed()), (1001, false));
    assert_eq!((stretched(0, 2.0), stretched(1, 4.0)), (0, 1));
}

#[test]
fn settings_out_of_range_are_refused_by_place() {
    let mut chain = Chain::default();
    assert!(chain.insert(Effect::Speed { factor: 0.0 }, None).is_err());
    assert!(chain.insert(Effect::Gain { db: f64::NAN }, None).is_err());
    assert!(
        chain
            .insert(
                Effect::LowPass {
                    hz: 900.0,
                    slope: 13
                },
                None
            )
            .is_err()
    );
    assert!(chain.insert(Effect::Gain { db: 1.0 }, Some(1)).is_err());
    assert_eq!(chain.insert(Effect::Gain { db: 1.0 }, None), Ok(0));
    assert_eq!(chain.insert(Effect::Reverse, Some(0)), Ok(0));
    chain.slots[1].effect = Effect::Echo {
        delay_ms: 100.0,
        feedback: 1.0,
        mix: 0.5,
    };
    let e = chain.check().unwrap_err();
    assert!(e.starts_with("effect 1 (echo): feedback"), "{e}");
    chain.reorder(1, 0).unwrap();
    assert_eq!(chain.remove(1).unwrap().effect, Effect::Reverse);
}
