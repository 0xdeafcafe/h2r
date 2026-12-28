use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use serde::Deserialize;

use crate::{
    App,
    app::{bitmap_import::import_bitmap, new_asset::NewAsset, package_doc},
    asset_maker::{
        Maker, Route,
        references::{Origin, Output, Reference, Role, Run},
        traits,
    },
    imagegen::{Alpha, GenError, GenRequest, Generated, ImageGen, ImageSource, Outcome, Spec},
};

const PACKAGE: &str = "tour-stand-in-pictures";
const WORDS: &str = "Paint the casing safety orange with two white bands. Leave the sights, vents and grip dark. Wear the paint away at the edges.";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Picture {
    None,
    File,
    Paint,
    Upscale,
    Empty,
    Draft,
    Running,
    Results,
}

struct Offline;

impl ImageSource for Offline {
    fn name(&self) -> &'static str {
        "Tour stand-in"
    }

    fn generate(&self, _: &GenRequest) -> Result<Generated, GenError> {
        Err(GenError::Failed(
            "The tour stand-in has no image provider".into(),
        ))
    }
}

pub(super) struct Saved {
    maker: Maker,
    imagegen: ImageGen,
    new_asset: NewAsset,
    package: Option<PathBuf>,
    // A worker-free running job has an ordinary queue with no result yet.
    sender: Option<mpsc::Sender<Result<Outcome, GenError>>>,
    files: tempfile::TempDir,
}

pub(super) fn set(app: &mut App, saved: &mut Option<Saved>, choice: Picture) -> Result<(), String> {
    if let Some(old) = saved.take() {
        (app.maker, app.imagegen, app.new_asset) = (old.maker, old.imagegen, old.new_asset);
        if let Some(package) = old.package {
            std::fs::remove_dir_all(package)
                .or_else(|why| {
                    if why.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(why)
                    }
                })
                .map_err(|why| why.to_string())?;
            app.packages_changed();
        }
    }
    if matches!(choice, Picture::None) {
        return Ok(());
    }

    let root = app.data_root();
    std::fs::create_dir_all(&root).map_err(|why| why.to_string())?;
    let files = tempfile::Builder::new()
        .prefix("tour-stand-in-pictures-")
        .tempdir_in(&root)
        .map_err(|why| why.to_string())?;
    let imagegen = ImageGen::new(Arc::new(Offline), files.path().to_owned());
    let mut before = Saved {
        maker: std::mem::take(&mut app.maker),
        imagegen: std::mem::replace(&mut app.imagegen, imagegen),
        new_asset: std::mem::take(&mut app.new_asset),
        package: None,
        sender: None,
        files,
    };
    let result = match choice {
        Picture::File | Picture::Paint | Picture::Empty | Picture::Upscale => {
            local(app, &mut before, choice)
        }
        Picture::Draft | Picture::Running | Picture::Results => ai(app, &mut before, choice),
        Picture::None => Ok(()),
    };
    *saved = Some(before);
    if result.is_err() {
        set(app, saved, Picture::None)?;
    }
    result
}

fn write_png(
    dir: &Path,
    name: &str,
    size: u32,
    finish: usize,
) -> Result<(PathBuf, Vec<u8>), String> {
    let rgba = pixels(size, finish);
    let png = bitmap_edit::encode_png(size, size, &rgba).map_err(|why| why.to_string())?;
    let path = dir.join(name);
    std::fs::write(&path, png).map_err(|why| why.to_string())?;
    Ok((path, rgba))
}

fn pixels(size: u32, finish: usize) -> Vec<u8> {
    (0..size * size)
        .flat_map(|i| {
            let x = i % size;
            let y = i / size;
            let grain = ((x * 3 + y * 7) % 17) as u8;
            let band = (x > size / 4 && x < size / 3) || (x > 2 * size / 3 && x < 3 * size / 4);
            let [r, g, b] = if finish == 0 {
                [58, 68, 61]
            } else if band {
                [209, 211, 196]
            } else {
                [156 + 18 * finish as u8, 63 + 4 * finish as u8, 19]
            };
            [r + grain, g + grain, b + grain, 255]
        })
        .collect()
}

fn local(app: &mut App, before: &mut Saved, choice: Picture) -> Result<(), String> {
    let root = app.data_root();
    let package = root.join(::workspace::PACKAGES_DIR).join(PACKAGE);
    if package.exists() {
        return Err("The stand-in picture package already exists".into());
    }
    package_doc::new(&root, PACKAGE, "Canyon relay (stand-in)").map_err(|why| why.to_string())?;
    before.package = Some(package);
    let dir = before.files.path();
    if matches!(choice, Picture::Upscale) {
        use crate::app::map_pack::Picture as Sample;
        let mut images = [None, None, None];
        for (i, size) in [512, 1024, 2048].into_iter().enumerate() {
            let rgba = pixels(size, 0);
            if i == 0 {
                app.own_picture_new(
                    PACKAGE,
                    r"textures\launcher_metal_stand_in",
                    (size, size),
                    &rgba,
                )?;
            }
            images[i] = Some(Arc::new(Sample {
                width: size,
                height: size,
                rgba,
            }));
        }
        app.tour_upscale_samples(images)?;
        app.upscale_view(Some(false), 1.0 / 3.0);
        app.upscale_zoom(Some(2.16));
    } else if matches!(choice, Picture::Empty) {
        let rgba = vec![0; 512 * 512 * 4];
        app.own_picture_new(PACKAGE, r"textures\temple_moss_stand_in", (512, 512), &rgba)?;
    } else if matches!(choice, Picture::Paint) {
        let (_, rgba) = write_png(dir, "warthog_standard.png", 512, 0)?;
        app.own_picture_new(
            PACKAGE,
            r"textures\warthog_standard_stand_in",
            (512, 512),
            &rgba,
        )?;
        let picture = app.pixels_doc()?;
        for layer in ["Decals", "Dirt", "Green paint"] {
            picture.add_layer(layer);
        }
    } else {
        for (name, size, finish) in [("rocket_orange", 1024, 1), ("relay_reticle", 256, 2)] {
            let (path, _) = write_png(dir, &format!("{name}.png"), size, finish)?;
            import_bitmap(&root, &path, PACKAGE, &format!(r"textures\{name}"))
                .map_err(|why| crate::app::new_asset::keep_words(&why))?;
        }
        let (path, _) = write_png(dir, "relay_paint.png", 1024, 3)?;
        app.stage_picture(&path)?;
        app.new_asset.form.package = PACKAGE.into();
        app.maker.ui.route = Route::File;
        app.open_page("make")?;
    }
    app.packages_changed();
    Ok(())
}

fn ai(app: &mut App, before: &mut Saved, choice: Picture) -> Result<(), String> {
    let dir = before.files.path();
    let size = 128;
    let (source, rgba) = write_png(dir, "launcher_metal_stand_in.png", size, 0)?;
    let bytes = std::fs::read(&source).map_err(|why| why.to_string())?;
    app.make_picture_open(None, false)?;
    let draft = app
        .maker
        .ui
        .picture
        .as_mut()
        .ok_or("Picture AI did not open")?;
    draft.tag = r"textures\launcher_metal_stand_in".into();
    draft.size = Some((size, size));
    draft.flat = true;
    draft.original = Some(Reference {
        name: "launcher_metal (stand-in)".into(),
        role: Role::Shape,
        path: source,
        words_only: false,
        send_pixels: false,
        picked: false,
        traits: traits::measure(&rgba, size, size, "A8R8G8B8", 1),
        bytes: Arc::from(bytes),
        origin: Origin::Own,
        format: None,
        target: None,
    });
    if matches!(choice, Picture::Draft) {
        return Ok(());
    }
    draft.notes = WORDS.into();

    let mut alternatives = Vec::new();
    if matches!(choice, Picture::Results) {
        for i in 1..=4 {
            let (path, _) = write_png(dir, &format!("stand-in-{i}.png"), size, i)?;
            alternatives.push(Output {
                role: "Picture".into(),
                path,
                slot: None,
                traits: None,
            });
        }
    }
    let preview = alternatives.first().map(|one| one.path.clone());
    let outcome = preview.as_ref().map(|path| Outcome {
        raw: path.clone(),
        raw_size: (size, size),
        fitted: path.clone(),
        fitted_size: (size, size),
        alpha: Alpha::Auto,
        generator: "Tour stand-in".into(),
        revised_prompt: None,
        prompt: WORDS.into(),
        sent_prompt: String::new(),
        out: None,
    });
    let spec = Spec {
        edit: None,
        tile: false,
        prompt: WORDS.into(),
        references: Vec::new(),
        slot: None,
        size: Some((size, size)),
        alpha: Alpha::Auto,
        out: None,
        from: None,
        brief: None,
    };
    let (job, sender) = app.imagegen.add_tour_job(spec, outcome);
    before.sender = sender;
    draft.run = Some(job);
    app.maker.pictures.push(Run {
        job,
        parts: Vec::new(),
        size: (size, size),
        grid: (1, 1),
        material: None,
        outputs: alternatives.first().cloned().into_iter().collect(),
        alternatives,
        picked: 0,
        part: None,
        mask: None,
        fitting: None,
        revision: 1,
        stop: Default::default(),
        preview,
        why: None,
        kept: None,
        provenance: serde_json::Value::Null,
        world: draft.world,
    });
    Ok(())
}

pub(super) fn upscale(
    app: &mut App,
    previous: &mut Option<crate::upscale::Job>,
) -> Result<(), agent_proto::RpcError> {
    if previous.is_some() {
        return Ok(());
    }
    let mut job = app.upscale.job();
    if job.busy || job.proposal.as_ref().is_some_and(|p| p.busy) {
        return Err(super::err(
            studio_proto::code::REFUSED,
            "A larger-pictures job is already running",
        ));
    }
    // The Upscale headless fixture's busy state, with a fixed result
    // count rather than a process or files from a previous run.
    let mut fixture = crate::upscale::Job::default();
    fixture.phase = "building";
    fixture.busy = true;
    fixture.settings = Some(texture_upscale::Settings {
        scale: 4,
        ..Default::default()
    });
    fixture.progress.written = 5_220;
    fixture.progress.visited = 5_220;
    fixture.progress.tag = "launcher_metal".into();
    let mut report = texture_upscale::Report::default();
    report.all.images = 8_420;
    report.additional_bytes = 50_400_000_000;
    report.seconds = [3_100, 4_100];
    fixture.tour_queue();
    fixture.report = Some(report);
    *previous = Some(std::mem::replace(&mut *job, fixture));
    Ok(())
}
