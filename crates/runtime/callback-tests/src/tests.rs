use super::*;
use ir::interp::SparseMemory;
use lifted::Assembled;

#[test]
fn the_oracle_reads_what_the_runtime_reads() {
    const BASE: u32 = 0x1_0000;
    let mut code = Assembled::new(BASE, &[0x0f, 0x31, 0x0f, 0x31]);
    let mut mem = SparseMemory::new();
    let runtime = Runtime::new(Guest::new(), Dispatch::default());
    for case in [0, 7] {
        runtime.restore_tsc_last(tsc_base(case));
        let clock = Tsc::default();
        clock.restore_last(tsc_base(case));
        let mut cpu = Cpu {
            eip: BASE,
            ..Cpu::default()
        };
        let mut highs = Vec::new();
        for _ in 0..2 {
            step_tsc(&mut code, &mut cpu, &mut mem, &clock).unwrap();
            let now = runtime.read_tsc();
            assert_eq!((cpu.gpr[0], cpu.gpr[2]), (now as u32, (now >> 32) as u32));
            highs.push(cpu.gpr[2]);
        }
        assert_eq!(highs, [case + 1, case + 2]);
        assert_eq!(runtime.tsc_last(), clock.last());
    }
}
