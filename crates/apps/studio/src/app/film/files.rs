//! Short films as files: one text file each, in the data folder's
//! `studio/short-films`. A film keeps names of what is on the disc, and the
//! person's own recordings. In a browser they are among the files it keeps.

use std::path::PathBuf;

use film_desk::Desk;
use hostfs::{self as fs, PathExt};
use short_film::Film;

use crate::app::App;
use crate::app::shell::LinkPage;

const ENDS: &str = "film";

/// `typed` as a film's name, which is its file's too, or why it cannot be.
pub(crate) fn name_of(typed: &str) -> Result<String, String> {
    let name = typed.trim();
    if name.is_empty() {
        return Err("Give it a name first".to_owned());
    }
    if name.starts_with('.') || name.chars().count() > 80 || name.chars().any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        return Err(r#"A name has at most 80 letters, does not start with a full stop and has none of / \ : * ? " < > |"#.to_owned());
    }
    Ok(name.to_owned())
}

impl App {
    pub(crate) fn film_folder(&self) -> PathBuf {
        self.data_root().join("studio").join("short-films")
    }

    /// The films that are kept, by name.
    pub(crate) fn film_names(&self) -> Vec<String> {
        let Ok(files) = fs::read_dir(self.film_folder()) else { return Vec::new() };
        let mut names: Vec<String> = files
            .filter_map(|file| file.ok().map(|f| f.path()))
            .filter(|path| path.fs_is_file() && path.extension().is_some_and(|e| e == ENDS))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub(super) fn film_open(&mut self, name: &str) -> Result<String, String> {
        let name = name_of(name)?;
        if self.film.file.as_ref() == Some(&name) {
            self.film_show();
            return Ok(String::new());
        }
        let path = self.film_folder().join(format!("{name}.{ENDS}"));
        let text = fs::read_to_string(&path).map_err(|why| format!("{name} could not be read: {why}"))?;
        let film = Film::open(&text).map_err(|why| format!("{name} is not a short film ick can open: {why}"))?;
        self.film_put_away()?;
        (self.film.desk, self.film.file) = (Some(Desk::new(film)), Some(name.clone()));
        self.film.rev += 1;
        self.open_link_page(LinkPage::ShortFilm);
        Ok(format!("{name} is open"))
    }

    /// Write the film to the file of its name. A film that was given another
    /// name moves: its old file goes when the new one is whole.
    pub(super) fn film_save(&mut self) -> Result<String, String> {
        let folder = self.film_folder();
        let taken = self.film_names();
        let was = self.film.file.clone();
        let desk = self.film.open()?;
        let name = name_of(&desk.film().name)?;
        if was.as_ref() != Some(&name) && taken.iter().any(|n| n.eq_ignore_ascii_case(&name)) && !was.as_ref().is_some_and(|w| w.eq_ignore_ascii_case(&name)) {
            return Err(format!("There is a film called {name} already. Give this one another name"));
        }
        let text = desk.film().save()?;
        let file = folder.join(format!("{name}.{ENDS}"));
        let part = folder.join(format!(".{name}.{ENDS}.part"));
        let wrote = fs::create_dir_all(&folder).and_then(|()| fs::write(&part, text)).and_then(|()| fs::rename(&part, &file));
        wrote.map_err(|why| format!("{name} was not saved: {why}"))?;
        if let Some(old) = was.filter(|old| !old.eq_ignore_ascii_case(&name)) {
            // The film is whole in its new file: only its old name is left over.
            if let Err(why) = fs::remove_file(folder.join(format!("{old}.{ENDS}"))) {
                self.info(format!("The film's old file, {old}.{ENDS}, is still there: {why}"));
            }
        }
        self.film.open()?.is_saved();
        self.film.file = Some(name.clone());
        Ok(format!("{name} is saved"))
    }

    /// Save from the menu and its key.
    pub(crate) fn film_save_pressed(&mut self) {
        let _said = self.film_act(&super::Act::Save {});
    }

    /// Why Save has nothing to do.
    pub(crate) fn film_save_off(&self) -> Option<&'static str> {
        match &self.film.desk {
            None => Some("Start a short film first"),
            Some(_) if !self.film.unsaved() => Some("Nothing has changed since it was saved"),
            Some(_) => None,
        }
    }
}
