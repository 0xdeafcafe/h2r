use super::*;

struct Saved(std::path::PathBuf);

impl Saved {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sketch-{name}-{}.map", std::process::id()));
        std::fs::write(&path, crate::fixture::fixture_with_textured_bsp()).unwrap();
        Self(path)
    }

    fn readers(&self, count: usize) -> Readers {
        Readers::open(&MapSource::file(&self.0), count, || {}).unwrap()
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn every_item_is_worked_once_and_answered_in_its_order() {
    let map = Saved::new("each");
    let readers = map.readers(3);
    let items: Vec<usize> = (0..40).collect();
    let worked = AtomicUsize::new(0);
    let out = readers.each(&items, |_, _, &i| {
        worked.fetch_add(1, Ordering::Relaxed);
        i * 2
    });
    assert_eq!(out, items.iter().map(|i| i * 2).collect::<Vec<_>>());
    assert_eq!(worked.into_inner(), 40);
    assert!(readers.each(&[] as &[usize], |_, _, &i| i).is_empty());
}

/// The level read in parts on several threads is the level read whole.
#[test]
fn a_level_read_in_parts_is_the_one_read_whole() {
    let map = Saved::new("parts");
    let readers = map.readers(3);
    let (shapes, errors) = readers.shapes();
    assert!(errors.is_empty(), "{errors:?}");
    let (seen, hidden) = base_maps(&shapes, None);
    assert!(!seen.is_empty() && hidden.is_empty());
    let decoded = Decoded { base: readers.images(&seen, whole), stages: Some(readers.stages(&shapes, None)) };
    let parts = readers.worlds(shapes, None, &decoded);

    let mut one = MapSource::file(&map.0).open().unwrap();
    let mut files = crate::scene::resource_files(&MapSource::file(&map.0));
    let (loads, _) = read_all(&mut one, &mut files);
    assert_eq!(parts.len(), loads.len());
    for (a, b) in parts.iter().zip(&loads) {
        assert_eq!((a.stats(), &a.base, &a.pages, &a.base_bitmaps), (b.stats(), &b.base, &b.pages, &b.base_bitmaps));
        assert_eq!(a.render_gap(), b.render_gap());
    }
}

/// The first picture needs no texture, no world program and nothing traced:
/// the lit floor shows grey, then by its base map.
#[test]
fn a_sketch_draws_the_lit_floor_before_the_games_world_is_read() {
    let ctx = match gfx::GfxContext::headless() {
        Ok(ctx) => ctx,
        Err(e) => return eprintln!("no wgpu device ({e}); skipping"),
    };
    let map = Saved::new("draws");
    let readers = map.readers(2);
    let (shapes, _) = readers.shapes();
    let (seen, _) = base_maps(&shapes, None);
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera { target: [half, half, 0.0], yaw: 0.0, pitch: 1.3, distance: 6.0, ..Camera::default() };
    let draw = |load: &NativeLoad| {
        assert!(load.game().is_none());
        let mut world = NativeWorld::new(&ctx.device, &ctx.queue, load, Lighting::Game);
        assert_eq!(world.gap(), None);
        super::super::tests::centre_of(&ctx.device, &ctx.queue, &mut world, &camera).0
    };
    let grey = draw(&shapes[0].sketch(&HashMap::new()));
    assert!(grey[0] > 10 && grey[0].abs_diff(grey[2]) < 6, "{grey:?}");
    let coloured = draw(&shapes[0].sketch(&readers.images(&seen, coarse)));
    assert!(coloured[0] > coloured[1] && coloured[1] > coloured[2], "the base map: {coloured:?}");
}

/// The browser's: read a part at a time by the page's own reader, with
/// nothing the game's programs take.
#[test]
fn a_plain_sketch_has_every_part_and_half_the_vertices() {
    let map = Saved::new("plain");
    let source = MapSource::file(&map.0);
    let (mut one, mut files) = (source.open().unwrap(), crate::scene::resource_files(&source));
    let whole = Shape::read(&mut one, &mut files, 0).unwrap();
    let mut plain = Shape::plain(&mut one, &mut files, 0).unwrap();
    assert!(plain.bytes() < whole.bytes());
    let keys: Vec<LightmapKey> = plain.page_images().into_iter().map(|(key, _)| key).collect();
    for key in keys {
        let page = plain.page_within(&mut files, key, 4096).unwrap();
        plain.light(key, page);
    }
    assert_eq!(plain.pages, whole.pages);

    // Every sketch is as bright as the reader process's, and an object is lit
    // by the pages as they are stored.
    let bright = whole.sketch(&HashMap::new()).pages;
    assert!(bright != whole.pages && !bright.is_empty());
    assert_eq!(plain.plain_sketch(&HashMap::new()).pages, bright);
    assert_eq!(plain.undressed(&HashMap::new(), &HashSet::new()).pages, bright);
    let every = whole.loaded.world.draws.iter().map(|d| (d.owner, d.part)).collect();
    assert!(plain.undressed(&HashMap::new(), &every).pages.is_empty(), "none of it is left to light");
    let stored = NativeLoad { pages: whole.pages.clone(), ..whole.sketch(&HashMap::new()) };
    let at = [crate::fixture::TEX_FLOOR / 2.0, crate::fixture::TEX_FLOOR / 2.0, 0.5];
    let lit = LevelLights::of_shapes(std::slice::from_ref(&plain), &HashMap::new()).at(at);
    assert!(lit.is_some());
    assert_eq!(lit, LevelLights::of(&[stored]).at(at));

    let head = tags::Image::read(&mut one, plain.base_bitmaps()[0], 0).unwrap();
    let image = image_within(&head, &mut files, 4096).unwrap();
    let small = image_within(&head, &mut files, 1).unwrap();
    assert!(small.width <= image.width && small.height <= image.height);
    let load = plain.plain_sketch(&HashMap::from([(plain.base_bitmaps()[0], image)]));
    assert_eq!(load.stats().draws, whole.loaded.world.draws.len());
    let count = |parts: &[(Owner, Vec<Tri>)]| parts.iter().map(|(_, tris)| tris.len()).sum::<usize>();
    let [rest, taken] = plain.surface(&|_| false);
    assert_eq!((count(&rest), count(&taken)), (load.triangles().len(), 0));
    let [rest, taken] = plain.surface(&|_| true);
    assert_eq!((count(&rest), count(&taken)), (0, load.triangles().len()));
}

#[test]
fn an_image_is_kept_from_the_first_level_that_is_small_enough() {
    let level = |side: u32| vec![side as u8; (side * side * 4) as usize];
    let image = Image::from_rgba(8, 8, level(8), vec![level(4), level(2), level(1)]);
    assert_eq!(within(image.clone(), 8), image);
    assert_eq!(within(image.clone(), 5), Image::from_rgba(4, 4, level(4), vec![level(2), level(1)]));
    assert_eq!(within(image, 1), Image::from_rgba(1, 1, level(1), Vec::new()));
    let alone = Image::from_rgba(8, 8, level(8), Vec::new());
    assert_eq!(within(alone.clone(), 2), alone, "it has nothing smaller");
}

#[test]
fn the_view_goes_first_and_the_nearest_of_it() {
    let view = View { eye: [0.0; 3], forward: [1.0, 0.0, 0.0] };
    let at = |x: f32| Aabb { min: [x, -1.0, -1.0], max: [x + 1.0, 1.0, 1.0] };
    let (near, far, behind) = (view.sees(&at(4.0)), view.sees(&at(40.0)), view.sees(&at(-9.0)));
    assert!(near.1 && far.1 && !behind.1, "{near:?} {far:?} {behind:?}");
    assert!(near.0 < far.0);
    assert!(view.sees(&at(-1.0)).1, "the eye is on its face");
}

/// The game's programs double the light they multiply; a sketch's pass takes
/// it as it is, so its pages carry the double.
#[test]
fn a_sketchs_pages_are_as_bright_as_the_game_draws_them() {
    let key = LightmapKey { page: 0, palette: None };
    let page = Image::from_rgba(2, 1, vec![20, 40, 60, 9, 100, 200, 50, 255], vec![vec![0, 0, 0, 7]]);
    let bright = as_bright(&HashMap::from([(key, page)])).remove(&key).unwrap();
    assert_eq!(bright.rgba, [40, 80, 120, 9, 127, 255, 63, 255], "its hue stays where it stops at full");
    assert_eq!(bright.mips, [[0, 0, 0, 7]]);
}
