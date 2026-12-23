use guest_layout::entry::Regs;

use super::*;
use crate::damage::guest::fake::Mem;
use crate::lights::block_on;

const ARRAY: u32 = 0x2000;
const DATA: u32 = 0x10_0000;
const NONE_KEY: u32 = 0xffff_ffff;

/// The kernel's frame base in these tests.
const A: u32 = 0x9000;

/// A guest whose graph definitions sit at `Mem::def_of(tag)`, logging each
/// call as (target, `edx`, stack arguments) and the `ESP` the callee is
/// entered at: the placed one less the arguments and the return address.
struct S {
    m: Mem,
    low: u32,
    calls: Vec<(u32, Option<u32>, Vec<u32>)>,
    entered: Vec<u32>,
}

impl GuestMem for S {
    fn read_u8(&self, at: u32) -> u8 {
        self.m.read_u8(at)
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.m.read_u16(at)
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.m.read_u32(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.m.write_u8(at, v)
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.m.write_u16(at, v)
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.m.write_u32(at, v)
    }
    fn header(&self, h: guest_layout::Datum) -> u32 {
        self.m.header(h)
    }
    fn definition(&self, tag: u32) -> u32 {
        self.m.definition(tag)
    }
    fn info(&mut self, h: guest_layout::Datum) -> u32 {
        self.m.info(h)
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
    fn place(&mut self, esp: u32) {
        self.low = esp;
    }
}

impl Callout for S {
    async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
        self.entered.push(self.low - 4 * c.args.len() as u32 - 4);
        self.calls.push((c.target, c.edx, c.args.clone()));
        Regs::default()
    }
}

fn world() -> S {
    let mut m = Mem::new();
    m.write_u32(guest_layout::points::OBJECTS.base, ARRAY);
    m.write_u32(ARRAY + 0x44, crate::damage::guest::fake::HEADERS);
    m.write_u8(CACHE_ON, 1);
    m.write_u8(CACHE_LIVE, 1);
    S { m, low: A, calls: Vec::new(), entered: Vec::new() }
}

/// The graph tagged `tag`, with these parent tags; its data from [`DATA`].
fn graph(s: &mut S, tag: u32, parents: &[u32]) -> u32 {
    let g = Mem::def_of(tag);
    let at = DATA + tag * 0x1000;
    s.m.write_u32(g + 0x28, at + 0x200);
    s.m.write_u32(g + 0x30, at + 0x300);
    s.m.write_u32(g + 0x4c, parents.len() as u32);
    s.m.write_u32(g + 0x50, at);
    for (i, p) in parents.iter().enumerate() {
        s.m.write_u32(at + 0x20 * i as u32 + 4, *p);
    }
    g
}

/// The track of the screen `index` in the graph tagged `tag`.
fn track(tag: u32, index: i32) -> u32 {
    (DATA + tag * 0x1000 + 0x200 + 4).wrapping_add((index * 0x1c) as u32)
}

/// The animation `index` of the graph tagged `tag`, with its screen and mask.
fn animation(s: &mut S, tag: u32, index: u32, screen: u8, mask: u16) -> u32 {
    let at = DATA + tag * 0x1000 + 0x300 + index * 0x6c;
    s.m.write_u8(at + 0x12, screen);
    s.m.write_u16(at + 0x18, mask);
    at
}

fn key(clip: u16, parent: u16) -> u32 {
    u32::from(clip) << 16 | u32::from(parent)
}

fn preload_of(graph: u32, key: u32) -> (u32, Option<u32>, Vec<u32>) {
    (PRELOAD, Some(graph), vec![key])
}

#[test]
fn a_key_names_its_screens_track_in_the_graph_itself() {
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    animation(&mut s, 3, 2, 1, 0);
    animation(&mut s, 3, 5, 0, 0);
    assert_eq!(block_on(graph_track(&mut s, A, g, key(2, 0xffff))), track(3, 1));
    assert_eq!(block_on(graph_track(&mut s, A, g, key(5, 0xffff))), track(3, 0));
    assert_eq!(s.calls, [preload_of(g, key(2, 0xffff)), preload_of(g, key(5, 0xffff))]);
}

#[test]
fn no_animation_is_no_track_and_no_preload() {
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    for parent in [0xffff, 0, 7] {
        assert_eq!(block_on(graph_track(&mut s, A, g, key(0xffff, parent))), 0);
    }
    assert_eq!(block_on(graph_track(&mut s, A, g, NONE_KEY)), 0);
    assert_eq!(block_on(element(&mut s, A, g, key(0xffff, 0xffff))), 0);
    assert!(s.calls.is_empty());
}

#[test]
fn an_animation_with_no_screen_is_no_track_but_is_preloaded() {
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    animation(&mut s, 3, 2, 0xff, 0);
    assert_eq!(block_on(graph_track(&mut s, A, g, key(2, 0xffff))), 0);
    assert_eq!(s.calls, [preload_of(g, key(2, 0xffff))]);
}

#[test]
fn a_screen_index_is_signed() {
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    animation(&mut s, 3, 1, 0xfe, 0);
    animation(&mut s, 3, 2, 0x80, 0);
    assert_eq!(block_on(graph_track(&mut s, A, g, key(1, 0xffff))), track(3, -2));
    assert_eq!(block_on(graph_track(&mut s, A, g, key(2, 0xffff))), track(3, -128));
}

#[test]
fn an_animation_index_is_signed_too() {
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    // Index `fffe` is -2: two records below the block.
    let at = DATA + 3 * 0x1000 + 0x300 - 2 * 0x6c;
    s.m.write_u8(at + 0x12, 4);
    assert_eq!(block_on(graph_track(&mut s, A, g, key(0xfffe, 0xffff))), track(3, 4));
}

#[test]
fn a_parent_index_picks_the_parent_graph_and_the_preload_keeps_the_childs() {
    let mut s = world();
    let child = graph(&mut s, 3, &[5, NONE_KEY, 4]);
    graph(&mut s, 4, &[]);
    graph(&mut s, 5, &[]);
    animation(&mut s, 3, 1, 0, 0);
    animation(&mut s, 4, 1, 2, 0);
    animation(&mut s, 5, 1, 3, 0);
    assert_eq!(block_on(graph_track(&mut s, A, child, key(1, 0))), track(5, 3));
    assert_eq!(block_on(graph_track(&mut s, A, child, key(1, 2))), track(4, 2));
    assert_eq!(block_on(graph_track(&mut s, A, child, key(1, 0xffff))), track(3, 0));
    // The preload is the child's, whichever graph answers.
    assert_eq!(s.calls, [preload_of(child, key(1, 0)), preload_of(child, key(1, 2)), preload_of(child, key(1, 0xffff))]);
}

#[test]
fn a_parent_the_graph_does_not_hold_is_the_null_graph() {
    let mut s = world();
    let g = graph(&mut s, 3, &[4, NONE_KEY]);
    graph(&mut s, 4, &[]);
    // The low page: the null graph's screens and animations.
    s.m.write_u32(0x28, 0x7_0000);
    s.m.write_u32(0x30, 0x7_1000);
    s.m.write_u8(0x7_1000 + 3 * 0x6c + 0x12, 2);
    animation(&mut s, 3, 3, 0, 0);
    animation(&mut s, 4, 3, 1, 0);
    let null = |index: u32| 0x7_0000 + index * 0x1c + 4;
    // At the count, past it, and a parent whose tag is none.
    for parent in [2, 9, 1] {
        assert_eq!(block_on(graph_track(&mut s, A, g, key(3, parent))), null(2), "parent {parent}");
    }
    // A negative index is under the count: the record two below `+50`.
    s.m.write_u32(DATA + 3 * 0x1000 - 0x40 + 4, 4);
    assert_eq!(block_on(graph_track(&mut s, A, g, key(3, 0xfffe))), track(4, 1));
}

#[test]
fn the_preload_is_not_made_while_the_cache_is_off_or_not_live() {
    for (on, live) in [(0, 0), (0, 1), (1, 0)] {
        let mut s = world();
        s.m.write_u8(CACHE_ON, on);
        s.m.write_u8(CACHE_LIVE, live);
        let g = graph(&mut s, 3, &[]);
        let found = animation(&mut s, 3, 2, 1, 0x10);
        assert_eq!(block_on(graph_track(&mut s, A, g, key(2, 0xffff))), track(3, 1), "{on}{live}");
        assert_eq!(block_on(element(&mut s, A, g, key(2, 0xffff))), found, "{on}{live}");
        assert!(s.calls.is_empty(), "{on}{live}");
    }
}

#[test]
fn a_found_element_is_preloaded_after_the_lookup_and_none_is_not() {
    let mut s = world();
    let g = graph(&mut s, 3, &[4]);
    graph(&mut s, 4, &[]);
    let found = animation(&mut s, 4, 6, 0, 0);
    assert_eq!(block_on(element(&mut s, A, g, key(6, 0))), found);
    assert_eq!(s.calls, [preload_of(g, key(6, 0))]);
    // A graph with no animation block answers no element for index 0.
    s.calls.clear();
    s.m.write_u32(Mem::def_of(3) + 0x30, 0);
    assert_eq!(block_on(element(&mut s, A, g, key(0, 0xffff))), 0);
    assert!(s.calls.is_empty());
    // And index 1 an address, preloaded.
    assert_eq!(block_on(element(&mut s, A, g, key(1, 0xffff))), 0x6c);
    assert_eq!(s.calls, [preload_of(g, key(1, 0xffff))]);
}

/// A unit at slot 1 whose block (body `+100`) and part (body `+200`) are set
/// up by the caller, with the graphs 3 (mask bit 4 on animation 2, bit 6 on
/// 3, none on 4).
fn unit(s: &mut S) -> u32 {
    let unit = s.m.object(1, 1, 0x1234_0005);
    let body = Mem::slot_body(1);
    s.m.write_u16(body + 0x12a, 0x100);
    s.m.write_u16(body + 0x33e, 0x200);
    graph(s, 3, &[]);
    animation(s, 3, 2, 0, 1 << 4);
    animation(s, 3, 3, 0, 1 << 6);
    animation(s, 3, 4, 0, 0);
    // Both channels start with no animation.
    for at in [body + 0x100, body + 0x200 + 0x9c] {
        s.m.write_u32(at, 0x1234_0003);
        s.m.write_u32(at + 4, NONE_KEY);
    }
    unit.raw()
}

fn bind_block(s: &mut S, key: u32) {
    let at = Mem::slot_body(1) + 0x100;
    s.m.write_u32(at + 4, key);
}

fn bind_base(s: &mut S, key: u32) {
    let at = Mem::slot_body(1) + 0x200 + 0x9c;
    s.m.write_u32(at + 4, key);
}

#[test]
fn a_unit_with_no_bound_animation_allows_every_track() {
    let mut s = world();
    let unit = unit(&mut s);
    for which in [0, 4, 5, 31] {
        assert_eq!(block_on(track_gate(&mut s, A, unit, which)), 1);
    }
    assert!(s.calls.is_empty());
}

#[test]
fn the_block_channels_animation_closes_the_gate_for_the_tracks_its_mask_holds() {
    let mut s = world();
    let unit = unit(&mut s);
    bind_block(&mut s, key(2, 0xffff));
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4)), 0);
    assert_eq!(block_on(track_gate(&mut s, A, unit, 5)), 1);
    // The mask is a word, and the shift count wraps at 32.
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4 + 32)), 0);
    assert_eq!(block_on(track_gate(&mut s, A, unit, 20)), 1);
    let g = Mem::def_of(3);
    assert_eq!(s.calls.len(), 4);
    assert!(s.calls.iter().all(|c| *c == preload_of(g, key(2, 0xffff))));
}

#[test]
fn the_base_channels_animation_closes_it_too_and_both_are_looked_up() {
    let mut s = world();
    let unit = unit(&mut s);
    let g = Mem::def_of(3);
    bind_base(&mut s, key(3, 0xffff));
    assert_eq!(block_on(track_gate(&mut s, A, unit, 6)), 0);
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4)), 1);
    // The block allows track 4, and the base is still looked up.
    bind_block(&mut s, key(2, 0xffff));
    s.calls.clear();
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4)), 0);
    assert_eq!(s.calls, [preload_of(g, key(2, 0xffff)), preload_of(g, key(3, 0xffff))]);
    // An animation whose mask holds nothing allows all.
    bind_block(&mut s, key(4, 0xffff));
    bind_base(&mut s, key(4, 0xffff));
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4)), 1);
}

#[test]
fn a_channel_with_no_animation_index_is_not_looked_up_whatever_its_key_says() {
    let mut s = world();
    let unit = unit(&mut s);
    bind_block(&mut s, key(0xffff, 3));
    bind_base(&mut s, key(0xffff, 0xffff));
    assert_eq!(block_on(track_gate(&mut s, A, unit, 4)), 1);
    assert!(s.calls.is_empty());
}

#[test]
fn a_binding_names_its_graph_by_tag_and_a_none_tag_is_the_last_definition() {
    let mut s = world();
    let unit = unit(&mut s);
    // Tag `ffffffff`: `Mem::def_of(0xffff)`, as the tag table's last row.
    let g = graph(&mut s, 0xffff, &[]);
    s.m.write_u32(Mem::slot_body(1) + 0x100, NONE_KEY);
    bind_block(&mut s, key(2, 0xffff));
    let at = DATA + 0xffff * 0x1000 + 0x300 + 2 * 0x6c;
    s.m.write_u16(at + 0x18, 1 << 7);
    assert_eq!(block_on(track_gate(&mut s, A, unit, 7)), 0);
    assert_eq!(s.calls, [preload_of(g, key(2, 0xffff))]);
}

#[test]
fn the_preload_is_entered_under_the_pushes_of_the_lookup_that_makes_it() {
    // `1daf30`: its argument and return, four saved registers, the
    // preload's argument and return (`A - 0x20`); `111590` and `1daea0`:
    // `A - 0x2c`, from `A - 0x24` less the argument and return.
    let mut s = world();
    let g = graph(&mut s, 3, &[]);
    animation(&mut s, 3, 2, 1, 0);
    block_on(graph_track(&mut s, A, g, key(2, 0xffff)));
    assert_eq!(s.entered, [A - 0x20]);
    assert_eq!(s.low, A, "the host is back at the frame");

    let mut s = world();
    let unit = unit(&mut s);
    bind_block(&mut s, key(2, 0xffff));
    bind_base(&mut s, key(3, 0xffff));
    block_on(track_gate(&mut s, A, unit, 4));
    assert_eq!(s.entered, [A - 0x2c, A - 0x2c]);
    assert_eq!(s.low, A);

    // A lookup with no preload leaves the host where it was.
    let mut s = world();
    s.m.write_u8(CACHE_ON, 0);
    let g = graph(&mut s, 3, &[]);
    animation(&mut s, 3, 2, 1, 0);
    block_on(graph_track(&mut s, A, g, key(2, 0xffff)));
    assert!(s.entered.is_empty());
    assert_eq!(s.low, A);
}
