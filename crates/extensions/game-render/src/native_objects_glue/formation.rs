//! A private opening may materialise a carrier and its load. Snapshot their clock with
//! each frame so an older view cannot pick up a newer tick's aircraft.
use super::{InstanceKey, Mutex, native_map_work};

static OPENING: Mutex<Option<Formation>> = Mutex::new(None);

#[derive(Clone, Copy)]
pub(super) struct Formation {
    epoch: u64,
    handle: InstanceKey,
    load: Option<InstanceKey>,
    progress: f32,
}

pub fn set_opening_formation(body: Option<(u32, f32)>, load: Option<u32>) {
    *OPENING.lock().unwrap_or_else(|e| e.into_inner()) = body.map(|(handle, progress)| Formation {
        epoch: native_map_work::generation(),
        handle: InstanceKey(handle),
        load: load.map(InstanceKey),
        progress,
    });
}

pub(super) fn snapshot() -> Option<Formation> {
    *OPENING.lock().unwrap_or_else(|e| e.into_inner())
}

impl Formation {
    pub(super) fn for_body(self, epoch: u64, handle: InstanceKey) -> Option<f32> {
        (self.epoch == epoch
            && (self.handle == handle || self.load == Some(handle))
            && (0.0..1.0).contains(&self.progress))
        .then_some(self.progress)
    }
}

#[test]
fn formation_is_bound_to_one_map_and_one_incarnation() {
    let handle = InstanceKey(0xe1290007);
    let cargo = InstanceKey(0xe1450008);
    let f = Formation {
        epoch: 11,
        handle,
        load: Some(cargo),
        progress: 0.4,
    };
    assert_eq!(f.for_body(11, cargo), Some(0.4));
    assert_eq!(f.for_body(11, InstanceKey(0xe1460008)), None);
    assert_eq!(f.for_body(12, cargo), None);
    assert_eq!(Formation { load: None, ..f }.for_body(11, cargo), None);
    assert_eq!(f.for_body(11, handle), Some(0.4));
    assert_eq!(f.for_body(11, InstanceKey(0xe1300007)), None);
    assert_eq!(f.for_body(12, handle), None);
    for progress in [-0.1, 1., f32::NAN] {
        assert_eq!(Formation { progress, ..f }.for_body(11, handle), None);
    }
}
