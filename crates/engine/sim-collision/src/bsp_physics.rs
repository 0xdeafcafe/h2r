//! Bind a collision BSP to its embedded shape, MOPP collection and tree.

/// Ordered field assignments. The tree owns a reference to the collection,
/// so its initial construction and its final reference count are distinct.
#[derive(Clone, Copy)]
pub enum Assignment {
    Bsp(u32),
    ShapeUserData(u32),
    ShapeType,
    ShapeRefs(u16),
    CollectionUserData(u32),
    Child(u32),
    Code(u32),
    CollectionType,
    CollectionRefs(u16),
    InitialTreeRefs(u16),
    InitialTreeType,
    TreeUserData(u32),
    Collection(u32),
    TreeType,
    TreeRefs(u16),
}

pub trait PhysicsSlot {
    type Error;

    fn code(&mut self) -> Result<u32, Self::Error>;
    fn assign(&mut self, field: Assignment) -> Result<(), Self::Error>;
    fn select_tree(&mut self, _tree: u32) {}
    fn retain_collection(&mut self) -> Result<(), Self::Error>;
}

pub const TREE: u32 = 0x40;
pub const COLLECTION: u32 = 0x50;
const EMBEDDED_REFS: u16 = 128;

/// A BSP without surfaces leaves even the tag's MOPP block untouched.
pub fn fixup<S: PhysicsSlot>(
    slot: &mut S,
    shape: u32,
    bsp: u32,
    surface_count: i32,
) -> Result<(), S::Error> {
    use Assignment::*;
    if surface_count <= 0 {
        return Ok(());
    }

    let code = slot.code()?;
    slot.assign(Bsp(bsp))?;
    slot.assign(ShapeUserData(0))?;
    slot.assign(ShapeType)?;
    slot.assign(ShapeRefs(EMBEDDED_REFS))?;

    let collection = shape.wrapping_add(COLLECTION);
    if collection != 0 {
        slot.assign(CollectionUserData(0))?;
        slot.assign(Child(shape))?;
        slot.assign(Code(code))?;
        slot.assign(CollectionType)?;
        slot.assign(CollectionRefs(EMBEDDED_REFS))?;
    }
    let tree = shape.wrapping_add(TREE);
    slot.select_tree(tree);
    if tree != 0 {
        slot.assign(InitialTreeRefs(1))?;
        slot.assign(InitialTreeType)?;
        slot.assign(TreeUserData(0))?;
        slot.assign(Collection(collection))?;
        slot.retain_collection()?;
        slot.assign(TreeType)?;
        slot.assign(TreeRefs(EMBEDDED_REFS))?;
    }
    Ok(())
}
