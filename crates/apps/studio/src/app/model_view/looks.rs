//! A model's looks (its `hlmt`'s variants) side by side: which version of
//! each part one wears, what it carries and which is the usual one
//! (docs/apps/studio/design/model.md, "Looks").

use map::TagId;
use serde_json::json;

use super::{Fitted, Garment, Setup, Target, Variant, block, set, wear};
use crate::app::tag_doc::{BlockOp, TagDoc};
use crate::app::{App, tag_api};

/// Which version of a part a look draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wears {
    /// This one, every time.
    One(String),
    /// None of them.
    Nothing,
    /// One of so many, by their chances.
    Chance(usize),
}

impl Wears {
    /// As a cell of the table says it.
    pub fn words(&self) -> String {
        match self {
            Self::One(name) => name.clone(),
            Self::Nothing => "None".to_owned(),
            Self::Chance(n) => format!("{n}, by chance"),
        }
    }
}

impl Variant {
    /// What it draws for `region`, which has the versions `has`. A region it
    /// leaves out draws its first, as in the game.
    pub fn wears(&self, region: &str, has: &[String]) -> Wears {
        let chances = self
            .regions
            .iter()
            .find(|r| r.region == region)
            .map_or(0, |r| {
                r.permutations
                    .iter()
                    .filter(|p| p.probability > 0.0 && (p.hidden || has.contains(&p.name)))
                    .count()
            });
        if chances > 1 {
            return Wears::Chance(chances);
        }
        match self.choice(region, has) {
            Some(p) if p.hidden => Wears::Nothing,
            Some(p) => Wears::One(p.name.clone()),
            None => has
                .first()
                .map_or(Wears::Nothing, |p| Wears::One(p.clone())),
        }
    }

    /// What it carries on the point `marker`.
    pub fn fitted(&self, marker: &str) -> Option<&Fitted> {
        self.objects.iter().find(|o| o.marker == marker)
    }
}

impl Setup {
    /// The model's points that a look carries something on, in the looks'
    /// order.
    pub fn fitting_points(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for o in self.variants.iter().flat_map(|v| &v.objects) {
            if !out.contains(&o.marker.as_str()) {
                out.push(&o.marker);
            }
        }
        out
    }

    /// The versions the model has of `region`.
    pub fn versions(&self, region: &str) -> &[String] {
        self.regions
            .iter()
            .find(|r| r.name == region)
            .map_or(&[], |r| &r.permutations)
    }

    /// A name for a new look that none has: `new_look`, `new_look_2`.
    pub fn new_look_name(&self) -> String {
        let taken = |n: &str| self.variants.iter().any(|v| v.name == n);
        let more = (2..).map(|k| format!("new_look_{k}"));
        std::iter::once("new_look".to_owned())
            .chain(more)
            .find(|n| !taken(n))
            .unwrap_or_default()
    }
}

/// Whether the tag is an object, which says the look it starts with.
fn starts(target: &Target) -> bool {
    !matches!(&target.group.0, b"hlmt" | b"mode")
}

/// The name of the look the object starts with, as the document has it.
pub(super) fn usual_name(doc: &TagDoc, target: &Target) -> Option<String> {
    if !starts(target) {
        return None;
    }
    let tag = tag_api::read_tag(doc, target.tag).ok()?;
    tag["fields"]["default_variant"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
}

/// The end of a tag's name, which is what it is called.
fn short(tag: &str) -> &str {
    tag.rsplit(['\\', ':']).next().unwrap_or(tag)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn dress(
        &mut self,
        setup: &Setup,
        garments: Vec<Garment>,
    ) -> Result<String, String> {
        let hlmt = self.writable_hlmt(setup)?;
        let mut todo = Vec::new();
        for g in garments {
            let v = setup
                .variants
                .get(g.index)
                .ok_or_else(|| format!("no variant {}", g.index))?;
            let Some(row) = setup.regions.iter().find(|r| r.name == g.region) else {
                return Err(format!("the model has no region {:?}", g.region));
            };
            if let Some(p) = g
                .permutation
                .as_ref()
                .filter(|p| !row.permutations.contains(p))
            {
                return Err(format!("region {} has no permutation {p:?}", g.region));
            }
            let wanted = g.permutation.clone().map_or(Wears::Nothing, Wears::One);
            if v.wears(&g.region, &row.permutations) != wanted {
                todo.push(g);
            }
        }
        if todo.is_empty() {
            return Ok("they show that already".to_owned());
        }
        let label = match todo.as_slice() {
            [g] => format!("{} in {}", g.region, setup.variants[g.index].name),
            many => format!("{} parts of looks", many.len()),
        };
        self.tag_step(label.clone(), |app| {
            for g in &todo {
                let mut notes = Vec::new();
                if !wear(
                    app,
                    hlmt,
                    g.index,
                    setup,
                    &g.region,
                    g.permutation.as_deref(),
                    &mut notes,
                )? {
                    return Err(notes.join("; "));
                }
            }
            Ok(())
        })?;
        for g in todo.iter().filter(|g| setup.variant == Some(g.index)) {
            self.model_view.state.overrides.remove(&g.region);
        }
        Ok(label)
    }

    pub(super) fn fit(
        &mut self,
        setup: &Setup,
        index: usize,
        marker: &str,
        object: Option<String>,
    ) -> Result<String, String> {
        let hlmt = self.writable_hlmt(setup)?;
        let v = setup
            .variants
            .get(index)
            .ok_or_else(|| format!("no variant {index}"))?;
        if marker.is_empty() {
            return Err("name the point it goes on".into());
        }
        let list = format!("variants[{index}].objects");
        let at = v.objects.iter().position(|o| o.marker == marker);
        let (label, done) = match (at, object) {
            (None, None) => return Ok(format!("{} carries nothing on {marker}", v.name)),
            (Some(k), None) => {
                let label = format!("nothing on {marker} in {}", v.name);
                (
                    label.clone(),
                    self.tag_step(label, |app| {
                        block(app, hlmt, &list, BlockOp::Remove(k as u32))
                    }),
                )
            }
            (at, Some(object)) => {
                let label = format!("{} on {marker} in {}", short(&object), v.name);
                // Another look that carries the same thing says which of its
                // points goes there.
                let child = setup
                    .variants
                    .iter()
                    .filter_map(|v| v.fitted(marker))
                    .find(|o| o.object.as_ref() == Some(&object))
                    .map(|o| o.child_marker.clone());
                let k = at.unwrap_or(v.objects.len());
                let done = self.tag_step(label.clone(), |app| {
                    if at.is_none() {
                        block(app, hlmt, &list, BlockOp::Add)?;
                        set(
                            app,
                            hlmt,
                            &format!("{list}[{k}].parent_marker"),
                            json!(marker),
                        )?;
                    }
                    if let Some(child) = child.or_else(|| at.is_none().then(String::new)) {
                        set(
                            app,
                            hlmt,
                            &format!("{list}[{k}].child_marker"),
                            json!(child),
                        )?;
                    }
                    set(app, hlmt, &format!("{list}[{k}].object"), json!(object))
                });
                (label, done)
            }
        };
        done.map(|()| label)
    }

    pub(super) fn make_usual(&mut self, setup: &Setup, index: usize) -> Result<String, String> {
        self.writable_hlmt(setup)?;
        let v = setup
            .variants
            .get(index)
            .ok_or_else(|| format!("no variant {index}"))?;
        let target: TagId = setup.target.tag;
        if !starts(&setup.target) {
            return Err(
                "the vehicle, weapon or character says which look is the usual one: open that"
                    .into(),
            );
        }
        let label = format!("{} is the usual look", v.name);
        self.tag_step(label.clone(), |app| {
            set(app, target, "default_variant", json!(v.name))
        })?;
        Ok(label)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RegionRow, VariantPermutation, VariantRegion};
    use super::*;
    use map::FourCC;

    fn choice(name: &str, probability: f32, hidden: bool) -> VariantPermutation {
        VariantPermutation {
            name: name.into(),
            probability,
            hidden,
        }
    }

    fn look(name: &str, turret: &[VariantPermutation], carries: &[(&str, &str)]) -> Variant {
        Variant {
            index: 0,
            name: name.into(),
            regions: vec![VariantRegion {
                region: "turret".into(),
                model_region: 0,
                permutations: turret.to_vec(),
            }],
            objects: carries
                .iter()
                .map(|(m, o)| Fitted {
                    marker: (*m).into(),
                    child_marker: String::new(),
                    object: Some((*o).into()),
                })
                .collect(),
        }
    }

    #[test]
    fn a_look_says_which_version_or_how_many_by_chance() {
        let has = ["base".to_owned(), "gauss".to_owned()];
        let wears = |of: &[VariantPermutation]| look("a", of, &[]).wears("turret", &has);
        assert_eq!(
            wears(&[choice("gauss", 1.0, false)]),
            Wears::One("gauss".into())
        );
        assert_eq!(wears(&[choice("", 1.0, true)]), Wears::Nothing);
        assert_eq!(
            wears(&[choice("base", 1.0, false), choice("gauss", 0.0, false)]),
            Wears::One("base".into())
        );
        assert_eq!(
            wears(&[choice("base", 0.5, false), choice("", 0.5, true)]),
            Wears::Chance(2)
        );
        assert_eq!(
            wears(&[choice("base", 0.5, false), choice("lost", 0.5, false)]),
            Wears::One("base".into())
        );
        assert_eq!(
            look("a", &[], &[]).wears("wheel", &has),
            Wears::One("base".into()),
            "a part it leaves out draws its first"
        );
        assert_eq!(Wears::Chance(3).words(), "3, by chance");
    }

    #[test]
    fn the_points_are_listed_once_and_a_new_look_gets_a_free_name() {
        let setup = Setup {
            target: Target {
                tag: TagId(1),
                group: FourCC(*b"vehi"),
                hlmt: None,
                mode: TagId(2),
                graph: None,
                default_variant: None,
                other: None,
                hands: false,
            },
            variants: vec![
                look("new_look", &[], &[("turret", "vehi:a"), ("seat", "scen:b")]),
                look("gauss", &[], &[("turret", "vehi:c")]),
            ],
            variant: Some(0),
            regions: vec![RegionRow {
                name: "turret".into(),
                permutations: vec!["base".into()],
                picked: None,
                variant: None,
                overridden: false,
            }],
            nodes: 1,
            hlmt_regions: Vec::new(),
        };
        assert_eq!(setup.fitting_points(), ["turret", "seat"]);
        assert_eq!(setup.new_look_name(), "new_look_2");
        assert_eq!(setup.versions("turret"), ["base"]);
        assert!(setup.versions("wheel").is_empty());
        assert_eq!(short(r"vehi:objects\vehicles\warthog"), "warthog");
    }
}
