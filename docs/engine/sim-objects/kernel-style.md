# How a sim-objects kernel reads

Status: The vehicle, biped, unit, weapon, item, damage and projectile kernels use this style.
Code: `crates/engine/sim-objects/src/fields.rs` (`Fields`, `GuestField`, `kind_part`). Tests: `fields.rs`'s own, and the differential in `crates/engine/engine/tests/sim_objects_differential.rs`.
Switch: none.

A kernel is a retail function rewritten in Rust that still keeps its
callees as guest calls ([`Callout`](../../../crates/engine/sim-objects/src/callout.rs)).
The differential compares every callout's registers, float state and all
live memory with the lifted original, so a kernel keeps retail's guest
traffic: its locals sit in retail's frame and its float ops run in
retail's order. Within that, it reads as ordinary Rust: every field, slot,
callee and global has a name.

## How it works

| Thing | Written as | Not as |
|---|---|---|
| body field | `h.field(body, ObjectCore::UP)`; a kind part's from `kind_part(body)`: `h.field(vehicle, VehiclePart::MOVER)` | `h.read_u32(body.wrapping_add(0x7c))` |
| per-index byte table | `h.element(vehicle, VehiclePart::ANALOG, index)` | `body + idx + 0x398` |
| tag field | `h.field(definition, Vehi::SUSPENSION_SOUND)` (`sim_tags::generated::layout`) | `def + 0x288` |
| block element | `points + VehiFrictionPoints::SIZE * k`, then its fields | `rows + 0x4c * k` |
| frame slot | a `guest_layout::layout!` `Frame` in the kernel: `h.set_field(frame, Frame::SLIP, 0.0)` | `l(0x14)` |
| structure handed to a callee | its own `layout!` (`ContactIterator`) at its place in the frame | loose slots |
| guest callee | `callee::NEXT_CONTACT`, named for what it does | `addr::ITERATOR`, `A9120` |
| global or image constant | `global::BYTE_TO_LEVEL` with what it holds | `K_BYTE` |
| function, module | what it does: `contact_sound`, `vehicle_trick_physics` | `f4800`, `walk` |
| control flow | `if`, `loop`, `while`, early `return` | a `match` on retail addresses |

The retail address of the function and of each callee stays in the doc
comments and the `callee` constants, for `h2 disasm` and the differential.

### Where names come from

1. The tag definitions. `cargo xtask tags-gen` writes a `layout::` view
   per generated tag struct (`crates/formats/tags/src/rustgen.rs`,
   `Gen::layout`): a reference is its datum, a block its `X_COUNT` and the
   address `X`, an embedded struct's fields sit at their place.
2. The body records: `ObjectCore`, `UnitPart`, `VehiclePart`, `BipedPart`,
   `ProjectilePart`. A field a kernel reads that no record names is added
   to its record, and the record's line in
   `crates/engine/sim-bridge/untyped-bytes.toml` lowered.
   The damage kernels' own structures (the record the damage hands down,
   the instance's frame, the child iterator) are `layout!` views in
   `crates/engine/sim-objects/src/damage/record.rs`.
   The item kernels' base is `ItemPart` (`crates/engine/sim-objects/src/item/part.rs`),
   which `WeaponPart` overlays. A test keeps the shared fields in step.
   The function import names in `unit_import.rs` and `weapon/import.rs`
   follow the map string table. The low word of the string ID selects
   the entry. Weapon imports read the IDs from the executable.
3. 0xidise's export of the XBE (structured control flow, recovered fields,
   recognised maths such as cross products and clamps, suggested names)
   as a guide for the rewrite. Nothing it generates is committed.

## Rules and limits

- Every guest read, write, call and float op keeps its value and its
  order between callouts; a rename never moves a write across a call.
- An `f32` field is copied bit for bit (`GuestField for f32` goes through
  `f32::from_bits`); a vector copied without arithmetic reads its words.
- A name is a claim: a field whose meaning is not known says what the
  code does with it (`hit`: "where along the direction it hit").

## Related

- [object-update.md](object-update.md), "Verification": the differential.
- [sim-rewrite-objects.md](sim-rewrite-objects.md): the typed views.
- [tag-store.md](../sim-tags/tag-store.md): the generated tag structs.
