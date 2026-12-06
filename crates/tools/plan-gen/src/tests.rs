//! The Boarding Lock study through the generator (docs/apps/studio/blockout.md,
//! slice 6): its exact brushes, a second run byte-equal, the malformed plans
//! refused, and a hand edit left alone on a second pass.

use blockout_build::{Document, Starter};

use crate::fixtures::{BOARDING_LOCK_PLAN, BOARDING_LOCK_PROPOSAL, BOARDING_LOCK_SOURCE};
use crate::{Options, Plan, Proposal, Refusal, Section, Status, generate};

fn plan() -> Plan {
    Plan::parse(BOARDING_LOCK_PLAN).expect("the Boarding Lock plan reads")
}

fn source() -> Document {
    Document::parse(BOARDING_LOCK_SOURCE).expect("the Boarding Lock block-out reads")
}

fn run(plan: &Plan) -> Result<Proposal, Refusal> {
    generate(plan, &source(), Options::default())
}

#[test]
fn boarding_lock_gives_the_studys_exact_brushes() {
    let p = run(&plan()).expect("the plan generates");
    let want = Document::parse(BOARDING_LOCK_PROPOSAL).expect("the study's proposal reads");
    assert_eq!(p.document, want, "brush for brush, value for value");
    // The east cover mark is 0.6 units east of the brush it replaces: the
    // only brush that changes. The seven hand-made brushes keep their order
    // and values.
    assert_eq!(p.receipt.changed, ["cargo-cover-b"]);
    let east = p.document.brush("cargo-cover-b").unwrap();
    assert_eq!((east.at, east.size), ([3.0, 0.6, 0.0], [220, 100, 90]));
    let ramp = p.document.brush("east-ramp").unwrap();
    assert_eq!((ramp.at, ramp.size, ramp.yaw), ([2.5, -5.8, 0.0], [400, 200, 125], 180.0));
    let statuses: Vec<_> = p.receipt.marks.iter().map(|m| (m.id.as_str(), m.status)).collect();
    assert_eq!(
        statuses,
        [
            ("cargo-west", Status::Unchanged),
            ("cargo-east", Status::Proposed),
            ("south-overlook", Status::Unchanged),
            ("west-approach", Status::Unchanged),
            ("east-approach", Status::Unchanged),
            ("service-way", Status::Unsupported),
            ("boarding-beat", Status::Unread),
        ]
    );
    // The unsupported tunnel is carried with its fields, not dropped.
    let tunnel = p.receipt.mark("service-way").unwrap();
    assert_eq!(tunnel.carried.get("clearance"), Some(&serde_json::json!(0.64)));
    assert_eq!(tunnel.carried.get("width"), Some(&serde_json::json!(2.3)));
    assert!(tunnel.brushes.is_empty());
    assert_eq!(p.receipt.mark("boarding-beat").unwrap().section, Section::Points);
    // It builds: the study's verifier figures had no problem.
    let built = blockout_build::build(&p.document, &Starter::builtin().unwrap()).expect("the proposal builds");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert_eq!(p.document.brushes.len(), 12);
}

#[test]
fn a_second_run_is_byte_equal() {
    let (a, b) = (run(&plan()).unwrap(), run(&plan()).unwrap());
    assert_eq!(a.document.to_yaml().unwrap(), b.document.to_yaml().unwrap());
    assert_eq!(a.receipt.to_json(), b.receipt.to_json());
    // The plan read back from its own YAML is the same plan.
    assert_eq!(Plan::parse(&plan().to_yaml()).unwrap(), plan());
}

/// The eight malformed plans of the study, each refused before anything is
/// proposed, naming the mark or field.
#[test]
fn malformed_plans_are_refused() {
    let base = plan();
    let mut cases: Vec<(&str, Plan, &str)> = Vec::new();

    let mut p = base.clone();
    p.regions[1].id = "cargo-west".into();
    cases.push(("duplicate ids", p, "two marks have this id"));

    let mut p = base.clone();
    let mut wrong = p.paths[0].clone();
    wrong.id = "stray-path".into();
    wrong.brush = None;
    p.regions.push(wrong);
    cases.push(("a path tip in the regions", p, "is a mark of paths, not regions"));

    let mut p = base.clone();
    p.regions[0].outline = Some(vec![[-4.6, -1.6], [-3.6, -1.6], [-2.6, -1.6]]);
    cases.push(("a degenerate region", p, "no area"));

    let mut p = base.clone();
    p.regions[0].outline = Some(vec![[-4.6, -1.6], [-2.4, -1.6], [-2.4, -0.6], [-4.0, -0.6]]);
    cases.push(("a region that is not a rectangle", p, "axis-aligned corners"));

    let mut p = base.clone();
    p.regions[1].outline = Some(vec![[8.0, 0.6], [10.2, 0.6], [10.2, 1.6], [8.0, 1.6]]);
    cases.push(("geometry outside the plan", p, "outside the plan"));

    let mut p = base.clone();
    p.regions.clear();
    p.paths.retain(|m| m.tip != "footpath");
    cases.push(("an empty proposal", p, "nothing to propose"));

    let mut p = base.clone();
    p.regions[2].id = "overlook".into();
    p.regions[2].brush = None;
    cases.push(("an unacknowledged replacement", p, "name it in `brush`"));

    let mut p = base.clone();
    p.regions[0].height = Some(0.905);
    cases.push(("a dimension finer than a hundredth", p, "steps of 0.01"));

    assert_eq!(cases.len(), 8);
    for (what, p, says) in cases {
        let e = run(&p).expect_err(what);
        assert!(e.to_string().contains(says), "{what}: {e}");
    }
}

#[test]
fn a_hand_edited_brush_is_not_overwritten_on_regenerate() {
    let plan = plan();
    let first = run(&plan).unwrap();
    // Accepted, then a person grows the overlook and deletes the west cover.
    let mut edited = first.document.clone();
    let overlook = edited.brushes.iter_mut().find(|b| b.id == "overlook").unwrap();
    overlook.size[2] = 160;
    let hand = overlook.clone();
    edited.brushes.retain(|b| b.id != "cargo-cover-a");

    let again = generate(&plan, &edited, Options { last: Some(&first.receipt), ..Options::default() }).unwrap();
    assert_eq!(again.document.brush("overlook"), Some(&hand), "the hand edit stands");
    assert!(again.document.brush("cargo-cover-a").is_none(), "a brush removed by hand is not made again");
    let south = again.receipt.mark("south-overlook").unwrap();
    assert_eq!(south.status, Status::Conflict);
    assert!(south.why.as_deref().unwrap().contains("edited by hand"));
    assert_eq!(again.receipt.mark("cargo-west").unwrap().status, Status::Conflict);
    // The rest are the mark's own, unchanged since: made again as they were.
    assert_eq!(again.receipt.mark("east-approach").unwrap().status, Status::Unchanged);
    assert!(again.receipt.changed.is_empty(), "{:?}", again.receipt.changed);
    // The conflict is remembered: a third pass still leaves it.
    let third = generate(&plan, &edited, Options { last: Some(&again.receipt), ..Options::default() }).unwrap();
    assert_eq!(third.document.brush("overlook"), Some(&hand));

    // A mark the owner moves still regenerates its own unedited brush.
    let mut moved = plan.clone();
    moved.regions[1].outline = Some(vec![[3.6, 0.6], [5.8, 0.6], [5.8, 1.6], [3.6, 1.6]]);
    let next = generate(&moved, &edited, Options { last: Some(&again.receipt), ..Options::default() }).unwrap();
    assert_eq!(next.receipt.changed, ["cargo-cover-b"]);
    assert_eq!(next.document.brush("cargo-cover-b").unwrap().at[0], 3.6);
}

#[test]
fn only_regenerates_the_marks_named() {
    let mut moved = plan();
    moved.regions[1].outline = Some(vec![[3.6, 0.6], [5.8, 0.6], [5.8, 1.6], [3.6, 1.6]]);
    let only = vec!["south-overlook".to_owned()];
    let p = generate(&moved, &source(), Options { only: Some(&only), ..Options::default() }).unwrap();
    assert!(p.receipt.changed.is_empty());
    assert_eq!(p.receipt.mark("cargo-east").unwrap().status, Status::Kept);
    let unknown = vec!["nope".to_owned()];
    assert!(generate(&moved, &source(), Options { only: Some(&unknown), ..Options::default() }).is_err());
}

/// The `references` block of docs/apps/studio/visual-bible.md: it reads,
/// writes back the same, leaves what the generator makes alone, and a block
/// that names a mark or card the plan does not have is refused.
#[test]
fn a_plans_references_block_reads_and_is_checked() {
    let index = "3f9c".repeat(16);
    let yaml = format!(
        "{BOARDING_LOCK_PLAN}references:\n  index: {index}\n  cards: [steel-gate, steel-plate]\n  by_mark: {{cargo-east: [steel-gate]}}\n"
    );
    let with = Plan::parse(&yaml).expect("a plan with references reads");
    let r = with.references.as_ref().unwrap();
    assert_eq!(r.cards, ["steel-gate", "steel-plate"]);
    assert_eq!(r.by_mark["cargo-east"], ["steel-gate"]);
    assert_eq!(with.check_references(), Ok(()));
    assert_eq!(Plan::parse(&with.to_yaml()).unwrap(), with);
    // The generator makes the same brushes with the block as without it.
    assert_eq!(run(&with).unwrap().document, run(&plan()).unwrap().document);

    let refused = |edit: &dyn Fn(&mut crate::References)| {
        let mut p = with.clone();
        edit(p.references.as_mut().unwrap());
        p.check_references().unwrap_err().at
    };
    assert_eq!(refused(&|r| r.index = "abc".into()), "references.index");
    assert_eq!(refused(&|r| r.cards.clear()), "references.cards");
    assert_eq!(refused(&|r| r.cards.push("steel-gate".into())), "references.cards");
    assert_eq!(
        refused(&|r| {
            r.by_mark.insert("nowhere".into(), vec!["steel-gate".into()]);
        }),
        "references.by_mark.nowhere"
    );
    assert_eq!(
        refused(&|r| {
            r.by_mark.insert("cargo-east".into(), vec!["steel-hall".into()]);
        }),
        "references.by_mark.cargo-east"
    );
    // An unknown field in the block is not a plan.
    assert!(Plan::parse(&format!("{yaml}  style: blue\n")).is_err());
}
