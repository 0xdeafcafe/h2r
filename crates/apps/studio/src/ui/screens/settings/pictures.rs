//! Settings compares Sharpen on a colour crop from the shown map's source.
//! A worker reads the texture catalogue and one sample at a time.

use std::sync::Arc;

use dear_imgui_rs::{ListClipper, TableColumnWidth};
use map::{FourCC, TagId};
use tags::{DecodedTag, TagData};

use crate::App;
use crate::app::flat_picture::bitmap_picture;
use crate::app::map_pack::Picture;
use crate::app::tag_browse::AnyMap;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::compare::{Compare, Sight, Way};
use crate::ui::kit::dialog::Dialog;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::row::{Row, Table};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::settings::{Part, Sections};
use crate::ui::shell::Cx;
use crate::upscale::controls;
use crate::viewport::level::Loading;

const BEFORE: &str = "settings-sample-before";
const AFTER: &str = "settings-sample-after";
const CROP: [u32; 2] = [160, 64];

#[derive(Default)]
pub(super) struct Sample {
    map: Option<(u64, Option<String>)>,
    catalogue: Option<Loading<Catalogue>>,
    choices: Vec<Choice>,
    chosen: Option<usize>,
    reading: Option<Loading<Option<Picture>>>,
    original: Option<Arc<Picture>>,
    sight: Sight,
    crop: Option<Crop>,
    picker: bool,
    query: String,
}

struct Choice {
    tag: TagId,
    path: String,
}

impl Choice {
    fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }
}

#[derive(Default)]
struct Catalogue {
    choices: Vec<Choice>,
    sample: Option<(usize, Picture)>,
}

impl Catalogue {
    fn read(mut map: AnyMap, mut files: assets::ResourceFiles) -> Result<Self, String> {
        let mut choices: Vec<_> = map.tags().iter()
            .filter(|t| t.group == FourCC(*b"bitm") && t.location.is_some())
            .filter_map(|t| Some(Choice { tag: t.id, path: t.name.clone()? }))
            .collect();
        choices.retain(|choice| {
            let Ok(tag) = DecodedTag::read(&mut map, choice.tag) else { return false };
            matches!(tag.data, TagData::Bitmap(b) if texture_upscale::disc::diffuse_sample(&choice.path, &b))
        });
        choices.sort_by_cached_key(|choice| {
            // The drawing uses launcher_metal. Use it when this level has it,
            // then look among the textures of physical objects.
            let path = choice.path.to_ascii_lowercase();
            (!choice.name().eq_ignore_ascii_case("launcher_metal"), !path.starts_with("objects\\"), path)
        });
        let sample = choices.iter().enumerate().filter(|(_, choice)| {
            // These are fallback textures, including the lettered diagnostic grid.
            !choice.path.split(['/', '\\']).any(|part| part.eq_ignore_ascii_case("default"))
        }).find_map(|(n, choice)| {
            read_crop(&mut map, &mut files, choice.tag).ok().flatten().map(|picture| (n, picture))
        });
        Ok(Self { choices, sample })
    }
}

/// Read the first image as the disc has it, before the editor's paint layers.
fn read_crop(map: &mut AnyMap, files: &mut assets::ResourceFiles, tag: TagId) -> Result<Option<Picture>, String> {
    bitmap_picture(map, files, tag, 0).map(|p| contrast_crop(&p))
}

fn read<T: Send + 'static>(
    app: &App, job: impl FnOnce(AnyMap, assets::ResourceFiles) -> Result<T, String> + Send + 'static,
) -> Result<Loading<T>, String> {
    let source = app.shown_disc_map()?;
    Ok(Loading::start(move || {
        let (map, files) = source.open()?;
        job(map, files)
    }))
}

struct Crop {
    scale: u32,
    pair: [Arc<Picture>; 2],
}

impl Crop {
    fn new(original: Arc<Picture>, scale: u32) -> Option<Self> {
        let Picture { width, height, rgba } = original.as_ref();
        let larger = texture_upscale::sharpen_sample(*width, *height, rgba, scale).ok()?;
        let after = Picture { width: width * scale, height: height * scale, rgba: larger };
        Some(Self { scale, pair: [original, Arc::new(after)] })
    }
}

/// Try the centre first. A crop elsewhere can show detail that the centre
/// misses. Small variations in otherwise flat colour are ignored.
fn contrast_crop(source: &Picture) -> Option<Picture> {
    let [width, height] = [source.width.min(CROP[0]), source.height.min(CROP[1])];
    let (right, bottom) = (source.width - width, source.height - height);
    let count = u64::from(width) * u64::from(height);
    for [x, y] in [[right / 2, bottom / 2], [0, 0], [right, 0], [0, bottom], [right, bottom]] {
        let mut rgba = Vec::with_capacity((count * 4) as usize);
        let mut sums = [0; 3];
        let mut squares = [0; 3];
        for row in y..y + height {
            let at = ((row * source.width + x) * 4) as usize;
            for pixel in source.rgba.get(at..at + 4 * width as usize)?.chunks_exact(4) {
                for (i, &v) in pixel[..3].iter().enumerate() {
                    let v = u64::from(v);
                    sums[i] += v;
                    squares[i] += v * v;
                }
                // Compare surface colour. The bitmap's alpha can store a
                // material mask rather than the visibility of the surface.
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        let has_contrast = (0..3).any(|i| count * squares[i] > sums[i] * sums[i] + (count * 12).pow(2));
        if has_contrast {
            return Some(Picture { width, height, rgba });
        }
    }
    None
}

impl Sample {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, sections: &mut Sections) {
        let ui = cx.ui;
        layout::column(ui, |column| {
            let width = column.width();
            let left = form::PAGE_FIELD + size::FORM_W + space::edge() + space::FIELD;
            let gap = 3.0 * space::edge();
            if width >= left + gap + size::LEFT.0 {
                column.put(|width| {
                    let _padding = crate::theme::push_cell_padding([0.0, 0.0]);
                    if let Some(cols) = Table::plain(ui, "settings-picture-columns", 3, [width, 0.0]) {
                        cols.column("Pack", Some(TableColumnWidth::Fixed(left)));
                        cols.column("Gap", Some(TableColumnWidth::Fixed(gap)));
                        cols.column("Preview", Some(TableColumnWidth::Stretch(1.0)));
                        cols.row(0.0);
                        cols.cell(0);
                        Self::choices(cx, sections, left);
                        cols.cell(2);
                        self.show(cx, ui.content_region_avail()[0]);
                    }
                });
            } else {
                column.gap(space::edge());
                column.put(|width| Self::choices(cx, sections, width));
                column.put(|width| self.show(cx, width));
            }
        });
    }

    fn choices(cx: &mut Cx<'_, '_>, sections: &mut Sections, width: f32) {
        let ui = cx.ui;
        sections.mark(ui, Part::Larger);
        controls::choices(ui, cx.app, width);
        sections.mark(ui, Part::Cost);
        controls::estimate(ui, cx.app, width);
    }

    pub(super) fn progress(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let same_map = self.map.as_ref().is_some_and(|(key, name)| {
            *key == cx.app.picture_world() && name.as_deref() == cx.app.shown_map_name()
        });
        let tag = self.chosen.filter(|_| same_map).and_then(|n| self.choices.get(n)).map(|choice| choice.tag);
        layout::column(ui, |column| {
            column.inset(crate::ui::screens::settings::field_inset(column.width()), |body| {
                body.put(|width| controls::progress(ui, cx.app, width, tag));
            });
        });
    }

    fn refresh(&mut self, app: &App) {
        let map = (app.picture_world(), app.shown_map_name().map(str::to_owned));
        if self.map.as_ref() != Some(&map) {
            *self = Self { map: Some(map), catalogue: read(app, Catalogue::read).ok(), ..Self::default() };
        }
        if let Some(done) = self.catalogue.as_mut().and_then(Loading::poll) {
            if let Ok(ready) = done {
                let mut ready = ready.lock().unwrap_or_else(|e| e.into_inner());
                self.choices = std::mem::take(&mut ready.choices);
                if let Some((n, picture)) = ready.sample.take() {
                    self.chosen = Some(n);
                    self.original = Some(Arc::new(picture));
                }
            }
            self.catalogue = None;
        }
        if let Some(done) = self.reading.as_mut().and_then(Loading::poll) {
            if let Ok(picture) = done {
                self.original = picture.lock().unwrap_or_else(|e| e.into_inner()).take().map(Arc::new);
            }
            self.reading = None;
        }
    }

    fn choose(&mut self, app: &App, n: usize) {
        if self.chosen == Some(n) {
            return;
        }
        let tag = self.choices[n].tag;
        self.chosen = Some(n);
        self.original = None;
        self.crop = None;
        self.sight = Sight::default();
        self.reading = read(app, move |mut map, mut files| read_crop(&mut map, &mut files, tag)).ok();
    }

    fn pick(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Self { picker, query, choices, chosen, .. } = self;
        let mut pick = None;
        Dialog::new("Choose a texture###settings-sample-picker").show(ui, picker, |d| {
            let selected = d.body(|| {
                if d.search("settings-sample-search", "Texture name or path", query) {
                    d.select(0);
                }
                let typed = query.to_ascii_lowercase();
                let mut hits: Vec<_> = choices.iter().enumerate()
                    .filter(|(_, c)| c.path.to_ascii_lowercase().contains(&typed))
                    .collect();
                hits.sort_by(|(_, a), (_, b)| a.path.cmp(&b.path));
                if hits.is_empty() {
                    words::paragraph(ui, "No textures match that search.", t::DIM, d.width());
                    return None;
                }
                let initial = hits.iter().position(|(n, _)| Some(*n) == *chosen).unwrap_or_default();
                let mut at = d.cursor(hits.len(), initial);
                d.list("##settings-sample-textures", hits.len(), false, || {
                    let mut rows = ListClipper::new(hits.len()).items_height(size::dialog_row()).begin(ui);
                    rows.include_item_by_index(at);
                    for i in rows.iter() {
                        let (_, c) = hits[i];
                        let id = format!("settings-sample-texture-{}", c.tag.0);
                        let of = c.path.rsplit_once(['/', '\\']).map_or("", |(of, _)| of);
                        let row = Row::new(&id, c.name()).icon(Icon::Picture).of(of).does(&c.path);
                        if d.pick(row, i == at) {
                            at = i;
                            d.select(at);
                        }
                    }
                });
                Some(hits[at].0)
            });
            let action = d.action("settings-sample-use", "Use texture", false, selected.is_none().then_some("Find a texture first"));
            if action == Some(true) {
                pick = selected;
            }
            action.is_some()
        });
        if let Some(n) = pick {
            self.choose(cx.app, n);
        }
    }

    fn preview_actions(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        if self.choices.is_empty() {
            return;
        }
        let compare = Button::new("settings-upscale", "Compare sizes", "Open this texture and its queue in Upscale").tone(Tone::Link)
            .off(self.original.is_none().then_some("Choose a texture with a preview"));
        let name = self.chosen.map_or("Choose a texture", |n| self.choices[n].name());
        let compare_w = compare.natural(ui);
        let mut draw = |i, cell: Area| {
            if i == 0 {
                layout::across(ui, cell.size(), &[Len::Is(size::ICON), Len::REST], space::icon(), |part, title| {
                    if part == 0 {
                        let (at, _) = title.stick(Stick::Left, [size::ICON; 2]).corners();
                        crate::ui::kit::icon::draw_at(ui, Icon::Picture, at, size::ICON, 1.0);
                    } else {
                        let label = words::fit(ui, name, (title.width() - button::button_width(ui, crate::theme::ELLIPSIS)).max(1.0));
                        if crate::ui::kit::tips::told(ui, button::picker(ui, label.trim_end_matches(crate::theme::ELLIPSIS), "settings-sample-pick"),
                            "Chooses a texture for the size comparison") {
                            self.picker = true;
                            self.query.clear();
                        }
                    }
                });
            } else if cell.stick(Stick::Right, [cell.width(), size::button()]).draw(ui, |link| compare.width(link.width()).show(ui)) == Some(true)
                && let Some(n) = self.chosen
                && let Err(why) = cx.app.open_upscale_picture(self.choices[n].tag, 0)
            {
                cx.app.error(why);
            }
        };
        if width >= compare_w + space::word() + size::COMBO_MIN {
            layout::across(ui, [width, size::PANE_TITLE], &[Len::REST, Len::Is(compare_w)], space::word(), draw);
        } else {
            let sizes = [[width, size::PANE_TITLE], [compare_w.min(width), size::PANE_TITLE]];
            layout::flow(ui, width, [space::word(), space::GROUP], &sizes, &mut draw);
        }
        self.pick(cx);
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        self.refresh(cx.app);
        layout::column_wide(ui, width, |column| {
            column.inset(Pad::sides(space::edge(), 0.0), |header| {
                header.put(|width| self.preview_actions(cx, width));
            });
            column.put(|width| self.preview(cx, width));
        });
    }

    fn preview(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let Some(original) = &self.original else {
            let message = if self.catalogue.is_some() || self.reading.is_some() {
                crate::perf::keep_drawing("larger-pictures");
                "Reading a texture from the disc…"
            } else if self.chosen.is_some() {
                "This texture has no colour detail to compare. Choose another texture."
            } else if cx.app.shown_map_name().is_none() {
                "Open a level to find a texture for comparison."
            } else {
                "No suitable colour texture is available in this level."
            };
            words::paragraph(ui, message, t::DIM, width);
            return;
        };
        let scale = cx.app.upscale.settings.scale;
        if self.crop.as_ref().is_none_or(|crop| crop.scale != scale) {
            self.crop = Crop::new(original.clone(), scale);
        }
        let Some(crop) = &self.crop else {
            words::paragraph(ui, "This texture has no colour sample.", t::DIM, width);
            return;
        };
        let size = [crop.pair[1].width, crop.pair[1].height];
        let pictures = [BEFORE, AFTER].into_iter().zip(&crop.pair);
        let mut images = [None; 2];
        for (i, (key, picture)) in pictures.enumerate() {
            images[i] = cx.studio.map_list.picture(cx.gpu, key, picture).map(|id| (id, size));
        }
        let label = format!("{scale}× Sharpen");
        let preview = Compare {
            id: "settings-sample",
            tip: Tip::new("Sharpen sample", "Drag the divider or use Left and Right. This colour crop stays on your computer"),
            names: ["Original", &label],
            pictures: images,
            missing: ["Could not show the original", "Could not show the larger copy"],
            pixels: false,
            ghosts: &[],
            way: Way::Line,
        };
        layout::column_wide(ui, width, |column| {
            column.band(size::LEFT.1[0], |area| preview.show(ui, area.size(), &mut self.sight));
        });
        if cx.app.upscale.settings.network {
            words::paragraph(ui, "This sample uses Sharpen. Compare the model result after the build.", t::DIM, width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_uses_a_bounded_centre_crop_and_the_proposed_scale() {
        let mut source = Picture { width: 256, height: 128, rgba: vec![255; 256 * 128 * 4] };
        for y in 32..96 {
            for x in 48..128 {
                let i = (y * 256 + x) * 4;
                source.rgba[i..i + 4].copy_from_slice(&[80, 90, 100, 0]);
            }
        }
        let original = Arc::new(contrast_crop(&source).unwrap());
        for scale in [2, 4] {
            let crop = Crop::new(original.clone(), scale).unwrap();
            let [a, b] = &crop.pair;
            assert_eq!(a.rgba[..4], [80, 90, 100, 255]);
            assert_eq!([a.width, a.height], CROP);
            assert_eq!([b.width, b.height], CROP.map(|n| n * scale));
        }
    }

    #[test]
    fn sample_rejects_flat_images_and_finds_colour_away_from_the_centre() {
        let mut source = Picture { width: 512, height: 256, rgba: vec![0; 512 * 256 * 4] };
        assert!(contrast_crop(&source).is_none());
        source.rgba[0] = 255;
        assert!(contrast_crop(&source).is_none());
        for y in 0..64 {
            for x in 0..80 {
                source.rgba[(y * 512 + x) * 4] = 200;
            }
        }
        let crop = contrast_crop(&source).expect("a texture with contrasting colour");
        assert_eq!([crop.width, crop.height], CROP);
        assert_eq!(crop.rgba[..4], [200, 0, 0, 255]);
    }
}
