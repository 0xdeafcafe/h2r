//! How busy the machine is, for deciding when to start heavy work.
//!
//! Plain values. `None` and [`Pressure::Unknown`] mean the platform doesn't
//! say, which is never a reason to wait.

/// The machine as it was at most a second ago.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    /// Logical cores, 1 at least.
    pub cores: u32,
    /// The one-minute load over the cores: 1.0 is every core busy.
    /// `None` on Windows and in the browser, which keep no such number.
    pub load: Option<f32>,
    pub memory: Memory,
    pub power: Power,
    pub heat: Heat,
}

/// Whether the system slows itself down to stay cool. macOS alone says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heat {
    #[default]
    Unknown,
    Fine,
    /// It asks for less work.
    Warm,
    /// It asks for as little as there can be.
    Hot,
}

/// The machine's memory, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: Option<u64>,
    /// What a new process can have without another one being paged out.
    pub free: Option<u64>,
    pub pressure: Pressure,
}

/// Whether the system says it is short of memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pressure {
    #[default]
    Unknown,
    Normal,
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Power {
    /// Whether it runs from its battery.
    pub battery: bool,
    /// Whether the user has asked the system to save power.
    pub saving: bool,
    /// The battery's charge, 0 to 1. `None` with no battery.
    pub charge: Option<f32>,
}

impl Machine {
    /// Whether the system says it is short of memory.
    pub fn short_of_memory(&self) -> bool {
        self.memory.pressure == Pressure::High
    }
}

/// The machine now. Reads the system once a second at most, on the calling
/// thread: a few system calls, no process and no thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn machine() -> Machine {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(Instant, Machine)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, machine)) = *last
        && at.elapsed() < Duration::from_secs(1)
    {
        return machine;
    }
    #[cfg(windows)]
    let pressed = sys::pressed();
    #[cfg(not(windows))]
    let pressed = mem_watch::pressure();
    let pressure = match pressed {
        None => Pressure::Unknown,
        Some(false) => Pressure::Normal,
        Some(true) => Pressure::High,
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let total = mem_watch::physical_ram();
    let machine = Machine { cores, load: sys::load().map(|load| load / cores as f32), memory: Memory { total, free: sys::free(total), pressure }, power: sys::power(), heat: heat() };
    *last = Some((Instant::now(), machine));
    machine
}

#[cfg(all(not(target_os = "macos"), not(target_arch = "wasm32")))]
fn heat() -> Heat {
    Heat::Unknown
}

#[cfg(target_os = "macos")]
use sys::heat;

/// The browser tells a page its core count and nothing else.
#[cfg(target_arch = "wasm32")]
pub fn machine() -> Machine {
    let cores = web_sys::window().map_or(1.0, |w| w.navigator().hardware_concurrency());
    Machine { cores: (cores as u32).max(1), ..Machine::default() }
}

#[cfg(unix)]
fn load_average() -> Option<f32> {
    let mut one = 0f64;
    // SAFETY: getloadavg writes at most the one sample asked for.
    (unsafe { libc::getloadavg(&mut one, 1) } == 1).then_some(one as f32)
}

#[cfg(target_os = "macos")]
mod sys {
    use super::{Heat, Power};
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSString, ns_string};
    use std::ffi::c_void;

    pub(super) use super::load_average as load;

    /// `kern.memorystatus_level` is the share of memory the system counts as
    /// free, in percent: the number `memory_pressure` prints.
    pub(super) fn free(total: Option<u64>) -> Option<u64> {
        let mut percent: libc::c_int = 0;
        let mut size = size_of::<libc::c_int>();
        // SAFETY: the sysctl is an int, and `size` says so.
        let rc = unsafe { libc::sysctlbyname(c"kern.memorystatus_level".as_ptr(), (&raw mut percent).cast(), &mut size, std::ptr::null_mut(), 0) };
        let percent = u64::try_from(percent).ok().filter(|p| rc == 0 && (1..=100).contains(p))?;
        Some(total? / 100 * percent)
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *mut AnyObject;
        fn IOPSCopyPowerSourcesList(blob: *mut AnyObject) -> *mut AnyObject;
        fn IOPSGetPowerSourceDescription(blob: *mut AnyObject, source: *mut c_void) -> *mut AnyObject;
        fn IOPSGetProvidingPowerSourceType(blob: *mut AnyObject) -> *mut AnyObject;
    }

    pub(super) fn power() -> Power {
        Power { saving: saving(), ..supply().unwrap_or_default() }
    }

    pub(super) fn heat() -> Heat {
        let Some(class) = AnyClass::get(c"NSProcessInfo") else { return Heat::Unknown };
        // SAFETY: both selectors take nothing; the second is an NSInteger.
        let state: isize = unsafe {
            let info: *mut AnyObject = msg_send![class, processInfo];
            msg_send![info, thermalState]
        };
        match state {
            0 | 1 => Heat::Fine,
            2 => Heat::Warm,
            3 => Heat::Hot,
            _ => Heat::Unknown,
        }
    }

    fn saving() -> bool {
        let Some(class) = AnyClass::get(c"NSProcessInfo") else { return false };
        // SAFETY: both selectors take nothing; the second is a BOOL since
        // macOS 12, below the app's own minimum.
        unsafe {
            let info: *mut AnyObject = msg_send![class, processInfo];
            msg_send![info, isLowPowerModeEnabled]
        }
    }

    /// What IOKit's power sources say. `None` when it lists none.
    fn supply() -> Option<Power> {
        // SAFETY: the two Copy calls return owned objects, which `Retained`
        // releases. The Get calls return objects the blob owns, read before
        // it is dropped. Each CoreFoundation type is toll-free bridged to
        // the Foundation class whose selectors are sent.
        unsafe {
            let blob = Retained::from_raw(IOPSCopyPowerSourcesInfo())?;
            let blob_ptr = Retained::as_ptr(&blob).cast_mut();
            let from = IOPSGetProvidingPowerSourceType(blob_ptr);
            let battery = !from.is_null() && {
                let on: bool = msg_send![from, isEqualToString: ns_string!("Battery Power")];
                on
            };
            let mut power = Power { battery, ..Power::default() };
            let list = Retained::from_raw(IOPSCopyPowerSourcesList(blob_ptr))?;
            let first: *mut AnyObject = msg_send![&*list, firstObject];
            if !first.is_null() {
                let source = IOPSGetPowerSourceDescription(blob_ptr, first.cast());
                power.charge = number(source, ns_string!("Current Capacity"))
                    .zip(number(source, ns_string!("Max Capacity")))
                    .filter(|(_, max)| *max > 0.0)
                    .map(|(now, max)| (now / max).clamp(0.0, 1.0));
            }
            Some(power)
        }
    }

    /// A number in an NSDictionary.
    ///
    /// # Safety
    /// `dict` is null or an NSDictionary.
    unsafe fn number(dict: *mut AnyObject, key: &NSString) -> Option<f32> {
        if dict.is_null() {
            return None;
        }
        // SAFETY: the caller's dictionary; IOKit keeps NSNumbers at both keys.
        unsafe {
            let value: *mut AnyObject = msg_send![dict, objectForKey: key];
            (!value.is_null()).then(|| msg_send![value, floatValue])
        }
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::{Power, supplies};
    use std::fs::read_to_string;

    pub(super) use super::load_average as load;

    pub(super) fn free(_: Option<u64>) -> Option<u64> {
        super::available(&read_to_string("/proc/meminfo").ok()?)
    }

    pub(super) fn power() -> Power {
        let sources: Vec<_> =
            std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().filter_map(|entry| read_to_string(entry.path().join("uevent")).ok()).collect();
        let profile = read_to_string("/sys/firmware/acpi/platform_profile").unwrap_or_default();
        Power { saving: profile.trim() == "low-power", ..supplies(&sources) }
    }
}

#[cfg(windows)]
mod sys {
    use super::Power;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    pub(super) fn load() -> Option<f32> {
        None
    }

    fn memory() -> Option<MEMORYSTATUSEX> {
        let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: the structure has the size its first field says.
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status)
    }

    pub(super) fn free(_: Option<u64>) -> Option<u64> {
        memory().map(|m| m.ullAvailPhys)
    }

    /// Nine tenths of the machine's memory is in use.
    pub(super) fn pressed() -> Option<bool> {
        memory().map(|m| m.dwMemoryLoad >= 90)
    }

    pub(super) fn power() -> Power {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: a plain structure the call fills.
        if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
            return Power::default();
        }
        Power {
            battery: status.ACLineStatus == 0,
            saving: status.SystemStatusFlag == 1,
            // 255 is "unknown", and what a machine with no battery says.
            charge: (status.BatteryLifePercent <= 100).then(|| f32::from(status.BatteryLifePercent) / 100.0),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32")))]
mod sys {
    pub(super) fn load() -> Option<f32> {
        None
    }

    pub(super) fn free(_: Option<u64>) -> Option<u64> {
        None
    }

    pub(super) fn power() -> super::Power {
        super::Power::default()
    }
}

/// `MemAvailable` of `/proc/meminfo`, in bytes.
#[cfg(any(target_os = "linux", test))]
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
    line.split_whitespace().next()?.parse::<u64>().ok()?.checked_mul(1024)
}

/// The power that Linux's `/sys/class/power_supply/*/uevent` files describe.
/// A mouse's or a headset's battery (`SCOPE=Device`) is not the machine's.
#[cfg(any(target_os = "linux", test))]
fn supplies(sources: &[String]) -> Power {
    let of = |source: &str, key: &str| source.lines().find_map(|line| line.strip_prefix("POWER_SUPPLY_")?.strip_prefix(key)?.strip_prefix('=').map(str::to_owned));
    let mut power = Power::default();
    for source in sources {
        if of(source, "TYPE").as_deref() != Some("Battery") || of(source, "SCOPE").as_deref() == Some("Device") {
            continue;
        }
        power.battery |= of(source, "STATUS").as_deref() == Some("Discharging");
        if power.charge.is_none() {
            power.charge = of(source, "CAPACITY").and_then(|c| c.parse::<f32>().ok()).map(|c| (c / 100.0).clamp(0.0, 1.0));
        }
    }
    power
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_answers_with_numbers_that_can_be_true() {
        let now = machine();
        assert!(now.cores >= 1);
        assert!(now.load.is_none_or(|load| load >= 0.0));
        assert!(now.power.charge.is_none_or(|charge| (0.0..=1.0).contains(&charge)));
        if let (Some(total), Some(free)) = (now.memory.total, now.memory.free) {
            assert!(free <= total, "{free} of {total}");
        }
    }

    /// The Mac Studio is checked on has all of it but a battery.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_knows_its_load_and_its_memory() {
        let now = machine();
        assert!(now.load.is_some() && now.memory.total.is_some() && now.memory.free.is_some());
        assert_ne!(now.memory.pressure, Pressure::Unknown);
        assert_ne!(now.heat, Heat::Unknown);
    }

    #[test]
    fn a_platform_that_says_nothing_is_not_short_of_memory() {
        assert!(!Machine::default().short_of_memory());
        let of = |pressure| Machine { memory: Memory { pressure, ..Memory::default() }, ..Machine::default() };
        assert!(!of(Pressure::Normal).short_of_memory());
        assert!(of(Pressure::High).short_of_memory());
    }

    #[test]
    fn linux_memory_is_what_a_new_process_can_have() {
        let text = "MemTotal:       16000000 kB\nMemFree:          100000 kB\nMemAvailable:    8000000 kB\n";
        assert_eq!(available(text), Some(8_000_000 * 1024));
        assert_eq!(available("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn a_mouse_is_not_the_machines_battery() {
        let mouse = "POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_SCOPE=Device\nPOWER_SUPPLY_STATUS=Discharging\nPOWER_SUPPLY_CAPACITY=5\n".to_owned();
        let mains = "POWER_SUPPLY_TYPE=Mains\nPOWER_SUPPLY_ONLINE=1\n".to_owned();
        let laptop = "POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_STATUS=Discharging\nPOWER_SUPPLY_CAPACITY=62\n".to_owned();
        assert_eq!(supplies(&[mouse.clone(), mains]), Power::default());
        assert_eq!(supplies(&[mouse, laptop]), Power { battery: true, saving: false, charge: Some(0.62) });
    }
}
