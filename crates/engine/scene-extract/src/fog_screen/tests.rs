use super::*;

fn fog(colour: [f32; 3], density: f32, start: f32, opaque: f32) -> SkyFog {
    SkyFog { colour, density, start, opaque }
}

fn view(sky: SkyScreen) -> ScreenView {
    ScreenView { sky, near: 0.0625, far: 1024.0, size: (640, 480) }
}

/// A sky with `fog_a` alone (68 of 91 retail skies): mode 1, and with
/// `fog_b`'s density 0 the other setup asks the weather plate first
/// (kind 1 over `fog_a`'s start and opaque distance), which places it.
/// The fog starts at 0, so the plate's depth is held to the near limit
/// and its depth test is off.
#[test]
fn a_sky_with_one_fog_draws_the_weather_plate() {
    let sky = SkyScreen { fog_a: Some(fog([0.5, 0.6, 0.7], 0.4, 0.0, 700.0)), ..SkyScreen::default() };
    let (block, draw) = screen_fog(&fixture::image(), &view(sky)).expect("every word the pass reads is given");
    assert_eq!(block.mode, 1);
    assert_eq!((block.fog_a.density, block.fog_a.opaque), (0.4, 700.0));
    // fog_b has no density: the default colour, start and opaque 0.
    assert_eq!(block.fog_b, fog(fixture::DEFAULT_COLOUR, 0.0, 0.0, 0.0));
    let ScreenFan::Other { positions, depth_test, plate, .. } = draw else { panic!("mode 1 draws the other setup: {draw:?}") };
    assert!(plate, "PLATE (+0x40) 0 asks the plate first");
    assert!(!depth_test, "the plate's depth was held to the limit");
    assert_eq!(positions.map(|p| [p[0], p[1]]), [[0.0, 0.0], [0.0, 480.0], [640.0, 480.0], [640.0, 0.0]]);
}

/// Both fogs: `fog_b`'s density is not 0, so the strip over the depth's
/// words and the ramp, tested `GL_GREATER` (`+0x11` clear: no tint).
#[test]
fn a_sky_with_two_fogs_draws_the_ramp_strip() {
    let sky = SkyScreen {
        fog_a: Some(fog([0.5, 0.6, 0.7], 0.4, 20.0, 700.0)),
        fog_b: Some(fog([0.2, 0.2, 0.3], 0.5, 50.0, 300.0)),
        tint: None,
    };
    let (block, draw) = screen_fog(&fixture::image(), &view(sky)).unwrap();
    assert_eq!((block.mode, block.no_depth_test, block.density), (1, 0, 0.0));
    let ScreenFan::Other { combiner, depth_test, plate, .. } = draw else { panic!("{draw:?}") };
    assert!(!plate && depth_test);
    // Stage 3's constant: the tint's colour and density, none here.
    assert_eq!(combiner[13], 0);
    // Stage 1's constant 0: alpha `(1 - mix) · plate` (0.5), then
    // `fog_a`'s colour times its density (0.2, 0.24, 0.28), each · 255.
    assert_eq!(combiner[10] >> 24, 0x80);
}

/// The third block alone (`block_58`): mode 2, the quad in the tint's
/// colour times its scalar, at the scalar's density. The strip's depth
/// test is off (`+0x11` set: a density above 0 and below 1).
#[test]
fn a_tint_alone_draws_the_quad_in_its_colour() {
    let sky = SkyScreen { tint: Some(SkyTint { colour: [1.0, 0.5, 0.25], scalar: 0.5 }), ..SkyScreen::default() };
    let (block, draw) = screen_fog(&fixture::image(), &view(sky)).unwrap();
    assert_eq!((block.mode, block.thin, block.no_depth_test), (2, 1, 1));
    assert_eq!((block.colour, block.density), ([0.5, 0.25, 0.125], 0.5));
    let ScreenFan::Quad { combiner, positions } = draw else { panic!("{draw:?}") };
    assert_eq!(positions.map(|p| [p[0], p[1]]), [[0.0, 0.0], [0.0, 480.0], [640.0, 480.0], [640.0, 0.0]]);
    // Density, red, green, blue, each · 255 under round to nearest even.
    assert_eq!(combiner[engine::planar_fog::word::CONSTANT0], 0x8080_4020);
}

#[test]
fn a_tint_at_full_density_copies_its_colour_and_sets_its_scalar_to_1() {
    let sky = SkyScreen { tint: Some(SkyTint { colour: [2.0, 0.5, -1.0], scalar: 3.0 }), ..SkyScreen::default() };
    let block = ViewBlock::of_sky(&fixture::image(), &sky);
    assert_eq!((block.tint, block.colour, block.density), ([1.0, 0.5, 0.0, 1.0], [1.0, 0.5, 0.0], 1.0));
    assert_eq!((block.thin, block.no_depth_test, block.plain), (0, 0, [1.0, 0.5, 0.0]));
}

#[test]
fn a_sky_with_no_fog_draws_nothing() {
    let thin = SkyScreen { fog_a: Some(fog([1.0; 3], 1.0e-5, 0.0, 9.0)), ..SkyScreen::default() };
    for sky in [SkyScreen::default(), thin] {
        let (block, draw) = screen_fog(&fixture::image(), &view(sky)).unwrap();
        assert_eq!(block.mode, 0);
        assert_eq!(draw, ScreenFan::Nothing("none"));
    }
}

/// A word neither the block, the view nor the image gives does not
/// read as 0: it faults, and the pass names it.
#[test]
fn a_word_no_source_gives_faults() {
    let image = fixture::image();
    let mut mem = ScreenMemory::new(&image);
    assert_eq!(mem.u32(0x0048_5a80), Err(MemFault { addr: 0x0048_5a80, len: 4, write: false }));
    assert_eq!(mem.u32(0x0045_dbc0), Ok(0x3f80_0000));
    assert!(mem.set_u32(0x0045_dbc0, 0).is_err(), "the image is read-only");
    mem.set_u32(0x0050_9400, 7).unwrap();
    assert_eq!(mem.u32(0x0050_9400), Ok(7));
    assert_eq!(cause(Error::Memory(MemFault { addr: 0x0048_5a80, len: 4, write: false })), "unread 0x00485a80");
    // An image without the disc's words is refused.
    assert!(Image::from_sections(vec![(0x0045_dbc0, 0x3f80_0000u32.to_le_bytes().to_vec())], [0.0; 3]).is_err());
}

/// The fixture's words are the disc image's own, and its default fog
/// colour is too. Skips without `$H2_XBE` (the disc's `default.xbe`).
#[test]
fn the_fixture_is_the_disc_images_words() {
    let Some(path) = std::env::var_os("H2_XBE") else { return };
    let bytes = std::fs::read(&path).expect("$H2_XBE reads");
    let image = Image::read(&bytes).expect("the disc's image");
    for (at, want) in fixture::WORDS {
        assert_eq!(image.word(at), Some(want), "[{at:#010x}]");
    }
    assert_eq!(image.default_colour(), fixture::DEFAULT_COLOUR);
}
