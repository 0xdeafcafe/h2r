//! A picture on its way back from the device. A page maps a buffer only
//! after the frame that asked has ended, so it is looked for in later ones.

use std::sync::{Arc, Mutex};

use scenario_edit::render::lock;

type Said = Arc<Mutex<Option<Result<(), String>>>>;

pub struct Taken {
    buffer: wgpu::Buffer,
    size: [u32; 2],
    said: Said,
}

/// The bytes of a row in the buffer, which wgpu wants in whole steps.
fn stride(wide: u32) -> u32 {
    (wide * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// `mapped` without what fills its rows up.
fn tight(mapped: &[u8], [wide, high]: [u32; 2]) -> Vec<u8> {
    let row = (wide * 4) as usize;
    let mut out = Vec::with_capacity(row * high as usize);
    for line in mapped.chunks(stride(wide) as usize).take(high as usize) {
        out.extend_from_slice(&line[..row]);
    }
    out
}

impl Taken {
    pub(crate) fn start(ctx: &gfx::GfxContext, texture: &wgpu::Texture, size: [u32; 2]) -> Self {
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("a film's picture"),
            size: u64::from(stride(size[0])) * u64::from(size[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        let into = wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride(size[0])), rows_per_image: None },
        };
        let whole = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), into, whole);
        ctx.queue.submit([encoder.finish()]);
        let said = Said::default();
        let tell = Arc::clone(&said);
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |done| *lock(&tell) = Some(done.map_err(|why| why.to_string())));
        Self { buffer, size, said }
    }

    /// Its rows of red, green, blue and alpha, once they are here. They are
    /// given once.
    pub fn rows(&self) -> Option<Result<Vec<u8>, String>> {
        lock(&self.said).take().map(|done| {
            done.and_then(|()| {
                let mapped = self.buffer.slice(..).get_mapped_range().map_err(|why| why.to_string())?;
                let rows = tight(&mapped, self.size);
                drop(mapped);
                self.buffer.unmap();
                Ok(rows)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_loses_what_fills_it_up() {
        assert_eq!((stride(64), stride(65)), (256, 512));
        let mut mapped = vec![9; 1024];
        mapped[..260].fill(1);
        mapped[512..772].fill(2);
        let rows = tight(&mapped, [65, 2]);
        assert_eq!((rows.len(), rows[259], rows[260]), (520, 1, 2));
    }
}
