//! Exercise the real record search, including the lifted sector expander.
//! The live binding test in agent separately checks the packed starter table.
use super::*;
use sim_ai::entry::Reg;

const NET: u32 = RAW_BASE + 0x1000;
const SECTORS: u32 = RAW_BASE + 0x2000;
const LINKS: u32 = RAW_BASE + 0x3000;
const VERTICES: u32 = RAW_BASE + 0x4000;
const BSP: u32 = RAW_BASE + 0x6000;
const STATE: u32 = RAW_BASE + 0x10000;

// The first road join, with local sector/vertex indices. In the cut case
// make two independent edges in the same position, keeping both rings closed.
fn seed(ram: &mut Ram<'_>, from: u32, to: u32, cut: bool) {
    ram.write_bytes(STATE, &vec![0; 0x14200]).unwrap();
    let mut word = |at, value: u32| ram.write_bytes(at, &value.to_le_bytes()).unwrap();
    word(0x004e_0348, BSP);
    word(BSP + 0xc4, 1);
    word(BSP + 0xc8, NET);
    word(NET, 2);
    word(NET + 4, SECTORS);
    word(NET + 8, if cut { 8 } else { 7 });
    word(NET + 0xc, LINKS);
    word(NET + 0x28, 6);
    word(NET + 0x2c, VERTICES);
    for (i, first) in [0, 4].into_iter().enumerate() {
        let sector = SECTORS + 8 * i as u32;
        word(sector, 0xffff_0019);
        word(sector + 4, first);
    }
    const N: u16 = u16::MAX;
    let edges = [
        [0, 1, 1, N, 1, 0, 0, N],
        [
            1,
            2,
            1,
            N,
            2,
            if cut { 1 } else { 4 },
            0,
            if cut { N } else { 1 },
        ],
        [2, 3, 1, N, 3, 2, 0, N],
        [3, 0, 1, N, 0, 3, 0, N],
        [1, 4, 1, N, 5, 4, 1, N],
        [4, 5, 1, N, 6, 5, 1, N],
        [5, 2, 1, N, if cut { 7 } else { 1 }, 6, 1, N],
        [2, 1, 1, N, 4, 7, 1, N],
    ];
    for (i, edge) in edges.iter().enumerate() {
        for (j, pair) in edge.chunks_exact(2).enumerate() {
            word(
                LINKS + (16 * i + 4 * j) as u32,
                u32::from(pair[0]) | u32::from(pair[1]) << 16,
            );
        }
    }
    let points = [
        [216f32, -1., 4.],
        [224., -1., 4.],
        [224., 1., 4.],
        [216., 1., 4.],
        [232., -1., 4.],
        [232., 1., 4.],
    ];
    for (i, v) in points.into_iter().flatten().enumerate() {
        word(VERTICES + 4 * i as u32, v.to_bits());
    }

    word(STATE, 0.55f32.to_bits());
    for (offset, sector) in [(0x14, from), (0x58, to)] {
        let point = STATE + offset;
        word(point, (220. + 8. * sector as f32).to_bits());
        word(point + 8, 4.0f32.to_bits());
        word(point + 12, 0xffff); // world frame
        word(point + 16, sector);
    }
    word(STATE + 0x54, 1);
    word(STATE + 0x6c, 0.1f32.to_bits());
    word(STATE + 0x8c, NET);
}

#[test]
fn incursion_road_search_crosses_both_ways_and_rejects_a_cut() {
    let Some(image) = Image::get() else { return };
    let mut f = Fixture::new();
    let mut host = LiftedHost {
        l: Lifted::seeded(image, &mut f),
        calls: Vec::new(),
    };
    for (from, to) in [(0, 1), (1, 0)] {
        for cut in [false, true] {
            seed(&mut Ram(&mut host.l.ram), from, to, cut);
            let mut args = Args::none().with_reg(Reg::Eax, STATE);
            let lifted = host.l.run(0x2715a0, &mut args).eax as u8;
            assert_eq!(lifted, u8::from(!cut), "{from} -> {to}, cut={cut}");
            seed(&mut Ram(&mut host.l.ram), from, to, cut);
            let actual = {
                let mut cx = AiCx {
                    ai: &mut f.ai,
                    objects: &mut f.objects,
                    players: &PlayersState::default(),
                    game: &GameState::default(),
                    rng: &mut f.rng,
                    tick: Tick::new(0, TICK_RATE),
                    tags: &f.tags,
                    nav: &Nav::default(),
                    host: &mut host,
                };
                drive(sim_ai::path::build2::path_state_find(&mut cx, STATE))
            };
            assert_eq!(u8::from(actual), lifted, "{from} -> {to}, cut={cut}");
            if actual {
                let ram = Ram(&mut host.l.ram);
                assert_eq!(ram.word(STATE + 0x90) as u16, 1);
                assert_eq!(ram.word(STATE + 0x94), 0);
                let record = STATE + 0xb0 + 0x44;
                assert_eq!(ram.word(record + 4), from);
                assert_eq!(ram.word(record + 8), to);
                assert_eq!(ram.word(record + 0x18), 224f32.to_bits());
            }
        }
    }
}
