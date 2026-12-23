//! The transform setters and getters as typed kernels (docs/engine/sim-world/
//! sim-world-design.md, "How a kind's entries install"; the guest contract
//! is docs/engine/sim-objects/object-update.md, "Slice 4 bodies"):
//!
//! | Kernel | Retail | Callouts |
//! |---|---|---|
//! | [`world_position`] | `b9dd0 (object: eax, out: esi) -> eax` | none |
//! | [`world_basis`] | `b9fc0 (object: eax, forward: esi, up: edi)` | none |
//! | [`root_velocity`] | `ba1d0 (object: eax, linear: ecx, angular: stack 0)`, `ret 4` | `1d09d0`, `1d0ad0` |
//! | [`set_velocity`] | `b7740 (object: eax, linear: ecx, angular: edi, quiet: stack 0)`, `ret 4` | `b58c0` |
//! | [`set_transform`] | `b7430`, nine stack words, `ret 24` | `b87b0`, `b58c0`, `1c4a80`, `bd020`, `b8600` |
//!
//! Each reads and writes the object's body through typed fields
//! ([`ObjectMemory::field`], [`ObjectCore`]'s names) and a parent's node
//! matrix through [`ObjectMemory::node_matrix`]; vectors the caller hands
//! in or out by pointer are words of guest memory, read and written in
//! retail's order. The float operations are retail's scalar SSE in
//! retail's order, operand for operand, on [`Sse`] (the game's MXCSR,
//! `0x1f80`): a point through a node matrix is `(m_z·z + m_y·y) + m_x·x
//! (+ t)` per component ([`rows`]), after the scale step when the
//! matrix's scale is not exactly 1.0 ([`scaled`]).
//!
//! The guest functions the kernels still call are [`TransformHost`]'s
//! methods, each named by its address:
//!
//! - `1d09d0` and `1d0ad0` answer a rigid body's linear and angular
//!   velocity from the physics world, which is still the guest's (H1).
//! - `b58c0` marks a replication entity's dirty bits; it belongs to the
//!   network stack.
//! - `b87b0` and `b8600` take an object out of the spatial partition and
//!   put it back, the partition being the guest's (W1).
//! - `1c4a80` tells the physics a moved object's shape (H1); `bd020`
//!   refreshes the node matrices and bounds after a move (the pose,
//!   slice 4's post-update shell).
//!
//! The bounds update `bdef0` uses the same host ([`crate::bounds::update`]).

use guest_layout::datum::layout::{DATA, MAXIMUM_COUNT};
use guest_layout::{Datum, Field, MAX_FIELD, ObjectHeader, Off, points};

use crate::bounds::NodeMatrix;
use crate::object_core::{ObjectCore, PhysicsComponent};
use crate::sse::Sse;

/// The "no object" handle and the "no component" index.
pub const NONE: u32 = u32::MAX;

/// The image addresses the kernels read and the guest functions they call.
pub mod addr {
    /// `[45dbc0]`: the 1.0 a matrix's scale is compared with.
    pub const ONE: u32 = 0x0045_dbc0;
    /// `[45e4ac]`, `[45dffc]`: the world bounds an unparented position must
    /// lie inside (each component, `comiss`).
    pub const WORLD_LOW: u32 = 0x0045_e4ac;
    pub const WORLD_HIGH: u32 = 0x0045_dffc;
    /// `[4687a4]`: a pointer to the zero vector `ba1d0` answers for an
    /// object riding an early mover.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    /// `[51e9b8]`: the physics components (`+44` their data, `0xa0` bytes
    /// each; `+18` the rigid body index, signed, below the count at `+74`).
    pub const COMPONENTS: u32 = guest_layout::points::PHYSICS_COMPONENTS.base;
    /// `1d09d0`, `1d0ad0` (`eax` index, `edx` record, `ecx` out; `ret`).
    pub const RIGID_LINEAR: u32 = 0x001d_09d0;
    pub const RIGID_ANGULAR: u32 = 0x001d_0ad0;
    /// `b58c0 (entity, bits)`, `ret 8`.
    pub const REPLICATION_DIRTY: u32 = 0x000b_58c0;
    /// `b87b0 (object)`, `ret 4`; `b8600 (object, flag)`, `ret 8`.
    pub const DISCONNECT: u32 = 0x000b_87b0;
    pub const CONNECT: u32 = 0x000b_8600;
    /// `1c4a80 (eax object, stack: no position, value)`, `ret 8`; both
    /// stack words are read as bytes.
    pub const NOTIFY: u32 = 0x001c_4a80;
    /// `bd020 (object)`, `ret 4`.
    pub const REFRESH: u32 = 0x000b_d020;
}

/// The guest functions [`root_velocity`] calls.
pub const ROOT_VELOCITY_CALLS: &[u32] = &[addr::RIGID_LINEAR, addr::RIGID_ANGULAR];
/// The guest functions [`set_velocity`] calls.
pub const SET_VELOCITY_CALLS: &[u32] = &[addr::REPLICATION_DIRTY];
/// The guest functions [`set_transform`] calls.
pub const SET_TRANSFORM_CALLS: &[u32] =
    &[addr::DISCONNECT, addr::REPLICATION_DIRTY, addr::NOTIFY, addr::REFRESH, addr::CONNECT];

/// `b58c0`'s bits: the position, the basis, the linear and the angular
/// velocity.
pub const DIRTY_POSITION: u32 = 2;
pub const DIRTY_BASIS: u32 = 4;
pub const DIRTY_LINEAR: u32 = 0x10;
pub const DIRTY_ANGULAR: u32 = 0x20;

/// A vector field read and written as its three words, bit for bit.
const fn words(f: Off<[f32; 3]>) -> Off<[u32; 3]> {
    Off::new(f.offset)
}

/// Body `+64`: the position (parent-relative when parented).
pub const POSITION: Off<[u32; 3]> = words(ObjectCore::POSITION);
/// Body `+70` and `+7c`: the forward and up vectors.
pub const FORWARD: Off<[u32; 3]> = words(ObjectCore::FORWARD);
pub const UP: Off<[u32; 3]> = words(ObjectCore::UP);
/// Body `+88`: the linear velocity.
pub const VELOCITY: Off<[u32; 3]> = words(ObjectCore::VELOCITY);
/// Body `+94`: the angular velocity (no core field names it yet).
pub const ANGULAR_VELOCITY: Off<[u32; 3]> = Off::new(0x94);
/// Body `+c1`: bit 0, the object rides an early mover.
pub const MOVER_FLAGS: Off<u8> = Off::new(0xc1);
/// A node matrix's bytes.
pub const NODE_MATRIX_BYTES: u32 = 0x34;

/// What the kernels read and write: object bodies by handle, a node
/// matrix, and the guest's other memory (the image's constants, the
/// vectors handed in by pointer, the physics components).
///
/// A host over guest memory implements the two byte accesses and keeps the
/// rest: bodies are found as retail finds them (`[[4e0300] + 44] + 12 ×
/// (handle & ffff) + 8`, salt not compared). A host that holds the bodies
/// as records overrides [`ObjectMemory::field`], [`ObjectMemory::set_field`]
/// and [`ObjectMemory::node_matrix`].
pub trait ObjectMemory {
    /// `out.len()` bytes of guest memory at `addr`.
    fn read_bytes(&self, addr: u32, out: &mut [u8]);
    /// Writes `bytes` at `addr`.
    fn write_bytes(&mut self, addr: u32, bytes: &[u8]);

    fn read32(&self, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        self.read_bytes(addr, &mut b);
        u32::from_le_bytes(b)
    }
    fn write32(&mut self, addr: u32, v: u32) {
        self.write_bytes(addr, &v.to_le_bytes());
    }
    /// The three words at `addr`, read first to last.
    fn vector(&self, addr: u32) -> [u32; 3] {
        let mut b = [0u8; 12];
        self.read_bytes(addr, &mut b);
        std::array::from_fn(|i| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]))
    }
    /// Writes three words at `addr`, first to last.
    fn put_vector(&mut self, addr: u32, v: [u32; 3]) {
        let mut b = [0u8; 12];
        for (i, w) in v.iter().enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.write_bytes(addr, &b);
    }

    /// Whether `object`'s slot lies inside the object array
    /// (`[[4e0300] + 20]` slots). Retail never asks; `b7740` does so as
    /// not to write through a garbage handle.
    fn slot_in_range(&self, object: u32) -> bool {
        let array = self.read32(points::OBJECTS.base);
        u32::from(Datum(object).index()) < self.read32(array.wrapping_add(MAXIMUM_COUNT))
    }
    /// Where `object`'s body is in guest memory.
    fn body_addr(&self, object: u32) -> u32 {
        let array = self.read32(points::OBJECTS.base);
        let data = self.read32(array.wrapping_add(DATA));
        let header = data.wrapping_add(u32::from(Datum(object).index()) * ObjectHeader::SIZE);
        self.read_field(header, ObjectHeader::BODY)
    }
    /// Resolve a component handle in the shared physics pool.
    fn component_addr(&self, handle: u32) -> u32 {
        let data = self.read32(self.read32(addr::COMPONENTS).wrapping_add(DATA));
        PhysicsComponent::address(data, handle)
    }
    /// One field of `object`'s body.
    fn field<T: Field>(&self, object: u32, field: Off<T>) -> T {
        self.read_field(self.body_addr(object), field)
    }
    /// Read a typed field from a body or definition already located in memory.
    fn read_field<T: Field>(&self, base: u32, field: Off<T>) -> T {
        let mut b = [0u8; MAX_FIELD];
        let b = &mut b[..T::SIZE];
        self.read_bytes(field.at(base), b);
        T::decode(b)
    }
    /// Sets one field of `object`'s body.
    fn set_field<T: Field>(&mut self, object: u32, field: Off<T>, v: T) {
        let mut b = [0u8; MAX_FIELD];
        let b = &mut b[..T::SIZE];
        v.encode(b);
        let at = self.body_addr(object).wrapping_add(field.offset);
        self.write_bytes(at, b);
    }
    /// `object`'s node matrix `node`: at its body plus its signed nodes
    /// offset (`+116`) plus `node × 34`, all wrapping, as `b9dd0` sums it.
    fn node_matrix(&self, object: u32, node: i8) -> NodeMatrix {
        let nodes = self.field(object, ObjectCore::NODES_OFFSET);
        let at = node_matrix_addr(self.body_addr(object), nodes, node);
        let mut b = [0u8; NODE_MATRIX_BYTES as usize];
        self.read_bytes(at, &mut b);
        NodeMatrix::from_words(std::array::from_fn(|i| {
            u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
        }))
    }
}

/// The address of node matrix `node` of the body at `body` whose nodes
/// lie at the signed offset `nodes`.
pub fn node_matrix_addr(body: u32, nodes: i16, node: i8) -> u32 {
    let node = (i32::from(node).wrapping_mul(NODE_MATRIX_BYTES as i32)) as u32;
    body.wrapping_add(node).wrapping_add(i32::from(nodes) as u32)
}

/// The guest functions the transform and bounds kernels still call.
#[allow(async_fn_in_trait)]
pub trait TransformHost: ObjectMemory {
    /// `1d09d0` ([`addr::RIGID_LINEAR`]) or `1d0ad0`
    /// ([`addr::RIGID_ANGULAR`]): `eax` the rigid body index, `edx` the
    /// component record, `ecx` `out` (three words it fills).
    async fn rigid_velocity(&mut self, target: u32, index: u32, record: u32, out: u32);
    /// `b58c0 (entity, bits)`.
    async fn replication_dirty(&mut self, entity: u32, bits: u32);
    /// `b87b0 (object)`: out of the spatial partition.
    async fn disconnect(&mut self, object: u32);
    /// `b8600 (object, flag)`: back into it.
    async fn connect(&mut self, object: u32, flag: u32);
    /// `1c4a80 (eax object, stack: no position, value)`.
    async fn notify(&mut self, object: u32, no_position: bool, value: u32);
    /// `bd020 (object)`: the pose and bounds refresh.
    async fn refresh(&mut self, object: u32);
    /// `1d44f0 (record, &centre, &radius) -> al` (`bdef0`'s crate sphere):
    /// whether the component answered, having written the sphere through
    /// the two pointers (body `+30` and `+3c`).
    async fn component_sphere(&mut self, record: u32, centre: u32, radius: u32) -> bool;
}

fn f(w: u32) -> f32 {
    f32::from_bits(w)
}

/// The scale step before a point transform: `ucomiss scale, [ONE]; lahf;
/// test ah, 44h; jnp`. Anything but exactly equal (unordered too)
/// multiplies each component by the scale (`mulss xmm3, xmmN`, the scale
/// the first operand).
pub fn scaled(s: &mut Sse, m: &NodeMatrix, v: [u32; 3], one: u32) -> [u32; 3] {
    if s.differs(f(m.scale), f(one)) {
        v.map(|x| s.mul(f(m.scale), f(x)).to_bits())
    } else {
        v
    }
}

/// `v` through the rows of `m`: rows 0 and 1 are `(up·z + left·y) +
/// forward·x`, row 2 forms the three products first (`xmm3`, `xmm2`,
/// `xmm1`) and sums them in the same order; with `translate`, each adds the
/// translation (a point), without it a vector.
pub fn rows(s: &mut Sse, m: &NodeMatrix, v: [u32; 3], translate: bool) -> [u32; 3] {
    let [x, y, z] = v.map(f);
    let mut out = [0u32; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let zz = s.mul(f(m.up[i]), z);
        let yy = s.mul(f(m.left[i]), y);
        let row = if i < 2 {
            let zy = s.add(zz, yy);
            let xx = s.mul(f(m.forward[i]), x);
            s.add(zy, xx)
        } else {
            let xx = s.mul(f(m.forward[i]), x);
            let zy = s.add(zz, yy);
            s.add(zy, xx)
        };
        let row = if translate { s.add(row, f(m.translation[i])) } else { row };
        *o = row.to_bits();
    }
    out
}

/// `b9dd0`'s answer: an unparented object's position (body `+64`), or a
/// child's through its parent's node matrix `(i8) body[+18]`, scaled when
/// the matrix scale is not 1.
pub fn world_position_of<H: ObjectMemory>(h: &H, object: u32) -> [u32; 3] {
    let parent = h.field(object, ObjectCore::PARENT).raw();
    let local = h.field(object, POSITION);
    if parent == NONE {
        return local;
    }
    let m = h.node_matrix(parent, h.field(object, ObjectCore::PARENT_NODE));
    let mut s = Sse::new();
    let v = scaled(&mut s, &m, local, h.read32(addr::ONE));
    rows(&mut s, &m, v, true)
}

/// `b9dd0 (object: eax, out: esi) -> eax`: [`world_position_of`] written
/// at `out`; the entry answers `out` in `eax`.
pub fn world_position<H: ObjectMemory>(h: &mut H, object: u32, out: u32) {
    let v = world_position_of(h, object);
    h.put_vector(out, v);
}

/// `b9fc0 (object: eax, forward: esi, up: edi)`: the forward (body `+70`)
/// and up (`+7c`) vectors, rotated through the parent's node matrix when
/// parented (no translation, no scale). A null output is skipped; the
/// forward is written before the up vector is read.
pub fn world_basis<H: ObjectMemory>(h: &mut H, object: u32, forward: u32, up: u32) {
    let parent = h.field(object, ObjectCore::PARENT).raw();
    if parent == NONE {
        for (out, field) in [(forward, FORWARD), (up, UP)] {
            if out != 0 {
                let v = h.field(object, field);
                h.put_vector(out, v);
            }
        }
        return;
    }
    let m = h.node_matrix(parent, h.field(object, ObjectCore::PARENT_NODE));
    let mut s = Sse::new();
    for (out, field) in [(forward, FORWARD), (up, UP)] {
        if out != 0 {
            let v = h.field(object, field);
            let v = rows(&mut s, &m, v, false);
            h.put_vector(out, v);
        }
    }
}

/// `ba1d0 (object: eax, linear: ecx, angular: stack 0)`: the root
/// ancestor's velocities (the parent chain `+14` walked up). With a
/// physics component (`+b4`) whose rigid body index (record `+18`,
/// signed) is below its count (`+74`), each requested vector is the rigid
/// body's (`1d09d0`, `1d0ad0`), or the zero vector at `[4687a4]` when the
/// root rides an early mover (`+c1` bit 0); otherwise body `+88` and
/// `+94`. A null output is skipped.
pub async fn root_velocity<H: TransformHost>(h: &mut H, object: u32, linear: u32, angular: u32) {
    if object == NONE {
        // Retail reads slot `ffff` of the array, past its end.
        return logging::gap!((), "ba1d0: no object (retail reads slot 0xffff); velocities not written");
    }
    let mut root = object;
    loop {
        let parent = h.field(root, ObjectCore::PARENT).raw();
        if parent == NONE {
            break;
        }
        root = parent;
    }
    let component = h.field(root, ObjectCore::PHYSICS);
    if component != NONE {
        let record = h.component_addr(component);
        let index = h.read_field(record, PhysicsComponent::NAMED_BODY);
        if index >= 0 && i32::from(index) < h.read_field(record, PhysicsComponent::COUNT) {
            let index = i32::from(index) as u32;
            let attached = h.field(root, MOVER_FLAGS) & 1 != 0;
            for (out, target) in [(linear, addr::RIGID_LINEAR), (angular, addr::RIGID_ANGULAR)] {
                if out == 0 {
                    continue;
                }
                if attached {
                    let zero = h.read32(addr::ZERO_VECTOR);
                    let v = h.vector(zero);
                    h.put_vector(out, v);
                } else {
                    h.rigid_velocity(target, index, record, out).await;
                }
            }
            return;
        }
    }
    for (out, field) in [(linear, VELOCITY), (angular, ANGULAR_VELOCITY)] {
        if out != 0 {
            let v = h.field(root, field);
            h.put_vector(out, v);
        }
    }
}

/// `b7740 (object: eax, linear: ecx, angular: edi, quiet: stack 0)`: each
/// non-null vector to body `+88` / `+94` and, unless `quiet`, the
/// replication entity (`+d4`) marked dirty (`b58c0(entity, 10 | 20)`).
pub async fn set_velocity<H: TransformHost>(h: &mut H, object: u32, linear: u32, angular: u32, quiet: bool) {
    if !h.slot_in_range(object) {
        // Retail's callers never pass a handle outside the array.
        return logging::gap!((), "b7740: object handle {object:#x} is outside the object array; velocity not written");
    }
    let mut bits = 0;
    if linear != 0 {
        let v = h.vector(linear);
        h.set_field(object, VELOCITY, v);
        bits = DIRTY_LINEAR;
    }
    if angular != 0 {
        let v = h.vector(angular);
        h.set_field(object, ANGULAR_VELOCITY, v);
        bits |= DIRTY_ANGULAR;
    }
    if !quiet && bits != 0 {
        let entity = h.field(object, ObjectCore::ENTITY);
        if entity != NONE {
            h.replication_dirty(entity, bits).await;
        }
    }
}

/// `b7430`'s nine stack arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetTransform {
    pub object: u32,
    /// Three words, or null.
    pub position: u32,
    /// Three words, or null; with it, `up` is read without a null test.
    pub forward: u32,
    pub up: u32,
    /// `b8600`'s second argument.
    pub connect_flag: u32,
    /// Argument 5's byte: `bd020(object)`.
    pub refresh: bool,
    /// Argument 6's byte: `1c4a80`.
    pub notify: bool,
    /// Argument 7: `1c4a80`'s second word.
    pub notify_value: u32,
    /// Argument 8's byte: leave the object in the partition.
    pub keep_connected: bool,
}

impl SetTransform {
    /// From the nine stack words; the flags are their low bytes.
    pub fn from_args(a: [u32; 9]) -> Self {
        SetTransform {
            object: a[0],
            position: a[1],
            forward: a[2],
            up: a[3],
            connect_flag: a[4],
            refresh: a[5] as u8 != 0,
            notify: a[6] as u8 != 0,
            notify_value: a[7],
            keep_connected: a[8] as u8 != 0,
        }
    }
}

/// Whether each component of the position at `p` lies inside the image's
/// world bounds, compared as retail does (`comiss`, `jb`): `x` against the
/// low then the high bound, then `y`, then `z`.
fn in_world<H: ObjectMemory>(h: &H, p: u32) -> bool {
    let mut s = Sse::new();
    let (low, high) = (f(h.read32(addr::WORLD_LOW)), f(h.read32(addr::WORLD_HIGH)));
    for off in [0, 4, 8] {
        let v = f(h.read32(p.wrapping_add(off)));
        if s.below(v, low) || s.below(high, v) {
            return false;
        }
    }
    true
}

/// `b7430`: an object's position and basis. In the partition (body `+04`
/// bit 8) and not `keep_connected`: `b87b0(object)` first and
/// `b8600(object, connect_flag)` last. A position is accepted for a
/// parented object, or an unparented one inside the world bounds; a
/// rejected one is not stored and the answer is false. Each stored part
/// marks the replication entity (`+d4`) dirty (`b58c0(entity, 2)`, then
/// `(entity, 4)` for the basis); then `1c4a80(object, position null,
/// value)` and `bd020(object)` when asked.
pub async fn set_transform<H: TransformHost>(h: &mut H, a: SetTransform) -> bool {
    let object = a.object;
    let in_partition = (h.field(object, ObjectCore::BODY_FLAGS) >> 8) & 1 != 0;
    let relink = in_partition && !a.keep_connected;
    if relink {
        h.disconnect(object).await;
    }
    let mut accepted = true;
    if a.position != 0 {
        let parent = h.field(object, ObjectCore::PARENT).raw();
        if parent != NONE || in_world(h, a.position) {
            let v = h.vector(a.position);
            h.set_field(object, POSITION, v);
            let entity = h.field(object, ObjectCore::ENTITY);
            if entity != NONE {
                h.replication_dirty(entity, DIRTY_POSITION).await;
            }
        } else {
            accepted = false;
        }
    }
    if a.forward != 0 {
        let v = h.vector(a.forward);
        h.set_field(object, FORWARD, v);
        let v = h.vector(a.up);
        h.set_field(object, UP, v);
        let entity = h.field(object, ObjectCore::ENTITY);
        if entity != NONE {
            h.replication_dirty(entity, DIRTY_BASIS).await;
        }
    }
    if a.notify {
        h.notify(object, a.position == 0, a.notify_value).await;
    }
    if a.refresh {
        h.refresh(object).await;
    }
    if relink {
        h.connect(object, a.connect_flag).await;
    }
    accepted
}

#[cfg(test)]
mod tests;
