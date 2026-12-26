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

#[test]
fn the_view_goes_first_and_the_nearest_of_it() {
    let view = View { eye: [0.0; 3], forward: [1.0, 0.0, 0.0] };
    let at = |x: f32| Aabb { min: [x, -1.0, -1.0], max: [x + 1.0, 1.0, 1.0] };
    let (near, far, behind) = (view.sees(&at(4.0)), view.sees(&at(40.0)), view.sees(&at(-9.0)));
    assert!(near.1 && far.1 && !behind.1, "{near:?} {far:?} {behind:?}");
    assert!(near.0 < far.0);
    assert!(view.sees(&at(-1.0)).1, "the eye is on its face");
}
