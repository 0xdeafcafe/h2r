//! A session over the fixture's trigger volumes: read, picked through the
//! layers and framed.
use crate::geometry::{Ray, add};
use crate::volumes::{Holder, VolumeKind, Volumes};

/// The invented map's two volumes, kill trigger and BSP switch read
/// back through the scenario, and a session picks and frames them.
#[test]
fn the_fixture_volumes_read_pick_and_frame() {
    use crate::fixture::{self, VOLUMES};
    use crate::layers::{LayerId, Layers};
    use crate::{MapSource, Scenario, Session};

    let bytes = fixture::fixture_with_volumes();
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes.clone())).unwrap();
    let volumes = Scenario::read(&mut map).unwrap().volumes;
    assert_eq!(volumes.error, None);
    assert_eq!(volumes.triggers.len(), 2);
    for (v, (origin, forward, size)) in volumes.triggers.iter().zip(VOLUMES) {
        assert_eq!(v.frame.origin, origin);
        assert_eq!(v.frame.forward, forward);
        assert_eq!(v.frame.size, size);
        assert!(v.in_world());
    }
    assert_eq!(volumes.holders(1), [Holder::Kill(0)]);
    assert_eq!(
        volumes.holders(0),
        [Holder::BspSwitch {
            index: 0,
            from: 0,
            to: 1
        }]
    );
    // The plain fixture has none, and reads as before.
    let mut plain = map::Map::from_reader(std::io::Cursor::new(fixture::fixture())).unwrap();
    assert_eq!(
        Scenario::read(&mut plain).unwrap().volumes,
        Volumes::default()
    );

    let dir =
        std::env::temp_dir().join(format!("scenario-edit-volumes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("volumes.map");
    std::fs::write(&path, &bytes).unwrap();
    let mut ed = Session::new();
    ed.build_scenes = false;
    ed.open(MapSource::file(&path)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // Straight down through the turned box's middle.
    let kill = volumes.triggers[1].frame.center().unwrap();
    let ray = Ray {
        origin: add(kill, [0.0, 0.0, 50.0]),
        dir: [0.0, 0.0, -1.0],
    };
    let mut layers = Layers::default();
    assert_eq!(ed.pick_volume(&ray, &layers), None, "hidden by default");
    LayerId::VOLUMES.into_iter().for_each(|id| layers.set(id, true));
    assert_eq!(ed.pick_volume(&ray, &layers), Some(1));
    layers.set(LayerId::Volume(VolumeKind::Trigger), false);
    assert_eq!(
        ed.pick_volume(&ray, &layers),
        Some(1),
        "the Kill layer still shows it"
    );
    layers.set(LayerId::Volume(VolumeKind::Kill), false);
    assert_eq!(
        ed.pick_volume(&ray, &layers),
        None,
        "a hidden volume is not picked"
    );

    layers.set_solo(Some(LayerId::Volume(VolumeKind::Kill)));
    assert_eq!(ed.pick_volume(&ray, &layers), Some(1));
    assert_eq!(ed.pick_filtered_volume(&ray, &layers, |i| i != 1), None);
    layers.set_solo(Some(LayerId::SpawnPoints));
    assert_eq!(ed.pick_volume(&ray, &layers), None);
    layers.set_solo(None);
    assert_eq!(ed.pick_volume(&ray, &layers), None);

    ed.select(Some((crate::BlockKind::Weapons, 0)));
    ed.select_volume(Some(1));
    assert_eq!(ed.selected(), None, "a volume replaces the placements");
    assert_eq!(ed.selected_volume(), Some(1));
    let (centre, radius) = ed.selection_sphere().unwrap();
    assert_eq!(centre, kill);
    assert!((radius - volumes.triggers[1].frame.radius()).abs() < 1e-6);
    ed.select(Some((crate::BlockKind::Weapons, 0)));
    assert_eq!(
        ed.selected_volume(),
        None,
        "a placement replaces the volume"
    );
}
