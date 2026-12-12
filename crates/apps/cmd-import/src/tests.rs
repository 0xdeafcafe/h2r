use super::*;

#[test]
fn fingerprint_preserves_the_installer_source_identity() {
    let mut scan = Scan {
        sources: vec![Source {
            kind: Kind::Halo1Pc,
            path: "disc/pc".into(),
            maps: vec!["a10".into()],
            bytes: 2048,
            mtime: 123,
        }],
        unknown: Vec::new(),
    };
    let original = scan.fingerprint();
    // Keep the fingerprint stable across the move out of the picker.
    assert_eq!(original, 0x6683a32fed257fab);
    scan.sources[0].mtime += 1;
    assert_ne!(scan.fingerprint(), original);
}

#[test]
fn every_installer_slug_round_trips_and_only_vista_is_unsupported() {
    for kind in Kind::ALL {
        assert_eq!(Kind::from_slug(kind.slug()), Some(kind));
        assert_eq!(kind.status() == Status::Unsupported, kind == Kind::Halo2Pc);
    }
}
