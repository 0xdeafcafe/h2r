//! The lobby's Quick Options for a variant whose record names a rules
//! script (docs/formats/variants/rules-variants.md, "Quick Options in the lobby";
//! switch [`FEATURE`]).
//!
//! The shared part is [`rows`]: the script's `quick` marks read against
//! the lobby's record, each a label, the current value's text and the
//! values it may take. The pregame panel (`crate::lobby_options`) shows
//! them as "Label: value" lines through [`panel_ids`], in place of the
//! formatter's; `variants.quick` ([`AgentSource`]) reads them. The script
//! is the one the record's block names, when this machine has it
//! (`crate::rules_header::block_script`). A record that names no script
//! has no rows here, and keeps retail's Quick Options.
//!
//! Labels and value texts are ours: a setting's from
//! `rules::settings::TABLE` (`value_label`), an option's from the IR (its
//! label; "On" or "Off", a number, or its enum value's name). A record
//! setting's values are the ones the editor offered for it at the last
//! load of the variant list (`community_variants::last_offered`); before
//! one, it has none. An option's values are its range.
//!
//! The dialog that writes a row (Game Setup's "Quick Options...") is
//! [`page`]; `variants.quick.set` writes one through the same queue.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

use ::rules::Ty;
use ::rules::ir::{Ir, Quick};
use agent_proto::{RpcError, code};
use guest_layout::memory::{GuestMemory, MemFault};
use hooks::{BuildError, Builder};
use runtime::guest::Permissions;
use variants::ext::{self, Ext, Mode};
use variants::record::{GameVariant, NAME_AT, RECORD_SIZE, SettingId};

use crate::ui_kit::ids::{self, Family};
use crate::ui_kit::screen::{SLOT_LEN, SlotTexts};

pub mod page;

/// The switch (`H2_FEATURES=-variant-quick` keeps retail's rows for a
/// script variant too). Part of `lobby-options`, which installs it.
pub const FEATURE: &str = "variant-quick";

/// The panel's rows: the five texts the pregame panel shows
/// (`lobby_options`'s `PANEL_ROWS`, `rules::ir::MAX_QUICK`).
pub const ROWS: usize = ::rules::ir::MAX_QUICK;

/// The rows the dialog shows at once: the settings dialog's
/// (docs/extensions/game/ui-builder-settings-dialog.md, "The settings dialog").
/// Longer lists take turns ([`page::Dialog`]).
pub const DIALOG_ROWS: usize = 8;

/// The most values a row's picker lists: a wider range is offered as a
/// ladder of round values ([`ladder`]).
pub const PICKER_VALUES: usize = 12;

const IDS: Family = ids::family("variant quick");
const _: () = assert!(IDS.len as usize >= ROWS);

static TEXTS: LazyLock<SlotTexts> = LazyLock::new(|| SlotTexts::new(IDS));

/// What a row changes: a record setting, or one of the script's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A `rules::settings::TABLE` row and the record setting it stores on
    /// the script's carrier.
    Setting { index: u16, setting: u32 },
    /// An index into the script's options (`Ir::options`), whose bits are
    /// in the block's 32 option bits (`Ir::option_offsets`).
    Option { index: u16 },
    /// Shared match setting in the variant extension block.
    DayNight,
    /// The hour the match is lit for, in the same block.
    TimeOfDay,
}

/// The hours the dialog's picker offers, beside the one held: the map's own
/// light, then round the clock. More Options and Studio have every hour.
const DIALOG_HOURS: [u8; 9] = [0, 3, 6, 9, 12, 15, 17, 19, 22];
const _: () = assert!(DIALOG_HOURS.len() < PICKER_VALUES);

/// One Quick Options row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickRow {
    pub mark: Mark,
    /// The setting's or the option's name in the script.
    pub name: String,
    /// Our label ("Respawn Time"), or the option's.
    pub label: String,
    /// The current value: the record's, or the option's from the bits.
    pub value: i32,
    /// The current value's text ("5 seconds", "Shotgun", "On").
    pub text: String,
    /// The option's description; a setting has none.
    pub help: Option<String>,
    /// The values it may take, each with its text, in the order offered.
    pub values: Vec<(i32, String)>,
}

impl QuickRow {
    /// The panel's line: "Label: value".
    pub fn line(&self) -> String {
        format!("{}: {}", self.label, self.text)
    }
}

/// The block in effect for a record: the store bundle's when the record
/// is built from one of our entries (`game_variants::inject::bundle_block`,
/// as the lobby's start gate reads it), else its own.
pub fn block_of(record: &GameVariant) -> [u8; ext::LEN] {
    let name = &record.bytes()[NAME_AT..NAME_AT + crate::rules_gate::RECORD_NAME_LEN];
    let engine = record.game_type().engine();
    crate::game_variants::inject::bundle_block(name, engine).unwrap_or(*record.ext_block())
}

/// The last script found, by its prefix: the panel asks at every lobby
/// update, and verifying a blob each time is waste.
static LAST: Mutex<Option<([u8; 8], Arc<Ir>)>> = Mutex::new(None);

/// The script the record's block names (mode 2), when this machine has
/// it. `None` for a record with no script, and for one naming a script
/// this machine lacks: both keep retail's Quick Options.
pub fn script_for(record: &GameVariant) -> Option<Arc<Ir>> {
    let block = block_of(record);
    let script = Ext::in_effect(&block).script;
    if script.mode != Mode::Rules {
        return None;
    }
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((prefix, ir)) = last().as_ref()
        && *prefix == script.prefix
    {
        return Some(Arc::clone(ir));
    }
    // Found without the cache held: the lookup takes the store's lock.
    let ir = Arc::new(crate::rules_header::block_script(&block)?);
    *last() = Some((script.prefix, Arc::clone(&ir)));
    Some(ir)
}

/// The rows of `ir`'s marks over `record`, in the script's order, with
/// the values the editor offered at the last list load.
pub fn rows(record: &GameVariant, ir: &Ir) -> Vec<QuickRow> {
    rows_with(
        record,
        ir,
        crate::community_variants::last_offered().as_ref(),
    )
}

/// [`rows`] with the editor's offer given: `None` gives each setting no
/// values (the panel needs none).
pub fn rows_with(
    record: &GameVariant,
    ir: &Ir,
    offered: Option<&HashMap<u32, Vec<i32>>>,
) -> Vec<QuickRow> {
    marked_rows(record, ir, offered, Ext::in_effect(&block_of(record)).script.options)
}

fn marked_rows(
    record: &GameVariant,
    ir: &Ir,
    offered: Option<&HashMap<u32, Vec<i32>>>,
    bits: u32,
) -> Vec<QuickRow> {
    ir.quick
        .iter()
        .filter_map(|&q| match q {
            Quick::Setting(index) => setting_row(record, index, offered),
            Quick::Option(index) => option_row(ir, index, bits),
        })
        .collect()
}

/// The dialog's rows ([`page`]): the marks, then every option the script
/// leaves unmarked, in declaration order, when they all fit the dialog's
/// [`DIALOG_ROWS`]. Siege marks five of its rows and has two options more
/// (the overtime and the rounds), so its dialog is its whole options page.
/// If the unmarked options would overflow, they stay in More Options.
/// The clock and the hour come after them, on a second page when the first
/// is full. Incursion has no hour row: its expedition starts in the
/// afternoon and runs into the night (`game_render::sky_light_package`), and
/// an hour picked here would take that clock's place. An unmarked script has
/// no rows.
pub fn dialog_rows_with(
    record: &GameVariant,
    ir: &Ir,
    offered: Option<&HashMap<u32, Vec<i32>>>,
) -> Vec<QuickRow> {
    // The dialog owns a snapshot of the active block, including edits
    // queued for the lobby setter that the bundle has yet to receive.
    let ext = record.ext();
    let bits = ext.script.options;
    let mut rows = marked_rows(record, ir, offered, bits);
    if ir.quick.is_empty() {
        return rows;
    }
    let marked = |i: u16| ir.quick.iter().any(|q| matches!(q, Quick::Option(m) if *m == i));
    let rest: Vec<QuickRow> = (0..ir.options.len())
        .filter_map(|i| u16::try_from(i).ok())
        .filter(|&i| !marked(i))
        .filter_map(|i| option_row(ir, i, bits))
        .collect();
    if rows.len() + rest.len() <= DIALOG_ROWS {
        rows.extend(rest);
    }
    // After every row of the script's own. The five-line pregame panel
    // still shows just the marks.
    let enabled = ext.day_night;
    rows.push(QuickRow {
        mark: Mark::DayNight,
        name: "day_night".into(),
        label: "Day-night cycle".into(),
        value: i32::from(enabled),
        text: if enabled { "On" } else { "Map default" }.into(),
        help: Some("Run the map clock for this match. Use Dynamic lighting to see the sky change.".into()),
        values: vec![(0, "Map default".into()), (1, "On".into())],
    });
    if ir.header.game_type != ::rules::types::Type::Incursion {
        rows.push(time_of_day_row(ext.time_of_day));
    }
    rows
}

fn time_of_day_row(hour: u8) -> QuickRow {
    let mut hours = DIALOG_HOURS.to_vec();
    if !hours.contains(&hour) {
        hours.push(hour);
        hours.sort_unstable();
    }
    let text = crate::variant_page::time_choice;
    QuickRow {
        mark: Mark::TimeOfDay,
        name: "time_of_day".into(),
        label: "Time of day".into(),
        value: i32::from(hour),
        text: text(hour),
        help: Some(
            "The hour this match is lit for. Use Dynamic lighting to see it: Retail lighting keeps the map's baked \
             light."
                .into(),
        ),
        values: hours.into_iter().map(|h| (i32::from(h), text(h))).collect(),
    }
}

/// The values a picker lists for a row holding `current`: all of
/// `values` when they are at most [`PICKER_VALUES`], else a ladder of
/// them: the first, the last, the one held and each multiple of the
/// smallest round step that keeps the list that short (Siege's phase
/// time, 60 to 600 seconds, is offered a minute apart). The order is
/// `values`'s own.
pub fn ladder(values: &[(i32, String)], current: i32) -> Vec<(i32, String)> {
    if values.len() <= PICKER_VALUES {
        return values.to_vec();
    }
    const STEPS: [i32; 12] = [2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600];
    let (first, last) = (values[0].0, values[values.len() - 1].0);
    let kept = |step: i32| -> Vec<(i32, String)> {
        values
            .iter()
            .filter(|(v, _)| *v == first || *v == last || *v == current || v % step == 0)
            .cloned()
            .collect()
    };
    STEPS
        .into_iter()
        .map(&kept)
        .find(|k| k.len() <= PICKER_VALUES)
        .unwrap_or_else(|| kept(i32::MAX))
}

fn setting_row(
    record: &GameVariant,
    index: u16,
    offered: Option<&HashMap<u32, Vec<i32>>>,
) -> Option<QuickRow> {
    use ::rules::settings::{row_at, value_label};
    // A script-index record can expose only common settings.
    let row = row_at(index)?;
    let setting = row.setting(u8::try_from(record.game_type().engine()).ok()?)?;
    let value = record.get(SettingId(setting))?;
    let mut values: Vec<(i32, String)> = Vec::new();
    for &v in offered.and_then(|o| o.get(&setting)).into_iter().flatten() {
        if !values.iter().any(|(seen, _)| *seen == v) {
            values.push((v, value_label(index, v)));
        }
    }
    Some(QuickRow {
        mark: Mark::Setting { index, setting },
        name: row.name.into(),
        label: row.label.into(),
        value,
        text: value_label(index, value),
        help: None,
        values,
    })
}

fn option_row(ir: &Ir, index: u16, bits: u32) -> Option<QuickRow> {
    let i = usize::from(index);
    let o = ir.options.get(i)?;
    let name = ir.option_name(i).to_string();
    let value = ir.option_value(bits, &name)?;
    let names = ir.option_values(i);
    let text = |v: i32| match o.ty {
        Ty::Bool => (if v != 0 { "On" } else { "Off" }).to_string(),
        Ty::Enum(_) => usize::try_from(v - o.lo)
            .ok()
            .and_then(|p| names.get(p))
            .map_or_else(|| v.to_string(), |n| n.to_string()),
        _ => v.to_string(),
    };
    let string = |s: u16| ir.strings.get(usize::from(s)).cloned();
    Some(QuickRow {
        mark: Mark::Option { index },
        label: string(o.label).unwrap_or_else(|| name.clone()),
        name,
        value,
        text: text(value),
        help: o.description.and_then(string),
        values: (o.lo..=o.hi).map(|v| (v, text(v))).collect(),
    })
}

/// The panel's lines for `record`: `None` when it names no script this
/// machine has (retail's rows stay), else one line a mark, in order (none
/// for a script with no marks).
pub fn lines(record: &GameVariant) -> Option<Vec<String>> {
    let ir = script_for(record)?;
    Some(
        rows_with(record, &ir, None)
            .iter()
            .map(QuickRow::line)
            .collect(),
    )
}

/// Whether the switch is on: [`build`] ran and gave the texts their page.
pub fn installed() -> bool {
    TEXTS.base.load(Ordering::SeqCst) != 0
}

/// Gives the texts a guest page and the locale source that serves them.
/// `lobby_options` calls it when [`FEATURE`] is on.
pub fn build(b: &mut Builder) -> Result<(), BuildError> {
    let len = (IDS.len * SLOT_LEN).next_multiple_of(0x1000);
    let base = b.guest_alloc(len, Permissions::RW)?;
    TEXTS.base.store(base, Ordering::SeqCst);
    b.locale().source("variant quick", |id| TEXTS.address(id));
    Ok(())
}

/// The ids of the panel's lines for the record at `variant` (the panel
/// update's argument), with their texts written: `None` with the switch
/// off, for a record that cannot be read and for one with no script on
/// this machine. Every slot is written again each time, so a snapshot's
/// page never shows another run's text.
pub fn panel_ids(m: &mut dyn GuestMemory, variant: u32) -> Result<Option<Vec<u32>>, MemFault> {
    if !installed() || variant == 0 {
        return Ok(None);
    }
    let mut raw = [0u8; RECORD_SIZE];
    m.read(variant, &mut raw)?;
    let Ok(record) = GameVariant::from_bytes(&raw) else {
        return Ok(None);
    };
    let Some(lines) = lines(&record) else {
        return Ok(None);
    };
    let ids = lines
        .iter()
        .take(ROWS)
        .enumerate()
        .map(|(i, line)| TEXTS.set(i as u32, line))
        .collect();
    TEXTS.rewrite_all();
    TEXTS.write(m)?;
    Ok(Some(ids))
}

// ---- the agent's view ----

/// `variants.quick` (`agent::variants`) over the lobby's variant
/// (`pause_change_map::lobby_variant`).
pub struct AgentSource;

impl agent::variants::Source for AgentSource {
    fn quick(&self, m: &dyn GuestMemory) -> Result<agent::variants::Quick, RpcError> {
        let record = crate::pause_change_map::lobby_variant(m)
            .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "no lobby variant to read"))?;
        Ok(quick_of(
            &record,
            script_for(&record).as_deref(),
            installed(),
        ))
    }
    fn set(&self, m: &dyn GuestMemory, slot: u8, value: i32) -> Result<agent::variants::Ticket, RpcError> {
        page::agent_set(m, slot, value)
    }
    fn outcome(&self, ticket: agent::variants::Ticket) -> Option<Result<(), RpcError>> {
        page::agent_outcome(ticket)
    }
}

/// The wire form of `record`'s Quick Options with `ir` its script;
/// `on`: the switch is on.
pub fn quick_of(record: &GameVariant, ir: Option<&Ir>, on: bool) -> agent::variants::Quick {
    use agent::variants as wire;
    let script = ir.map(|ir| wire::Script {
        name: ir.header.name.clone(),
        hash: ir.id().0.iter().map(|b| format!("{b:02x}")).collect(),
    });
    let rows = ir.map(|ir| rows(record, ir)).unwrap_or_default();
    wire::Quick {
        variant: record.name(),
        engine: record.game_type().engine(),
        shown: on && ir.is_some(),
        script,
        rows: rows
            .into_iter()
            .enumerate()
            .map(|(slot, r)| wire::Row {
                slot: slot as u8,
                kind: match r.mark {
                    Mark::Setting { .. } | Mark::DayNight | Mark::TimeOfDay => wire::Kind::Setting,
                    Mark::Option { .. } => wire::Kind::Option,
                },
                line: r.line(),
                name: r.name,
                label: r.label,
                value: r.value,
                text: r.text,
                help: r.help,
                values: r
                    .values
                    .into_iter()
                    .map(|(value, text)| wire::Choice { value, text })
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::rules::ir::OptionValue;

    fn superbounce() -> (Ir, GameVariant) {
        let ir = ::rules::compile(::rules::builtin::SUPERBOUNCE).unwrap();
        let record = variants::portable::record_for(&ir, &[]).unwrap();
        (ir, record)
    }

    /// Superbounce marks `respawn_time, starting_weapon, shields,
    /// bounce_points, suicide_costs`: three settings read from the record's
    /// fields and two options read from its block's bits, in that order,
    /// with our labels and texts and the values each may take.
    #[test]
    fn rows_read_settings_and_options_from_the_record() {
        let (ir, mut record) = superbounce();
        record.set(SettingId(17), 5).unwrap();
        record.set(SettingId(89), 9).unwrap();
        record.set(SettingId(19), 1).unwrap();
        let mut e = record.ext();
        e.script.options = ir
            .pack_options(&[
                ("bounce_points".into(), OptionValue::Int(3)),
                ("suicide_costs".into(), OptionValue::Bool(false)),
            ])
            .unwrap();
        record.set_ext(&e).unwrap();
        let offered = HashMap::from([
            (17, vec![0, 3, 5, 3, 10]),
            (89, vec![3, 4, 9]),
            (19, vec![0, 1, 2]),
        ]);

        let rows = rows_with(&record, &ir, Some(&offered));
        let lines: Vec<String> = rows.iter().map(QuickRow::line).collect();
        assert_eq!(
            lines,
            [
                "Respawn Time: 5 seconds",
                "Starting Weapon: Shotgun",
                "Shields: None",
                "Bounce points: 3",
                "Suicide penalty: Off",
            ]
        );
        let at = |n: &str| ::rules::settings::named(n).unwrap().0;
        assert_eq!(
            rows.iter().map(|r| r.mark).collect::<Vec<_>>(),
            [
                Mark::Setting {
                    index: at("respawn_time"),
                    setting: 17
                },
                Mark::Setting {
                    index: at("starting_weapon"),
                    setting: 89
                },
                Mark::Setting {
                    index: at("shields"),
                    setting: 19
                },
                Mark::Option { index: 1 },
                Mark::Option { index: 0 },
            ]
        );
        // The editor's values, once each, in its order.
        assert_eq!(
            rows[0].values,
            [
                (0, "0 seconds".to_string()),
                (3, "3 seconds".to_string()),
                (5, "5 seconds".to_string()),
                (10, "10 seconds".to_string())
            ]
        );
        assert_eq!(rows[2].values[2], (2, "Overshields".to_string()));
        // An option's values are its range; its help its description.
        assert_eq!(rows[3].values.len(), 6);
        assert_eq!(rows[3].values[3], (3, "3".to_string()));
        assert_eq!(
            rows[4].values,
            [(0, "Off".to_string()), (1, "On".to_string())]
        );
        assert!(rows[0].help.is_none());
        assert_eq!(
            rows[3].help.as_deref(),
            Some("Points for each superbounce, times its place in the chain")
        );
        // With no offer a setting has no values; the texts stand.
        let bare = rows_with(&record, &ir, None);
        assert!(bare[..3].iter().all(|r| r.values.is_empty()));
        assert_eq!(bare.iter().map(QuickRow::line).collect::<Vec<_>>(), lines);
    }

    /// The record names its script by prefix, so the lines come from the
    /// record alone; the wire form carries the rows by slot.
    #[test]
    fn the_record_finds_its_script_and_the_wire_lists_its_rows() {
        let (ir, record) = superbounce();
        assert_eq!(script_for(&record).unwrap().id(), ir.id());
        assert_eq!(lines(&record).unwrap().len(), ir.quick.len());
        let q = quick_of(&record, Some(&ir), true);
        assert!(q.shown);
        assert_eq!(q.variant, "Superbounce");
        assert_eq!(q.script.as_ref().unwrap().name, "Superbounce");
        assert_eq!(q.rows.len(), 5);
        assert_eq!(q.rows[3].kind, agent::variants::Kind::Option);
        assert_eq!(q.rows[4].slot, 4);
        assert!(!quick_of(&record, Some(&ir), false).shown);
        let none = quick_of(&record, None, true);
        assert!(!none.shown && none.rows.is_empty() && none.script.is_none());
    }

    /// Siege's dialog is its whole options page: its five marks, then the
    /// two options it leaves unmarked, each with its label, its value and
    /// its description. The panel keeps the five marks. Superbounce has
    /// more unmarked options than fit, so it shows the marks and clock. A
    /// script with no marks has no rows.
    #[test]
    fn the_dialog_lists_every_option_of_a_script_whose_options_fit() {
        let ir = ::rules::compile(::rules::builtin::SIEGE).unwrap();
        let record = variants::portable::record_for(&ir, &[]).unwrap();
        let rows = dialog_rows_with(&record, &ir, None);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "respawn_time",
                "wave_time",
                "phase_time",
                "capture_time",
                "sites",
                "overtime_time",
                "round_count",
                "day_night",
                "time_of_day"
            ]
        );
        assert_eq!(rows_with(&record, &ir, None).len(), 5);
        assert_eq!(lines(&record).unwrap().len(), 5);
        // Every option is in the dialog once, at its default.
        for (i, o) in ir.options.iter().enumerate() {
            let name = ir.option_name(i);
            let row = rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(row.mark, Mark::Option { index: i as u16 });
            assert_eq!(row.value, o.default, "{name}");
            assert!(row.help.as_deref().is_some_and(|h| !h.is_empty()), "{name}");
            assert_eq!(row.values.len(), (o.hi - o.lo + 1) as usize, "{name}");
        }
        assert_eq!(rows[6].line(), "Rounds: 2");

        let (ir, record) = superbounce();
        assert!(ir.options.len() > DIALOG_ROWS);
        let mut dialog = dialog_rows_with(&record, &ir, None);
        let time = dialog.pop().unwrap();
        assert_eq!((time.mark, time.line().as_str()), (Mark::TimeOfDay, "Time of day: As the Map"));
        assert!(time.values.len() <= PICKER_VALUES);
        assert_eq!(dialog.pop().unwrap().mark, Mark::DayNight);
        assert_eq!(dialog, rows_with(&record, &ir, None));
        // An hour the picker lacks is offered while it is held, in its place.
        let held = time_of_day_row(17 + 1);
        assert_eq!(held.text, "18:00");
        assert!(held.values.is_sorted() && held.values.contains(&(18, "18:00".into())));
        let ir = ::rules::compile(::rules::builtin::SLAYER).unwrap();
        let record = variants::portable::record_for(&ir, &[]).unwrap();
        assert!(dialog_rows_with(&record, &ir, None).is_empty());
    }

    /// A short list is offered whole. A wide range is a ladder of round
    /// values with its ends and the value held: Siege's phase time a
    /// minute apart, its capture time five seconds apart, its respawn
    /// wave from 3 seconds in fives.
    #[test]
    fn a_wide_range_is_offered_as_a_ladder() {
        let range = |lo: i32, hi: i32| -> Vec<(i32, String)> { (lo..=hi).map(|v| (v, v.to_string())).collect() };
        let picked = |lo, hi, current| -> Vec<i32> { ladder(&range(lo, hi), current).into_iter().map(|(v, _)| v).collect() };
        assert_eq!(picked(1, 8, 2), (1..=8).collect::<Vec<_>>());
        assert_eq!(picked(60, 600, 180), [60, 120, 180, 240, 300, 360, 420, 480, 540, 600]);
        assert_eq!(picked(5, 60, 15), [5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60]);
        assert_eq!(picked(3, 30, 10), [3, 5, 10, 15, 20, 25, 30]);
        // A value off the ladder is kept in its place while it is held.
        assert_eq!(picked(3, 30, 7), [3, 5, 7, 10, 15, 20, 25, 30]);
        assert!(picked(0, 100_000, 1).len() <= PICKER_VALUES);
        // Every option of Siege's is offered in at most a picker's rows.
        let ir = ::rules::compile(::rules::builtin::SIEGE).unwrap();
        let record = variants::portable::record_for(&ir, &[]).unwrap();
        for row in dialog_rows_with(&record, &ir, None).iter().filter(|r| matches!(r.mark, Mark::Option { .. })) {
            let offered = ladder(&row.values, row.value);
            assert!((2..=PICKER_VALUES).contains(&offered.len()), "{}: {offered:?}", row.name);
            assert!(offered.iter().any(|(v, _)| *v == row.value), "{}", row.name);
        }
    }
}
