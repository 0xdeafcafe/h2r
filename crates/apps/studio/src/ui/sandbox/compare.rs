//! Side-by-side local HUD pictures and one-widget transfers.

use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};
use hud_edit::layout::{SPECIAL_SHIELD, bitmap, text};
use hud_edit::place::{Frame, Rect, widget_point};
use hud_edit::render::Canvas;
use hud_edit::{Hud, HudSession, HudState, Mode, Widget, WidgetKey, WidgetKind};
use map::{FourCC, TagId, TagQuery};

use crate::app::App;
use crate::app::map_pack::Picture;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, Table};
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;
use crate::ui::kit::{keys, tabs, words, works::Works};
use crate::ui::shell::Cx;

const GAMES: [&str; 3] = ["Halo", "Halo 2", "Halo 3"];
const SOURCES: [&str; 3] = ["halo1", "halo2", "halo3"];
const TITLES: [&str; 3] = ["Halo · Cyborg", "Halo 2 · Chief", "Halo 3 · Spartan"];
const HUD_MISSING: &str = "This HUD is unavailable. Open a level with this HUD installed";
const PICK_FIRST: &str = "Pick a piece to copy";
const NO_MATCH: &str = "This HUD has no unambiguous matching piece";
const DRAG: &str = "sandbox-hud-compare-piece";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pick {
    game: usize,
    key: WidgetKey,
}

struct Preview {
    fit:super::weapons::Fit,
    source: scenario_edit::MapSource,
    huds: Vec<Hud>,
    state: HudState,
    say: tags::say::Say,
    pixels: Arc<Picture>,
    background: Option<Arc<Picture>>,
    pieces: Vec<(WidgetKey, Rect, bool)>,
}

fn preview_huds(session: &HudSession) -> impl Iterator<Item = &Hud> {
    session
        .hud()
        .into_iter()
        .chain(session.with.iter().filter_map(|&id| session.hud_by(id)))
}

impl Preview {
    fn read(app:&App,game:usize,session: &mut HudSession, state: &HudState, background: Option<&Arc<Picture>>, old: &mut Option<Self>) {
        let fit=super::weapons::fit_for(app,game);
        // Include the edits to both the unit and the carried weapon. Selection
        // does not change the texture and is drawn as a separate kit overlay.
        if old.as_ref().is_some_and(|p| {
            p.fit == fit && p.state == *state
                && p.say == session.say()
                && p.source == session.source
                && p.huds.iter().eq(preview_huds(session))
                && match (p.background.as_ref(), background) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        }) {
            return;
        }
        let Some(picture) = session.draw(state) else {
            *old = None;
            return;
        };
        let fitted=super::canvas::WeaponSlot::read(session,&picture,state.mode).and_then(|slot|{
            let [w,h]=slot.size();
            super::icon_for(app,game,w,h).ok().map(|pixels|(slot,pixels))
        });
        let mut canvas = picture.canvas;
        if let Some((slot,_))=&fitted {slot.clear(&mut canvas);}
        if let Some(background) = background {
            place_background(&mut canvas, background, state.mode);
        }
        if let Some((slot,pixels))=&fitted {slot.paint(&mut canvas,pixels);}
        let pieces = picture
            .placed
            .into_iter()
            .filter(|p| p.hud == 0)
            .filter_map(|p| Some((p.key, p.rect?, p.drawn)))
            .collect();
        *old = Some(Self {
            fit,
            source: session.source.clone(),
            huds: preview_huds(session).cloned().collect(),
            state: state.clone(),
            say: session.say(),
            pixels: Arc::new(Picture {
                width: canvas.width,
                height: canvas.height,
                rgba: canvas.rgba,
            }),
            background: background.cloned(),
            pieces,
        });
    }
}

#[derive(Default)]
pub(crate) struct Compare {
    previews: [Option<Preview>; 3],
    whole: bool,
    destination: Option<usize>,
    pressed: Option<Pick>,
    clipboard: Option<Pick>,
    last_target: Option<usize>,
    message: Option<Result<&'static str, String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vital {
    Shield,
    Health,
}

pub(crate) fn is_shield(piece: &Widget) -> bool {
    matches!(vital(piece), Some(Vital::Shield))
}

fn vital(piece: &Widget) -> Option<Vital> {
    if piece.key.kind != WidgetKind::Bitmap {
        return None;
    }
    let inputs = piece.inputs();
    if piece.special() == SPECIAL_SHIELD || (inputs == [16, 0, 0, 0] && matches!(piece.special(), 0 | 0x0800)) {
        Some(Vital::Shield)
    } else if inputs == [17, 0, 0, 0] {
        Some(Vital::Health)
    } else {
        None
    }
}

fn one(mut pieces: impl Iterator<Item = WidgetKey>) -> Option<WidgetKey> {
    let key = pieces.next()?;
    pieces.next().is_none().then_some(key)
}

pub(super) fn counterpart(piece: &Widget, hud: &Hud) -> Option<WidgetKey> {
    let same_kind = || hud.widgets.iter().filter(|w| w.key.kind == piece.key.kind);
    let name = one(same_kind()
        .filter(|w| {
            !piece.name.is_empty() && piece_name(w).eq_ignore_ascii_case(piece_name(piece)) && vital(w) == vital(piece)
        })
        .map(|w| w.key));
    name.or_else(|| {
        let role = vital(piece)?;
        one(same_kind().filter(|w| vital(w) == Some(role)).map(|w| w.key))
    })
}

fn hud(app: &App, game: usize) -> Option<&Hud> {
    app.sandbox_design.sessions.get(game)?.as_ref()?.hud()
}

fn pick(app: &App) -> Option<Pick> {
    let game = app.sandbox_design.game;
    let key = app.sandbox_design.pick?;
    hud(app, game)?.widget(key)?;
    Some(Pick { game, key })
}

fn corresponding(app: &App, source: Pick, game: usize) -> Option<WidgetKey> {
    let piece = hud(app, source.game)?.widget(source.key)?;
    if source.game == game {
        return Some(source.key);
    }
    counterpart(piece, hud(app, game)?)
}

fn widget_name(piece: &Widget) -> String {
    match vital(piece) {
        Some(Vital::Shield) => "Shield meter".into(),
        Some(Vital::Health) => "Health meter".into(),
        None => humanise(piece_name(piece)),
    }
}

fn piece_name(piece: &Widget) -> &str {
    let name = piece.name.rsplit(['\\', '/']).next().unwrap_or(&piece.name);
    ["h1_", "h2_", "h3_"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

fn humanise(name: &str) -> String {
    let name = name.replace('_', " ");
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_else(|| "Unnamed piece".into())
}

/// Copy the selection to its counterpart, resolving the selection in `from`
/// by role or name if another game currently has the keyboard.
pub(crate) fn copy(app: &mut App, from: usize, to: usize, whole: bool) -> Result<(), String> {
    if from >= GAMES.len() || to >= GAMES.len() || from == to {
        return Err("Choose two different HUDs".into());
    }
    let source = pick(app).ok_or(PICK_FIRST)?;
    let key = corresponding(app, source, from).ok_or(NO_MATCH)?;
    transfer(app, Pick { game: from, key }, to, whole)
}

fn transfer(app: &mut App, source: Pick, to: usize, whole: bool) -> Result<(), String> {
    let (address, bytes) = prepare(app, source, to, whole)?;
    let session = app.sandbox_design.sessions[to].as_mut().ok_or(HUD_MISSING)?;
    session
        .write(address, &bytes, copy_label(whole), None)
        .map_err(|_| "The destination piece changed. Pick it again before copying".to_owned())?;
    app.sandbox_design.compare.last_target = Some(to);
    Ok(())
}

fn prepare(app: &mut App, source: Pick, to: usize, whole: bool) -> Result<(u32, Vec<u8>), String> {
    let from = source.game;
    if from >= GAMES.len() || to >= GAMES.len() || from == to {
        return Err("Choose two different HUDs".into());
    }
    let key =
        corresponding(app, source, to).ok_or_else(|| if hud(app, to).is_none() { HUD_MISSING } else { NO_MATCH })?;
    let sessions = &mut app.sandbox_design.sessions;
    let split = from.max(to);
    let (before, after) = sessions.split_at_mut(split);
    let (src, dst) = if from < to {
        (&mut before[from], &mut after[0])
    } else {
        (&mut after[0], &mut before[to])
    };
    let src = src.as_mut().ok_or(HUD_MISSING)?;
    let dst = dst.as_mut().ok_or(HUD_MISSING)?;
    let piece = src
        .hud()
        .and_then(|h| h.widget(source.key))
        .cloned()
        .ok_or(PICK_FIRST)?;
    let dest = dst.hud().and_then(|h| h.widget(key)).cloned().ok_or(NO_MATCH)?;
    let fitted = if whole && vital(&piece) == Some(Vital::Health) {
        Some(fit_health(
            &piece,
            src.hud().ok_or(HUD_MISSING)?,
            dst.hud().ok_or(HUD_MISSING)?,
        )?)
    } else {
        None
    };
    if whole
        && vital(&piece) == Some(Vital::Shield)
        && dst
            .hud()
            .is_some_and(|h| h.widgets.iter().any(|w| vital(w) == Some(Vital::Health)))
        && (piece.anchor() != dest.anchor() || Mode::ALL.iter().any(|&m| piece.offset(m) != dest.offset(m)))
    {
        return Err("This shield move needs its attached health meter to move with it".into());
    }
    let mut new = translated(src, dst, &piece, &dest, whole)?;
    if let Some((anchor, offsets)) = fitted {
        new.bytes[bitmap::ANCHOR..bitmap::ANCHOR + 2].copy_from_slice(&anchor.to_le_bytes());
        for (mode, offset) in Mode::ALL.into_iter().zip(offsets) {
            new.set_offset(mode, offset);
        }
    }
    if new.bytes == dest.bytes {
        return Err("The destination piece already matches this copy".into());
    }
    Ok((dest.address, new.bytes))
}

fn translated(
    src: &mut HudSession,
    dst: &mut HudSession,
    piece: &Widget,
    dest: &Widget,
    whole: bool,
) -> Result<Widget, String> {
    let mut new = dest.clone();
    let mut take = |range: std::ops::Range<usize>| new.bytes[range.clone()].copy_from_slice(&piece.bytes[range]);
    if piece.key.kind == WidgetKind::Bitmap {
        take(bitmap::SEQUENCES..bitmap::SEQUENCES + 3);
    } else {
        take(text::FONTS..text::FONTS + 3);
    }
    if whole {
        if piece.effects() != 0 || dest.effects() != 0 {
            return Err("This piece uses animation effects that need to be installed in the destination".into());
        }
        take(bitmap::INPUTS..bitmap::ANCHOR + 4);
        match piece.key.kind {
            WidgetKind::Bitmap => {
                take(bitmap::OFFSETS[0]..bitmap::EFFECTS);
                take(bitmap::SPECIAL..bitmap::SPECIAL + 2);
            }
            WidgetKind::Text => {
                take(text::JUSTIFICATION..text::JUSTIFICATION + 2);
                take(text::OFFSETS[0]..text::EFFECTS);
            }
        }
        let effects = if piece.key.kind == WidgetKind::Bitmap {
            bitmap::EFFECTS
        } else {
            text::EFFECTS
        };
        new.bytes[effects..effects + 8].fill(0);
    } else if piece.key.kind == WidgetKind::Bitmap {
        let flags = (dest.flags() & !3) | (piece.flags() & 3);
        new.bytes[bitmap::FLAGS..bitmap::FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
    }

    match piece.key.kind {
        WidgetKind::Bitmap => {
            let bitmap_id = bind_tag(src, dst, piece, &mut new, bitmap::BITMAP, FourCC(*b"bitm"), "artwork")?;
            if let Some(id) = bitmap_id {
                let read =
                    tags::DecodedTag::read(dst.map_mut(), id).map_err(|_| "The destination artwork cannot be read")?;
                let tags::TagData::Bitmap(art) = read.data else {
                    return Err("The destination artwork is not a bitmap".into());
                };
                for mode in Mode::ALL {
                    let sprite = hud_edit::render::sprite_at(&art, new.sequence(mode))
                        .map_err(|_| "The destination artwork is missing a sprite")?;
                    if new.sequence(mode) >= 0 && sprite.note.is_some() {
                        return Err("The destination artwork is missing a screen size's sprite sequence".into());
                    }
                }
            }
            if whole {
                bind_tag(src, dst, piece, &mut new, bitmap::SHADER, FourCC(*b"shad"), "shader")?;
            }
        }
        WidgetKind::Text if whole => {
            bind_tag(src, dst, piece, &mut new, text::SHADER, FourCC(*b"shad"), "text shader")?;
            let id = bind_string(src, dst, piece.string())?;
            new.bytes[text::STRING..text::STRING + 4].copy_from_slice(&id.to_le_bytes());
        }
        WidgetKind::Text => {}
    }
    Ok(new)
}

/// Rebind a reference by its complete tag identity. Only the destination
/// class word and datum are written. A similarly named asset is insufficient.
fn bind_tag(
    src: &mut HudSession,
    dst: &mut HudSession,
    piece: &Widget,
    new: &mut Widget,
    at: usize,
    group: FourCC,
    asset: &str,
) -> Result<Option<TagId>, String> {
    let Some(id) = piece.reference(at) else {
        new.bytes[at..at + 8].fill(0xff);
        return Ok(None);
    };
    let tag = src
        .map_mut()
        .tag(id)
        .map_err(|_| format!("The source {asset} cannot be found"))?;
    let path = tag
        .name
        .as_deref()
        .filter(|_| tag.group == group)
        .ok_or_else(|| format!("The source {asset} has no usable name"))?;
    let resolved = dst
        .map_mut()
        .tag(TagQuery::NameInGroup(path, group))
        .ok()
        .filter(|tag| tag.location.is_some())
        .ok_or_else(|| format!("The destination does not have the {asset}\n{path}"))?;
    new.bytes[at..at + 4].copy_from_slice(&resolved.group.as_u32().to_le_bytes());
    new.bytes[at + 4..at + 8].copy_from_slice(&resolved.id.0.to_le_bytes());
    Ok(Some(resolved.id))
}

fn bind_string(src: &HudSession, dst: &mut HudSession, id: u32) -> Result<u32, String> {
    if id == tags::StringId::NULL.0 || id == tags::StringId::EMPTY.0 {
        return Ok(id);
    }
    let name = src.string(id).ok_or("The source text has no usable name")?;
    let index = dst
        .map_mut()
        .strings()
        .iter()
        .position(|s| s.as_deref() == Some(name.as_str()))
        .ok_or_else(|| format!("The destination does not have this text\n{name}"))?;
    if index > 0x00ff_ffff {
        return Err("The destination text is outside its string table's range".into());
    }
    Ok((name.len() as u32) << 24 | index as u32)
}

/// Lay the health meter out relative to the destination shield in every
/// mode. Use the actual placed points so the anchors can differ.
fn fit_health(health: &Widget, src: &Hud, dst: &Hud) -> Result<(u16, [(i16, i16); 3]), String> {
    fn shield(hud: &Hud) -> Option<&Widget> {
        let key = one(hud
            .widgets
            .iter()
            .filter(|w| vital(w) == Some(Vital::Shield))
            .map(|w| w.key))?;
        hud.widget(key)
    }
    let from = shield(src).ok_or("The source has no single shield meter to fit the health meter to")?;
    let to = shield(dst).ok_or("The destination has no single shield meter to fit the health meter to")?;
    let mut offsets = [(0, 0); 3];
    for mode in Mode::ALL {
        let frame = Frame::for_mode(mode);
        let point = |w: &Widget| {
            widget_point(&frame, w.anchor(), w.offset(mode)).ok_or("The health meter uses an unsupported anchor")
        };
        let [[hx, hy], [sx, sy]] = [point(health)?, point(from)?];
        point(to)?;
        let (x, y) = to.offset(mode);
        let fit = |base: i16, delta: f32| {
            i16::try_from(i32::from(base) + delta as i32)
                .map_err(|_| "The health meter does not fit the destination placement range")
        };
        offsets[mode as usize] = (fit(x, hx - sx)?, fit(y, hy - sy)?);
    }
    Ok((to.anchor(), offsets))
}

fn dimensions(mode: Mode) -> [u32; 2] {
    let [w, h] = [hud_edit::render::W, hud_edit::render::H];
    match mode {
        Mode::Full => [w, h],
        Mode::Half => [w, h / 2],
        Mode::Quarter => [w / 2, h / 2],
    }
}

fn shared_background(app: &App) -> Option<Arc<Picture>> {
    [1, 0, 2].into_iter().find_map(|i| {
        let session = app.sandbox_design.sessions[i].as_ref()?;
        let (game, map) = session
            .name
            .split_once('/')
            .filter(|(game, _)| SOURCES.contains(game))
            .unwrap_or((SOURCES[i], &session.name));
        app.campaign_level_picture(game, map)
    })
}

fn place_background(canvas: &mut Canvas, background: &Picture, mode: Mode) {
    let [bw, bh] = [background.width, background.height];
    if bw == 0 || bh == 0 || background.rgba.len() != bw as usize * bh as usize * 4 {
        return;
    }
    let [w, h] = dimensions(mode);
    let (a, b) = crate::ui::kit::card::cover_uv([bw, bh], [w as f32, h as f32], [0.5; 2]);
    for y in 0..h {
        for x in 0..w {
            let dest = ((y * canvas.width + x) * 4) as usize;
            if canvas.rgba[dest..dest + 4] == Canvas::behind(x, y) {
                let sx = ((a[0] + (b[0] - a[0]) * x as f32 / w as f32) * bw as f32) as u32;
                let sy = ((a[1] + (b[1] - a[1]) * y as f32 / h as f32) * bh as f32) as u32;
                let at = ((sy.min(bh - 1) * bw + sx.min(bw - 1)) * 4) as usize;
                canvas.rgba[dest..dest + 3].copy_from_slice(&background.rgba[at..at + 3]);
            }
        }
    }
}

pub(crate) fn document(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let gap = space::icon();
    let width = ((cx.room[0] - 2.0 * gap) / 3.0).floor().max(1.0);
    let state = &cx.app.hud.state;
    let frame = dimensions(state.mode).map(|p| p as f32);
    let aspect = frame[0] / frame[1];
    let height = (cx.room[1] - size::row()).min(width / aspect).max(1.0);
    let background = shared_background(cx.app);
    for game in 0..3 {
        let mut old=cx.app.sandbox_design.compare.previews[game].take();
        if let Some(mut session)=cx.app.sandbox_design.sessions[game].take(){
            Preview::read(cx.app,game,&mut session,state,background.as_ref(),&mut old);
            cx.app.sandbox_design.sessions[game]=Some(session);
            cx.app.sandbox_design.compare.previews[game]=old;
        }
    }

    for (game, title) in TITLES.into_iter().enumerate() {
        let _id = ui.push_id(title);
        let x = x + game as f32 * (width + gap);
        ui.set_cursor_screen_pos([x, y]);
        let active = cx.app.sandbox_design.game == game;
        let row = Row::new("compare-hud", title)
            .selected(active, true)
            .does("Selects this HUD as the copy source")
            .off(hud(cx.app, game).is_none().then_some(HUD_MISSING))
            .show_width(ui, width);
        if row.clicked || row.opened {
            select(cx.app, game, None);
        }

        let image_w = width.min(height * aspect);
        ui.set_cursor_screen_pos([x + (width - image_w) * 0.5, y + size::row()]);
        let selected = pick(cx.app).and_then(|source| corresponding(cx.app, source, game));
        let preview = cx.app.sandbox_design.compare.previews[game].as_ref();
        let texture = preview.and_then(|p| {
            cx.studio
                .map_list
                .picture(cx.gpu, &format!("sandbox-compare-{game}"), &p.pixels)
        });
        let marked = preview.and_then(|p| {
            p.pieces
                .iter()
                .find(|(key, _, _)| Some(*key) == selected)
                .map(|&(_, rect, _)| ring(rect, frame))
        });
        let stage = Stage {
            id: "compare-hud-picture",
            tip: Tip::new(title, "Select a piece or drag it to another HUD").key(Bound::Focused("Return")),
            picture: texture,
            icon: Icon::Picture,
            words: if texture.is_none() {
                "HUD preview unavailable"
            } else {
                ""
            },
            busy: false,
        }
        .show_part(
            ui,
            [image_w, height],
            marked.as_ref().map_or(&[], |lines| &lines[..]),
            [
                [0.0; 2],
                [
                    frame[0] / hud_edit::render::W as f32,
                    frame[1] / hud_edit::render::H as f32,
                ],
            ],
        );
        let touch = stage.touch;
        let under = preview.and_then(|p| {
            let at = ui.io().mouse_pos();
            let local = [
                (at[0] - touch.min[0]) / image_w * frame[0],
                (at[1] - touch.min[1]) / height * frame[1],
            ];
            p.pieces
                .iter()
                .rev()
                .find(|(_, rect, drawn)| *drawn && rect.contains_point(local))
                .map(|&(key, _, _)| key)
        });
        if stage.at.is_some() {
            select(cx.app, game, under);
        }
        if touch.key(ui, Key::Enter) || touch.key(ui, Key::Space) {
            select(cx.app, game, selected);
        }
        if touch.pressed {
            cx.app.sandbox_design.compare.pressed = under.map(|key| Pick { game, key });
        }
        if let Some(start) = cx.app.sandbox_design.compare.pressed.filter(|start| start.game == game)
            && let Some(piece) = hud(cx.app, game).and_then(|h| h.widget(start.key))
        {
            drag::carry(ui, &touch, || Carried {
                what: Cargo::Entry {
                    of: DRAG.into(),
                    key: cargo_key(start),
                },
                name: widget_name(piece),
                icon: Icon::Picture,
                picture: None,
                count: 1,
            });
        }
        if touch.right_click(ui) {
            select(cx.app, game, under.or(selected));
        }
        let whole = cx.app.sandbox_design.compare.whole;
        if let Some(carried) = drag::land(ui, touch.min, touch.max, |carried| {
            let source = carried_piece(&carried.what)?;
            Some(
                prepare(cx.app, source, game, whole)
                    .map(|_| copy_label(whole).into())
                    .map_err(|err| err.lines().next().unwrap_or(&err).to_owned()),
            )
        }) && let Some(source) = carried_piece(&carried.what)
        {
            let result = transfer(cx.app, source, game, whole);
            cx.app.sandbox_design.compare.message = Some(result.map(|()| "Piece copied"));
        }
        if let Some(_menu) = menu::context(ui, "compare-hud-piece", &touch) {
            let chosen = pick(cx.app)
                .and_then(|source| corresponding(cx.app, source, game))
                .map(|key| Pick { game, key });
            if MenuRow::new("compare-copy-source", "Copy")
                .does("Remembers this piece for pasting onto another HUD")
                .key(Bound::Own("Cmd+C"))
                .off(chosen.is_none().then_some(PICK_FIRST))
                .show(ui)
            {
                cx.app.sandbox_design.compare.clipboard = chosen;
            }
            let clipboard = cx.app.sandbox_design.compare.clipboard;
            let refusal = clipboard.map_or_else(
                || Some("Copy a piece first".into()),
                |source| prepare(cx.app, source, game, whole).err(),
            );
            if MenuRow::new("compare-paste", "Paste")
                .does("Pastes the copied piece onto this HUD")
                .key(Bound::Own("Cmd+V"))
                .off(refusal.as_deref().and_then(|e| e.lines().next()))
                .show(ui)
            {
                paste(cx.app, game);
            }
        }
    }
    touch::end_at(ui, [x, y + size::row() + height]);
    if cx.focused {
        keyboard(ui, cx.app, true);
    }
}

fn cargo_key(pick: Pick) -> String {
    let kind = if pick.key.kind == WidgetKind::Bitmap {
        "image"
    } else {
        "text"
    };
    format!("{}:{kind}:{}", pick.game, pick.key.index)
}

fn carried_piece(cargo: &Cargo) -> Option<Pick> {
    let Cargo::Entry { of, key } = cargo else { return None };
    if of != DRAG {
        return None;
    }
    let (game, key) = key.split_once(':')?;
    let (kind, index) = key.split_once(':')?;
    let kind = match kind {
        "image" => WidgetKind::Bitmap,
        "text" => WidgetKind::Text,
        _ => return None,
    };
    Some(Pick {
        game: game.parse().ok()?,
        key: WidgetKey {
            kind,
            index: index.parse().ok()?,
        },
    })
}

fn ring(rect: Rect, [w, h]: [f32; 2]) -> [Over; 4] {
    let a = [(rect.x0 - 2.0) / w, (rect.y0 - 2.0) / h];
    let b = [(rect.x1 + 2.0) / w, a[1]];
    let c = [b[0], (rect.y1 + 2.0) / h];
    let d = [a[0], c[1]];
    [(a, b), (b, c), (c, d), (d, a)].map(|(from, to)| Over::Line { from, to, ink: t::GOLD })
}

fn select(app: &mut App, game: usize, key: Option<WidgetKey>) {
    let key = key.or_else(|| pick(app).and_then(|source| corresponding(app, source, game)));
    match super::select_game(app, game) {
        Ok(()) => {
            app.sandbox_design.pick = key;
            app.sandbox_design.compare.message = None;
        }
        Err(why) => app.sandbox_design.compare.message = Some(Err(why)),
    }
}

fn destination(app: &App, from: usize) -> usize {
    let configured = app.sandbox_design.compare.destination;
    configured
        .filter(|&game| game != from && hud(app, game).is_some())
        .unwrap_or_else(|| {
            [1, 0, 2]
                .into_iter()
                .find(|&game| game != from && hud(app, game).is_some())
                .unwrap_or((from + 1) % GAMES.len())
        })
}

pub(crate) fn pane(id: &str, cx: &mut Cx<'_, '_>) {
    match id {
        "differences" => differences(cx.ui, cx.app, cx.room),
        "copy" => {
            copy_controls(cx.ui, cx.app);
            if cx.focused {
                keyboard(cx.ui, cx.app, false);
            }
        }
        _ => {}
    }
}

fn copy_label(whole: bool) -> &'static str {
    if whole { "Copy whole piece" } else { "Copy look" }
}

fn copy_controls(ui: &Ui, app: &mut App) {
    let from = app.sandbox_design.game;
    let whole = app.sandbox_design.compare.whole;
    let note = format!("Copy from {}", GAMES.get(from).unwrap_or(&"selected HUD"));
    words::body(ui, note);
    let form = Settings::new(ui, &["Copy", "To"]);
    if let Some(mode) = form.show(ui, "Copy", |_| {
        tabs::segmented_tips(
            ui,
            &["Look", "Whole piece"],
            &[
                "Copies the artwork and keeps the destination placement and behaviour",
                "Copies artwork, placement and behaviour when the destination has the dependencies",
            ],
            "compare-copy-mode",
            usize::from(whole),
        )
    }) {
        app.sandbox_design.compare.whole = mode != 0;
    }
    let mut to = destination(app, from);
    let destinations = (0..GAMES.len())
        .filter(|&game| game != from && hud(app, game).is_some())
        .collect::<Vec<_>>();
    let options = destinations.iter().map(|&game| TITLES[game]).collect::<Vec<_>>();
    let shown = if options.is_empty() {
        "No other HUD available"
    } else {
        TITLES[to]
    };
    if let Some(pos) = form.show(ui, "To", |width| {
        Combo::new(
            "compare-destination",
            Tip::new("Destination", "Chooses the HUD that receives the piece"),
            shown,
            width,
        )
        .off(options.is_empty().then_some("Open a level with another HUD installed"))
        .choose(
            ui,
            &options,
            destinations.iter().position(|&game| game == to).unwrap_or(0),
        )
    }) {
        to = destinations[pos];
        app.sandbox_design.compare.destination = Some(to);
    }
    let whole = app.sandbox_design.compare.whole;
    let disabled = pick(app)
        .ok_or_else(|| PICK_FIRST.to_owned())
        .and_then(|p| prepare(app, p, to, whole))
        .err();
    let button = Button::new(
        "compare-apply",
        copy_label(whole),
        "Copies the selected piece to the destination HUD",
    )
    .tone(Tone::Primary)
    .icon(Icon::Copy)
    .key(Bound::Focused("Return"))
    .off(disabled.as_deref().and_then(|e| e.lines().next()));
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0];
    let width = button.natural(ui).min(room).max(1.0);
    ui.set_cursor_screen_pos([x + (room - width).max(0.0), y]);
    if button.width(width).show(ui) {
        let result = copy(app, from, to, whole);
        app.sandbox_design.compare.message = Some(result.map(|()| "Piece copied"));
    }
    if let Some(detail) = disabled.as_deref().and_then(|e| e.split_once('\n')) {
        tips::last(ui, &Tip::new(copy_label(whole), detail.0).note(detail.1));
    }
    if let Some(result) = &app.sandbox_design.compare.message {
        let (level, message) = match result {
            Ok(words) => (Level::Done, *words),
            Err(err) => (
                Level::Warning,
                err.lines().next().unwrap_or("The piece could not be copied"),
            ),
        };
        feedback::explain(ui, level, message, room);
    }
    if let Some(game) = app.sandbox_design.compare.last_target
        && let Some(session) = app.sandbox_design.sessions[game].as_ref()
    {
        let (undo, redo) = (session.can_undo(), session.can_redo());
        if undo
            && Button::new("compare-undo", "Undo", "Undoes the last edit to this destination HUD")
                .icon(Icon::Undo)
                .show(ui)
        {
            history(app, false);
        }
        if undo && redo {
            ui.same_line();
        }
        if redo
            && Button::new(
                "compare-redo",
                "Redo",
                "Restores the last undone edit to this destination HUD",
            )
            .icon(Icon::Redo)
            .show(ui)
        {
            history(app, true);
        }
    }
}

pub(super) fn can_step(app:&App)->(bool,bool) {
    let d=&app.sandbox_design;
    d.compare.last_target.and_then(|i|d.sessions[i].as_ref())
        .map_or((false,false),|s|(s.can_undo(),s.can_redo()))
}

/// Route the page's Edit menu and global undo to the destination session.
/// Each successful transfer uses one unmerged HudSession write.
pub(crate) fn history(app: &mut App, redo: bool) -> bool {
    let Some(game) = app.sandbox_design.compare.last_target else {
        return false;
    };
    let Some(session) = app.sandbox_design.sessions[game].as_mut() else {
        return false;
    };
    let label = if redo { session.redo() } else { session.undo() };
    if label.is_some() {
        app.sandbox_design.compare.message = Some(Ok(if redo { "Edit redone" } else { "Edit undone" }));
    }
    label.is_some()
}

fn paste(app: &mut App, game: usize) {
    let whole = app.sandbox_design.compare.whole;
    let result = app
        .sandbox_design
        .compare
        .clipboard
        .ok_or("Copy a piece first".to_owned())
        .and_then(|source| transfer(app, source, game, whole));
    app.sandbox_design.compare.message = Some(result.map(|()| "Piece pasted"));
}

fn keyboard(ui: &Ui, app: &mut App, picture: bool) {
    let io = ui.io();
    keys::here(|| {
        vec![Works {
            place: "Compare HUDs",
            rows: [
                ("Cmd+C", "Copy the selected piece"),
                ("Cmd+V", "Paste the copied piece"),
                ("Tab", "Move between the controls"),
                ("Return", "Activate the focused control"),
            ]
            .into_iter()
            .map(|(chord, does)| (Bound::Own(chord).chord(), does.to_owned()))
            .collect(),
        }]
    });
    if crate::ui::interact::text_active(ui)
        || touch::posed().is_some()
        || drag::carrying()
        || !(io.key_super() || io.key_ctrl())
        || io.key_shift()
        || io.key_alt()
    {
        return;
    }
    let game = app.sandbox_design.game;
    if ui.is_key_pressed_with_repeat(Key::C, false) {
        let chosen = pick(app);
        app.sandbox_design.compare.clipboard = chosen;
        app.sandbox_design.compare.message = Some(chosen.map(|_| "Piece ready to paste").ok_or(PICK_FIRST.to_owned()));
    }
    if ui.is_key_pressed_with_repeat(Key::V, false) {
        let to = if picture { game } else { destination(app, game) };
        paste(app, to);
    }
}

struct Facts {
    name: String,
    position: String,
    split: String,
    art: String,
    shader: String,
    visibility: String,
    inputs: String,
    effects: String,
}

fn facts(app: &App, game: usize, key: WidgetKey) -> Option<Facts> {
    let session = app.sandbox_design.sessions[game].as_ref()?;
    let w = session.hud()?.widget(key)?;
    let location = match w.anchor() {
        0 => "Top right",
        1 => "Top left",
        2 => "Bottom left",
        3 => "Bottom right",
        4 => "Centre",
        _ => "Unknown anchor",
    };
    let (x, y) = w.offset(Mode::Full);
    let (hx, hy) = w.offset(Mode::Half);
    let (qx, qy) = w.offset(Mode::Quarter);
    let tag = |id: Option<TagId>| {
        id.map_or_else(
            || "None".into(),
            |id| {
                let name = session.tag_name(id);
                if name == id.to_string() {
                    "Missing tag".into()
                } else {
                    name
                }
            },
        )
    };
    let state = &app.hud.state;
    let visible = !state.gate || hud_edit::state::shown(w.state(), state.masks());
    let inputs = w
        .inputs()
        .into_iter()
        .filter(|&input| input != 0)
        .map(|input| humanise(hud_edit::state::input_name(input).unwrap_or("Unidentified input")))
        .collect::<Vec<_>>()
        .join(", ");
    Some(Facts {
        name: widget_name(w),
        position: format!("{location} ({x}, {y})"),
        split: format!("Half ({hx}, {hy}) · Quarter ({qx}, {qy})"),
        art: if w.key.kind == WidgetKind::Bitmap {
            tag(w.bitmap())
        } else {
            hud_edit::layout::text_font(w.font(Mode::Full))
                .map_or_else(|| "No font".into(), |font| format!("Font {font}"))
        },
        shader: tag(w.shader()),
        visibility: if visible { "Shown" } else { "Hidden" }.into(),
        inputs: if inputs.is_empty() { "None".into() } else { inputs },
        effects: w.effects().to_string(),
    })
}

fn difference_rows(app: &App, selected: Pick) -> Vec<(&'static str, [String; 3])> {
    let facts: [_; 3] =
        std::array::from_fn(|game| corresponding(app, selected, game).and_then(|key| facts(app, game, key)));
    let fields: [(&str, fn(&Facts) -> &String); 8] = [
        ("Piece", |f| &f.name),
        ("Position", |f| &f.position),
        ("Split screen", |f| &f.split),
        ("Artwork", |f| &f.art),
        ("Shader", |f| &f.shader),
        ("Current state", |f| &f.visibility),
        ("Game inputs", |f| &f.inputs),
        ("Animation effects", |f| &f.effects),
    ];
    fields
        .into_iter()
        .filter_map(|(name, get)| {
            let cells = std::array::from_fn(|i| {
                facts[i].as_ref().map_or_else(
                    || {
                        if hud(app, i).is_some() {
                            "No matching piece"
                        } else {
                            "HUD unavailable"
                        }
                        .into()
                    },
                    |f| get(f).clone(),
                )
            });
            cells
                .iter()
                .skip(1)
                .any(|cell| cell != &cells[0])
                .then_some((name, cells))
        })
        .collect()
}

fn differences(ui: &Ui, app: &App, room: [f32; 2]) {
    let Some(selected) = pick(app) else {
        words::muted(ui, "Pick a piece to see how it differs between HUDs");
        return;
    };
    let rows = difference_rows(app, selected);
    if rows.is_empty() {
        words::muted(ui, "This piece has the same settings on all three HUDs");
        return;
    }
    let Some(table) = Table::data(ui, "compare-hud-differences", 4, room) else {
        return;
    };
    let name = hud(app, selected.game)
        .and_then(|h| h.widget(selected.key))
        .map(widget_name)
        .unwrap_or_default();
    for head in [name.as_str(), GAMES[0], GAMES[1], GAMES[2]] {
        table.column(head, None);
    }
    table.freeze_head();
    table.head(&[]);
    for (name, cells) in rows {
        table.row(size::row());
        table.next_cell();
        words::body(ui, name);
        for value in cells {
            table.next_cell();
            let shown = if matches!(name, "Artwork" | "Shader") {
                value.rsplit('\\').next().unwrap_or(&value).replace('_', " ")
            } else {
                value.clone()
            };
            words::body(ui, words::fit(ui, &shown, ui.content_region_avail()[0]));
            if shown != value {
                tips::last(ui, &Tip::new(name, &shown).note(&value));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::CacheType;
    use map::build::{Block, TagPayload, TagSet};
    use map::flat_bitmap::{FlatBitmap, Sequence};
    use scenario_edit::MapSource;

    const PANEL: WidgetKey = WidgetKey {
        kind: WidgetKind::Bitmap,
        index: 0,
    };

    fn art(set: &mut TagSet, name: &str) -> TagId {
        FlatBitmap {
            kind: 4,
            size: (8, 8),
            pixels: vec![255; 8 * 8 * 4],
            sequences: vec![Sequence {
                name: "Whole".into(),
                first_image: 0,
                image_count: 1,
                sprites: Vec::new(),
            }],
        }
        .convert()
        .unwrap()
        .install(set, name)
        .unwrap()
    }

    fn session(donor: bool, missing: bool) -> (HudSession, TagId) {
        let mut set = TagSet::new(CacheType::Multiplayer, "compare", "invented\\compare");
        for group in [*b"nhdt", *b"bitm", *b"shad"] {
            set.add_group(FourCC(group), None, None);
        }
        let other = if donor {
            None
        } else {
            Some(art(&mut set, "invented\\destination"))
        };
        let shared = if missing {
            None
        } else {
            Some(art(&mut set, "invented\\shared"))
        };
        let used = other.or(shared).unwrap();
        let shader = set
            .add_tag(
                FourCC(*b"shad"),
                "invented\\shader",
                TagPayload::Built(Block::zeroed(16)),
            )
            .unwrap();
        let mut widget = Block::zeroed(bitmap::SPECIAL + 4);
        widget.string_id(bitmap::NAME as u32, "panel");
        widget.tag_ref(bitmap::BITMAP as u32, used);
        widget.tag_ref(bitmap::SHADER as u32, shader);
        widget.put_u16(bitmap::ANCHOR, if donor { 0 } else { 2 });
        widget.put_u16(bitmap::FLAGS, if donor { 1 } else { 0 });
        widget.bytes[bitmap::INPUTS] = if donor { 20 } else { 1 };
        widget.put_u16(bitmap::OFFSETS[0], if donor { 10 } else { 40 });
        let mut root = Block::zeroed(hud_edit::layout::ROOT_SIZE);
        root.block(hud_edit::layout::ROOT_BITMAPS as u32, 1, widget);
        let id = set
            .add_tag(FourCC(*b"nhdt"), "invented\\unit", TagPayload::Built(root))
            .unwrap();
        let source = MapSource {
            bytes: Some(set.build().unwrap().0.into()),
            ..MapSource::file("compare.map")
        };
        let mut session = HudSession::open_with(source, "Compare", None).unwrap();
        session.select(id).unwrap();
        (session, shared.unwrap_or(used))
    }

    fn with_sessions(missing: bool) -> (App, TagId, TagId) {
        let (source, source_art) = session(true, false);
        let (destination, destination_art) = session(false, missing);
        let mut app = App::new();
        app.sandbox_design.sessions = [Some(source), Some(destination), None];
        app.sandbox_design.game = 0;
        app.sandbox_design.pick = Some(PANEL);
        (app, source_art, destination_art)
    }

    fn target(app: &App) -> &Widget {
        hud(app, 1).unwrap().widget(PANEL).unwrap()
    }

    #[test]
    fn look_remaps_the_art_and_keeps_the_destination_placement_and_inputs() {
        let (mut app, source_art, dest_art) = with_sessions(false);
        assert_ne!(source_art, dest_art);
        let before = target(&app).clone();
        copy(&mut app, 0, 1, false).unwrap();
        assert_eq!(target(&app).bitmap(), Some(dest_art));
        assert_eq!(target(&app).anchor(), before.anchor());
        assert_eq!(target(&app).offset(Mode::Full), before.offset(Mode::Full));
        assert_eq!(target(&app).inputs(), before.inputs());
        assert_eq!(target(&app).shader(), before.shader());
        assert_eq!(app.sandbox_design.sessions[1].as_ref().unwrap().history().count(), 1);
        assert!(history(&mut app, false));
        assert_eq!(target(&app), &before);
        assert!(history(&mut app, true));
        assert_eq!(target(&app).bitmap(), Some(dest_art));
    }

    #[test]
    fn whole_piece_translates_placement_behaviour_and_references() {
        let (mut app, _, art) = with_sessions(false);
        let donor = hud(&app, 0).unwrap().widget(PANEL).unwrap().clone();
        copy(&mut app, 0, 1, true).unwrap();
        let after = target(&app);
        assert_eq!(after.bitmap(), Some(art));
        assert_ne!(after.shader(), donor.shader());
        assert_eq!(after.anchor(), donor.anchor());
        assert_eq!(after.offset(Mode::Full), donor.offset(Mode::Full));
        assert_eq!(after.inputs(), donor.inputs());
        assert_ne!(after.bytes, donor.bytes);
        let differences = difference_rows(&app, Pick { game: 0, key: PANEL });
        let positions = differences.iter().find(|r| r.0 == "Position").unwrap();
        assert_eq!(positions.1[0], positions.1[1]);
        assert_eq!(positions.1[2], "HUD unavailable");
    }

    #[test]
    fn a_missing_dependency_never_writes_or_creates_an_undo_step() {
        let (mut app, _, _) = with_sessions(true);
        let before = target(&app).clone();
        let problem = copy(&mut app, 0, 1, true).unwrap_err();
        assert!(problem.starts_with("The destination does not have the artwork"));
        assert_eq!(target(&app), &before);
        assert!(!app.sandbox_design.sessions[1].as_ref().unwrap().can_undo());
    }

    #[test]
    fn health_follows_the_destination_shield_in_each_screen_mode() {
        fn place(mut widget: Widget, anchor: u16, offsets: [(i16, i16); 3]) -> Widget {
            widget.bytes[bitmap::ANCHOR..bitmap::ANCHOR + 2].copy_from_slice(&anchor.to_le_bytes());
            for (mode, offset) in Mode::ALL.into_iter().zip(offsets) {
                widget.set_offset(mode, offset);
            }
            widget
        }
        let (mut app, _, _) = with_sessions(false);
        for session in app.sandbox_design.sessions.iter_mut().flatten() {
            session
                .set(PANEL, "special", hud_edit::Value::Int(SPECIAL_SHIELD.into()), false)
                .unwrap();
        }
        let mut source = hud(&app, 0).unwrap().clone();
        let destination = hud(&app, 1).unwrap();
        let shield = source.widget(PANEL).unwrap();
        let health_offsets = Mode::ALL.map(|mode| {
            let (x, y) = shield.offset(mode);
            (x + 3, y + 9)
        });
        let mut health = place(shield.clone(), shield.anchor(), health_offsets);
        health.key.index = 1;
        health.bytes[bitmap::SPECIAL..bitmap::SPECIAL + 2].fill(0);
        health.bytes[bitmap::INPUTS] = 17;
        source.widgets.push(health.clone());
        let target = destination.widget(PANEL).unwrap();
        let expected = Mode::ALL.map(|mode| {
            let (x, y) = target.offset(mode);
            (x + 3, y + 9)
        });
        assert_eq!(
            fit_health(&health, &source, destination),
            Ok((target.anchor(), expected))
        );
    }

    #[test]
    fn pressing_copy_look_changes_the_destination_and_shows_undo() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([730.0, 400.0], 1.0) else {
            return;
        };
        let (mut app, _, art) = with_sessions(false);
        let draw = |h: &mut Headless, app: &mut App| {
            h.draw(|ui| {
                ui.window("Compare copy")
                    .position([20.0, 20.0], dear_imgui_rs::Condition::Always)
                    .size([310.0, 330.0], dear_imgui_rs::Condition::Always)
                    .build(|| copy_controls(ui, app));
            })
            .unwrap();
        };
        let press = |h: &mut Headless, app: &mut App, label: &str| {
            let ([x0, y0, x1, y1], _) = h.scene.find(label).unwrap();
            let at = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            for down in [false, true, false] {
                h.mouse(at, down);
                draw(h, app);
            }
        };
        let before = target(&app).clone();
        draw(&mut h, &mut app);
        press(&mut h, &mut app, "Copy look###compare-apply");
        assert_eq!(target(&app).bitmap(), Some(art));
        assert!(h.scene.find("Undo###compare-undo").is_ok());
        press(&mut h, &mut app, "Undo###compare-undo");
        assert_eq!(target(&app), &before);
        assert!(h.scene.find("Redo###compare-redo").is_ok());
    }
}
