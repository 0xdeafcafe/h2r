//! Follow a disc material into its editable graph. Keep the original tag intact.
use super::*;
use shader_edit::graph::{Document, End, Graph, Kind, NodeId, Op, Template, Value};

fn graph(w: &Walk<'_>, id: u64) -> Result<Graph> {
    Ok(w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.doc.graph().clone())
}

fn node(graph: &Graph, title: &str) -> Result<NodeId> {
    graph.nodes.iter().find(|n| n.title() == title).map(|n| n.id)
        .with_context(|| format!("no {title} node"))
}

fn pane(w: &mut Walk<'_>, place: &str, caption: &str) -> Result<()> {
    // Shared panes also take a slot. Follow the caption across layouts.
    let prefix = format!("{caption}###material-{place}-");
    let item = w.h.scene.items.iter().find(|i| i.label.starts_with(&prefix))
        .with_context(|| format!("no {caption} tab at {place}"))?;
    let selector = item.label[caption.len()..].to_owned();
    w.click(&selector)
}

fn property(w: &mut Walk<'_>, target: &str) -> Result<()> {
    let pane = w.h.scene.items.iter().find(|i| i.label.ends_with(target))
        .with_context(|| format!("missing {target}"))?.window.clone();
    w.reveal(&pane, target)
}

pub(super) fn exactly(w: &mut Walk<'_>, id: u64, before: Graph, op: Op) -> Result<()> {
    let mut expected = Document::open(before.clone()).map_err(|why| anyhow!("{why}"))?;
    expected.apply(&op).map_err(|why| anyhow!("{why}"))?;
    ensure!(&graph(w, id)? == expected.graph(), "expected only {op:?}");
    w.shortcut(Key::Z, false)?;
    ensure!(graph(w, id)? == before, "Undo did not put the graph back");
    w.shortcut(Key::Z, true)?;
    ensure!(&graph(w, id)? == expected.graph(), "Redo did not recover {op:?}");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn material_graph_edits_a_copy_and_keeps_the_source() -> Result<()> {
    walk("assets-material-graph", |run| {
        let mut w = open_level(run)?;
        let mut tag_id = TagId::NULL;
        let mut id = 0;
        w.step("open-copy", |w| {
            tag_id = tag(w, *b"shad", MATERIAL)?;
            pane(w, "left", "Level")?;
            rect(w, "win:###pane-material-level")?;
            pane(w, "left", "Library")?;
            rect(w, "win:###pane-material-library")?;
            w.click("##status-row>###link-pill")?;
            w.key(Key::Escape)?;
            for caption in ["Changes", "Used by", "History"] {
                pane(w, "below", caption)?;
            }
            w.click("tools-material>###material-view-1")?;
            w.input(Step::Wait(4))?;
            let Some(Doc::Material(open)) = w.app.front_doc() else { return Err(anyhow!("Graph did not open")) };
            id = open;
            let source = w.app.shader_doc(tag_id).map_err(anyhow::Error::msg)?;
            ensure!(graph(w, id)? == source.shader.as_graph().map_err(|e| anyhow!("{e}"))?.0, "Graph did not start from this tag");
            Ok(())
        });
        w.step("metal", |w| {
            let before = graph(w, id)?;
            w.click("tools-material>###material-from")?;
            w.click("###menu-material-from-1")?;
            exactly(w, id, before, Op::Start { template: Some(Template::Metal) })?;
            let metal = graph(w, id)?;
            ensure!(metal.nodes.len() == 9, "Metal has the wrong number of nodes");
            for n in &metal.nodes {
                rect(w, &format!("###material-node-{}", n.id.0))?;
            }
            Ok(())
        });
        w.step("tint-amount", |w| {
            let before = graph(w, id)?;
            let paint = node(&before, "Paint")?;
            let title = part(rect(w, &format!("###material-node-{}", paint.0))?, 0.5, 0.08);
            w.click(&point(title))?;
            let target = format!("##node-{}-amount-n", paint.0);
            property(w, &target)?;
            number_type(w, &target, "0.35")?;
            exactly(w, id, before, Op::Value { node: paint, input: "amount".into(), value: Value::Number(0.35) })
        });
        w.step("inspect-paint", |w| {
            let before = graph(w, id)?;
            let paint = node(&before, "Paint")?;
            for section in ["###material-game", "###material-limits"] {
                property(w, section)?;
                w.click(section)?;
                property(w, section)?;
                w.click(section)?;
            }
            property(w, "###material-last-change-name")?;
            let swatch = format!("##node-{}-tint-swatch", paint.0);
            property(w, &swatch)?;
            let mark = format!("##node-{}-tint-mark", paint.0);
            w.click(&mark)?;
            exactly(w, id, before.clone(), Op::Reset { node: paint, input: "tint".into() })?;
            w.shortcut(Key::Z, false)?;
            property(w, "##node-name-field")?;
            edit_box(w, "##node-name-field", "Panel")?;
            exactly(w, id, before, Op::Name { node: paint, name: "Panel".into() })?;
            w.shortcut(Key::Z, false)
        });
        w.step("preview-one-part", |w| {
            let before = graph(w, id)?;
            w.until("an object using the frag grenade material", |w| w.h.scene.find("###material-parts").is_ok())?;
            property(w, "###material-parts")?;
            w.click("###material-parts")?;
            let part = w.h.scene.items.iter().find(|i| i.label.contains("###material-use-"))
                .context("no material in the preview")?.label.clone();
            property(w, &part)?;
            w.click(&part)?;
            w.input(Step::Wait(3))?;
            w.words("##status-row", " only");
            w.click(&part)?;
            w.input(Step::Wait(3))?;
            ensure!(!crate::probe::says("##status-row", "On the ") && graph(w, id)? == before,
                "showing all parts left one selected or changed the graph");
            w.click("###material-parts")
        });
        w.step("move-card", |w| {
            let before = graph(w, id)?;
            let paint = node(&before, "Paint")?;
            let a = part(rect(w, &format!("###material-node-{}", paint.0))?, 0.5, 0.08);
            drag(w, a, [a[0] + 20., a[1] + 18.])?;
            let after = graph(w, id)?;
            let at = after.node(paint).context("lost Paint")?.at;
            ensure!(before.node(paint).unwrap().at != at, "the card stayed still");
            exactly(w, id, before, Op::Arrange { places: vec![shader_edit::graph::Placed { node: paint, at }] })?;
            w.shortcut(Key::Z, false)
        });
        w.step("add-from-toolbar", |w| {
            let before = graph(w, id)?;
            w.click("tools-material>##material-add")?;
            edit_box(w, "##material-find", "Pulse")?;
            let after = graph(w, id)?;
            let added = after.node(before.next_id()).context("no Pulse")?;
            ensure!(matches!(added.kind, Kind::Pulse { .. }), "a different node was added");
            exactly(w, id, before, Op::Add { kind: added.kind.clone(), at: added.at })?;
            w.shortcut(Key::Z, false)
        });
        w.step("join-colour", |w| {
            let before = graph(w, id)?;
            let dirt = node(&before, "Dirt")?;
            let paint = node(&before, "Paint")?;
            let a = center(rect(w, &format!("##material-out-{}-0", dirt.0))?);
            let b = center(rect(w, &format!("##material-in-{}-0", paint.0))?);
            drag(w, a, b)?;
            exactly(w, id, before, Op::Connect { from: End::new(dirt, "colour"), to: End::new(paint, "colour") })?;
            w.shortcut(Key::Z, false)
        });
        w.step("loose-wire-add", |w| {
            let before = graph(w, id)?;
            let dirt = node(&before, "Dirt")?;
            let a = center(rect(w, &format!("##material-out-{}-0", dirt.0))?);
            let room = rect(w, "##material")?;
            let cards = before.nodes.iter().map(|n| rect(w, &format!("###material-node-{}", n.id.0)))
                .collect::<Result<Vec<_>>>()?;
            let b = [0.2, 0.4, 0.6, 0.8].into_iter().flat_map(|x| [0.25, 0.5, 0.75].map(|y| part(room, x, y)))
                .find(|&[x, y]| cards.iter().all(|&[l, t, r, b]| x < l - 16. || x > r + 16. || y < t - 16. || y > b + 16.))
                .context("no empty space beside the ports")?;
            drag(w, a, b)?;
            edit_box(w, "##material-find", "Tint")?;
            let after = graph(w, id)?;
            let added = after.node(before.next_id()).context("no node added on dropping a wire")?;
            let mut expected = Document::open(before.clone()).map_err(|why| anyhow!("{why}"))?;
            let add = Op::Add { kind: Kind::Tint, at: added.at };
            let join = Op::Connect { from: End::new(dirt, "colour"), to: End::new(added.id, "colour") };
            expected.apply_all(&[add, join], None).map_err(|(_, why)| anyhow!("{why}"))?;
            ensure!(&after == expected.graph(), "the loose wire was not joined to the new tint");
            w.shortcut(Key::Z, false)?;
            ensure!(graph(w, id)? == before, "the wire and node should undo together");
            w.shortcut(Key::Z, true)?;
            ensure!(graph(w, id)? == after, "redo lost the wire or its new node");
            w.shortcut(Key::Z, false)
        });
        w.step("duplicate-group-delete", |w| {
            let before = graph(w, id)?;
            let paint = node(&before, "Paint")?;
            let title = part(rect(w, &format!("###material-node-{}", paint.0))?, 0.5, 0.08);
            w.click(&point(title))?;
            w.click("tools-material>##material-duplicate")?;
            let copy = graph(w, id)?;
            ensure!(copy.nodes.len() == before.nodes.len() + 1 && copy.wires == before.wires, "Duplicate changed unrelated nodes");
            w.click("tools-material>##material-group")?;
            w.key(Key::Enter)?;
            ensure!(graph(w, id)?.groups.iter().any(|g| g.nodes == [before.next_id()]), "Group missed the duplicate");
            w.click("tools-material>##material-delete")?;
            ensure!(graph(w, id)?.nodes == before.nodes, "Delete did not restore the original nodes");
            w.click("tools-material>##material-sort")?;
            ensure!(graph(w, id)?.wires == before.wires, "Put in order changed wires");
            w.click("tools-material>##material-fit")
        });
        w.step("nodes-and-panes", |w| {
            w.click("tools-material>##material-preview-place")?;
            w.input(Step::Wait(4))?;
            dock_controls(w, "graph")?;
            w.click("##graph-Close")?;
            w.click("tools-material>###material-view-0")?;
            w.input(Step::Wait(3))?;
            rect(w, "win:###pane-material-graph")?;
            for group in 0..6 {
                let key = format!("###graph-catalogue-group-{group}");
                property(w, &key)?;
                w.click(&key)?;
                property(w, &key)?;
                w.click(&key)?;
            }
            w.click("win:###pane-material-graph")?;
            w.h.hold(Key::ModShift, true);
            let search = w.key(Key::A);
            w.h.hold(Key::ModShift, false);
            search?;
            w.input(Step::Wait(3))?;
            w.input(Step::Type("Texture".into()))?;
            rect(w, "###graph-add-Texture")?;
            ensure!(w.h.scene.find("###graph-add-Pulse").is_err(), "Shift+A did not focus node search");
            w.key(Key::Enter)?;
            for kind in Kind::all() {
                let label = kind.label();
                edit_box(w, "##graph-inventory-find", label)?;
                let key = format!("###graph-add-{label}");
                let before = graph(w, id)?;
                property(w, &key)?;
                w.click(&key)?;
                let after = graph(w, id)?;
                let added = after.node(before.next_id()).context("no new node")?;
                ensure!(added.kind.label() == label, "the wrong kind was added");
                exactly(w, id, before, Op::Add { kind: added.kind.clone(), at: added.at })?;
                w.shortcut(Key::Z, false)?;
            }
            pane(w, "right", "Changes")?;
            rect(w, "###material-change-0")?;
            pane(w, "right", "Used by")?;
            pane(w, "right", "History")?;
            let edited = graph(w, id)?;
            w.click("###material-step-true-0")?;
            ensure!(graph(w, id)? != edited, "history did not undo");
            w.click("###material-step-false-0")?;
            ensure!(graph(w, id)? == edited, "history did not redo");
            pane(w, "right", "Properties")?;
            pane(w, "foot", "Output")?;
            rect(w, "win:###pane-window-jobs")?;
            pane(w, "foot", "Problems")?;
            w.click("###material-problem-0")?;
            rect(w, "win:###pane-material-graph")?;
            Ok(())
        });
        let saved = graph(&w, id)?;
        w.step("return-to-copy", |w| {
            let source = Doc::Tag(tag_id);
            w.click(&format!("##document-tabs>###document-{source:?}"))?;
            w.click("tools-material>###material-view-1")?;
            ensure!(w.app.front_doc() == Some(Doc::Material(id)), "Graph made a second copy");
            ensure!(graph(w, id)? == saved, "returning to Graph lost its unsaved edits");
            Ok(())
        });
        w.step("save-copy", |w| {
            ensure!(!w.app.shown_tags().is_changed(tag_id), "the source tag was changed");
            ensure!(saved.nodes.iter().any(|n| n.kind == Kind::Tint && n.value("amount") == Some(Value::Number(0.35))), "the tint was lost");
            w.shortcut(Key::S, false)
        });
        let path = w.app.shader_graphs.get(id).map_err(anyhow::Error::msg)?.path.clone().context("the material was not saved")?;
        drop(w);
        let mut w = open_level(run)?;
        w.step("reopen-copy", |w| {
            let reply = w.h.api.call(&mut w.app, studio_proto::method::SHADER_GRAPH_OPEN, json!({"path": path}))
                .map_err(|why| anyhow!("{}", why.message))?;
            let opened = reply["graph"].as_u64().context("the file did not reopen")?;
            ensure!(graph(w, opened)? == saved, "the graph changed on reopening");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn weapon_wrap_numbers_pick_and_a_double_click_takes_the_piece() -> Result<()> {
    use crate::app::model_view::bench::Bench;
    use crate::script::Button;
    const SHEET: &str = "###model-lay-easel";
    walk("assets-weapon-wrap", |run| {
        let mut w = open_level(run)?;
        let mut weapon = TagId::NULL;
        w.step("open-weapon-wrap", |w| {
            weapon = tag(w, *b"weap", SNIPER)?;
            if !w.app.shows_model(w.app.front_page()) {
                w.click("##tag-head-more")?;
                w.click("###tag-lens-1")?;
            }
            w.until("weapon model", |w| w.h.scene.find("###model-picture").is_ok())?;
            w.click("###model-picture")?;
            w.key(Key::Key4)?;
            w.until("weapon wrap sheet", |w| w.h.scene.find(SHEET).is_ok())?;
            ensure!(w.app.model_view.state.bench() == Bench::Wrap, "4 did not open Wrap");
            Ok(())
        });
        let before = model_uv(&mut w, weapon)?;
        w.step("pick-keys", |w| {
            w.click(SHEET)?;
            for (key, tip) in [(Key::Key1, "picks a point"), (Key::Key2, "picks the edge"),
                (Key::Key3, "picks a face"), (Key::Key4, "picks all that hangs together")] {
                w.key(key)?;
                w.input(Step::Wait(2))?;
                ensure!(w.app.model_view.state.bench() == Bench::Wrap, "{key:?} left Wrap");
                ensure!(w.h.scene.items.iter().any(|i| i.label.ends_with("##model-lay-pick") && i.tip.contains(tip)),
                    "{key:?} did not set Pick to the mode that {tip}");
            }
            Ok(())
        });
        w.step("double-click", |w| {
            w.key(Key::Key1)?;
            let sheet = rect(w, SHEET)?;
            // A point pick does not take a piece. Try the middle of the
            // picture and the quarters to allow for clear space in the wrap.
            for y in [0.5, 0.4, 0.6, 0.3, 0.7] {
                for x in [0.5, 0.25, 0.75, 0.375, 0.625] {
                    w.input(Step::Click(point(part(sheet, x, y)), Button::Double))?;
                    if w.h.scene.find("##lay-across").is_ok() && w.h.scene.find("###lay-faces-name").is_ok() {
                        ensure!(model_uv(w, weapon)? == before, "picking moved the wrap");
                        return Ok(());
                    }
                }
            }
            Err(anyhow!("no whole piece after double-clicking on the wrap"))
        });
        w.step("bumps", |w| {
            w.click("tools-model>###model-bench-4")?;
            ensure!(w.app.model_view.state.bench() == Bench::Bumps, "Bumps did not open");
            ensure!(!w.app.shown_tags().is_changed(weapon), "the weapon was edited");
            Ok(())
        });
        Ok(())
    })
}

fn dock_controls(w: &mut Walk<'_>, pane: &str) -> Result<()> {
    w.click(&format!("##{pane}-Pane menu"))?;
    w.key(Key::Escape)?;
    w.click(&format!("##{pane}-Hide"))?;
    w.click(&format!("###edge-{pane}"))?;
    w.click(&format!("##{pane}-Pin"))?;
    rect(w, &format!("##{pane}-Hide"))?;
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn missing_picture_and_overlay_are_repaired_independently() -> Result<()> {
    use crate::app::{Action, material::MaterialAction};
    walk("assets-material-repair", |run| {
        // A saved file from another level. All the fixes below are clicks.
        let path = run.data.path().join("metal.h2shader");
        let mut fixture = Document::open(Template::Metal.graph()).map_err(|why| anyhow!("{why}"))?;
        let dirt = node(fixture.graph(), "Dirt")?;
        let mask = node(fixture.graph(), "Scratches")?;
        let base = node(fixture.graph(), "Base picture")?;
        let paint = node(fixture.graph(), "Paint")?;
        let bump = node(fixture.graph(), "Bumps")?;
        let texture = |path: &str| Kind::Texture { picture: path.to_owned(), repeat: true };
        for (node, kind) in [
            (base, texture(BITMAP)),
            (dirt, texture(&format!("{BITMAP}x"))),
            (bump, Kind::Normal { picture: BITMAP.to_owned(), repeat: true }),
        ] {
            fixture.apply(&Op::Settings { node, kind }).map_err(|why| anyhow!("{why}"))?;
        }
        let broken = fixture.graph().clone();
        std::fs::write(&path, serde_json::to_string(&broken)?)?;
        let mut id = 0;
        let mut w = open_level(run)?;
        w.step("open-broken", |w| {
            w.app.dispatch(Action::Material(MaterialAction::Open(path.clone())));
            w.until("two material errors", |w| w.h.scene.find("###material-problem-1-fix").is_ok())?;
            let Some(Doc::Material(open)) = w.app.front_doc() else { return Err(anyhow!("the broken graph did not open")) };
            id = open;
            ensure!(graph(w, id)? == broken, "opening changed the graph");
            w.words("", "2 errors");
            dock_controls(w, "problems")
        });
        w.step("inspect-and-pick", |w| {
            w.click("###material-problem-0")?;
            w.input(Step::Wait(4))?;
            w.click("###node-values")?;
            ensure!(w.h.scene.find(&format!("###node-{}-picture-name", dirt.0)).is_err(), "Values did not fold");
            w.click("###node-values")?;
            rect(w, &format!("###node-{}-picture-name", dirt.0))?;
            w.click("###material-call-pick")?;
            rect(w, "##pick-find")?;
            w.key(Key::Escape)?;
            ensure!(graph(w, id)? == broken, "cancelling the picker changed the graph");
            Ok(())
        });
        let replace = || Op::Settings { node: dirt, kind: texture(BITMAP) };
        w.step("nearest-on-card", |w| {
            w.click("###material-call-fix")?;
            exactly(w, id, broken.clone(), replace())?;
            w.shortcut(Key::Z, false)?;
            w.words("", "The preview shows the last one that worked");
            Ok(())
        });
        w.step("remove-overlay", |w| {
            w.click("###material-problem-1-fix")?;
            exactly(w, id, broken.clone(), Op::TakeOut { nodes: vec![mask] })?;
            ensure!(graph(w, id)?.source(paint, "colour") == Some(&End::new(base, "colour")), "the base picture no longer feeds Paint");
            w.shortcut(Key::Z, false)
        });
        w.step("nearest-in-problems", |w| {
            w.click("###material-problem-0-fix")?;
            exactly(w, id, broken.clone(), replace())?;
            ensure!(w.h.scene.find("###material-problem-0").is_err(), "a problem remained after repair");
            w.shortcut(Key::S, false)
        });
        let saved = graph(&w, id)?;
        drop(w);
        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            w.app.dispatch(Action::Material(MaterialAction::Open(path.clone())));
            w.input(Step::Wait(4))?;
            let Some(Doc::Material(id)) = w.app.front_doc() else { return Err(anyhow!("the repaired graph did not reopen")) };
            ensure!(graph(w, id)? == saved, "the repaired picture did not survive Save");
            Ok(())
        });
        w.step("show-white-surface", |w| {
            let path = path.with_file_name("white.h2shader");
            let mut white = Document::open(Graph::new("White")).map_err(|why| anyhow!("{why}"))?;
            let surface = white.graph().surface().context("missing Surface")?.id;
            for input in ["colour", "reflection"] {
                let op = Op::Value { node: surface, input: input.into(), value: Value::Colour([1.; 3]) };
                white.apply(&op).map_err(|why| anyhow!("{why}"))?;
            }
            std::fs::write(&path, serde_json::to_string(white.graph())?)?;
            w.app.dispatch(Action::Material(MaterialAction::Open(path)));
            w.until("white surface warning", |w| w.h.scene.find("###material-problem-0-fix").is_ok())?;
            let Some(Doc::Material(open)) = w.app.front_doc() else { return Err(anyhow!("the white material did not open")) };
            w.words("", "Colour and Reflection both reach full white");
            w.click("###material-problem-0-fix")?;
            property(w, "###node-values")?;
            property(w, "###material-covers-field")?;
            ensure!(&graph(w, open)? == white.graph(), "Show me edited the surface");
            w.click("##problems-Close")?;
            ensure!(w.h.scene.find("###material-problem-0").is_err(), "Problems stayed open");
            Ok(())
        });
        Ok(())
    })
}
