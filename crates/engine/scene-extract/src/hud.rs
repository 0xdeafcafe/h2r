//! What the HUD walk (`hud_kit_core::walk`) reads from the guest: the
//! definition's widget blocks, the player's HUD record, the view, the aim
//! point and the bitmap tag (docs/engine/native-render/ui/native-hud-overlay.md, "The
//! walk in Rust"). Reads only; the addresses are the ones the guest's
//! walk loads (Code, `h2 disasm`, cited at each).

use guest_layout::memory::GuestMemory;
use guest_layout::{Field, Off, View};
use crate::tags::tag_view;
use sim_tags::generated::layout::{Bitm, BitmImages, BitmSequences, BitmSequencesSprites, Matg, MatgProfileColors, Nhdt, Weap};
pub use hud_kit_core::damage_glow;
pub use hud_kit_core::walk;
use hud_kit_core::walk::{Art, Bitmap, Definition, Emblem, Image, Kind, Screen, Sequence, Session, SpriteRecord};

/// The tag instance table (`0x10` bytes each, the tag's data at `+8`).
pub use guest_layout::tags::TAG_ENTRIES_GLOBAL as TAGS;
/// The render window and the HUD frame: top, left, bottom, right shorts.
pub const WINDOW: u32 = 0x004b_9dd0;
pub const FRAME: u32 = 0x004b_9dd8;
/// The game engine globals (`+1` a flag, `+2` a short, `+8` the kind).
const ENGINE: u32 = 0x004e_6948;
/// `0x00016a90`'s answer outside a game of kind 3.
const QUARTER: u32 = 0x0048_5ac2;
/// The UI globals (`0x6c` bytes a player from `+0`).
const UI: u32 = 0x0051_0c4c;
const UI_PLAYER: u32 = 0x6c;
/// The flash clock (`+4` a scale, `+8` a count).
const CLOCK: u32 = 0x0051_0c54;
/// `0x001392a9`'s per-player values.
const PLAYER_VALUES: u32 = 0x004e_69c0;
/// The local users (`+0xc` a player index each) and the players
/// (`[+0x44]`, `0x21c` bytes each, the appearance at `+0x84`).
#[cfg(test)]
const USERS: u32 = 0x004e_8c20;
const PLAYERS: u32 = 0x004e_8c24;
const PLAYER_SIZE: u32 = 0x21c;
const APPEARANCE: u32 = 0x84;
const GLOBALS_TAG: u32 = guest_layout::global::GLOBALS_TAG.base;
const SCENARIO: u32 = guest_layout::global::SCENARIO.base;
/// Pointers to the shield meter's colour and the list type's.
const SHIELD_COLOUR: u32 = 0x0046_8710;
const LIST_COLOUR: u32 = 0x0046_8718;
/// More widgets than any definition has: a count past it is not read.
const MAX_WIDGETS: u32 = 512;

/// HUD widget and weapon reads require a non-null root.
fn non_null_tag<V: View>(mem: &dyn GuestMemory, datum: u32) -> Option<V> {
    tag_view::<V>(|at| mem.u32(at).ok(), datum).filter(|view| view.addr() != 0)
}

/// The player record of local user `user` (`0x0014de70`); `Ok(None)` with
/// no player.
pub fn player_record(mem: &dyn GuestMemory, user: u32) -> Option<Option<u32>> {
    Some(sim_state::local_player(mem, user).ok()?.map(|player| player.addr))
}

/// `0x0022acb4`: whether the user's player record byte `+0x88` is 1 or 3.
pub fn user_state(mem: &dyn GuestMemory, user: u32) -> Option<bool> {
    let Some(player) = sim_state::local_player(mem, user).ok()? else { return Some(false) };
    Some(matches!(player.state(mem).ok()?, 1 | 3))
}

/// What the walk reads outside the record, for local user `user`
/// (`0x0013a050`, `0x0013ad48`).
pub fn session(mem: &dyn GuestMemory, user: u32) -> Option<Session> {
    let engine = mem.u32(ENGINE).ok().filter(|&e| e != 0)?;
    let clock = mem.u32(CLOCK).ok().filter(|&c| c != 0)?;
    let ui = mem.u32(UI).ok().filter(|&u| u != 0)?;
    Some(Session {
        user_state: user_state(mem, user)?,
        engine: mem.u32(engine.checked_add(8)?).ok()?,
        clock: (mem.i32(clock.checked_add(8)?).ok()?, mem.f32(clock.checked_add(4)?).ok()?),
        player_value: match sim_objects::hud_fade::source_for_output_user(user as i32) {
            sim_objects::hud_fade::FadeSource::User(slot) => {
                mem.f32(PLAYER_VALUES + 4 * u32::from(slot)).ok()?
            }
            _ => 1.0,
        },
        user_value: mem.f32(ui.checked_add(user.checked_mul(UI_PLAYER)?)?.checked_add(0x28)?).ok()?,
        zoom: sim_objects::hud_aux::zoom_of(user),
    })
}

fn shorts(mem: &dyn GuestMemory, at: u32) -> Option<[i16; 4]> {
    let mut out = [0; 4];
    for (i, v) in out.iter_mut().enumerate() {
        *v = mem.u16(at + 2 * i as u32).ok()? as i16;
    }
    Some(out)
}

/// The view the HUD is laid out in (`0x0013a690`, `0x00016a90`).
pub fn screen(mem: &dyn GuestMemory) -> Option<Screen> {
    let engine = mem.u32(ENGINE).ok()?;
    let in_kind_3 = engine != 0
        && mem.u8(engine.checked_add(1)?).ok()? != 0
        && mem.u16(engine.checked_add(2)?).ok()? != 0xffff
        && mem.u32(engine.checked_add(8)?).ok()? == 3;
    let quarter = !in_kind_3 && mem.u8(QUARTER).ok()? != 0;
    Some(Screen { window: shorts(mem, WINDOW)?, frame: shorts(mem, FRAME)?, quarter })
}

/// The special types' reads outside the record (`0x0022b3cb`,
/// `0x0022b347`).
pub fn art(mem: &dyn GuestMemory, user: u32) -> Option<Art> {
    let ui = mem.u32(UI).ok().filter(|&u| u != 0)?;
    let player = ui.checked_add(user.checked_mul(UI_PLAYER)?)?;
    let colour = |pointer: u32| -> Option<[u32; 3]> {
        let at = mem.u32(pointer).ok().filter(|&p| p != 0)?;
        Some([mem.u32(at).ok()?, mem.u32(at.checked_add(4)?).ok()?, mem.u32(at.checked_add(8)?).ok()?])
    };
    Some(Art {
        user_state: user_state(mem, user)?,
        meter: [mem.f32(player).ok()?, mem.f32(player.checked_add(4)?).ok()?],
        shield_colour: colour(SHIELD_COLOUR)?,
        list_colour: colour(LIST_COLOUR)?,
        sprite: None,
        ui,
        emblem: None,
    })
}

/// `0x001a06a0`: profile colour `index` (a signed byte), three floats as
/// bits: the globals tag's colour while a scenario is loaded and the
/// index is in its block, else the colour `[0x00468710]` points at.
fn profile_colour(mem: &dyn GuestMemory, index: i8) -> Option<[u32; 3]> {
    let three = |at: u32| -> Option<[u32; 3]> { Some([mem.u32(at).ok()?, mem.u32(at.checked_add(4)?).ok()?, mem.u32(at.checked_add(8)?).ok()?]) };
    if mem.u32(SCENARIO).ok()? != 0 && index >= 0 {
        let matg = mem.u32(GLOBALS_TAG).ok()?;
        let block = matg.checked_add(Matg::PROFILE_COLORS_COUNT.offset)?;
        if i32::from(index) < mem.i32(block).ok()? {
            let base = mem.u32(matg.checked_add(Matg::PROFILE_COLORS.offset)?).ok()?;
            let entry = base.checked_add(MatgProfileColors::SIZE * index as u32)?;
            return three(entry.checked_add(MatgProfileColors::COLOR.offset)?);
        }
    }
    three(mem.u32(SHIELD_COLOUR).ok()?)
}

/// The emblem of player `datum` as `0x001392c5` reads it for an emblem
/// widget (`walk::emblem_player`): the player's appearance (`+0x84` of
/// `[[0x004e8c24] + 0x44] + (datum & 0xffff) * 0x21c`, with no salt
/// check) and its four colours with no team (`0x0007f790`), and the
/// lighting's count word. `Some(None)`: no player (`-1`).
pub fn emblem(mem: &dyn GuestMemory, datum: u32) -> Option<Option<Emblem>> {
    if datum == u32::MAX {
        return Some(None);
    }
    let table = mem.u32(mem.u32(PLAYERS).ok()?.checked_add(0x44)?).ok()?;
    let at = table.checked_add((datum & 0xffff) * PLAYER_SIZE)?.checked_add(APPEARANCE)?;
    let mut appearance = [0; 4];
    for (i, word) in appearance.iter_mut().enumerate() {
        *word = mem.u32(at.checked_add(4 * i as u32)?).ok()?;
    }
    let bytes = appearance[0].to_le_bytes();
    let mut colours = [[0; 3]; 4];
    for (colour, &index) in colours.iter_mut().zip(&bytes) {
        *colour = profile_colour(mem, index as i8)?;
    }
    let count_word = mem.u32(walk::global::EMBLEM_COUNT).ok()?;
    Some(Some(Emblem { player: datum, appearance, colours, count_word }))
}

/// The view's camera (`0x004b9da0`: position, then forward at `+0xc`,
/// then another vector at `+0x18`), its view matrix and the user it
/// draws for.
const CAMERA: u32 = 0x004b_9da0;
const VIEW_MATRIX: u32 = 0x004b_9e14;
const VIEW_USER: u32 = 0x004b_9ed8;
/// The directors (`0x140` bytes a user): `+4` a float, `+0xc` the
/// camera's update routine; `0x0023c110` is the first-person camera's.
const DIRECTORS: u32 = 0x004e_8c44;
const FIRST_PERSON: u32 = 0x0023_c110;
/// The first-person weapons (`0x358` bytes a user, `+0x48` a float),
/// there while `[0x004686c4]` is not -1.
const FIRST_PERSON_WEAPONS: u32 = 0x004e_9c8c;
const FIRST_PERSON_READY: u32 = 0x0046_86c4;

/// The centre anchor's y when the aim point projects (`0x00139799`..
/// `0x001398bc`): with a player on a first-person camera (`0x00155760`
/// gives 0), the point `-[weapon + 0x48]` along the camera's `+0x18`
/// vector from its position plus forward, through the view matrix
/// (`0x00142570`) and the projection (`0x00030710`). `Some(None)`: the
/// centre keeps the frame's own.
pub fn aim(mem: &dyn GuestMemory) -> Option<Option<f32>> {
    let user = mem.u32(VIEW_USER).ok()?;
    let Some(player) = sim_state::local_player(mem, user).ok()? else { return Some(None) };
    if player.unit(mem).ok()?.raw() == u32::MAX {
        return Some(None);
    }
    let director = DIRECTORS.checked_add(user.checked_mul(0x140)?)?;
    let first_person = mem.u32(director + 0xc).ok()? == FIRST_PERSON && mem.f32(director + 4).ok()? == 0.0;
    if !first_person {
        return Some(None);
    }
    let f = |at: u32| mem.f32(at).ok();
    // The guest reads the weapon with no check: nothing here without one.
    if mem.u16(FIRST_PERSON_READY).ok()? == 0xffff {
        return None;
    }
    let weapon = FIRST_PERSON_WEAPONS.checked_add(user.checked_mul(0x358)?)?;
    let back = 0.0 - f(weapon + 0x48)?;
    let point = [
        back * f(CAMERA + 0x18)? + (f(CAMERA + 0x0c)? + f(CAMERA)?),
        back * f(CAMERA + 0x1c)? + (f(CAMERA + 0x10)? + f(CAMERA + 4)?),
        f(CAMERA + 0x20)? * back + (f(CAMERA + 0x14)? + f(CAMERA + 8)?),
    ];
    // `0x00142570`: the matrix's scale, unless it is exactly 1, then its
    // rows and its translation.
    let m = |o: u32| f(VIEW_MATRIX + o);
    let scale = m(0)?;
    let [x, y, z] = if scale == 1.0 { point } else { point.map(|v| scale * v) };
    let view = [
        m(0x1c)? * z + m(0x10)? * y + m(0x04)? * x + m(0x28)?,
        m(0x20)? * z + m(0x14)? * y + m(0x08)? * x + m(0x2c)?,
        m(0x24)? * z + m(0x18)? * y + m(0x0c)? * x + m(0x30)?,
    ];
    // `0x00030710` over the render window: behind the camera, no point.
    if !(0.0 > view[2]) {
        return Some(None);
    }
    let [top, left, bottom, right] = shorts(mem, WINDOW)?.map(i32::from);
    let inverse = -1.0 / view[2];
    let nx = (m(0x78)? * view[0] + m(0x98)? * view[2]) * inverse;
    let ny = 0.0 - (m(0x8c)? * view[1] + m(0x9c)? * view[2]) * inverse;
    let inside = (-1.0..=1.0).contains(&nx) && (-1.0..=1.0).contains(&ny);
    let y = (ny + 1.0) * 0.5 * (bottom - top) as f32 + top as f32;
    let _ = (left, right);
    Some(inside.then_some(y))
}

/// The raster rectangle (`0x00485648`): top, left, bottom, right shorts,
/// the view's window in its target's pixels.
pub const RASTER: u32 = 0x0048_5648;

/// The player chain's weapon screen copy (`0x0002c1d0`..`0x0002c2a6`,
/// then `0x0002afa0`): the window of the view it reads into target `0x10`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponScreen {
    /// The weapon definition's `+0x314` and `+0x318`, both non-zero.
    pub zoom: [f32; 2],
    /// The centre anchor (`0x001396c7(4)`): the HUD frame's midpoints,
    /// its y where the aim point projects ([`aim`]).
    pub centre: [f32; 2],
    /// The raster rectangle's width and height ([`RASTER`]).
    pub window: [f32; 2],
}

impl WeaponScreen {
    /// The part of the view's target the fan reads, in its pixels: `[x, y,
    /// w, h]`. The attribute callback `0x0002b220` (attribute 1) puts each
    /// corner's coordinate at the centre less or plus the window's width
    /// times `zoom[0]` times 0.5 (`[0x0045dbbc]`), and the height times
    /// `zoom[1]` likewise; a linear target's coordinates are its pixels.
    pub fn source(&self) -> [f32; 4] {
        let half = [self.window[0] * self.zoom[0] * 0.5, self.window[1] * self.zoom[1] * 0.5];
        [self.centre[0] - half[0], self.centre[1] - half[1], 2.0 * half[0], 2.0 * half[1]]
    }
}

/// Whether user `user` is on its first-person camera (`0x00155760` gives
/// 0): its director runs the first-person camera's update, at rest.
fn first_person_camera(mem: &dyn GuestMemory, user: u32) -> Option<bool> {
    let director = DIRECTORS.checked_add(user.checked_mul(0x140)?)?;
    Some(mem.u32(director + 0xc).ok()? == FIRST_PERSON && mem.f32(director + 4).ok()? == 0.0)
}

/// Preserve the two individual float reads in the guest's order.
fn scope_size(mem: &dyn GuestMemory, weapon: Weap) -> Option<[f32; 2]> {
    let at = weapon.addr.checked_add(Weap::FIRST_PERSON_SCOPE_SIZE.offset)?;
    Some([mem.f32(at).ok()?, mem.f32(at.checked_add(4)?).ok()?])
}

/// The weapon screen copy the player chain draws for the view's user
/// (`0x0002c1d0`): with a user on its first-person camera, its player's
/// unit's held weapon (`+0x212` into the handles at `+0x218`,
/// `0x000cbd50`) and that weapon's definition's two zoom fractions, both
/// non-zero (`ucomiss`, so a NaN counts as non-zero). `Some(None)`: the
/// chain draws nothing.
pub fn weapon_screen(mem: &dyn GuestMemory) -> Option<Option<WeaponScreen>> {
    let user = mem.u32(VIEW_USER).ok()?;
    if user == u32::MAX || !first_person_camera(mem, user)? {
        return Some(None);
    }
    let Some(player) = sim_state::local_player(mem, user).ok()? else { return Some(None) };
    let unit = player.unit(mem).ok()?;
    if unit.raw() == u32::MAX {
        return Some(None);
    }
    let Some(unit) = sim_state::object(mem, sim_state::ObjectId(unit.raw())).ok()? else { return Some(None) };
    let Some(unit) = unit.as_unit().ok()? else { return Some(None) };
    let Some(weapon) = unit.held_weapon().ok()? else { return Some(None) };
    let Some(weapon) = sim_state::object(mem, weapon).ok()? else { return Some(None) };
    let definition = weapon.definition().ok()?;
    if definition.is_none() {
        return Some(None);
    }
    let weapon = non_null_tag::<Weap>(mem, definition.raw())?;
    let zoom = scope_size(mem, weapon)?;
    if zoom.contains(&0.0) {
        return Some(None);
    }
    let [top, left, bottom, right] = shorts(mem, RASTER)?.map(f32::from);
    let [f_top, f_left, f_bottom, f_right] = shorts(mem, FRAME)?.map(i32::from);
    // `0x0013978a`: the integer halves (`cdq`, `sar`), towards zero.
    let x = ((f_left + f_right) / 2) as f32;
    let y = aim(mem).flatten().unwrap_or(((f_top + f_bottom) / 2) as f32);
    Some(Some(WeaponScreen { zoom, centre: [x, y], window: [right - left, bottom - top] }))
}

/// Pointers to the two colour blocks a text widget's draw hands the font
/// renderer: the string's (`0x0022abf4`, through `0x0013eb60`) and its
/// shadow's (`0x0022abfe`, through `0x0013ed50`). Four floats each:
/// alpha, red, green, blue.
const TEXT_COLOUR: u32 = 0x0046_86cc;
const TEXT_SHADOW: u32 = 0x0046_86d4;
/// A pointer to the HUD globals, whose `+0xa4` is the packed colour the
/// text widget gives its shader (`0x0022aaaf`).
const HUD_GLOBALS: u32 = 0x0051_0c94;

fn four(mem: &dyn GuestMemory, at: u32) -> Option<[f32; 4]> {
    let mut out = [0.0; 4];
    for (i, v) in out.iter_mut().enumerate() {
        *v = mem.f32(at.checked_add(4 * i as u32)?).ok()?;
    }
    Some(out)
}

/// A text widget's colour block and its shadow's (none with no block).
pub fn text_colours(mem: &dyn GuestMemory) -> Option<([f32; 4], Option<[f32; 4]>)> {
    let main = mem.u32(TEXT_COLOUR).ok().filter(|&p| p != 0)?;
    let shadow = match mem.u32(TEXT_SHADOW).ok()? {
        0 => None,
        at => Some(four(mem, at)?),
    };
    Some((four(mem, main)?, shadow))
}

/// The packed colour a text widget's shader is given.
pub fn text_tint(mem: &dyn GuestMemory) -> Option<u32> {
    let globals = mem.u32(HUD_GLOBALS).ok().filter(|&g| g != 0)?;
    mem.u32(globals.checked_add(0xa4)?).ok()
}

/// A bitmap tag's data as the sprite pick reads it (`0x0022ae21`).
pub struct GuestBitmap<'a> {
    mem: &'a dyn GuestMemory,
    root: Bitm,
}

impl<'a> GuestBitmap<'a> {
    /// Resolve the tag once. The walk reads only the fields it needs.
    pub fn from_tag(mem: &'a dyn GuestMemory, datum: u32) -> Option<Self> {
        Some(Self { mem, root: non_null_tag(mem, datum)? })
    }

    /// The HUD rejects overflowing addresses. A layout read on its own
    /// would wrap the field's address back into low memory.
    fn read<T: Field>(&self, view: impl View, field: Off<T>) -> Option<T> {
        view.addr().checked_add(field.offset)?;
        field.read(self.mem, view.addr()).ok()
    }

    fn element<V: View>(&self, view: impl View, block: Off<u32>, index: i32) -> Option<V> {
        let first = self.read(view, block)?;
        let offset = u32::try_from(index).ok()?.checked_mul(V::SIZE)?;
        Some(V::at(first.checked_add(offset)?))
    }
}

impl Bitmap for GuestBitmap<'_> {
    fn sequences(&self) -> Option<i32> {
        self.read(self.root, Bitm::SEQUENCES_COUNT)
    }

    fn images(&self) -> Option<i32> {
        self.read(self.root, Bitm::IMAGES_COUNT)
    }

    fn sequence(&self, index: i32) -> Option<Sequence> {
        let seq = self.element::<BitmSequences>(self.root, Bitm::SEQUENCES, index)?;
        Some(Sequence {
            first_image: self.read(seq, BitmSequences::FIRST_IMAGE)?,
            image_count: self.read(seq, BitmSequences::IMAGE_COUNT)?,
            sprite_count: self.read(seq, BitmSequences::SPRITES_COUNT)?,
        })
    }

    fn sprite(&self, sequence: i32, index: i32) -> Option<SpriteRecord> {
        let seq = self.element::<BitmSequences>(self.root, Bitm::SEQUENCES, sequence)?;
        let sprite = self.element::<BitmSequencesSprites>(seq, BitmSequences::SPRITES, index)?;
        let bounds = [
            self.read(sprite, BitmSequencesSprites::LEFT_EDGE)?,
            self.read(sprite, BitmSequencesSprites::RIGHT_EDGE)?,
            self.read(sprite, BitmSequencesSprites::TOP_EDGE)?,
            self.read(sprite, BitmSequencesSprites::BOTTOM_EDGE)?,
        ];
        Some(SpriteRecord { image: self.read(sprite, BitmSequencesSprites::IMAGE_INDEX)?, bounds })
    }

    fn image(&self, index: i32) -> Option<Image> {
        let image = self.element::<BitmImages>(self.root, Bitm::IMAGES, index)?;
        Some(Image {
            width: self.read(image, BitmImages::WIDTH)? as i16,
            height: self.read(image, BitmImages::HEIGHT)? as i16,
            texels: self.read(image, BitmImages::FLAGS)? & 0x10 != 0,
        })
    }
}

/// `0x0016bae0` on the players' table: the record of player `datum`, or
/// `Some(None)` when the datum is none, past the table or not its slot's.
pub fn player_by_datum(mem: &dyn GuestMemory, datum: u32) -> Option<Option<u32>> {
    Some(sim_state::player_by_datum(mem, datum).ok()?.map(|player| player.addr))
}


/// A name widget's string (`0x0022a931`): the name of the player the HUD
/// record at `record` names (`+0x228`, while its byte `+0x224` is set),
/// or the empty string. `None`: not read, or a name with no end.
pub fn player_name(mem: &dyn GuestMemory, record: u32) -> Option<Vec<u16>> {
    if mem.u8(record.checked_add(0x224)?).ok()? == 0 {
        return Some(Vec::new());
    }
    let Some(player) = player_by_datum(mem, mem.u32(record.checked_add(0x228)?).ok()?)? else { return Some(Vec::new()) };
    let units = guest_layout::Player::at(player).name_units(mem).ok()?;
    let len = units.iter().position(|&u| u == 0)?;
    Some(units[..len].to_vec())
}

/// The player's HUD record at `at`, as the walk reads it.
pub fn record(mem: &dyn GuestMemory, at: u32) -> Option<Vec<u8>> {
    mem.bytes(at, walk::RECORD_SIZE).ok()
}

/// A definition's widget blocks, read whole (`0x0013a532`: screen
/// effects at `+0x20`, bitmaps at `+0x08`, texts at `+0x10`, each a count
/// and an address).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blocks {
    /// Each kind's first widget and its widgets' bytes.
    pub screens: (u32, Vec<u8>),
    pub bitmaps: (u32, Vec<u8>),
    pub texts: (u32, Vec<u8>),
}

impl Blocks {
    pub fn definition(&self) -> Definition<'_> {
        Definition { screens: &self.screens.1, bitmaps: &self.bitmaps.1, texts: &self.texts.1 }
    }

    /// The address of widget `index` of `kind`.
    pub fn address(&self, kind: Kind, index: usize) -> u32 {
        let first = match kind {
            Kind::Screen => self.screens.0,
            Kind::Bitmap => self.bitmaps.0,
            Kind::Text => self.texts.0,
        };
        first.wrapping_add((index * kind.size()) as u32)
    }
}

/// The blocks of the definition tag `datum`.
pub fn blocks(mem: &dyn GuestMemory, datum: u32) -> Option<Blocks> {
    let root = non_null_tag::<Nhdt>(mem, datum)?;
    let block = |count: Off<i32>, first: Off<u32>, kind: Kind| -> Option<(u32, Vec<u8>)> {
        let count = mem.i32(root.addr.checked_add(count.offset)?).ok()?;
        if count <= 0 {
            return Some((0, Vec::new()));
        }
        let count = u32::try_from(count).ok().filter(|&c| c <= MAX_WIDGETS)?;
        let first = mem.u32(root.addr.checked_add(first.offset)?).ok()?;
        Some((first, mem.bytes(first, count as usize * kind.size()).ok()?))
    };
    Some(Blocks {
        screens: block(Nhdt::SCREEN_EFFECTS_COUNT, Nhdt::SCREEN_EFFECTS, Kind::Screen)?,
        bitmaps: block(Nhdt::BITMAP_WIDGETS_COUNT, Nhdt::BITMAP_WIDGETS, Kind::Bitmap)?,
        texts: block(Nhdt::TEXT_WIDGETS_COUNT, Nhdt::TEXT_WIDGETS, Kind::Text)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_name_widget_reads_the_name_of_the_player_the_record_names() {
        let mut m = FakeGuest::new();
        // Players of 0x21c bytes at 0x9000, two of them; the second's salt is 0x7001.
        m.put_u32(PLAYERS, 0x8000).put_u32(0x8000 + 0x24, PLAYER_SIZE).put_u32(0x8000 + 0x38, 2).put_u32(0x8000 + 0x44, 0x9000);
        let player = 0x9000 + PLAYER_SIZE;
        m.put(player, &[0u8; 0x90]);
        m.put_u16(player, 0x7001);
        for (i, unit) in "Chief".encode_utf16().enumerate() {
            m.put_u16(player + 0x44 + 2 * i as u32, unit);
        }
        m.put(0x6000, &[0u8; walk::RECORD_SIZE]);
        m.put_u8(0x6000 + 0x224, 1).put_u32(0x6000 + 0x228, 0x7001_0001);
        assert_eq!(player_by_datum(&m, 0x7001_0001), Some(Some(player)));
        assert_eq!(player_name(&m, 0x6000), Some("Chief".encode_utf16().collect()));
        // Another salt, a slot past the table, no player and an unset byte: the empty string.
        for datum in [0x7002_0001, 0x7001_0002, u32::MAX] {
            m.put_u32(0x6000 + 0x228, datum);
            assert_eq!(player_name(&m, 0x6000), Some(Vec::new()), "{datum:#x}");
        }
        m.put_u8(0x6000 + 0x224, 0).put_u32(0x6000 + 0x228, 0x7001_0001);
        assert_eq!(player_name(&m, 0x6000), Some(Vec::new()));
        // A free slot (salt 0) is no player.
        m.put_u8(0x6000 + 0x224, 1).put_u16(player, 0);
        assert_eq!(player_by_datum(&m, 0x0000_0001), Some(None));
    }

    #[test]
    fn scope_reads_both_live_words_from_the_unsigned_weapon_slot() {
        let mut m = FakeGuest::new();
        // Put the second fraction on the first unmapped page.
        m.put_u32(TAGS, 0x1000).put_u32(0x1000 + 0x8001 * 16 + 8, 0x3000 - 0x318);
        let weapon = non_null_tag::<Weap>(&m, 0x1234_8001).unwrap();
        m.put_f32(0x2ffc, 1.5);
        assert_eq!(scope_size(&m, weapon), None);
        m.put_f32(0x3000, 2.0);
        assert_eq!(scope_size(&m, weapon), Some([1.5, 2.0]));
        m.put_u32(TAGS, u32::MAX - 7).put_u32(0, 0x2000);
        assert!(non_null_tag::<Weap>(&m, 0).is_none());
    }

    #[test]
    fn a_definitions_blocks_read_whole_with_their_addresses() {
        let mut m = FakeGuest::new();
        let (tags, root) = (0x1000, 0x2000);
        m.put_u32(TAGS, tags).put_u32(tags + 3 * 0x10 + 8, root);
        m.put_u32(root + 0x08, 2).put_u32(root + 0x0c, 0x3000);
        m.put_u32(root + 0x10, 1).put_u32(root + 0x14, 0x4000);
        m.put_u32(root + 0x20, 0);
        m.put(0x3000, &[7u8; 2 * walk::BITMAP_SIZE]).put(0x4000, &[9u8; walk::TEXT_SIZE]);
        let b = blocks(&m, 0xe123_0003).unwrap();
        assert_eq!((b.bitmaps.0, b.bitmaps.1.len()), (0x3000, 2 * walk::BITMAP_SIZE));
        assert_eq!(b.definition().texts, &[9u8; walk::TEXT_SIZE][..]);
        assert!(b.screens.1.is_empty());
        assert_eq!(b.address(Kind::Bitmap, 1), 0x3000 + walk::BITMAP_SIZE as u32);
        assert_eq!(b.address(Kind::Text, 0), 0x4000);
        // A count no definition has is not read.
        m.put_u32(root + 0x08, MAX_WIDGETS + 1);
        assert!(blocks(&m, 0xe123_0003).is_none());
    }

    #[test]
    fn a_text_widgets_colours_read_through_their_pointers() {
        let mut m = FakeGuest::new();
        m.put_u32(TEXT_COLOUR, 0x6000).put_u32(TEXT_SHADOW, 0);
        for (i, v) in [1.0f32, 0.5, 0.25, 0.0].into_iter().enumerate() {
            m.put_f32(0x6000 + 4 * i as u32, v).put_f32(0x6100 + 4 * i as u32, v * 0.5);
        }
        assert_eq!(text_colours(&m), Some(([1.0, 0.5, 0.25, 0.0], None)));
        m.put_u32(TEXT_SHADOW, 0x6100);
        assert_eq!(text_colours(&m), Some(([1.0, 0.5, 0.25, 0.0], Some([0.5, 0.25, 0.125, 0.0]))));
        m.put_u32(HUD_GLOBALS, 0x7000).put_u32(0x70a4, 0x00ff_8040);
        assert_eq!(text_tint(&m), Some(0x00ff_8040));
    }

    #[test]
    fn the_user_state_is_the_players_byte() {
        let mut m = FakeGuest::new();
        let (users, players, table) = (0x1000, 0x1100, 0x8000);
        m.put_u32(USERS, users).put_u32(PLAYERS, players).put_u32(players + 0x44, table);
        m.put_u32(users + 0xc, 0xec70_0002).put_u32(users + 0x10, u32::MAX);
        let record = table + 2 * PLAYER_SIZE;
        m.put_u8(record + 0x88, 3);
        assert_eq!(user_state(&m, 0), Some(true));
        m.put_u8(record + 0x88, 2);
        assert_eq!(user_state(&m, 0), Some(false));
        assert_eq!(user_state(&m, 1), Some(false), "no player");
        assert_eq!(user_state(&m, u32::MAX), Some(false), "no user");
    }

    #[test]
    fn the_view_reads_the_window_the_frame_and_the_quarter_rule() {
        let mut m = FakeGuest::new();
        for (i, v) in [0u16, 0, 480, 640, 36, 48, 444, 592].into_iter().enumerate() {
            m.put_u16(WINDOW + 2 * i as u32, v);
        }
        m.put_u32(ENGINE, 0).put_u8(QUARTER, 1);
        let s = screen(&m).unwrap();
        assert_eq!((s.window, s.frame, s.quarter), ([0, 0, 480, 640], [36, 48, 444, 592], true));
        // A game of kind 3 never takes the quarter rule.
        m.put_u32(ENGINE, 0x7000).put_u8(0x7001, 1).put_u16(0x7002, 0).put_u32(0x7008, 3);
        assert!(!screen(&m).unwrap().quarter);
    }

    /// `0x001392c5`'s reads: the appearance at the datum's index with no
    /// salt check, each colour from the globals tag's block in range and
    /// the default colour out of it or with no scenario.
    #[test]
    fn an_emblem_reads_its_players_appearance_and_profile_colours() {
        let mut m = FakeGuest::new();
        let (players, table, matg, block, default) = (0x1100, 0x8000, 0x3000, 0x4000, 0x5000);
        m.put_u32(PLAYERS, players).put_u32(players + 0x44, table);
        let at = table + 2 * PLAYER_SIZE + APPEARANCE;
        // Colours 1, 0, 5 (past the block) and -1.
        m.put_u32(at, 0xff05_0001).put_u32(at + 4, 0x0007_1e00).put_u32(at + 8, 3).put_u32(at + 12, 4);
        m.put_u32(SCENARIO, 0x9000).put_u32(GLOBALS_TAG, matg).put_u32(matg + 0x160, 2).put_u32(matg + 0x164, block);
        m.put_f32(block, 0.5).put_f32(block + 12, 0.25).put_f32(block + 20, 0.75);
        m.put_u32(SHIELD_COLOUR, default).put_f32(default, 1.0);
        m.put_u32(walk::global::EMBLEM_COUNT, 0x1234_5600);
        let e = emblem(&m, 0xabcd_0002).unwrap().unwrap();
        assert_eq!(e.player, 0xabcd_0002);
        assert_eq!(e.appearance, [0xff05_0001, 0x0007_1e00, 3, 4]);
        let f = |v: f32| v.to_bits();
        assert_eq!(e.colours, [[f(0.25), 0, f(0.75)], [f(0.5), 0, 0], [f(1.0), 0, 0], [f(1.0), 0, 0]]);
        assert_eq!(e.count_word, 0x1234_5600);
        m.put_u32(SCENARIO, 0);
        assert_eq!(emblem(&m, 2).unwrap().unwrap().colours[0], [f(1.0), 0, 0], "no scenario: the default");
        assert_eq!(emblem(&m, u32::MAX), Some(None));
    }

    #[test]
    fn a_bitmaps_sprite_and_image_read_at_their_offsets() {
        let mut m = FakeGuest::new();
        let (data, sequences, sprites, images) = (0x2000, 0x3000, 0x4000, 0x5000);
        m.put_u32(data + 0x3c, 2).put_u32(data + 0x40, sequences).put_u32(data + 0x44, 3).put_u32(data + 0x48, images);
        let second = sequences + 0x3c;
        m.put_u16(second + 0x20, 1).put_u16(second + 0x22, 2).put_u32(second + 0x34, 1).put_u32(second + 0x38, sprites);
        m.put_u16(sprites, 2);
        for (i, v) in [0.25f32, 0.5, 0.0, 1.0].into_iter().enumerate() {
            m.put_f32(sprites + 8 + 4 * i as u32, v);
        }
        let image = images + 2 * 0x74;
        m.put_u16(image + 4, 64).put_u16(image + 6, 32).put_u16(image + 0x0e, 0x10);
        m.put_u32(TAGS, 0x1000).put_u32(0x1000 + 0x8001 * 16 + 8, data);
        let b = GuestBitmap::from_tag(&m, 0x1234_8001).unwrap();
        assert_eq!((b.sequences(), b.images()), (Some(2), Some(3)));
        assert_eq!(b.sequence(1), Some(Sequence { first_image: 1, image_count: 2, sprite_count: 1 }));
        let s = walk::sprite(&b, 1, false).unwrap().unwrap();
        assert_eq!((s.image, s.width, s.height, s.bounds), (2, 64, 32, [0.25, 0.5, 0.0, 1.0]));
        assert_eq!(b.image(2), Some(Image { width: 64, height: 32, texels: true }));
        assert!(b.sequence(-1).is_none());
        assert!(b.sprite(1, i32::MAX).is_none());
        assert!(b.image(i32::MAX).is_none());
    }

    #[test]
    fn bitmap_lookup_rejects_missing_roots_and_wrapped_addresses() {
        let mut m = FakeGuest::new();
        assert!(GuestBitmap::from_tag(&m, 1).is_none());
        m.put_u32(TAGS, 0x1000).put_u32(0x1018, 0);
        assert_eq!(tag_view::<Bitm>(|at| m.u32(at).ok(), 1), Some(Bitm::at(0)));
        assert!(GuestBitmap::from_tag(&m, 1).is_none());

        // The wrapped addresses would read successfully on the low page.
        m.put_u32(0, 0x2000).put_u32(TAGS, 0xffff_ffe8);
        assert!(GuestBitmap::from_tag(&m, 1).is_none());
        m.put_u32(TAGS, 0x1000).put_u32(0x1018, 0xffff_ffbc);
        assert_eq!(GuestBitmap::from_tag(&m, 1).unwrap().images(), None);

        m.put_u32(0x1018, 0x2000).put_u32(0x2048, 0xffff_fffc);
        let b = GuestBitmap::from_tag(&m, 1).unwrap();
        assert_eq!(b.image(0), None, "the width field would wrap");
        assert_eq!(b.image(1), None, "the image stride would wrap");
    }

    /// A first-person view looking down -z with an identity view matrix
    /// and unit projection terms.
    fn first_person() -> FakeGuest {
        let mut m = FakeGuest::new();
        let (users, players, table) = (0x1000, 0x1100, 0x8000);
        m.put_u32(VIEW_USER, 0).put_u32(USERS, users).put_u32(PLAYERS, players).put_u32(players + 0x44, table);
        m.put_u32(users + 0xc, 0).put_u32(table + 0x2c, 0xe000_0001);
        m.put_u32(DIRECTORS + 0xc, FIRST_PERSON).put_f32(DIRECTORS + 4, 0.0);
        m.put_u16(FIRST_PERSON_READY, 0).put_f32(FIRST_PERSON_WEAPONS + 0x48, 0.0);
        for at in (CAMERA..CAMERA + 0x24).step_by(4) {
            m.put_f32(at, 0.0);
        }
        // Forward is -z; the aim is one unit ahead.
        m.put_f32(CAMERA + 0x14, -1.0);
        for o in (0..0xa0).step_by(4) {
            m.put_f32(VIEW_MATRIX + o, 0.0);
        }
        m.put_f32(VIEW_MATRIX, 1.0).put_f32(VIEW_MATRIX + 0x04, 1.0).put_f32(VIEW_MATRIX + 0x14, 1.0).put_f32(VIEW_MATRIX + 0x24, 1.0);
        m.put_f32(VIEW_MATRIX + 0x78, 1.0).put_f32(VIEW_MATRIX + 0x8c, 1.0);
        for (i, v) in [0u16, 0, 480, 640].into_iter().enumerate() {
            m.put_u16(WINDOW + 2 * i as u32, v);
        }
        m
    }

    #[test]
    fn the_aim_point_projects_to_the_windows_middle_and_follows_the_camera() {
        let mut m = first_person();
        assert_eq!(aim(&m), Some(Some(240.0)));
        // The view's own y of a quarter up the screen: a quarter above the middle.
        m.put_f32(VIEW_MATRIX + 0x2c, 0.5);
        assert_eq!(aim(&m), Some(Some(120.0)));
        // Past the window's edge the centre keeps the frame's.
        m.put_f32(VIEW_MATRIX + 0x2c, 1.5);
        assert_eq!(aim(&m), Some(None));
    }

    /// The fan reads the window's width times the first zoom fraction and
    /// its height times the second, about the centre anchor.
    #[test]
    fn the_weapon_screen_reads_the_zoomed_window_about_the_centre() {
        let screen = WeaponScreen { zoom: [0.125, 0.25], centre: [320.0, 250.0], window: [640.0, 480.0] };
        assert_eq!(screen.source(), [280.0, 190.0, 80.0, 120.0]);
        let whole = WeaponScreen { zoom: [1.0, 1.0], centre: [320.0, 240.0], window: [640.0, 480.0] };
        assert_eq!(whole.source(), [0.0, 0.0, 640.0, 480.0]);
    }

    /// The chain draws nothing off a first-person camera, with no player or
    /// with a unit that does not resolve.
    #[test]
    fn the_weapon_screen_needs_a_first_person_users_unit() {
        let mut m = first_person();
        // No object pool: the unit resolves to nothing.
        m.put_u32(0x004e_0300, 0);
        assert_eq!(weapon_screen(&m), Some(None), "the unit is not in the object pool");
        m.put_u32(DIRECTORS + 0xc, 0x0023_cbb0);
        assert_eq!(weapon_screen(&m), Some(None), "another camera");
        let mut m = first_person();
        m.put_u32(0x1000 + 0xc, u32::MAX);
        assert_eq!(weapon_screen(&m), Some(None), "no player");
        let mut m = first_person();
        m.put_u32(VIEW_USER, u32::MAX);
        assert_eq!(weapon_screen(&m), Some(None), "no user");
    }

    #[test]
    fn the_centre_keeps_the_frames_y_off_a_first_person_camera() {
        let mut m = first_person();
        m.put_u32(DIRECTORS + 0xc, 0x0023_cbb0);
        assert_eq!(aim(&m), Some(None));
        let mut m = first_person();
        m.put_u32(0x8000 + 0x2c, u32::MAX);
        assert_eq!(aim(&m), Some(None), "no unit");
        let mut m = first_person();
        m.put_u32(0x1000 + 0xc, u32::MAX);
        assert_eq!(aim(&m), Some(None), "no player");
    }

    /// The word reads the HUD made before the views: the same answers over
    /// the same memory, for every user and a spread of datums.
    #[test]
    fn the_player_views_answer_as_the_old_word_reads_did() {
        fn player_of(mem: &dyn GuestMemory, user: u32) -> Option<u32> {
            if user == u32::MAX {
                return Some(u32::MAX);
            }
            let users = mem.u32(USERS).ok()?;
            mem.u32(users.checked_add(user.checked_mul(4)?)?.checked_add(0xc)?).ok()
        }
        fn record(mem: &dyn GuestMemory, user: u32) -> Option<Option<u32>> {
            let player = player_of(mem, user)?;
            if player == u32::MAX {
                return Some(None);
            }
            let table = mem.u32(mem.u32(PLAYERS).ok()?.checked_add(0x44)?).ok()?;
            Some(Some(table.checked_add((player & 0xffff) * PLAYER_SIZE)?))
        }
        fn by_datum(mem: &dyn GuestMemory, datum: u32) -> Option<Option<u32>> {
            if datum == u32::MAX {
                return Some(None);
            }
            let table = mem.u32(PLAYERS).ok()?;
            let index = datum & 0xffff;
            if index as i32 >= mem.i32(table.checked_add(0x38)?).ok()? {
                return Some(None);
            }
            let size = mem.u32(table.checked_add(0x24)?).ok()?;
            let at = mem.u32(table.checked_add(0x44)?).ok()?.checked_add(size.checked_mul(index)?)?;
            let salt = mem.u16(at).ok()? as i16;
            Some((salt != 0 && i32::from(salt) == (datum as i32) >> 16).then_some(at))
        }
        let mut m = FakeGuest::new();
        let (users, players, table) = (0x1000, 0x1100, 0x8000);
        m.put_u32(USERS, users).put_u32(PLAYERS, players);
        m.put_u32(players + 0x24, PLAYER_SIZE).put_u32(players + 0x38, 3).put_u32(players + 0x44, table);
        m.put(table, &vec![0u8; 3 * PLAYER_SIZE as usize]);
        for (user, player) in [0xec70_0002u32, u32::MAX, 0xec71_0001, 0xec72_0000].into_iter().enumerate() {
            m.put_u32(users + 0xc + 4 * user as u32, player);
        }
        for (slot, salt) in [0x7000u16, 0, 0x7002].into_iter().enumerate() {
            let at = table + slot as u32 * PLAYER_SIZE;
            m.put_u16(at, salt).put_u8(at + 0x88, 1 + 2 * slot as u8);
        }
        for user in [0, 1, 2, 3, u32::MAX] {
            assert_eq!(player_record(&m, user), record(&m, user), "user {user}");
            let state = match record(&m, user) {
                Some(Some(at)) => Some(matches!(m.u8(at + 0x88).ok(), Some(1 | 3))),
                other => other.map(|_| false),
            };
            assert_eq!(user_state(&m, user), state, "user {user}");
        }
        for datum in [u32::MAX, 0, 1, 2, 3, 0x7000_0000, 0x7001_0001, 0x7002_0002, 0x7003_0002, 0x8000_0000, 0xffff_0002] {
            assert_eq!(player_by_datum(&m, datum), by_datum(&m, datum), "datum {datum:#x}");
        }
    }
}
