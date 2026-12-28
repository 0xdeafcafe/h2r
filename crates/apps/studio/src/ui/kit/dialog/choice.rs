use super::{Body, Dialog, Icon, Row, Tip, field, size, words};

/// Short lists open in place. Longer ones retain the same face and
/// keyboard controls and open a searchable list with section headings.
pub(crate) struct Choice<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub tip: &'a str,
    pub icon: Icon,
}

impl Choice<'_> {
    pub(crate) fn show(
        &self, body: &Body<'_>, options: &[(&str, &str)], current: usize, query: &mut String,
    ) -> Option<usize> {
        let ui = body.ui;
        let current = current.min(options.len());
        let shown = options.get(current).map_or("Choose…", |opt| opt.1);
        let tip = Tip::new(self.label, self.tip);
        if options.len() <= 8 {
            let names: Vec<_> = options.iter().map(|opt| opt.1).collect();
            return body.form(self.label, |width| {
                field::Combo::new(self.id, tip, shown, width).icon(self.icon).choose(ui, &names, current)
            });
        }
        let pressed = body.form(self.label, |width| {
            super::super::form::picker(ui, self.id, tip, shown, width, Some(self.icon))
        });
        let popup = format!("{}###{}-picker", self.label, self.id);
        if pressed { query.clear(); }
        let mut open = pressed || ui.is_popup_open(&popup);
        if !open { return None; }
        let mut answer = None;
        Dialog::new(&popup).show(ui, &mut open, |list| {
            let picked = list.body(|| {
                if list.search(&format!("{}-search", self.id), "Find a choice", query) {
                    list.select(0);
                }
                let query = query.to_lowercase();
                let filtered: Vec<_> = options.iter().enumerate().filter(|(_, (group, name))| {
                    let haystack = format!("{group} {name}").to_lowercase();
                    query.split_whitespace().all(|word| haystack.contains(word))
                }).collect();
                let initial = filtered.iter().position(|(i, _)| *i == current).unwrap_or_default();
                let mut at = list.cursor(filtered.len(), initial);
                let mut section = "";
                list.well("##choice-list", size::dialog_cap(), || {
                    for (n, &(index, &(group, name))) in filtered.iter().enumerate() {
                        if group != section && !group.is_empty() {
                            super::super::row::group(ui, group);
                        }
                        section = group;
                        let id = format!("{}-{index}", self.id);
                        if list.pick(Row::new(&id, name).icon(self.icon).does(self.tip), n == at) {
                            at = n;
                        }
                    }
                    if filtered.is_empty() { words::muted(ui, "Nothing matches"); }
                });
                list.select(at);
                filtered.get(at).map(|p| p.0)
            });
            let action = list.action(self.id, "Choose", false, picked.is_none().then_some("Find a match first"));
            if action == Some(true) { answer = picked; }
            action.is_some()
        });
        answer
    }
}
