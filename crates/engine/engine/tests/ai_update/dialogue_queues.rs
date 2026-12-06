use super::*;
use engine::ai_update::dialogue_queues;

#[test]
fn dialogue_queue_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    const ENTRY: u32 = 0x0020_fb30;
    const QUEUES: u32 = 0x600000;
    const ITEMS: u32 = 0x605000;
    const DIALOGUE: u32 = 0x608000;
    const DEFINITIONS: u32 = 0x609000;
    const UNIT: u32 = 0x610000;
    const ID: u32 = 0xabcd0000;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    for (at, value) in [
        (0x4e034c, 0x603000), (0x6030c8, 1), (0x6030cc, 0x604000),
        (0x604064, 0xfabc0000), (0x4e3b44, 0x607000), (0x607008, DIALOGUE),
        (DIALOGUE + 4, DEFINITIONS), (0x510c54, 0x601000), (0x601008, 20),
        (0x4f939c, QUEUES), (QUEUES + 0x7d0, ID), (QUEUES + 0x7dc + 0x7d0, ID + 5),
        (0x4f9398, 0x606000), (0x606044, ITEMS), (0x4e0300, 0x60a000),
        (0x60a044, 0x60b000), (0x60b008, UNIT), (STACK, EXIT),
    ] {
        put(&mut mem, at, &value.to_le_bytes());
    }
    put(&mut mem, UNIT + 0x342, &0x400u16.to_le_bytes());
    put(&mut mem, UNIT + 0x40c, &13u16.to_le_bytes());
    put(&mut mem, UNIT + 0x10a, &[0]);
    for index in 0..6u32 {
        let item = ITEMS + index * 0x54;
        let payload: Vec<u8> = (0..0x54).map(|n| (index * 37 + n * 7) as u8).collect();
        put(&mut mem, item, &payload);
        put(&mut mem, item + 2, &(index as u16).to_le_bytes());
        put(&mut mem, item + 4, &0x12340000u32.to_le_bytes());
        let deadline = if index == 4 { 20i32 } else { -3 };
        put(&mut mem, item + 0x14, &deadline.to_le_bytes());
        put(&mut mem, item + 0x22, &(if index == 5 { 10u16 } else { 13 }).to_le_bytes());
        put(&mut mem, item + 0x40, &[0]);
        put(&mut mem, item + 0x48, &[u8::from(index == 3)]);
        let next = if index == 5 { u32::MAX } else { ID + index + 1 };
        put(&mut mem, item + 0x50, &next.to_le_bytes());
        put(&mut mem, DEFINITIONS + index * 0x60 + 10, &(71 + index as u16).to_le_bytes());
    }

    let mut guest = FakeGuest::new();
    guest.put(0, &mem.bytes);
    let body = |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            dialogue_queues::run(&cx, 0).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let mut actual = Vec::new();
    let ours = entry::testing::run(&body, guest, Regs { esp: STACK, ..Default::default() }, |c, m| {
        let mut regs = Regs::default();
        let mut payload = Vec::new();
        let args = match c.target {
            0x20f960 => {
                let id = c.eax.unwrap();
                m.set_u8(c.args[0], u8::from(id == ID + 1)).unwrap();
                regs.eax = u32::from(id != ID + 1 && id != ID + 2);
                vec![id, c.edx.unwrap()]
            }
            0x114680 => {
                payload = m.bytes(c.ebx.unwrap(), 48).unwrap();
                payload.drain(14..16);
                vec![c.eax.unwrap()]
            }
            0x20d570 => vec![c.eax.unwrap(), c.edx.unwrap(), c.args[0], c.args[1]],
            0x20fda0 => vec![c.eax.unwrap()],
            0x20fe20 => c.args.clone(),
            _ => panic!("unexpected dialogue helper"),
        };
        actual.push((c.target, args, payload));
        regs
    });
    assert_eq!(ours.result, Ok(entry::Ret::new(0, 0)));

    let mut code = image.original();
    code.prime(ENTRY);
    let mut cpu = Cpu { eip: ENTRY, eflags: 2, ..Default::default() };
    cpu.gpr[4] = STACK;
    let mut expected = Vec::new();
    for _ in 0..10_000 {
        match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap() {
            Flow::Call { target, .. } => {
                let sp = cpu.gpr[4];
                let eax = cpu.gpr[0];
                let edx = cpu.gpr[2];
                let arg = mem.read_u32(sp + 4).unwrap();
                let mut payload = Vec::new();
                let (args, pop) = match target {
                    0x20f960 => {
                        put(&mut mem, arg, &[u8::from(eax == ID + 1)]);
                        cpu.gpr[0] = u32::from(eax != ID + 1 && eax != ID + 2);
                        (vec![eax, edx], 4)
                    }
                    0x114680 => {
                        let at = cpu.gpr[3] as usize;
                        payload.extend_from_slice(&mem.bytes[at..at + 48]);
                        payload.drain(14..16);
                        (vec![eax], 0)
                    }
                    0x20d570 => (vec![eax, edx, arg, mem.read_u32(sp + 8).unwrap()], 8),
                    0x20fda0 => (vec![eax], 0),
                    0x20fe20 => (vec![arg], 4),
                    _ => panic!("unexpected lifted target {target:#x}"),
                };
                expected.push((target, args, payload));
                cpu.eip = mem.read_u32(sp).unwrap();
                cpu.gpr[4] += 4 + pop;
            }
            Flow::Return { target } if target == EXIT => break,
            _ => {}
        }
    }
    assert_eq!(cpu.eip, EXIT);
    assert_eq!(expected, actual);
    same_ram(&mem, &ours.guest, "dialogue queues");
}
