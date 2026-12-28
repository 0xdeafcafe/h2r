//! Lay out the two tags the movement registry reads, using the real
//! mark, reference and data fixups from the level build.
use h1_contract::physics::entry;
use sim_objects::steps::{Motion, StepHost};
use sim_tags::{Fault, TagBytes, TagLoc};
use tags::repo::{LooseTag, Value};

pub(super) const UNIT: u32 = 0xabcd0000;
const RECORD: u32 = 0xbeef0001;
pub(super) struct Host {
    unit: [u8; 4],
    bytes: Vec<u8>,
    entry: u32,
}
impl Host {
    pub(super) fn new(unit: &LooseTag, record: &LooseTag) -> Self {
        let root = &unit.tree().unwrap().nodes[0];
        let mut bytes = root.bytes.clone();
        let link = root
            .fields
            .iter()
            .find(|(at, v)| {
                *at as usize == entry::ID_AT && matches!(v,Value::Ref(k) if k==&record.key)
            })
            .unwrap();
        let at = link.0 as usize;
        bytes[at..at + 4].copy_from_slice(&RECORD.to_le_bytes());
        let offset = bytes.len();
        let nodes = &record.tree().unwrap().nodes;
        bytes.extend_from_slice(&nodes[0].bytes);
        for (at, value) in &nodes[0].fields {
            if let Value::Data(n) = value {
                let data = &nodes[*n as usize].bytes;
                let address = bytes.len() as u32;
                let at = offset + *at as usize;
                bytes[at..at + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
                bytes[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
                bytes.extend_from_slice(data);
            }
        }
        Self {
            bytes,
            entry: offset as u32,
            unit: unit.key.group.0,
        }
    }
}
impl TagBytes for Host {
    fn tag_count(&self) -> u32 {
        2
    }
    fn locate(&self, i: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(match i {
            0 => Some(TagLoc {
                datum: UNIT,
                group: self.unit,
                address: 0,
            }),
            1 => Some(TagLoc {
                datum: RECORD,
                group: entry::GROUP,
                address: self.entry,
            }),
            _ => None,
        })
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let p = at as usize;
        let n = buf.len();
        buf.copy_from_slice(
            self.bytes
                .get(p..p + n)
                .ok_or(Fault::Read { at, len: n as u32 })?,
        );
        Ok(())
    }
}
impl StepHost for Host {
    fn with_tags(&mut self, f: &mut dyn FnMut(&dyn TagBytes)) -> bool {
        f(self);
        true
    }
    fn store(&mut self, _: u16) -> Option<&mut dyn sim_world::Store> {
        None
    }
    fn motion(&mut self, _: u32) -> Option<Motion> {
        None
    }
    fn set_motion(&mut self, _: u32, _: &Motion) {}
    fn biped(&mut self, _: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
        None
    }
}
