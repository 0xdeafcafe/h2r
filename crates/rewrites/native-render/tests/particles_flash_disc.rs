//! The SMG muzzle flash's sprite quad on the retail disc (`H2_DISC`; run
//! with `cargo xtask test -p native-render --disc -E 'test(smg_flash)'`).
//! `prt3 effects\objects\weapons\rifle\smg\fire_burst_center` on ascension:
//! the compute pass's corners equal the callback's (`0x00224bdf`,
//! `engine::particle_emission`): origin `-2 * reg / window * scale`, extent
//! `2 * scale`, where `reg` and the window are in the sheet's uv and the
//! scale is the long-side-one aspect.
#![cfg(feature = "gpu")]

use std::io::{BufReader, Cursor};

use native_render::particle_compute::{GpuParticles, ParticleCompute};
use native_render::particle_definition::{Image, Sheet, definition};
use native_render::particle_system::{Particle, Spawn, flag};
use tags::effects::function::Tables;

const NAME: &str = "effects\\objects\\weapons\\rifle\\smg\\fire_burst_center";

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn smg_flash_quad_is_centred_and_sized_as_retail() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next() == Some("ascension.map"))
        .expect("ascension.map on the disc");
    let mut m = map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
    let id = m
        .tags()
        .iter()
        .find(|t| t.group.0 == *b"prt3" && t.name.as_deref() == Some(NAME))
        .expect("the flash particle")
        .id;
    let tag: tags::effects::particle::Particle =tags::effects::read(&mut m, id).unwrap();
    let sheet = tag
        .parameters
        .iter()
        .filter(|p| p.bitmap.group.0 == *b"bitm")
        .filter_map(|p| match tags::DecodedTag::read(&mut m, p.bitmap.id).ok()?.data {
            tags::TagData::Bitmap(b) => Some(b),
            _ => None,
        })
        .find_map(|b| Sheet::of(&b))
        .expect("a sprites bitmap");
    let image = Image { angle_scale: std::f32::consts::TAU, spin: 1.5707964, tint_scale: 2.0, tables: Tables::procedural() };
    let mut d = definition(&tag, Some(&sheet), &image).unwrap();
    assert_eq!(d.flags & flag::FIXED_WINDOW, 0, "the flash is a sprite sheet particle");
    d.flags |= flag::NO_BLEND;

    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &d, &sheet.sprites(), 4).unwrap();
    s.emit(&[Spawn { lifetime: 10.0, id: 1, ..Default::default() }]);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    ctx.queue.submit([enc.finish()]);
    let p = particles(&ctx, &s)[0];

    // The sprite the pass drew, found by its window (no flips at words 0).
    let mut hit = None;
    for q in &sheet.sequences {
        for sp in q {
            let w = [sp.window[0], sp.window[2], sp.window[1] - sp.window[0], sp.window[3] - sp.window[2]];
            if w == p.window {
                hit = Some(*sp);
            }
        }
    }
    let sp = hit.expect("the drawn sprite is in the sheet");
    let (wa, ha) = (sp.window[1] - sp.window[0], sp.window[3] - sp.window[2]);
    let (sx, sy) = if wa > ha { (1.0, ha / wa) } else { (wa / ha, 1.0) };
    // The callback with the draw's scale (`draw + 0xc`) at one.
    let want = [-2.0 * sp.registration[0] / wa * sx, -2.0 * sp.registration[1] / ha * sy, 2.0 * sx, 2.0 * sy];
    eprintln!("window {:?} reg {:?} size {} corners {:?} want {:?}", sp.window, sp.registration, p.size, p.corners, want);
    for i in 0..4 {
        assert!((p.corners[i] - want[i]).abs() < 1e-4 * want[i].abs().max(1.0), "corners {:?} vs {want:?}", p.corners);
    }
}

fn particles(ctx: &gfx::GfxContext, s: &GpuParticles) -> Vec<Particle> {
    let size = (4 * size_of::<Particle>()) as u64;
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(s.particles(), 0, &staging, 0, size);
    ctx.queue.submit([enc.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let v = bytemuck::cast_slice(&staging.slice(..).get_mapped_range().unwrap()).to_vec();
    v
}
