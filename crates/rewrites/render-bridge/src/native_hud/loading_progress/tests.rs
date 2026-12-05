use super::*;
use guest_layout::FlatMemory;
use sim_bridge::sim_sound::clock::TICK_COUNT_IMPORT;

const TICK: u32 = 0x0060_0000;
const WIGL: u32 = 0x0061_0000;

fn setup(m: &mut FlatMemory) {
    for (at, value) in [
        (TICK_COUNT_IMPORT, TICK),
        (0x004e_0350, TICK + 0x100),
        (0x004e_034c, TICK + 0x200),
        (TICK + 0x200 + 0x110, 1),
        (TICK + 0x200 + 0x114, TICK + 0x400),
        (TICK + 0x400 + 0x8c, 3),
        (0x004e_3b44, TICK + 0x600),
        (TICK + 0x600 + 3 * 16 + 8, TICK + 0x800),
        (TICK + 0x800 + 4, 4),
        (TICK + 0x600 + 4 * 16 + 8, WIGL),
        (WIGL + 0x1c0, 1000),
        (INITIAL, (-1.0f32).to_bits()),
        (FRACTION, 0),
        (STAMP, u32::MAX - 15),
        (TICK, 16),
        (UI_MUSIC_STATE.base + 8, 0),
        (UI_MUSIC_STATE.base + 0x10, u32::MAX),
        (UI_MUSIC_STATE.base + 0x14, u32::MAX - 483),
    ] {
        m.set_u32(at, value).unwrap();
    }
    m.set_u16(TICK + 0x110, 0).unwrap();
}

#[test]
fn fade_uses_the_selected_wigl_and_an_unsigned_clock_delta() {
    let mut m = FlatMemory::new(0x0040_0000, 0x22_0000);
    setup(&mut m);
    let (target, _) = update(&mut m, 0.25, false).unwrap();
    assert_eq!(m.f32(INITIAL).unwrap(), 0.25);
    assert_eq!(target, 0.3 * 0.5);
    assert_eq!(m.f32(FRACTION).unwrap(), 0.032);
    m.set_u32(TICK, 16 + 250).unwrap();
    m.set_u32(UI_MUSIC_STATE.base + 8, 1).unwrap();
    assert_eq!(update(&mut m, 0.25, false).unwrap().0, 0.0);
    assert_eq!(m.f32(FRACTION).unwrap(), 0.032);
    assert_eq!(update(&mut m, 0.625, false).unwrap().0, 0.35);
    assert_eq!(m.f32(FRACTION).unwrap(), 0.032, "same tick cannot advance");
}

#[test]
#[ignore = "reads the owner's base XBE (H2_XBE)"]
fn widget_target_and_published_fraction_match_the_lifted_widget() {
    use ir::interp::Cpu;
    use lifted::{code::step, image::Image};

    let image = Image::require();
    let mut code = image.original();
    let mut rust = FlatMemory {
        base: 0,
        bytes: image.ram.bytes.clone(),
    };
    setup(&mut rust);
    let mut retail = ir::interp::FlatMemory {
        base: 0,
        bytes: rust.bytes.clone(),
    };
    const STACK: u32 = 0x007f_f000;
    const EXIT: u32 = 0xffff_fff0;
    assert!(retail.load(STACK, &EXIT.to_le_bytes()));
    for (elapsed, raw, span, music) in [
        (16u32, 0.25f32, 1000u32, true),
        (28, 0.375, 1000, true),
        (143, 0.125, 1000, false),
        (512, 0.75, 1000, false),
        (514, 0.8, 1, true),
        (544, 1.0, 0, true),
    ] {
        for (addr, value) in [
            (TICK, elapsed),
            (WIGL + 0x1c0, span),
            (UI_MUSIC_STATE.base + 8, u32::from(!music)),
        ] {
            rust.set_u32(addr, value).unwrap();
            assert!(retail.load(addr, &value.to_le_bytes()));
        }
        let mut cpu = Cpu {
            eip: 0x2c52e7,
            ..Cpu::default()
        };
        cpu.gpr[4] = STACK;
        for _ in 0..2000 {
            if cpu.eip == EXIT {
                break;
            }
            if cpu.eip == 0x122dd0 {
                // Supply identical map-cache input to both consumers. All
                // widget, tag selection, clock and music code executes.
                cpu.eip = retail.read_u32(cpu.gpr[4]).unwrap();
                cpu.gpr[4] += 12;
                cpu.xmm[0] = u128::from(raw.to_bits());
            } else {
                step(&mut code, &mut cpu, &mut retail).unwrap();
            }
        }
        assert_eq!((cpu.eip, cpu.gpr[4]), (EXIT, STACK + 8));
        let (target, eax) = update(&mut rust, raw, false).unwrap();
        assert_eq!(
            (cpu.xmm[0], cpu.gpr[0]),
            (u128::from(target.to_bits()), eax)
        );
        for addr in [INITIAL, FRACTION, STAMP] {
            assert_eq!(
                rust.u32(addr).unwrap(),
                retail.read_u32(addr).unwrap(),
                "tick {elapsed} at {addr:#x}"
            );
        }
    }
}

/// 05a's main menu: `ui\ui_shared_globals` holds a 5,500 ms fade.
const RETAIL_FADE_MS: u32 = 5500;

#[test]
fn fast_fade_shortens_only_a_longer_fade() {
    assert_eq!(paced(5500, true), FAST_FADE_MS);
    assert_eq!(paced(5500, false), 5500);
    assert_eq!(paced(300, true), 300);
    assert_eq!(paced(0, true), 0);
    assert_eq!(paced(-1, true), -1);
}

#[test]
fn fast_fade_limits_the_step_and_weighs_the_music_by_the_short_fade() {
    for fast in [false, true] {
        let mut m = FlatMemory::new(0x0040_0000, 0x22_0000);
        setup(&mut m);
        m.set_u32(WIGL + 0x1c0, RETAIL_FADE_MS).unwrap();
        // 32 ms since the last step, 500 ms since the music stopped.
        let (target, _) = update(&mut m, 0.25, fast).unwrap();
        let span = if fast { 500.0 } else { 5500.0 };
        assert_eq!(target, 0.3 * (500.0f32 / span).min(1.0), "fast {fast}");
        assert_eq!(
            m.f32(FRACTION).unwrap(),
            (32.0f64 / f64::from(span)) as f32,
            "fast {fast}"
        );
    }
}

#[test]
fn fade_complete_is_0x235cbf_at_the_paced_length() {
    let mut m = FlatMemory::new(0x0040_0000, 0x22_0000);
    setup(&mut m);
    m.set_u32(WIGL + 0x1c0, RETAIL_FADE_MS).unwrap();
    // 500 ms since the stop: not more than the short fade.
    assert!(!fade_complete(&m, true).unwrap());
    m.set_u32(TICK, 17).unwrap();
    assert!(fade_complete(&m, true).unwrap());
    assert!(!fade_complete(&m, false).unwrap());
    // The music still wanted, or its sound still held: never complete.
    m.set_u32(UI_MUSIC_STATE.base + 8, 1).unwrap();
    assert!(!fade_complete(&m, true).unwrap());
    m.set_u32(UI_MUSIC_STATE.base + 8, 0).unwrap();
    m.set_u32(UI_MUSIC_STATE.base + 0x10, 7).unwrap();
    assert!(!fade_complete(&m, true).unwrap());
}

/// A loaded map from the music's stop: the milliseconds until the
/// published fraction is within retail's epsilon of 1 and the fade is
/// complete, the two the widget waits for before the campaign start.
fn ms_to_start(fast: bool) -> u32 {
    let mut m = FlatMemory::new(0x0040_0000, 0x22_0000);
    setup(&mut m);
    m.set_u32(WIGL + 0x1c0, RETAIL_FADE_MS).unwrap();
    m.set_u32(STAMP, 16).unwrap();
    m.set_u32(UI_MUSIC_STATE.base + 0x14, 16).unwrap();
    for ms in (0..20_000).step_by(33) {
        m.set_u32(TICK, 16 + ms).unwrap();
        update(&mut m, 1.0, fast).unwrap();
        let shown = m.f32(FRACTION).unwrap();
        if (1.0 - shown).abs() < 0.0001 && fade_complete(&m, fast).unwrap() {
            return ms;
        }
    }
    panic!("the widget never finished (fast {fast})");
}

#[test]
fn with_fast_fade_a_loaded_level_starts_half_a_second_after_the_stop() {
    let fast = ms_to_start(true);
    assert!((500..600).contains(&fast), "{fast} ms");
    let retail = ms_to_start(false);
    assert!((5500..5600).contains(&retail), "{retail} ms");
}

#[test]
fn the_hastened_stop_is_the_wigl_music_loop_and_only_when_shortened() {
    let mut m = FlatMemory::new(0x0040_0000, 0x22_0000);
    setup(&mut m);
    m.set_u32(WIGL + 0x1c0, RETAIL_FADE_MS).unwrap();
    m.set_u32(WIGL + 0x1bc, 0xe527_0307).unwrap();
    assert_eq!(hastened_stop(&m, true).unwrap(), Some((0xe527_0307, 500)));
    assert_eq!(hastened_stop(&m, false).unwrap(), None);
    // A scenario fade already as short keeps its track's own fade-out.
    m.set_u32(WIGL + 0x1c0, 400).unwrap();
    assert_eq!(hastened_stop(&m, true).unwrap(), None);
    m.set_u32(WIGL + 0x1c0, RETAIL_FADE_MS).unwrap();
    m.set_u32(WIGL + 0x1bc, u32::MAX).unwrap();
    assert_eq!(hastened_stop(&m, true).unwrap(), None);
}
