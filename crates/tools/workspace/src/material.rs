//! The `material` builder: a material of our own, a shader graph as Studio
//! saves it (docs/tools/shader-edit/shader-documents.md). A `material` item
//! adds no tag and changes no map: the renderer that draws it reads the
//! file. One that does not compile yet is still kept, as a script with a
//! mistake in it is.
use shader_edit::graph::{Document, Graph};

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<Graph, Failure> {
    if job.item.tag.is_some() {
        return Err("a material item adds no tag: drop `tag`".into());
    }
    let graph: Graph = serde_json::from_slice(job.source).map_err(|e| format!("not a material: {e}"))?;
    let doc = Document::open(graph).map_err(|e| e.to_string())?;
    Ok(doc.graph().clone())
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map. The source is read again so a build stops on
/// a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

#[cfg(test)]
mod tests {
    use shader_edit::graph::{Graph, Template};

    use crate::check_package;
    use crate::tests::pkg;

    fn found(bytes: &[u8], tag: Option<&str>) -> Vec<String> {
        let item = ("material", "materials/door.h2shader", tag, "all");
        let p = pkg("paint", &[], &[item], &[("materials/door.h2shader", bytes)]);
        check_package(&p).into_iter().map(|f| f.what).collect()
    }

    #[test]
    fn a_material_reads_as_studio_saved_it() {
        for graph in [Template::Metal.graph(), Graph::new("Nothing yet")] {
            let text = serde_json::to_vec_pretty(&graph).unwrap();
            assert_eq!(found(&text, None), Vec::<String>::new());
        }
        assert!(found(b"{}", None)[0].contains("not a material"));
        let text = serde_json::to_vec(&Template::Metal.graph()).unwrap();
        assert!(found(&text, Some("shad:invented\\door"))[0].contains("no tag"));
    }
}
