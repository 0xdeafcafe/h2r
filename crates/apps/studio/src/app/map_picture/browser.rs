//! Take the framed part of the browser's World render target. WebGPU maps
//! the copy asynchronously. The shared picture document owns the change.

use std::sync::{Arc, Mutex};

use super::{App, CopyRegion, Crop, Home, NO_LEVEL, Picture, Slot, read_slot, size};
use crate::app::art_reads::{READING, is_reading};
use crate::app::campaign_levels::{level_picture, menu};
use crate::viewport::Gpu;
use crate::viewport::edit_picture::EditPicture;

#[derive(Default)]
pub(super) struct Capture {
    job: Option<Job>,
    /// The disc's picture, once read, before any patch.
    original: Option<Option<Arc<Picture>>>,
    /// The thumbnail for the pane and the menu, at the same revision.
    shown: Option<(u64, Option<Arc<Picture>>)>,
}

impl Capture {
    pub(super) fn cancel(&mut self) {
        self.job = None;
    }
}

enum Job {
    Asked { home: Home, crop: Crop },
    Reading { home: Home, copy: Copy },
}

struct Copy {
    region: CopyRegion,
    buffer: wgpu::Buffer,
    landed: Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>>,
}

impl Copy {
    fn start(gpu: &Gpu<'_>, texture: &wgpu::Texture, crop: Crop) -> Result<Self, String> {
        let region = CopyRegion::new(crop, texture.width(), texture.height());
        let bytes = u64::from(region.stride) * u64::from(region.height);
        // The shared Wasm memory also holds the unpacked pixels and resampler.
        if bytes > 32 * 1024 * 1024 {
            return Err("Make the frame smaller to take the picture".to_owned());
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Studio level picture readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let origin = wgpu::Origin3d {
            x: region.x,
            y: region.y,
            z: 0,
        };
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin,
                ..texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(region.stride),
                    rows_per_image: Some(region.height),
                },
            },
            wgpu::Extent3d {
                width: region.width,
                height: region.height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let landed = Arc::new(Mutex::new(None));
        let answer = landed.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                *answer.lock().expect("level picture readback") = Some(result);
            });
        Ok(Self {
            region,
            buffer,
            landed,
        })
    }

    fn take(&self) -> Option<Result<(usize, usize, Vec<u8>), String>> {
        let result = self.landed.lock().expect("level picture readback").take()?;
        Some(
            result
                .map_err(|e| format!("The picture could not be read from WebGPU: {e}"))
                .and_then(|()| {
                    let rgba = {
                        let rows = self
                            .buffer
                            .slice(..)
                            .get_mapped_range()
                            .map_err(|e| e.to_string())?;
                        self.region.unpad_rows(&rows)
                    };
                    self.buffer.unmap();
                    let (w, h) = (self.region.width as usize, self.region.height as usize);
                    Ok(size::kept(w, h, &rgba, self.region.rect))
                }),
        )
    }
}

impl App {
    pub(super) fn read_slot(&self, stem: &str) -> Result<Slot, String> {
        let bytes = self
            .start
            .bytes
            .as_ref()
            .ok_or("Open the Halo 2 disc to set a picture for one of its levels")?;
        self.disc().read(("level picture slot", 0), || {
            read_slot(&mut menu(bytes)?, stem)
        })
    }

    pub(crate) fn picture_off(&self) -> Option<&'static str> {
        (!self.session.is_open()).then_some(NO_LEVEL)
    }

    /// The pane can open while the main menu's list is on its way.
    pub(crate) fn show_picture(&mut self, on: bool) -> Result<(), String> {
        self.follow_picture();
        if on {
            self.open_world()?;
            self.take_world_tool(crate::app::world_tool::WorldTool::Select)?;
        } else {
            self.cancel_picture_frame();
            self.map_picture.typed = None;
        }
        self.map_picture.open = on;
        Ok(())
    }

    pub(crate) fn cancel_picture_frame(&mut self) {
        self.map_picture.up = None;
        self.map_picture.browser.cancel();
    }

    pub(crate) fn picture_wait(&self) -> Option<&'static str> {
        if self.map_picture.browser.job.is_some() {
            return Some("Taking the picture");
        }
        if !self.map_picture.framing() {
            return Some("Put the frame over the level first");
        }
        None
    }

    pub(crate) fn picture_from_view(&mut self) -> Result<(), String> {
        if let Some(why) = self.picture_wait() {
            return Err(why.to_owned());
        }
        let home = self.map_picture_home()?;
        if let Some(why) = self.picture_fixed(&home) {
            return Err(why);
        }
        self.map_picture.browser.job = Some(Job::Asked {
            home,
            crop: self.map_picture.crop,
        });
        crate::perf::keep_drawing("taking the level's picture");
        Ok(())
    }

    pub(crate) fn capture_level_picture(
        &mut self,
        gpu: &Gpu<'_>,
        picture: &EditPicture,
        drawn: bool,
    ) {
        let Some(job) = self.map_picture.browser.job.take() else {
            return;
        };
        let (home, pixels) = match job {
            Job::Asked { home, crop } => {
                let result = picture
                    .level_picture_texture()
                    .filter(|_| drawn)
                    .ok_or("The level has no picture to take".to_owned())
                    .and_then(|texture| Copy::start(gpu, texture, crop));
                match result {
                    Ok(copy) => self.map_picture.browser.job = Some(Job::Reading { home, copy }),
                    Err(why) => self.error(why),
                }
                crate::perf::keep_drawing("taking the level's picture");
                return;
            }
            Job::Reading { home, copy } => {
                let Some(pixels) = copy.take() else {
                    self.map_picture.browser.job = Some(Job::Reading { home, copy });
                    crate::perf::keep_drawing("taking the level's picture");
                    return;
                };
                (home, pixels)
            }
        };
        let done = self.put_level_picture("set the level's picture from the view", |app| {
            if app.map_picture_home()? != home {
                return Err("The package changed while taking the picture".to_owned());
            }
            pixels
        });
        match done {
            Ok(()) => self.cancel_picture_frame(),
            Err(why) => self.error(why),
        }
    }

    pub(super) fn picture_original(&mut self, slot: &Slot) -> Option<Arc<Picture>> {
        if let Some(picture) = &self.map_picture.browser.original {
            return picture.clone();
        }
        let got = match (self.start.bytes.as_ref(), slot.at.picture) {
            (Some(bytes), Some(id)) => self
                .disc()
                .read(("the disc's level picture", u64::from(id)), || {
                    level_picture(&mut menu(bytes)?, id)
                }),
            _ => Ok(None),
        };
        if got.as_ref().is_err_and(|why| is_reading(why)) {
            crate::perf::keep_drawing("the disc's level picture");
            return None;
        }
        let picture = got.ok().flatten();
        self.map_picture.browser.original = Some(picture.clone());
        picture
    }

    pub(super) fn picture_border(&mut self) -> Option<Vec<u8>> {
        let slot = self.picture_slot().ok()?;
        self.picture_original(&slot).map(|p| p.rgba.clone())
    }

    /// The kept image, also shown when the menu's art is unavailable.
    pub(crate) fn picture_thumbnail(&mut self) -> Option<Arc<Picture>> {
        let rev = self.map_picture.rev;
        if let Some((at, shown)) = &self.map_picture.browser.shown
            && *at == rev
        {
            return shown.clone();
        }
        let shown = self.picture_now();
        // The slot itself may still be on its way.
        let disc_waits = self.level_picture_package().is_none()
            && self.map_picture.slot.as_ref().is_none_or(|s| s.is_ok() && self.map_picture.browser.original.is_none());
        if shown.is_some() || !disc_waits {
            self.map_picture.browser.shown = Some((rev, shown.clone()));
        }
        shown
    }
}

#[cfg(feature = "web-screens")]
impl App {
    pub(crate) fn sync_picture_previews(&mut self) {
        use super::{Image, Level, Played, Screen};
        use crate::app::flat_picture::picture;

        let Ok(facts) = self.picture_facts_held() else {
            return;
        };
        let (shape, rev, typed) = (
            self.map_picture.shape,
            self.map_picture.rev,
            self.map_picture.typed.clone(),
        );
        let made = (shape, rev, typed.clone());
        if self.map_picture.made.as_ref() == Some(&made) {
            return;
        }
        let Ok(home) = self.map_picture_home() else {
            return;
        };
        let (stem, kind, title) = match home {
            Home::Disc { slot, .. } if slot.at.campaign => {
                (Some(slot.stem.clone()), Played::Campaign, None)
            }
            Home::Disc { slot, .. } => (
                Some(slot.stem.clone()),
                Played::Multiplayer,
                Some("Halo 2".to_owned()),
            ),
            Home::Package(_) if self.map_class == Some(content::package::MapScope::Campaign) => {
                (None, Played::Campaign, None)
            }
            Home::Package(_) => (None, Played::Multiplayer, Some("Custom Maps".to_owned())),
        };
        let shown = self.picture_thumbnail();
        if shown.is_none() && facts.disc && self.map_picture.browser.original.is_none() {
            return;
        }
        let border = self.picture_border();
        let [name, description] = typed.unwrap_or([facts.name, facts.description]);
        let level = Level {
            name,
            description,
            kind,
            title,
            picture: shown.map(|p| Image {
                width: content::map_list::PREVIEW_W as u32,
                height: content::map_list::PREVIEW_H as u32,
                rgba: size::slot(
                    p.width as usize,
                    p.height as usize,
                    &p.rgba,
                    border.as_deref(),
                ),
            }),
            ..Level::default()
        };
        let result = if let Some(why) = self.screens_off() {
            Err(why.to_owned())
        } else {
            self.sync_ui_disc();
            self.ui_screens.level_screens(level, stem.as_deref(), shape)
        };
        match result {
            Err(why) if why == READING => crate::perf::keep_drawing("the level's menu previews"),
            result => {
                self.map_picture.previews = Some(result.map(|screens| {
                    screens
                        .into_iter()
                        .zip(Screen::ALL)
                        .filter_map(|(canvas, screen)| {
                            Some((screen, picture(canvas.width, canvas.height, canvas.rgba)?))
                        })
                        .collect()
                }));
                self.map_picture.made = Some(made);
            }
        }
    }
}
