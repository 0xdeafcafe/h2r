//! Which custom game profiles to show and what selecting one will do.

pub use variants::record::GameType;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditTarget {
    Game,
    Playlist,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Purpose {
    EditGame,
    Play,
    EditPlaylist,
}

/// The screen interprets the save-content type as signed and assigns the
/// gaps between saved variant types to the adjoining profile lists.
/// Editing a game takes precedence and doesn't require playlist state.
pub fn select_loader<E>(
    save_content_type: i32,
    mut editing: impl FnMut(GameType, EditTarget) -> Result<bool, E>,
) -> Result<(GameType, Purpose), E> {
    let game = match save_content_type {
        ..=0 | 3 => GameType::Oddball,
        6 => GameType::Ctf,
        10.. => GameType::Territories,
        value => GameType::from_content_type(value as u32)
            .expect("all remaining save-content types are built-in variants"),
    };
    let purpose = if editing(game, EditTarget::Game)? {
        Purpose::EditGame
    } else if editing(game, EditTarget::Playlist)? {
        Purpose::EditPlaylist
    } else {
        Purpose::Play
    };
    Ok((game, purpose))
}
