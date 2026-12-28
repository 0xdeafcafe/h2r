//! The shared paint boundary uses the built RGB as the role key, like
//! live look. Tokens with different jobs and the same original colour
//! need separate keys. Images and authored swatches use value_ink instead.
use super::illustration_ink;

type Colour = [f32; 4];

fn key([r, g, b, _]: Colour) -> u32 {
    let [r, g, b] = [r, g, b].map(|v| (v * 255.0).round() as u8);
    u32::from_be_bytes([0, r, g, b])
}

macro_rules! palette {
    ($($dark:literal => $day:literal, $on:literal, $minimum:literal;)+) => {
        fn resolve(value: u32) -> Option<u32> {
            match value {
                $($dark => Some($day),)+
                _ => None,
            }
        }

        #[cfg(all(test, feature = "native"))]
        const ROLES: &[(u32, u32, u32, f64)] = &[$(($dark, $day, $on, $minimum),)+];
    }
}

// Dark -> light, adjacent swatch (dark key), minimum contrast.
// A zero denotes a surface or decorative detail. Its words and controls
// carry the contrast requirement. Photo surrounds keep their own ink.
palette! {
    0x2d2d30 => 0xefeff2, 0xf1f1f1, 0.0; // Window, bars
    0x252526 => 0xf8f8fa, 0xf1f1f1, 0.0; // Pane, card
    0x1e1e1e => 0xffffff, 0xf1f1f1, 0.0; // Document
    0x1b1b1c => 0xfdfdfe, 0xf1f1f1, 0.0; // Popup, well
    0x333337 => 0xffffff, 0xf1f1f1, 0.0; // Field
    0x3f3f46 => 0xc9cad1, 0x252526, 0.0; // Decorative rule
    0x3f3f45 => 0xcddff1, 0xf1f1f1, 0.0; // Inactive selection
    0x555558 => 0x747681, 0x2d2d30, 3.0; // Button outline
    0x434346 => 0x787984, 0x252526, 3.0; // Field outline
    0x6a6a70 => 0x50515a, 0x2d2d30, 3.0; // Hover outline
    0x4a4a52 => 0xd8dae1, 0xf1f1f1, 0.0; // Button hover
    0x007acc => 0x007acc, 0xffffff, 4.5; // Accent
    0x1c97ea => 0x005da8, 0xffffff, 4.5; // Primary hover
    0x0061a3 => 0x00558f, 0xffffff, 4.5; // Primary press
    0x55aaff => 0x005596, 0x2d2d30, 4.5; // Link and focus
    0x2a76c9 => 0x006cba, 0xffffff, 4.5; // Picked row
    0x307dd1 => 0x0063ae, 0xffffff, 4.5; // Picked hover
    0x2266b4 => 0x005491, 0xffffff, 4.5; // Picked press
    0xe6f1fd => 0xffffff, 0x2a76c9, 4.5; // Picked note
    0xf1f1f1 => 0x101014, 0x2d2d30, 7.0; // Text
    0xd0d0d0 => 0x303038, 0x2d2d30, 7.0; // Label and icon
    0xa0a0a0 => 0x535660, 0x2d2d30, 4.5; // Secondary text
    0x7a7a7a => 0x62636b, 0x2d2d30, 4.5; // Disabled
    0xe8c15a => 0x795300, 0x2d2d30, 4.5; // Warning, keyframe
    0x7cc36e => 0x206329, 0x2d2d30, 4.5; // Success, place
    0xe8685c => 0xa32920, 0x2d2d30, 4.5; // Error
    0x4ea6ea => 0x005995, 0x2d2d30, 4.5; // Information
    0x1f4a6b => 0xc9e5fa, 0xf1f1f1, 0.0; // Value wash
    0xb98ae0 => 0x693394, 0x2d2d30, 4.5; // Violet, direction
    0x37373b => 0xfafafc, 0xa0a0a0, 4.5; // Title
    0x323236 => 0xf5f5f8, 0xf1f1f1, 0.0; // Menu
    0x2f2f33 => 0xf1f1f4, 0xf1f1f1, 0.0; // Toolbar
    0x46464d => 0xfafafc, 0xf1f1f1, 0.0; // Button top
    0x3d3d44 => 0xe6e6ec, 0xf1f1f1, 0.0; // Button base
    0x3e3e43 => 0xececf1, 0xf1f1f1, 0.0; // Section top
    0x38383c => 0xe1e1e8, 0xf1f1f1, 0.0; // Section foot
    0x3a3a3e => 0xe7e7ed, 0xf1f1f1, 0.0; // Card head
    0x3a3a3f => 0xececf1, 0xf1f1f1, 0.0; // Node head
    0x3a3a40 => 0xececf1, 0xf1f1f1, 0.0; // Quick action
    0x46464a => 0xbbbdc6, 0x2d2d30, 0.0; // Tool divider
    0x46464c => 0x777985, 0x1e1e1e, 3.0; // Node edge
    0x4a4a4f => 0xccccd3, 0x252526, 0.0; // Section seam
    0x77777c => 0x777881, 0x252526, 3.0; // Marker
    0x8a8a8f => 0x767681, 0x252526, 3.0; // Checkbox
    0x5f5f64 => 0x7a7b84, 0x2d2d30, 3.0; // Grip
    0xf0f0f0 => 0x33333a, 0x2d2d30, 3.0; // Disclosure
    0x0a80d0 => 0x0076c6, 0xffffff, 4.5; // Ready top
    0x0074c4 => 0x006fbc, 0xffffff, 4.5; // Ready, tab and button foot
    0x1488d8 => 0x0078c9, 0xffffff, 4.5; // Active pane and tab
    0x1a8ad8 => 0x0077c7, 0xffffff, 4.5; // Default action
    0xd45b08 => 0xb84a00, 0xffffff, 4.5; // Play top
    0xc45000 => 0xaa4200, 0xffffff, 4.5; // Play foot
    0x74297f => 0x74297f, 0xffffff, 4.5; // Empty top
    0x66206f => 0x66206f, 0xffffff, 4.5; // Empty foot
    0x1b6fae => 0x0068ad, 0xffffff, 4.5; // Checked
    0x3f93cf => 0x005694, 0x252526, 3.0; // Tick edge
    0x2a95e0 => 0x005694, 0x252526, 3.0; // Primary edge
    0xa5382e => 0xa5382e, 0xffffff, 4.5; // Danger
    0xc9584c => 0x93251b, 0x252526, 3.0; // Danger edge
    0x303033 => 0xdedee5, 0x252526, 0.0; // Layer seam
    0x313134 => 0xdcdce1, 0x252526, 0.0; // Item seam
    0x2e2e31 => 0xe3e3e8, 0x252526, 0.0; // Column seam
    0x2b2b2e => 0xe4e4e9, 0x252526, 0.0; // Cell seam
    0x2b2b2f => 0xf2f2f6, 0xf1f1f1, 0.0; // Nested list
    0x303035 => 0xe9e9ee, 0xf1f1f1, 0.0; // Open branch
    0x202023 => 0xf5f5f8, 0xf1f1f1, 0.0; // Tree depth two
    0x1b1b1e => 0xf0f0f4, 0xf1f1f1, 0.0; // Deeper branches
    0x37373d => 0xe1e1ea, 0xf1f1f1, 0.0; // Tree hover
    0x55555c => 0x898b99, 0x252526, 0.0; // Tree guide
    0xf0b43c => 0x8c5a00, 0x252526, 0.0; // Relationship
    0x4a4a50 => 0x747681, 0x2d2d30, 3.0; // Dialog outline
    0x35353a => 0xfafafc, 0xf1f1f1, 0.0; // Dialog title
    0x252527 => 0xe6e6ec, 0xf1f1f1, 0.0; // Dialog foot
    0x1e1e20 => 0xffffff, 0xf1f1f1, 0.0; // Dialog list
    0x0e639c => 0x005e9f, 0xffffff, 4.5; // Dialog pick
    0xb4b4b8 => 0x50535c, 0x2d2d30, 4.5; // Dialog label
    0xc25548 => 0xa32920, 0x3f3f46, 3.0; // Destructive outline
    0xffb4a8 => 0x841c16, 0x3f3f46, 4.5; // Destructive action
    0x92929a => 0x535660, 0x1e1e1e, 4.5; // Editor line numbers
    0x333333 => 0xc9cad1, 0x1e1e1e, 0.0; // Hex header rule
    0x3c4652 => 0x3c4652, 0x141416, 0.0; // Headset panel
    0x28292d => 0x28292d, 0x141416, 0.0; // Headset background
    0x03152d => 0x03152d, 0x141416, 0.0; // Game menu preview
    0x71332f => 0xffe9e6, 0xf1f1f1, 0.0; // Full meter
    0x74612d => 0xfff2d2, 0xf1f1f1, 0.0; // Warning meter
    0xff9d8f => 0x962119, 0x2d2d30, 4.5; // Dialog error
    0xe9c15a => 0xe9c15a, 0x141416, 4.5; // Stage guide
    0x56aaff => 0x56aaff, 0x141416, 4.5; // Stage link
    0x1f1f21 => 0xf8f8fa, 0xf1f1f1, 0.0; // Pose thumbnail
    0x67a7d3 => 0x145b8b, 0x1f1f21, 3.0; // Pose bones
    0xc5e2f4 => 0x102e49, 0x1f1f21, 3.0; // Pose joints
    0x1c1c1e => 0xccccd3, 0x252526, 0.0; // Dialog seam
    0x1f3b57 => 0xd9ecfc, 0xf1f1f1, 0.0; // Picked card
    0x39393c => 0xc2c4cd, 0x1e1e1e, 0.0; // Diagram grid
    0x77777e => 0x606570, 0x1e1e1e, 3.0; // Graph wire
    0x242426 => 0xf8f8fa, 0xf1f1f1, 0.0; // Node
    0x141416 => 0x141416, 0xffffff, 0.0; // World surround
    0x0a0a0a => 0x0a0a0a, 0xffffff, 0.0; // Model stage
    0x151518 => 0xe2e5eb, 0xf1f1f1, 0.0; // Form hover
    0x255280 => 0xcddff1, 0xf1f1f1, 0.0; // Picked list
    0x5b8fc0 => 0x266596, 0x252526, 3.0; // Blue glyph
    0x8ae28a => 0x22772b, 0x252526, 3.0; // Play glyph
    0xc98f45 => 0x855118, 0x252526, 3.0; // Folder outline
    0xefc27f => 0xd7a158, 0x252526, 0.0; // Folder face
    0x8fb6d9 => 0x225d88, 0x1e1e1e, 3.0; // Number wire
    0xd99a4e => 0x854900, 0x1e1e1e, 3.0; // Colour wire
    0x73d1d1 => 0x006763, 0x1e1e1e, 3.0; // Wave
    0xf5a34d => 0x884700, 0x1e1e1e, 3.0; // Curve
    0xb399f2 => 0x62398d, 0x1e1e1e, 4.5; // Timeline violet
    0xc678dd => 0x733593, 0x252526, 4.5; // Keyword
    0xe5c07b => 0x744900, 0x252526, 4.5; // Event
    0x61afef => 0x004fa0, 0x252526, 4.5; // Function
    0x56b6c2 => 0x005f69, 0x252526, 4.5; // API
    0xe0a06e => 0x8b360f, 0x252526, 4.5; // Type
    0xd19a66 => 0x804400, 0x252526, 4.5; // Number
    0x98c379 => 0x285d0e, 0x252526, 4.5; // String
    0xabb2bf => 0x384355, 0x252526, 4.5; // Operator
    0xf0828c => 0x9a223e, 0x252526, 4.5; // Label in code
    0x82c8b4 => 0x00604d, 0x252526, 4.5; // Capability
    0x264f78 => 0xbddffc, 0xf1f1f1, 0.0; // Search match
    0x1c3448 => 0xdceffc, 0xf1f1f1, 0.0; // Soft accent
    0x28372b => 0xe0f2e3, 0x7cc36e, 0.0; // Success wash
    0x3e3323 => 0xfff2d2, 0xe8c15a, 0.0; // Warning wash
    0x422a28 => 0xffe9e6, 0xe8685c, 0.0; // Error wash
    0x283442 => 0xe1efff, 0x4ea6ea, 0.0; // Information wash
    0x1e323f => 0xe3f4fc, 0x55aaff, 0.0; // Activity wash
    0x28282c => 0xefeff2, 0xf1f1f1, 0.0; // Glass base (75% / 94%)
    0x3c3c42 => 0xffffff, 0xf1f1f1, 0.0; // Glass top (78% / 96%)
    0x080808 => 0x080808, 0x1e1e1e, 0.0; // Shadow (reduce opacity)
    0xffffff => 0xffffff, 0x007acc, 4.5; // Ink on blue
    0x131315 => 0xe2e5eb, 0xf1f1f1, 0.0; // List hover
    0x111113 => 0xd5dae2, 0xf1f1f1, 0.0; // List press
    0x171719 => 0xe0e4ea, 0xf1f1f1, 0.0; // Bar hover
    0x18181b => 0xd9dee6, 0xf1f1f1, 0.0; // Bar press
    0x161619 => 0xd8dce4, 0xf1f1f1, 0.0; // Pane press
    0x101012 => 0xe3e6ec, 0xf1f1f1, 0.0; // Popup hover, press
    0x0e0e10 => 0xd4d8df, 0xf1f1f1, 0.0; // Popup press
    0x222223 => 0xf5f6f9, 0xf1f1f1, 0.0; // Canvas stripe
    0x272728 => 0xf0f1f5, 0xf1f1f1, 0.0; // Pane stripe
    0x333334 => 0xe1e4eb, 0xf1f1f1, 0.0; // Popup hover
    0x444449 => 0xcbd4e2, 0xf1f1f1, 0.0; // Menu hover
    0x3e3e40 => 0xd6dae2, 0xf1f1f1, 0.0; // Toolbar hover
    0x47474d => 0xd4d7df, 0xf1f1f1, 0.0; // Section hover
    0x424248 => 0xffffff, 0xf1f1f1, 0.0; // Tooltip top
    0x2c2c30 => 0xf8f8fa, 0xf1f1f1, 0.0; // Tooltip base
    0xc4c4c4 => 0x363641, 0x2c2c30, 4.5; // Tooltip label
    0x5a5a60 => 0x72767e, 0x2d2d30, 3.0; // Tooltip edge
    0x55555a => 0x72767e, 0x2d2d30, 3.0; // Ruler tick and modal edge
    0x2a2a2d => 0xd1d3da, 0x252526, 0.0; // Track divider
    0x68217a => 0x68217a, 0xffffff, 4.5; // Empty sample
    0xff5a4d => 0xad251f, 0x252526, 3.0; // Close glyph
    0xffd9a0 => 0x754000, 0x252526, 3.0; // Sheet marker
    0x686868 => 0x767885, 0x333337, 3.0; // Scrollbar
    0x9e9e9e => 0x5a5b66, 0x333337, 3.0; // Scrollbar hover
    0xefebef => 0x363742, 0x333337, 3.0; // Scrollbar held
    0x59a8de => 0xb3e1ff, 0x007acc, 0.0; // Grip on blue
    0x52b0f0 => 0x005191, 0xffffff, 4.5; // Tool over blue
    0x202022 => 0xf2f2f6, 0xf1f1f1, 0.0; // Subtrack
    0x3f7fb5 => 0x236595, 0x1e1e1e, 3.0; // Form rail blue
    0x5c9a50 => 0x397030, 0x1e1e1e, 3.0; // Form rail green
    0xb98a3a => 0x83580c, 0x1e1e1e, 3.0; // Form rail gold
    0x8a6fc0 => 0x674398, 0x1e1e1e, 3.0; // Form rail violet
    0xa05d3a => 0x813f1c, 0xffffff, 4.5; // Particle clip
    0x2e7a6b => 0x115a50, 0xffffff, 4.5; // Sound clip
    0xa0853a => 0x734f00, 0xffffff, 4.5; // Light clip
    0x3e6b9a => 0x225686, 0xffffff, 4.5; // Picture clip
    0x6b5c9a => 0x524483, 0xffffff, 4.5; // Object clip
    0x845137 => 0x723b1d, 0xffffff, 4.5; // Event clip
    0x4a7a46 => 0x295826, 0xffffff, 4.5; // Person clip
    0x6b6b73 => 0x464650, 0xffffff, 4.5; // Title clip
    0xcb5503 => 0xb14400, 0xffffff, 4.5; // Playing
    0x6e2475 => 0x6e2475, 0xffffff, 4.5; // Nothing open
    0x5a3410 => 0xffe6cc, 0xf1f1f1, 0.0; // Active play tool
    0xcf4136 => 0xbb3025, 0xffffff, 4.5; // Danger hover
    0xa82f26 => 0xa02921, 0xffffff, 4.5; // Danger press
    0x73b8b8 => 0x115e5e, 0x252526, 4.5; // Record
    0x9e8cdb => 0x644198, 0x252526, 4.5; // Read back
    0xf24d4d => 0xa32626, 0x252526, 4.5; // Live
    0x5c8fdb => 0x164f95, 0x1b1b1c, 4.5; // Bytes number
    0x9e73d9 => 0x66339a, 0x1b1b1c, 4.5; // Bytes choice
    0x59b885 => 0x246131, 0x1b1b1c, 4.5; // Bytes text
    0xe6944d => 0x804000, 0x1b1b1c, 4.5; // Bytes reference
    0xd96679 => 0x992039, 0x1b1b1c, 4.5; // Bytes pointer
    0x7ab3bd => 0x135560, 0x1b1b1c, 4.5; // Bytes payload
    0x8c8c8c => 0x555661, 0x1b1b1c, 4.5; // Bytes padding
    0xbfb859 => 0x665a12, 0x1b1b1c, 4.5; // Bytes unknown
    0x82d0c7 => 0x005e51, 0x2d2d30, 4.5; // Ribbon teal
    0xc3adeb => 0x643d88, 0x2d2d30, 4.5; // Ribbon violet
    0xe4bf99 => 0x764217, 0x2d2d30, 4.5; // Ribbon tan
    0x5c9ef2 => 0x154f94, 0x2d2d30, 3.0; // Level glyph
    0x73c7f2 => 0x18577a, 0x2d2d30, 3.0; // Package glyph
    0xb3b3bd => 0x41414d, 0x2d2d30, 3.0; // Tag glyph
    0xf29e4d => 0x834900, 0x2d2d30, 3.0; // Model glyph
    0xd973cc => 0x872c79, 0x2d2d30, 3.0; // HUD glyph
    0x59cc8c => 0x1b5b39, 0x2d2d30, 3.0; // Bitmap glyph
    0xf2cc59 => 0x765200, 0x2d2d30, 3.0; // Sound glyph
    0xbf8cf2 => 0x693999, 0x2d2d30, 3.0; // Animation glyph
    0xf27366 => 0xa52c22, 0x2d2d30, 3.0; // Film glyph
    0x8cd9d9 => 0x005859, 0x2d2d30, 3.0; // Cyan glyph
    0x99bf66 => 0x405a15, 0x2d2d30, 3.0; // Olive glyph
    0xe6e680 => 0x635900, 0x2d2d30, 3.0; // Rules glyph
    0x8c99f2 => 0x354499, 0x2d2d30, 3.0; // Indigo glyph
    0xf2598c => 0x9a1846, 0x2d2d30, 3.0; // Rose glyph
    0xccb373 => 0x6a5018, 0x2d2d30, 3.0; // Sand glyph
    0xf2b88c => 0x803e12, 0x2d2d30, 3.0; // Peach glyph
    0xa6ccf2 => 0x235483, 0x2d2d30, 3.0; // Sky glyph
    0x6a6a6e => 0x676975, 0x2d2d30, 3.0; // Arrow
    0x7fb3dd => 0x346797, 0x2d2d30, 3.0; // Folded map blue
    0x8a6a45 => 0x734f30, 0x2d2d30, 3.0; // Terrain
    0x8b8470 => 0x514b3c, 0x2d2d30, 3.0; // Building shade
    0x8fc7a0 => 0x38734b, 0x2d2d30, 3.0; // Folded map green
    0x96642a => 0x65441c, 0x2d2d30, 3.0; // Package side
    0x9ccdf2 => 0x3676a5, 0x2d2d30, 3.0; // Second person
    0xa8d6f7 => 0xa8d6f7, 0x4ea6ea, 3.0; // Drop highlight
    0xd8d2c0 => 0x817760, 0x2d2d30, 3.0; // Building face
    0xd9cf9a => 0x806c28, 0x2d2d30, 3.0; // Folded map gold
    0xe8b93c => 0x866400, 0x2d2d30, 3.0; // Star
    0xfff3c8 => 0xfff3c8, 0xe8c15a, 3.0; // Diamond highlight
    0x1a1a1c => 0x1a1a1c, 0xffffff, 3.0; // Thumbnail surround
    0x1d1d1d => 0x1d1d1d, 0xffffff, 4.5; // Key cap text
    0x787a82 => 0x787a82, 0xffffff, 3.0; // Device plate top
    0x4f5055 => 0x4f5055, 0xffffff, 3.0; // Device plate foot
    0x05070c => 0x05070c, 0xffffff, 3.0; // Splash surround
    0xc8d2dc => 0xc8d2dc, 0x05070c, 4.5; // Splash caption
    0xdfe5ea => 0xdfe5ea, 0x05070c, 4.5; // Splash step
    0x8d98a3 => 0x8d98a3, 0x05070c, 4.5; // Splash version
}

/// Only the editor's tag and placement glyphs use these shades.
/// The same source colours also identify teams in the viewport.
pub(super) fn type_ink(built: Colour) -> Colour {
    if !super::is_light() { return built; }
    let day = match key(built) {
        0xe69f00 => 0x824900,
        0x56b4e9 => 0x165281,
        0x009e73 => 0x00654b,
        0xf0e442 => 0x765200,
        0x0072b2 => 0x005596,
        0xd55e00 => 0x923500,
        0xcc79a7 => 0x863a65,
        0xdbdbdb => 0x464650,
        _ => return built,
    };
    illustration_ink(day)
}

pub(super) fn light(built: Colour) -> Colour {
    use crate::ui::kit::tokens as t;
    // White is also image modulation and the selected ink. Only change
    // translucent UI washes that have their own distinct alpha.
    if built == t::GLASS_EDGE { return super::black(0.35); }
    if built == super::SCRIPT_MARK { return super::black(0.09); }
    if built == super::SCRIPT_LINE { return super::black(0.04); }
    if built == t::OVER_ANY { return super::black(0.10); }
    if built == t::SHADE { return super::black(0.14); }
    let Some(day) = resolve(key(built)) else { return built };
    let [r, g, b, _] = illustration_ink(day);
    let alpha = if built == t::GLASS { 0.94 } else if built == t::GLASS_TOP { 0.96 } else { built[3] };
    [r, g, b, alpha]
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::theme as t;

    #[test]
    fn light_text_and_actions_stand_apart_from_disabled_words() {
        use crate::ui::kit::tokens as kit;
        use super::super::tests::contrast;
        let _shot = t::photograph(t::Theme::Light);
        let [text, label, quiet, off, link] =
            [kit::TEXT, kit::LABEL, kit::DIM, kit::DISABLED, kit::LINK].map(t::look_colour);
        for ground in [kit::DOCUMENT, kit::PANE, kit::WINDOW, kit::FIELD, kit::POPUP, kit::BAND] {
            let on = t::look_colour(ground);
            assert!(contrast(text, on) >= 7.0 && contrast(label, on) >= 7.0);
            assert!(contrast(quiet, on) >= 4.5 && contrast(link, on) >= 4.5);
            assert!(contrast(quiet, on) > contrast(off, on));
            assert!(contrast(link, on) > contrast(off, on));
        }
        assert_eq!([text, label, quiet, off, link].map(key), [0x101014, 0x303038, 0x535660, 0x62636b, 0x005596]);
    }

    #[test]
    fn type_glyphs_stand_out_on_chrome() {
        use scenario_edit::marker_view::game_markers::look;
        let _shot = t::photograph(t::Theme::Light);
        for [r, g, b] in look::set::ALL.into_iter().chain([look::SCENERY]) {
            let paint = type_ink([r, g, b, 1.0]);
            assert!(super::super::tests::contrast(paint, light(t::CHROME)) >= 3.0);
        }
    }

    #[test]
    fn every_role_has_light_paint_and_contrast() {
        for &(dark, day, on, minimum) in ROLES {
            let paint = light(illustration_ink(dark));
            assert_eq!(key(paint), day, "role #{dark:06x}");
            assert!(resolve(on).is_some(), "unregistered ground #{on:06x}");
            let ratio = super::super::tests::contrast(paint, light(illustration_ink(on)));
            assert!(ratio >= minimum, "#{day:06x} on role #{on:06x}: {ratio:.2} < {minimum}");
        }
        use crate::ui::kit::tokens as kit;
        #[cfg(debug_assertions)]
        for token in crate::ui::kit::look_values::TOKENS {
            if let crate::ui::kit::look_values::Value::Colour(c) = token.built {
                assert!(resolve(key(c)).is_some(), "unregistered {}", token.name);
            }
        }
        let kit_roles = [
            kit::GRIP, kit::GRIP_FOCUSED, kit::ON_ACCENT_HOVER, kit::SELECTED_CARD,
            kit::SELECTED_IDLE, kit::ROW_LIT, kit::ROW_HOVER, kit::PICKED, kit::VALUE, kit::LIMIT_FULL, kit::LIMIT_WARN,
            kit::LINE_NUMBER, kit::BYTE_OFFSET, kit::ZERO_BYTE, kit::HEX_RULE, kit::PROMPT_MENU,
            kit::HEADSET_EDGE, kit::HEADSET_CENTRE, kit::HEADSET_GROUND, kit::JOB_FACE,
            kit::LIST, kit::BAND_EDGE, kit::TRACK_SUB, kit::KEYFRAME,
            kit::wire::COLOUR, kit::wire::NUMBER, kit::wire::DIRECTION, kit::wire::PLACE,
            kit::ink::PARTICLE, kit::ink::SOUND, kit::ink::LIGHT, kit::ink::PICTURE,
            kit::ink::THING, kit::ink::EVENT, kit::ink::PERSON, kit::ink::TITLE,
            kit::GRIP_INK, kit::TICK_EDGE, kit::NODE_EDGE, kit::TITLE_TOP, kit::TIP_BASE,
            kit::TIP_TOP, kit::TIP_EDGE, kit::MODAL_EDGE, kit::THUMB, kit::ON_LIGHT,
            kit::HOVER_EDGE, kit::SECTION_HOVER, kit::CELL_LINE, kit::RULE_COLOUR,
            kit::TIP_LABEL, kit::SHEET_RULE, kit::SHEET_NONE, kit::SHEET_CLOSE, kit::SHEET_MARK,
            kit::ROW_LINE, kit::PLAYING, kit::NOTHING_OPEN, kit::PLAY_ON, kit::TICK_FILL,
            kit::TICK_LINE, kit::PRIMARY_LINE, kit::DANGER_LINE, kit::GLASS, kit::GLASS_TOP,
            kit::TOOLTIP_LINE, kit::DIALOG_LINE, kit::DIALOG_HEAD, kit::DIALOG_FOOT, kit::DIALOG_RULE,
            kit::DIALOG_WELL, kit::DIALOG_PICK, kit::DIALOG_LABEL, kit::DIALOG_DANGER, kit::DIALOG_LOSS,
            kit::DIALOG_ERROR, kit::STAGE_GOLD, kit::STAGE_LINK, kit::POSE_BG, kit::POSE_BONE, kit::POSE_JOINT,
            kit::SPACE, kit::SPLASH_LABEL, kit::SPLASH_TEXT, kit::SPLASH_DIM,
            t::STAGE_RECORD, t::STAGE_READBACK, t::BYTES_NUMBER, t::BYTES_CHOICE,
            t::BYTES_TEXT, t::BYTES_REFERENCE, t::BYTES_POINTER, t::BYTES_PAYLOAD,
            t::BYTES_PAD, t::BYTES_UNKNOWN,
        ];
        for colour in kit_roles.into_iter().chain(kit::TOP).chain(kit::RAILS).chain(kit::PLATE)
            .chain(kit::STATUS_READY).chain(kit::STATUS_PLAY).chain(kit::STATUS_NONE)
            .chain(kit::BUTTON_GRADIENT).chain(kit::PRIMARY_GRADIENT)
        {
            assert!(resolve(key(colour)).is_some(), "missing kit role #{:06x}", key(colour));
        }
        for choice in [t::Theme::Dark, t::Theme::Light] {
            let _shot = t::photograph(choice);
            for (_, colour) in t::style_colours() {
                if colour[3] == 1.0 {
                    assert!(resolve(key(colour)).is_some(), "missing ImGui role #{:06x}", key(colour));
                }
            }
        }
        // Light glass over a black picture is the worst case for dark type.
        // Over black, linear blending scales relative luminance by alpha.
        let lum = |c| (super::super::tests::contrast(c, t::black(1.0)) - 1.0) * 0.05;
        for glass in [light(kit::GLASS), light(kit::GLASS_TOP)] {
            let ground = lum(glass) * f64::from(glass[3]);
            for ink in [kit::TEXT, kit::LABEL, kit::DIM] {
                assert!((ground + 0.05) / (lum(light(ink)) + 0.05) >= 4.5);
            }
        }
        for surface in [t::Surface::Canvas, t::Surface::Sidebar, t::Surface::Chrome, t::Surface::Overlay, t::Surface::Card] {
            for paint in [light as fn(Colour) -> Colour, std::convert::identity::<Colour>] {
                let brightness = |c| lum(paint(c));
                assert!(brightness(surface.hover()) < brightness(surface.fill()));
            }
            for c in [surface.fill(), surface.stripe(), surface.hover(), surface.press()] {
                assert!(resolve(key(c)).is_some());
                for ink in [t::TEXT, t::DIM, t::ACCENT_BRIGHT, t::ERROR, t::OK, t::WARN, t::INFO] {
                    assert!(super::super::tests::contrast(light(ink), light(c)) >= 4.5, "{ink:?} on {c:?}");
                }
            }
        }
    }
}

/// Resolve solid paint in the SVG source, before anti-aliasing. A white
/// detail inside a coloured shape becomes a blue cut-out on selection.
pub(crate) fn icon_art(svg: &str, reverse: bool) -> String {
    recolour_icon(svg, |dark| {
        if reverse && super::is_light() {
            match dark {
                0x2d2d30 | 0x3f3f46 | 0x1b1b1c | 0xffffff => 0x005191,
                _ => 0xffffff,
            }
        } else {
            key(super::look_colour(illustration_ink(dark)))
        }
    })
}

pub(crate) fn command_icon_art(svg: &str) -> String {
    let grey = key(super::look_colour(illustration_ink(0xd0d0d0)));
    let cutout = key(super::look_colour(super::CHROME));
    // The arrow, tick or cross on a disc is cut out of it, or all that shows is the disc.
    let disc = svg.contains("d='M8 1a7 7");
    recolour_icon(svg, |dark| match dark {
        0x2d2d30 | 0x3f3f46 | 0x1b1b1c | 0x252526 | 0x1e1e1e => cutout,
        0xffffff if disc => cutout,
        _ => grey,
    })
}

fn recolour_icon(svg: &str, colour: impl Fn(u32) -> u32) -> String {
    let mut parts = svg.split('#');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let Some(dark) = part.get(..6).and_then(|hex| u32::from_str_radix(hex, 16).ok()) else {
            out.push('#');
            out.push_str(part);
            continue;
        };
        let face = colour(dark);
        out.push_str(&format!("#{face:06x}"));
        out.push_str(&part[6..]);
    }
    out
}
