//! The parts of a game model on the page, for **Build it here**: what
//! `app/extract/model/pieces.rs` reads on a computer, off the open level's
//! own bytes as they come.

use std::collections::HashMap;
use std::sync::Arc;

use map::TagId;
use scenario_edit::native_view::Files;
use structure_import::Material;
use structure_import::level::{shader_cuts_out, shader_picture};
use tags::model::RenderModelGeometry;
use tags::object::Context;

use super::App;
use super::model_build::Parts;
use super::model_view::{read_variants, resolve_in};

impl App {
    /// The parts of the model of `tag`, as its usual look has them. While
    /// their bytes are on their way the refusal is
    /// [`super::art_reads::READING`].
    pub(crate) fn model_parts(&self, tag: TagId) -> Result<Parts, String> {
        self.disc().read(("model parts", u64::from(tag.0)), || self.read_parts(tag))
    }

    fn read_parts(&self, tag: TagId) -> Result<Parts, String> {
        let mut map = self.open_shown_map()?;
        let mut files = self.shown_raw_files()?;
        let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
        let doc = self.shown_tags();
        let target = resolve_in(doc, &ctx, tag)?;
        let geo = RenderModelGeometry::read(&mut map, target.mode, &mut Files(&mut files)).map_err(|e| format!("the render model: {e}"))?;
        let looks = match target.hlmt.filter(|hlmt| doc.tag(*hlmt).is_some()) {
            Some(hlmt) => read_variants(doc, hlmt)?.0,
            None => Vec::new(),
        };
        let usual = target.default_variant.and_then(|n| looks.get(n)).or(looks.first());
        let mut meshes = Vec::new();
        for (n, region) in geo.regions.iter().enumerate() {
            let name = region.name.clone().unwrap_or_else(|| format!("region {n}"));
            let has: Vec<String> =
                region.permutations.iter().enumerate().map(|(k, p)| p.name.clone().unwrap_or_else(|| format!("permutation {k}"))).collect();
            let picked = usual.and_then(|look| look.likeliest(&name, &has)).and_then(|name| has.iter().position(|p| p == name));
            let section = region.permutations.get(picked.unwrap_or(0)).and_then(|p| p.best_section());
            meshes.extend(section.and_then(|section| Parts::mesh(&geo, name, section)).map(Arc::new));
        }
        if meshes.is_empty() {
            return Err("It has nothing to draw".into());
        }
        let mut known = HashMap::new();
        let materials = geo.materials.iter().enumerate().map(|(n, m)| {
            let shader = m.shader.id;
            let path = doc.tag(shader).map(|t| t.name.clone());
            let name = path.as_deref().map_or_else(|| format!("material{n}"), |path| path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned());
            // One without a picture that reads is plain, as on a computer.
            let picture = shader_picture(&mut map, &mut files, shader, &name, &mut known, &mut Vec::new());
            Material { name, colour: [1.0; 4], picture, two_sided: false, cut_out: shader_cuts_out(&mut map, shader) }
        });
        let materials = Arc::new(materials.collect());
        Ok(Parts { meshes, materials })
    }
}
