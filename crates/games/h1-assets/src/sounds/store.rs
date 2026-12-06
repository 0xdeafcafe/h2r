//! Sounds into the tag store (docs/games/h1/asset-store.md, "Assets into
//! the store").
//!
//! - [`to_store`]: a `snd!` is one tag. Its gestalt entries are per map, so
//!   the stored tag holds the 20-byte header with the gestalt indices unset
//!   (and a promotion's fields, naming the target sound by key) and, as a
//!   resource no field names, the sound's [payload](crate::sounds::payload).
//!   The map build makes the gestalt: it decodes each reached sound's
//!   payload and calls [`ConvertedSound::add_to`]. That build step is
//!   slice 6.
//! - [`looping_to_store`]: an `lsnd`, its sounds named by key.
//! - [`environment_to_store`]: an `snde`.

use std::collections::HashMap;

use h1_map::Tag;
use h1_store::Refs;
use map::build::Block;

use crate::sounds::convert::{ConvertedSound, convert_sound, write_promotion};
use crate::sounds::h1::Sound;
use crate::sounds::looping;
use crate::store::{Ctx, Result, Stored, datum};

/// Converts the `snd!` `tag` and puts it.
pub fn to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let key = ctx.key(tag, b"snd!")?;
    let sound = Sound::read(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    let mut converted: ConvertedSound =
        convert_sound(&sound, ctx.map).map_err(|e| ctx.fail(tag, e))?;
    let promotion = converted.promotion.take();
    let mut refs = Refs::new();
    let mut root = Block::new(converted.header.to_vec());
    if let Some(p) = promotion {
        let target = match &p.target {
            Some(name) => Some(ctx.key_of(name, b"snd!", tag)?),
            None => None,
        };
        let datum = target.as_ref().map(|k| refs.id(k));
        write_promotion(&mut root, &p, datum);
    }
    let built = h1_store::Built::new(key, &root, &[], None, &refs, Some(&converted.to_payload()))
        .map_err(|e| ctx.fail(tag, e))?;
    ctx.put(&built)
}

/// Places a stored sound in a map being built: the sound read from its
/// `payload` ([`ConvertedSound::from_payload`]) adds its entries to
/// `gestalt` and its chunks to `set`, and the gestalt indices land in
/// `header`, the built `snd!` block of the stored tag (whose promotion
/// fields stay as they are). This is the per-build half of
/// [`to_store`].
pub fn place(
    payload: &[u8],
    gestalt: &mut crate::sounds::SoundGestalt,
    set: &mut map::build::TagSet,
    header: &mut Block,
) -> crate::sounds::Result<()> {
    let sound = ConvertedSound::from_payload(payload)?;
    let placed = sound.add_samples(gestalt, set)?;
    let n = crate::sounds::convert::snd::LEN;
    if header.bytes.len() < n || placed.root.bytes.len() < n {
        return Err(crate::sounds::Error::Invalid(
            "a stored snd! is shorter than its 20-byte header".into(),
        ));
    }
    header.bytes[..n].copy_from_slice(&placed.root.bytes[..n]);
    Ok(())
}

/// Converts the `lsnd` `tag` and puts it; each sound it names is the key
/// of that `snd!`.
pub fn looping_to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let key = ctx.key(tag, b"lsnd")?;
    let l = looping::read_definition(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    let mut refs = Refs::new();
    let mut ids = HashMap::new();
    for name in l.sound_names() {
        let k = ctx.key_of(&name, b"snd!", tag)?;
        let id = datum(&mut refs, Some(&k));
        ids.insert(name, id);
    }
    let c = l.to_h2(&ids);
    ctx.put_converted(tag, key, &c, &refs, None)
}

/// Converts the `snde` `tag` and puts it.
pub fn environment_to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let key = ctx.key(tag, b"snde")?;
    let c = looping::read_environment(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    ctx.put_converted(tag, key, &c, &Refs::new(), None)
}
