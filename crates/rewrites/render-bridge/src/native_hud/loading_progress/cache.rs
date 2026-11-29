//! The campaign loading widget's cache fraction and remaining time (0x122dd0,
//! EBX=0). Its four status reads use the frame poll's cache tables (0x213f10).

use engine::map_status::{self, QUEUE, REQUESTS, SLOT_PATHS, SLOT_STRIDE, SLOTS};
use guest_layout::memory::{GuestMemory, MemFault};

const RECORD_CHARS: usize = map_status::SLOT_PATH_BYTES - 1;
const REQUEST_STRIDE: u32 = 0x108;

// 0x214db0 and 0x214d40. Lower-case t: and w: retain their directory;
// other paths use the final component. Leading dots survive the extension
// scan. Both formatting buffers hold 255 bytes plus their terminator.
fn normalise(path: &[u8]) -> Vec<u8> {
    let installed = path.starts_with(br"t:\") || path.starts_with(br"w:\");
    let source = if installed {
        path
    } else {
        path.rsplit(|&b| b == b'\\').next().unwrap_or_default()
    };
    let source = &source[..source.len().min(RECORD_CHARS)];
    let dots = source.iter().take_while(|&&b| b == b'.').count();
    let end = source[dots..]
        .iter()
        .position(|&b| b == b'.')
        .map_or(source.len(), |at| dots + at);
    let mut result = Vec::new();
    if !installed {
        result.extend_from_slice(br"d:\maps\");
    }
    result.extend(source[..end].iter().map(u8::to_ascii_lowercase));
    result.extend_from_slice(b".map");
    result.truncate(RECORD_CHARS);
    result
}

// 0x2148b0: the fraction is meaningful only in copy states 11 and 12.
// The byte numerator is signed, the length unsigned. The guest divides
// on x87 before storing its f32.
fn copying(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    let state = mem.u32(0x0055_bd04)? as i32;
    if state < 11 {
        return Ok(0.0);
    }
    if state > 12 {
        return Ok(1.0);
    }
    let length = mem.u32(0x0055_bcfc)?;
    if length == 0 {
        return Ok(0.0);
    }
    let copied = mem.u32(0x0055_bcf8)? as i32;
    Ok(((f64::from(copied) / f64::from(length)) as f32).clamp(0.0, 1.0))
}

#[derive(Clone, Copy, PartialEq)]
enum File {
    Pending,
    Copying(f32),
    Resident,
    Failed,
}

impl File {
    fn shared_fraction(self) -> f32 {
        match self {
            Self::Pending => 0.0,
            Self::Copying(f) => f,
            Self::Resident | Self::Failed => 1.0,
        }
    }
}

fn file(mem: &dyn GuestMemory, path: &[u8]) -> Result<File, MemFault> {
    let key = normalise(path);
    // 0x214a60 normalises its already normalised input a second time.
    let slot_key = normalise(&key);
    let c_locale = mem.u32(map_status::LOCALE)? == 0;
    let equal = |a: &[u8], b: &[u8]| {
        if c_locale {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    for slot in 0..SLOTS {
        if equal(
            &slot_key,
            &mem.cstr(SLOT_PATHS + slot * SLOT_STRIDE, RECORD_CHARS)?,
        ) {
            return Ok(File::Resident);
        }
    }
    for n in 0..map_status::REQUEST_BYTES as u32 / REQUEST_STRIDE {
        let entry = REQUESTS + n * REQUEST_STRIDE;
        if mem.cstr(entry, RECORD_CHARS)? == key {
            if mem.u32(entry + 0x104)? as i32 >= 3 {
                return Ok(File::Failed);
            }
            break;
        }
    }
    // The two queued paths report states 2 (active) and 1 (waiting).
    // Only state 2 can contribute here; 0x214e40 additionally requires
    // an exact normalised path match to return its byte fraction.
    let queued = normalise(&mem.cstr(QUEUE, RECORD_CHARS)?);
    if queued == key && mem.u32(0x0055_bf24)? != u32::MAX {
        return Ok(File::Copying(copying(mem)?));
    }
    Ok(File::Pending)
}

#[derive(Clone, Copy)]
enum Measure {
    Fraction,
    Remaining,
}

pub(super) fn fraction(mem: &dyn GuestMemory, path: u32) -> Result<f32, MemFault> {
    measure(mem, path, Measure::Fraction)
}

/// 0x122db0 converts the remaining weight to whole seconds (four units
/// per second) before multiplying by 1000. CVTTSS2SI yields i32::MIN on
/// overflow, and the final integer multiply wraps.
pub(super) fn remaining_ms(mem: &dyn GuestMemory, path: u32) -> Result<i32, MemFault> {
    let units = measure(mem, path, Measure::Remaining)?;
    let units = if (-2_147_483_648.0..2_147_483_648.0).contains(&units) {
        units as i32
    } else {
        i32::MIN
    };
    Ok((units / 4).wrapping_mul(1000))
}

/// 0x123052 combines the four file contributions in single precision.
/// File weights are XBE data; an exact match with the introduction's path
/// selects its own weight and credits single_player_shared immediately.
fn measure(mem: &dyn GuestMemory, path: u32, mode: Measure) -> Result<f32, MemFault> {
    let read_path = |ptr| mem.cstr(ptr, RECORD_CHARS);
    let scenario = read_path(path)?;
    let requested = file(mem, &scenario)?;
    if requested == File::Failed {
        return Ok(0.0);
    }
    let introduction = scenario == read_path(mem.u32(0x0046_8808)?)?;
    let single = if introduction {
        1.0
    } else {
        file(mem, &read_path(mem.u32(0x0046_8800)?)?)?.shared_fraction()
    };
    let shared = file(mem, &read_path(mem.u32(0x0046_87fc)?)?)?.shared_fraction();
    let menu = file(mem, &read_path(mem.u32(0x0046_8804)?)?)?.shared_fraction();
    let scenario_weight = mem.f32(if introduction {
        0x0045_e320
    } else {
        0x0045_e31c
    })?;
    let single_weight = mem.f32(0x0045_e318)?;
    let shared_weight = mem.f32(0x0045_e314)?;
    let menu_weight = mem.f32(0x0045_e310)?;
    let done = single * single_weight
        + shared * shared_weight
        + menu * menu_weight
        + requested.shared_fraction() * scenario_weight;
    let total = single_weight + shared_weight + menu_weight + scenario_weight;
    if total.is_nan() || total < 0.0 {
        return Ok(1.0);
    }
    Ok(match mode {
        Measure::Fraction => (done / total).clamp(0.0, 1.0),
        Measure::Remaining => total - done,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn cache_keys_use_the_last_component_except_on_installed_map_drives() {
        assert_eq!(
            normalise(br"levels\BSP\..Mission.MAP"),
            br"d:\maps\..mission.map"
        );
        assert_eq!(
            normalise(br"t:\$C\Offer\Mission.map"),
            br"t:\$c\offer\mission.map"
        );
        assert_eq!(normalise(br"W:\Offer\Mission.map"), br"d:\maps\mission.map");
    }

    #[test]
    fn the_campaign_fraction_combines_four_file_states_and_credits_the_intro() {
        let mut m = FakeGuest::new();
        m.map(SLOT_PATHS, SLOTS * SLOT_STRIDE);
        m.map(REQUESTS, map_status::REQUEST_BYTES as u32);
        m.put_u32(map_status::LOCALE, 0);
        m.put_u32(0x0046_8800, 0x1000).put(0x1000, b"single\0");
        m.put_u32(0x0046_87fc, 0x1100).put(0x1100, b"shared\0");
        m.put_u32(0x0046_8804, 0x1200).put(0x1200, b"menu\0");
        m.put_u32(0x0046_8808, 0x1300).put(0x1300, b"intro\0");
        m.put(0x1400, b"levels\\mission\0");
        // Different weights make a missing or exchanged file visible.
        m.put_f32(0x0045_e318, 2.0)
            .put_f32(0x0045_e314, 4.0)
            .put_f32(0x0045_e310, 8.0)
            .put_f32(0x0045_e31c, 16.0)
            .put_f32(0x0045_e320, 32.0);
        m.put(SLOT_PATHS, b"D:\\maps\\MENU.map\0");
        m.put(REQUESTS, b"d:\\maps\\shared.map\0")
            .put_u32(REQUESTS + 0x104, 3);
        m.put(QUEUE, b"d:\\maps\\mission.map\0")
            .put_u32(0x0055_bf24, 1);
        m.put_u32(0x0055_bd04, 11)
            .put_u32(0x0055_bcf8, 1)
            .put_u32(0x0055_bcfc, 4);
        assert_eq!(
            fraction(&m, 0x1400).unwrap(),
            (8.0 + 4.0 + 0.25 * 16.0) / 30.0
        );
        assert_eq!(remaining_ms(&m, 0x1400).unwrap(), 3000);
        assert_eq!(fraction(&m, 0x1300).unwrap(), (2.0 + 4.0 + 8.0) / 46.0);
        m.put(REQUESTS + REQUEST_STRIDE, b"d:\\maps\\mission.map\0")
            .put_u32(REQUESTS + REQUEST_STRIDE + 0x104, 3);
        assert_eq!(fraction(&m, 0x1400).unwrap(), 0.0);
        assert_eq!(remaining_ms(&m, 0x1400).unwrap(), 0);
    }
}
