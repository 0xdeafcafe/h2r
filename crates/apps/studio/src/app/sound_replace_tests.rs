use super::*;

#[test]
fn a_trim_is_written_only_when_it_cuts_something() {
    assert_eq!(trim(0.0, None, 1000.0), Ok(None));
    assert_eq!(trim(0.0, Some(1000.0), 1000.0), Ok(None));
    assert_eq!(
        trim(100.0, Some(600.0), 1000.0),
        Ok(Some(Edit::Trim { start_ms: 100.0, end_ms: Some(600.0) }))
    );
    assert_eq!(
        trim(100.0, Some(5000.0), 1000.0),
        Ok(Some(Edit::Trim { start_ms: 100.0, end_ms: None }))
    );
    assert!(trim(1000.0, None, 1000.0).is_err());
    assert!(trim(500.0, Some(400.0), 1000.0).is_err());
    assert!(trim(-1.0, None, 1000.0).is_err());
}

#[test]
fn mouth_ticks_round_up_at_30_hz() {
    assert_eq!(mouth_ticks(0), 0);
    assert_eq!(mouth_ticks(1000), 30);
    assert_eq!(mouth_ticks(1010), 31);
    assert_eq!(replace_label("snd!:a\\b"), "replace snd!:a\\b");
}
