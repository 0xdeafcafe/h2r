//! Materials as tabs: opened in front, asked about before they close, and
//! saved into the package as one item.
use shader_edit::graph::{Kind as Node, Op, Template};

use super::MaterialAction;
use crate::app::shell::Doc;
use crate::app::{Action, Answer, App};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("h2studio-material-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_with(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

fn start(app: &mut App) -> u64 {
    app.dispatch(Action::Material(MaterialAction::New(Some(Template::Metal))));
    app.shader_graphs.all().last().expect("a material").id
}

fn add_a_pulse(app: &mut App, graph: u64) {
    let kind = Node::all()
        .into_iter()
        .find(|k| k.label() == "Time")
        .expect("a clock");
    let ops = vec![Op::Add {
        kind,
        at: [-900.0, 0.0],
    }];
    app.dispatch(Action::Material(MaterialAction::Graph {
        graph,
        ops,
        run: None,
    }));
}

#[test]
fn a_new_material_is_a_tab_in_front() {
    let t = Temp::new("new");
    let mut app = app_with(&t);
    let id = start(&mut app);
    let doc = Doc::Material(id);
    assert_eq!(app.front_doc(), Some(doc));
    assert!(!app.doc_dirty(doc), "nothing is changed yet");
    app.dispatch(Action::CloseDoc(doc));
    assert!(app.pending().is_none(), "so nothing is asked");
    assert!(app.shader_graphs.all().is_empty());
    assert_ne!(app.front_doc(), Some(doc));
}

#[test]
fn a_changed_material_is_asked_about_and_undone() {
    let t = Temp::new("ask");
    let mut app = app_with(&t);
    let id = start(&mut app);
    let doc = Doc::Material(id);
    let nodes = |app: &App| app.shader_graphs.get(id).unwrap().doc.graph().nodes.len();
    let before = nodes(&app);
    add_a_pulse(&mut app, id);
    assert_eq!(nodes(&app), before + 1);
    assert!(app.doc_dirty(doc));
    assert_eq!(app.doc_can(doc), (true, false));
    app.undo_redo_doc(doc, true);
    assert_eq!(
        (nodes(&app), app.doc_can(doc), app.doc_dirty(doc)),
        (before, (false, true), false)
    );
    app.undo_redo_doc(doc, false);

    app.dispatch(Action::CloseDoc(doc));
    assert!(app.pending().is_some());
    app.resolve(Answer::Cancel);
    assert_eq!(nodes(&app), before + 1);
    app.dispatch(Action::Quit);
    assert!(app.pending().is_some(), "quitting asks as well");
    app.resolve(Answer::Cancel);
    app.dispatch(Action::CloseDoc(doc));
    app.resolve(Answer::Discard);
    assert!(app.shader_graphs.all().is_empty());
}

#[test]
fn a_material_saves_into_the_package_and_opens_from_it() {
    let t = Temp::new("save");
    let mut app = app_with(&t);
    let id = start(&mut app);
    let ops = vec![Op::Rename {
        name: "Door Paint".into(),
    }];
    app.dispatch(Action::Material(MaterialAction::Graph {
        graph: id,
        ops,
        run: None,
    }));
    app.dispatch(Action::Material(MaterialAction::Save(id)));
    assert!(!app.doc_dirty(Doc::Material(id)));
    let path = app
        .shader_graphs
        .get(id)
        .unwrap()
        .path
        .clone()
        .expect("a file");
    assert!(
        path.ends_with("materials/door-paint.h2shader"),
        "{}",
        path.display()
    );

    // The second save is the same item.
    add_a_pulse(&mut app, id);
    let saved = app.save_material(id).expect("saved");
    assert_eq!(saved, path);
    let packages = app.data_root().join(::workspace::PACKAGES_DIR);
    let package = packages.join(
        path.strip_prefix(&packages)
            .unwrap()
            .components()
            .next()
            .unwrap(),
    );
    let manifest = std::fs::read_to_string(package.join("package.toml")).unwrap();
    assert_eq!(
        manifest.matches("kind = \"material\"").count(),
        1,
        "{manifest}"
    );

    app.dispatch(Action::CloseDoc(Doc::Material(id)));
    app.dispatch(Action::Material(MaterialAction::Open(path.clone())));
    let again = app.shader_graphs.all().first().expect("open again");
    assert_eq!(
        (again.title(), again.is_changed()),
        ("Door Paint".to_owned(), false)
    );

    // One opened from anywhere else goes back there.
    let other = t.0.join("loose.h2shader");
    std::fs::copy(&path, &other).unwrap();
    app.dispatch(Action::Material(MaterialAction::Open(other.clone())));
    let id = app.shader_graphs.all().last().unwrap().id;
    add_a_pulse(&mut app, id);
    assert_eq!(app.save_material(id), Ok(other));
}
