//! The interpreter side of the oracle: Halo 1's `default.xbe` from the disc,
//! a memory that holds the image and one map's tag data, and a machine that
//! runs one entry to its return with named routines answered by the caller.
//!
//! Nothing here is copied out of the disc: the image and the map are read
//! at run time from `H1_ISO` and dropped with the process.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::PathBuf;
use std::sync::OnceLock;

use ir::interp::{Cpu, FlatMemory, MemFault, Memory};
use lifted::code::{Original, StepError, step};

/// Prints a line, and appends it to `$H1_ORACLE_LOG` (default
/// `$TMPDIR/h1x/oracle.log`): a passing test's output is not shown.
pub fn say(line: String) {
    use std::io::Write;
    eprintln!("{line}");
    let path = std::env::var("H1_ORACLE_LOG").unwrap_or_else(|_| std::env::temp_dir().join("h1x/oracle.log").to_string_lossy().into_owned());
    if let Some(dir) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

/// The return address a call enters with; reaching it ends the run.
pub const EXIT: u32 = 0xFFFF_FFFC;
/// The top of the stack a call starts on (inside the image's RAM).
pub const STACK: u32 = 0x03f0_0000;
/// Addresses below this fault.
pub const NULL_PAGE: u32 = 0x1_0000;
/// Steps one call may take before the rig gives up.
pub const STEP_LIMIT: u64 = 20_000_000;

/// Halo 1's `default.xbe`, parsed and analysed once per test binary.
pub struct H1Image {
    pub xbe: &'static xbe::Xbe<'static>,
    pub analysis: &'static analyze::Analysis,
    /// The sections loaded at their addresses (a clone starts each machine).
    pub ram: FlatMemory,
    pub iso: PathBuf,
}

/// `H1_ISO`, if it names a readable file. Nothing set: a notice and `None`.
pub fn iso_path() -> Option<PathBuf> {
    match std::env::var_os("H1_ISO") {
        Some(p) if PathBuf::from(&p).is_file() => Some(PathBuf::from(p)),
        Some(p) => panic!("H1_ISO does not name a readable file: {p:?}"),
        None => {
            eprintln!("SKIPPED: the Halo 1 oracle needs H1_ISO (the disc, read only)");
            None
        }
    }
}

/// The image, or `None` without the disc.
pub fn image() -> Option<&'static H1Image> {
    static IMAGE: OnceLock<Option<H1Image>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let iso = iso_path()?;
            let mut x = xiso::Xiso::open(File::open(&iso).unwrap()).unwrap();
            let e = x.find("/default.xbe").unwrap();
            let bytes: &'static [u8] = Box::leak(x.read(&e).unwrap().into_boxed_slice());
            let xbe: &'static xbe::Xbe<'static> = Box::leak(Box::new(xbe::Xbe::parse(bytes).unwrap()));
            assert_eq!(xbe.certificate.title_id, 0x4d53_0004, "not the Halo 1 disc");
            let analysis = Box::leak(Box::new(analyze::analyze(xbe).unwrap()));
            let ram = lift::harness::load_image(xbe).unwrap();
            Some(H1Image { xbe, analysis, ram, iso })
        })
        .as_ref()
}

/// A range of guest memory outside the image (the map's tag data).
pub struct Region {
    pub base: u32,
    pub bytes: Vec<u8>,
}

/// A range whose reads and writes are recorded, by offset and length.
pub struct Watch {
    pub name: &'static str,
    pub base: u32,
    pub len: u32,
    pub reads: BTreeSet<(u32, u32)>,
    pub writes: BTreeSet<(u32, u32)>,
}

/// The image's RAM, the tag data region and the watches.
pub struct Mem {
    pub image: FlatMemory,
    pub regions: Vec<Region>,
    pub watches: Vec<Watch>,
}

impl Mem {
    pub fn new(image: &H1Image) -> Self {
        Mem { image: image.ram.clone(), regions: Vec::new(), watches: Vec::new() }
    }

    pub fn watch(&mut self, name: &'static str, base: u32, len: u32) {
        self.watches.push(Watch { name, base, len, reads: BTreeSet::new(), writes: BTreeSet::new() });
    }

    pub fn put(&mut self, at: u32, bytes: &[u8]) {
        self.write(at, bytes).unwrap_or_else(|f| panic!("put {at:#x}+{:#x}: {f:?}", bytes.len()));
    }

    pub fn put_u32(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    pub fn put_f32(&mut self, at: u32, v: f32) {
        self.put_u32(at, v.to_bits());
    }

    /// `buf.len()` bytes at `at`, without recording the read.
    pub fn read_into(&mut self, at: u32, buf: &mut [u8]) {
        self.read_raw(at, buf).unwrap_or_else(|f| panic!("read {at:#x}: {f:?}"));
    }

    pub fn u32(&mut self, at: u32) -> u32 {
        let mut b = [0; 4];
        self.read_raw(at, &mut b).unwrap_or_else(|f| panic!("read {at:#x}: {f:?}"));
        u32::from_le_bytes(b)
    }

    pub fn f32(&mut self, at: u32) -> f32 {
        f32::from_bits(self.u32(at))
    }

    fn read_raw(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        // The first 64 KiB is never mapped on the Xbox: a null pointer faults.
        if addr < NULL_PAGE {
            return Err(MemFault { addr, write: false });
        }
        if self.image.read(addr, buf).is_ok() {
            return Ok(());
        }
        for r in &self.regions {
            if let Some(off) = addr.checked_sub(r.base) {
                let off = off as usize;
                if off + buf.len() <= r.bytes.len() {
                    buf.copy_from_slice(&r.bytes[off..off + buf.len()]);
                    return Ok(());
                }
            }
        }
        Err(MemFault { addr, write: false })
    }
}

impl Memory for Mem {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.read_raw(addr, buf)?;
        for w in &mut self.watches {
            if addr >= w.base && addr < w.base + w.len {
                w.reads.insert((addr - w.base, buf.len() as u32));
            }
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if addr < NULL_PAGE {
            return Err(MemFault { addr, write: true });
        }
        for w in &mut self.watches {
            if addr >= w.base && addr < w.base + w.len {
                w.writes.insert((addr - w.base, data.len() as u32));
            }
        }
        if self.image.write(addr, data).is_ok() {
            return Ok(());
        }
        for r in &mut self.regions {
            if let Some(off) = addr.checked_sub(r.base) {
                let off = off as usize;
                if off + data.len() <= r.bytes.len() {
                    r.bytes[off..off + data.len()].copy_from_slice(data);
                    return Ok(());
                }
            }
        }
        Err(MemFault { addr, write: true })
    }
}

/// What a hook does with a routine it is asked about.
pub enum Hook {
    /// Not intercepted: run the routine.
    Run,
    /// Answered: `eax`, and the bytes of arguments the routine's `ret` pops.
    Answer { eax: u32, pop: u32, st0: Option<f32> },
}

/// The interpreter over Halo 1's lifted code and one [`Mem`].
pub struct Machine {
    pub code: Original,
    pub cpu: Cpu,
    pub mem: Mem,
    pub steps: u64,
    /// Entries of the routines being run, outermost first (for a failure).
    pub stack: Vec<u32>,
    /// Every change of the x87 control word, as (address of the instruction
    /// that ran, the word after it), in order.
    pub control: Vec<(u32, u16)>,
    /// Addresses the hook was asked about and answered, with how often.
    pub answered: std::collections::BTreeMap<u32, u32>,
}

impl Machine {
    pub fn new(image: &'static H1Image, mem: Mem, control: u16) -> Self {
        let code = Original::new(image.analysis, image.xbe).expect("Halo 1's image lifts");
        let mut cpu = Cpu::default();
        cpu.x87.control = control;
        Machine { code, cpu, mem, steps: 0, stack: Vec::new(), control: Vec::new(), answered: Default::default() }
    }

    /// Calls `entry` with `args` on the stack (callee pops them) and
    /// registers as given (`gpr` index: eax 0, ecx 1, edx 2, ebx 3, ebp 5, esi 6, edi 7), until it returns. `hook`
    /// sees every instruction address first.
    pub fn call(
        &mut self,
        entry: u32,
        args: &[u32],
        regs: &[(usize, u32)],
        hook: &mut dyn FnMut(u32, &mut Cpu, &mut Mem) -> Hook,
    ) -> Result<u32, String> {
        for &(r, v) in regs {
            self.cpu.gpr[r] = v;
        }
        let esp = STACK - 4 * (args.len() as u32 + 1);
        self.mem.put_u32(esp, EXIT);
        for (i, a) in args.iter().enumerate() {
            self.mem.put_u32(esp + 4 + 4 * i as u32, *a);
        }
        self.cpu.gpr[4] = esp;
        self.cpu.eip = entry;
        self.stack = vec![entry];
        let start = self.steps;
        while self.cpu.eip != EXIT {
            if self.steps - start > STEP_LIMIT {
                return Err(format!("step limit at {:#x}", self.cpu.eip));
            }
            let pc = self.cpu.eip;
            if let Hook::Answer { eax, pop, st0 } = hook(pc, &mut self.cpu, &mut self.mem) {
                let esp = self.cpu.gpr[4];
                let ret = self.mem.u32(esp);
                self.cpu.eip = ret;
                self.cpu.gpr[4] = esp + 4 + pop;
                self.cpu.gpr[0] = eax;
                if let Some(v) = st0 {
                    push_st0(&mut self.cpu, v);
                }
                *self.answered.entry(pc).or_default() += 1;
                // The call that reached `pc` is over.
                self.stack.pop();
                continue;
            }
            let before = self.cpu.x87.control;
            let flow = step(&mut self.code, &mut self.cpu, &mut self.mem).map_err(|e| {
                let stack: Vec<String> = self.stack.iter().map(|a| format!("{a:#x}")).collect();
                match e {
                    StepError::Exit(x) => format!("at {pc:#x} (in {}): {x:?}", stack.join(" > ")),
                    other => format!("at {pc:#x} (in {}): {other}", stack.join(" > ")),
                }
            })?;
            match flow {
                ir::interp::Flow::Call { target, .. } => self.stack.push(target),
                ir::interp::Flow::Return { .. } => {
                    self.stack.pop();
                }
                _ => {}
            }
            self.steps += 1;
            if self.cpu.x87.control != before {
                self.control.push((pc, self.cpu.x87.control));
            }
        }
        Ok(self.cpu.gpr[0])
    }
}

/// Pushes `v` on the x87 stack as the 80-bit register holds it: what a
/// routine answering in `st(0)` leaves.
fn push_st0(cpu: &mut Cpu, v: f32) {
    let bits = v.to_bits();
    let sign = (bits >> 31) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x7f_ffff;
    let mut reg = [0u8; 10];
    if exp == 0 && frac == 0 {
        reg[9] = (sign << 7) as u8;
    } else {
        assert!(exp != 0 && exp != 0xff, "push_st0: {v} is not a normal float");
        let mant = (1u64 << 63) | (u64::from(frac) << 40);
        let e = ((exp - 127 + 16383) as u16) | (sign << 15);
        reg[..8].copy_from_slice(&mant.to_le_bytes());
        reg[8..].copy_from_slice(&e.to_le_bytes());
    }
    let top = ((cpu.x87.status >> 11) & 7).wrapping_add(7) & 7;
    cpu.x87.st[top as usize] = reg;
    cpu.x87.tag &= !(3 << (2 * top));
    cpu.x87.status = (cpu.x87.status & !0x3800) | top << 11;
}
