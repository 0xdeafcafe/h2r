//! Apple signing shows public identities only. Xcode and the Xbox packaging
//! tools read key material when the operator actually starts the recipe.
//! The Android debug key is the one key this page moves: it shows that
//! key's certificate and copies the file on **Export key** and **Import
//! key** (`device_build::android_key`), for a second Mac that updates an
//! app the first one installed.
use super::*;
use crate::device_build::android_key::{self, Refusal};
use crate::device_build::signing::{self, Inventory};
use std::sync::mpsc;

const REPLACE_KEY: &str = "Replace Android debug key###device-key-replace";
const EXPORTED_NAME: &str = "h2-quest-debug.keystore";
const KEY_FILES: &[&str] = &["keystore"];

#[derive(Default)]
pub(super) struct Signing {
    teams: Inventory,
    pending: Option<mpsc::Receiver<Inventory>>,
    requested: bool,
    selected: [String; 2],
    manual: [bool; 2],
    pub(super) xbox_folder: String,
    android: Android,
}

/// The Android debug key: the last reading, the worker reading, exporting
/// or importing it, an import waiting for the operator's Replace, and what
/// the last copy came to.
#[derive(Default)]
struct Android {
    key: android_key::Key,
    read: bool,
    /// Whether the first reading landed.
    looked: bool,
    worker: Option<mpsc::Receiver<Done>>,
    /// The file picked for import and what it holds, until Replace or Cancel.
    offer: Option<(PathBuf, android_key::Certificate)>,
    /// What the last export or import came to, and its tone.
    result: Option<(String, [f32; 4])>,
}

enum Done {
    Read(android_key::Key),
    Exported(PathBuf, Result<android_key::Exported, Refusal>),
    /// The picked file, checked: an import asks before it replaces.
    Checked(PathBuf, Result<android_key::Certificate, Refusal>),
    Imported(Result<android_key::Imported, Refusal>),
}

impl Signing {
    /// The Android key worker's answer, whichever step is open.
    pub(super) fn tick(&mut self) {
        let Some(rx) = self.android.worker.as_ref() else {
            return;
        };
        let done = match rx.try_recv() {
            Ok(done) => Some(done),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.android.result = Some((android_key::Refusal::Tool.words(), theme::WARN));
                None
            }
            Err(mpsc::TryRecvError::Empty) => return,
        };
        self.android.worker = None;
        if let Some(done) = done {
            self.android_landed(done);
        }
    }

    /// One worker at a time reads, exports or imports the key: openssl
    /// and the file copies never hold the window.
    fn android_work(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.android.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    fn android_landed(&mut self, done: Done) {
        let android = &mut self.android;
        match done {
            Done::Read(key) => {
                android.key = key;
                android.looked = true;
            }
            Done::Exported(to, Ok(exported)) => {
                android.result = Some((
                    format!(
                        "Exported to {}. SHA-256 {}.",
                        to.display(),
                        exported.certificate.groups()
                    ),
                    theme::OK,
                ));
            }
            Done::Exported(_, Err(why)) => android.result = Some((why.words(), theme::WARN)),
            Done::Checked(from, Ok(certificate)) => {
                if matches!(&android.key.state, android_key::State::Present(here) if *here == certificate)
                {
                    android.result =
                        Some(("That is already this Mac's debug key.".into(), theme::OK));
                } else {
                    android.offer = Some((from, certificate));
                }
            }
            Done::Checked(_, Err(why)) => android.result = Some((why.words(), theme::WARN)),
            Done::Imported(Ok(imported)) => {
                let words = match &imported.backup {
                    Some(backup) => format!(
                        "Imported key {}. The previous one is kept beside it as {}.",
                        imported.certificate.groups(),
                        backup.file_name().map_or_else(
                            || backup.display().to_string(),
                            |n| n.to_string_lossy().into_owned()
                        )
                    ),
                    None => format!("Imported key {}.", imported.certificate.groups()),
                };
                android.key = android_key::Key {
                    path: android_key::path(),
                    state: android_key::State::Present(imported.certificate),
                };
                android.result = Some((words, theme::OK));
            }
            Done::Imported(Err(why)) => android.result = Some((why.words(), theme::WARN)),
        }
    }

    /// The Replace question for a key the operator picked. A modal: it
    /// blocks until Replace or Cancel.
    pub(super) fn android_dialog(&mut self, ui: &Ui) {
        let Some((from, certificate)) = self.android.offer.clone() else {
            return;
        };
        let here = match &self.android.key.state {
            android_key::State::Present(here) => {
                format!(
                    "This Mac's key {} is kept beside it as a backup.",
                    here.groups()
                )
            }
            android_key::State::Unusable(_) => {
                "The file there now is kept beside it as a backup.".to_owned()
            }
            android_key::State::Missing => "This Mac has no debug key yet.".to_owned(),
        };
        let mut want = true;
        controls::dialog(
            ui,
            REPLACE_KEY,
            &mut want,
            [380.0, 150.0],
            [560.0, 330.0],
            || {
                ui.text_wrapped(&format!(
                    "Make the key {} this Mac's Android debug key? Quest APKs built here are then \
                 signed with it, so they update an app it installed. {here}",
                    certificate.groups()
                ));
                ui.text_wrapped(
                    "Other Android debug apps on this Mac that the previous key signed need \
                 installing again.",
                );
                ui.spacing();
                let mut done = false;
                if theme::button(
                    ui,
                    "Replace key###device-key-replace-yes",
                    theme::ButtonKind::Danger,
                ) {
                    self.android_work(move || {
                        Done::Imported(android_key::import(&from, &android_key::path()))
                    });
                    done = true;
                }
                ui.same_line();
                if controls::ghost(ui, "Cancel", "device-key-replace-no") {
                    done = true;
                }
                done
            },
        );
        if !want {
            self.android.offer = None;
        }
    }

    /// The key's line, and while the first reading is out or the file
    /// cannot sign, what to do about it with its tone.
    fn android_words(&self) -> (String, Option<(String, Option<[f32; 4]>)>) {
        if !self.android.looked {
            return ("Debug key  reading".to_owned(), None);
        }
        match &self.android.key.state {
            android_key::State::Present(certificate) => {
                (format!("Debug key  {}", certificate.groups()), None)
            }
            android_key::State::Missing => (
                "Debug key  none on this Mac yet".to_owned(),
                Some(("Setup or the first build creates the key.".to_owned(), None)),
            ),
            android_key::State::Unusable(why) => (
                "Debug key  unreadable".to_owned(),
                Some((
                    format!("{why} Move the file aside, then run Setup, or Import key."),
                    Some(theme::WARN),
                )),
            ),
        }
    }

    /// Android signing under the Build step: the key, what it is for, and
    /// the two commands that move it between Macs.
    fn android_group(&mut self, ui: &Ui, dialogs: bool) {
        if dialogs && !self.android.read {
            self.android.read = true;
            self.android_work(|| Done::Read(android_key::key()));
        }
        let busy = self.android.worker.is_some();
        let (key, trouble) = self.android_words();
        controls::readout(ui, &key, None);
        controls::note(
            ui,
            "A headset keeps H2 Standalone's saves only for updates signed with the key that \
             installed it. To build updates on another Mac, Export key here and Import key there.",
            None,
        );
        if let Some((words, tone)) = trouble {
            controls::note(ui, &words, tone);
        }
        let key = self.android.key.path.clone();
        let export_off = if busy {
            Some("Working on the key")
        } else if !matches!(self.android.key.state, android_key::State::Present(_)) {
            Some("No debug key to export")
        } else {
            None
        };
        if controls::action_off(ui, "Export key…", "device-key-export", export_off) && dialogs {
            let picked = crate::ui::file_dialog::FileDialog::new()
                .set_file_name(EXPORTED_NAME)
                .add_filter("Android debug keystore", KEY_FILES)
                .save_file();
            if let Some(to) = picked {
                self.android_work(move || {
                    Done::Exported(to.clone(), android_key::export(&key, &to))
                });
            }
        }
        controls::same_line_if_fits(ui, "Import key…");
        if controls::action_off(
            ui,
            "Import key…",
            "device-key-import",
            busy.then_some("Working on the key"),
        ) && dialogs
            && let Some(from) = crate::ui::file_dialog::FileDialog::new()
                .add_filter("Android debug keystore", KEY_FILES)
                .pick_file()
        {
            self.android_work(move || Done::Checked(from.clone(), android_key::read(&from)));
        }
        if let Some((words, tone)) = &self.android.result {
            controls::note(ui, words, Some(*tone));
        }
    }

    fn refresh(&mut self, root: PathBuf) {
        if self.pending.is_some() {
            return;
        }
        self.requested = true;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(signing::discover(&root));
        });
    }

    pub(super) fn team(&self, target: Target) -> String {
        if target.apple() {
            self.selected[usize::from(target == Target::Tvos)]
                .trim()
                .to_string()
        } else {
            String::new()
        }
    }

    pub(super) fn problem(&self, target: Target, action: Action) -> Option<&str> {
        if !target.apple() || !matches!(action, Action::Build | Action::Install) {
            return None;
        }
        let slot = usize::from(target == Target::Tvos);
        if self.manual[slot] && self.selected[slot].trim().is_empty() {
            return Some("Enter your 10-character development team ID.");
        }
        None
    }

    /// How `action` on `target` is signed, in a few words: the line a step
    /// shows where the signing controls are drawn under another step.
    pub(super) fn summary(&self, target: Target, action: Action) -> String {
        if target == Target::Xbox {
            return match self.xbox_folder.trim() {
                "" => "Default development signing folder".into(),
                dir => format!("Signing folder {dir}"),
            };
        }
        if !target.apple() {
            return match &self.android.key.state {
                android_key::State::Present(certificate) => {
                    format!("Android debug key · {}", certificate.groups())
                }
                _ => "This Mac's Android debug key".into(),
            };
        }
        let slot = usize::from(target == Target::Tvos);
        let picked = self.selected[slot].trim();
        if !picked.is_empty() {
            return match self.teams.teams.iter().find(|t| t.id == picked) {
                Some(team) => format!("{} · {}", team.name, team.id),
                None => format!("Team {picked}"),
            };
        }
        if self.manual[slot] {
            return "Team ID not entered".into();
        }
        let configured = if slot == 0 { &self.teams.ios_team } else { &self.teams.tvos_team };
        match (action, configured) {
            (Action::Build, _) => "Unsigned build".into(),
            (_, Some(team)) => format!("Project team · {team}"),
            _ => "Project team".into(),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &Ui,
        target: Target,
        action: Action,
        dialogs: bool,
        root: Option<&PathBuf>,
    ) {
        if target == Target::Xbox {
            theme::group_header(ui, "Xbox signing");
            if dialogs && controls::picker(ui, "Key folder", "device-keys-browse") {
                if let Some(path) = crate::ui::file_dialog::FileDialog::new()
                    .set_title("Xbox development signing folder")
                    .pick_folder()
                {
                    self.xbox_folder = path.display().to_string();
                }
            }
            if dialogs {
                controls::same_line_with_room(ui, 180.);
            }
            ui.set_next_item_width(ui.content_region_avail()[0]);
            ui.input_text("##device-xbox-keys", &mut self.xbox_folder)
                .hint("Default development signing folder")
                .build();
            controls::note(
                ui,
                "Use your existing signing folder or choose an empty one to create a development certificate. Keep it private.",
                None,
            );
        } else if target.apple() {
            theme::group_header(ui, "Apple signing");
            if dialogs
                && !self.requested
                && let Some(dir) = root
            {
                self.refresh(dir.clone());
            }
            if let Some(rx) = self.pending.as_ref() {
                match rx.try_recv() {
                    Ok(v) => {
                        self.teams = v;
                        self.pending = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.teams.note = Some("Could not read signing teams. Try Refresh.".into());
                        self.pending = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            let slot = usize::from(target == Target::Tvos);
            let configured = if slot == 0 {
                &self.teams.ios_team
            } else {
                &self.teams.tvos_team
            };
            let default = if action == Action::Build {
                "Unsigned build".into()
            } else {
                configured
                    .as_ref()
                    .map(|t| format!("Use project team · {t}"))
                    .unwrap_or("Use project team".into())
            };
            let manual = &mut self.manual[slot];
            let selected = &mut self.selected[slot];
            let mut items = vec![(String::new(), default)];
            for team in &self.teams.teams {
                items.push((team.id.clone(), format!("{} · {}", team.name, team.id)));
            }
            if let Some(id) = configured
                && !items.iter().any(|(t, _)| t == id)
            {
                items.push((id.clone(), format!("Project team · {id}")));
            }
            let custom = "Enter team ID…";
            let caption = if *manual {
                custom
            } else {
                items
                    .iter()
                    .find(|(id, _)| id == selected)
                    .map_or(selected.as_str(), |(_, label)| label.as_str())
            };
            ui.text("Development team");
            let width = ui.content_region_avail()[0];
            if let Some(_combo) =
                theme::combo(ui, "##device-teams", caption, (width - 91.).max(100.))
            {
                for (id, label) in &items {
                    if ui
                        .selectable_config(label)
                        .selected(!*manual && *selected == *id)
                        .build()
                    {
                        *manual = false;
                        selected.clone_from(id);
                    }
                }
                if ui.selectable_config(custom).selected(*manual).build() {
                    *manual = true;
                }
            }
            controls::same_line_if_fits(ui, "Refresh");
            let refresh = if self.pending.is_some() {
                controls::readout(ui, "Looking…", None);
                false
            } else {
                controls::action(ui, "Refresh", "device-team-refresh")
            };
            if *manual {
                ui.set_next_item_width(ui.content_region_avail()[0]);
                if ui
                    .input_text("##device-team-id", selected)
                    .hint("Team ID · 10 letters and numbers")
                    .build()
                {
                    selected.make_ascii_uppercase();
                }
            }
            if let Some(note) = &self.teams.note {
                controls::note(ui, note, None);
            } else if !selected.is_empty() {
                controls::note(
                    ui,
                    "Xcode manages signing and provisioning for this team.",
                    None,
                );
            } else if action == Action::Install && configured.is_none() && self.pending.is_none() {
                controls::note(
                    ui,
                    "Choose a development team or configure one in Xcode before installing.",
                    Some(theme::WARN),
                );
            }
            if refresh
                && dialogs
                && let Some(dir) = root
            {
                self.refresh(dir.clone());
            }
        } else {
            theme::group_header(ui, "Android signing");
            self.android_group(ui, dialogs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn certificate(hex: u8) -> android_key::Certificate {
        android_key::Certificate {
            fingerprint: String::from_utf8(vec![hex; 64]).unwrap(),
            from: "2026-01-01".into(),
            until: "2056-01-01".into(),
        }
    }

    /// What the last export or import came to.
    fn said(signing: &Signing) -> Option<(String, [f32; 4])> {
        signing.android.result.clone()
    }

    /// A picked key that is not this Mac's asks before it replaces it. The
    /// key that is already there, a refused file and a finished copy each
    /// say what happened.
    #[test]
    fn an_imported_key_asks_before_it_replaces_this_macs() {
        let (a, b) = (certificate(b'a'), certificate(b'b'));
        let key = PathBuf::from("/home/me/.android/debug.keystore");
        let groups = "BBBB BBBB BBBB BBBB";
        let mut signing = Signing::default();
        let read = android_key::Key {
            path: key.clone(),
            state: android_key::State::Present(a.clone()),
        };
        signing.android_landed(Done::Read(read));
        // The key that is already there needs no Replace.
        let same = PathBuf::from("/out/a.keystore");
        signing.android_landed(Done::Checked(same, Ok(a.clone())));
        assert!(signing.android.offer.is_none());
        let words = "That is already this Mac's debug key.".to_owned();
        assert_eq!(said(&signing), Some((words, theme::OK)));
        // Another Mac's key waits for Replace.
        signing.android.result = None;
        let picked = PathBuf::from("/out/b.keystore");
        signing.android_landed(Done::Checked(picked.clone(), Ok(b.clone())));
        assert_eq!(signing.android.offer, Some((picked, b.clone())));
        assert_eq!(said(&signing), None);
        // Replace said: the import names the key and the backup.
        let imported = android_key::Imported {
            certificate: b.clone(),
            replaced: Some(android_key::State::Present(a)),
            backup: Some(key.with_file_name("debug.keystore.backup")),
        };
        signing.android_landed(Done::Imported(Ok(imported)));
        let present = android_key::State::Present(b.clone());
        assert_eq!(signing.android.key.state, present);
        assert_eq!(signing.android.key.path, android_key::path());
        let words = format!(
            "Imported key {groups}. The previous one is kept beside it as debug.keystore.backup."
        );
        assert_eq!(said(&signing), Some((words, theme::OK)));
        let line = signing.summary(Target::Quest, Action::Install);
        assert!(line.ends_with(groups), "{line}");
        // An export names the file and the key.
        let to = PathBuf::from("/out/quest-debug.keystore");
        let exported = android_key::Exported {
            certificate: b,
            path: to.clone(),
        };
        signing.android_landed(Done::Exported(to.clone(), Ok(exported)));
        let words = format!("Exported to {}. SHA-256 {groups}.", to.display());
        assert_eq!(said(&signing), Some((words, theme::OK)));
        // A file that is no key is refused, in words, without a question.
        let notes = PathBuf::from("/out/notes.txt");
        signing.android_landed(Done::Checked(notes, Err(Refusal::NotADebugKey)));
        let (words, tone) = said(&signing).unwrap();
        assert_eq!(tone, theme::WARN);
        assert!(words.starts_with("That file is not an Android debug keystore"));
    }

    /// Until the key is read, and when its file cannot sign, the page says
    /// so instead of showing a key.
    #[test]
    fn the_key_line_waits_for_the_reading_and_names_a_broken_file() {
        let mut signing = Signing::default();
        assert_eq!(
            signing.android_words(),
            ("Debug key  reading".to_owned(), None)
        );
        signing.android.looked = true;
        let (key, trouble) = signing.android_words();
        assert_eq!(key, "Debug key  none on this Mac yet");
        let words = "Setup or the first build creates the key.".to_owned();
        assert_eq!(trouble, Some((words, None)));
        let broken = "That file is not a keystore.".to_owned();
        signing.android.key.state = android_key::State::Unusable(broken.clone());
        let (key, trouble) = signing.android_words();
        assert_eq!(key, "Debug key  unreadable");
        let words = format!("{broken} Move the file aside, then run Setup, or Import key.");
        assert_eq!(trouble, Some((words, Some(theme::WARN))));
    }
}
