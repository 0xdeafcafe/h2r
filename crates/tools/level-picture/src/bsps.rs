//! A frame per visible group. Compare their depths in screen space, so
//! each instance, doorway and overhang contributes only its visible pixels.
use super::*;

impl LevelPicture {
    /// The caller sets the subset on its scene layers immediately before
    /// drawing. An empty slice restores the ordinary, unfiltered frame.
    pub fn draw_parts(
        &mut self,
        ctx: &gfx::GfxContext,
        level: Level<'_>,
        look: &LevelLook,
        size: [u32; 2],
        mut prepare: impl FnMut(&[usize]),
    ) -> Drawn {
        let Some(b) = &look.bsps else {
            prepare(&[]);
            self.other = Default::default();
            return self.draw_subset(ctx, level, look, size, &[]);
        };
        let groups = [b.full.as_slice(), b.faded.as_slice(), b.highlight.as_slice()];
        let mut frames: [Option<Drawn>; 3] = Default::default();
        let mut pass: usize = 0;
        for (frame, group) in frames.iter_mut().zip(groups) {
            if group.is_empty() {
                continue;
            }
            prepare(group);
            let unseen = self.unseen;
            let picture = if pass == 0 {
                &mut *self
            } else {
                let other = self.other[pass - 1].get_or_insert_with(Default::default).as_mut();
                other.unseen = unseen;
                other
            };
            *frame = Some(picture.draw_subset(ctx, level.clone(), look, size, group));
            pass += 1;
        }
        if pass == 0 {
            prepare(&[]);
            return self.draw_subset(ctx, level, look, size, &[]);
        }
        let [full, faded, highlighted] = frames.each_ref().map(|f| f.as_ref().map(|d| &d.frame));
        let colour = (faded.is_some() || highlighted.is_some())
            .then(|| self.mixer.mix(ctx, full, faded, highlighted));
        let mut drawn = frames.into_iter().flatten().next().unwrap();
        if let Some(colour) = colour {
            drawn.frame.colour = colour;
            drawn.frame.depth = self.mixer.depth();
        }
        drawn
    }
}

/// Studio water documents have positions but no structure field. Locate
/// each triangle on the collision trees once per change of document or view.
pub(super) struct Pools {
    source: Arc<Dressing>,
    selected: Arc<Dressing>,
    subset: Vec<usize>,
    collision: usize,
}

impl Pools {
    pub(super) fn select(
        cache: &mut Option<Self>,
        source: Arc<Dressing>,
        collision: Option<&LevelCollision>,
        subset: &[usize],
    ) -> Arc<Dressing> {
        if subset.is_empty() || source.water.is_empty() {
            return source;
        }
        let key = collision.map_or(0, |c| std::ptr::from_ref(c) as usize);
        if let Some(held) = cache
            && Arc::ptr_eq(&held.source, &source) && held.subset == subset && held.collision == key
        {
            return held.selected.clone();
        }
        let mut selected = (*source).clone();
        for pool in &mut selected.water {
            let corners = &pool.corners;
            pool.triangles.retain(|triangle| {
                let p = std::array::from_fn(|k| {
                    triangle.iter().map(|&i| corners[i as usize][k]).sum::<f32>() / 3.
                });
                let owner = collision.and_then(|c| c.locate(p, None)).map_or(0, |loc| loc.bsp);
                subset.contains(&owner)
            });
        }
        selected.water.retain(|p| !p.triangles.is_empty());
        let selected = Arc::new(selected);
        *cache = Some(Self { source, selected: selected.clone(), subset: subset.to_owned(), collision: key });
        selected
    }
}
