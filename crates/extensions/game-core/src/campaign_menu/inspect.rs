//! The shared player-one menu channel, read at an agent tick boundary.
use guest_layout::GuestMemory;
use guest_layout::datum::{DatumArray, layout::ACTIVE_COUNT};
use guest_layout::view::ui;
use serde_json::{Value, json};

use super::home::{self, Entry};
use super::{
    INFO_IDS, INFO_ROOM, MAX_ROWS, PREPARED, Picker, SCREEN, State, card_picture, options,
};
use crate::campaigns::OptionsRequest;
use crate::layout_glue::ReadGm;
use crate::ui_kit::lifecycle::{focused_row_handle, window_object};

pub fn inspect(m: &dyn GuestMemory) -> Value {
    let Some(s) = PREPARED
        .get()
        .filter(|_| super::REGION.load(super::Ordering::SeqCst) != 0)
    else {
        return json!({"installed": false});
    };
    let channel = window_object(5, crate::ui_watch::SHARED).unwrap();
    let screen = m.u32(channel + 8).unwrap_or(0);
    let vt = (screen != 0).then(|| m.u32(screen).ok()).flatten();
    inspect_menu(
        m,
        s,
        channel,
        screen,
        vt.and_then(crate::list_class::layout_screen),
    )
}

/// The options request actually constructed after the pick. Store only scalar
/// arguments: the request itself lives on the guest stack.
pub fn observe_options_request(m: &dyn GuestMemory, s: &State, esp: u32) {
    let mut pick = s.selection.pick.lock().unwrap_or_else(|e| e.into_inner());
    let Some(pick) = pick.as_mut().filter(|p| p.request.is_none()) else {
        return;
    };
    let arg = |n: u32| m.u32(esp.wrapping_add(4 + n * 4));
    if let (Ok(mask), Ok(window), Ok(slot), Ok(loader)) = (arg(0), arg(1), arg(2), arg(3))
        && matches!(loader, super::OPTIONS_LOADER | super::LEVEL_SELECT_LOADER)
    {
        pick.request = Some(OptionsRequest {
            mask: mask as u16,
            window,
            slot,
            loader,
        });
    }
}

fn inspect_menu(
    m: &dyn GuestMemory,
    s: &State,
    channel: u32,
    screen: u32,
    layout: Option<&str>,
) -> Value {
    let dialog = crate::ui_watch::dialog(&ReadGm(m));
    let id = (screen != 0)
        .then(|| m.u16(screen.wrapping_add(0x70)).ok())
        .flatten();
    let page = match (dialog, layout, screen, id) {
        (Some(_), _, _, _) => "dialog",
        (None, Some(SCREEN), _, _) => "picker",
        (None, Some(home::SCREEN), _, _) => "home",
        (None, Some(crate::h1_options::CAMPAIGN_SCREEN), _, _) => "sandbox",
        (None, Some(super::rally_screen::SCREEN), _, _) => "rally",
        (None, Some(crate::skulls_screen::SCREEN), _, _) => "skulls",
        (None, Some(crate::skulls_screen::start::SCREEN), _, _) => "review",
        (None, _, 0, _) => "other",
        (None, _, _, Some(0xda)) => "options",
        (None, _, _, Some(0x0b)) => "levels",
        (None, _, _, Some(0x0c)) => "difficulty",
        _ => "other",
    };
    let key = |id| s.key_of_campaign(id).unwrap_or("halo2");
    let list = screen.wrapping_add(ui::LIST);
    let games = Picker::new(&s.built);
    let entries = (page == "home").then(|| home::entries(s, &games));
    let rally = (page == "rally").then(super::rally::page);
    let rows: Vec<String> = if let Some(entries) = &entries {
        entries
            .iter()
            .map(|entry| match entry {
                Entry::Resume(i, _) => format!("resume.{}", key(games.rows[*i].0)),
                Entry::New | Entry::CreateProfile => "new_campaign".into(),
                Entry::Coop => "co_op".into(),
            })
            .collect()
    } else if page == "picker" {
        games
            .rows
            .iter()
            .map(|(id, _)| key(*id).to_owned())
            .chain(s.selection.refused.iter().map(|r| format!("refused.{}", r.name)))
            .take(MAX_ROWS)
            .collect()
    } else if let Some(rally) = &rally {
        (0..rally.count())
            .map(|i| {
                if i == 0 {
                    "mission_start".into()
                } else {
                    format!("rally.{i}")
                }
            })
            .collect()
    } else if page == "skulls" {
        std::iter::once("sandbox".into())
            .chain(
                crate::skulls::by_tier()
                    .into_iter()
                    .map(|i| crate::skulls::SKULLS[i].key.to_owned()),
            )
            .collect()
    } else if page == "sandbox" {
        std::iter::once("review".into())
            .chain(
                crate::h1_options::CAMPAIGN
                    .iter()
                    .map(|row| row.def.key.to_owned()),
            )
            .collect()
    } else if page == "review" {
        vec!["play".into()]
    } else if page == "options" {
        (0..4)
            .map_while(|row| options::label(options::action(m, list, row).ok()??))
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    let focus = if rows.is_empty() {
        None
    } else {
        focused_row_handle(m, channel, list).map(|row| usize::from(row as u16))
    }
    .filter(|&r| r < rows.len());
    let selected = matches!(
        page,
        "options" | "levels" | "difficulty" | "rally" | "skulls" | "sandbox" | "review"
    )
    .then(|| key(s.selection.campaign()));
    let caption = |id| {
        let rect = if entries.is_some() {
            super::home::view().description().rect
        } else {
            crate::skulls_menu::DESCRIPTION_TEXT.rect
        };
        crate::ui_audit::pane_text_at(m, screen, rect)
            .or_else(|| crate::layout_glue::string_address(id).and_then(|at| card_description(m, at)))
    };
    let card = focus.and_then(|row| {
        if let Some(entry) = entries.as_ref().and_then(|v| v.get(row)) {
            let description = caption(entry.ids().1);
            let saved = match entry { Entry::Resume(_,run)=>Some(run), _=>None };
            return Some(json!({"description":description, "picture_datum":entry.picture(s,&games),
                "save":saved,"details":saved.map(crate::campaign_info::resume_detail)}));
        }
        if let Some(rally) = &rally {
            let (name, description) = rally.choice(row)?;
            return Some(json!({"level":rally.mission, "name":name,
                "description":description, "picture_datum":rally.picture}));
        }
        if page != "picker" { return None; }
        let id = games.campaign(row as i16)?;
        let description = caption(INFO_IDS.id(row as u32));
        let seen = s.selection.seen();
        let store = super::STORE.get().map(|store| store.as_ref());
        let infos = crate::campaign_info::infos_with_data(&s.built, &games.rows, &s.progress,
            &seen.profiles,
            Some(&s.retail_info()), store);
        let stats = infos.get(row).map(super::stats::campaign);
        Some(json!({"description": description, "picture_datum": card_picture(s, id), "stats": stats}))
    });
    let pick = matches!(page, "home" | "picker" | "options" | "levels")
        .then(|| *s.selection.pick.lock().unwrap_or_else(|e| e.into_inner()))
        .flatten();
    let list_state = match page {
        "options" => Some(list_state(m, screen, ui::CAMPAIGN_OPTIONS_PRESS)),
        "home" | "picker" | "rally" | "skulls" | "sandbox" | "review" => {
            Some(list_state(m, screen, ui::CONTROLS_PRESS))
        }
        _ => None,
    };
    // The campaign the level lists follow on any page (the lobby's Select
    // Level is a dialog, so `game` is null there).
    let shown = key(s.selection.campaign());
    json!({"installed": true, "page": page, "game": selected, "selected": shown,
        "rows": rows, "focused_row": focus, "focused": focus.and_then(|i| rows.get(i)),
        "pick": pick, "list": list_state, "card": card})
}

fn card_description(m: &dyn GuestMemory, at: u32) -> Option<String> {
    let bytes = m.cstr(at, INFO_ROOM - 1).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    // An unused string slot still holds its all-space placeholder.
    (!text.trim().is_empty()).then_some(text)
}

fn list_state(m: &dyn GuestMemory, screen: u32, press_offset: u32) -> Value {
    let list = ui::Screen::at(screen).list();
    let array = list.rows(m).ok().filter(|&p| p != 0);
    let row_count = array.and_then(|p| DatumArray::at(p).header_field(m, ACTIVE_COUNT).ok());
    let items = crate::speaker_row::children(&ReadGm(m), list.addr);
    let press = list.press(press_offset);
    json!({
        "screen": screen, "handler": list.addr, "row_array": array, "row_count": row_count,
        "children": items, "press_record": press.addr, "press_target": press.target(m).ok(),
        "press_function": press.function(m).ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn shows_the_pick_request_and_the_options_list_as_built() {
        use crate::campaign_menu::PickerRows;
        use crate::list_class::Rows;
        use std::sync::Arc;

        let state = Arc::new(super::super::tests::state());
        let picker = PickerRows::new(Arc::clone(&state), None);
        let mut m = FakeGuest::new();
        let (channel, screen, stack) = (0x1000, 0x2000, 0x3000);
        m.map(screen, 0x1000);
        let home = inspect_menu(&m, &state, channel, screen, Some(home::SCREEN));
        assert_eq!(home["page"], "home");
        assert_eq!(home["rows"], json!(["new_campaign", "co_op"]));
        let rally = inspect_menu(
            &m,
            &state,
            channel,
            screen,
            Some(super::super::rally_screen::SCREEN),
        );
        assert_eq!(rally["page"], "rally");
        assert_eq!(rally["rows"], json!(["mission_start"]));
        let setup = inspect_menu(
            &m,
            &state,
            channel,
            screen,
            Some(crate::skulls_screen::SCREEN),
        );
        assert_eq!(setup["page"], "skulls");
        assert_eq!(setup["rows"][0], "sandbox");
        assert_eq!(
            setup["rows"].as_array().unwrap().len(),
            1 + crate::skulls::TOTAL
        );
        let sandbox = inspect_menu(
            &m,
            &state,
            channel,
            screen,
            Some(crate::h1_options::CAMPAIGN_SCREEN),
        );
        assert_eq!(sandbox["page"], "sandbox");
        assert_eq!(sandbox["rows"].as_array().unwrap().len(), 9);
        assert_eq!(sandbox["rows"][0], "review");
        assert_eq!(sandbox["rows"][3], "game.sandbox.physics");
        assert_eq!(sandbox["rows"][8], "game.sandbox.characters");
        assert_eq!(
            sandbox["list"]["press_record"],
            screen + ui::LIST + ui::CONTROLS_PRESS
        );
        let start = inspect_menu(
            &m,
            &state,
            channel,
            screen,
            Some(crate::skulls_screen::start::SCREEN),
        );
        assert_eq!(start["page"], "review");
        assert_eq!(start["rows"], json!(["play"]));
        let before = inspect_menu(&m, &state, channel, screen, Some(SCREEN));
        assert!(before["pick"].is_null());
        assert_eq!(
            before["list"]["press_record"],
            screen + ui::LIST + ui::CONTROLS_PRESS
        );
        let _ = picker.press(1);
        let pick = inspect_menu(&m, &state, channel, screen, Some(SCREEN));
        assert_eq!(pick["pick"], json!({"campaign": 1, "request": null}));

        let loader = super::super::OPTIONS_LOADER;
        m.put_u32(stack + 4, 1)
            .put_u32(stack + 8, 5)
            .put_u32(stack + 12, 4)
            .put_u32(stack + 16, 0x5000);
        observe_options_request(&m, &state, stack);
        assert!(
            inspect_menu(&m, &state, channel, screen, Some(SCREEN))["pick"]["request"].is_null()
        );
        m.put_u32(stack + 16, loader);
        observe_options_request(&m, &state, stack);

        m.put_u32(screen + 0x70, 0xda);
        let list = ui::Screen::at(screen).list();
        let array = DatumArray::at(0x4000);
        let press = list.press(ui::CAMPAIGN_OPTIONS_PRESS);
        let [a, b, c] = [0, 1, 2].map(|i| list.item(i).addr);
        m.put_u32(list.addr + 0x70, array.addr)
            .put_u32(array.addr + ACTIVE_COUNT, 4)
            .put_u32(list.addr + 0x14, a)
            .put_u32(a + 0x18, b)
            .put_u32(b + 0x18, c)
            .put_u32(press.addr + 0x10, list.addr)
            .put_u32(
                press.addr + 0x14,
                guest_layout::points::CAMPAIGN_OPTION_CHOSEN.base,
            );
        let menu = inspect_menu(&m, &state, channel, screen, None);
        assert_eq!(
            menu["pick"]["request"],
            json!({"mask": 1, "window": 5, "slot": 4, "loader": loader})
        );
        assert_eq!(menu["list"]["row_count"], 4);
        assert_eq!(menu["list"]["children"], json!([a, b, c]));
        assert_eq!(menu["list"]["press_record"], press.addr);
        assert_eq!(menu["list"]["press_target"], list.addr);
        assert_eq!(
            menu["list"]["press_function"],
            guest_layout::points::CAMPAIGN_OPTION_CHOSEN.base
        );

        state.selection.set_seen(Default::default());
        assert!(inspect_menu(&m, &state, channel, screen, Some(SCREEN))["pick"].is_null());
    }

    #[test]
    fn reports_focused_game_then_the_chosen_games_actions() {
        let s = super::super::tests::state();
        let mut m = FakeGuest::new();
        let (ch, screen, item) = (0x1000, 0x2000, 0x3000);
        m.map(ch, 0x1000).map(screen, 0x1000).map(item, 0x1000);
        m.put_u32(ch + 0x34, item)
            .put_u32(item + 0x10, screen + ui::LIST);
        m.set_u16(item + 0x70, 1).unwrap();
        let picker = inspect_menu(&m, &s, ch, screen, Some(SCREEN));
        assert_eq!(picker["focused"], "halo2");
        assert!(picker["game"].is_null());
        assert!(picker["card"]["description"].is_null());
        assert!(picker["card"]["picture_datum"].is_null());
        assert_eq!(picker["card"]["stats"][0], "Bungie");
        assert_eq!(picker["card"]["stats"][1], "2004");
        let datum = 0xe7ab_0021u32;
        s.cards
            .lock()
            .unwrap()
            .insert(super::super::picker_art::TWO.into(), datum);
        let picker = inspect_menu(&m, &s, ch, screen, Some(SCREEN));
        assert_eq!(picker["card"]["picture_datum"], json!(datum));
        s.selection.set(2);
        m.put_u32(screen + 0x70, 0xda);
        let array = guest_layout::datum::DatumArray::at(0x4000);
        m.map(array.addr, 0x1000)
            .put_u32(screen + ui::LIST + 0x70, array.addr);
        array
            .initialize_contiguous(&mut m, 0x4100, 4, 4, 2, 0)
            .unwrap();
        array.make_valid(&mut m).unwrap();
        for id in [5, 6, 4] {
            let row = array.new_datum(&mut m).unwrap().unwrap();
            let at = array.element_addr(&m, i32::from(row.index())).unwrap();
            m.set_u16(at + 2, id).unwrap();
        }
        let menu = inspect_menu(&m, &s, ch, screen, None);
        assert_eq!(menu["page"], "options");
        assert_eq!(menu["game"], "halo1");
        assert_eq!(menu["rows"], json!(["new_game", "select_level", "co_op"]));
        assert_eq!(menu["focused"], "select_level");
        assert!(menu["card"].is_null());
    }

    #[test]
    fn card_inspection_reads_only_the_served_description() {
        let at = 0x1000;
        let mut m = FakeGuest::new();
        m.map(at, INFO_ROOM as u32);
        let placeholder = " ".repeat(INFO_ROOM - 1);
        m.write(at, &super::super::served(&placeholder)).unwrap();
        assert_eq!(card_description(&m, at), None);
        assert_eq!(card_description(&m, 0), None);

        let text = "Une alliance brisée. Le combat continue.";
        m.write(at, &super::super::served(text)).unwrap();
        assert_eq!(card_description(&m, at).as_deref(), Some(text));
    }
}
