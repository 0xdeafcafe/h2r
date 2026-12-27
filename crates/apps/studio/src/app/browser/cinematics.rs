//! The Cinematic page in the browser (docs/apps/studio/design/cinematic.md,
//! "In the browser"): a camera that another tool animated comes from the
//! page's picker or is dropped, where the native build asks for its path.

use std::path::Path;

use super::App;
use super::shell::Page;
use crate::web::start::Ask;

/// The files of an animated camera, as the page's picker takes them.
const CAMERA: &str = ".jma";

/// Where one is while it is read. The shot it becomes is the cinematic's.
const CAMERAS: &str = "/camera";

impl App {
    /// Shows the picker for one.
    pub(crate) fn ask_camera(&mut self) {
        self.start.ask(Ask::Text(CAMERA));
    }

    /// Whether the file `name` is one, and the Cinematic page is there to
    /// take it.
    pub(crate) fn takes_camera(&self, name: &str) -> bool {
        name.to_ascii_lowercase().ends_with(CAMERA) && self.front_page() == Page::Cinematics && self.session.is_open()
    }

    /// It comes in as a shot of the cinematic shown, or of a new one when one
    /// is asked for or none of the package's is shown.
    pub(crate) fn camera_came(&mut self, name: &str, bytes: &[u8]) {
        let path = Path::new(CAMERAS).join(name.rsplit(['/', '\\']).next().unwrap_or(name));
        let _ = hostfs::remove_dir_all(CAMERAS);
        if let Err(why) = hostfs::create_dir_all(CAMERAS).and_then(|()| hostfs::write(&path, bytes)) {
            return self.error(format!("{name}: {why}"));
        }
        for action in self.cinematic_bring(path, self.cinematics.authored.form.is_some()) {
            self.dispatch(action);
        }
    }
}
