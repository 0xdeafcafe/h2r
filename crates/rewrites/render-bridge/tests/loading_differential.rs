//! The owner's XBE emits the reference draw list at test time. The interpreter
//! runs the original frame, including all bitmap helpers, composite setups,
//! vertex callbacks and their NV2A immediate-mode writes. Only the resource
//! binding and device housekeeping leaves below are intercepted.
#![cfg(feature = "native-render")]

#[path = "fixtures/loading_tutorial.rs"]
mod loading_tutorial;

use std::collections::BTreeMap;

use frame_scene::{Overlay, OverlayBlend, OverlayKind, OverlayTexture, Sampler};
use ir::interp::{Cpu, FlatMemory};
use lifted::{code::step, image::Image};
use render_bridge::native_hud::loading::{self, Bitmaps, Frame, Timers};

const SCREEN: u32 = 0x0060_0000;
const TABLE: u32 = 0x0061_0000;
const TAGS: u32 = 0x0065_0000;
const CLOCK: u32 = 0x0066_0000;
const PROGRESS: u32 = CLOCK + 0x10;
const DEVICE: u32 = 0x0070_0000;
const FIFO: u32 = 0x0071_0000;
const STACK: u32 = 0x007f_f000;
const RETURN: u32 = 0xffff_fff0;
const TINT: [f32; 3] = [0.25, 0.5, 1.0];

fn put(m: &mut FlatMemory, at: u32, value: u32) {
    assert!(m.load(at, &value.to_le_bytes()));
}

fn word(m: &FlatMemory, at: u32) -> u32 {
    m.read_u32(at).unwrap()
}

type Stages = [Option<OverlayTexture>; 4];
type Uvs = [[f32; 2]; 4];

#[derive(Debug, PartialEq)]
struct Fan {
    target: u32,
    stages: Stages,
    shader: Vec<u32>,
    blend: OverlayBlend,
    blend_constant: Option<[f32; 4]>,
    sampler: Sampler,
    color_write: u32,
    positions: Vec<[f32; 2]>,
    uvs: Vec<Uvs>,
}

fn rust_fans(list: &Overlay, target: u32, fans: &mut Vec<Fan>) {
    for item in &list.items {
        if let Some(pass) = list.offscreen_of(item) {
            rust_fans(&pass.items, pass.target, fans);
            continue;
        }
        if item.kind == OverlayKind::Hold {
            continue;
        }
        assert_eq!(item.kind, OverlayKind::Quad);
        fans.push(Fan {
            target,
            stages: item.shader_stages,
            shader: item.shader_words.as_ref().unwrap().to_vec(),
            blend: item.material.blend,
            blend_constant: matches!(item.material.blend, OverlayBlend::On { dest: 0x8001, .. })
                .then_some(item.blend_constant),
            sampler: item.material.sampler,
            color_write: item.color_write,
            positions: list.vertices_of(item).iter().map(|v| v.position).collect(),
            uvs: item.stage_uv.as_ref().unwrap().to_vec(),
        });
    }
}

struct Recorder {
    /// The image records that texture bindings name, mapped back to disc datums.
    images: BTreeMap<u32, OverlayTexture>,
    bindings: Stages,
    target: u32,
    first_vertex: u32,
    fans: Vec<Fan>,
}

impl Recorder {
    fn new(m: &mut FlatMemory, art: &Bitmaps) -> Self {
        put(m, loading::SCREEN, SCREEN);
        put(m, loading::TINT, SCREEN + 0x100);
        for (channel, c) in TINT.iter().enumerate() {
            put(m, SCREEN + 0x104 + 4 * channel as u32, c.to_bits());
        }
        put(m, loading::BITMAPS, TABLE);
        let mut images = BTreeMap::new();
        for (index, (slot, bitmap)) in [
            (0x1c, &art.background),
            (0x24, &art.sweep),
            (0x2c, &art.rings),
            (0x3c, &art.logo),
            (0x44, &art.strips),
        ]
        .into_iter()
        .enumerate()
        {
            let bitmap = bitmap.as_ref().unwrap();
            put(m, SCREEN + slot, bitmap.tag);
            let data = TAGS + 0x1000 * index as u32;
            put(m, TABLE + 16 * (bitmap.tag & 0xffff) + 8, data);
            put(m, data + 0x44, bitmap.images.len() as u32);
            put(m, data + 0x48, data + 0x100);
            for (image, &[w, h]) in bitmap.images.iter().enumerate() {
                let at = data + 0x100 + 0x74 * image as u32;
                put(m, at + 4, (w as u32) | ((h as u32) << 16));
                images.insert(
                    at,
                    OverlayTexture::Bitmap {
                        tag: bitmap.tag,
                        image: image as u16,
                    },
                );
            }
        }
        put(m, loading::CLOCK, CLOCK);
        put(m, CLOCK, 1);
        put(m, CLOCK + 4, (1.0f32 / 30.0).to_bits());
        // Current view rect, near/far and projection depth used by 0x350e0.
        put(m, 0x485648, 0);
        put(m, 0x48564c, (640 << 16) | 480);
        put(m, 0x485ad4, 0.1f32.to_bits());
        put(m, 0x485ad8, 100.0f32.to_bits());
        put(m, 0x485ae0, 1.0f32.to_bits());
        put(m, 0x407488, DEVICE);
        put(m, DEVICE, FIFO);
        put(m, DEVICE + 4, FIFO + 0x10000);
        Self {
            images,
            bindings: [None; 4],
            target: 0,
            first_vertex: 0,
            fans: vec![],
        }
    }

    /// Decode the inline vertex methods between BEGIN(7) and END. Composite
    /// targets use texels, bitmaps use normalized UVs. Position commits a corner.
    fn end_fan(&mut self, m: &FlatMemory) {
        let shader: Vec<_> = (0..60).map(|i| word(m, 0x484f68 + 4 * i)).collect();
        let stages = std::array::from_fn(|s| {
            ((shader[54] >> (5 * s)) & 31 != 0).then(|| self.bindings[s].unwrap())
        });
        let linear = !matches!(stages[0], Some(OverlayTexture::Bitmap { .. }));
        let mut fan = Fan {
            target: self.target,
            stages,
            blend: if word(m, 0x4b82e8) == 0 {
                OverlayBlend::Off
            } else {
                OverlayBlend::On {
                    source: word(m, 0x4b82f4),
                    dest: word(m, 0x4b82f8),
                    equation: word(m, 0x4b8324),
                }
            },
            blend_constant: (word(m, 0x4b82e8) != 0 && word(m, 0x4b82f8) == 0x8001).then(|| {
                let [b, g, r, a] = word(m, 0x4b8328).to_le_bytes();
                [r, g, b, a].map(|channel| f32::from(channel) / 255.0)
            }),
            sampler: Sampler {
                wrap: word(m, 0x404dd0) == 1,
                point: word(m, 0x404ddc) == 1,
            },
            color_write: word(m, 0x4b8308),
            shader,
            positions: vec![],
            uvs: vec![],
        };
        let mut uv = [[0.0; 2]; 4];
        let end = word(m, DEVICE);
        let mut at = self.first_vertex;
        while at < end {
            let opcode = word(m, at);
            let pair = [4, 8].map(|off| f32::from_bits(word(m, at + off)));
            match opcode {
                0x101518 | 0x101a00 => {
                    fan.positions.push(pair);
                    fan.uvs.push(uv);
                    uv = [[0.0; 2]; 4];
                }
                0x81888 | 0x81890 => uv[((opcode - 0x81888) / 8) as usize] = pair,
                0x101a10 | 0x101a20 | 0x101a30 | 0x101a40 => {
                    assert!(linear);
                    uv[((opcode - 0x101a10) / 16) as usize] = [pair[0] / 640.0, pair[1] / 480.0];
                }
                _ => panic!("unexpected vertex method {opcode:#x} at {at:#x}"),
            }
            at += 4 + 4 * (opcode >> 18);
        }
        assert_eq!(at, end);
        assert_eq!(fan.positions.len(), 4);
        self.fans.push(fan);
    }

    fn run(&mut self, code: &mut lifted::code::Original, m: &mut FlatMemory, entry: u32) {
        let mut cpu = Cpu {
            eip: entry,
            ..Cpu::default()
        };
        cpu.x87.control = 0x027f;
        cpu.gpr[1] = PROGRESS;
        cpu.gpr[4] = STACK;
        put(m, STACK, RETURN);
        for _ in 0..200_000 {
            // Observe the two begin/end writers, the XDK's and the inlined
            // one in 0x34420. All vertex computations execute on the oracle.
            match cpu.eip {
                0x3fb47b | 0x345e1 => {
                    self.first_vertex = word(m, DEVICE);
                    assert_eq!(word(m, self.first_vertex - 4), 7);
                }
                0x3fb480 | 0x34706 => self.end_fan(m),
                _ => {}
            }
            let esp = cpu.gpr[4];
            let pop = match cpu.eip {
                RETURN => return,
                0x14bc0 => {
                    self.target = word(m, esp + 4);
                    8
                }
                0x14f60 => {
                    // Selector 0 (0x14fa7) is the current back buffer.
                    let target = cpu.gpr[7];
                    self.bindings[cpu.gpr[3] as usize] = Some(if target == 0 {
                        OverlayTexture::Held { hold: loading::BACK_BUFFER }
                    } else {
                        OverlayTexture::Offscreen { target }
                    });
                    0
                }
                0x14390 => {
                    self.bindings[cpu.gpr[6] as usize] = Some(self.images[&cpu.gpr[7]]);
                    cpu.gpr[0] = 1;
                    0
                }
                // Shader install, fixed state, target clear and dirty-state
                // flushes. The original writes the complete PSDEF before them.
                0x1cf50 | 0x1ccf0 | 0x1cc30 | 0x224f0 | 0x3f5cf0 | 0x3fa3d0 | 0x16b10
                | 0x400fa0 => 0,
                0x3f53d0 | 0x3f5590 | 0x3f59b0 | 0x3f54f0 | 0x1c590 | 0x1c710 => 4,
                0x14b60 => 12,
                _ => {
                    step(code, &mut cpu, m)
                        .unwrap_or_else(|e| panic!("retail {:#x}: {e}", cpu.eip));
                    continue;
                }
            };
            cpu.eip = word(m, esp);
            cpu.gpr[4] += 4 + pop;
        }
        panic!(
            "loading oracle exceeded its instruction limit at {:#x}",
            cpu.eip
        );
    }
}

#[test]
#[ignore = "uses the owner's retail XBE and ISO (H2_XBE, H2_DISC)"]
fn tutorial_loading_draws_match_the_original_frame() {
    against_the_original_frame(|frame, art, first| {
        loading::plan(frame, art, first, [0.0, 640.0, 0.0, 480.0]).unwrap()
    });
}

/// The identity check on the disc: the package's loading screen
/// (`content/ui/primitives/loading.yaml`) laid out and lowered through the
/// UI primitives, against retail's `0x289e0` run by the interpreter on the
/// disc's tutorial art (docs/rewrites/ui-prim/ui-primitives.md, "The loading screen").
#[test]
#[ignore = "uses the owner's retail XBE and ISO (H2_XBE, H2_DISC)"]
fn package_loading_screen_matches_the_original_frame() {
    let screen = loading::screen::screen().expect("the package's loading screen parses");
    against_the_original_frame(|frame, art, first| {
        loading::screen::draw(screen, frame, art, first, [0.0, 640.0, 0.0, 480.0]).unwrap()
    });
}

fn against_the_original_frame(draw: impl Fn(&Frame, &Bitmaps, bool) -> Overlay) {
    let art = loading_tutorial::bitmaps();
    let image = Image::require();
    let mut m = image.ram.clone();
    let mut code = image.original();
    let mut recorder = Recorder::new(&mut m, &art);
    recorder.run(&mut code, &mut m, 0x28980);
    let mut timers = Timers::default();
    for (tick, share) in [
        (0, 0.0f32),
        (15, 0.75),
        (30, 0.875),
        (45, 0.875),
        (60, 0.875),
        (90, 1.0),
    ] {
        put(&mut m, CLOCK + 8, tick);
        put(&mut m, PROGRESS, share.to_bits());
        put(&mut m, DEVICE, FIFO);
        recorder.fans.clear();
        recorder.run(&mut code, &mut m, 0x289e0);
        let now = tick as f32 * (1.0 / 30.0);
        let fade = timers.fade_in(share, 0.0);
        timers.start_sweep(fade, now);
        let phases = std::array::from_fn(|i| loading::row_phase(timers.sweep, 0.0, now, i as u32));
        let frame = Frame::new(fade, phases, now, TINT);
        let overlay = draw(&frame, &art, tick == 0);
        let mut actual = vec![];
        rust_fans(&overlay, 0, &mut actual);
        assert_eq!(
            actual.len(),
            recorder.fans.len(),
            "draw count at tick {tick}"
        );
        for (i, (got, expected)) in actual.iter().zip(&recorder.fans).enumerate() {
            assert_eq!(got, expected, "draw {i} at tick {tick}");
        }
    }
}
