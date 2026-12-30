//! The kit's 16 pt SVG drawings, including the paths from Art.pm and Art2.pm.
//! The atlas rasterises these bodies at the size each control uses.

macro_rules! icons {
    ($($name:ident $says:literal $art:literal)*) => {
        /// One icon of the kit.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Icon {
            $(#[doc = $says] $name,)*
        }

        impl Icon {
            pub(crate) const ALL: &'static [Icon] = &[$(Icon::$name,)*];

            /// Look up an art key from the design, independent of the icon font.
            pub(super) fn named(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($name) => Some(Icon::$name),)*
                    _ => None,
                }
            }

            /// Its shapes, as the body of an SVG.
            pub(super) const fn art(self) -> &'static str {
                match self {
                    $(Icon::$name => $art,)*
                }
            }

            /// What it stands for.
            pub(crate) const fn says(self) -> &'static str {
                match self {
                    $(Icon::$name => $says,)*
                }
            }
        }
    };
}

icons! {
    Select "A plain click selects."
        r##"<path fill='#f0f0f0' d='M3 1v12l3-2.8L8 15l2-.9-2-4.6h4.200z'/>"##
    SubSelect "Select a part: a point, a face."
        r##"<path fill='#2d2d30' stroke='#f0f0f0' stroke-width='1.2' d='M3.600 2v9.800l2.600-2.400L8.300 14l1.200-.5-2-4.700h3.400z'/>"##
    Move "Move."
        r##"<path fill='#d0d0d0' d='M8 0l3 3H9v4h4V5l3 3-3 3V9H9v4h2l-3 3-3-3h2V9H3v2L0 8l3-3v2h4V3H5z'/>"##
    Hand "The player's own hand."
        r##"<path fill='#f0f0f0' d='M4 7V3h1.800v4h.4V1.800H8V7h.4V2.300h1.800V7h.4V4h1.800v6c0 2.500-1.600 4-3.900 4S5 13 4 11.300L1.500 8.500l1.300-.9z'/><path fill='#4ea6ea' d='M5.500 14.500h6V16h-6z'/>"##
    Rotate "Rotate."
        r##"<path fill='#d0d0d0' d='M8 2a6 6 0 1 0 6 6h-2.200A3.800 3.800 0 1 1 8 4.200V7l4.500-3.700L8 0z'/>"##
    Scale "Scale."
        r##"<path fill='#d0d0d0' d='M1 7h2v6h6v2H1z'/><path fill='#4ea6ea' d='M7 1h8v8h-2.300V4.900L7.600 10 6 8.400l5.100-5.100H7z'/>"##
    Add "Add."
        r##"<path fill='#7cc36e' d='M6 2h4v4h4v4h-4v4H6v-4H2V6h4z'/>"##
    Path "A curve with its points."
        r##"<path fill='none' stroke='#4ea6ea' stroke-width='1.8' d='M2.500 12.500C5 3 10 13 13.500 3.500'/><path fill='#fff' d='M1 11h3v3H1zM12 2h3v3h-3zM6.500 6.500h3v3h-3z'/>"##
    Ground "Ground: sculpting, terrain."
        r##"<path fill='#8a6a45' d='M0 14L5 6l3 4 2-3 6 7z'/><path fill='#7cc36e' d='M5 6L0 14h4l3-5.300zM10 7l-2 3 1.500 2L11 8.500z'/><path fill='#d0d0d0' d='M11.500 0L15 3.500h-2.300V6h-2.400V3.500H8z'/>"##
    Pencil "Draw samples."
        r##"<path fill='#e8c15a' d='M10.500 2.200l3.300 3.300-8 8-3.300-3.300z'/><path fill='#d0d0d0' d='M11.500 1.200l1-.9 3.200 3.200-.9 1zM2 10.800l3.200 3.200L1 15z'/><path fill='#1b1b1c' d='M1.400 13.400l1.200 1.200L1 15z'/>"##
    Paint "Paint."
        r##"<path fill='#d99a4e' d='M1 13c2 0 1.500-3 3.500-4L7 11.500C6 14 3 15 1 13z'/><path fill='#d0d0d0' d='M5.300 8.200L12.500 1c1-.8 3 1 2.200 2.200L7.800 10.700z'/>"##
    Water "Water."
        r##"<path fill='#4ea6ea' d='M8 1c3 4 5 6.500 5 9a5 5 0 0 1-10 0c0-2.500 2-5 5-9z'/><path fill='#a8d6f7' d='M5.200 9.500c0 2 1 3.200 2.600 3.500-2.800.3-3.800-1.700-2.600-3.500z'/>"##
    Fog "Fog, effects."
        r##"<path fill='#d0d0d0' d='M4 9a3 3 0 0 1 .3-5.900A4 4 0 0 1 12 4.200 2.500 2.500 0 0 1 12.500 9z'/><path fill='#8a8a8f' d='M2 11h9v1.500H2zM5 13.500h9V15H5z'/>"##
    Sky "Sky and weather."
        r##"<path fill='#e8c15a' d='M11 1a4 4 0 1 1-4 4 4 4 0 0 1 4-4z'/><path fill='#d0d0d0' d='M3.500 14a2.700 2.700 0 0 1 .3-5.400 3.700 3.700 0 0 1 7-.2A2.800 2.800 0 0 1 11.500 14z'/>"##
    Rain "Rain or snow."
        r##"<path fill='#d0d0d0' d='M4 8a3 3 0 0 1 .3-5.900A4 4 0 0 1 12 3.200 2.500 2.500 0 0 1 12.500 8z'/><path fill='#4ea6ea' d='M4.500 9.500h1.500l-1 4H3.500zM8 9.500h1.500l-1 5H7zM11.500 9.500H13l-1 4h-1.500z'/>"##
    Light "A light, lighting."
        r##"<path fill='#e8c15a' d='M8 1a4.600 4.600 0 0 0-2.500 8.500V11h5V9.500A4.600 4.600 0 0 0 8 1z'/><path fill='#d0d0d0' d='M5.500 12h5v1.200h-5zM6.500 14h3v1h-3z'/>"##
    Encounter "Encounters, the AI."
        r##"<path fill='#b98ae0' d='M8 1c3.500 0 5 2.300 5 5v2l1.500 3-3 .5L10 15H6l-1.500-3.500-3-.5L3 8V6c0-2.700 1.500-5 5-5z'/><path fill='#2d2d30' d='M4.800 6.200l2.700 1.300v1.300L4.800 8zM11.200 6.200L8.500 7.500v1.300L11.200 8z'/>"##
    Flag "Flags and goals."
        r##"<path fill='#d0d0d0' d='M2 1h1.700v14H2z'/><path fill='#e8685c' d='M4.500 2h9l-2.500 3 2.500 3h-9z'/>"##
    Sound "A sound."
        r##"<path fill='#d0d0d0' d='M1 5.500h3L8 2v12L4 10.500H1z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.5' d='M10 5.500c1.300 1.500 1.300 3.500 0 5M12 3.500c2.500 2.700 2.500 6.300 0 9'/>"##
    Scenery "Scenery."
        r##"<path fill='#7cc36e' d='M8 0l4 5h-2l3.500 5H2.500L6 5H4z'/><path fill='#d99a4e' d='M7 10h2v5H7z'/>"##
    Crate "A crate, an object, a model."
        r##"<path fill='#efc27f' d='M8 1l6 3-6 3-6-3z'/><path fill='#c98f45' d='M2 5l5.500 2.800V15L2 12z'/><path fill='#96642a' d='M14 5L8.500 7.800V15L14 12z'/>"##
    Vehicle "A vehicle."
        r##"<path fill='#7cc36e' d='M1 8l2-1 2-3h5l2.500 3L15 8v3h-1.200a2.300 2.300 0 0 0-4.400 0H6.800a2.300 2.300 0 0 0-4.400 0H1z'/><path fill='#d0d0d0' d='M4.600 9.800a1.700 1.700 0 1 1-.1 0zM11.600 9.800a1.700 1.700 0 1 1-.1 0z'/><path fill='#2d2d30' d='M5.800 5h1.900v2H4.500zM8.500 5h1.200l1.600 2H8.500z'/>"##
    Weapon "A weapon, a pickup."
        r##"<path fill='#d0d0d0' d='M0 5h11V4h1v1h4v2h-4v1H8.500L8 10H6l.4-2H4.500L3 12H.5z'/><path fill='#e8c15a' d='M8.800 8.800h2L10.300 13h-2z'/>"##
    Level "A level."
        r##"<path fill='#8fc7a0' d='M1 3l4-1.500v11L1 14z'/><path fill='#d9cf9a' d='M5.700 1.500L10 3v11l-4.300-1.500z'/><path fill='#7fb3dd' d='M10.700 3L15 1.500v11L10.700 14z'/>"##
    Folder "A folder."
        r##"<path fill='#d0d0d0' d='M1 3h5l1.500 1.500H15V14H1z'/><path fill='#3f3f46' d='M2.200 6.200h11.600v6.600H2.200z'/>"##
    FolderOpen "An open folder."
        r##"<path fill='#d0d0d0' d='M1 3h5l1.500 1.500H13V6h3l-2.500 8H1z'/><path fill='#3f3f46' d='M4 7.200h10.300L12.700 12.800H2.400z'/>"##
    Script "A script."
        r##"<path fill='#d0d0d0' d='M2 1h8l4 4v10H2z'/><path fill='#2d2d30' d='M3.300 2.300h6v3.400h3.400v8H3.300z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.3' d='M6.500 7.500L4.700 9.500l1.800 2M9.500 7.500l1.800 2-1.800 2'/>"##
    Film "A film, a cinematic, an animation."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#2d2d30' d='M2 3h1.500v1.500H2zM2 6h1.500v1.500H2zM2 9h1.500v1.500H2zM2 11.700h1.500V13H2zM12.500 3H14v1.500h-1.500zM12.500 6H14v1.500h-1.500zM12.500 9H14v1.500h-1.500zM12.500 11.700H14V13h-1.500z'/><path fill='#5b8fc0' d='M4.700 3h6.600v4.400H4.700zM4.700 8.600h6.600V13H4.700z'/>"##
    Save "Save."
        r##"<path fill='#d0d0d0' d='M1 1h12l2 2v12H1z'/><path fill='#2d2d30' d='M4 2.200h7v4H4zM3.500 9h9v5h-9z'/><path fill='#d0d0d0' d='M8.300 2.800h1.700v2.800H8.300z'/>"##
    SaveAll "Save everything."
        r##"<path fill='#d0d0d0' d='M4 0h10l2 2v9H4z'/><path fill='#2d2d30' d='M6 1h6v3H6z'/><path fill='#d0d0d0' d='M0 5h3v7h8v3H0z'/>"##
    Undo "Undo."
        r##"<path fill='#4ea6ea' d='M7 1v3c5 0 8 2.500 8 8-1.500-3-4-4-8-4v3L1 6z'/>"##
    Redo "Redo."
        r##"<path fill='#6a6a6e' d='M9 1v3C4 4 1 6.500 1 12c1.500-3 4-4 8-4v3l6-5z'/>"##
    Play "Play."
        r##"<path fill='#8ae28a' d='M3 1.500L14 8 3 14.500z'/>"##
    Stop "Stop."
        r##"<path fill='#e8685c' d='M3 3h10v10H3z'/>"##
    Pause "Pause."
        r##"<path fill='#4ea6ea' d='M3 2h3.500v12H3zM9.500 2H13v12H9.500z'/>"##
    New "New."
        r##"<path fill='#d0d0d0' d='M3 3h6l3 3v9H3z'/><path fill='#2d2d30' d='M4.300 4.300h4v2.400h2.400v7H4.300z'/><path fill='#e8c15a' d='M3 0l.8 2L6 3l-2.200.8L3 6l-.8-2.200L0 3l2.200-1z'/>"##
    Open "Open."
        r##"<path fill='#d0d0d0' d='M0 4h5l1.500 1.500H11V7h4l-2.500 7H0z'/><path fill='#2d2d30' d='M3 8.200h10.200l-1.500 4.600H1.500z'/><path fill='#4ea6ea' d='M9 0h5v5h-1.800V3.100L9.800 5.500 8.500 4.200 10.900 1.800H9z'/>"##
    Search "Search."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='2.4' d='M10 10l4.500 4.500'/><circle cx='6.500' cy='6.500' r='4.300' fill='none' stroke='#d0d0d0' stroke-width='1.700'/>"##
    Dropper "Take a colour from the window."
        r##"<path fill='#d0d0d0' d='M9.300 2.700l1.700-1.700c1.300-1.300 5.300 2.700 4 4l-1.700 1.700 1 1-1.500 1.500-6-6 1.500-1.500z'/><path fill='#4ea6ea' d='M7 5l4 4-5.500 5.500-3 .5-1.500 1-1-1 1-1.500.5-3z'/>"##
    Square "A colour by its saturation and brightness."
        r##"<path fill='#d0d0d0' d='M1 1h14v14H1z'/><path fill='#4ea6ea' d='M2.300 13.700L13.700 2.300v11.400z'/><path fill='#fff' d='M2.300 2.300h11.400L2.300 13.700z'/>"##
    Pin "Keep a tab or a pane."
        r##"<path fill='#d0d0d0' d='M4.500 1h7v1.200h-1V8H12v1.300H8.700V14H7.300V9.300H4V8h1.500V2.200h-1z'/><path fill='#2d2d30' d='M6.700 2.200h1.600V8H6.700z'/>"##
    PinSideways "A pane that can be put away."
        r##"<g transform='rotate(-90 8 8)'><path fill='#d0d0d0' d='M4.500 1h7v1.200h-1V8H12v1.300H8.700V14H7.300V9.300H4V8h1.500V2.200h-1z'/><path fill='#2d2d30' d='M6.700 2.200h1.600V8H6.700z'/></g>"##
    Close "Close, remove."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.7' d='M3.500 3.500l9 9M12.500 3.500l-9 9'/>"##
    Down "The arrow of a combo and a menu."
        r##"<path fill='#d0d0d0' d='M4 6h8l-4 4.500z'/>"##
    Closed "A row that opens."
        r##"<path fill='none' stroke='#d0d0d0' d='M6 4l4 4-4 4z'/>"##
    Opened "A row that is open."
        r##"<path fill='#f0f0f0' d='M11 5v6H5z'/>"##
    Settings "Settings, physics."
        r##"<path fill='#d0d0d0' d='M7 1h2l.4 2 1.400.6 1.700-1.100 1.400 1.400-1.100 1.700.6 1.400 2 .4v2l-2 .4-.6 1.400 1.100 1.700-1.400 1.400-1.700-1.100-1.400.6-.4 2H7l-.4-2-1.400-.6-1.700 1.100-1.400-1.400 1.100-1.700L2.600 9.800l-2-.4v-2l2-.4.600-1.400-1.100-1.700 1.400-1.400 1.700 1.100L6.600 3z'/><path fill='#2d2d30' d='M8 5.700a2.500 2.500 0 1 0 .1 0z'/>"##
    Players "Players, characters."
        r##"<path fill='#4ea6ea' d='M5 2a2.500 2.500 0 1 1-.1 0zM1 14V11c0-2 1.500-3 4-3s4 1 4 3v3z'/><path fill='#9ccdf2' d='M11.500 4a2 2 0 1 1-.1 0zM10 14v-3.500c0-.8-.3-1.500-.8-2 3.500-.8 5.800.4 5.800 2.500v3z'/>"##
    Camera "A camera."
        r##"<path fill='#d0d0d0' d='M1 4h9v8H1zM11 7l4-2.500v7L11 9z'/><path fill='#e8685c' d='M2.500 5.500H5V8H2.500z'/>"##
    Home "Home."
        r##"<path fill='#d0d0d0' d='M8 1l7 6.500h-2V15H9.500v-5h-3v5H3V7.500H1z'/>"##
    Warning "A warning."
        r##"<path fill='#e8c15a' d='M8 1l7.500 13.500H.5z'/><path fill='#2d2d30' d='M7.200 5.500h1.600v5H7.200zM7.200 11.500h1.600v1.500H7.200z'/>"##
    Refresh "Read again."
        r##"<path fill='#4ea6ea' d='M8 2a6 6 0 0 1 5 2.700L15 3v5h-5l1.500-1.700A3.800 3.800 0 0 0 4.500 7H2.200A6 6 0 0 1 8 2z'/><path fill='#d0d0d0' d='M8 14a6 6 0 0 1-5-2.700L1 13V8h5L4.500 9.700A3.800 3.800 0 0 0 11.500 9h2.300A6 6 0 0 1 8 14z'/>"##
    Show "Shown; what the view shows."
        r##"<path fill='#d0d0d0' d='M0 8c4-6 12-6 16 0-4 6-12 6-16 0z'/><path fill='#2d2d30' d='M8 4.800a3.200 3.200 0 1 0 .1 0z'/><path fill='#d0d0d0' d='M8 6.500a1.500 1.500 0 1 0 .1 0z'/>"##
    Building "A building."
        r##"<path fill='#d8d2c0' d='M1 7l7-5 7 5v8H1z'/><path fill='#8b8470' d='M8 2l7 5v8H8z'/><path fill='#2d2d30' d='M3 9h3v3H3z'/><path fill='#4ea6ea' d='M10 9h3v6h-3z'/>"##
    Volume "A volume, a collision shape."
        r##"<path fill='#e8c15a' fill-opacity='.27' stroke='#e8c15a' stroke-width='1.200' d='M2 5l6-3 6 3v7l-6 3-6-3z M2 5l6 3 6-3M8 8v7'/>"##
    Decal "A decal."
        r##"<path fill='#77777c' d='M1 1h14v14H1z'/><path fill='#e8685c' d='M8 3l1.300 3 3.300-.6-2.200 2.400 2 2.700-3.200-.5L8 13.200 6.800 10l-3.200.5 2-2.700L3.400 5.400l3.300.6z'/>"##
    Stripe "A stripe, bands round a thing."
        r##"<path fill='#77777c' d='M1 4h14v8H1z'/><path fill='#e8c15a' d='M3.500 3h3v10h-3zM9.500 3h3v10h-3z'/>"##
    Picture "A picture, a bitmap."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#5b8fc0' d='M2.200 3.200h11.600v9.600H2.200z'/><path fill='#7cc36e' d='M2.200 12.800L6 7l3 3.500 2-2 2.800 4.300z'/><path fill='#e8c15a' d='M10.500 4.300h2v2h-2z'/>"##
    Filter "Filter, sort."
        r##"<path fill='#d0d0d0' d='M1 4h14v1H1zM3 7h10v1H3zM5 10h6v1H5z'/>"##
    Error "An error."
        r##"<path fill='#e8685c' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='1.8' d='M5.300 5.300l5.400 5.400M10.700 5.300l-5.400 5.400'/>"##
    Info "A note."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M7 3.700h2v2H7zM7 6.800h2v5.500H7z'/>"##
    Done "Done, checked."
        r##"<path fill='#7cc36e' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='2' d='M4.500 8.200l2.500 2.500 4.500-5'/>"##
    Disc "A disc."
        r##"<path fill='#d0d0d0' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#4ea6ea' d='M8 3a5 5 0 0 1 5 5h-2.500A2.500 2.500 0 0 0 8 5.500z'/><path fill='#2d2d30' d='M8 6.300a1.700 1.700 0 1 1-.1 0z'/>"##
    Package "A package."
        r##"<path fill='#efc27f' d='M1 4l7-3 7 3v2H1z'/><path fill='#c98f45' d='M1 6h14v8H1z'/><path fill='#d0d0d0' d='M6.500 2h3v7l-1.500-1.200L6.500 9z'/>"##
    Copy "Copy."
        r##"<path fill='#d0d0d0' d='M1 1h9v2H3v8H1z'/><path fill='#d0d0d0' d='M5 5h10v10H5z'/><path fill='#2d2d30' d='M6.500 7.500h7v1.200h-7zM6.500 10h7v1.200h-7zM6.500 12.500h4v1.200h-4z'/>"##
    Delete "Delete."
        r##"<path fill='#d0d0d0' d='M6 1h4v1h4v2H2V2h4zM3 5h10l-1 10H4z'/><path fill='#2d2d30' d='M5.500 6.500h1.200l.3 6.500H5.900zM9.300 6.500h1.200L10.100 13H9z'/>"##
    Lock "Locked, read-only."
        r##"<path fill='#e8c15a' d='M2.500 7h11v8h-11z'/><path fill='none' stroke='#d0d0d0' stroke-width='2' d='M5 7V4.500a3 3 0 0 1 6 0V7'/><path fill='#2d2d30' d='M7.200 9.500h1.600v3H7.200z'/>"##
    Back "Back."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M7.500 4L3.500 8l4 4V9.200h5V6.800h-5z'/>"##
    Forward "Forward."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#ffffff' d='M8.500 4l4 4-4 4V9.200h-5V6.800h5z'/>"##
    Console "The console."
        r##"<path fill='#d0d0d0' d='M0 2h16v12H0z'/><path fill='#1b1b1c' d='M1.200 4.500h13.600v8.300H1.200z'/><path fill='none' stroke='#7cc36e' stroke-width='1.4' d='M3 6.500l2.200 2L3 10.500M7 10.700h4'/>"##
    Link "A link, live."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='2' d='M6.500 4.500L8.500 2.500a3.300 3.300 0 0 1 5 5l-2 2M9.500 11.500l-2 2a3.300 3.300 0 0 1-5-5l2-2'/><path fill='none' stroke='#4ea6ea' stroke-width='2' d='M5.500 10.500l5-5'/>"##
    Key "A keyframe, a shortcut."
        r##"<path fill='#e8c15a' d='M8 1l7 7-7 7-7-7z'/><path fill='#fff3c8' d='M8 1l7 7H1z'/>"##
    Curve "A curve."
        r##"<path fill='none' stroke='#5f5f64' stroke-width='1.4' d='M2 1v13h13'/><path fill='none' stroke='#4ea6ea' stroke-width='2' d='M3 12.500C6 12.500 6 3.500 14 3.500'/><path fill='#ffffff' d='M12 2h3v3h-3z'/>"##
    Text "Strings, titles."
        r##"<path fill='#d0d0d0' d='M2 2h12v4h-2V4.500H9.200V12.500H11V14H5v-1.500h1.800V4.500H4V6H2z'/>"##
    Device "A console, a phone, a headset."
        r##"<path fill='#d0d0d0' d='M0 2h12v8H0zM4 11h4v2h2v1H2v-1h2z'/><path fill='#5b8fc0' d='M1.200 3.200h9.600v5.600H1.200z'/><path fill='#d0d0d0' d='M11 6h5v9h-5z'/><path fill='#1b1b1c' d='M12 7.200h3v6h-3z'/>"##
    Help "Help."
        r##"<path fill='#4ea6ea' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='none' stroke='#ffffff' stroke-width='1.8' d='M5.700 6.200A2.300 2.300 0 1 1 8 8.300v1.500'/><path fill='#ffffff' d='M7.100 11h1.800v1.700H7.100z'/>"##
    More "More."
        r##"<path fill='#d0d0d0' d='M2 7h2.500v2.500H2zM6.800 7h2.500v2.500H6.800zM11.500 7H14v2.500h-2.500z'/>"##
    Remove "Take away."
        r##"<path fill='#e8685c' d='M2 6h12v4H2z'/>"##
    Clock "A time, a job."
        r##"<path fill='#d0d0d0' d='M8 1a7 7 0 1 1-.1 0z'/><path fill='#2d2d30' d='M8 2.800a5.200 5.200 0 1 1-.1 0z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.7' d='M8 4.500V8.300l2.800 1.600'/>"##
    Colour "Colour."
        r##"<path fill='#d0d0d0' d='M8 1c4 0 7 2.500 7 6 0 3-2.500 3-4 3s-1.500 1.500-1 2.500S9.500 15 8 15a7 7 0 0 1 0-14z'/><path fill='#e8685c' d='M5 4a1.400 1.400 0 1 1-.1 0z'/><path fill='#e8c15a' d='M9.500 3a1.400 1.400 0 1 1-.1 0z'/><path fill='#4ea6ea' d='M4 8a1.400 1.400 0 1 1-.1 0z'/><path fill='#7cc36e' d='M12.300 5.300a1.300 1.300 0 1 1-.1 0z'/>"##
    Insert "Insert after."
        r##"<path fill='#d0d0d0' d='M1 2h14v3H1zM1 11h14v3H1z'/><path fill='#7cc36e' d='M1 7h14v2H1z'/>"##
    Paste "Paste."
        r##"<path fill='#d0d0d0' d='M2 2h2.500V.8h5V2H12v3.500H7V15H2z'/><path fill='#2d2d30' d='M5.500 2h3v1.300h-3z'/><path fill='#4ea6ea' d='M8 6.500h7V15H8z'/><path fill='#2d2d30' d='M9.300 8.500h4.400v1H9.300zM9.300 10.500h4.400v1H9.300zM9.300 12.500h3v1h-3z'/>"##
    Duplicate "Duplicate."
        r##"<path fill='#d0d0d0' d='M1 1h9v4H5v5H1z'/><path fill='#4ea6ea' d='M6 6h9v9H6z'/><path fill='#2d2d30' d='M9.800 7.800h1.400v2h2v1.400h-2v2H9.800v-2h-2V9.800h2z'/>"##
    Label "A name the game matches by."
        r##"<path fill='#b98ae0' d='M1 3h9l5 5-5 5H1z'/><path fill='#2d2d30' d='M3 5.500h5v1.300H3zM3 8.800h6.500v1.300H3z'/>"##
    Steer "Steer in the 3D view."
        r##"<path fill='none' stroke='#e8c15a' stroke-width='1.700' d='M8 3a6.500 2.600 0 1 0 .01 0z' transform='translate(0 2.400)'/><path fill='#d0d0d0' d='M7.200 0h1.600v5H7.200zM7.200 11h1.600v5H7.200z'/><path fill='#e8c15a' d='M8 6.500a1.500 1.500 0 1 0 .01 0z'/>"##
    Snap "Snap to the grid."
        r##"<path fill='#e8685c' d='M2 1h4v7a2 2 0 0 0 4 0V1h4v7A6 6 0 0 1 2 8z'/><path fill='#d0d0d0' d='M2 1h4v3H2zM10 1h4v3h-4z'/>"##
    Grid "A grid; pictures."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M1.500 1.500h13v13h-13zM6 1.500v13M10.300 1.500v13M1.500 6h13M1.500 10.300h13'/>"##
    Drop "Drop to the ground."
        r##"<path fill='#4ea6ea' d='M6.500 1h3v6H13l-5 5-5-5h3.500z'/><path fill='#d0d0d0' d='M1 13h14v2H1z'/>"##
    Axes "The three axes."
        r##"<path fill='none' stroke='#7cc36e' stroke-width='2' d='M6 10V2'/><path fill='none' stroke='#e8685c' stroke-width='2' d='M6 10h8'/><path fill='none' stroke='#4ea6ea' stroke-width='2' d='M6 10l-4 4'/><path fill='#7cc36e' d='M3.500 4L6 0l2.500 4z'/><path fill='#e8685c' d='M12 7.500l4 2.500-4 2.500z'/>"##
    Measure "A tape: how far."
        r##"<path fill='#e8c15a' d='M1 10L10 1l5 5-9 9z'/><path fill='#2d2d30' d='M4.200 8.500l1.600 1.600-.8.8-1.600-1.600zM6.400 6.300l2.400 2.400-.8.8-2.400-2.400zM8.600 4.100l1.600 1.600-.8.8L7.800 4.900z'/>"##
    Mesh "Geometry, structure."
        r##"<path fill='#d0d0d0' d='M8 1l6.500 3.500v7L8 15l-6.500-3.500v-7z'/><path fill='#2d2d30' d='M8 2.500l4 2.200L8 6.800 4 4.700zM2.800 5.800l4.500 2.400v5L2.800 10.800zM13.200 5.800l-4.500 2.400v5l4.500-2.400z'/><path fill='#4ea6ea' d='M2.800 5.800l4.500 2.400v5L2.800 10.800z'/>"##
    Point "Points."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M2.500 13.500l5-11 6 9z'/><path fill='#4ea6ea' d='M5.500.5h4v4h-4z'/>"##
    Edge "Edges."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M2.500 13.500l5-11 6 9z'/><path fill='none' stroke='#4ea6ea' stroke-width='3' d='M2.500 13.500l5-11'/>"##
    Face "Faces."
        r##"<path fill='#4ea6ea' d='M2.500 13.500l5-11 6 9z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M2.500 13.500l5-11 6 9z'/>"##
    Extrude "Pull out."
        r##"<path fill='#d0d0d0' d='M1 9l5-2 5 2-5 2.200zM1 10l4.500 2v3L1 13z'/><path fill='#4ea6ea' d='M11 9.900L6.500 12v3l4.500-2zM12 8V4h-2l3-4 3 4h-2v4z'/>"##
    Inset "Inset."
        r##"<path fill='#d0d0d0' d='M1 1h14v14H1z'/><path fill='#2d2d30' d='M2.500 2.500h11v11h-11z'/><path fill='#4ea6ea' d='M5 5h6v6H5z'/>"##
    Bevel "Bevel."
        r##"<path fill='#d0d0d0' d='M1 15V7l6-6h8v3H8.300L4 8.300V15z'/><path fill='#4ea6ea' d='M9 9h6v6H9z'/>"##
    Knife "Cut."
        r##"<path fill='#d0d0d0' d='M1 11L11 1c2 0 3 1 3 3L7 11z'/><path fill='#d99a4e' d='M7 11l-3 4-3-1 1-3z'/>"##
    Loop "A cut all the way round."
        r##"<path fill='#d0d0d0' d='M8 1l6.500 3.500v7L8 15l-6.500-3.500v-7z'/><path fill='#2d2d30' d='M8 2.500l5 2.700v5.600l-5 2.700-5-2.700V5.200z'/><path fill='none' stroke='#e8c15a' stroke-width='2' d='M2 7.500L8 10.500l6-3'/>"##
    Bridge "Bridge two edges."
        r##"<path fill='#d0d0d0' d='M1 2h4v12H1zM11 2h4v12h-4z'/><path fill='#4ea6ea' d='M5 5h6v2H5zM5 9h6v2H5z'/>"##
    Weld "Join points."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.4' d='M2 2l5 5M14 2L9 7M8 9v6'/><path fill='#4ea6ea' d='M5.500 5.500h5v5h-5z'/>"##
    Mirror "Mirror."
        r##"<path fill='#d0d0d0' d='M1 13L6.500 3v10z'/><path fill='#4ea6ea' d='M15 13L9.500 3v10z'/><path fill='none' stroke='#d0d0d0' stroke-width='1' d='M8 1v14'/>"##
    Room "A room."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#2d2d30' d='M2.500 3.500h11v9h-11z'/><path fill='#4ea6ea' d='M9.500 7h2.500v5.500H9.500z'/>"##
    Teleporter "A teleporter."
        r##"<path fill='none' stroke='#4ea6ea' stroke-width='1.5' d='M8 1.500a4 6.500 0 1 1 0 13 4 6.500 0 1 1 0-13z'/><path fill='#d0d0d0' d='M1 7h8V4l4 4-4 4V9H1z'/>"##
    Door "A doorway."
        r##"<path fill='#d0d0d0' d='M3 1h10v14H3z'/><path fill='#2d2d30' d='M4.500 2.500h7V15h-7z'/><path fill='#4ea6ea' d='M9.500 8H11v2H9.500z'/>"##
    Raise "Raise the ground."
        r##"<path fill='#7cc36e' d='M0 14c4 0 5-7 8-7s4 7 8 7z'/><path fill='#d0d0d0' d='M8 0l3 3.500H9V6H7V3.500H5z'/>"##
    Dig "Dig."
        r##"<path fill='#7cc36e' d='M0 7h3c2 0 2 6 5 6s3-6 5-6h3v7H0z'/><path fill='#d0d0d0' d='M8 11L5 7.500h2V3h2v4.500h2z'/>"##
    Trench "A trench, a pit."
        r##"<path fill='#7cc36e' d='M0 5h5v7h6V5h5v10H0z'/><path fill='#d0d0d0' d='M8 10L5.500 7H7V1h2v6h1.500z'/>"##
    Cliff "A cliff."
        r##"<path fill='#7cc36e' d='M0 4h8l1 10H0z'/><path fill='#8a8a8f' d='M8 4l1.500 3-.7 2 1.700 5H9L8 9z'/><path fill='#7cc36e' d='M9 12h7v3H0v-1z'/><path fill='#d0d0d0' d='M13 1l3 3.500h-2V9h-2V4.500h-2z'/>"##
    Hole "A hole in the ground."
        r##"<path fill='#7cc36e' fill-rule='evenodd' d='M0 5h16v9H0zM8 6.500c-3.500 0-5.500 1.300-5.500 3s2 3 5.500 3 5.500-1.300 5.500-3-2-3-5.500-3z'/><path fill='#2d2d30' d='M8 6.500c-3.500 0-5.500 1.300-5.500 3s2 3 5.500 3 5.500-1.300 5.500-3-2-3-5.500-3z'/><path fill='#d0d0d0' d='M8 10.500L5.500 7.500H7V1h2v6.500h1.500z'/>"##
    Cave "A cave in a hillside."
        r##"<path fill='#7cc36e' d='M0 14L6 3l3 1 7 10z'/><path fill='#8a8a8f' d='M4 14V9.500C4 7 5.800 5.500 8 5.500S12 7 12 9.500V14z'/><path fill='#2d2d30' d='M5.500 14V10c0-1.800 1-3 2.500-3s2.500 1.200 2.500 3v4z'/>"##
    Borders "The edge of the ground, dragged out."
        r##"<path fill='#7cc36e' d='M0 3h9v10H0z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.200' stroke-dasharray='2 1.500' d='M9 1.500h6.300v13H9'/><path fill='#4ea6ea' d='M14 8l-3.500 3V9H5V7h5.500V5z'/>"##
    Smooth "Smooth."
        r##"<path fill='#7cc36e' d='M0 14V9c5-4 11-4 16 0v5z'/><path fill='#d0d0d0' d='M2 5c4-3 8-3 12 0l-1 1.300C10 4 6 4 3 6.300z'/>"##
    Flatten "Flatten."
        r##"<path fill='#7cc36e' d='M0 9h16v5H0z'/><path fill='#d0d0d0' d='M2 5h12v2H2zM7 0h2v3h2L8 5 5 3h2z'/>"##
    Ramp "A ramp."
        r##"<path fill='#7cc36e' d='M0 14L16 4v10z'/><path fill='#d0d0d0' d='M3 7l7-4.500V5l3.500-2.500L10 0'/>"##
    Noise "Roughen."
        r##"<path fill='#7cc36e' d='M0 14V9l2-3 2 3 2-5 3 5 2-4 2 4 3-3v8z'/>"##
    Erode "Wear down."
        r##"<path fill='#7cc36e' d='M0 14V5c4 0 4 6 7 6s3-7 9-7v10z'/><path fill='none' stroke='#4ea6ea' stroke-width='1.5' d='M9 1v4M12 0v3M6 2v5'/>"##
    Land "New land."
        r##"<path fill='#7cc36e' d='M0 14l4-6 2 2.500L10 4l6 10z'/><path fill='#e8b93c' d='M4 1l.8 1.900 2 .3-1.500 1.400.4 2L4 5.600l-1.700 1 .4-2L1.200 3.200l2-.3z'/>"##
    Clone "Copy from elsewhere."
        r##"<path fill='#d0d0d0' d='M6 1h4v5h3l1 4H2l1-4h3z'/><path fill='#4ea6ea' d='M2 12h12v3H2z'/>"##
    Slice "A slice."
        r##"<path fill='#d0d0d0' d='M1 9h14v5H1z'/><path fill='#4ea6ea' d='M3 2h12v4H3z'/><path fill='none' stroke='#e8c15a' stroke-width='1.4' d='M0 7.500h16'/>"##
    Join "Two areas joined."
        r##"<path fill='#8cc6ff' d='M1 2h4v12H1z'/><path fill='#f59632' d='M11 2h4v12h-4z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.6' stroke-dasharray='2 1' d='M5.500 8h5.500'/>"##
    Eyedrop "Pick up what is there."
        r##"<path fill='#d0d0d0' d='M10 3l1-1c1.500-1.500 4.500 1.500 3 3l-1 1 .7.7-1.500 1.500-5-5 1.500-1.500z'/><path fill='#4ea6ea' d='M7.500 5.500l3 3L4 15H1v-3z'/>"##
    Fill "Fill."
        r##"<path fill='#d0d0d0' d='M7 1l7 7-6 6-7-6z'/><path fill='#4ea6ea' d='M14 9c1 2 2 3 2 4a2 2 0 0 1-4 0c0-1 1-2 2-4z'/><path fill='#2d2d30' d='M7 3.500L3.500 7.500h8z'/>"##
    Eraser "Rub out."
        r##"<path fill='#d0d0d0' d='M9 2l5 5-4 4-5-5z'/><path fill='#e8685c' d='M4 7l5 5-2 2H4L1.500 11.500z'/>"##
    Marquee "A box selection."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.500' stroke-dasharray='3 2' d='M1.500 2.500h13v11h-13z'/>"##
    Lasso "A drawn selection."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.6' d='M8 2C4 2 1.500 4 1.500 6.500S4 11 8 11s6.500-2 6.500-4.500S12 2 8 2zM5 10.500c0 2-1 3.500-3 4'/>"##
    Layers "Layers."
        r##"<path fill='#d0d0d0' d='M8 1l7 3.500L8 8 1 4.500z'/><path fill='#4ea6ea' d='M1 8l2-1 5 2.500L13 7l2 1-7 3.500z'/><path fill='#d0d0d0' d='M1 11.500l2-1L8 13l5-2.500 2 1L8 15z'/>"##
    Star "A favourite."
        r##"<path fill='#e8c15a' d='M8 1l2 4.700 5 .4-3.800 3.300L12.400 15 8 12.200 3.600 15l1.200-5.600L1 6.100l5-.4z'/>"##
    Rock "Rocks."
        r##"<path fill='#d0d0d0' d='M1 13l2-7 5-4 5 3 2 8z'/><path fill='#2d2d30' d='M8 3.500L6 8l3 5h-1L4.500 8.500z'/>"##
    Squad "A squad."
        r##"<path fill='#b98ae0' d='M5 3a2.500 2.500 0 1 1-.1 0zM1 14c0-3 1.500-5 4-5s4 2 4 5zM11.500 4a2 2 0 1 1-.1 0zM10 9.500c3-1.500 5.500.500 5.500 4.500h-5c0-2 0-3-.5-4.500z'/>"##
    Skull "A skull; a kill."
        r##"<path fill='#e8c15a' d='M8 1c4 0 6 2.500 6 6 0 2-1 3-2 4v3H4v-3C3 10 2 9 2 7c0-3.500 2-6 6-6z'/><path fill='#2d2d30' d='M4.500 7h2.500v2.500H4.500zM9 7h2.500v2.500H9zM7.300 10h1.400v1.500H7.300z'/>"##
    Bot "A bot."
        r##"<path fill='#d0d0d0' d='M3 4h10v8H3zM7.300 1h1.400v3H7.300zM1 6h1.500v4H1zM13.500 6H15v4h-1.500zM5 13h6v2H5z'/><path fill='#4ea6ea' d='M5 6.500h2v2H5zM9 6.500h2v2H9z'/>"##
    Event "When this, do that."
        r##"<path fill='#e8c15a' d='M9 0L3 9h4l-1 7 7-10H8.500z'/>"##
    Rules "A game type."
        r##"<path fill='#d0d0d0' d='M2 1h12v14H2z'/><path fill='#2d2d30' d='M3.300 2.300h9.400v11.400H3.300z'/><path fill='#7cc36e' d='M4.500 4h2v2h-2zM4.500 7h2v2h-2z'/><path fill='#e8685c' d='M4.500 10h2v2h-2z'/><path fill='#d0d0d0' d='M7.500 4.500h4v1h-4zM7.500 7.500h4v1h-4zM7.500 10.500h4v1h-4z'/>"##
    Target "Go to it."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.5' d='M8 3a5 5 0 1 0 .1 0zM8 0v5M8 11v5M0 8h5M11 8h5'/><path fill='#e8685c' d='M7 7h2v2H7z'/>"##
    Fit "Fit in the view."
        r##"<path fill='#d0d0d0' d='M1 1h5v2H3v3H1zM10 1h5v5h-2V3h-3zM1 10h2v3h3v2H1zM13 10h2v5h-5v-2h3z'/>"##
    Group "A group."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M1.500 1.500h13v13h-13z'/><path fill='#4ea6ea' d='M4 4h5v5H4z'/><path fill='#d0d0d0' d='M7.500 7.500H12V12H7.500z'/>"##
    Repeat "Again, a loop."
        r##"<path fill='#d0d0d0' d='M3 9V4h7V1.500L14 5l-4 3.500V6H5v3z'/><path fill='#4ea6ea' d='M13 7v5H6v2.500L2 11l4-3.500V10h5V7z'/>"##
    Sun "The sun."
        r##"<path fill='#e8c15a' d='M8 4.500a3.500 3.500 0 1 0 .1 0zM7.200 0h1.600v3H7.200zM7.200 13h1.600v3H7.200zM0 7.200h3v1.600H0zM13 7.200h3v1.600h-3zM2 3.200L3.200 2l2 2L4 5.200zM10.800 12l1.200-1.200 2 2-1.200 1.200zM12.800 2L14 3.200l-2 2L10.800 4zM4 10.800L5.200 12l-2 2L2 12.800z'/>"##
    Moon "The moon."
        r##"<path fill='#d0d0d0' d='M10 1a7 7 0 1 0 5 10A6 6 0 0 1 10 1z'/>"##
    Spot "A cone of light."
        r##"<path fill='#e8c15a' d='M5 5L1 15h14L11 5z'/><path fill='#d0d0d0' d='M5 1h6v4H5z'/>"##
    Effect "An effect."
        r##"<path fill='#d99a4e' d='M8 0l1.800 5L15 3.500 11.500 8l3.500 4.500L9.800 11 8 16l-1.800-5L1 12.500 4.500 8 1 3.500 6.200 5z'/><path fill='#e8c15a' d='M8 5.500a2.500 2.500 0 1 0 .1 0z'/>"##
    Material "A material."
        r##"<circle cx='8' cy='8' r='7' fill='#8a8a8f'/><path fill='#d0d0d0' d='M8 1a7 7 0 0 0-7 7c0 2 1 4 2 5C3 8 7 4 13 3a7 7 0 0 0-5-2z'/><path fill='#4ea6ea' d='M5 4.500a2 2 0 1 0 .1 0z'/>"##
    Graph "Boxes joined by lines."
        r##"<path fill='#d0d0d0' d='M0 2h6v4H0zM0 10h6v4H0z'/><path fill='#4ea6ea' d='M10 6h6v4h-6z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.3' d='M6 4c3 0 2 4 4 4M6 12c3 0 2-4 4-4'/>"##
    Bone "Bones."
        r##"<path fill='#d0d0d0' d='M4 1.500a2 2 0 0 1 2 3l5 5a2 2 0 1 1 1 3 2 2 0 1 1-3-1l-5-5a2 2 0 1 1-1-3 2 2 0 0 1 1-2z'/>"##
    Creature "An animal, a flock."
        r##"<path fill='#d0d0d0' d='M3 5.500a1.700 2.200 0 1 0 .1 0zM6 1.500a1.700 2.300 0 1 0 .1 0zM10 1.500a1.700 2.300 0 1 0 .1 0zM13 5.500a1.700 2.200 0 1 0 .1 0z'/><path fill='#d99a4e' d='M8 8c2 0 2.500 1.800 3.700 3 1.500 1.600.5 3.700-1.500 3.500-1-.1-1.400-.4-2.200-.4s-1.200.3-2.200.4c-2 .2-3-1.900-1.500-3.500C5.500 9.800 6 8 8 8z'/>"##
    Weight "How far a bone pulls."
        r##"<path fill='#4ea6ea' d='M1 14h14V9z'/><path fill='#7cc36e' d='M1 14h9l0-3.200z'/><path fill='#e8685c' d='M12 14h3V9l-3 1z'/><path fill='#d0d0d0' d='M7 1h2v5h2L8 9 5 6h2z'/>"##
    Rag "A body that falls."
        r##"<path fill='#d0d0d0' d='M8 1a2 2 0 1 1-.1 0zM2 6h12v1.500H9.500V11l2.500 4h-2l-2-3.500L6 15H4l2.500-4V7.500H2z'/>"##
    Collide "A collision shape."
        r##"<path fill='#d0d0d0' d='M1 1h8v8H1z'/><path fill='#e8685c' d='M7 7h8v8H7z'/>"##
    Wave "A sound's wave."
        r##"<path fill='#d0d0d0' d='M0 7h1.500v2H0zM2.500 5H4v6H2.500zM5 2h1.500v12H5zM7.500 4H9v8H7.500zM12.500 5H14v6h-1.500zM15 7h1v2h-1z'/><path fill='#4ea6ea' d='M10 1h1.500v14H10z'/>"##
    FadeIn "From silence."
        r##"<path fill='#d0d0d0' d='M0 14L13 3v11z'/><path fill='#7cc36e' d='M14 1h2v14h-2z'/>"##
    FadeOut "To silence."
        r##"<path fill='#d0d0d0' d='M16 14L3 3v11z'/><path fill='#e8685c' d='M0 1h2v14H0z'/>"##
    FadeAcross "One turns into the other."
        r##"<path fill='#d0d0d0' d='M0 2l16 12H0z'/><path fill='#4ea6ea' d='M16 2L0 14h16z'/><path fill='#2d2d30' d='M8 8l8 6H0z'/>"##
    Mic "Record a voice."
        r##"<path fill='#d0d0d0' d='M8 1a2.500 2.500 0 0 1 2.500 2.500v4a2.500 2.500 0 0 1-5 0v-4A2.500 2.500 0 0 1 8 1zM3 7h1.500c0 5 7 5 7 0H13c0 3-1.500 5-4.200 5.400V15H7.200v-2.600C4.500 12 3 10 3 7z'/>"##
    Mouth "Lips."
        r##"<path fill='#e8685c' d='M0 8c3-5 6-4 8-3 2-1 5-2 8 3-3 6-13 6-16 0z'/><path fill='#2d2d30' d='M3 8c4-1 6-1 10 0-3 2.500-7 2.500-10 0z'/>"##
    Walk "Walk in the level."
        r##"<circle cx='8.5' cy='2.6' r='1.7' fill='#d0d0d0'/><path fill='none' stroke='#d0d0d0' stroke-width='1.5' stroke-linecap='round' stroke-linejoin='round' d='M8.300 5.500L7.500 9.500l2.500 2 .8 3.200M7.500 9.500L6.500 12l-2.200 2.600M8.300 5.700L5.200 7l-.6 2M8.500 6l2 2 2 .4'/>"##
    Computer "This computer."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.3' stroke-linejoin='round' d='M2.500 3h11v7.500h-11z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.5' d='M.8 12.500h14.400'/>"##
    Television "A television."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.3' stroke-linejoin='round' d='M1 2.500h14v9H1z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.3' d='M5 14h6'/>"##
    Phone "A phone, a tablet."
        r##"<path fill='none' stroke='#d0d0d0' stroke-width='1.3' stroke-linejoin='round' d='M4.500 1.500h7v13h-7z'/><path fill='none' stroke='#d0d0d0' stroke-width='1.2' d='M7 12.700h2'/>"##
    Headset "A headset."
        r##"<path fill='#d0d0d0' d='M1 4h14v8h-4.500L9 10H7l-1.500 2H1z'/><path fill='#4ea6ea' d='M3 6h3.500v3H3zM9.500 6H13v3H9.500z'/>"##
    Controller "A controller."
        r##"<path fill='#d0d0d0' d='M4 3h8c3 0 4 6 4 9 0 2-3 2-4 0l-1-2H5l-1 2c-1 2-4 2-4 0 0-3 1-9 4-9z'/><path fill='#2d2d30' d='M4 5h1.500v1.500H7V8H5.500v1.500H4V8H2.500V6.500H4z'/><path fill='#4ea6ea' d='M11 5a1.500 1.500 0 1 0 .1 0z'/>"##
    Wheel "A wheel."
        r##"<path fill='#d0d0d0' d='M8 1a7 7 0 1 0 .1 0z'/><path fill='#2d2d30' d='M8 4a4 4 0 1 0 .1 0z'/><path fill='#d0d0d0' d='M8 6a2 2 0 1 0 .1 0z'/>"##
    Profile "Time, performance."
        r##"<path fill='#d0d0d0' d='M1 1h1.500v12.500H15V15H1z'/><path fill='#4ea6ea' d='M4 8h2v5H4zM7 4h2v9H7z'/><path fill='#7cc36e' d='M10 6h2v7h-2zM13 2h2v11h-2z'/>"##
    Bytes "Bytes."
        r##"<path fill='#d0d0d0' d='M1 2h2v5H1zM5 2h3v5H5zM10 2h2v5h-2zM1 9h3v5H1zM6 9h2v5H6zM10 9h3v5h-3z'/><path fill='#2d2d30' d='M6 3.200h1v2.600H6zM2 10.200h1v2.600H2zM11 10.200h1v2.600h-1z'/>"##
    Playlist "A playlist."
        r##"<path fill='#d0d0d0' d='M1 2h9v2H1zM1 6h9v2H1zM1 10h6v2H1z'/><path fill='#7cc36e' d='M10 9l5 3-5 3z'/>"##
    Upload "Send up."
        r##"<path fill='#d0d0d0' d='M1 11h2v2h10v-2h2v4H1z'/><path fill='#4ea6ea' d='M8 1l4.500 5H10v5H6V6H3.500z'/>"##
    Download "Bring down."
        r##"<path fill='#d0d0d0' d='M1 11h2v2h10v-2h2v4H1z'/><path fill='#4ea6ea' d='M8 11L3.500 6H6V1h4v5h2.500z'/>"##
    Reference "A reference picture."
        r##"<path fill='#d0d0d0' d='M2 1h5l1 1 1-1h5v13H9l-1 1-1-1H2z'/><path fill='#2d2d30' d='M3.300 2.300h3.400v10.400H3.300zM9.300 2.300h3.400v10.400H9.300z'/><path fill='#4ea6ea' d='M4 4h2v1H4zM4 6h2v1H4zM10 4h2v1h-2z'/>"##
    Tiles "Tiles."
        r##"<path fill='#d0d0d0' d='M1 1h6v6H1zM9 1h6v6H9zM1 9h6v6H1zM9 9h6v6H9z'/>"##
    List "A list."
        r##"<path fill='#d0d0d0' d='M1 2h2v2H1zM5 2h10v2H5zM1 7h2v2H1zM5 7h10v2H5zM1 12h2v2H1zM5 12h10v2H5z'/>"##
    Clip "A clip."
        r##"<path fill='#d0d0d0' d='M0 3h16v10H0z'/><path fill='#2d2d30' d='M1 7.500h14v1H1z'/><path fill='#e8c15a' d='M4 5l2.500 3L4 11 1.500 8zM12 5l2.500 3-2.500 3-2.500-3z'/>"##
    Split "Split."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#2d2d30' d='M2.300 5h5v7.700h-5zM8.700 5h5v7.700h-5z'/>"##
    Record "Record."
        r##"<circle cx='8' cy='8' r='5' fill='#e8685c'/>"##
    Terminal "A shell."
        r##"<path fill='#d0d0d0' d='M1 2h14v12H1z'/><path fill='#2d2d30' d='M2.200 3.200h11.600v9.600H2.200z'/><path fill='#7cc36e' d='M3.500 5l3 2.500-3 2.500V8.500L5 7.500 3.500 6.500z'/><path fill='#d0d0d0' d='M7.500 10h4v1.300h-4z'/>"##
    Chat "A conversation."
        r##"<path fill='#d0d0d0' d='M1 2h14v9H8l-4 4v-4H1z'/><path fill='#4ea6ea' d='M3.500 4.500h9V6h-9zM3.500 7.500h6V9h-6z'/>"##
    Sort "Sort."
        r##"<path fill='#d0d0d0' d='M1 3h7v2H1zM1 7h5v2H1zM1 11h3v2H1z'/><path fill='#4ea6ea' d='M11 2h2v8h2.500L12 14l-3.500-4H11z'/>"##
    ToStart "To the start."
        r##"<path fill='#d0d0d0' d='M1 2h2.500v12H1zM14 2v12L4.500 8z'/>"##
    ToEnd "To the end."
        r##"<path fill='#d0d0d0' d='M12.500 2H15v12h-2.500zM2 2v12L11.500 8z'/>"##
    Grenade "A grenade."
        r##"<path fill='#d0d0d0' d='M5 1h6l3 5-1.5.8L10 3H9v2H5z'/><circle cx='3.5' cy='3' r='1.8' fill='none' stroke='#d0d0d0' stroke-width='1.2'/><path fill='#7cc36e' d='M5 5h4l3 3v4l-3 3H5l-3-3V8z'/><path fill='#2d2d30' d='M5 7h1v6H5zM8 7h1v6H8zM3 9h8v1H3z'/>"##
    ViewSide "You and the character side by side."
        r##"<path fill='#d9d2c4' d='M1 2h7v12H1z'/><path fill='#15181c' d='M8 2h7v12H8z'/><path fill='none' stroke='#d0d0d0' d='M.5 2.500h15v11H.5zM8 2v12'/><g fill='#2f86c9'><g transform='translate(4.4 9.5) scale(0.95)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g><g fill='#8fbf5a'><g transform='translate(11.6 9.5) scale(0.95)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g>"##
    ViewOver "The character over you."
        r##"<path fill='#d9d2c4' d='M1 2h14v12H1z'/><path fill='none' stroke='#d0d0d0' d='M.5 2.500h15v11H.5z'/><g fill='#2f86c9'><g transform='translate(6.4 9.5) scale(1.35)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g><g fill='#5f8f2c' fill-opacity='.85'><g transform='translate(9.4 9.5) scale(1.35)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g>"##
    ViewYou "You large, the character small."
        r##"<path fill='#d9d2c4' d='M1 2h14v12H1z'/><path fill='none' stroke='#d0d0d0' d='M.5 2.500h15v11H.5z'/><g fill='#2f86c9'><g transform='translate(5.4 9.5) scale(1.35)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g><path fill='#15181c' stroke='#d0d0d0' d='M9.500 8.500h6v5h-6z'/><g fill='#8fbf5a'><g transform='translate(12.5 11.6) scale(0.6)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g>"##
    ViewCharacter "The character large, you small."
        r##"<path fill='#15181c' d='M1 2h14v12H1z'/><path fill='none' stroke='#d0d0d0' d='M.5 2.500h15v11H.5z'/><g fill='#8fbf5a'><g transform='translate(5.4 9.5) scale(1.35)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g><path fill='#d9d2c4' stroke='#d0d0d0' d='M9.500 8.500h6v5h-6z'/><g fill='#2f86c9'><g transform='translate(12.5 11.6) scale(0.6)'><circle cx='0' cy='-3' r='1.7'/><path d='M-3 3V1.500C-3-.3-1.800-.9 0-.9S3-.3 3 1.500V3z'/></g></g>"##
    SparkIn "Guilty Spark, in his place in the status bar."
        r##"<path fill='#f0f0f0' fill-rule='evenodd' d='M3 1.800 5.100 2.900h5.800L13 1.800c1.600 1.800 2.200 4.200 1.800 6.700-.4 2.400-2.200 4.300-4.300 5L9.400 14.900H6.600L5.500 13.500c-2.100-.7-3.900-2.600-4.300-5C.8 6 1.400 3.600 3 1.800ZM8 4.700a3.400 3.400 0 1 0 0 6.800 3.400 3.400 0 0 0 0-6.800Z'/><circle cx='8' cy='8.100' r='1.700' fill='#f0f0f0'/>"##
    SparkOut "Guilty Spark's place, while he is out of it."
        r##"<path fill='none' stroke='#f0f0f0' stroke-width='1' stroke-linejoin='round' opacity='.75' d='M3.100 2.500 5 3.400h6l1.900-.9c1.300 1.600 1.700 3.700 1.400 5.900-.4 2.200-2 3.900-4 4.600l-1.100 1.400H6.800L5.700 13c-2-.7-3.600-2.400-4-4.600-.3-2.200.1-4.300 1.400-5.900Z'/>"##
    Tick "A step that is done."
        r##"<path fill='none' stroke='#7cc36e' stroke-width='2' d='M3 8.500l3.500 3.500L13 4.500'/>"##
    Fold "Folds open."
        r##"<path fill='none' stroke='#a0a0a0' stroke-width='1.400' d='M6 4l4 4-4 4'/>"##
    Unfolded "Is folded open."
        r##"<path fill='none' stroke='#a0a0a0' stroke-width='1.400' d='M4 6l4 4 4-4'/>"##
    Bound "Kept to one thing."
        r##"<path fill='#e8c15a' d='M3 7h10v7H3z'/><path fill='none' stroke='#e8c15a' stroke-width='1.600' d='M5 7V5a3 3 0 0 1 6 0v2'/>"##
    Halt "Stop what works."
        r##"<path fill='#e8685c' d='M4 4h8v8H4z'/>"##
    SendUp "Send what is written."
        r##"<path fill='none' stroke='#ffffff' stroke-width='1.800' d='M8 13V3.500M3.800 7.500L8 3.300l4.200 4.200'/>"##
    Onward "Goes there."
        r##"<path fill='none' stroke='#a0a0a0' stroke-width='1.400' d='M3 8h9M8.500 4.500L12 8l-3.500 3.500'/>"##
}
