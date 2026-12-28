//! What the owner is looking at, as the small labels above the box and as
//! the lines that go along with a message (docs/apps/studio/assistant.md,
//! "What goes along").

use crate::app::{App, Selection, tag_api};

use super::conversation::About;

/// The most things of a selection that are named.
const NAMED: usize = 8;

/// One label. The owner takes it off by its [`Self::kind`] and words, so it
/// is back once it would say something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub kind: &'static str,
    /// What the label says.
    pub short: String,
    /// What the program is told.
    pub long: String,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What a new conversation is about now.
    pub fn assistant_about(&self) -> About {
        let tag = self.front_tag_doc().map(|id| self.doc_id(crate::app::Doc::Tag(id)));
        About { package: self.edit_target(), map: self.loaded_map().map(str::to_owned), tag }
    }

    /// Every label there is now, the ones the owner took off too.
    pub fn assistant_labels(&self) -> Vec<Label> {
        let mut out = Vec::new();
        let mut add = |kind, short: String, long: String| out.push(Label { kind, short, long });
        let about = self.assistant_about();
        if let Some(id) = &about.package {
            let name = self.package_name(id);
            add("Package", name.clone(), format!("Package that changes are saved to: {name} (id {id})"));
        }
        if let Some(map) = &about.map {
            let name = self.name_of_map(map);
            add("Map", name.clone(), format!("Map open: {name} ({map})"));
        }
        if let Some(tag) = &about.tag {
            let name = tag.rsplit('\\').next().unwrap_or(tag).to_owned();
            add("Tag", name, format!("Tag in front: {tag}"));
        }
        if let (Some(_), Some(s)) = (&about.map, self.session.scenario()) {
            let picked = self.session.selection();
            let named: Vec<String> =
                picked.iter().take(NAMED).map(|&(kind, index)| tag_api::placement_label(s, kind, index)).collect();
            match named.first() {
                Some(one) => {
                    let short = if picked.len() == 1 { one.clone() } else { format!("{} selected", picked.len()) };
                    let more = if picked.len() > NAMED { format!(" and {} more", picked.len() - NAMED) } else { String::new() };
                    add("Selection", short, format!("Selected in the level: {}{more}", named.join(", ")));
                }
                None => {
                    if let Some(Selection::Tag(id)) = self.selection()
                        && let Some(t) = self.tags.tag(id)
                    {
                        let name = t.name.rsplit('\\').next().unwrap_or(&t.name).to_owned();
                        add("Selection", name, format!("Selected: {}", t.name));
                    }
                }
            }
            let (eye, to) = (self.session.camera().eye(), self.session.camera().forward());
            let at = |v: [f32; 3]| format!("{:.1}, {:.1}, {:.1}", v[0], v[1], v[2]);
            add("Camera", "Camera".to_owned(), format!("Camera at {}, looking along {}", at(eye), at(to)));
        }
        let page = self.front_page();
        let title = self.page_title(page);
        // The level's own page and a tag's say nothing the labels before did not.
        if !out.iter().any(|l| l.short == title) {
            out.push(Label { kind: "Tab", long: format!("Page in front: {title}"), short: title });
        }
        out
    }
}
