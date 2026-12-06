//! The entities client's candidate fill (`0x98150`) against the lifted body:
//! a scripted set of rows (states, dirty masks, table flags, chains) and a
//! scripted entity manager (the create, update and delete priorities and
//! bits, which the lifted body reaches through the manager's vtable and the
//! chain through `0x89d20`), and the candidates each side writes: the
//! client, priority, bits, tag and row, in order.

use super::*;
use sim_net::candidate::Tag;
use sim_net::fill::{self, Manager, RowFacts, TableFlags};

const CLIENT: u32 = 0x0061_0000;
const TABLE: u32 = 0x0062_0000;
const MANAGER: u32 = 0x0062_4000;
const VTABLE: u32 = 0x0062_4100;
const SLOT_CREATE: u32 = 0x0062_5000;
const SLOT_UPDATE: u32 = 0x0062_5010;
const SLOT_DELETE: u32 = 0x0062_5020;
const CHAIN: u32 = 0x0008_9d20;
const CANDIDATES: u32 = 0x0063_0000;
const CLIENT_ID: u32 = 7;
const CTX: u32 = 0x1234_5678;
const ROWS: usize = 8;

/// What the manager answers, by row.
struct Script {
    create: Vec<(f32, u32)>,
    update: Vec<(f32, u32)>,
    delete: Vec<f32>,
    chain: Vec<Vec<usize>>,
}

struct Scripted<'a>(&'a Script);

impl Manager for Scripted<'_> {
    fn create(&mut self, row: usize, _dirty: u32) -> (f32, u32) {
        self.0.create[row]
    }
    fn update(&mut self, row: usize, _dirty: u32, _in_flight: u32) -> (f32, u32) {
        self.0.update[row]
    }
    fn delete(&mut self, row: usize) -> f32 {
        self.0.delete[row]
    }
    fn chain(&mut self, row: usize) -> Vec<usize> {
        self.0.chain[row].clone()
    }
}

fn priority_of(rng: &mut Rng) -> f32 {
    match rng.next() % 5 {
        0 => 0.0,
        1 => -0.5,
        _ => 0.1 + (rng.next() % 1000) as f32 / 500.0,
    }
}

fn id_of(row: usize) -> u32 {
    0xe000_0000 | row as u32
}

#[test]
fn the_entity_fill_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x6d1e_a3b9_4c07_e285);
    let mut counts = [0usize; 6];
    for case in 0..500 {
        let machine = rng.next() % 16;
        let mut rows = vec![RowFacts::default(); ROWS];
        let mut flags = vec![TableFlags::default(); 1024];
        for (i, r) in rows.iter_mut().enumerate() {
            *r = RowFacts {
                id: id_of(i),
                state: [0, 1, 1, 2, 3, 3, 3, 4][rng.next() as usize % 8],
                dirty: if rng.next() % 3 == 0 { 0 } else { rng.next() | 1 },
                in_flight: rng.next() & 0xff,
            };
            flags[i] = TableFlags {
                multi: rng.next() % 3 == 0,
                suppressed: rng.next() % 6 == 0,
                delete_here: rng.next() % 3 == 0,
            };
        }
        let script = Script {
            create: (0..ROWS).map(|_| (priority_of(&mut rng), rng.next() % 400)).collect(),
            update: (0..ROWS).map(|_| (priority_of(&mut rng), rng.next() % 400)).collect(),
            delete: (0..ROWS).map(|_| priority_of(&mut rng)).collect(),
            chain: (0..ROWS)
                .map(|i| {
                    let mut c = vec![i];
                    for _ in 0..rng.next() % 4 {
                        let m = rng.next() as usize % ROWS;
                        if !c.contains(&m) {
                            c.push(m);
                        }
                    }
                    c
                })
                .collect(),
        };
        // The list runs the rows in a shuffled order.
        let mut order: Vec<usize> = (0..ROWS).collect();
        for i in (1..ROWS).rev() {
            order.swap(i, rng.next() as usize % (i + 1));
        }
        let max = [2000usize, 1, 3][rng.next() as usize % 3];

        let mut ram = ram_with_defaults(&image.ram);
        put_u32(&mut ram, CLIENT + 4, CLIENT_ID);
        put(&mut ram, CLIENT + 9, &[1]);
        put_u32(&mut ram, CLIENT + 0xc, machine);
        put_u32(&mut ram, CLIENT + 0x14, TABLE);
        put_u32(&mut ram, CLIENT + 0x5024, order[0] as u32);
        put_u32(&mut ram, TABLE, MANAGER);
        put_u32(&mut ram, MANAGER, VTABLE);
        put_u32(&mut ram, VTABLE + 0xc, SLOT_CREATE);
        put_u32(&mut ram, VTABLE + 0x20, SLOT_UPDATE);
        put_u32(&mut ram, VTABLE + 0x24, SLOT_DELETE);
        for (k, &i) in order.iter().enumerate() {
            let at = CLIENT + 20 * i as u32;
            put_u32(&mut ram, at + 0x24, rows[i].id);
            put_u32(&mut ram, at + 0x28, rows[i].dirty);
            put(&mut ram, at + 0x2c, &rows[i].state.to_le_bytes());
            let next = order.get(k + 1).map_or(-1i16, |&n| n as i16);
            put(&mut ram, at + 0x2e, &next.to_le_bytes());
            put_u32(&mut ram, at + 0x30, rows[i].in_flight);
            let entry = TABLE + 8 * i as u32;
            let f = flags[i];
            put(&mut ram, entry + 0x44, &[u8::from(f.multi) << 3 | u8::from(f.suppressed) << 4]);
            let word16 = if f.delete_here { 1u16 << machine } else { 0 };
            put(&mut ram, entry + 0x46, &word16.to_le_bytes());
        }

        let s = &script;
        let mut create = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let esp = cpu.gpr[4];
            let row = (word(ram, esp + 4) & 0x3ff) as usize;
            let (p, b) = s.create[row];
            let to = word(ram, esp + 0x10);
            put_u32(ram, to, p.to_bits());
            let to = word(ram, esp + 0x14);
            put_u32(ram, to, b);
            ret(cpu, ram, 0x14);
        };
        let mut update = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let esp = cpu.gpr[4];
            let row = (word(ram, esp + 4) & 0x3ff) as usize;
            let (p, b) = s.update[row];
            let to = word(ram, esp + 0x14);
            put_u32(ram, to, p.to_bits());
            let to = word(ram, esp + 0x18);
            put_u32(ram, to, b);
            ret(cpu, ram, 0x18);
        };
        let mut delete = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let esp = cpu.gpr[4];
            let row = (word(ram, esp + 4) & 0x3ff) as usize;
            let to = word(ram, esp + 0xc);
            put_u32(ram, to, s.delete[row].to_bits());
            ret(cpu, ram, 0xc);
        };
        let mut chain = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let row = (cpu.gpr[1] & 0x3ff) as usize;
            let out = cpu.gpr[2];
            for (k, &m) in s.chain[row].iter().enumerate() {
                put_u32(ram, out + 4 * k as u32, id_of(m));
            }
            cpu.gpr[0] = s.chain[row].len() as u32;
            ret(cpu, ram, 0);
        };
        let mut regs = [0; 8];
        regs[1] = CLIENT;
        let cpu = run(
            0x98150,
            regs,
            &[CTX, max as u32, CANDIDATES],
            &mut ram,
            &mut [
                (SLOT_CREATE, &mut create),
                (SLOT_UPDATE, &mut update),
                (SLOT_DELETE, &mut delete),
                (CHAIN, &mut chain),
            ],
        );

        let want = fill::fill(&rows, &flags, &order, CLIENT_ID, max, &mut Scripted(&script));
        assert_eq!(cpu.gpr[0] as usize, want.len(), "case {case}: count");
        for (k, c) in want.iter().enumerate() {
            let at = CANDIDATES + 20 * k as u32;
            assert_eq!(word(&mut ram, at), c.client, "case {case}.{k}: client");
            assert_eq!(word(&mut ram, at + 4), c.priority.value.to_bits(), "case {case}.{k}: priority");
            assert_eq!(word(&mut ram, at + 8), c.bits, "case {case}.{k}: bits");
            assert_eq!(Tag::from_word(word(&mut ram, at + 0xc)), c.tag, "case {case}.{k}: tag");
            assert_eq!(word(&mut ram, at + 0x10) as usize, c.slot, "case {case}.{k}: row");
            counts[c.tag as usize] += 1;
        }
    }
    assert!(counts[1..].iter().all(|&n| n > 5), "every tag was exercised: {counts:?}");
}
