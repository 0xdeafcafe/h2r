//! The Extract page (docs/apps/studio/extract.md), a page of the strip
//! (`LinkPage::Extract`, Assets > Extract): the tags of the map in front
//! that Extract writes, picked on the left; the output folder, the options
//! and the last run's files on the right.
//!
//! ```text
//! ▣ Extract 3  ascension · 3 picked   [All|Sounds|Models|Bitmaps|Structures|Strings|Scenarios]  [Search]  [Pick shown] [Clear] [Extract]
//! ─────────────────────────────────────────────────────────────────────────────────────────────────────────────
//! [■■■□□□] Extracting objects\weapons\rifle\rifle · 1 of 3
//!  v Sounds (12)                │ Output ───────────────────────────────────
//!  ▌blaster               snd!  │ [/Users/me/extract/ascension      ] [Choose…] [Reveal]
//!  v Models (4)                 │ Sounds ───────────────────────────────────
//!   rifle                 weap  │ ◯ FLAC beside each WAV   ● JSON sidecar
//!                               │ Models ─── [glb] OBJ ◯  Variants [All|...] ...
//!                               │ Last run ─────────────────────────────────
//!                               │  ✓ snd!:blaster   2 files          [Reveal]
//! ```
//!
//! The run writes one tag a frame, and a structure on a thread
//! (`App::extract_tick`); the footer's
//! activity element shows it, and a click on it opens this page.
use dear_imgui_rs::{Ui, WindowFlags};

use super::{controls, states};
use crate::app::App;
use crate::app::extract::{self, Cube, Kind, StringsFormat, Units, Up, VariantFiles};
use crate::app::panel_state::Loading;
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::drawer;

/// The list column's width in a page `width` wide.
fn list_width(width: f32) -> f32 {
    if width < 640.0 { (width * 0.42).floor() } else { (width * 0.34).clamp(300.0, 520.0).floor() }
}

pub(super) fn draw(ui: &Ui, app: &mut App, dialogs: bool) {
    let all = app.extract_candidates();
    let kinds = app.extract.kinds.clone();
    let shown = extract::filter(all.clone(), &app.extract.query, &kinds);
    head(ui, app, &all, &shown);
    progress(ui, app);
    if let Some(note) = &app.extract.note {
        controls::note(ui, note, Some(theme::WARN));
    }
    let width = list_width(ui.content_region_avail()[0]);
    theme::panel_pane(ui, "##extract-tags", width, WindowFlags::empty(), || list(ui, app, &all, &shown));
    drawer::beside(ui);
    theme::panel_pane(ui, "##extract-side", 0.0, WindowFlags::empty(), || {
        output(ui, app, dialogs);
        options(ui, app);
        results(ui, app);
    });
}

/// The head (`controls::page_head`): the mark, **Extract** and the map,
/// then the kind filter, the search and the commands; the counts (the
/// tags of each kind, what is picked) are the body's stat line under it.
fn head(ui: &Ui, app: &mut App, all: &[extract::Item], shown: &[extract::Item]) {
    let picked = app.extract.picked.len();
    let map = app.shown_map_name().unwrap_or("no map open").to_owned();
    let labels: Vec<&str> = std::iter::once("All").chain(Kind::ALL.iter().map(|k| k.label())).collect();
    let options: Vec<drawer::Segment<'_>> = labels.iter().map(|c| (*c, None)).collect();
    let mut stats = vec![(format!("{} tags", all.len()), theme::DIM)];
    stats.extend(Kind::ALL.iter().map(|k| (format!("{} {}", all.iter().filter(|i| i.kind == *k).count(), k.label()), theme::DIM)));
    stats.push((format!("{picked} picked"), if picked == 0 { theme::DIM } else { theme::ACCENT }));
    let current = match app.extract.kinds.as_slice() {
        [k] => Kind::ALL.iter().position(|x| x == k).map_or(0, |i| i + 1),
        _ => 0,
    };
    let running = app.extract.job.is_some();
    let off = if running {
        Some("An extraction is running")
    } else if picked == 0 {
        Some("Pick tags on the left first")
    } else {
        None
    };
    let acts = [
        drawer::Act::button("Pick shown", "extract-pick-shown", ButtonKind::Secondary)
            .off(shown.is_empty().then_some("No tag is shown"))
            .tip("Pick every tag the filter shows"),
        drawer::Act::button("Clear", "extract-clear", ButtonKind::Ghost).off((picked == 0).then_some("Nothing is picked")),
        drawer::Act::button("Extract", "extract-run", ButtonKind::Primary).off(off).tip("Write the picked tags into the output folder"),
    ];
    use controls::page_head::{GAP, acts_width, filter_width};
    const SEARCH_W: f32 = 260.0;
    let right = filter_width(ui, &options) + SEARCH_W + acts_width(ui, &acts) + 2.0 * GAP;
    let mut head = controls::page_head(ui, (icon::PACKAGE_OPEN, theme::DIM), "Extract", &map, right);
    if let Some(i) = head.filter("extract-kind", &options, current) {
        app.extract.kinds = if i == 0 { Vec::new() } else { vec![Kind::ALL[i - 1]] };
    }
    head.search("extract-search", "Search paths or a folder", &mut app.extract.query, SEARCH_W);
    let clicked = head.acts(&acts);
    head.end();
    controls::stat_line(ui, &stats);
    match clicked {
        Some(0) => {
            for i in shown {
                if !app.extract.picked.contains(&i.tag) {
                    app.extract.picked.push(i.tag);
                }
            }
        }
        Some(1) => app.extract.picked.clear(),
        Some(2) => {
            let picked = app.extract.picked.clone();
            let (out, options) = (app.extract_out(), app.extract.options.clone());
            if let Err(e) = app.extract_start(&picked, out, options) {
                app.extract.note = Some(e);
            }
        }
        _ => {}
    }
}

/// The running job's bar: the tag being written, done of all.
fn progress(ui: &Ui, app: &App) {
    let Some((done, of, at)) = app.extract_progress() else {
        return;
    };
    let line = format!("Extracting {at} \u{b7} {} of {of}", done + 1);
    let room = (ui.content_region_avail()[0] - 190.0).max(40.0);
    let loading = Loading::step(controls::fit_text(ui, &line, room)).fraction(done as f32 / of.max(1) as f32);
    states::loading(ui, &loading);
}

/// The tags Extract writes, by kind; a click picks or lets go.
fn list(ui: &Ui, app: &mut App, all: &[extract::Item], shown: &[extract::Item]) {
    if all.is_empty() {
        drawer::empty(
            ui,
            icon::PACKAGE_OPEN,
            "Nothing to extract",
            "Open a level, or browse a map in the Tags tool: its sounds, models, bitmaps, strings and scenario list here.",
            None,
        );
        return;
    }
    if shown.is_empty() {
        controls::note(ui, "No tag matches the filter.", Some(theme::FAINT));
        return;
    }
    for kind in Kind::ALL {
        let of: Vec<&extract::Item> = shown.iter().filter(|i| i.kind == kind).collect();
        if of.is_empty() {
            continue;
        }
        if !theme::fold_count(ui, &format!("{}##extract-kind-{}", kind.label(), kind.id()), of.len(), true) {
            continue;
        }
        for item in of {
            let picked = app.extract.picked.contains(&item.tag);
            let id = format!("{}###extract-tag-{:x}", item.name, item.tag.0);
            let short = item.name.rsplit('\\').next().unwrap_or(&item.name).to_owned();
            let hit = drawer::Row::new(&id, &short)
                .meta(&item.group, theme::FAINT)
                .selected(picked)
                .tip(&item.name)
                .draw(ui);
            if hit.clicked {
                if picked {
                    app.extract.picked.retain(|t| *t != item.tag);
                } else {
                    app.extract.picked.push(item.tag);
                }
            }
        }
    }
}

/// The output folder: typed, chosen, or the default under the data root.
fn output(ui: &Ui, app: &mut App, dialogs: bool) {
    drawer::section(ui, "Output", None);
    let default = app.extract_default_out().display().to_string();
    let reveal_w = theme::action_width(ui, "Reveal###extract-reveal-out", ButtonKind::Ghost);
    let choose_w = theme::action_width(ui, "Choose\u{2026}###extract-choose", ButtonKind::Secondary);
    let gap = theme::space().item_spacing[0];
    ui.set_next_item_width((ui.content_region_avail()[0] - reveal_w - choose_w - 2.0 * gap).max(80.0));
    ui.input_text("##extract-out", &mut app.extract.out).hint(&default).build();
    ui.same_line();
    let choose = if dialogs {
        ButtonKind::Secondary.draw(ui, "Choose\u{2026}###extract-choose")
    } else {
        controls::action_off(ui, "Choose\u{2026}", "extract-choose", Some("File pickers open in the window only"))
    };
    if choose && let Some(dir) = crate::ui::file_dialog::FileDialog::new().set_title("Choose the output folder").pick_folder() {
        app.extract.out = dir.display().to_string();
    }
    ui.same_line();
    if controls::ghost(ui, "Reveal", "extract-reveal-out") {
        let out = app.extract_out();
        let _ = std::fs::create_dir_all(&out);
        app.dispatch(crate::app::Action::RevealPath(out.display().to_string()));
    }
}

/// A row of a choice among words.
fn choice(ui: &Ui, label: &str, id: &str, words: &[&str], selected: usize) -> Option<usize> {
    ui.align_text_to_frame_padding();
    controls::readout(ui, label, Some(theme::DIM));
    ui.same_line();
    controls::segmented(ui, words, id, selected)
}

/// The options, one section per kind.
fn options(ui: &Ui, app: &mut App) {
    let o = &mut app.extract.options;
    theme::section_gap(ui);
    drawer::section(ui, "Sounds", None);
    theme::checkbox(ui, "FLAC beside each WAV##extract-flac", &mut o.flac);
    ui.same_line();
    theme::checkbox(ui, "JSON sidecar##extract-sound-json", &mut o.sound_json);

    theme::section_gap(ui);
    drawer::section(ui, "Models", None);
    controls::note(
        ui,
        "glTF 2.0 (.glb) always; OBJ beside it when on. OBJ, Materials, Collision, Up and Units are for structures too.",
        Some(theme::FAINT),
    );
    theme::checkbox(ui, "OBJ##extract-obj", &mut o.obj);
    ui.same_line();
    theme::checkbox(ui, "Materials and PNG textures##extract-materials", &mut o.materials);
    theme::checkbox(ui, "Skeleton and skin weights##extract-skeleton", &mut o.skeleton);
    ui.same_line();
    theme::checkbox(ui, "Markers as empties##extract-markers", &mut o.markers);
    let mut anims = o.animations.is_some();
    if theme::checkbox(ui, "Animations from the jmad##extract-anims", &mut anims) {
        o.animations = anims.then(|| extract::names(&app.extract.lists[3]).unwrap_or_default());
    }
    ui.same_line();
    theme::checkbox(ui, "Collision##extract-collision", &mut o.collision);
    ui.same_line();
    theme::checkbox(ui, "Physics##extract-physics", &mut o.physics);
    if let Some(i) = choice(ui, "Variants", "extract-variant-files", &["One file, a node each", "A file each"], usize::from(o.variant_files == VariantFiles::Separate)) {
        o.variant_files = if i == 1 { VariantFiles::Separate } else { VariantFiles::Nodes };
    }
    if let Some(i) = choice(ui, "Detail", "extract-lods", &["Finest", "Every LOD"], usize::from(o.all_lods)) {
        o.all_lods = i == 1;
    }
    if let Some(i) = choice(ui, "Up", "extract-up", &["Y up (glTF)", "Z up (game)"], usize::from(o.up == Up::Z)) {
        o.up = if i == 1 { Up::Z } else { Up::Y };
    }
    if let Some(i) = choice(ui, "Units", "extract-units", &["Metres", "World units"], usize::from(o.units == Units::World)) {
        o.units = if i == 1 { Units::World } else { Units::Metres };
    }
    // The name lists, comma-separated: what the run keeps.
    let rows: [(&str, &str, &str); 4] = [
        ("Variants", "extract-variants", "All variants"),
        ("Regions", "extract-regions", "All regions"),
        ("Permutations", "extract-perms", "The variant's; * for each its own"),
        ("Clips", "extract-clips", "All clips (with Animations on)"),
    ];
    let label_w = rows.iter().map(|r| ui.calc_text_size(r.0)[0]).fold(0.0, f32::max) + theme::space().item_spacing[0];
    for (k, (label, id, hint)) in rows.into_iter().enumerate() {
        ui.align_text_to_frame_padding();
        controls::readout(ui, label, Some(theme::DIM));
        ui.same_line_with_pos(label_w);
        ui.set_next_item_width(ui.content_region_avail()[0].max(80.0));
        if ui.input_text(&format!("##{id}"), &mut app.extract.lists[k]).hint(hint).build() {
            let text = app.extract.lists[k].trim().to_owned();
            let o = &mut app.extract.options;
            match k {
                0 => o.variants = extract::names(&text),
                1 => o.regions = extract::names(&text),
                2 => o.permutations = if text == "*" { Some(Vec::new()) } else { extract::names(&text) },
                _ => {
                    if o.animations.is_some() {
                        o.animations = Some(extract::names(&text).unwrap_or_default());
                    }
                }
            }
        }
    }
    let o = &mut app.extract.options;

    theme::section_gap(ui);
    drawer::section(ui, "Bitmaps", None);
    if let Some(i) = choice(ui, "Cube maps", "extract-cube", &["Six faces", "A cross"], usize::from(o.cube == Cube::Cross)) {
        o.cube = if i == 1 { Cube::Cross } else { Cube::Faces };
    }
    theme::checkbox(ui, "DDS beside each PNG##extract-dds", &mut o.dds);

    theme::section_gap(ui);
    drawer::section(ui, "Strings", None);
    if let Some(i) = choice(ui, "Format", "extract-strings", &["JSON", "CSV"], usize::from(o.strings == StringsFormat::Csv)) {
        o.strings = if i == 1 { StringsFormat::Csv } else { StringsFormat::Json };
    }
}

/// The last run's rows: each tag's files, or why it failed, with Reveal.
fn results(ui: &Ui, app: &mut App) {
    let rows = match &app.extract.job {
        Some(job) => job.results.clone(),
        None => app.extract.last.clone(),
    };
    if rows.is_empty() {
        return;
    }
    theme::section_gap(ui);
    let files: usize = rows.iter().map(|r| r.files.len()).sum();
    drawer::section_note(ui, "Last run", Some(rows.len()), &format!("{files} files"));
    let mut reveal = None;
    for (n, r) in rows.iter().enumerate() {
        let (glyph, tone) = if r.error.is_some() { (icon::ALERT, theme::ERROR) } else { (icon::CHECK, theme::ACCENT) };
        let meta = match &r.error {
            Some(e) => e.clone(),
            None => crate::app::frame::plural(r.files.len(), "file", "files"),
        };
        let id = format!("{}###extract-result-{n}", r.id);
        let reveal_w = theme::action_width(ui, "Reveal###x", ButtonKind::Ghost);
        let tip = r.files.iter().map(|f| f.display().to_string()).chain(r.notes.iter().cloned()).collect::<Vec<_>>().join("\n");
        let room = drawer::trailing_width(&[reveal_w]);
        let hit = drawer::Row::new(&id, &r.id).glyph(glyph, tone).meta(&meta, theme::FAINT).tip(&tip).trailing(room).draw(ui);
        if !r.files.is_empty() {
            hit.trailing(ui);
            if controls::ghost(ui, "Reveal", &format!("extract-reveal-{n}")) {
                reveal = r.files.first().cloned();
            }
            hit.end(ui);
        }
    }
    if let Some(path) = reveal {
        app.dispatch(crate::app::Action::RevealPath(path.display().to_string()));
    }
}
