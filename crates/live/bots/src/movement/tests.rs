use super::*;

#[test]
fn halo_2_is_the_default_and_keeps_the_plain_name() {
    let p = MovementProfile::default();
    assert!(p.is_default());
    assert_eq!(p.keyed("lockout"), "lockout");
    assert_eq!(MovementProfile::new(0.0, f32::NAN, -1.0), p);
    // The measured jump rises 1.14.
    assert!((p.apex() - 1.14).abs() < 0.01, "{}", p.apex());
}

#[test]
// 2.2000001 is the point: float noise just past 2.2 must hash the same.
#[allow(clippy::excessive_precision)]
fn equal_profiles_share_a_file_and_distinct_ones_do_not() {
    let low = MovementProfile::new(2.2, 1.0, 2.0);
    let high = MovementProfile::new(4.0, 0.77, 2.0);
    assert_eq!(low.keyed("lockout"), MovementProfile::new(2.2, 1.0, 2.0).keyed("lockout"));
    // Float noise under a millimetre is the same profile.
    assert_eq!(low.hash(), MovementProfile::new(2.2000001, 1.0, 2.0).hash());
    assert_ne!(low.keyed("lockout"), high.keyed("lockout"));
    assert_ne!(low.keyed("lockout"), "lockout");
    assert!(low.keyed("lockout").starts_with("lockout-p"));
    assert_eq!(
        crate::cache::file_name_for("lockout", 0, &MovementProfile::default()),
        "lockout.0.bots"
    );
    let named = crate::cache::file_name_for("lockout", 1, &high);
    assert!(named.starts_with("lockout-p") && named.ends_with(".1.bots"), "{named}");
}

#[test]
fn a_stronger_jump_reaches_further_and_higher() {
    let (h2, high) = (MovementProfile::default(), MovementProfile::new(4.0, 0.77, 2.0));
    assert!(high.apex() > h2.apex() && high.reach() > h2.reach());
}

#[test]
fn the_shared_cache_keeps_a_directory_per_profile() {
    let key = content_hash::Sha256::of(b"map");
    let dir = std::path::Path::new("/shared");
    let own = crate::autonav::shared_cache::nav_path_for(dir, key, &MovementProfile::default());
    let other = crate::autonav::shared_cache::nav_path_for(dir, key, &MovementProfile::new(4.0, 0.77, 2.0));
    assert_ne!(own, other);
    assert_eq!(own.parent(), crate::autonav::shared_cache::nav_path_for(dir, key, &MovementProfile::new(3.08, 1.0, 2.0)).parent());
}

#[test]
fn a_non_halo_2_sandbox_selects_its_own_profile_and_file_key() {
    let plain = crate::cache::file_name_for("lockout", 0, &MovementProfile::default());
    for word in ["", "native", "halo2", "Halo2", "nonsense"] {
        assert!(MovementProfile::of_model(word, None).is_default(), "{word}");
    }
    let h1 = MovementProfile::of_model("halo1", None);
    assert!(!h1.is_default());
    assert_ne!(crate::cache::file_name_for("lockout", 0, &h1), plain);
    // Halo 1 jumps lower, under less gravity: a lower apex than Halo 2's.
    assert!(h1.apex() < MovementProfile::default().apex());
    // Halo 3 takes the match's table; unread, or equal to Halo 2's, it
    // shares Halo 2's files.
    assert!(MovementProfile::of_model("halo3", None).is_default());
    assert!(MovementProfile::of_model("halo3", Some((3.08, 1.0))).is_default());
    let h3 = MovementProfile::of_model("halo3", Some((4.0, 0.77)));
    assert!(!h3.is_default());
    assert_ne!(crate::cache::file_name_for("lockout", 0, &h3), plain);
    assert_ne!(
        crate::cache::file_name_for("lockout", 0, &h3),
        crate::cache::file_name_for("lockout", 0, &h1)
    );
}
