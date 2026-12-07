//! The render record: what a frame of the immersive eye stream was
//! drawn from, carried in the frame's own access unit as a UUID SEI NAL
//! (docs/extensions/game/vr-head-look.md, "Frame identity"). The
//! headset reads it back per decoded picture and submits the picture
//! with the poses and fovs it was drawn with.
//!
//! One SEI NAL (type 6, payload type 5, `user_data_unregistered`) per
//! access unit, keyframes included, inserted ahead of the first slice
//! so it follows the parameter sets. The payload is [`UUID`] then a
//! fixed little-endian body ([`BODY_LEN`] bytes, layout on
//! [`encode_body`]); the NAL escapes with emulation prevention bytes
//! like any other. The reader is `ship/platform/quest/app/src/main/cpp/record.c`,
//! pinned to the same fixture bytes (`render_record_fixture.hex`).

/// The video codec an Annex-B access unit is in: what the NAL header
/// bytes mean. The immersive stream is HEVC (two-byte headers, the type
/// in bits 1 to 6 of the first); the preview page's is H.264 (one byte,
/// the type in its low five bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    /// The NAL type of the header whose first byte is `first`.
    pub fn nal_type(self, first: u8) -> u8 {
        match self {
            Codec::H264 => first & 0x1f,
            Codec::Hevc => (first >> 1) & 0x3f,
        }
    }

    /// The NAL header's length in bytes.
    pub fn header_len(self) -> usize {
        match self {
            Codec::H264 => 1,
            Codec::Hevc => 2,
        }
    }

    /// A slice of a picture: H.264 types 1 to 5, HEVC 0 to 9 (trail, TSA,
    /// STSA, RADL, RASL) and 16 to 21 (the IRAP pictures).
    pub fn is_slice(self, t: u8) -> bool {
        match self {
            Codec::H264 => (1..=5).contains(&t),
            Codec::Hevc => t <= 9 || (16..=21).contains(&t),
        }
    }

    /// The access-unit delimiter: H.264 9, HEVC 35.
    pub fn is_aud(self, t: u8) -> bool {
        t == match self {
            Codec::H264 => 9,
            Codec::Hevc => 35,
        }
    }

    /// A parameter set that heads a new unit when it follows a slice:
    /// H.264 SPS and PPS (7, 8), HEVC VPS, SPS and PPS (32 to 34).
    pub fn is_param_set(self, t: u8) -> bool {
        match self {
            Codec::H264 => t == 7 || t == 8,
            Codec::Hevc => (32..=34).contains(&t),
        }
    }

    /// An IDR slice (H.264 5; HEVC 16 to 21, the IRAP pictures).
    pub fn is_idr(self, t: u8) -> bool {
        match self {
            Codec::H264 => t == 5,
            Codec::Hevc => (16..=21).contains(&t),
        }
    }

    /// A random access point: an IDR slice or the sequence set that heads
    /// one (H.264 SPS 7, HEVC VPS 32 and SPS 33).
    pub fn is_key_nal(self, t: u8) -> bool {
        self.is_idr(t)
            || match self {
                Codec::H264 => t == 7,
                Codec::Hevc => t == 32 || t == 33,
            }
    }

    /// The SEI NAL: H.264 type 6, HEVC prefix SEI 39.
    pub fn is_sei(self, t: u8) -> bool {
        t == match self {
            Codec::H264 => 6,
            Codec::Hevc => 39,
        }
    }

    /// The SEI NAL's header bytes (HEVC: type 39, layer 0, temporal id 0).
    pub fn sei_header(self) -> &'static [u8] {
        match self {
            Codec::H264 => &[0x06],
            Codec::Hevc => &[0x4e, 0x01],
        }
    }
}

/// The SEI payload's 16-byte UUID: "h2recomp-render" and a version byte
/// ([`VERSION`]).
pub const UUID: [u8; 16] = *b"h2recomp-render\x05";

/// The body's version byte; a reader takes this version only.
pub const VERSION: u8 = 5;

/// The flags word's bit 0: the HUD is on its own layer in this frame, and
/// its pixels are the unit's second SEI ([`crate::head_eyes::hud_tiles`]).
/// The eyes then carry the reticle and tracked markers only.
pub const FLAG_HUD: u16 = 1;
/// The immersive world view is the interactive retail main menu.
pub const FLAG_MAIN_MENU: u16 = 1 << 1;

/// The fixed body's length in bytes.
pub const BODY_LEN: usize = 240;

/// A rigid pose in the LOCAL space: metres and a unit quaternion (x, y,
/// z, w).
///
/// Stub of lane 1's pose types, spelled here until they land; the wire
/// layout is what the headset parses.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub pos: [f32; 3],
    pub quat: [f32; 4],
}

/// One eye's pose and field of view, the four tangent angles in
/// radians as OpenXR names them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EyeView {
    pub pose: Pose,
    pub left: f32,
    pub right: f32,
    pub up: f32,
    pub down: f32,
}

/// The pose a frame was drawn from. Stub of lane 1's `ImmersivePose`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImmersivePose {
    pub pose_id: u64,
    /// Bumps on a recentre: a picture of another epoch is discarded.
    pub epoch: u32,
    /// The pose's XrTime, nanoseconds.
    pub time_ns: i64,
    pub head: Pose,
    pub eyes: [EyeView; 2],
}

/// How the frame was drawn: a floating screen (menus, loading,
/// cinematics) or the immersive eyes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Mode {
    #[default]
    Floating = 0,
    Immersive = 1,
}

/// An eye's rectangle in the encoded picture, pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// The centre insets of an inset frame (inset foveation,
/// docs/extensions/game/vr-head-look.md "Inset foveation"): each eye's
/// inset rectangle in the picture (sent one to one), the window it was
/// drawn through (OpenXR angles, radians: left, right, up, down; the same
/// pose as the eye's), and the band it blends into the eye over, a
/// fraction of its half-width in from its edge.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InsetRecord {
    pub rects: [Rect; 2],
    pub fovs: [[f32; 4]; 2],
    pub feather: f32,
}

/// One frame's render record.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RenderRecord {
    pub frame_id: u64,
    pub mode: Mode,
    pub pose: ImmersivePose,
    pub rects: [Rect; 2],
    /// [`FLAG_HUD`]: the HUD is on the layer.
    pub hud: bool,
    /// [`FLAG_MAIN_MENU`]: menu UI over the tracked stereo view.
    pub main_menu: bool,
    /// The foveation the picture was squeezed with: the headset un-warps
    /// each eye's rect with it ([`gfx::foveation`]; `NONE` is a plain
    /// picture).
    pub foveation: gfx::foveation::Foveation,
    /// The insets laid over each eye's centre; `None` for a frame of the
    /// eyes alone.
    pub inset: Option<InsetRecord>,
}

fn put_pose(out: &mut Vec<u8>, pose: &Pose) {
    for v in pose.pos.iter().chain(pose.quat.iter()) {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

/// The record's fixed body, little-endian:
///
/// | offset | field |
/// |---|---|
/// | 0 | version u8 (5), mode u8 (0 floating, 1 immersive), flags u16 (bit 0: HUD layer, bit 1: immersive main menu) |
/// | 4 | epoch u32 |
/// | 8 | frame id u64 |
/// | 16 | pose id u64 |
/// | 24 | time ns i64 |
/// | 32 | head pose: pos 3 x f32, quat 4 x f32 (28) |
/// | 60 | per eye, left then right: pose 7 x f32, fov left right up down 4 x f32 (44 each) |
/// | 148 | per eye rect: x y w h, 4 x u16 (8 each) |
/// | 164 | foveation: scale x, scale y, centre, edge ratio, 4 x f32 ([`gfx::foveation::Foveation`]) |
/// | 180 | HUD layer quad: field of view across (degrees) and distance ahead of the head (metres), 2 x f32 (`hud.layer_fov_deg`, `hud.layer_distance_m` of [`vr_tuning`]); the encoder reads the tuning in force |
/// | 188 | per eye inset rect: x y w h, 4 x u16 (8 each); all zero: no inset ([`InsetRecord`]) |
/// | 204 | per eye inset fov: left right up down, 4 x f32 (16 each) |
/// | 236 | inset feather f32 |
pub fn encode_body(record: &RenderRecord) -> Vec<u8> {
    let mut out = Vec::with_capacity(BODY_LEN);
    out.push(VERSION);
    out.push(record.mode as u8);
    let flags = (u16::from(record.hud) * FLAG_HUD)
        | (u16::from(record.main_menu) * FLAG_MAIN_MENU);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&record.pose.epoch.to_le_bytes());
    out.extend_from_slice(&record.frame_id.to_le_bytes());
    out.extend_from_slice(&record.pose.pose_id.to_le_bytes());
    out.extend_from_slice(&record.pose.time_ns.to_le_bytes());
    put_pose(&mut out, &record.pose.head);
    for eye in &record.pose.eyes {
        put_pose(&mut out, &eye.pose);
        for v in [eye.left, eye.right, eye.up, eye.down] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    for rect in &record.rects {
        for v in [rect.x, rect.y, rect.w, rect.h] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    let f = &record.foveation;
    for v in [f.scale[0], f.scale[1], f.centre, f.edge_ratio] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let hud = vr_tuning::get().hud;
    for v in [hud.layer_fov_deg, hud.layer_distance_m] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let inset = record.inset.unwrap_or_default();
    for rect in &inset.rects {
        for v in [rect.x, rect.y, rect.w, rect.h] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    for v in inset.fovs.iter().flatten().chain([&inset.feather]) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    debug_assert_eq!(out.len(), BODY_LEN);
    out
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_at(N);
        self.0 = rest;
        head.try_into().expect("split at N")
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take())
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn pose(&mut self) -> Pose {
        Pose {
            pos: [self.f32(), self.f32(), self.f32()],
            quat: [self.f32(), self.f32(), self.f32(), self.f32()],
        }
    }
}

/// The record in a [`encode_body`] body; `None` for another version, a
/// wrong length or an unknown mode.
pub fn decode_body(body: &[u8]) -> Option<RenderRecord> {
    if body.len() != BODY_LEN || body[0] != VERSION {
        return None;
    }
    let flags = u16::from_le_bytes([body[2], body[3]]);
    let mode = match body[1] {
        0 => Mode::Floating,
        1 => Mode::Immersive,
        _ => return None,
    };
    let mut r = Reader(&body[4..]);
    let epoch = u32::from_le_bytes(r.take());
    let frame_id = u64::from_le_bytes(r.take());
    let pose_id = u64::from_le_bytes(r.take());
    let time_ns = i64::from_le_bytes(r.take());
    let head = r.pose();
    let mut eyes = [EyeView::default(); 2];
    for eye in &mut eyes {
        eye.pose = r.pose();
        eye.left = r.f32();
        eye.right = r.f32();
        eye.up = r.f32();
        eye.down = r.f32();
    }
    let mut rects = [Rect::default(); 2];
    for rect in &mut rects {
        *rect = Rect {
            x: r.u16(),
            y: r.u16(),
            w: r.u16(),
            h: r.u16(),
        };
    }
    let foveation = gfx::foveation::Foveation { scale: [r.f32(), r.f32()], centre: r.f32(), edge_ratio: r.f32() };
    let _hud_quad = [r.f32(), r.f32()];
    let mut inset = InsetRecord::default();
    for rect in &mut inset.rects {
        *rect = Rect { x: r.u16(), y: r.u16(), w: r.u16(), h: r.u16() };
    }
    for fov in &mut inset.fovs {
        *fov = [r.f32(), r.f32(), r.f32(), r.f32()];
    }
    inset.feather = r.f32();
    let inset = (inset.rects[0].w > 0).then_some(inset);
    Some(RenderRecord {
        frame_id,
        mode,
        pose: ImmersivePose {
            pose_id,
            epoch,
            time_ns,
            head,
            eyes,
        },
        rects,
        hud: flags & FLAG_HUD != 0,
        main_menu: flags & FLAG_MAIN_MENU != 0,
        foveation,
        inset,
    })
}

/// The record as one SEI NAL behind a long start code: the codec's SEI header
/// (H.264 0x06, HEVC 0x4e 0x01),
/// payload type 5, payload size, [`UUID`], the body, the RBSP stop bit,
/// with emulation prevention applied after the header.
pub fn encode_sei(record: &RenderRecord, codec: Codec) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(BODY_LEN + 24);
    rbsp.push(5);
    let mut left = UUID.len() + BODY_LEN;
    while left >= 255 {
        rbsp.push(255);
        left -= 255;
    }
    rbsp.push(left as u8);
    rbsp.extend_from_slice(&UUID);
    rbsp.extend_from_slice(&encode_body(record));
    rbsp.push(0x80);
    let mut out = vec![0, 0, 0, 1];
    out.extend_from_slice(codec.sei_header());
    let mut zeros = 0;
    for b in rbsp {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    out
}

/// The NALs of an Annex-B access unit: `(start of the start code, start
/// of the NAL header, end)`, the start code of either length.
pub fn nals(au: &[u8]) -> Vec<(usize, usize, usize)> {
    let mut marks = Vec::new();
    let mut at = 0;
    while at + 3 <= au.len() {
        if au[at] == 0 && au[at + 1] == 0 && au[at + 2] == 1 {
            let begin = if at > 0 && au[at - 1] == 0 { at - 1 } else { at };
            marks.push((begin, at + 3));
            at += 3;
        } else {
            at += 1;
        }
    }
    let mut out = Vec::new();
    for (i, &(begin, header)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(au.len(), |next| next.0);
        out.push((begin, header, end));
    }
    out
}

/// The access unit with the record's SEI NAL inserted ahead of its
/// first slice (a slice NAL), so the parameter sets of a key
/// unit stay ahead of it. A unit with no slice gets it at the end.
pub fn insert_sei(au: &[u8], record: &RenderRecord, codec: Codec) -> Vec<u8> {
    let at = nals(au)
        .into_iter()
        .find(|&(_, header, end)| header < end && codec.is_slice(codec.nal_type(au[header])))
        .map_or(au.len(), |(begin, _, _)| begin);
    let sei = encode_sei(record, codec);
    let mut out = Vec::with_capacity(au.len() + sei.len());
    out.extend_from_slice(&au[..at]);
    out.extend_from_slice(&sei);
    out.extend_from_slice(&au[at..]);
    out
}

/// The record in an access unit's SEI NAL, the first one carrying
/// [`UUID`]; `None` when the unit has none (or it is malformed).
pub fn parse_sei(au: &[u8], codec: Codec) -> Option<RenderRecord> {
    for (_, header, end) in nals(au) {
        if header + codec.header_len() > end || !codec.is_sei(codec.nal_type(au[header])) {
            continue;
        }
        // Remove emulation prevention.
        let mut rbsp = Vec::with_capacity(end - header);
        let mut zeros = 0;
        for &b in &au[header + codec.header_len()..end] {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            rbsp.push(b);
        }
        let mut at = 0;
        while at + 2 <= rbsp.len() {
            let kind = rbsp[at];
            at += 1;
            let mut size = 0usize;
            while *rbsp.get(at)? == 255 {
                size += 255;
                at += 1;
            }
            size += *rbsp.get(at)? as usize;
            at += 1;
            let payload = rbsp.get(at..at + size)?;
            if kind == 5
                && payload.len() == UUID.len() + BODY_LEN
                && payload[..15] == UUID[..15]
                && payload[15] == VERSION
            {
                return decode_body(&payload[16..]);
            }
            at += size;
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn sample() -> RenderRecord {
        let pose = |a: f32| Pose {
            pos: [a, a + 0.5, -a],
            quat: [0.0, 0.0, 0.0, 1.0],
        };
        RenderRecord {
            frame_id: 0x0102_0304_0506,
            mode: Mode::Immersive,
            pose: ImmersivePose {
                pose_id: 77,
                epoch: 3,
                time_ns: 1_234_567_890_123,
                head: pose(1.0),
                eyes: [
                    EyeView { pose: pose(2.0), left: -0.9, right: 0.8, up: 0.85, down: -0.95 },
                    EyeView { pose: pose(3.0), left: -0.8, right: 0.9, up: 0.85, down: -0.95 },
                ],
            },
            rects: [
                Rect { x: 0, y: 0, w: 1920, h: 1920 },
                Rect { x: 1920, y: 0, w: 1920, h: 1920 },
            ],
            hud: true,
            main_menu: false,
            foveation: gfx::foveation::Foveation { scale: [1.4, 1.39], centre: 0.4, edge_ratio: 4.0 },
            inset: Some(InsetRecord {
                rects: [Rect { x: 3840, y: 0, w: 752, h: 752 }, Rect { x: 3840, y: 752, w: 752, h: 752 }],
                fovs: [[-0.35, 0.35, 0.34, -0.36], [-0.33, 0.35, 0.34, -0.36]],
                feather: 0.15,
            }),
        }
    }

    /// A unit as the sidecar writes it in `codec`: the delimiter, the
    /// parameter sets of a key unit, then a short-start-code slice (an
    /// IDR when `key`).
    pub fn unit(codec: Codec, key: bool) -> Vec<u8> {
        let (aud, sets, slice): (&[u8], &[&[u8]], &[u8]) = match (codec, key) {
            (Codec::H264, true) => (&[9, 0xf0], &[&[7, 0x64], &[8, 0xee]], &[0x65]),
            (Codec::H264, false) => (&[9, 0xf0], &[], &[0x41]),
            (Codec::Hevc, true) => (&[0x46, 1], &[&[0x40, 1], &[0x42, 1], &[0x44, 1]], &[0x26, 1]),
            (Codec::Hevc, false) => (&[0x46, 1], &[], &[0x02, 1]),
        };
        let mut au = vec![0, 0, 0, 1];
        au.extend_from_slice(aud);
        for set in sets {
            au.extend_from_slice(&[0, 0, 0, 1]);
            au.extend_from_slice(set);
        }
        au.extend_from_slice(&[0, 0, 1]);
        au.extend_from_slice(slice);
        au.extend_from_slice(&[0x88, 1, 2, 3]);
        au
    }

    /// The NAL types of a unit's NALs, by `codec`.
    pub fn kinds(au: &[u8], codec: Codec) -> Vec<u8> {
        nals(au).iter().map(|&(_, h, _)| codec.nal_type(au[h])).collect()
    }

    #[test]
    fn the_record_round_trips_through_its_sei() {
        let record = sample();
        for codec in [Codec::H264, Codec::Hevc] {
            assert_eq!(parse_sei(&encode_sei(&record, codec), codec), Some(record));
            // A default record is mostly zeros: every run of them is escaped,
            // so no start code forms inside the NAL.
            let zero = encode_sei(&RenderRecord::default(), codec);
            assert!(!zero[4 + codec.header_len()..].windows(3).any(|w| w == [0, 0, 0] || w == [0, 0, 1]));
            assert_eq!(parse_sei(&zero, codec), Some(RenderRecord::default()));
        }
        // The HEVC NAL header is the prefix SEI's two bytes.
        assert_eq!(encode_sei(&record, Codec::Hevc)[4..6], [0x4e, 0x01]);
        assert_eq!(encode_sei(&record, Codec::H264)[4], 0x06);
    }

    #[test]
    fn the_sei_goes_ahead_of_the_slice_and_behind_the_parameter_sets() {
        let record = sample();
        for (codec, sets) in [(Codec::H264, true), (Codec::H264, false), (Codec::Hevc, true), (Codec::Hevc, false)] {
            let au = unit(codec, sets);
            let out = insert_sei(&au, &record, codec);
            assert_eq!(parse_sei(&out, codec), Some(record), "{codec:?} key {sets}");
            let want: &[u8] = match (codec, sets) {
                (Codec::H264, true) => &[9, 7, 8, 6, 5],
                (Codec::H264, false) => &[9, 6, 1],
                (Codec::Hevc, true) => &[35, 32, 33, 34, 39, 19],
                (Codec::Hevc, false) => &[35, 39, 1],
            };
            assert_eq!(kinds(&out, codec), want, "{codec:?}");
            // Take the SEI back out and the original unit is left.
            let sei = encode_sei(&record, codec);
            let at = out.windows(sei.len()).position(|w| w == sei).unwrap();
            let mut back = out.clone();
            back.drain(at..at + sei.len());
            assert_eq!(back, au);
        }
    }

    /// The foveation rides at body offset 164, four f32s, and comes back
    /// exactly, so the headset un-warps with the frame's own parameters.
    #[test]
    fn the_foveation_round_trips_through_the_sei() {
        let render = gfx::foveation::render_extent([2064, 2142]);
        for foveation in [gfx::foveation::Foveation::between(render, [2064, 2142]), gfx::foveation::Foveation::NONE] {
            let record = RenderRecord { foveation, ..sample() };
            let body = encode_body(&record);
            let f32_at = |at: usize| f32::from_le_bytes(body[at..at + 4].try_into().unwrap());
            assert_eq!(
                [f32_at(164), f32_at(168), f32_at(172), f32_at(176)],
                [foveation.scale[0], foveation.scale[1], foveation.centre, foveation.edge_ratio]
            );
            let back = parse_sei(&encode_sei(&record, Codec::Hevc), Codec::Hevc).expect("parses");
            assert_eq!(back.foveation, foveation);
            assert_eq!(back.foveation.axes(), foveation.axes());
        }
    }

    /// The insets ride at body offset 188: two rects, two fovs, the
    /// feather; a record with none writes zeros and reads back `None`.
    #[test]
    fn the_inset_round_trips_through_the_sei() {
        let record = sample();
        let body = encode_body(&record);
        let u16_at = |at: usize| u16::from_le_bytes(body[at..at + 2].try_into().unwrap());
        let f32_at = |at: usize| f32::from_le_bytes(body[at..at + 4].try_into().unwrap());
        assert_eq!([u16_at(188), u16_at(190), u16_at(192), u16_at(194)], [3840, 0, 752, 752]);
        assert_eq!([u16_at(196), u16_at(198)], [3840, 752]);
        assert_eq!([f32_at(204), f32_at(220), f32_at(236)], [-0.35, -0.33, 0.15]);
        let back = parse_sei(&encode_sei(&record, Codec::Hevc), Codec::Hevc).expect("parses");
        assert_eq!(back.inset, record.inset);
        let plain = RenderRecord { inset: None, ..record };
        assert!(encode_body(&plain)[188..].iter().all(|&b| b == 0));
        assert_eq!(parse_sei(&encode_sei(&plain, Codec::Hevc), Codec::Hevc).unwrap().inset, None);
    }

    #[test]
    fn the_hud_flag_is_bit_zero_of_the_flags_word() {
        let mut record = sample();
        let body = encode_body(&record);
        assert_eq!(body[0], 5);
        assert_eq!(body[2..4], [1, 0]);
        record.hud = false;
        assert_eq!(encode_body(&record)[2..4], [0, 0]);
        let mut old = encode_body(&sample());
        old[0] = 2;
        assert_eq!(decode_body(&old), None, "another version is not read");
        let mut sei = encode_sei(&sample(), Codec::Hevc);
        assert_eq!(sei[6..10], [5, 255, 1, 0x68], "payload type 5, then its size (255 + 1) and the UUID");
        sei[9 + 15] = 2; // another UUID version
        assert_eq!(parse_sei(&sei, Codec::Hevc), None);
    }

    #[test]
    fn the_main_menu_flag_is_bit_one_of_the_flags_word() {
        let record = RenderRecord { main_menu: true, hud: false, ..sample() };
        assert_eq!(encode_body(&record)[2..4], [2, 0]);
        for codec in [Codec::H264, Codec::Hevc] {
            assert_eq!(parse_sei(&encode_sei(&record, codec), codec), Some(record));
        }
    }

    #[test]
    fn a_unit_with_no_record_or_a_wrong_one_parses_to_none() {
        assert_eq!(parse_sei(&unit(Codec::Hevc, true), Codec::Hevc), None);
        // An H.264 SEI is not an HEVC one: the header means another type.
        assert_eq!(parse_sei(&encode_sei(&sample(), Codec::H264), Codec::Hevc), None);
        let mut sei = encode_sei(&sample(), Codec::Hevc);
        sei[9] ^= 0xff; // inside the UUID
        assert_eq!(parse_sei(&sei, Codec::Hevc), None);
        let mut body = encode_body(&sample());
        body[0] = 6;
        assert_eq!(decode_body(&body), None);
        assert_eq!(decode_body(&body[..10]), None);
    }

    /// The bytes `ship/platform/quest/app/src/main/cpp/record_test.c` parses: the
    /// sample's SEI NAL. `PRINT_FIXTURE=1` prints it to regenerate.
    const FIXTURE: &str = include_str!("render_record_fixture.hex");

    #[test]
    fn the_quest_fixture_is_this_encoder() {
        let hex: String = encode_sei(&sample(), Codec::Hevc).iter().map(|b| format!("{b:02x}")).collect();
        if std::env::var_os("PRINT_FIXTURE").is_some() {
            println!("FIXTURE:{hex}");
        }
        assert_eq!(FIXTURE.trim(), hex);
    }
}
