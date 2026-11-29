//! The event codecs (`sim_net::events`) against the lifted bodies, each
//! event's encode and decode. An encode case runs the lifted body with the
//! payload in RAM and a stub for the range log (retail logs and writes the low
//! bits), then compares the stream's position and bytes with ours. A decode
//! case runs the lifted body over the same bytes into a record that held
//! other values, and compares the verdict, the stream's position and every
//! field. A direction with a face past retail's table is a case retail
//! accepts and we flag (`bad_face`): the verdict and the vectors are not
//! compared there.

use super::*;
use sim_net::events::{self, Ctx, Decoded};
use sim_net::object::Refusal;

fn pw(ram: &mut FlatMemory, off: u32, bytes: &[u8]) {
    put(ram, OBJ + off, bytes);
}

fn pu32(ram: &mut FlatMemory, off: u32, v: u32) {
    put_u32(ram, OBJ + off, v);
}

fn pf3(ram: &mut FlatMemory, off: u32, v: [f32; 3]) {
    put_f3(ram, OBJ + off, v);
}

fn clear(ram: &mut FlatMemory) {
    put(ram, OBJ, &[0; 0x100]);
}

fn ru32(ram: &mut FlatMemory, off: u32) -> u32 {
    word(ram, OBJ + off)
}

fn ru16(ram: &mut FlatMemory, off: u32) -> i16 {
    word(ram, OBJ + off) as u16 as i16
}

fn ru8(ram: &mut FlatMemory, off: u32) -> u8 {
    word(ram, OBJ + off) as u8
}

fn rf3(ram: &mut FlatMemory, off: u32) -> [f32; 3] {
    f3(ram, OBJ + off)
}

fn rraw<const N: usize>(ram: &mut FlatMemory, off: u32) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&bytes_of(ram, OBJ + off, N));
    out
}

fn pick_id(rng: &mut Rng) -> u32 {
    match rng.next() % 5 {
        0 => events::NONE,
        1 => 12345,
        _ => UNIT_IDS[rng.next() as usize % UNIT_IDS.len()],
    }
}

/// `lo + (0 .. n)`, now and then anything from -100 to 500: past the field.
fn val(rng: &mut Rng, lo: i32, n: u32) -> i32 {
    if rng.next() % 6 == 0 { rng.next() as i32 % 600 - 100 } else { lo + (rng.next() % n) as i32 }
}

/// A fraction in steps of `1/n`, now and then past 1.
fn fraction(rng: &mut Rng, n: u32) -> f32 {
    let top = if rng.next() % 8 == 0 { 2 * n } else { n };
    (rng.next() % (top + 1)) as f32 / n as f32
}

fn pos(rng: &mut Rng) -> [f32; 3] {
    let near_plane = rng.next() % 4 == 0;
    std::array::from_fn(|i| {
        let [lo, hi] = BOUNDS[i];
        if i == 0 && near_plane {
            (rng.next() % 2001) as f32 / 1000.0 - 1.0
        } else {
            lo + (hi - lo) * (rng.next() % 10_001) as f32 / 10_000.0
        }
    })
}

fn offset(rng: &mut Rng) -> [f32; 3] {
    std::array::from_fn(|_| (rng.next() % 20_001) as f32 / 1000.0 - 10.0)
}

fn raw<const N: usize>(rng: &mut Rng) -> [u8; N] {
    std::array::from_fn(|_| rng.next() as u8)
}

fn near_dirs(a: [f32; 3], b: [f32; 3]) -> bool {
    near3(a, b, 4)
}

// Harness.

fn ids() -> IdList<'static> {
    IdList(&UNIT_IDS)
}

fn encode_diff<E: Copy>(
    addr: u32,
    seed: u64,
    make: fn(&mut Rng) -> E,
    write: fn(&mut FlatMemory, &E),
    mine: fn(&E, &Ctx<'_>, &mut Stream) -> Result<(), Refusal>,
) -> usize {
    let Some(image) = Image::get() else { return 0 };
    let sp = space();
    let c = Ctx { ids: ids(), space: &sp };
    let mut rng = Rng(seed);
    let (mut logged_cases, mut refused) = (0, 0);
    for case in 0..500 {
        let e = make(&mut rng);
        let size = random_size(&mut rng);
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &vec![0; size], 1);
        clear(&mut ram);
        write(&mut ram, &e);
        let mut logged = 0;
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            logged += 1;
            ret(cpu, ram, 0);
        };
        run(addr, [0; 8], &[0, OBJ, STREAM_AT], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        if mine(&e, &c, &mut w).is_err() {
            refused += 1;
            continue;
        }
        logged_cases += usize::from(logged > 0);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "{addr:#x} case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "{addr:#x} case {case}: bytes");
    }
    assert!(refused < 10, "{addr:#x}: {refused} cases had no direction face");
    logged_cases
}

/// Returns the cases with a good verdict and the others.
fn decode_diff<E: Copy>(
    addr: u32,
    seed: u64,
    make: fn(&mut Rng) -> E,
    write: fn(&mut FlatMemory, &E),
    read: fn(&mut FlatMemory) -> E,
    enc: fn(&E, &Ctx<'_>, &mut Stream) -> Result<(), Refusal>,
    dec: fn(&mut E, &Ctx<'_>, &mut Stream) -> Decoded,
    same: fn(&E, &E) -> bool,
) -> (usize, usize) {
    let Some(image) = Image::get() else { return (0, 0) };
    let sp = space();
    let c = Ctx { ids: ids(), space: &sp };
    let mut rng = Rng(seed);
    let (mut good, mut bad) = (0, 0);
    for case in 0..500 {
        let data = incoming(&mut rng, &mut |rng, w| {
            let e = make(rng);
            let _ = enc(&e, &c, w);
        });
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        clear(&mut ram);
        let before = make(&mut rng);
        write(&mut ram, &before);
        let cpu = run(addr, [0; 8], &[0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = dec(&mut want, &c, &mut r);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "{addr:#x} case {case}: position");
        if d.bad_face {
            continue;
        }
        let got = read(&mut ram);
        assert!(same(&got, &want), "{addr:#x} case {case}: fields");
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "{addr:#x} case {case}: good");
        if d.good { good += 1 } else { bad += 1 }
    }
    (good, bad)
}
/// Both sides' records equal, the direction fields near.
macro_rules! same_with_dirs {
    ($a:expr, $b:expr, $($path:ident).+) => {{
        let (mut a, b) = (*$a, *$b);
        if near_dirs(a.$($path).+, b.$($path).+) {
            a.$($path).+ = b.$($path).+;
        }
        a
    }};
}

// 0: damage aftermath.

fn gen_aftermath(rng: &mut Rng) -> events::DamageAftermath {
    let has_dir = rng.next() % 2 == 0;
    events::DamageAftermath {
        id: pick_id(rng),
        d4: if rng.next() % 2 == 0 { 0 } else { rng.next() },
        w8: val(rng, -1, 32) as i16,
        has_dir: u8::from(has_dir),
        dir: if has_dir { unit(rng) } else { [0.0; 3] },
        f18: fraction(rng, 15),
        f1c: fraction(rng, 15),
        flags: rng.next() & 0x3ff,
        f24: fraction(rng, 63) * 3.0,
        f28: fraction(rng, 127) * 9.0,
        w2c: val(rng, -1, 16) as i16,
        w2e: val(rng, -1, 256) as i16,
        d30: val(rng, 0, 8) as u32,
        b34: rng.next() as u8,
    }
}

fn write_aftermath(ram: &mut FlatMemory, e: &events::DamageAftermath) {
    pu32(ram, 0, e.id);
    pu32(ram, 4, e.d4);
    pw(ram, 8, &e.w8.to_le_bytes());
    pw(ram, 0xa, &[e.has_dir]);
    pf3(ram, 0xc, e.dir);
    pu32(ram, 0x18, e.f18.to_bits());
    pu32(ram, 0x1c, e.f1c.to_bits());
    pu32(ram, 0x20, e.flags);
    pu32(ram, 0x24, e.f24.to_bits());
    pu32(ram, 0x28, e.f28.to_bits());
    pw(ram, 0x2c, &e.w2c.to_le_bytes());
    pw(ram, 0x2e, &e.w2e.to_le_bytes());
    pu32(ram, 0x30, e.d30);
    pw(ram, 0x34, &[e.b34]);
}

fn read_aftermath(ram: &mut FlatMemory) -> events::DamageAftermath {
    events::DamageAftermath {
        id: ru32(ram, 0),
        d4: ru32(ram, 4),
        w8: ru16(ram, 8),
        has_dir: ru8(ram, 0xa),
        dir: rf3(ram, 0xc),
        f18: f32::from_bits(ru32(ram, 0x18)),
        f1c: f32::from_bits(ru32(ram, 0x1c)),
        flags: ru32(ram, 0x20),
        f24: f32::from_bits(ru32(ram, 0x24)),
        f28: f32::from_bits(ru32(ram, 0x28)),
        w2c: ru16(ram, 0x2c),
        w2e: ru16(ram, 0x2e),
        d30: ru32(ram, 0x30),
        b34: ru8(ram, 0x34),
    }
}

#[test]
fn the_damage_aftermath_encode_matches_the_lifted_one() {
    let logged =
        encode_diff(0x9bf30, 0x11a7_5c39_e2d4_0b86, gen_aftermath, write_aftermath, events::encode_damage_aftermath);
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_damage_aftermath_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9c350,
        0x77c1_0a9e_3b52_d684,
        gen_aftermath,
        write_aftermath,
        read_aftermath,
        events::encode_damage_aftermath,
        |e, c, r| events::decode_damage_aftermath(e, c, r),
        |a, b| same_with_dirs!(a, b, dir) == *b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 1: damage section response.

fn gen_section(rng: &mut Rng) -> events::DamageSection {
    events::DamageSection { a: val(rng, 0, 16) as u32, b: val(rng, 0, 16) as u32, c: val(rng, 0, 2) as u32 }
}

fn write_section(ram: &mut FlatMemory, e: &events::DamageSection) {
    pu32(ram, 0, e.a);
    pu32(ram, 4, e.b);
    pu32(ram, 8, e.c);
}

fn read_section(ram: &mut FlatMemory) -> events::DamageSection {
    events::DamageSection { a: ru32(ram, 0), b: ru32(ram, 4), c: ru32(ram, 8) }
}

#[test]
fn the_damage_section_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9c830, 0x4be2_91d7_06a3_c58f, gen_section, write_section, |e, _, w| {
        events::encode_damage_section(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_damage_section_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9c8e0,
        0x2d93_f6b8_5e01_a47c,
        gen_section,
        write_section,
        read_section,
        |e, _, w| {
            events::encode_damage_section(e, w);
            Ok(())
        },
        |e, _, r| events::decode_damage_section(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 2: breakable surface damage.

fn gen_breakable_damage(rng: &mut Rng) -> events::BreakableDamage {
    events::BreakableDamage {
        a: val(rng, -1, 1024),
        b: val(rng, -1, 256),
        c: val(rng, -1, 0x20000),
        raw: raw(rng),
        b14: (rng.next() % 2) as u8,
        dir: unit(rng),
        pos: pos(rng),
        id: pick_id(rng),
    }
}

fn write_breakable_damage(ram: &mut FlatMemory, e: &events::BreakableDamage) {
    pu32(ram, 0, e.a as u32);
    pu32(ram, 4, e.b as u32);
    pu32(ram, 8, e.c as u32);
    pw(ram, 0xc, &e.raw);
    pw(ram, 0x14, &[e.b14]);
    pf3(ram, 0x18, e.dir);
    pf3(ram, 0x24, e.pos);
    pu32(ram, 0x30, e.id);
}

fn read_breakable_damage(ram: &mut FlatMemory) -> events::BreakableDamage {
    events::BreakableDamage {
        a: ru32(ram, 0) as i32,
        b: ru32(ram, 4) as i32,
        c: ru32(ram, 8) as i32,
        raw: rraw(ram, 0xc),
        b14: ru8(ram, 0x14),
        dir: rf3(ram, 0x18),
        pos: rf3(ram, 0x24),
        id: ru32(ram, 0x30),
    }
}

#[test]
fn the_breakable_damage_encode_matches_the_lifted_one() {
    let logged = encode_diff(
        0x9ca90,
        0x6f08_d3a5_1c94_e27b,
        gen_breakable_damage,
        write_breakable_damage,
        events::encode_breakable_damage,
    );
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_breakable_damage_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9cbc0,
        0x0e5a_b738_94c1_d26f,
        gen_breakable_damage,
        write_breakable_damage,
        read_breakable_damage,
        events::encode_breakable_damage,
        |e, c, r| events::decode_breakable_damage(e, c, r),
        |a, b| same_with_dirs!(a, b, dir) == *b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 3: projectile attached.

fn gen_attached(rng: &mut Rng) -> events::ProjectileAttached {
    let b0 = (rng.next() % 2) as u8;
    events::ProjectileAttached { b0, w2: if b0 != 0 { val(rng, 0, 256) as i16 } else { -1 }, pos: pos(rng), raw: raw(rng) }
}

fn write_attached(ram: &mut FlatMemory, e: &events::ProjectileAttached) {
    pw(ram, 0, &[e.b0]);
    pw(ram, 2, &e.w2.to_le_bytes());
    pf3(ram, 4, e.pos);
    pw(ram, 0x10, &e.raw);
}

fn read_attached(ram: &mut FlatMemory) -> events::ProjectileAttached {
    events::ProjectileAttached { b0: ru8(ram, 0), w2: ru16(ram, 2), pos: rf3(ram, 4), raw: rraw(ram, 0x10) }
}

#[test]
fn the_projectile_attached_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa1410, 0x93c4_2e76_0fb1_a85d, gen_attached, write_attached, |e, c, w| {
        events::encode_projectile_attached(e, c, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 5, "{logged}");
}

#[test]
fn the_projectile_attached_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa14d0,
        0x5d18_a9c3_70e6_b24f,
        gen_attached,
        write_attached,
        read_attached,
        |e, c, w| {
            events::encode_projectile_attached(e, c, w);
            Ok(())
        },
        |e, c, r| events::decode_projectile_attached(e, c, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 4: projectile effect.

fn gen_effect(rng: &mut Rng) -> events::ProjectileEffect {
    events::ProjectileEffect {
        id: pick_id(rng),
        pos: pos(rng),
        dir: unit(rng),
        flags: val(rng, 0, 16) as u32,
        dir2: unit(rng),
        raw: raw(rng),
    }
}

fn write_effect(ram: &mut FlatMemory, e: &events::ProjectileEffect) {
    pu32(ram, 0, e.id);
    pf3(ram, 4, e.pos);
    pf3(ram, 0x10, e.dir);
    pu32(ram, 0x1c, e.flags);
    pf3(ram, 0x20, e.dir2);
    pw(ram, 0x2c, &e.raw);
}

fn read_effect(ram: &mut FlatMemory) -> events::ProjectileEffect {
    events::ProjectileEffect {
        id: ru32(ram, 0),
        pos: rf3(ram, 4),
        dir: rf3(ram, 0x10),
        flags: ru32(ram, 0x1c),
        dir2: rf3(ram, 0x20),
        raw: rraw(ram, 0x2c),
    }
}

fn same_effect(a: &events::ProjectileEffect, b: &events::ProjectileEffect) -> bool {
    let mut a = *a;
    {
        if near_dirs(a.dir, b.dir) {
            a.dir = b.dir;
        }
        if near_dirs(a.dir2, b.dir2) {
            a.dir2 = b.dir2;
        }
    }
    a == *b
}

#[test]
fn the_projectile_effect_encode_matches_the_lifted_one() {
    let logged =
        encode_diff(0xa1670, 0x38f6_0d2b_a4e1_975c, gen_effect, write_effect, events::encode_projectile_effect);
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_projectile_effect_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa1700,
        0x84b2_f10c_6d37_9ea5,
        gen_effect,
        write_effect,
        read_effect,
        events::encode_projectile_effect,
        |e, c, r| events::decode_projectile_effect(e, c, r),
        same_effect,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 5 and 6: projectile impact effect, and on an object.

fn gen_impact(rng: &mut Rng) -> events::Impact {
    events::Impact {
        id: pick_id(rng),
        f4: fraction(rng, 126),
        f8: fraction(rng, 126),
        dir: unit(rng),
        pos: pos(rng),
        dir2: unit(rng),
        raw: raw(rng),
    }
}

fn write_impact(ram: &mut FlatMemory, e: &events::Impact) {
    pu32(ram, 0, e.id);
    pu32(ram, 4, e.f4.to_bits());
    pu32(ram, 8, e.f8.to_bits());
    pf3(ram, 0xc, e.dir);
    pf3(ram, 0x18, e.pos);
    pf3(ram, 0x24, e.dir2);
    pw(ram, 0x30, &e.raw);
}

fn read_impact(ram: &mut FlatMemory) -> events::Impact {
    events::Impact {
        id: ru32(ram, 0),
        f4: f32::from_bits(ru32(ram, 4)),
        f8: f32::from_bits(ru32(ram, 8)),
        dir: rf3(ram, 0xc),
        pos: rf3(ram, 0x18),
        dir2: rf3(ram, 0x24),
        raw: rraw(ram, 0x30),
    }
}

fn same_impact(a: &events::Impact, b: &events::Impact) -> bool {
    let mut a = *a;
    if near_dirs(a.dir, b.dir) {
        a.dir = b.dir;
    }
    if near_dirs(a.dir2, b.dir2) {
        a.dir2 = b.dir2;
    }
    a == *b
}

#[test]
fn the_projectile_impact_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa18c0, 0x1c75_e8a3_b094_d26f, gen_impact, write_impact, events::encode_impact);
    let _ = logged;
}

#[test]
fn the_projectile_impact_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa1960,
        0xa63d_09f2_517e_c84b,
        gen_impact,
        write_impact,
        read_impact,
        events::encode_impact,
        |e, c, r| events::decode_impact(e, c, r),
        same_impact,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

fn gen_impact_on_object(rng: &mut Rng) -> events::ImpactOnObject {
    events::ImpactOnObject { impact: gen_impact(rng), b34: (rng.next() % 2) as u8, d38: val(rng, 0, 256) as u32 }
}

fn write_impact_on_object(ram: &mut FlatMemory, e: &events::ImpactOnObject) {
    write_impact(ram, &e.impact);
    pw(ram, 0x34, &[e.b34]);
    pu32(ram, 0x38, e.d38);
}

fn read_impact_on_object(ram: &mut FlatMemory) -> events::ImpactOnObject {
    events::ImpactOnObject { impact: read_impact(ram), b34: ru8(ram, 0x34), d38: ru32(ram, 0x38) }
}

#[test]
fn the_impact_on_object_encode_matches_the_lifted_one() {
    let logged = encode_diff(
        0xa1ba0,
        0xd402_7b9e_a1c5_3f68,
        gen_impact_on_object,
        write_impact_on_object,
        events::encode_impact_on_object,
    );
    assert!(Image::get().is_none() || logged > 5, "{logged}");
}

#[test]
fn the_impact_on_object_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa1cc0,
        0x59e6_3a0d_c27b_f184,
        gen_impact_on_object,
        write_impact_on_object,
        read_impact_on_object,
        events::encode_impact_on_object,
        |e, c, r| events::decode_impact_on_object(e, c, r),
        |a, b| same_impact(&a.impact, &b.impact) && a.b34 == b.b34 && a.d38 == b.d38,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 7: game engine event.

fn gen_engine(rng: &mut Rng) -> events::GameEngineEvent {
    let slot = |rng: &mut Rng| if rng.next() % 3 == 0 { -1 } else { val(rng, 0, 16) };
    events::GameEngineEvent {
        kind: if rng.next() % 3 == 0 { 9 } else { val(rng, 0, 16) as u32 },
        d4: val(rng, 0, 64) as u32,
        slots: [slot(rng), slot(rng), slot(rng), slot(rng), slot(rng)],
        d1c: match rng.next() % 3 {
            0 => 0,
            1 => 1,
            _ => rng.next(),
        },
        w20: val(rng, -1, 16) as i16,
    }
}

fn write_engine(ram: &mut FlatMemory, e: &events::GameEngineEvent) {
    pu32(ram, 0, e.kind);
    pu32(ram, 4, e.d4);
    for (i, s) in e.slots.iter().enumerate() {
        pu32(ram, 8 + 4 * i as u32, *s as u32);
    }
    pu32(ram, 0x1c, e.d1c);
    pw(ram, 0x20, &e.w20.to_le_bytes());
}

fn read_engine(ram: &mut FlatMemory) -> events::GameEngineEvent {
    events::GameEngineEvent {
        kind: ru32(ram, 0),
        d4: ru32(ram, 4),
        slots: std::array::from_fn(|i| ru32(ram, 8 + 4 * i as u32) as i32),
        d1c: ru32(ram, 0x1c),
        w20: ru16(ram, 0x20),
    }
}

#[test]
fn the_game_engine_event_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa5210, 0xc83a_5f19_7d02_e6b4, gen_engine, write_engine, |e, _, w| {
        events::encode_game_engine_event(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_game_engine_event_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa5570,
        0x3b91_e7c4_08a6_d25f,
        gen_engine,
        write_engine,
        read_engine,
        |e, _, w| {
            events::encode_game_engine_event(e, w);
            Ok(())
        },
        |e, _, r| events::decode_game_engine_event(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 8, 11, 24: a seat.

fn gen_seat(rng: &mut Rng) -> events::VehicleSeat {
    events::VehicleSeat { seat: val(rng, 0, 32) as u32 }
}

fn write_seat(ram: &mut FlatMemory, e: &events::VehicleSeat) {
    pu32(ram, 0, e.seat);
}

fn read_seat(ram: &mut FlatMemory) -> events::VehicleSeat {
    events::VehicleSeat { seat: ru32(ram, 0) }
}

#[test]
fn the_vehicle_seat_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9ef50, 0x70d3_a82e_1f95_c64b, gen_seat, write_seat, |e, _, w| {
        events::encode_vehicle_seat(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_vehicle_seat_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9ec30,
        0xe15b_4c70_a93d_28f6,
        gen_seat,
        write_seat,
        read_seat,
        |e, _, w| {
            events::encode_vehicle_seat(e, w);
            Ok(())
        },
        |e, _, r| events::decode_vehicle_seat(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 9: unit pickup.

fn gen_pickup(rng: &mut Rng) -> events::UnitPickup {
    events::UnitPickup { w0: val(rng, 0, 8) as i16, id: pick_id(rng), raw: raw(rng) }
}

fn write_pickup(ram: &mut FlatMemory, e: &events::UnitPickup) {
    pw(ram, 0, &e.w0.to_le_bytes());
    pu32(ram, 4, e.id);
    pw(ram, 8, &e.raw);
}

fn read_pickup(ram: &mut FlatMemory) -> events::UnitPickup {
    events::UnitPickup { w0: ru16(ram, 0), id: ru32(ram, 4), raw: rraw(ram, 8) }
}

#[test]
fn the_unit_pickup_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9feb0, 0x26f8_91b3_d50c_7ea4, gen_pickup, write_pickup, |e, c, w| {
        events::encode_unit_pickup(e, c, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_unit_pickup_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9ff20,
        0xb7c4_0e69_3a15_d82f,
        gen_pickup,
        write_pickup,
        read_pickup,
        |e, c, w| {
            events::encode_unit_pickup(e, c, w);
            Ok(())
        },
        |e, c, r| events::decode_unit_pickup(e, c, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 10: weapon effect.

fn gen_weapon_effect(rng: &mut Rng) -> events::WeaponEffect {
    events::WeaponEffect { d0: val(rng, 0, 2) as u32, pos: pos(rng) }
}

fn write_weapon_effect(ram: &mut FlatMemory, e: &events::WeaponEffect) {
    pu32(ram, 0, e.d0);
    pf3(ram, 4, e.pos);
}

fn read_weapon_effect(ram: &mut FlatMemory) -> events::WeaponEffect {
    events::WeaponEffect { d0: ru32(ram, 0), pos: rf3(ram, 4) }
}

#[test]
fn the_weapon_effect_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa3600, 0x4a97_d2e0_6b3c_15f8, gen_weapon_effect, write_weapon_effect, |e, c, w| {
        events::encode_weapon_effect(e, c, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_weapon_effect_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa3660,
        0x0c58_e3a9_7f41_b6d2,
        gen_weapon_effect,
        write_weapon_effect,
        read_weapon_effect,
        |e, c, w| {
            events::encode_weapon_effect(e, c, w);
            Ok(())
        },
        |e, c, r| events::decode_weapon_effect(e, c, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 12: weapon fire.

fn gen_fire(rng: &mut Rng) -> events::WeaponFire {
    events::WeaponFire {
        d0: val(rng, -1, 8),
        id: pick_id(rng),
        d8: val(rng, 0, 2) as u32,
        b0c: (rng.next() % 2) as u8,
        w0e: val(rng, 0, 256) as i16,
        offset: offset(rng),
        dir: unit(rng),
        aim: random_aim(rng),
        b38: (rng.next() % 2) as u8,
        entity: (rng.next() % 0x400) | (rng.next() % 16) << 28,
        d40: val(rng, 0, 32) as u32,
    }
}

fn write_fire(ram: &mut FlatMemory, e: &events::WeaponFire) {
    pu32(ram, 0, e.d0 as u32);
    pu32(ram, 4, e.id);
    pu32(ram, 8, e.d8);
    pw(ram, 0xc, &[e.b0c]);
    pw(ram, 0xe, &e.w0e.to_le_bytes());
    pf3(ram, 0x10, e.offset);
    pf3(ram, 0x1c, e.dir);
    pu32(ram, 0x28, e.aim.x.to_bits());
    pu32(ram, 0x2c, e.aim.y.to_bits());
    pu32(ram, 0x30, e.aim.id);
    pu32(ram, 0x34, e.aim.value);
    pw(ram, 0x38, &[e.b38]);
    pu32(ram, 0x3c, e.entity);
    pu32(ram, 0x40, e.d40);
}

fn read_fire(ram: &mut FlatMemory) -> events::WeaponFire {
    events::WeaponFire {
        d0: ru32(ram, 0) as i32,
        id: ru32(ram, 4),
        d8: ru32(ram, 8),
        b0c: ru8(ram, 0xc),
        w0e: ru16(ram, 0xe),
        offset: rf3(ram, 0x10),
        dir: rf3(ram, 0x1c),
        aim: Aim {
            x: f32::from_bits(ru32(ram, 0x28)),
            y: f32::from_bits(ru32(ram, 0x2c)),
            id: ru32(ram, 0x30),
            value: ru32(ram, 0x34),
        },
        b38: ru8(ram, 0x38),
        entity: ru32(ram, 0x3c),
        d40: ru32(ram, 0x40),
    }
}

fn same_fire(a: &events::WeaponFire, b: &events::WeaponFire) -> bool {
    let mut a = *a;
    if near_dirs(a.dir, b.dir) {
        a.dir = b.dir;
    }
    a == *b
}

#[test]
fn the_weapon_fire_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa28e0, 0x95e1_2c7a_d038_b46f, gen_fire, write_fire, events::encode_weapon_fire);
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_weapon_fire_decode_matches_the_lifted_one() {
    let (good, bad) = decode_diff(
        0xa2a80,
        0x21b7_f4d9_05e3_8ca6,
        gen_fire,
        write_fire,
        read_fire,
        events::encode_weapon_fire,
        |e, c, r| events::decode_weapon_fire(e, c, r),
        same_fire,
    );
    assert!(Image::get().is_none() || (good > 100 && bad > 5), "{good}, {bad}");
}

// 13, 19, 21: no payload.

#[test]
fn the_events_with_no_payload_match_the_lifted_ones() {
    let Some(image) = Image::get() else { return };
    for case in 0..20 {
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &[0x5a; 8], 1);
        run(0x2dae30, [0; 8], &[0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut w = Stream::writer(8);
        events::encode_empty(&mut w);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &[0x5a; 8], 3);
        let cpu = run(0xa4870, [0; 8], &[0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut r = Stream::reader(&[0x5a; 8]);
        assert_eq!(cpu.gpr[0] as u8 != 0, events::decode_empty(&mut r).good, "case {case}: good");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
    }
}

// 14: grenade throw starts.

fn gen_word(rng: &mut Rng) -> i16 {
    val(rng, 0, 8) as i16
}

fn write_word(ram: &mut FlatMemory, e: &i16) {
    pw(ram, 0, &e.to_le_bytes());
}

fn read_word(ram: &mut FlatMemory) -> i16 {
    ru16(ram, 0)
}

#[test]
fn the_grenade_start_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9f1f0, 0x6b02_c8e5_1a79_d34f, gen_word, write_word, |e, _, w| {
        events::encode_grenade_start(&events::GrenadeStart { w0: *e }, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_grenade_start_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9f240,
        0xd9a4_7e13_b6c0_5f82,
        gen_word,
        write_word,
        read_word,
        |e, _, w| {
            events::encode_grenade_start(&events::GrenadeStart { w0: *e }, w);
            Ok(())
        },
        |e, _, r| {
            let mut out = events::GrenadeStart { w0: *e };
            let d = events::decode_grenade_start(&mut out, r);
            *e = out.w0;
            d
        },
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 15: melee starts.

#[test]
fn the_melee_start_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9fa40, 0x3e85_a1d7_902c_f46b, gen_word, write_word, |e, _, w| {
        events::encode_melee_start(&events::MeleeStart { w0: *e }, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_melee_start_decode_matches_the_lifted_one() {
    let (good, bad) = decode_diff(
        0x9fa90,
        0xf02b_6d98_c34e_a157,
        gen_word,
        write_word,
        read_word,
        |e, _, w| {
            events::encode_melee_start(&events::MeleeStart { w0: *e }, w);
            Ok(())
        },
        |e, _, r| {
            let mut out = events::MeleeStart { w0: *e };
            let d = events::decode_melee_start(&mut out, r);
            *e = out.w0;
            d
        },
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || (good > 100 && bad > 20), "{good}, {bad}");
}

// 16: weapon pickup.

fn gen_weapon_pickup(rng: &mut Rng) -> events::WeaponPickup {
    events::WeaponPickup {
        w0: val(rng, -1, 32) as i16,
        b2: val(rng, -1, 9) as i8,
        b3: val(rng, -1, 9) as i8,
        d4: val(rng, 0, 8) as u32,
    }
}

fn write_weapon_pickup(ram: &mut FlatMemory, e: &events::WeaponPickup) {
    pw(ram, 0, &e.w0.to_le_bytes());
    pw(ram, 2, &[e.b2 as u8, e.b3 as u8]);
    pu32(ram, 4, e.d4);
}

fn read_weapon_pickup(ram: &mut FlatMemory) -> events::WeaponPickup {
    events::WeaponPickup { w0: ru16(ram, 0), b2: ru8(ram, 2) as i8, b3: ru8(ram, 3) as i8, d4: ru32(ram, 4) }
}

#[test]
fn the_weapon_pickup_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa32d0, 0x84f1_5b2a_e07d_c963, gen_weapon_pickup, write_weapon_pickup, |e, _, w| {
        events::encode_weapon_pickup(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_weapon_pickup_decode_matches_the_lifted_one() {
    let (good, bad) = decode_diff(
        0xa33b0,
        0x1d63_a8f0_c2b9_4e75,
        gen_weapon_pickup,
        write_weapon_pickup,
        read_weapon_pickup,
        |e, _, w| {
            events::encode_weapon_pickup(e, w);
            Ok(())
        },
        |e, _, r| events::decode_weapon_pickup(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || (good > 100 && bad > 20), "{good}, {bad}");
}

// 17, 18: weapon put away, drop.

fn gen_stow(rng: &mut Rng) -> events::WeaponStow {
    events::WeaponStow { w0: val(rng, 0, 2) as i16, w2: val(rng, 0, 8) as i16, id: pick_id(rng) }
}

fn write_stow(ram: &mut FlatMemory, e: &events::WeaponStow) {
    pw(ram, 0, &e.w0.to_le_bytes());
    pw(ram, 2, &e.w2.to_le_bytes());
    pu32(ram, 4, e.id);
}

fn read_stow(ram: &mut FlatMemory) -> events::WeaponStow {
    events::WeaponStow { w0: ru16(ram, 0), w2: ru16(ram, 2), id: ru32(ram, 4) }
}

#[test]
fn the_weapon_stow_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa2f80, 0xc7e2_09b4_5a31_d86f, gen_stow, write_stow, |e, c, w| {
        events::encode_weapon_stow(e, c, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_weapon_stow_decode_matches_the_lifted_one() {
    let (good, bad) = decode_diff(
        0xa3010,
        0x58a0_d3e7_1c94_b26f,
        gen_stow,
        write_stow,
        read_stow,
        |e, c, w| {
            events::encode_weapon_stow(e, c, w);
            Ok(())
        },
        |e, c, r| events::decode_weapon_stow(e, c, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || (good > 100 && bad > 20), "{good}, {bad}");
}

// 20: vehicle trick.

fn gen_trick(rng: &mut Rng) -> events::VehicleTrick {
    events::VehicleTrick { trick: val(rng, 0, 4) as u32 }
}

fn write_trick(ram: &mut FlatMemory, e: &events::VehicleTrick) {
    pu32(ram, 0, e.trick);
}

fn read_trick(ram: &mut FlatMemory) -> events::VehicleTrick {
    events::VehicleTrick { trick: ru32(ram, 0) }
}

#[test]
fn the_vehicle_trick_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9fd40, 0x03d9_6a1e_f84b_c572, gen_trick, write_trick, |e, _, w| {
        events::encode_vehicle_trick(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_vehicle_trick_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9fd90,
        0xae17_5c82_d09b_3f64,
        gen_trick,
        write_trick,
        read_trick,
        |e, _, w| {
            events::encode_vehicle_trick(e, w);
            Ok(())
        },
        |e, _, r| events::decode_vehicle_trick(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 22: grenade release.

fn gen_release(rng: &mut Rng) -> events::GrenadeRelease {
    events::GrenadeRelease { w0: val(rng, 0, 2) as i16, pos: pos(rng), dir: unit(rng) }
}

fn write_release(ram: &mut FlatMemory, e: &events::GrenadeRelease) {
    pw(ram, 0, &e.w0.to_le_bytes());
    pf3(ram, 4, e.pos);
    pf3(ram, 0x10, e.dir);
}

fn read_release(ram: &mut FlatMemory) -> events::GrenadeRelease {
    events::GrenadeRelease { w0: ru16(ram, 0), pos: rf3(ram, 4), dir: rf3(ram, 0x10) }
}

#[test]
fn the_grenade_release_encode_matches_the_lifted_one() {
    let logged =
        encode_diff(0x9f3a0, 0x6c45_e9b0_a317_d28f, gen_release, write_release, events::encode_grenade_release);
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_grenade_release_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9f410,
        0xf5b8_1d63_2e0a_97c4,
        gen_release,
        write_release,
        read_release,
        events::encode_grenade_release,
        |e, c, r| events::decode_grenade_release(e, c, r),
        |a, b| same_with_dirs!(a, b, dir) == *b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 23: melee damage.

fn gen_melee_damage(rng: &mut Rng) -> events::MeleeDamage {
    let a = if rng.next() % 3 == 0 { -1 } else { val(rng, 0, 256) };
    let b = if rng.next() % 3 == 0 { -1 } else { val(rng, 0, 1024) };
    events::MeleeDamage {
        id: pick_id(rng),
        a,
        b,
        c: val(rng, 0, 0x20000),
        raw: raw(rng),
        f14: fraction(rng, 255),
        b18: rng.next() as u8,
    }
}

fn write_melee_damage(ram: &mut FlatMemory, e: &events::MeleeDamage) {
    pu32(ram, 0, e.id);
    pu32(ram, 4, e.a as u32);
    pu32(ram, 8, e.b as u32);
    pu32(ram, 0xc, e.c as u32);
    pw(ram, 0x10, &e.raw);
    pu32(ram, 0x14, e.f14.to_bits());
    pw(ram, 0x18, &[e.b18]);
}

fn read_melee_damage(ram: &mut FlatMemory) -> events::MeleeDamage {
    events::MeleeDamage {
        id: ru32(ram, 0),
        a: ru32(ram, 4) as i32,
        b: ru32(ram, 8) as i32,
        c: ru32(ram, 0xc) as i32,
        raw: rraw(ram, 0x10),
        f14: f32::from_bits(ru32(ram, 0x14)),
        b18: ru8(ram, 0x18),
    }
}

#[test]
fn the_melee_damage_encode_matches_the_lifted_one() {
    let logged = encode_diff(0x9f5c0, 0x82d7_3f09_b1e6_a45c, gen_melee_damage, write_melee_damage, |e, c, w| {
        events::encode_melee_damage(e, c, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_melee_damage_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0x9f780,
        0x17ec_b5a2_6d90_e384,
        gen_melee_damage,
        write_melee_damage,
        read_melee_damage,
        |e, c, w| {
            events::encode_melee_damage(e, c, w);
            Ok(())
        },
        |e, c, r| events::decode_melee_damage(e, c, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}

// 25: request to boot a player.

fn gen_boot(rng: &mut Rng) -> events::BootPlayer {
    events::BootPlayer { a: val(rng, 0, 16) as u32, b: val(rng, 0, 16) as u32 }
}

fn write_boot(ram: &mut FlatMemory, e: &events::BootPlayer) {
    pu32(ram, 0, e.a);
    pu32(ram, 4, e.b);
}

fn read_boot(ram: &mut FlatMemory) -> events::BootPlayer {
    events::BootPlayer { a: ru32(ram, 0), b: ru32(ram, 4) }
}

#[test]
fn the_boot_player_encode_matches_the_lifted_one() {
    let logged = encode_diff(0xa57a0, 0x4f90_2a6e_d1b7_c385, gen_boot, write_boot, |e, _, w| {
        events::encode_boot_player(e, w);
        Ok(())
    });
    assert!(Image::get().is_none() || logged > 20, "{logged}");
}

#[test]
fn the_boot_player_decode_matches_the_lifted_one() {
    let (good, _) = decode_diff(
        0xa5820,
        0xb3a5_70c8_e429_1d6f,
        gen_boot,
        write_boot,
        read_boot,
        |e, _, w| {
            events::encode_boot_player(e, w);
            Ok(())
        },
        |e, _, r| events::decode_boot_player(e, r),
        |a, b| a == b,
    );
    assert!(Image::get().is_none() || good > 100, "{good}");
}
