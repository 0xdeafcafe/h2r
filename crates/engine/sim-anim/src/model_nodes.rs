//! Model node lookup by string ID.

/// Model node names are string IDs. The node block is only needed for a
/// positive count, and a match stops the scan before the next record.
pub trait NodeNames {
    type Error;

    fn count(&mut self, model_index: u16) -> Result<i32, Self::Error>;
    fn open(&mut self) -> Result<(), Self::Error>;
    fn name(&mut self, index: u32) -> Result<u32, Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeSearch {
    NoModel,
    Empty,
    Exhausted(u32),
    Found(u32),
}

impl NodeSearch {
    pub fn index(self) -> i32 {
        match self {
            Self::Found(index) => index as i32,
            _ => -1,
        }
    }
}

pub fn find_node<N: NodeNames>(nodes: &mut N, model: u32, name: u32) -> Result<NodeSearch, N::Error> {
    if model == u32::MAX {
        return Ok(NodeSearch::NoModel);
    }
    let count = nodes.count(model as u16)?;
    if count <= 0 {
        return Ok(NodeSearch::Empty);
    }
    nodes.open()?;
    for index in 0..count as u32 {
        if nodes.name(index)? == name {
            return Ok(NodeSearch::Found(index));
        }
    }
    Ok(NodeSearch::Exhausted(count as u32))
}
