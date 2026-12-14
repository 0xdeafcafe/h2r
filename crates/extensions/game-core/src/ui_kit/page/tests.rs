//! Every native screen's behaviour as tables: from a named state, the
//! events in turn, the effects they give and what the screen shows after.

use super::*;
use crate::signin_keyboard::Field;
use crate::signin_screen::{Effect, SigninEvent, SigninPage};
use Input::*;
use live_hle::signin::Phase;

/// One row of a table: the state it starts from, the events, the effects
/// they give, and the summary after.
struct Case<P: Page> {
    from: &'static str,
    events: Vec<P::Event>,
    effects: Vec<P::Effect>,
    after: &'static str,
}

fn case<P: Page>(
    from: &'static str,
    events: impl IntoIterator<Item = P::Event>,
    effects: impl IntoIterator<Item = P::Effect>,
    after: &'static str,
) -> Case<P> {
    Case {
        from,
        events: events.into_iter().collect(),
        effects: effects.into_iter().collect(),
        after,
    }
}

/// Each case on a fresh page from `make`: a list page's rows keep their
/// own state (the store), which one case must not hand the next.
fn check<P: Page>(make: impl Fn() -> P, cases: Vec<Case<P>>) {
    for (i, c) in cases.into_iter().enumerate() {
        let page = &make();
        let mut s = named(page, c.from);
        let what = format!("case {i}: from {} on {:?}", c.from, c.events);
        let effects = run(page, &mut s, c.events);
        assert_eq!(effects, c.effects, "{what}: effects");
        assert_eq!(page.summary(&s), c.after, "{what}: shows");
    }
}

fn press(inputs: &[Input]) -> Vec<SigninEvent> {
    inputs.iter().map(|&i| SigninEvent::Press(i)).collect()
}

fn typed(text: Option<&str>) -> SigninEvent {
    SigninEvent::Typed(text.map(String::from))
}

fn answer(r: Result<(), SetupError>) -> SigninEvent {
    SigninEvent::Answer(r.map(|()| None))
}

/// The code page: digits wrap, the cursor stops at either end, A submits.
#[test]
fn signin_digits_cursor_and_submit() {
    let r = Effect::Redraw;
    check(
        || SigninPage,
        vec![
            case(
                "code",
                press(&[Up]),
                [r.clone()],
                "Sign in as Chief | [1] 0 0 - 0 0 0 | -",
            ),
            case(
                "code",
                press(&[Down]),
                [r.clone()],
                "Sign in as Chief | [9] 0 0 - 0 0 0 | -",
            ),
            case(
                "code",
                press(&[Up; 10]),
                vec![r.clone(); 10],
                "Sign in as Chief | [0] 0 0 - 0 0 0 | -",
            ),
            // The cursor stops at the first digit and at the last.
            case(
                "code",
                press(&[Left]),
                [Effect::None],
                "Sign in as Chief | [0] 0 0 - 0 0 0 | -",
            ),
            case(
                "code",
                press(&[Right; 6]),
                [vec![r.clone(); 5], vec![Effect::None]].concat(),
                "Sign in as Chief | 0 0 0 - 0 0 [0] | -",
            ),
            // Each digit is its own.
            case(
                "code",
                press(&[Up, Right, Up, Up, Right, Right, Down]),
                vec![r.clone(); 7],
                "Sign in as Chief | 1 2 0 - [9] 0 0 | -",
            ),
            // A submits the code as typed; the page checks it.
            case(
                "code-typed",
                press(&[A]),
                [Effect::Submit("290000".into())],
                "Checking... | 2 9 [0] - 0 0 0 | -",
            ),
            // Start submits as A does, as the legend says.
            case(
                "code",
                press(&[Start]),
                [Effect::Submit("000000".into())],
                "Checking... | [0] 0 0 - 0 0 0 | -",
            ),
            // X never submits: a stray X must not send a half-typed code.
            case(
                "code-typed",
                press(&[X]),
                [Effect::None],
                "Sign in as Chief | 2 9 [0] - 0 0 0 | -",
            ),
            case(
                "code",
                press(&[Y]),
                [Effect::None],
                "Sign in as Chief | [0] 0 0 - 0 0 0 | -",
            ),
            // The server's answers.
            case(
                "checking",
                [answer(Ok(()))],
                [r.clone()],
                "Signed in. A: done | 2 9 [0] - 0 0 0 | -",
            ),
            case(
                "checking",
                [answer(Err(SetupError::NoSuchGamertag))],
                [r.clone()],
                "Make the account | 2 9 [0] - 0 0 0 | -",
            ),
            case(
                "done",
                press(&[A]),
                [Effect::Close],
                "Signed in. A: done | [0] 0 0 - 0 0 0 | -",
            ),
        ],
    );
}

/// An error shows, and clears on the next edit; the next answer shows
/// again.
#[test]
fn signin_errors_show_and_clear_on_the_next_edit() {
    let left = |n| SetupError::WrongCodeLeft { left: n };
    check(
        || SigninPage,
        vec![
            case(
                "code-wrong",
                [],
                [],
                "Sign in as Chief | 2 9 [0] - 0 0 0 | Wrong code. 2 tries left.",
            ),
            case(
                "code-wrong",
                press(&[Up]),
                [Effect::Redraw],
                "Sign in as Chief | 2 9 [1] - 0 0 0 | -",
            ),
            case(
                "code-wrong",
                press(&[Left]),
                [Effect::Redraw],
                "Sign in as Chief | 2 [9] 0 - 0 0 0 | -",
            ),
            case(
                "code-wrong",
                [
                    SigninEvent::Press(Up),
                    SigninEvent::Press(A),
                    answer(Err(left(1))),
                ],
                [
                    Effect::Redraw,
                    Effect::Submit("291000".into()),
                    Effect::Redraw,
                ],
                "Sign in as Chief | 2 9 [1] - 0 0 0 | Wrong code. 1 try left.",
            ),
            // The same error again shows again: it is a new answer.
            case(
                "code-wrong",
                [SigninEvent::Press(A), answer(Err(left(2)))],
                [Effect::Submit("290000".into()), Effect::Redraw],
                "Sign in as Chief | 2 9 [0] - 0 0 0 | Wrong code. 2 tries left.",
            ),
            case(
                "code-unreachable",
                press(&[Down]),
                [Effect::Redraw],
                "Sign in as Chief | 2 9 [9] - 0 0 0 | -",
            ),
            case(
                "gamertag-bad",
                [],
                [],
                "New Xbox Live account | [0] 0 0 - 0 0 0 | That gamertag can't be used.",
            ),
        ],
    );
}

/// Checking takes no edits and no A; B still cancels, and an answer after
/// that is dropped.
#[test]
fn signin_checking_ignores_edits() {
    let shows = "Checking... | 2 9 [0] - 0 0 0 | -";
    check(
        || SigninPage,
        vec![
            case(
                "checking",
                press(&[Up, Down, Left, Right, A, X, Start]),
                vec![Effect::None; 7],
                shows,
            ),
            case(
                "checking",
                [SigninEvent::Press(B), answer(Ok(()))],
                [Effect::Cancel, Effect::None],
                "Cancelled | 2 9 [0] - 0 0 0 | -",
            ),
        ],
    );
}

/// B cancels from every page still asking; on a finished page it closes.
/// Back is B.
#[test]
fn signin_b_cancels_from_every_page() {
    for (name, state) in SigninPage.states() {
        for input in [B, Back] {
            let mut s = state.clone();
            let effect = SigninPage.step(&mut s, input.into());
            if state.prompt.phase.finished() {
                assert_eq!(effect, Effect::Close, "{name} {input:?}");
                assert_eq!(s.prompt.phase, state.prompt.phase, "{name}");
            } else {
                assert_eq!(effect, Effect::Cancel, "{name} {input:?}");
                assert_eq!(s.prompt.phase, Phase::Cancelled, "{name}");
            }
        }
    }
}

/// The new-account pages hand off to the keyboard; what is typed goes to
/// the server; a taken gamertag becomes the code page for it.
#[test]
fn signin_new_account_pages() {
    let r = Effect::Redraw;
    check(
        || SigninPage,
        vec![
            case(
                "gamertag",
                press(&[A]),
                [Effect::Keyboard(Field::Gamertag)],
                "New Xbox Live account | [0] 0 0 - 0 0 0 | -",
            ),
            case(
                "gamertag",
                press(&[Up, Left, Right, Down]),
                vec![Effect::None; 4],
                "New Xbox Live account | [0] 0 0 - 0 0 0 | -",
            ),
            case(
                "invite",
                press(&[Start]),
                [Effect::Keyboard(Field::Invite)],
                "Invite code | [0] 0 0 - 0 0 0 | -",
            ),
            // A taken gamertag: the code page for it.
            case(
                "gamertag",
                [
                    SigninEvent::Press(A),
                    typed(Some(" Arbiter ")),
                    answer(Err(SetupError::GamertagTaken)),
                ],
                [Effect::Keyboard(Field::Gamertag), r.clone(), r.clone()],
                "Sign in as Arbiter | [0] 0 0 - 0 0 0 | -",
            ),
            // A free one on a server that wants an invite: the invite page,
            // then made with it.
            case(
                "gamertag",
                [
                    typed(Some("Arbiter")),
                    answer(Err(SetupError::NeedsInvite)),
                    SigninEvent::Press(A),
                    typed(Some("INVITE-1")),
                    answer(Ok(())),
                ],
                [
                    r.clone(),
                    r.clone(),
                    Effect::Keyboard(Field::Invite),
                    r.clone(),
                    r.clone(),
                ],
                "Signed in. A: done | [0] 0 0 - 0 0 0 | -",
            ),
            // A bad gamertag stays on the page with its error; the
            // keyboard backed out of leaves it as it was.
            case(
                "gamertag",
                [typed(Some("no/slash")), typed(None)],
                [r.clone(), Effect::None],
                "New Xbox Live account | [0] 0 0 - 0 0 0 | That gamertag can't be used.",
            ),
            // Backing out of the invite keyboard goes back to the
            // gamertag.
            case(
                "invite",
                [typed(None)],
                [r.clone()],
                "New Xbox Live account | [0] 0 0 - 0 0 0 | -",
            ),
            // The gamertag isn't on the server: A makes it.
            case(
                "create",
                [SigninEvent::Press(A), answer(Ok(()))],
                [Effect::Create, r.clone()],
                "Signed in. A: done | [0] 0 0 - 0 0 0 | -",
            ),
            // Text typed where none is asked for does nothing.
            case(
                "code",
                [typed(Some("123456"))],
                [Effect::None],
                "Sign in as Chief | [0] 0 0 - 0 0 0 | -",
            ),
        ],
    );
}

/// A list screen's table, from its first state.
fn list_case(
    from: &'static str,
    inputs: &[Input],
    effects: Vec<ListEffect>,
    after: &'static str,
) -> Case<ListPage> {
    case(from, inputs.to_vec(), effects, after)
}

/// The page of list screen `name`, fresh (its own store or lobby).
fn list_page(name: &str) -> ListPage {
    crate::ui_kit::screens::list_page(name).unwrap_or_else(|| panic!("{name} is not a list"))
}

/// A opens Sandbox or a collected skull's picker. Consume Start
/// before the Controls list can treat it as A. Locked rows stay put.
#[test]
fn game_options_page() {
    use ListEffect as E;
    let picker = crate::ui_kit::picker::NAME;
    let p = list_page("skulls");
    let last = p.count() - 1;
    let make = || list_page("skulls");
    let cases = vec![
        list_case("focus-0", &[A], vec![E::Open("skulls.sandbox")], "focus 0 Sandbox"),
        list_case(
            "focus-0",
            &[X, Start, Y, Left, Right],
            vec![E::None, E::Hook, E::None, E::None, E::None],
            "focus 0 Sandbox",
        ),
        list_case("focus-0", &[Up], vec![E::None], "focus 0 Sandbox"),
        list_case(
            "focus-0",
            &[Down, Left, Right],
            vec![E::Focus(1), E::None, E::None],
            "focus 1 Assassins = On",
        ),
        list_case(
            "focus-0",
            &[Down, A],
            vec![E::Focus(1), E::Open(picker)],
            "focus 1 Assassins = On",
        ),
        list_case(
            "focus-0",
            &[Down, Down, A, Left, Right],
            vec![E::Focus(1), E::Focus(2), E::None, E::None, E::None],
            "focus 2 Thunderstorm",
        ),
        list_case("focus-0", &[B], vec![E::Close], "focus 0 Sandbox"),
        list_case("focus-0", &[Back], vec![E::Close], "focus 0 Sandbox"),
    ];
    check(make, cases);
    // The last row: down goes no further.
    let mut s = Focus(last);
    assert_eq!(p.step(&mut s, Down), E::None);
    assert_eq!(s, Focus(last));
}

#[test]
fn campaign_back_retraces_each_page_and_only_play_launches() {
    use ListEffect as E;
    use crate::h1_options::CAMPAIGN_SCREEN;
    use crate::skulls_screen::start::SCREEN as REVIEW;

    for skulls in ["skulls", "skulls.h1"] {
        let stack = StackPage::new(skulls, list_page(skulls))
            .screen(CAMPAIGN_SCREEN, list_page(CAMPAIGN_SCREEN))
            .screen(REVIEW, list_page(REVIEW));
        let mut state = stack.after(&[A]);
        assert_eq!(StackPage::top(&state), Some(CAMPAIGN_SCREEN));
        assert_eq!(stack.spec(&state).rows[0].label, "Review Mission");
        assert_eq!(stack.step(&mut state, A), E::Open(REVIEW));
        assert_eq!(StackPage::top(&state), Some(REVIEW));
        assert_eq!(stack.spec(&state).rows[0].label, "Play");
        assert_eq!(
            run(&stack, &mut state, [X, Start, Left, Right]),
            [E::None, E::Hook, E::None, E::None]
        );
        assert_eq!(stack.step(&mut state, B), E::Close);
        assert_eq!(StackPage::top(&state), Some(CAMPAIGN_SCREEN));
        assert_eq!(stack.step(&mut state, B), E::Close);
        assert_eq!(StackPage::top(&state), Some(skulls));
        assert_eq!(stack.step(&mut state, Down), E::Focus(1));
        assert_eq!(stack.step(&mut state, Up), E::Focus(0));
        assert_eq!(stack.step(&mut state, A), E::Open(CAMPAIGN_SCREEN));
        assert_eq!(stack.step(&mut state, A), E::Open(REVIEW));
        assert_eq!(stack.step(&mut state, A), E::Action);
    }
}

#[test]
fn campaign_sandbox_opens_pickers_and_back_returns_to_skulls() {
    use ListEffect as E;
    use crate::h1_options::CAMPAIGN_SCREEN;

    let stack = StackPage::new("skulls.h1", list_page("skulls.h1"))
        .screen(CAMPAIGN_SCREEN, list_page(CAMPAIGN_SCREEN));
    let mut state = stack.after(&[]);
    assert_eq!(stack.summary(&state), "skulls.h1 | focus 0 Sandbox");
    assert_eq!(stack.step(&mut state, A), E::Open(CAMPAIGN_SCREEN));
    assert_eq!(StackPage::top(&state), Some(CAMPAIGN_SCREEN));
    assert_eq!(stack.spec(&state).rows.len(), 8);
    assert_eq!(stack.step(&mut state, B), E::Close);
    assert_eq!(stack.summary(&state), "skulls.h1 | focus 0 Sandbox");
    assert_eq!(stack.step(&mut state, Down), E::Focus(1));
    assert_eq!(stack.summary(&state), "skulls.h1 | focus 1 Assassins = On");
    assert_eq!(stack.step(&mut state, Down), E::Focus(2));
    assert_eq!(stack.step(&mut state, A), E::None, "Thunderstorm is locked");

    let page = list_page(CAMPAIGN_SCREEN);
    let mut focus = Focus(0);
    for row in 1..=7 {
        assert_eq!(page.step(&mut focus, Down), E::Focus(row));
        assert_eq!(
            run(&page, &mut focus, [Left, Right, Start, A]),
            [E::None, E::None, E::Hook, E::Open(crate::ui_kit::picker::NAME)]
        );
    }
}

/// The multiplayer skulls screen, as the campaign page: A on a collected
/// skull opens the value picker, A on a locked one does nothing, no
/// sideways steps, no action.
#[test]
fn multiplayer_skulls_page() {
    use ListEffect as E;
    check(
        || list_page("skulls.mp"),
        vec![
            list_case(
                "focus-0",
                &[Left, Right, X, Start],
                vec![E::None; 4],
                "focus 0 Famine = Off",
            ),
            list_case(
                "focus-0",
                &[A],
                vec![E::Open(crate::ui_kit::picker::NAME)],
                "focus 0 Famine = Off",
            ),
            list_case(
                "focus-0",
                &[Down, A, Left, Right],
                vec![E::Focus(1), E::None, E::None, E::None],
                "focus 1 Blind",
            ),
            list_case("focus-0", &[B], vec![E::Close], "focus 0 Famine = Off"),
        ],
    );
}

/// What a skulls page's row is, by what A does on it.
fn skull_row_kind(r: &crate::ui_kit::spec::RowSpec) -> &'static str {
    use crate::ui_kit::spec::Press;
    match &r.press {
        Press::Act => "play",
        Press::Open(n) if n == "skulls.start" || n == "skulls.sandbox" => "select",
        Press::Open(n) if n == crate::ui_kit::picker::NAME => "setting",
        Press::Nothing => "locked",
        p => panic!("{}: a skulls page row presses {p:?}", r.label),
    }
}

/// Both skulls pages, campaign (Halo 2's and Halo 1's) and multiplayer, are
/// one design: each row kind has the same legend on every page (`A PLAY
/// B BACK`, `A CHANGE  B BACK`, `B BACK`), no legend offers left and
/// right and no page takes them, a locked skull is its name alone with no
/// value, and both skull lists use the same title.
#[test]
fn skulls_pages_share_a_legend_per_row_kind() {
    use crate::ui_kit::input::{Glyph, footer_legend};
    use std::collections::BTreeMap;
    let mut legends: BTreeMap<&str, String> = BTreeMap::new();
    for name in ["skulls", "skulls.h1", "skulls.mp", "skulls.sandbox", "skulls.start"] {
        let s = crate::ui_kit::screens::sample(name).unwrap();
        assert_eq!(s.title, match name {
            "skulls.sandbox" => "SANDBOX",
            "skulls.start" => "REVIEW MISSION",
            _ => "SKULLS",
        });
        assert!(s.footer, "{name}: the legend is in the footer");
        assert!(
            !s.inputs.contains(&Left) && !s.inputs.contains(&Right),
            "{name}: takes no left or right: {:?}",
            s.inputs
        );
        for (i, r) in s.rows.iter().enumerate() {
            let kind = skull_row_kind(r);
            let prompts = r.prompts.clone().unwrap_or_else(|| panic!("{name} row {i}: its own legend"));
            assert!(
                prompts
                    .iter()
                    .all(|p| !p.glyphs.iter().any(|g| matches!(g, Glyph::DpadLeft | Glyph::DpadRight))),
                "{name} row {i}: no arrows"
            );
            let legend = footer_legend(&prompts);
            let held = legends.entry(kind).or_insert_with(|| legend.clone());
            assert_eq!(*held, legend, "{name} row {i} ({kind})");
            if kind == "locked" {
                assert_eq!(r.shown_value(), None, "{name} row {i}: Locked is not a value");
            }
        }
    }
    assert_eq!(
        legends.into_iter().collect::<Vec<_>>(),
        [
            ("locked", crate::skulls_menu::LOCKED_PROMPT.to_string()),
            ("play", crate::skulls_menu::PLAY_PROMPT.to_string()),
            ("select", crate::skulls_menu::REVIEW_PROMPT.to_string()),
            ("setting", crate::skulls_menu::SETTING_PROMPT.to_string()),
        ]
    );
}

/// The skulls pages and the inline pick row's specimen keep to the design
/// system: no consistency finding.
#[test]
fn skulls_pages_keep_to_the_design_system() {
    let names = ["skulls", "skulls.h1", "skulls.mp", "skulls.sandbox", "skulls.start", "design.row.pick-inline"];
    let r = crate::ui_kit::consistency::check(None);
    let ours: Vec<_> = r
        .findings
        .iter()
        .filter(|f| names.contains(&f.screen.as_str()))
        .collect();
    assert!(ours.is_empty(), "{ours:#?}");
}

/// The Sandbox screen: one row that steps; A opens the value picker, as
/// retail's settings do.
#[test]
fn halo1_options_page() {
    use ListEffect as E;
    check(
        || list_page("h1-options"),
        vec![
            list_case(
                "focus-0",
                &[A],
                vec![E::Open(crate::ui_kit::picker::NAME)],
                "focus 0 Sandbox = Native",
            ),
            list_case(
                "focus-0",
                &[Down],
                vec![E::Focus(1)],
                "focus 1 Gameplay = Native",
            ),
            list_case(
                "focus-0",
                &[Right],
                vec![E::Stepped(
                    "h1-options: right on row 0: game.sandbox -> Halo 1".into(),
                )],
                "focus 0 Sandbox = Halo 1",
            ),
        ],
    );
}

/// The co-op screens: Start (and X) start or say ready, Invite a Friend
/// opens the friends list, which has no action.
#[test]
fn coop_pages() {
    use ListEffect as E;
    check(
        || list_page("coop"),
        vec![
            list_case(
                "focus-0",
                &[Start],
                vec![E::Action],
                "focus 0 Level = Outskirts",
            ),
            list_case(
                "focus-0",
                &[Down, Down, A],
                vec![E::Focus(1), E::Focus(2), E::Open("coop.friends")],
                "focus 2 Invite a Friend",
            ),
            list_case("focus-0", &[B], vec![E::Close], "focus 0 Level = Outskirts"),
        ],
    );
    check(
        || list_page("coop.friends"),
        vec![list_case(
            "focus-0",
            &[Start, X, Down],
            vec![E::None; 3],
            "focus 0 No friends yet",
        )],
    );
    check(
        || list_page("coop.join"),
        vec![
            list_case("focus-0", &[Start], vec![E::Action], "focus 0 Host = -"),
            list_case("focus-0", &[A], vec![E::None], "focus 0 Host = -"),
        ],
    );
}

/// The account menu: up and down wrap (its own model), A on a row asks for
/// the gamertag, B from the menu closes.
#[test]
fn account_page() {
    use crate::account_screen::{Effect as E, Field as F};
    let p = AccountPage;
    let mut s = named(&p, "focus-0");
    assert_eq!(p.step(&mut s, Up.into()), E::Redraw);
    assert_eq!(p.summary(&s), "Live account | focus 2 Cancel");
    let mut s = named(&p, "focus-0");
    match p.step(&mut s, A.into()) {
        E::Keyboard(k) => assert_eq!(k.field, F::Gamertag),
        e => panic!("{e:?}"),
    }
    let mut s = named(&p, "focus-0");
    assert_eq!(p.step(&mut s, B.into()), E::Close { signed_up: false });
    let mut s = named(&p, "focus-2");
    assert_eq!(p.step(&mut s, A.into()), E::Close { signed_up: false });
}

/// The kit's example: X, Start and A on an action row run the action.
#[test]
fn kit_example_page() {
    use ListEffect as E;
    check(
        || list_page("kit.example"),
        vec![list_case(
            "focus-0",
            &[X, Start, Y],
            vec![E::Action, E::Action, E::None],
            "focus 0 Grunts = On",
        )],
    );
}

/// The kit's choice rows: left and right step through every choice and
/// wrap, A opens the value picker, up and down move the focus, B closes. X and Start
/// run the kit's action as on every kit screen; with no action row there
/// is nothing pending, so they leave the value alone.
#[test]
fn kit_choices_page() {
    use ListEffect as E;
    let step = |s: &str| E::Stepped(format!("kit.choices: {s}"));
    check(
        || list_page("kit.choices"),
        vec![
            list_case(
                "focus-0",
                &[Right, Right, Right, Right, Right],
                vec![
                    step("right on row 0: kit.example_count -> 5"),
                    step("right on row 0: kit.example_count -> 6"),
                    step("right on row 0: kit.example_count -> 7"),
                    step("right on row 0: kit.example_count -> 8"),
                    step("right on row 0: kit.example_count -> 0"),
                ],
                "focus 0 Count = 0",
            ),
            list_case(
                "focus-1",
                &[Left, Left, A],
                vec![
                    step("left on row 1: kit.example_level -> Easy"),
                    step("left on row 1: kit.example_level -> Legendary"),
                    E::Open(crate::ui_kit::picker::NAME),
                ],
                "focus 1 Difficulty = Legendary",
            ),
            list_case(
                "focus-0",
                &[Down, Down, Up, X, Start],
                vec![E::Focus(1), E::None, E::Focus(0), E::Action, E::Action],
                "focus 0 Count = 4",
            ),
            list_case(
                "focus-1",
                &[B],
                vec![E::Close],
                "focus 1 Difficulty = Normal",
            ),
        ],
    );
}
