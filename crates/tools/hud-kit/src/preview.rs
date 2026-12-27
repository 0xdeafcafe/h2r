//! The preview (docs/tools/hud-kit/hud-kit.md, "The preview and the checks"): on
//! `hud_edit::render`'s 640 by 480 canvas, the player's retail `nhdt` at a
//! `HudState`, then the compiled kit widgets through the same draw with
//! the values answered as the runtime's hooks answer them, then the
//! channels: the prompt line and a notification at their points, and the
//! training box around its text; a world mark's lines, projected from the
//! HUD's sample scene. Each picture comes with where every element
//! landed, for the JSON and the checks.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use hud_edit::Mode;
use hud_edit::model::Widget;
use hud_edit::place::{self, Frame, Rect};
use hud_edit::render::{self, Answers, Canvas, Cover, FALLBACK_CHAR, Fonts, Look, Placed, Sprite};
use hud_edit::shapes::{self, Held};
use hud_edit::state::{Grenade, HudState};
use serde_json::{Value as Json, json};

use crate::compile::{AsHudEdit, Compiled};
use crate::model::{
    Element, Font, GAUGE_FONT, Glyphs, Hud, Kind, NAVPOINT_FONT, Style, Value,
    Values, WORLD_FONT,
};
use hud_kit_core::world::{self, Pose, Shape};
use crate::rects::{MESSAGE_LINE, PROMPT_DOWN, TRAINING_PAD};
use crate::source::{Colours, Source};

/// The metadata address the preview gives the kit's widget block (the
/// runtime's comes from `Builder::guest_alloc`).
pub const KIT_BASE: u32 = 0xf000_0000;
/// The kit's HUD's index in the list `hud_edit::render` draws (0 is the
/// retail player's).
pub const KIT: usize = 1;
/// A `Dim` text's alpha, as a fraction of the game's (Design; slice 4
/// sets it against the game's own alpha at `HUD_TEXT_SETUP`).
pub const DIM_ALPHA: f32 = 0.5;
/// An `Inactive` text's or sprite's alpha, as a fraction of the game's
/// (greyed as well).
pub const INACTIVE_ALPHA: f32 = 0.7;
/// The preview's navpoint: its point is a sample, this fraction of the
/// frame's width and height from the frame's centre (the runtime's is the
/// strip's stand point projected, slice 6).
pub const NAVPOINT_SAMPLE: [f32; 2] = [0.2, -0.25];
/// The samples of a HUD's navpoints, by their order among its elements:
/// the first is [`NAVPOINT_SAMPLE`], and the others are apart from it and
/// from each other, so two navpoints shown at once do not draw their
/// numbers over each other. A navpoint past the last takes the last.
pub const NAVPOINT_SAMPLES: [[f32; 2]; 4] = [
    NAVPOINT_SAMPLE,
    [-0.22, -0.25],
    [0.0, -0.3],
    [0.34, -0.12],
];

/// The sample of a HUD's `ordinal`th navpoint ([`NAVPOINT_SAMPLES`]).
pub fn navpoint_sample(ordinal: usize) -> [f32; 2] {
    NAVPOINT_SAMPLES[ordinal.min(NAVPOINT_SAMPLES.len() - 1)]
}
/// The preview's world sample: where the origin of a HUD's sample scene
/// (`Describe::world`) is drawn, this fraction of the frame's width and
/// height from the frame's centre: on the floor ahead, under the reticle.
pub const WORLD_SAMPLE: [f32; 2] = [0.0, 0.22];
/// HUD pixels a world unit of the sample scene takes across, in a
/// fullscreen frame ([`WORLD_FRAME`] high); a smaller frame scales it.
pub const WORLD_SCALE: f32 = 130.0;
pub const WORLD_FRAME: f32 = 396.0;
/// How much of a unit of the scene's depth (+Y, away from the viewer)
/// goes up the screen: the floor seen from above and behind.
pub const WORLD_TILT: f32 = 0.5;
/// Pixels between a world mark's lines and its label below them: below,
/// as the guide's drift arrow is past the box on the other side.
pub const WORLD_LABEL_GAP: f32 = 3.0;

/// Where the sample scene's point `p` is drawn in `frame`: an oblique
/// view, +X to the right, +Y up the screen by [`WORLD_TILT`], +Z up. The
/// game's is the camera's.
pub fn project(frame: &Frame, p: [f32; 3]) -> [f32; 2] {
    let c = frame.anchor_point(4).expect("the centre");
    let (w, h) = (
        f32::from(frame.right - frame.left),
        f32::from(frame.bottom - frame.top),
    );
    let scale = WORLD_SCALE * h / WORLD_FRAME;
    [
        c[0] + WORLD_SAMPLE[0] * w + p[0] * scale,
        c[1] + WORLD_SAMPLE[1] * h - (p[1] * WORLD_TILT + p[2]) * scale,
    ]
}

/// Pixels between a navpoint's arrow and its marker: the marker is put
/// out from the point by the arrow's length and one more (E `0x0024ecae`
/// with `0x0024e9c7`'s return; S: the rest of its sum).
pub const NAVPOINT_GAP: f32 = 1.0;
/// Pixels between a navpoint's marker and the kit's number above it
/// (Design: the game draws no number).
pub const NAVPOINT_NUMBER_GAP: f32 = 2.0;
/// The message and training font: font id 6 fullscreen, 5 in split
/// screen (E `0x0024cfaf`..`0x0024cfc9`, `0x001e71d7`).
pub const MESSAGE_FONT: [i16; 2] = [6, 5];
/// The banner's top above the frame's bottom, in every screen mode (E
/// `0x0024d554`: the frame's height less 40).
pub const BANNER_UP: f32 = 40.0;
/// The retail HUD's state words the sheet starts from: word A `0x1000`,
/// the retail shield meter's show word. Each source adds the word the
/// widget on the motion tracker's rectangle shows on
/// (`source::retail_words`; S: that the game sets it whenever it draws the
/// tracker); the disc test checks the tracker and the shield meter draw
/// at the result.
pub const RETAIL_WORDS: [u16; 4] = [0x1000, 0, 0, 0];

/// A screen mode's name in file names, the JSON and the command line.
pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Full => "full",
        Mode::Half => "half",
        Mode::Quarter => "quarter",
    }
}

pub fn parse_mode(s: &str) -> Option<Mode> {
    Mode::ALL.into_iter().find(|m| mode_name(*m) == s)
}

/// The retail HUD states of the sheet at the state words `words`
/// (`Source::words`), the first the one pictures are drawn at: plain,
/// overshield, plasma grenades selected, zoomed.
pub fn retail_states(mode: Mode, words: [u16; 4]) -> Vec<HudState> {
    let base = HudState {
        mode,
        gate: true,
        words,
        ..HudState::default()
    };
    vec![
        base.clone(),
        HudState {
            shield: 2.0,
            ..base.clone()
        },
        HudState {
            grenade: Grenade::Plasma,
            ..base.clone()
        },
        HudState {
            zoomed: true,
            ..base
        },
    ]
}

/// One element as drawn.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub id: &'static str,
    pub kind: &'static str,
    pub channel: bool,
    /// A world mark or navpoint placed at a sample position. Its preview
    /// bounds check the drawing, but claim no fixed place on the screen.
    pub projected: bool,
    /// What holds it on a window that is not 4:3 (`hud_edit::shapes`).
    pub held: shapes::Anchor,
    /// Where it landed in this state (`None`: hidden in this mode, or
    /// nothing to place).
    pub rect: Option<Rect>,
    /// The area it may take in any state: a text's at its `longest`, else
    /// its rectangle.
    pub reserved: Option<Rect>,
    pub text: Option<String>,
    pub style: Style,
    pub fill: Option<f32>,
    pub angle: Option<f32>,
    /// Its value shows it.
    pub shown: bool,
    pub drawn: bool,
    /// Why it is not drawn.
    pub hidden: Option<String>,
    /// Its opaque pixels.
    pub cover: Option<Cover>,
    /// The engine font its text is in.
    pub font: Option<i16>,
    pub notes: Vec<String>,
    /// A world mark: its shape, and its lines as drawn. It lies in the
    /// world under the HUD, so it claims no rectangle of the screen and
    /// the overlap checks leave it out.
    pub world: Option<WorldDrawn>,
}

/// A world mark as the preview drew it.
#[derive(Clone, Debug)]
pub struct WorldDrawn {
    pub shape: Shape,
    /// Its sample pose in this state, if the HUD gives one.
    pub pose: Option<Pose>,
    /// How many line segments its shape gave.
    pub edges: usize,
    /// The screen rectangle its lines and label cover.
    pub bounds: Option<Rect>,
    /// The screen rectangle its label covers, if it has one.
    pub label: Option<Rect>,
}

/// One picture: a HUD at a state and a screen mode.
pub struct Shot {
    pub hud: &'static str,
    pub state: String,
    pub mode: Mode,
    pub canvas: Canvas,
    pub frame: Frame,
    /// The retail widgets.
    pub retail: Vec<Placed>,
    pub elements: Vec<Drawn>,
}

impl Shot {
    pub fn element(&self, id: &str) -> Option<&Drawn> {
        self.elements.iter().find(|d| d.id == id)
    }
    /// Its pieces for the sheet of every shape ([`shapes::Sheet::put`]):
    /// the retail HUD's under the kit's.
    pub fn held(&self) -> Vec<Held<'_>> {
        let ours = self.elements.iter().map(|d| {
            let rect = d.rect.or(d.world.as_ref().and_then(|w| w.bounds)).filter(|_| d.drawn);
            Held { anchor: d.held, rect, cover: d.cover.as_ref() }
        });
        self.retail.iter().map(Held::from).chain(ours).collect()
    }
    /// `<hud>-<state>-<mode>`.
    pub fn stem(&self) -> String {
        format!("{}-{}-{}", self.hud, self.state, mode_name(self.mode))
    }
}

/// What holds a channel on a window that is not 4:3, as the game's own
/// lines are: the prompt and the notifications with the top left corner,
/// the timed line with the middle of the bottom
/// (`render_aspect`, `centre_message_lines`). A mark goes with the world
/// under it, whose middle stays the window's.
fn channel_held(kind: &Kind) -> shapes::Anchor {
    match kind {
        Kind::Message { .. } | Kind::Prompt { .. } => shapes::Anchor::TopLeft,
        Kind::Banner { .. } => shapes::Anchor::Bottom,
        _ => shapes::Anchor::Centre,
    }
}

/// A text's colour for its style on top of `base`.
pub fn style_colour(base: [u8; 4], style: Style, colours: &Colours) -> [u8; 4] {
    match style {
        Style::Normal => base,
        Style::Dim => [
            base[0],
            base[1],
            base[2],
            (f32::from(base[3]) * DIM_ALPHA).round() as u8,
        ],
        Style::Inactive => Look {
            alpha: INACTIVE_ALPHA,
            grey: true,
        }
        .apply(base),
        // The record's colour at its start (`hudg::Flash::start`); the
        // curve over `since_tick` is slice 4's.
        Style::Flash(p) => colours.flash(p),
        // The go green, a world mark's alone (`world::GO_GREEN`).
        Style::Go => {
            let [r, g, b] = world::GO_GREEN.map(|v| (v * 255.0).round() as u8);
            [r, g, b, base[3]]
        }
        // The preview has no map to read the team colours from: its own
        // stand-ins (S, [`PREVIEW_TEAMS`]); the game reads the map's.
        Style::Team(n) => {
            let [r, g, b] = PREVIEW_TEAMS[usize::from(n) % PREVIEW_TEAMS.len()];
            [r, g, b, base[3]]
        }
        // A gizmo axis' colour (`world::AXIS_COLOURS`), a world mark's
        // alone.
        Style::Axis(n) => {
            let [r, g, b] = world::AXIS_COLOURS[usize::from(n) % world::AXIS_COLOURS.len()]
                .map(|v| (v * 255.0).round() as u8);
            [r, g, b, base[3]]
        }
    }
}

/// The colours the preview draws `Style::Team(n)` in: stand-ins of ours,
/// one per team, apart enough to tell on the sheet. S: not the game's
/// (docs/tools/hud-kit/hud-kit.md, "Colours"; the runtime reads the map's own).
pub const PREVIEW_TEAMS: [[u8; 3]; world::TEAMS as usize] = [
    [220, 70, 60],
    [70, 110, 230],
    [230, 200, 60],
    [70, 190, 90],
    [235, 140, 50],
    [160, 90, 210],
    [230, 130, 170],
    [160, 160, 160],
];

/// How a bitmap element's texels are drawn for its style: as they are
/// (`Normal`, `Flash`), faded (`Dim`), greyed (`Inactive`).
pub fn style_look(style: Style) -> Option<Look> {
    match style {
        Style::Normal | Style::Flash(_) | Style::Go | Style::Team(_) | Style::Axis(_) => None,
        Style::Dim => Some(Look {
            alpha: DIM_ALPHA,
            grey: false,
        }),
        Style::Inactive => Some(Look {
            alpha: INACTIVE_ALPHA,
            grey: true,
        }),
    }
}

/// What the runtime's hooks answer for the kit's widgets.
struct KitAnswers<'a> {
    hud: &'a Hud,
    compiled: &'a Compiled,
    values: &'a Values,
    mode: Mode,
    colours: &'a Colours,
}

impl KitAnswers<'_> {
    fn of(&self, h: usize, w: &Widget) -> Option<(&Element, Value)> {
        if h != KIT {
            return None;
        }
        let e = self.hud.element(&w.name)?;
        Some((e, self.values.get(e.id).cloned().unwrap_or_default()))
    }
}

impl Answers for KitAnswers<'_> {
    /// A gauge is placed by the HUD editor and not drawn by it: its
    /// picture is [`gauge`]'s, from the code that draws it.
    fn shown(&self, h: usize, w: &Widget) -> Option<bool> {
        let (e, v) = self.of(h, w)?;
        Some(
            v.shown
                && e.at.offset(self.mode).is_some()
                && !matches!(e.kind, Kind::Gauge { .. }),
        )
    }
    /// `hud_input1` as the runtime's input hook gives it: the fill, or a
    /// cropped meter's ramp at the fill (`hud_kit_core::records::Widget::input`).
    fn fill(&self, h: usize, w: &Widget) -> Option<f32> {
        let (e, v) = self.of(h, w)?;
        if !matches!(e.kind, Kind::Meter { .. }) {
            return None;
        }
        Some(match self.compiled.widget(e.id) {
            Some(c) => c.input(v.fill),
            None => v.fill.clamp(0.0, 1.0),
        })
    }
    fn text(&self, h: usize, w: &Widget) -> Option<String> {
        let (e, v) = self.of(h, w)?;
        matches!(e.kind, Kind::Text { .. }).then_some(v.text)
    }
    fn colour(&self, h: usize, w: &Widget) -> Option<[u8; 4]> {
        let (e, v) = self.of(h, w)?;
        matches!(e.kind, Kind::Text { .. })
            .then(|| style_colour(self.colours.widget, v.style, self.colours))
    }
    fn angle(&self, h: usize, w: &Widget) -> Option<f32> {
        let (e, v) = self.of(h, w)?;
        matches!(e.kind, Kind::Pointer { .. }).then_some(v.angle)
    }
    fn look(&self, h: usize, w: &Widget) -> Option<Look> {
        let (e, v) = self.of(h, w)?;
        e.kind.art().and_then(|_| style_look(v.style))
    }
    fn crop(&self, h: usize, w: &Widget) -> Option<[f32; 4]> {
        let (e, _) = self.of(h, w)?;
        self.compiled.widget(e.id)?.crop
    }
}

/// The size of each line of `text` in font `font` (none: one empty line).
pub fn line_sizes(fonts: Option<&Fonts>, font: i16, text: &str) -> Vec<[f32; 2]> {
    text.split('\n')
        .map(|l| render::text_size(fonts, font, l))
        .collect()
}

/// A block of lines: its width (the widest) and height (the sum).
fn block_size(lines: &[[f32; 2]]) -> [f32; 2] {
    [
        lines.iter().map(|s| s[0]).fold(0.0, f32::max),
        lines.iter().map(|s| s[1]).sum(),
    ]
}

/// Draws one line at `at` (its top left), into `cover`.
fn blit(
    canvas: &mut Canvas,
    cover: &mut Cover,
    fonts: Option<&Fonts>,
    font: i16,
    text: &str,
    colour: [u8; 4],
    at: [f32; 2],
) {
    let [x0, y0] = [at[0].round() as i32, at[1].round() as i32];
    match fonts.and_then(|f| f.render(font, text, colour)) {
        Some((b, _)) => {
            for y in 0..b.height {
                for x in 0..b.width {
                    let i = ((y * b.width + x) * 4) as usize;
                    let c = [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]];
                    let (cx, cy) = (x0 + x as i32, y0 + y as i32);
                    if c[3] > 64 {
                        cover.set(cx, cy);
                    }
                    canvas.blend(cx, cy, c);
                }
            }
        }
        // hud_edit's stand-in: a bar per character.
        None => {
            let [rw, rh] = render::text_size(None, font, text).map(|v| v as i32);
            for y in 2..rh - 2 {
                for x in 0..rw {
                    if x % FALLBACK_CHAR[0] as i32 != 6 {
                        if colour[3] > 64 {
                            cover.set(x0 + x, y0 + y);
                        }
                        canvas.blend(x0 + x, y0 + y, colour);
                    }
                }
            }
        }
    }
}

/// A gauge as the game's text draw draws it: the picture of its fill
/// (`Glyphs::picture`, the pixels the fonts are served with) with its
/// top-left corner at the widget's point `point`, in the kit text colour
/// for its style; a flash is drawn as `Normal`, as the runtime draws it
/// and as a meter's is ([`style_look`]). The picture comes from the code that draws it, so the
/// synthetic source, which has no fonts, draws the same one; on a disc
/// the `glyphs` check holds the served font to having each of them. A
/// gauge shown with no picture, or one of another size than it claims,
/// is not drawn and says why.
fn gauge(
    canvas: &mut Canvas,
    colours: &Colours,
    mode: Mode,
    e: &Element,
    glyphs: &Glyphs,
    v: &Value,
    point: Option<[f32; 2]>,
) -> Drawn {
    let in_mode = e.at.offset(mode).is_some();
    let size = [f32::from(glyphs.size.0), f32::from(glyphs.size.1)];
    let rect = point
        .filter(|_| in_mode)
        .map(|p| place::text_rect(p, size, 0));
    let mut notes = Vec::new();
    let mut cover = None;
    let mut drawn = false;
    if let Some(r) = rect.filter(|_| v.shown) {
        let unit = glyphs.unit(v.fill);
        match glyphs.picture(v.fill) {
            Some(p) if (i32::from(p.width), i32::from(p.height))
                == (i32::from(glyphs.size.0), i32::from(glyphs.size.1)) =>
            {
                let style = match v.style {
                    Style::Flash(_) => Style::Normal,
                    s => s,
                };
                let colour = style_colour(colours.widget, style, colours);
                let [x0, y0] = [r.x0.round() as i32, r.y0.round() as i32];
                let width = usize::from(p.width).max(1);
                let mut c = Cover::new();
                for (n, px) in p.pixels.iter().enumerate() {
                    let alpha = u32::from(*px >> 12) * 17 * u32::from(colour[3]) / 255;
                    let (x, y) = (x0 + (n % width) as i32, y0 + (n / width) as i32);
                    // Opaque as the text draw counts it.
                    if alpha > 64 {
                        c.set(x, y);
                    }
                    drawn |= canvas.blend(x, y, [colour[0], colour[1], colour[2], alpha as u8]);
                }
                cover = Some(c);
            }
            Some(p) => notes.push(format!(
                "its picture U+{unit:04X} is {} by {}, not the {} by {} it claims",
                p.width, p.height, glyphs.size.0, glyphs.size.1
            )),
            None => notes.push(format!("no code of ours draws U+{unit:04X}")),
        }
    }
    let hidden = if !in_mode {
        Some(format!("no {} offset", mode.label()))
    } else if !v.shown {
        Some("not shown in this state".to_owned())
    } else {
        None
    };
    Drawn {
        id: e.id,
        kind: e.kind.name(),
        channel: false,
        projected: false,
        held: shapes::Anchor::Centre,
        rect,
        reserved: rect,
        text: None,
        style: v.style,
        fill: Some(v.fill),
        angle: None,
        shown: v.shown,
        drawn,
        hidden,
        cover,
        font: Some(GAUGE_FONT.engine()),
        notes,
        world: None,
    }
}

/// Where a channel's text block sits for a block of `size`: its
/// rectangle (a training box's includes its margin).
fn channel_rect(kind: &Kind, frame: &Frame, mode: Mode, size: [f32; 2]) -> Rect {
    let split = usize::from(mode != Mode::Full);
    let start = [
        f32::from(frame.left),
        f32::from(frame.top) + PROMPT_DOWN[split],
    ];
    match kind {
        Kind::Prompt { .. } => Rect {
            x0: start[0],
            y0: start[1],
            x1: start[0] + size[0],
            y1: start[1] + size[1],
        },
        // The notifications start below the first line's box (S: the
        // order of 0x0024d33a's list against the first line).
        Kind::Message { .. } => {
            let y = start[1] + 5.0 * MESSAGE_LINE;
            Rect {
                x0: start[0],
                y0: y,
                x1: start[0] + size[0],
                y1: y + size[1],
            }
        }
        // Centred across the frame, its top BANNER_UP above the frame's
        // bottom (E 0x0024d52a..0x0024d554; S: that the line's top, not
        // its baseline, is there).
        Kind::Banner { .. } => {
            let cx = (f32::from(frame.left) + f32::from(frame.right)) / 2.0;
            centred(cx, f32::from(frame.bottom) - BANNER_UP, size)
        }
        // Centred on the frame's centre, half the text plus the margin
        // each way (E 0x001e72e9..0x001e7373).
        _ => {
            let c = frame.anchor_point(4).expect("the centre");
            let (hw, hh) = (
                (size[0] / 2.0).floor() + TRAINING_PAD[0],
                (size[1] / 2.0).floor() + TRAINING_PAD[1],
            );
            Rect {
                x0: c[0] - hw,
                y0: c[1] - hh,
                x1: c[0] + hw,
                y1: c[1] + hh,
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn channel(
    canvas: &mut Canvas,
    src: &mut Source,
    frame: &Frame,
    mode: Mode,
    e: &Element,
    v: &Value,
    navpoint_ordinal: usize,
    pose: Option<&Pose>,
) -> Drawn {
    if let Kind::Navpoint { .. } = e.kind {
        return navpoint(canvas, src, frame, mode, e, v, navpoint_ordinal);
    }
    if let Kind::WorldMark { shape, .. } = e.kind {
        return world_mark(canvas, src, frame, mode, e, v, shape, pose);
    }
    let fonts = src.fonts.as_ref();
    let font = MESSAGE_FONT[usize::from(mode != Mode::Full)];
    let longest = e.kind.longest().unwrap_or("");
    let reserved = channel_rect(
        &e.kind,
        frame,
        mode,
        block_size(&line_sizes(fonts, font, longest)),
    );
    // A channel, like a widget, shows only in the modes its place has
    // (fullscreen unless it says otherwise).
    let in_mode = e.at.offset(mode).is_some();
    let hidden = if !in_mode {
        Some(format!("no {} offset", mode.label()))
    } else if !v.shown {
        Some("not shown in this state".to_owned())
    } else {
        None
    };
    let mut d = Drawn {
        id: e.id,
        kind: e.kind.name(),
        channel: true,
        projected: false,
        held: channel_held(&e.kind),
        rect: None,
        reserved: in_mode.then_some(reserved),
        text: v.shown.then(|| v.text.clone()),
        style: v.style,
        fill: None,
        angle: None,
        shown: v.shown,
        drawn: false,
        hidden,
        cover: None,
        font: Some(font),
        notes: Vec::new(),
        world: None,
    };
    if fonts.is_none() {
        d.notes.push("no fonts: the fixed-advance stand-in".into());
    }
    if d.hidden.is_some() {
        return d;
    }
    let lines = line_sizes(fonts, font, &v.text);
    let rect = channel_rect(&e.kind, frame, mode, block_size(&lines));
    let base = match e.kind {
        Kind::Prompt { .. } => src.colours.prompt,
        // The banner is in the user's HUD text colour too (E `0x0024d557`
        // calls `0x0013927e`, as the notifications do).
        Kind::Message { .. } | Kind::Banner { .. } => src.colours.message,
        _ => src.colours.training,
    };
    let colour = style_colour(base, v.style, &src.colours);
    let mut cover = Cover::new();
    if let Kind::Training { .. } = e.kind {
        // The box: a stand-in for the frame art (decoding 3).
        let [x0, y0, x1, y1] = rect.pixels();
        for y in y0..y1 {
            for x in x0..x1 {
                let edge = x == x0 || y == y0 || x == x1 - 1 || y == y1 - 1;
                let c = if edge {
                    [colour[0], colour[1], colour[2], 200]
                } else {
                    [0, 0, 0, 120]
                };
                canvas.blend(x, y, c);
            }
        }
        cover.add(&Cover::rect(&rect));
        d.notes
            .push("the training box's frame art is a stand-in (decoding 3)".into());
    }
    let mut y = match e.kind {
        Kind::Training { .. } => rect.y0 + TRAINING_PAD[1],
        _ => rect.y0,
    };
    for (line, size) in v.text.split('\n').zip(&lines) {
        let x = match e.kind {
            Kind::Training { .. } | Kind::Banner { .. } => {
                (rect.x0 + rect.x1) / 2.0 - (size[0] / 2.0).floor()
            }
            _ => rect.x0,
        };
        blit(canvas, &mut cover, fonts, font, line, colour, [x, y]);
        y += size[1];
    }
    d.rect = Some(rect);
    d.drawn = true;
    d.cover = Some(cover);
    d
}

fn union(a: Option<Rect>, b: Rect) -> Rect {
    match a {
        None => b,
        Some(a) => Rect {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        },
    }
}

/// A rectangle of `size` centred across `cx` with its top at `top`.
fn centred(cx: f32, top: f32, size: [f32; 2]) -> Rect {
    let x0 = (cx - size[0] / 2.0).round();
    Rect {
        x0,
        y0: top.round(),
        x1: x0 + size[0],
        y1: top.round() + size[1],
    }
}

/// Draws `sprite` into `at`, each texel multiplied by `tint` (the HUD
/// shader's colour), into `cover`; without texels, a hatched stand-in.
fn draw_sprite(canvas: &mut Canvas, cover: &mut Cover, sprite: &Sprite, at: &Rect, tint: [u8; 4]) {
    let [pw, ph] = sprite.px;
    let [x0, y0] = [at.x0 as i32, at.y0 as i32];
    let mul = |a: u8, b: u8| ((u16::from(a) * u16::from(b) + 127) / 255) as u8;
    for y in 0..ph {
        for x in 0..pw {
            let t = match &sprite.rgba {
                Some(rgba) => {
                    let i = ((y * pw + x) * 4) as usize;
                    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
                }
                None if (x + y) % 6 < 2 => [255, 80, 200, 160],
                None => [255, 80, 200, 40],
            };
            let c = [
                mul(t[0], tint[0]),
                mul(t[1], tint[1]),
                mul(t[2], tint[2]),
                mul(t[3], tint[3]),
            ];
            let (cx, cy) = (x0 + x as i32, y0 + y as i32);
            if c[3] > 64 {
                cover.set(cx, cy);
            }
            canvas.blend(cx, cy, c);
        }
    }
}

/// A navpoint as the game draws one on screen (E `0x0024e59f`): the
/// navpoint arrow (`hudg::NAVPOINT_ARROW`, `0x0024e9c7`) with its tip on
/// the point, pointing down at it, and the `hudg` waypoint marker's
/// in-view sequence (`0x0024ecae`) above the arrow, [`NAVPOINT_GAP`] up;
/// both through the HUD shader, texels times the user's HUD colour (the
/// four colours `0x0024da7d` writes are all `0x0013927e`'s, the
/// notifications' colour here; S: the shader's combine) at the style's
/// alpha. Then the value's number, centred above the marker in
/// [`NAVPOINT_FONT`] (the game draws no number: the kit's). The point is
/// the sample of the HUD's `ordinal`th navpoint ([`navpoint_sample`]). The outline
/// `0x0024f0fc` draws from `arrow_assets +0x1c` is not drawn (decoding 8).
fn navpoint(
    canvas: &mut Canvas,
    src: &mut Source,
    frame: &Frame,
    mode: Mode,
    e: &Element,
    v: &Value,
    ordinal: usize,
) -> Drawn {
    let font = NAVPOINT_FONT.engine();
    let in_mode = e.at.offset(mode).is_some();
    let mut d = Drawn {
        id: e.id,
        kind: e.kind.name(),
        channel: true,
        projected: true,
        held: channel_held(&e.kind),
        rect: None,
        reserved: None,
        text: v.shown.then(|| v.text.clone()),
        style: v.style,
        fill: None,
        angle: None,
        shown: v.shown,
        drawn: false,
        hidden: if !in_mode {
            Some(format!("no {} offset", mode.label()))
        } else if !v.shown {
            Some("not shown in this state".to_owned())
        } else {
            None
        },
        cover: None,
        font: Some(font),
        notes: vec![
            "the point is the preview's sample".into(),
            "the arrow's outline (0x0024f0fc) is not drawn".into(),
        ],
        world: None,
    };
    if !in_mode {
        return d;
    }
    let c = frame.anchor_point(4).expect("the centre");
    let sample = navpoint_sample(ordinal);
    let mut point = [
        c[0] + sample[0] * f32::from(frame.right - frame.left),
        c[1] + sample[1] * f32::from(frame.bottom - frame.top),
    ];
    let hudg = src.hudg.clone();
    let mut sprite = |image, seq: i16, what: &str, notes: &mut Vec<String>| {
        let seq = i8::try_from(seq).unwrap_or(-1);
        match src.art.sprite(&mut src.map, image, seq) {
            Ok(s) => {
                notes.extend(s.note.clone());
                Some(s)
            }
            Err(why) => {
                notes.push(format!("the {what}: {why}"));
                None
            }
        }
    };
    let marker = match hudg.as_ref().and_then(|h| h.marker) {
        Some(m) => sprite(m.image, m.visible, "marker", &mut d.notes),
        None => {
            d.notes
                .push("the hudg has no waypoint_markers[0]: no marker".into());
            None
        }
    };
    let arrow = match hudg.as_ref().and_then(|h| h.navpoint_arrow) {
        Some(a) => sprite(a.image, a.sequence, "arrow", &mut d.notes),
        None => None,
    };
    let fonts = src.fonts.as_ref();
    let longest = e.kind.longest().unwrap_or("");
    let lsize = render::text_size(fonts, font, longest);
    // Bottom to top: the arrow's tip on the point, the marker, the number.
    let stack = |point: [f32; 2]| {
        let arect = arrow
            .as_ref()
            .map(|a| centred(point[0], point[1] - a.size[1], a.size));
        let mrect = marker.as_ref().map(|m| {
            let bottom = arect.map_or(point[1], |a| a.y0 - NAVPOINT_GAP);
            centred(point[0], bottom - m.size[1], m.size)
        });
        let top = mrect
            .or(arect)
            .map_or(point[1], |r| r.y0 - NAVPOINT_NUMBER_GAP);
        (arect, mrect, top, centred(point[0], top - lsize[1], lsize))
    };
    // A navpoint is drawn inside the waypoint area, the safe bounds less
    // `hudg +0xec`..`+0xf8` (A: the waypoint insets; S: the game keeps a
    // navpoint's stack in it). The sample is the preview's own, so one
    // whose stack would leave the frame's top (a split-screen frame is
    // 204 high) is moved down until it fits.
    let lift = f32::from(frame.top) - stack(point).3.y0;
    if lift > 0.0 {
        point[1] += lift.ceil();
        d.notes.push(format!(
            "the sample moved {} down to keep it in the frame",
            lift.ceil()
        ));
    }
    let (arect, mrect, top, lrect) = stack(point);
    let mut reserved = None;
    for r in [arect, mrect].into_iter().flatten() {
        reserved = Some(union(reserved, r));
    }
    d.reserved = Some(union(reserved, lrect));
    if d.hidden.is_some() {
        return d;
    }
    let colour = style_colour(src.colours.message, v.style, &src.colours);
    let mut cover = Cover::new();
    let mut rect = reserved;
    for (s, r) in [(&arrow, arect), (&marker, mrect)] {
        if let (Some(s), Some(r)) = (s, r) {
            draw_sprite(canvas, &mut cover, s, &r, colour);
        }
    }
    let tsize = render::text_size(fonts, font, &v.text);
    let trect = centred(point[0], top - tsize[1], tsize);
    blit(
        canvas,
        &mut cover,
        fonts,
        font,
        &v.text,
        colour,
        [trect.x0, trect.y0],
    );
    rect = Some(union(rect, trect));
    d.rect = rect;
    d.drawn = true;
    d.cover = Some(cover);
    d
}

/// A straight line from `a` to `b`, two pixels wide, into `cover`.
fn draw_line(canvas: &mut Canvas, cover: &mut Cover, a: [f32; 2], b: [f32; 2], colour: [u8; 4]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    // The second pixel is beside the line: below a flat one, right of a
    // steep one.
    let side = if dx.abs() >= dy.abs() { (0, 1) } else { (1, 0) };
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = ((a[0] + dx * t).round() as i32, (a[1] + dy * t).round() as i32);
        for (px, py) in [(x, y), (x + side.0, y + side.1)] {
            if colour[3] > 64 {
                cover.set(px, py);
            }
            canvas.blend(px, py, colour);
        }
    }
}

/// A world mark (`hud_kit_core::world`): its shape's lines at the HUD's
/// sample pose for this state, projected by [`project`], in the user's
/// HUD colour (the notifications' here) at the value's style and the
/// pose's strength, and its label centred [`WORLD_LABEL_GAP`] below them
/// in [`WORLD_FONT`]. The game draws the same lines through the window's
/// world-line pass, under the HUD, from the camera.
#[allow(clippy::too_many_arguments)]
fn world_mark(
    canvas: &mut Canvas,
    src: &mut Source,
    frame: &Frame,
    mode: Mode,
    e: &Element,
    v: &Value,
    shape: Shape,
    pose: Option<&Pose>,
) -> Drawn {
    let font = WORLD_FONT.engine();
    let in_mode = e.at.offset(mode).is_some();
    let label = Some(v.text.clone()).filter(|t| v.shown && !t.is_empty());
    let edges = pose.map(|p| world::edges(shape, p)).unwrap_or_default();
    let mut d = Drawn {
        id: e.id,
        kind: e.kind.name(),
        channel: true,
        projected: true,
        held: channel_held(&e.kind),
        rect: None,
        reserved: None,
        text: label.clone(),
        style: v.style,
        fill: None,
        angle: None,
        shown: v.shown,
        drawn: false,
        hidden: if !in_mode {
            Some(format!("no {} offset", mode.label()))
        } else if !v.shown {
            Some("not shown in this state".to_owned())
        } else if pose.is_none() {
            Some("no sample pose in this state".to_owned())
        } else {
            None
        },
        cover: None,
        font: label.as_ref().map(|_| font),
        notes: vec!["the pose is the preview's sample".into()],
        world: Some(WorldDrawn {
            shape,
            pose: pose.copied(),
            edges: edges.len(),
            bounds: None,
            label: None,
        }),
    };
    let Some(pose) = pose.filter(|_| d.hidden.is_none()) else {
        return d;
    };
    let base = style_colour(src.colours.message, v.style, &src.colours);
    let colour = [
        base[0],
        base[1],
        base[2],
        (f32::from(base[3]) * pose.strength.clamp(0.0, 1.0)).round() as u8,
    ];
    let mut cover = Cover::new();
    let mut bounds: Option<Rect> = None;
    let mut label_rect: Option<Rect> = None;
    for [a, b] in &edges {
        let (a, b) = (project(frame, *a), project(frame, *b));
        draw_line(canvas, &mut cover, a, b, colour);
        bounds = Some(union(
            bounds,
            Rect {
                x0: a[0].min(b[0]).floor(),
                y0: a[1].min(b[1]).floor(),
                x1: a[0].max(b[0]).ceil() + 2.0,
                y1: a[1].max(b[1]).ceil() + 2.0,
            },
        ));
    }
    if let (Some(text), Some(lines)) = (&label, bounds) {
        let fonts = src.fonts.as_ref();
        let size = render::text_size(fonts, font, text);
        let at = centred(
            (lines.x0 + lines.x1) / 2.0,
            lines.y1 + WORLD_LABEL_GAP,
            size,
        );
        blit(canvas, &mut cover, fonts, font, text, colour, [at.x0, at.y0]);
        bounds = Some(union(bounds, at));
        label_rect = Some(at);
    }
    if let Some(w) = d.world.as_mut() {
        w.bounds = bounds;
        w.label = label_rect;
    }
    d.drawn = !edges.is_empty();
    d.cover = Some(cover);
    d
}

pub(crate) fn place_sensor(
    retail: &mut hud_edit::Hud,
    mode: Mode,
    profile: crate::layout::Profile,
) {
    let ([x, y], [u, v]) = if mode == Mode::Full {
        (profile.sensor, [41, -42])
    } else {
        (profile.split_sensor, [31, -31])
    };
    for widget in &mut retail.widgets {
        if matches!(widget.name.as_str(), "motion_sensor" | "shield_meter") {
            let (a, b) = widget.offset(mode);
            widget.set_offset(
                mode,
                (
                    a.saturating_add(x.saturating_sub(u)),
                    b.saturating_add(y.saturating_sub(v)),
                ),
            );
        }
    }
}

/// The retail player HUD as a user in monitor mode sees it: the bitmap
/// widgets `model::MONITOR_KEEPS` names alone (the motion tracker), as the
/// runtime's gate leaves them (`hud_kit::retail_gate` in the game crate).
pub fn monitor_retail(retail: &mut hud_edit::Hud) {
    retail.widgets.retain(|w| {
        w.key.kind == hud_edit::model::WidgetKind::Bitmap
            && crate::model::MONITOR_KEEPS.contains(&w.name.as_str())
    });
}

/// A piece of Halo 2's score plate (`hud_kit_core::plate`) on the screen: its
/// rectangle from the frame's bottom right corner.
pub fn plate_rect(frame: &Frame, piece: [i16; 4]) -> Rect {
    let [x0, y0, x1, y1] = piece.map(f32::from);
    let (right, bottom) = (f32::from(frame.right), f32::from(frame.bottom));
    Rect {
        x0: right + x0,
        y0: bottom + y0,
        x1: right + x1,
        y1: bottom + y1,
    }
}

/// Draws the score plate for a HUD that sits over it (`Describe::over_plate`),
/// so a picture shows the block beside what the game draws there: each bar
/// and emblem a box, each text a sample of ours in the plate's font. The
/// pieces a game always draws are solid; the second score row and the time
/// left, which only some games draw, are faint; the talking player's are
/// left out. A stand-in, as the synthetic map's flat boxes are: the places
/// are the plate's, the art is not.
fn paint_plate(
    canvas: &mut Canvas,
    fonts: Option<&Fonts>,
    frame: &Frame,
    mode: Mode,
    colour: [u8; 4],
) {
    use hud_kit_core::plate::{self, When};
    for p in plate::pieces(mode) {
        let strength: u32 = match p.when {
            When::Always => 255,
            When::Rival | When::TimeLimit => 96,
            When::Talking => continue,
        };
        let tint = |alpha: u32| [colour[0], colour[1], colour[2], (alpha * strength / 255) as u8];
        let r = plate_rect(frame, p.rect);
        let [x0, y0, x1, y1] = r.pixels();
        match p.sample {
            Some(text) => {
                let font = Font::Hud.engine();
                let wide = render::text_size(fonts, font, text)[0];
                let at = [r.x1 - wide, r.y0];
                blit(canvas, &mut Cover::new(), fonts, font, text, tint(255), at);
            }
            None => {
                for y in y0..y1 {
                    for x in x0..x1 {
                        let edge = y == y0 || y == y1 - 1 || x == x0 || x == x1 - 1;
                        canvas.blend(x, y, tint(if edge { 255 } else { 72 }));
                    }
                }
            }
        }
    }
}

/// `hud` (compiled as `compiled`) at `values` over the retail player HUD
/// at `st` (for a `monitor` HUD, `Describe::monitor`, its motion tracker
/// alone: [`monitor_retail`]), its world marks at the sample poses
/// `world` (`Describe::world` for the state).
#[allow(clippy::too_many_arguments)]
pub fn shot(
    src: &mut Source,
    hud: &Hud,
    compiled: &Compiled,
    monitor: bool,
    state: &str,
    values: &Values,
    world: &[(&'static str, Pose)],
    st: &HudState,
) -> Result<Shot> {
    shot_with_layout(src, hud, compiled, monitor, state, values, world, st, None)
}

/// Keep the synthetic tracker and shield behind the translated charge
/// ring. A disc HUD already has its own placements.
#[allow(clippy::too_many_arguments)]
pub fn shot_with_layout(
    src: &mut Source,
    hud: &Hud,
    compiled: &Compiled,
    monitor: bool,
    state: &str,
    values: &Values,
    world: &[(&'static str, Pose)],
    st: &HudState,
    layout: Option<crate::layout::Profile>,
) -> Result<Shot> {
    let mut retail = hud_edit::model::read(&mut src.map, src.player)?;
    if let (true, Some(profile)) = (src.synthetic, layout) {
        place_sensor(&mut retail, st.mode, profile);
    }
    if monitor {
        monitor_retail(&mut retail);
    }
    let kit = compiled.as_hud_edit(KIT_BASE);
    let mode = st.mode;
    let answers = KitAnswers {
        hud,
        compiled,
        values,
        mode,
        colours: &src.colours,
    };
    let pic = render::draw_answered(
        &mut src.map,
        &mut src.art,
        src.fonts.as_ref(),
        &[&retail, &kit],
        st,
        &answers,
    );
    let frame = pic.frame;
    let mut canvas = pic.canvas;
    if crate::views::find(hud.name).is_some_and(|d| d.over_plate()) {
        paint_plate(&mut canvas, src.fonts.as_ref(), &frame, mode, src.colours.widget);
    }
    let mut elements = Vec::new();
    for e in &hud.elements {
        let v = values.get(e.id).cloned().unwrap_or_default();
        if e.kind.is_channel() {
            // Which of the HUD's navpoints this is: its own sample.
            let ordinal = hud
                .elements
                .iter()
                .filter(|x| matches!(x.kind, Kind::Navpoint { .. }))
                .position(|x| x.id == e.id)
                .unwrap_or(0);
            let pose = world.iter().find(|(id, _)| *id == e.id).map(|(_, p)| p);
            elements.push(channel(&mut canvas, src, &frame, mode, e, &v, ordinal, pose));
            continue;
        }
        let p = pic
            .placed
            .iter()
            .find(|p| p.hud == KIT && p.name == e.id)
            .with_context(|| format!("{} was not placed", e.id))?;
        if let Kind::Gauge { glyphs } = &e.kind {
            elements.push(Drawn { held: p.held, ..gauge(&mut canvas, &src.colours, mode, e, glyphs, &v, p.point) });
            continue;
        }
        let in_mode = e.at.offset(mode).is_some();
        let (font, reserved) = match &e.kind {
            Kind::Text {
                font,
                justify,
                longest,
                ..
            } => {
                let size = render::text_size(src.fonts.as_ref(), font.engine(), longest);
                (
                    Some(font.engine()),
                    p.point
                        .map(|pt| place::text_rect(pt, size, *justify as u16)),
                )
            }
            _ => (None, p.rect),
        };
        let hidden = if !in_mode {
            Some(format!("no {} offset", mode.label()))
        } else if !v.shown {
            Some("not shown in this state".to_owned())
        } else {
            None
        };
        elements.push(Drawn {
            id: e.id,
            kind: e.kind.name(),
            channel: false,
            projected: false,
            held: p.held,
            rect: if in_mode { p.rect } else { None },
            reserved: if in_mode { reserved } else { None },
            text: match e.kind {
                Kind::Text { .. } if v.shown => Some(v.text.clone()),
                _ => None,
            },
            style: v.style,
            fill: matches!(e.kind, Kind::Meter { .. }).then_some(v.fill),
            angle: matches!(e.kind, Kind::Pointer { .. }).then_some(v.angle),
            shown: v.shown,
            drawn: p.drawn,
            hidden,
            cover: p.cover.clone(),
            font,
            notes: p.notes.clone(),
            world: None,
        });
    }
    Ok(Shot {
        hud: hud.name,
        state: state.to_owned(),
        mode,
        canvas,
        frame,
        retail: pic.placed.into_iter().filter(|p| p.hud == 0).collect(),
        elements,
    })
}

fn rect_json(r: &Option<Rect>) -> Json {
    match r {
        Some(r) => json!(r.pixels()),
        None => Json::Null,
    }
}

/// A shot's JSON: every element's id, kind, rectangle, text and style.
pub fn shot_json(s: &Shot, src: &Source, findings: &[crate::check::Finding]) -> Json {
    let f = s.frame;
    json!({
        "hud": s.hud,
        "state": s.state,
        "mode": mode_name(s.mode),
        "source": if src.synthetic { "synthetic" } else { "disc" },
        "map": src.name,
        "frame": [f.left, f.top, f.right, f.bottom],
        "elements": s.elements.iter().map(|d| json!({
            "id": d.id,
            "kind": d.kind,
            "rect": rect_json(&d.rect),
            "reserved": rect_json(&d.reserved),
            "text": d.text,
            "style": d.style.name(),
            "fill": d.fill,
            "angle": d.angle,
            "font": d.font,
            "shown": d.shown,
            "drawn": d.drawn,
            "hidden": d.hidden,
            "notes": d.notes,
            "world": d.world.as_ref().map(|w| json!({
                "shape": w.shape.name(),
                "at": w.pose.map(|p| p.at),
                "along": w.pose.map(|p| p.along),
                "half": w.pose.map(|p| p.half),
                "to": w.pose.and_then(|p| p.to),
                "strength": w.pose.map(|p| p.strength),
                "edges": w.edges,
                "bounds": rect_json(&w.bounds),
            })),
        })).collect::<Vec<_>>(),
        "colours": src.colours.notes,
        "findings": findings
            .iter()
            .filter(|x| x.hud == s.hud && x.state.as_deref().is_none_or(|st| st == s.state) && x.mode.is_none_or(|m| m == s.mode))
            .map(crate::check::Finding::json)
            .collect::<Vec<_>>(),
    })
}

/// Refuses a directory inside a Git checkout: the pictures are the disc's
/// art (`hud_edit::session::HudSession::export_png` refuses the same).
pub fn guard(dir: &Path) -> Result<()> {
    let abs = std::path::absolute(dir)?;
    if let Some(repo) = abs.ancestors().find(|a| a.join(".git").exists()) {
        bail!(
            "{} is inside the Git checkout {}; pick a folder outside it",
            dir.display(),
            repo.display()
        );
    }
    Ok(())
}

/// Writes `<stem>.png` and `<stem>.json` into `dir`.
pub fn write(dir: &Path, s: &Shot, json: &Json) -> Result<[PathBuf; 2]> {
    guard(dir)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let png = dir.join(format!("{}.png", s.stem()));
    s.canvas.write_png(&png)?;
    let js = dir.join(format!("{}.json", s.stem()));
    std::fs::write(&js, serde_json::to_vec_pretty(json)?)?;
    Ok([png, js])
}

/// The tiles of a sheet: half size, `cols` across.
pub const TILE: [u32; 2] = [render::W / 2, render::H / 2];

/// The sheet: every shot at half size, `cols` across (a row per HUD and
/// state, a column per mode), and where each tile is.
pub fn sheet(shots: &[Shot], cols: usize) -> (Canvas, Json) {
    let cols = cols.max(1);
    let rows = shots.len().div_ceil(cols).max(1);
    let (w, h) = (TILE[0] * cols as u32, TILE[1] * rows as u32);
    let mut c = Canvas {
        width: w,
        height: h,
        rgba: vec![0; (w * h * 4) as usize],
    };
    let mut tiles = Vec::new();
    for (i, s) in shots.iter().enumerate() {
        let (tx, ty) = ((i % cols) as u32 * TILE[0], (i / cols) as u32 * TILE[1]);
        for y in 0..TILE[1] {
            for x in 0..TILE[0] {
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let si = (((2 * y + dy) * s.canvas.width + 2 * x + dx) * 4) as usize;
                    for k in 0..4 {
                        sum[k] += u32::from(s.canvas.rgba[si + k]);
                    }
                }
                let di = (((ty + y) * w + tx + x) * 4) as usize;
                for k in 0..4 {
                    c.rgba[di + k] = (sum[k] / 4) as u8;
                }
            }
        }
        tiles.push(json!({"hud": s.hud, "state": s.state, "mode": mode_name(s.mode), "x": tx, "y": ty, "w": TILE[0], "h": TILE[1]}));
    }
    (c, json!({ "tiles": tiles }))
}
