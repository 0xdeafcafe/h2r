//! Rally selection shares Level Select's list, picture and input handling.
//! The mission supplies the extra starts in exactly the order used by choose.
use super::rally::START;
use crate::list_class::{ListClass, Rows};
use crate::ui::Chosen;
use crate::ui_kit::spec::{Describe, Press, RowSpec, ScreenSpec};
use crate::ui_kit::text_fit;
use guest_layout::GuestMemory;
use std::sync::Arc;

pub const SCREEN: &str = "campaign-rally";
/// Includes the opening of the mission at row zero.
pub const MAX_POINTS: usize = 16;
const TITLE: &str = "Rally Point";
const IDS: crate::ui_kit::ids::Family = crate::ui_kit::ids::family("campaign rally");
const TITLE_ID: u32 = IDS.id(0);

fn label(row: usize) -> u32 {
    IDS.id(1 + row as u32)
}

fn detail(row: usize) -> u32 {
    IDS.id(1 + MAX_POINTS as u32 + row as u32)
}

pub(super) fn strings(out: &mut Vec<(u32, &'static str)>, placeholder: &'static str) {
    out.push((TITLE_ID, TITLE));
    for i in 0..MAX_POINTS {
        out.push((label(i), placeholder));
        out.push((detail(i), placeholder));
    }
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub mission: String,
    pub picture: Option<u32>,
    /// Mid-mission starts only, each with a name and a short description.
    pub points: Vec<(String, String)>,
}

impl Page {
    pub(super) fn count(&self) -> usize {
        (1 + self.points.len()).min(MAX_POINTS)
    }

    pub(super) fn choice(&self, row: usize) -> Option<(String, String)> {
        let (name, description) = match row {
            0 if self.points.is_empty() => (
                START,
                "Play from the beginning. No other rally points are available.",
            ),
            0 => (START, "Play the entire mission from the beginning."),
            _ if row < self.count() => {
                let (name, description) = &self.points[row - 1];
                (name.as_str(), description.as_str())
            }
            _ => return None,
        };
        Some((
            text_fit::line(name, text_fit::ROW),
            text_fit::paragraph(description, text_fit::SUMMARY, 4).replace('\n', " "),
        ))
    }
}

pub fn class() -> Option<ListClass> {
    super::PREPARED.get()?;
    Some(Arc::new(RallyRows { sample: None }).class())
}

pub fn sample() -> RallyRows {
    RallyRows {
        sample: Some(Page {
            mission: "The Silent Cartographer".into(),
            ..Page::default()
        }),
    }
}

pub struct RallyRows {
    sample: Option<Page>,
}

impl RallyRows {
    pub fn class(self: Arc<Self>) -> ListClass {
        crate::skulls_menu::level_select_list(
            ListClass::with_rows("campaign-rally-screen", SCREEN, self),
            super::stats::LIST,
        )
        .description(crate::skulls_menu::DESCRIPTION_TEXT)
        .picture(super::PICTURE)
        .panel(super::stats::panel_for(SCREEN, 3))
        .footer(crate::skulls_menu::REVIEW_FOOTER_ID)
    }

    fn page(&self) -> Page {
        self.sample.clone().unwrap_or_else(super::rally::page)
    }

    fn index(&self, row: i16) -> Option<usize> {
        let i = usize::try_from(row).ok()?;
        (i < self.count()).then_some(i)
    }
}

impl Rows for RallyRows {
    fn title(&self) -> u32 {
        TITLE_ID
    }

    fn title_text(&self) -> Option<String> {
        Some(TITLE.into())
    }

    fn count(&self) -> usize {
        self.page().count()
    }

    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        self.index(row)
            .map(|i| vec![(0, label(i))])
            .unwrap_or_default()
    }

    fn description(&self, row: i16) -> Option<u32> {
        self.index(row).map(detail)
    }

    fn text(&self, id: u32) -> Option<String> {
        if id == TITLE_ID {
            return self.title_text();
        }
        if let Some(slot) = id
            .checked_sub(label(0))
            .filter(|&n| n < 2 * MAX_POINTS as u32)
        {
            let slot = slot as usize;
            let (name, description) = self.page().choice(slot % MAX_POINTS)?;
            return Some(if slot < MAX_POINTS { name } else { description });
        }
        super::fixed_text(id)
    }

    fn prepare_picture(&self, _: &dyn GuestMemory, _: u32) -> Option<u32> {
        Some(self.page().picture.unwrap_or(u32::MAX))
    }

    fn picture(&self, row: i16) -> Option<u32> {
        self.index(row)?;
        Some(self.page().picture.unwrap_or(u32::MAX))
    }

    fn focused_panel(&self, row: i16) -> Option<Vec<String>> {
        let i = self.index(row)?;
        let page = self.page();
        Some(vec![
            "Starting point".into(),
            format!("{} of {}", i + 1, page.count()),
            text_fit::paragraph(&page.mission, 230, 2).replace('\n', " "),
        ])
    }

    fn press(&self, row: i16) -> Chosen {
        let Some(i) = self.index(row) else {
            return Chosen::Nothing;
        };
        if self.sample.is_some() {
            return Chosen::Open("Difficulty");
        }
        super::rally::choose(i)
    }

    fn content_spec(&self) -> Option<ScreenSpec> {
        Some(self.spec())
    }
}

impl Describe for RallyRows {
    fn spec(&self) -> ScreenSpec {
        let page = self.page();
        let mut spec = super::list_spec(SCREEN, TITLE, TITLE_ID);
        for i in 0..page.count() {
            let (name, description) = page.choice(i).expect("row within the current mission");
            spec.rows.push(
                RowSpec::action(&name)
                    .press(Press::Open("Difficulty".into()))
                    .describe(&description)
                    .ids(&[label(i), detail(i)]),
            );
        }
        spec.scrolls = spec.rows.len() > super::stats::LIST.visible as usize;
        spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mission_start_is_available_without_other_starts_or_art() {
        let rows = sample();
        let spec = rows.spec();
        assert_eq!(rows.count(), 1);
        assert_eq!(spec.rows[0].label, "Mission Start");
        assert_eq!(rows.picture(0), Some(u32::MAX));
        assert!(!spec.scrolls);
        assert!(matches!(rows.press(0), Chosen::Open("Difficulty")));
        for invalid in [-1, 1] {
            assert!(rows.texts(invalid).is_empty());
            assert!(rows.description(invalid).is_none());
            assert!(rows.focused_panel(invalid).is_none());
            assert!(matches!(rows.press(invalid), Chosen::Nothing));
        }
    }

    #[test]
    fn focused_choice_uses_the_mission_art_and_its_own_caption() {
        let rows = RallyRows {
            sample: Some(Page {
                mission: "Test mission".into(),
                picture: Some(42),
                points: vec![("Second section".into(), "Enter the second section.".into())],
            }),
        };
        let spec = rows.spec();
        assert_eq!(spec.rows.len(), 2);
        assert_eq!(spec.rows[1].label, "Second section");
        for (i, row) in spec.rows.iter().enumerate() {
            let r = i as i16;
            assert_eq!(rows.picture(r), Some(42));
            assert_eq!(rows.text(rows.texts(r)[0].1).as_ref(), Some(&row.label));
            assert_eq!(rows.text(rows.description(r).unwrap()), row.description);
        }
        assert_eq!(
            rows.focused_panel(1).unwrap(),
            ["Starting point", "2 of 2", "Test mission"]
        );
    }

    #[test]
    fn extra_points_scroll_without_borrowing_another_string_slot() {
        let rows = RallyRows {
            sample: Some(Page {
                points: vec![("Test".into(), "Section".into()); MAX_POINTS],
                ..Page::default()
            }),
        };
        let spec = rows.spec();
        assert!(spec.scrolls);
        assert_eq!(spec.rows.len(), MAX_POINTS);
        assert!(matches!(rows.press(MAX_POINTS as i16), Chosen::Nothing));
        let mut slots = vec![];
        strings(&mut slots, " ");
        slots.sort_by_key(|&(id, _)| id);
        slots.dedup_by_key(|(id, _)| *id);
        assert_eq!(slots.len(), 1 + 2 * MAX_POINTS);
        assert!(
            slots
                .iter()
                .all(|&(id, _)| IDS.owns(id) && rows.text(id).is_some())
        );
    }
}
