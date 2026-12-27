//! Session advertisements: public discovery data, never the exchange key.
use crate::Xuid;
pub use content::MapId;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::Ipv4Addr};
mod browser;
pub use browser::{BrowserFilters, BrowserKind, BrowserMetadata, CampaignTitle, MapCategory};

pub const CREATED: &str = "SessionCreated";
pub const UPDATED: &str = "SessionUpdated";
pub const DELETED: &str = "SessionDeleted";
pub const EXPIRED: &str = "SessionExpired";
pub const JOINED: &str = "PlayerJoined";
/// Display name of a leased session whose host is a machine.
pub const DEDICATED_JOIN_HOST: &str = "Dedicated Server";
pub const LEFT: &str = "PlayerLeft";
pub fn stream(id: &str) -> String {
    format!("session-{id}")
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum AttributeValue {
    /// Written as a JSON number up to 2^53 and as a decimal string above:
    /// signed events go through canonical JSON (RFC 8785), whose numbers are
    /// doubles, and Halo 2 sets several attributes to `u64::MAX`.
    Integer(#[serde(with = "safe_u64")] u64),
    String(String),
    Blob(Vec<u8>),
    Null,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slots {
    pub public_filled: u32,
    pub public_open: u32,
    pub private_filled: u32,
    pub private_open: u32,
}
impl Slots {
    pub fn capacity(self) -> u64 {
        [
            self.public_filled,
            self.public_open,
            self.private_filled,
            self.private_open,
        ]
        .into_iter()
        .map(u64::from)
        .sum()
    }

    pub fn validate(self) -> bool {
        self.capacity() <= 16
    }
}
/// Who may find a session in `GET /v1/sessions` (and so in the game's
/// custom games browser). Joining by id (invites, `GET /v1/sessions/{id}`)
/// is unaffected: the id is the capability. Absent means `public`, which is
/// how every session before this field behaved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Listed to everyone.
    #[default]
    Public,
    /// Listed only to the host's friends (and the host).
    Friends,
    /// Never listed; reached through invitations only.
    Invite,
}
impl Visibility {
    pub fn is_public(&self) -> bool {
        *self == Visibility::Public
    }
    /// Whether the session appears in lists at all (for someone).
    pub fn is_listed(self) -> bool {
        self != Visibility::Invite
    }
    /// Whether a list read by `viewer` (None: anonymous) shows a session
    /// hosted by `host`; `friends` answers "are these two friends".
    pub fn shows_to(
        self,
        host: Xuid,
        viewer: Option<Xuid>,
        friends: impl Fn(Xuid, Xuid) -> bool,
    ) -> bool {
        if viewer == Some(host) {
            return true;
        }
        match self {
            Visibility::Public => true,
            Visibility::Friends => viewer.is_some_and(|v| friends(host, v)),
            Visibility::Invite => false,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Friends => "friends",
            Visibility::Invite => "invite",
        }
    }
}
/// Whether an IPv4 address is reachable only inside one network: private
/// (RFC 1918), loopback, link-local or carrier-grade NAT shared space. A
/// session whose declared address is one of these cannot aim strangers'
/// discovery probes at someone else's internet host.
pub fn is_local_ipv4(a: Ipv4Addr) -> bool {
    let [x, y, ..] = a.octets();
    a.is_private() || a.is_loopback() || a.is_link_local() || (x == 100 && (64..128).contains(&y))
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub addr: Ipv4Addr,
    pub port: u16,
    pub source: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSession {
    /// Optional declared address; None asks the server for observed client IPv4.
    pub addr: Option<Ipv4Addr>,
    pub port: u16,
    pub host_address: Vec<u8>,
    pub slots: Slots,
    pub attributes: BTreeMap<u32, AttributeValue>,
    #[serde(default = "custom")]
    pub flags: String,
    #[serde(default)]
    pub hopper_id: Option<u32>,
    #[serde(default)]
    pub map: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    /// Who finds this session in lists; omitted on the wire when public, so
    /// older servers and logs read the same bytes.
    #[serde(default, skip_serializing_if = "Visibility::is_public")]
    pub visibility: Visibility,
    /// Exactly which map (docs/formats/content/maps.md §5): the base plus layers the host
    /// has loaded, beside `map`, its name. None for a host that does not
    /// say (every one before this field); omitted on the wire then, so
    /// older servers and logs read the same bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<MapId>,
    /// The skulls the host has on for its next game (docs/extensions/game/skulls.md "In
    /// multiplayer"): engine indices, ascending, only
    /// [`crate::skulls::MULTIPLAYER`] ones. Guests read it to apply the
    /// same set at game start. Left out when none, and by every host before
    /// this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skulls: Option<Vec<u8>>,
    /// A co-op campaign session's level and difficulty; only with
    /// `flags: "coop"`. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<Campaign>,
    /// The round trip in milliseconds between the host and its farthest
    /// guest, as the host last measured it (docs/live/coop/live-coop.md, "Ping").
    /// Left out until there is a guest and a measurement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ping_ms: Option<u16>,
    /// The game variant's h2recomp options for the game the host starts
    /// next (docs/extensions/game/game-options.md section 3): the record's extension
    /// block and the key of the variant it belongs to. Guests write it into
    /// their own copy when their variant has the same key. Left out by a
    /// host that sends none (System Link, every build before this field).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_ext: Option<VariantExt>,
    /// The SHA-256 of the rules IR blob the host's next game runs, 64
    /// lowercase hex digits (docs/formats/rules/rules-engine.md, "Carrying a
    /// script"). Guests fetch the blob by this hash. Left out by a host
    /// that sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// The Firefight match the host's next game plays (docs/game/
    /// firefight.md, "Live"): the wave set, its player teams, the
    /// difficulty and the kit version, so every machine plays the same
    /// one. Left out by a host whose next game is not Firefight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firefight: Option<Firefight>,
    /// Optional facts for custom game discovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserMetadata>,
}
/// The digits of a rules IR hash ([`NewSession::rules`]): a SHA-256.
pub const RULES_HASH_LEN: usize = 64;
/// Whether `s` is a rules IR hash: 64 lowercase hex digits.
pub fn valid_rules_hash(s: &str) -> bool {
    s.len() == RULES_HASH_LEN
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
/// The bytes of a variant's extension block ([`VariantExt::block`]).
pub const VARIANT_EXT_LEN: usize = 0x24;
/// A game variant's extension block on a session ([`NewSession::variant_ext`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantExt {
    /// The record's bytes `+0x10c..+0x12f`, lowercase hex; all zero for a
    /// variant without extras. The server checks the form, not the
    /// contents: the game checks its magic and CRC.
    pub block: String,
    /// Which variant: 16 lowercase hex digits the host and its guests
    /// compute alike from the record the game sends.
    pub key: String,
}
impl VariantExt {
    pub fn validate(&self) -> Result<(), String> {
        let hex = |s: &str, n: usize| {
            s.len() == n
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        if !hex(&self.block, 2 * VARIANT_EXT_LEN) || !hex(&self.key, 16) {
            return Err("variant_ext is a 72-digit block and a 16-digit key, lowercase hex".into());
        }
        Ok(())
    }
    /// The block's bytes, if it is well formed.
    pub fn bytes(&self) -> Option<[u8; VARIANT_EXT_LEN]> {
        self.validate().ok()?;
        let mut out = [0u8; VARIANT_EXT_LEN];
        for (i, o) in out.iter_mut().enumerate() {
            *o = u8::from_str_radix(&self.block[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(out)
    }
    /// From the block's bytes and the variant's key.
    pub fn new(block: &[u8; VARIANT_EXT_LEN], key: u64) -> Self {
        Self {
            block: crate::sign::hex(block),
            key: format!("{key:016x}"),
        }
    }
}
/// The most bytes a Firefight wave set's name has ([`Firefight::set`]), as
/// the `firefight` crate's validator bounds a definition's name.
pub const FIREFIGHT_SET_MAX: usize = 128;
/// The Firefight match a host's next game plays ([`NewSession::firefight`]).
/// A guest checks it against its own copy: the definition's hash names the
/// exact wave set (with the host's teams and starting lives), the kit
/// version the map the host built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Firefight {
    /// The wave set's name (`firefight::Def::name`), e.g. `Crossfire`.
    pub set: String,
    /// The SHA-256 of the definition the host plays (`firefight::Def::id`),
    /// 64 lowercase hex digits.
    pub id: String,
    /// Player teams: 1, or 2 ([`crate::firefight::MAX_TEAMS`]).
    pub teams: u8,
    /// 0 easy, 1 normal, 2 heroic, 3 legendary ([`DIFFICULTIES`]).
    pub difficulty: u8,
    /// The Firefight kit's version (`firefight_kit::KIT_VERSION`) the
    /// host's map carries; at least 1.
    pub kit: u32,
}
impl Firefight {
    pub fn validate(&self) -> Result<(), String> {
        let set_ok = !self.set.trim().is_empty()
            && self.set.len() <= FIREFIGHT_SET_MAX
            && !self.set.chars().any(char::is_control);
        if !set_ok {
            return Err(format!(
                "firefight set is a name of 1 to {FIREFIGHT_SET_MAX} bytes"
            ));
        }
        if !valid_rules_hash(&self.id) {
            return Err("firefight id is a 64-digit SHA-256, lowercase hex".into());
        }
        if !(1..=crate::firefight::MAX_TEAMS).contains(&self.teams) {
            return Err(format!(
                "firefight teams is 1 to {}",
                crate::firefight::MAX_TEAMS
            ));
        }
        if usize::from(self.difficulty) >= DIFFICULTIES.len() {
            return Err("firefight difficulty is 0 to 3".into());
        }
        if self.kit == 0 {
            return Err("firefight kit is a version from 1".into());
        }
        Ok(())
    }
    pub fn difficulty_name(&self) -> &'static str {
        DIFFICULTIES[usize::from(self.difficulty).min(DIFFICULTIES.len() - 1)]
    }
}
/// The highest round trip a session reports; anything slower is this.
pub const PING_MAX_MS: u16 = 9_999;
fn custom() -> String {
    "custom".into()
}
/// The session flag of a co-op campaign session (docs/live/coop/live-coop.md,
/// "Co-op over Live").
pub const COOP: &str = "coop";
/// The session flag of a Forge-mode lobby (docs/extensions/forge/forge-design.md):
/// a custom game whose shared Forge session's machines may use the co-op
/// relay.
pub const FORGE: &str = "forge";
/// The campaign difficulties, by index.
pub const DIFFICULTIES: [&str; 4] = ["easy", "normal", "heroic", "legendary"];
/// How strong our skulls' effects are, each in thousandths (4000 is 4.0),
/// so the host and its guests hold the same number to the last bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkullStrengths {
    /// Acrophobia's climb, world units a second.
    pub fly_speed: u16,
    /// Low Gravity's share of the game's gravity.
    pub gravity_scale: u16,
    /// Fall Damage: the fastest safe landing, world units a second.
    pub fall_safe: u16,
    /// Fall Damage: vitality lost for each unit a second past it.
    pub fall_damage_per_speed: u16,
    /// Unlimited Grenades: how many of each.
    pub grenade_cap: u16,
}
impl SkullStrengths {
    /// The most any strength says: 12.0, the widest dial a skull set has.
    pub const MAX: u16 = 12_000;
    fn valid(&self) -> bool {
        [
            self.fly_speed,
            self.gravity_scale,
            self.fall_safe,
            self.fall_damage_per_speed,
            self.grenade_cap,
        ]
        .iter()
        .all(|v| (1..=Self::MAX).contains(v))
            && self.grenade_cap % 1000 == 0
    }
}
/// What a co-op campaign session plays: the level and the difficulty the
/// host chose. Only a `coop` session carries one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    /// The level's map file stem, e.g. `03a_oldmombasa`.
    pub level: String,
    /// The key of the imported campaign the level belongs to (`halo1`,
    /// `halo3`), as its `campaign.toml` names it; absent for Halo 2's own
    /// campaign. A guest without that campaign refuses the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<String>,
    /// The level's name as the game shows it, when the host knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A fingerprint of the level's built map content (lower-case hex), for
    /// an imported level: the key and stem name the level, this proves both
    /// machines hold the same bytes of it. Absent for Halo 2's own levels
    /// and from a host that could not compute one. A guest whose own
    /// fingerprint differs refuses the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// How strong our skulls are, from the host's skull set
    /// (docs/extensions/game/skulls.md, "Skull sets"); absent when they are
    /// as usual. Every console plays the host's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skull_strengths: Option<SkullStrengths>,
    /// 0 easy, 1 normal, 2 heroic, 3 legendary ([`DIFFICULTIES`]).
    pub difficulty: u8,
}
impl Campaign {
    pub fn validate(&self) -> Result<(), String> {
        let stem_ok = !self.level.is_empty()
            && self.level.len() <= 64
            && self
                .level
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let key_ok = self.campaign.as_ref().is_none_or(|k| {
            !k.is_empty()
                && k.len() <= 64
                && k.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        });
        let print_ok = self.fingerprint.as_ref().is_none_or(|f| {
            !f.is_empty()
                && f.len() <= 128
                && f.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        let name_ok = self
            .name
            .as_ref()
            .is_none_or(|n| !n.is_empty() && n.chars().count() <= 64 && !n.contains('\0'));
        if !stem_ok || !key_ok || !print_ok || !name_ok || usize::from(self.difficulty) >= DIFFICULTIES.len() {
            return Err("invalid campaign level, name or difficulty".into());
        }
        if self.skull_strengths.is_some_and(|s| !s.valid()) {
            return Err("invalid skull strengths".into());
        }
        Ok(())
    }
    pub fn difficulty_name(&self) -> &'static str {
        DIFFICULTIES[usize::from(self.difficulty).min(DIFFICULTIES.len() - 1)]
    }
    /// What presence and lists show: the name, else the map stem.
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.level)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub session_id: String,
    pub host: String,
    pub host_xuid: Xuid,
    pub host_gamertag: String,
    pub xnkid: String,
    pub endpoint: Endpoint,
    pub advertisement: NewSession,
    /// Server-issued OptiMatch assignment, retained with the session for replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matchmaking: Option<crate::matchmaking::Assignment>,
    pub since: String,
    pub last_activity: i64,
    pub state: String,
    #[serde(default)]
    pub players: BTreeMap<Xuid, String>,
    /// The host's address inside its own network, `source: "lan"`: set
    /// only in a session read answered to a signed-in reader whose public
    /// address is the host's ([`Session::lan_for`]), so a console behind
    /// the host's NAT reaches it without a hairpin. Never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<Endpoint>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub slots: Option<Slots>,
    pub attributes: Option<BTreeMap<u32, AttributeValue>>,
    pub name: Option<String>,
    pub map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// A new content MapId for the selected map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<MapId>,
    /// Return to retail, which has no advertised content ID.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_map_id: bool,
    /// The host's skulls changed: the new set, empty for none. Absent keeps
    /// them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skulls: Option<Vec<u8>>,
    /// The session became (or stopped being) a co-op one: `coop` with a
    /// `campaign`, or `custom`, which drops the campaign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<String>,
    /// A co-op session's new level or difficulty (makes it `coop`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<Campaign>,
    /// A new round trip ([`NewSession::ping_ms`]); 0 clears it (no guest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ping_ms: Option<u16>,
    /// The variant's options for the next game ([`NewSession::variant_ext`]);
    /// absent keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_ext: Option<VariantExt>,
    /// The rules IR hash for the next game ([`NewSession::rules`]); absent
    /// keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// The Firefight match for the next game ([`NewSession::firefight`]);
    /// absent keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firefight: Option<Firefight>,
    /// The host's next game is not Firefight: drops [`NewSession::firefight`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_firefight: bool,
    /// Replaces all browser metadata. An empty object clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserMetadata>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Player {
    pub xuid: Xuid,
    #[serde(default)]
    pub slot: Option<String>,
}
pub fn validate_attributes(attrs: &BTreeMap<u32, AttributeValue>) -> Result<(), String> {
    if attrs.len() > 64 {
        return Err("at most 64 attributes".into());
    }
    for (id, value) in attrs {
        let valid = match (id & 0x00f00000, value) {
            (0, AttributeValue::Integer(_)) | (0x00f00000, AttributeValue::Null) => true,
            (0x00100000, AttributeValue::String(s)) => {
                s.encode_utf16().count() <= 400 && !s.contains('\0')
            }
            (0x00200000, AttributeValue::Blob(b)) => b.len() <= 800,
            _ => false,
        };
        if !valid {
            return Err("invalid attribute type or length".into());
        }
    }
    Ok(())
}
impl NewSession {
    pub fn is_coop(&self) -> bool {
        self.flags == COOP
    }
    pub fn is_forge(&self) -> bool {
        self.flags == FORGE
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.port == 0
            || self.host_address.len() != 36
            || !self.slots.validate()
            || !matches!(
                self.flags.as_str(),
                "custom" | "hopper" | "ranked" | "coop" | "forge"
            )
        {
            return Err("invalid session address, slots or flags".into());
        }
        for s in [&self.name, &self.map, &self.language]
            .into_iter()
            .flatten()
        {
            if s.len() > 256 || s.contains('\0') {
                return Err("invalid session text".into());
            }
        }
        if let Some(skulls) = &self.skulls {
            crate::skulls::validate(skulls)?;
            // A co-op campaign plays every skull; the rest are multiplayer.
            if !self.is_coop() && !crate::skulls::multiplayer_ok(skulls) {
                return Err("a session names only skulls that work in multiplayer".into());
            }
        }
        if self.ping_ms.is_some_and(|p| p == 0 || p > PING_MAX_MS) {
            return Err(format!("ping_ms is 1 to {PING_MAX_MS}"));
        }
        if let Some(v) = &self.variant_ext {
            v.validate()?;
        }
        if self.rules.as_deref().is_some_and(|r| !valid_rules_hash(r)) {
            return Err("rules is a 64-digit SHA-256, lowercase hex".into());
        }
        if let Some(f) = &self.firefight {
            f.validate()?;
        }
        if let Some(c) = &self.campaign {
            if !self.is_coop() {
                return Err("only a coop session names a campaign".into());
            }
            c.validate()?;
        }
        if let Some(browser) = &self.browser {
            browser.validate()?;
        }
        validate_attributes(&self.attributes)
    }
}
impl Endpoint {
    /// Whether a session at this endpoint may be listed: the address is the
    /// one the server saw the host connect from, or a local-network one.
    /// A declared internet address is only good for invitations.
    pub fn listable(&self) -> bool {
        self.source == "observed" || is_local_ipv4(self.addr)
    }
}
/// [`Endpoint::source`] of [`Session::lan`].
pub const LAN_SOURCE: &str = "lan";
impl Session {
    /// The host's endpoint inside its own network, for a reader the server
    /// saw at `reader`: when that is the host's public address (both
    /// behind one NAT, which seldom loops traffic back inside), the
    /// address and port the host's XNADDR (`host_address`) carries, if
    /// that is a local-network address other than the public one. None
    /// otherwise, and for a host whose endpoint is already local.
    pub fn lan_for(&self, reader: Ipv4Addr) -> Option<Endpoint> {
        if reader != self.endpoint.addr || is_local_ipv4(self.endpoint.addr) {
            return None;
        }
        let x = self.advertisement.host_address.get(..10)?;
        let addr = Ipv4Addr::new(x[0], x[1], x[2], x[3]);
        let port = u16::from_be_bytes([x[8], x[9]]);
        (addr != self.endpoint.addr
            && is_local_ipv4(addr)
            && !addr.is_loopback()
            && (1..=65529).contains(&port))
        .then(|| Endpoint {
            addr,
            port,
            source: LAN_SOURCE.into(),
        })
    }
    /// The endpoints to reach the host at, in order: its address inside
    /// the reader's own network when the read gave one ([`Session::lan`]),
    /// then its public endpoint.
    pub fn reach_order(&self) -> Vec<std::net::SocketAddrV4> {
        let public = std::net::SocketAddrV4::new(self.endpoint.addr, self.endpoint.port);
        let mut order: Vec<_> = self
            .lan
            .iter()
            .map(|l| std::net::SocketAddrV4::new(l.addr, l.port))
            .collect();
        if !order.contains(&public) {
            order.push(public);
        }
        order
    }
    /// Whether `GET /v1/sessions` read by `viewer` includes this session.
    pub fn listed_for(&self, viewer: Option<Xuid>, friends: impl Fn(Xuid, Xuid) -> bool) -> bool {
        self.endpoint.listable()
            && self
                .advertisement
                .visibility
                .shows_to(self.host_xuid, viewer, friends)
    }
    /// Whether a link can join this session without a game invitation.
    /// Use the authenticated viewer's friendship with the host; a copied
    /// URL carries neither friendship nor an invitation.
    pub fn check_join_link(
        &self,
        viewer: Option<Xuid>,
        friends: impl Fn(Xuid, Xuid) -> bool,
    ) -> Result<(), String> {
        let ad = &self.advertisement;
        if self.state != "open" {
            return Err("This game is no longer available.".into());
        }
        if !matches!(ad.flags.as_str(), "custom" | "coop" | "forge")
            || self.matchmaking.is_some()
        {
            return Err("Join this game through matchmaking.".into());
        }
        let host = if self.host_xuid == Xuid(0) && self.host_gamertag.is_empty()
            && self.host.strip_prefix("host:").is_some_and(|lease| {
                lease.starts_with("hl-") && crate::game::valid_id(lease)
            })
        {
            DEDICATED_JOIN_HOST
        } else if self.host_xuid != Xuid(0) && crate::Gamertag::new(&self.host_gamertag).is_ok() {
            &self.host_gamertag
        } else {
            return Err("This game has an invalid host.".into());
        };
        if self.xnkid != self.session_id || ad.validate().is_err() {
            return Err("This game has an invalid session advertisement.".into());
        }
        if viewer == Some(self.host_xuid) {
            return Err("You are hosting this game.".into());
        }
        if ad.visibility == Visibility::Invite || !self.endpoint.listable() {
            return Err(format!("{host}'s game is invite-only."));
        }
        if !ad.visibility.shows_to(self.host_xuid, viewer, friends) {
            return Err(format!("Only {host}'s friends can join this game."));
        }
        if viewer.is_some_and(|xuid| self.players.contains_key(&xuid)) {
            return Err("You are already in this game.".into());
        }
        let slots = ad.slots;
        let capacity = slots.capacity();
        if capacity == 0 {
            return Err(format!("{host}'s game is not advertising any seats."));
        }
        if slots.public_open + slots.private_open == 0 || self.players.len() >= capacity as usize {
            return Err(format!("{host}'s game is full."));
        }
        if slots.public_open == 0 {
            return Err(format!(
                "The remaining seats in {host}'s game require an invitation."
            ));
        }
        Ok(())
    }
    pub fn update(&mut self, u: &Update) -> Result<bool, String> {
        let mut next = self.advertisement.clone();
        if let Some(v) = u.slots {
            next.slots = v;
        }
        if let Some(v) = &u.attributes {
            next.attributes = v.clone();
        }
        if let Some(v) = &u.name {
            next.name = Some(v.clone());
        }
        if let Some(v) = &u.map {
            next.map = Some(v.clone());
        }
        if let Some(v) = u.visibility {
            next.visibility = v;
        }
        if u.clear_map_id {
            if u.map_id.is_some() {
                return Err("cannot set and clear map_id in the same update".into());
            }
            next.map_id = None;
        } else if let Some(v) = u.map_id {
            next.map_id = Some(v);
        }
        if let Some(v) = &u.flags {
            next.flags = v.clone();
            if !next.is_coop() {
                next.campaign = None;
            }
        }
        if let Some(c) = &u.campaign {
            next.flags = COOP.into();
            next.campaign = Some(c.clone());
        }
        if let Some(v) = &u.skulls {
            next.skulls = (!v.is_empty()).then(|| v.clone());
        }
        if let Some(v) = u.ping_ms {
            next.ping_ms = (v != 0).then_some(v);
        }
        if let Some(v) = &u.variant_ext {
            next.variant_ext = Some(v.clone());
        }
        if let Some(v) = &u.rules {
            next.rules = Some(v.clone());
        }
        if u.clear_firefight {
            if u.firefight.is_some() {
                return Err("cannot set and clear firefight in the same update".into());
            }
            next.firefight = None;
        } else if let Some(v) = &u.firefight {
            next.firefight = Some(v.clone());
        }
        if let Some(browser) = &u.browser {
            next.browser = (browser != &BrowserMetadata::default()).then(|| browser.clone());
        }
        next.validate()?;
        let changed = next != self.advertisement;
        self.advertisement = next;
        Ok(changed)
    }
    pub fn apply(
        &mut self,
        kind: &str,
        data: &serde_json::Value,
        _at: &str,
        seconds: i64,
    ) -> Result<bool, String> {
        if self.state != "open" {
            return Err("session is closed".into());
        }
        let changed = match kind {
            UPDATED => {
                self.update(&serde_json::from_value(data.clone()).map_err(|_| "invalid update")?)?
            }
            DELETED | EXPIRED => {
                if kind == DELETED {
                    #[derive(Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct End {
                        reason: String,
                    }
                    let end: End =
                        serde_json::from_value(data.clone()).map_err(|_| "invalid delete")?;
                    if !matches!(end.reason.as_str(), "closed" | "host_left") {
                        return Err("invalid delete reason".into());
                    }
                }
                self.state = if kind == EXPIRED {
                    "expired"
                } else {
                    "deleted"
                }
                .into();
                true
            }
            JOINED => {
                let p: Player =
                    serde_json::from_value(data.clone()).map_err(|_| "invalid joined player")?;
                if self.players.contains_key(&p.xuid) || self.players.len() >= 16 {
                    return Err("duplicate/full player roster".into());
                }
                self.players.insert(p.xuid, p.slot.unwrap_or_default());
                true
            }
            LEFT => {
                let p: Player =
                    serde_json::from_value(data.clone()).map_err(|_| "invalid left player")?;
                if self.players.remove(&p.xuid).is_none() {
                    return Err("player is not in session".into());
                }
                true
            }
            _ => return Err("unknown session event".into()),
        };
        if changed {
            self.last_activity = self.last_activity.max(seconds);
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn new() -> NewSession {
        NewSession {
            addr: None,
            port: 3074,
            host_address: vec![0; 36],
            slots: Slots {
                public_filled: 1,
                public_open: 7,
                ..Default::default()
            },
            attributes: BTreeMap::new(),
            flags: "custom".into(),
            hopper_id: None,
            map: None,
            name: None,
            language: None,
            visibility: Visibility::Public,
            map_id: None,
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: None,
            browser: None,
        }
    }
    #[test]
    fn browser_metadata_is_optional_and_updates_replace_it() {
        let mut s = session("declared", "192.168.1.10", Visibility::Public);
        let wire = serde_json::to_value(&s.advertisement).unwrap();
        assert!(wire.get("browser").is_none());
        assert_eq!(
            serde_json::from_value::<NewSession>(wire).unwrap().browser,
            None
        );

        let update = |browser| Update {
            browser: Some(browser),
            ..Update::default()
        };
        let metadata = BrowserMetadata {
            clankers: Some(false),
            game_type: Some(2),
            variant: Some("Team Slayer".into()),
            map_category: Some(MapCategory::Halo2),
        };
        assert!(s.update(&update(metadata.clone())).unwrap());
        assert_eq!(s.advertisement.browser, Some(metadata.clone()));
        assert!(!s.update(&Update::default()).unwrap());
        assert!(s.update(&update(BrowserMetadata {
            game_type: Some(5),
            ..Default::default()
        })).is_err());
        assert_eq!(s.advertisement.browser, Some(metadata));
        assert!(s.update(&update(BrowserMetadata::default())).unwrap());
        assert_eq!(s.advertisement.browser, None);
    }

    #[test]
    fn attributes_and_slots_are_typed_and_bounded() {
        let mut n = new();
        assert!(n.validate().is_ok());
        n.slots.public_open = u32::MAX;
        assert!(n.validate().is_err());
        n = new();
        n.attributes
            .insert(1, AttributeValue::String("bad type".into()));
        assert!(n.validate().is_err());
        n.attributes.clear();
        n.attributes
            .insert(0x100001, AttributeValue::String("é".repeat(400)));
        assert!(n.validate().is_ok());
        n.attributes
            .insert(0x100001, AttributeValue::String("é".repeat(401)));
        assert!(n.validate().is_err());
        n.attributes.clear();
        n.attributes
            .insert(0x200001, AttributeValue::Blob(vec![0; 800]));
        assert!(n.validate().is_ok());
        n.attributes
            .insert(0x200001, AttributeValue::Blob(vec![0; 801]));
        assert!(n.validate().is_err());
        assert!(valid_id("80abcdef01234567"));
        assert!(!valid_id("80ABCDEF01234567"));
        assert!(!valid_id("short"));
        assert!(
            serde_json::from_value::<NewSession>(
                json!({"exchange_key":"must not cross public API"})
            )
            .is_err()
        );
    }
    #[test]
    fn updates_are_atomic_noops_and_activity_never_moves_backwards() {
        let mut s = Session {
            session_id: "8000000000000001".into(),
            host: "synthetic".into(),
            host_xuid: Xuid(1),
            host_gamertag: "Host".into(),
            xnkid: "8000000000000001".into(),
            endpoint: Endpoint {
                addr: "127.0.0.1".parse().unwrap(),
                port: 3074,
                source: "declared".into(),
            },
            advertisement: new(),
            matchmaking: None,
            since: "synthetic".into(),
            last_activity: 100,
            state: "open".into(),
            players: BTreeMap::new(),
            lan: None,
        };
        let before = s.clone();
        assert!(!s.apply(UPDATED, &json!({}), "", 101).unwrap());
        assert_eq!(s, before);
        assert!(s.apply(UPDATED,&json!({"slots":{"public_filled":1,"public_open":100,"private_filled":0,"private_open":0}}),"",102).is_err());
        assert_eq!(s, before);
        assert!(s.apply(UPDATED, &json!({"name":"New"}), "", 99).unwrap());
        assert_eq!(s.last_activity, 100);
        assert!(s.apply(JOINED, &json!({"xuid":Xuid(2)}), "", 101).unwrap());
        assert!(s.apply(JOINED, &json!({"xuid":Xuid(2)}), "", 101).is_err());
        assert!(s.apply(LEFT, &json!({"xuid":Xuid(2)}), "", 102).unwrap());
        assert!(
            s.apply(DELETED, &json!({"reason":"closed"}), "", 103)
                .unwrap()
        );
        assert!(s.apply(UPDATED, &json!({}), "", 104).is_err());
    }
    fn session(source: &str, addr: &str, v: Visibility) -> Session {
        Session {
            session_id: "8000000000000001".into(),
            host: "synthetic".into(),
            host_xuid: Xuid(1),
            host_gamertag: "Host".into(),
            xnkid: "8000000000000001".into(),
            endpoint: Endpoint {
                addr: addr.parse().unwrap(),
                port: 3074,
                source: source.into(),
            },
            advertisement: NewSession {
                visibility: v,
                ..new()
            },
            matchmaking: None,
            since: "synthetic".into(),
            last_activity: 100,
            state: "open".into(),
            players: BTreeMap::new(),
            lan: None,
        }
    }
    #[test]
    fn visibility_defaults_to_public_and_public_is_not_written() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{}});
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.visibility, Visibility::Public);
        assert!(
            serde_json::to_value(&n)
                .unwrap()
                .get("visibility")
                .is_none()
        );
        let mut f = old;
        f["visibility"] = json!("friends");
        let n: NewSession = serde_json::from_value(f).unwrap();
        assert_eq!(n.visibility, Visibility::Friends);
        assert_eq!(serde_json::to_value(&n).unwrap()["visibility"], "friends");
        assert!(serde_json::from_value::<Visibility>(json!("secret")).is_err());
        assert!(
            serde_json::to_value(Update::default())
                .unwrap()
                .get("visibility")
                .is_none()
        );
    }
    #[test]
    fn map_id_is_optional_and_left_out_when_none() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{},"map":"lockout"});
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.map_id, None);
        let back = serde_json::to_value(&n).unwrap();
        assert!(back.get("map_id").is_none(), "{back}");
        let id = MapId([0xab; 32]);
        let mut with = old;
        with["map_id"] = json!(id.to_string());
        let n: NewSession = serde_json::from_value(with).unwrap();
        assert_eq!(n.map_id, Some(id));
        assert_eq!(serde_json::to_value(&n).unwrap()["map_id"], json!("ab".repeat(32)));
        let mut bad = serde_json::to_value(&n).unwrap();
        bad["map_id"] = json!("not hex");
        assert!(serde_json::from_value::<NewSession>(bad).is_err());
        // Updates: absent keeps the id, present replaces it.
        assert!(serde_json::to_value(Update::default()).unwrap().get("map_id").is_none());
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        let other = MapId([0xcd; 32]);
        assert!(s.apply(UPDATED, &json!({"map_id": other.to_string()}), "", 102).unwrap());
        assert_eq!(s.advertisement.map_id, Some(other));
        assert!(!s.apply(UPDATED, &json!({}), "", 103).unwrap());
        assert_eq!(s.advertisement.map_id, Some(other));
    }
    #[test]
    fn variant_options_are_optional_checked_and_updated() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{},"map":"lockout"});
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.variant_ext, None);
        assert!(serde_json::to_value(&n).unwrap().get("variant_ext").is_none());
        let mut block = [0u8; VARIANT_EXT_LEN];
        block[0] = b'h';
        block[1] = b'x';
        let v = VariantExt::new(&block, 0x0123_4567_89ab_cdef);
        assert_eq!(v.key, "0123456789abcdef");
        assert_eq!(v.bytes(), Some(block));
        let mut with = old;
        with["variant_ext"] = serde_json::to_value(&v).unwrap();
        let n: NewSession = serde_json::from_value(with.clone()).unwrap();
        assert_eq!(n.validate(), Ok(()));
        for (b, k) in [
            ("00", "0123456789abcdef"),
            (&"0".repeat(72)[..], "0123"),
            (&"A".repeat(72)[..], "0123456789abcdef"),
            (&"0".repeat(72)[..], "0123456789ABCDEF"),
        ] {
            with["variant_ext"] = json!({"block": b, "key": k});
            let n: NewSession = serde_json::from_value(with.clone()).unwrap();
            assert!(n.validate().is_err(), "{b} {k}");
            assert_eq!(n.variant_ext.unwrap().bytes(), None);
        }
        with["variant_ext"] = json!({"block": "0".repeat(72), "key": "0".repeat(16), "x": 1});
        assert!(serde_json::from_value::<NewSession>(with).is_err());
        // Updates: absent keeps it, a new one replaces it.
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        let up = serde_json::to_value(Update {
            variant_ext: Some(v.clone()),
            ..Default::default()
        })
        .unwrap();
        assert!(s.apply(UPDATED, &up, "", 102).unwrap());
        assert_eq!(s.advertisement.variant_ext, Some(v.clone()));
        assert!(!s.apply(UPDATED, &json!({}), "", 103).unwrap());
        assert_eq!(s.advertisement.variant_ext, Some(v));
        assert!(
            s.apply(UPDATED, &json!({"variant_ext": {"block": "1", "key": "2"}}), "", 104)
                .is_err()
        );
    }
    #[test]
    fn rules_hash_is_optional_checked_and_updated() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{},"map":"lockout"});
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.rules, None);
        assert!(serde_json::to_value(&n).unwrap().get("rules").is_none());
        let hash = "ab".repeat(32);
        let mut with = old;
        with["rules"] = json!(hash);
        let n: NewSession = serde_json::from_value(with.clone()).unwrap();
        assert_eq!(n.validate(), Ok(()));
        assert_eq!(n.rules.as_deref(), Some(hash.as_str()));
        for bad in [
            "".to_string(),
            "ab".repeat(31),
            "ab".repeat(33),
            "AB".repeat(32),
            "zz".repeat(32),
        ] {
            with["rules"] = json!(bad);
            let n: NewSession = serde_json::from_value(with.clone()).unwrap();
            assert!(n.validate().is_err(), "{bad}");
        }
        // Updates: absent keeps it, a new one replaces it, a bad one fails.
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        let up = serde_json::to_value(Update {
            rules: Some(hash.clone()),
            ..Default::default()
        })
        .unwrap();
        assert!(s.apply(UPDATED, &up, "", 102).unwrap());
        assert_eq!(s.advertisement.rules.as_deref(), Some(hash.as_str()));
        assert!(!s.apply(UPDATED, &json!({}), "", 103).unwrap());
        assert_eq!(s.advertisement.rules.as_deref(), Some(hash.as_str()));
        assert!(s.apply(UPDATED, &json!({"rules": "abc"}), "", 104).is_err());
    }
    fn crossfire() -> Firefight {
        Firefight {
            set: "Crossfire".into(),
            id: "ab".repeat(32),
            teams: 2,
            difficulty: 2,
            kit: 2,
        }
    }
    #[test]
    fn firefight_match_round_trips_and_is_left_out_when_none() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{},"map":"lockout"});
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.firefight, None);
        assert!(serde_json::to_value(&n).unwrap().get("firefight").is_none());
        let f = crossfire();
        let mut with = old;
        with["firefight"] = serde_json::to_value(&f).unwrap();
        assert_eq!(
            with["firefight"],
            json!({"set": "Crossfire", "id": "ab".repeat(32), "teams": 2,
                "difficulty": 2, "kit": 2})
        );
        let n: NewSession = serde_json::from_value(with.clone()).unwrap();
        assert_eq!(n.validate(), Ok(()));
        assert_eq!(n.firefight.as_ref(), Some(&f));
        assert_eq!(f.difficulty_name(), "heroic");
        let back: NewSession = serde_json::from_value(serde_json::to_value(&n).unwrap()).unwrap();
        assert_eq!(back, n);
        with["firefight"]["extra"] = json!(1);
        assert!(serde_json::from_value::<NewSession>(with).is_err());
    }
    #[test]
    fn firefight_match_is_validated() {
        let mut n = new();
        n.firefight = Some(crossfire());
        assert_eq!(n.validate(), Ok(()));
        let one = Firefight {
            set: "Holdout".into(),
            teams: 1,
            difficulty: 0,
            kit: 1,
            ..crossfire()
        };
        n.firefight = Some(one);
        assert_eq!(n.validate(), Ok(()));
        let bad: [(&str, fn(&mut Firefight)); 11] = [
            ("empty set", |f| f.set.clear()),
            ("blank set", |f| f.set = "  ".into()),
            ("long set", |f| f.set = "x".repeat(FIREFIGHT_SET_MAX + 1)),
            ("control in set", |f| f.set = "Cross\nfire".into()),
            ("short id", |f| f.id = "ab".repeat(31)),
            ("upper id", |f| f.id = "AB".repeat(32)),
            ("not hex", |f| f.id = "zz".repeat(32)),
            ("no teams", |f| f.teams = 0),
            ("three teams", |f| f.teams = 3),
            ("difficulty 4", |f| f.difficulty = 4),
            ("kit 0", |f| f.kit = 0),
        ];
        for (what, spoil) in bad {
            let mut f = crossfire();
            spoil(&mut f);
            assert!(f.validate().is_err(), "{what}");
            n.firefight = Some(f);
            assert!(n.validate().is_err(), "{what}");
        }
        let longest = Firefight {
            set: "x".repeat(FIREFIGHT_SET_MAX),
            ..crossfire()
        };
        assert_eq!(longest.validate(), Ok(()));
    }
    #[test]
    fn firefight_match_updates_keep_replace_and_clear_it() {
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        assert!(
            serde_json::to_value(Update::default())
                .unwrap()
                .get("firefight")
                .is_none()
        );
        assert!(
            serde_json::to_value(Update::default())
                .unwrap()
                .get("clear_firefight")
                .is_none()
        );
        let f = crossfire();
        let up = serde_json::to_value(Update {
            firefight: Some(f.clone()),
            ..Default::default()
        })
        .unwrap();
        assert!(s.apply(UPDATED, &up, "", 102).unwrap());
        assert_eq!(s.advertisement.firefight, Some(f.clone()));
        // Absent keeps it.
        assert!(!s.apply(UPDATED, &json!({}), "", 103).unwrap());
        assert_eq!(s.advertisement.firefight, Some(f.clone()));
        // A bad one fails and changes nothing.
        let mut bad = serde_json::to_value(&f).unwrap();
        bad["teams"] = json!(3);
        assert!(
            s.apply(UPDATED, &json!({"firefight": bad}), "", 104)
                .is_err()
        );
        assert_eq!(s.advertisement.firefight, Some(f.clone()));
        // Set and clear at once is refused; clear drops it.
        let both = json!({"firefight": f, "clear_firefight": true});
        assert!(s.apply(UPDATED, &both, "", 105).is_err());
        assert!(
            s.apply(UPDATED, &json!({"clear_firefight": true}), "", 106)
                .unwrap()
        );
        assert_eq!(s.advertisement.firefight, None);
        assert!(
            !s.apply(UPDATED, &json!({"clear_firefight": true}), "", 107)
                .unwrap()
        );
    }
    #[test]
    fn skulls_are_optional_checked_and_updated() {
        let old = json!({"addr":null,"port":3074,"host_address":vec![0u8;36],
            "slots":{"public_filled":1,"public_open":7,"private_filled":0,"private_open":0},
            "attributes":{},"map":"lockout"});
        // An advertisement from before the field parses, and none is left out.
        let n: NewSession = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(n.skulls, None);
        assert!(serde_json::to_value(&n).unwrap().get("skulls").is_none());
        let mut with = old;
        with["skulls"] = json!([4, 6]);
        let n: NewSession = serde_json::from_value(with.clone()).unwrap();
        assert_eq!(n.skulls, Some(vec![4, 6]));
        assert_eq!(n.validate(), Ok(()));
        for bad in [json!([]), json!([6, 4]), json!([10]), json!([15])] {
            with["skulls"] = bad.clone();
            let n: NewSession = serde_json::from_value(with.clone()).unwrap();
            assert!(n.validate().is_err(), "{bad}");
        }
        // Updates: absent keeps them, a set replaces them, empty clears.
        assert!(
            serde_json::to_value(Update::default())
                .unwrap()
                .get("skulls")
                .is_none()
        );
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        assert!(s.apply(UPDATED, &json!({"skulls": [6]}), "", 102).unwrap());
        assert_eq!(s.advertisement.skulls, Some(vec![6]));
        assert!(!s.apply(UPDATED, &json!({}), "", 103).unwrap());
        assert_eq!(s.advertisement.skulls, Some(vec![6]));
        assert!(s.apply(UPDATED, &json!({"skulls": []}), "", 104).unwrap());
        assert_eq!(s.advertisement.skulls, None);
        assert!(
            s.apply(UPDATED, &json!({"skulls": [8]}), "", 105).is_err(),
            "Black Eye does nothing in multiplayer"
        );
    }
    #[test]
    fn a_coop_session_names_its_campaign_and_may_carry_any_skull() {
        let campaign = Campaign {
            level: "03a_oldmombasa".into(),
            campaign: None,
            name: Some("Outskirts".into()),
            difficulty: 2,
            fingerprint: None,
            skull_strengths: None,
        };
        let mut n = NewSession {
            flags: COOP.into(),
            campaign: Some(campaign.clone()),
            skulls: Some(vec![0, 4]),
            ..new()
        };
        n.validate().unwrap();
        assert_eq!(campaign.difficulty_name(), "heroic");
        assert_eq!(campaign.label(), "Outskirts");
        let wire = serde_json::to_value(&n).unwrap();
        assert_eq!(
            wire["campaign"],
            json!({"level": "03a_oldmombasa", "name": "Outskirts", "difficulty": 2})
        );
        // Only a coop session names a campaign; a custom one keeps the
        // multiplayer skull rule and leaves the field off the wire.
        n.flags = "custom".into();
        assert!(n.validate().is_err());
        n.campaign = None;
        assert!(n.validate().is_err(), "skull 0 is campaign-only");
        n.skulls = None;
        n.validate().unwrap();
        assert!(serde_json::to_value(&n).unwrap().get("campaign").is_none());
        for bad in [
            Campaign {
                level: "../x".into(),
                ..campaign.clone()
            },
            Campaign {
                level: String::new(),
                ..campaign.clone()
            },
            Campaign {
                difficulty: 4,
                ..campaign.clone()
            },
            Campaign {
                campaign: Some("Halo 1".into()),
                ..campaign.clone()
            },
            Campaign {
                campaign: Some(String::new()),
                ..campaign.clone()
            },
            Campaign {
                name: Some("x".repeat(65)),
                ..campaign.clone()
            },
        ] {
            let n = NewSession {
                flags: COOP.into(),
                campaign: Some(bad.clone()),
                ..new()
            };
            assert!(n.validate().is_err(), "{bad:?}");
        }
    }
    #[test]
    fn a_campaign_fingerprint_is_optional_lower_case_hex() {
        let c = Campaign {
            level: "zeta_a10".into(),
            campaign: Some("zeta".into()),
            name: None,
            difficulty: 1,
            fingerprint: Some("00ab9f".into()),
            skull_strengths: None,
        };
        c.validate().unwrap();
        let wire = serde_json::to_value(&c).unwrap();
        assert_eq!(wire["fingerprint"], "00ab9f");
        let old: Campaign =
            serde_json::from_value(json!({"level": "zeta_a10", "campaign": "zeta", "difficulty": 1}))
                .unwrap();
        assert_eq!(old.fingerprint, None, "a host without one still parses");
        for bad in ["", "ABC", "xyz", &"a".repeat(129)] {
            let c = Campaign { fingerprint: Some(bad.into()), ..c.clone() };
            assert!(c.validate().is_err(), "{bad:?}");
        }
    }
    #[test]
    fn a_campaign_may_carry_the_hosts_skull_strengths() {
        let strengths = SkullStrengths {
            fly_speed: 8_000,
            gravity_scale: 250,
            fall_safe: 3_000,
            fall_damage_per_speed: 300,
            grenade_cap: 7_000,
        };
        let c = Campaign {
            level: "03a_oldmombasa".into(),
            campaign: None,
            name: None,
            difficulty: 1,
            fingerprint: None,
            skull_strengths: Some(strengths),
        };
        c.validate().unwrap();
        let wire = serde_json::to_value(&c).unwrap();
        assert_eq!(wire["skull_strengths"]["gravity_scale"], 250);
        assert_eq!(serde_json::from_value::<Campaign>(wire).unwrap(), c);
        for bad in [
            SkullStrengths { fly_speed: 0, ..strengths },
            SkullStrengths { fall_safe: 12_001, ..strengths },
            SkullStrengths { grenade_cap: 1_500, ..strengths },
        ] {
            let c = Campaign { skull_strengths: Some(bad), ..c.clone() };
            assert!(c.validate().is_err(), "{bad:?}");
        }
        // As usual: off the wire.
        let usual = Campaign { skull_strengths: None, ..c };
        assert!(serde_json::to_value(&usual).unwrap().get("skull_strengths").is_none());
    }
    #[test]
    fn an_update_turns_a_lobby_into_coop_and_back() {
        let mut s = session("observed", "203.0.113.9", Visibility::Friends);
        let c = Campaign {
            level: "01a_tutorial".into(),
            campaign: None,
            name: None,
            difficulty: 1,
            fingerprint: None,
            skull_strengths: None,
        };
        let u = Update {
            campaign: Some(c.clone()),
            ..Default::default()
        };
        assert!(s.update(&u).unwrap());
        assert!(s.advertisement.is_coop());
        assert_eq!(s.advertisement.campaign, Some(c));
        assert!(!s.update(&u).unwrap(), "same again: no change");
        assert!(
            s.apply(UPDATED, &json!({"flags": "custom"}), "", 200)
                .unwrap()
        );
        assert_eq!(s.advertisement.flags, "custom");
        assert_eq!(s.advertisement.campaign, None);
        // A custom session cannot be handed a campaign without becoming coop,
        // and an unknown flag is refused.
        assert!(
            s.apply(UPDATED, &json!({"flags": "nonsense"}), "", 201)
                .is_err()
        );
    }
    #[test]
    fn the_host_reports_its_round_trip_and_clears_it_with_zero() {
        let mut s = session("observed", "203.0.113.9", Visibility::Friends);
        assert!(s.apply(UPDATED, &json!({"ping_ms": 42}), "", 1).unwrap());
        assert_eq!(s.advertisement.ping_ms, Some(42));
        let wire = serde_json::to_value(&s.advertisement).unwrap();
        assert_eq!(wire["ping_ms"], 42);
        assert!(s.apply(UPDATED, &json!({"ping_ms": 0}), "", 2).unwrap());
        assert_eq!(s.advertisement.ping_ms, None);
        let wire = serde_json::to_value(&s.advertisement).unwrap();
        assert!(wire.get("ping_ms").is_none(), "left out when none");
        assert!(
            s.apply(UPDATED, &json!({"ping_ms": PING_MAX_MS + 1}), "", 3)
                .is_err()
        );
    }
    #[test]
    fn lists_show_public_to_all_friends_to_friends_invite_to_host_only() {
        let friends = |a: Xuid, b: Xuid| (a, b) == (Xuid(1), Xuid(2));
        let p = session("observed", "203.0.113.5", Visibility::Public);
        let f = session("observed", "203.0.113.5", Visibility::Friends);
        let i = session("observed", "203.0.113.5", Visibility::Invite);
        for viewer in [None, Some(Xuid(2)), Some(Xuid(3)), Some(Xuid(1))] {
            assert!(p.listed_for(viewer, friends));
        }
        assert!(!f.listed_for(None, friends));
        assert!(f.listed_for(Some(Xuid(2)), friends));
        assert!(!f.listed_for(Some(Xuid(3)), friends));
        assert!(f.listed_for(Some(Xuid(1)), friends));
        assert!(!i.listed_for(None, friends));
        assert!(!i.listed_for(Some(Xuid(2)), friends));
        assert!(i.listed_for(Some(Xuid(1)), friends));
    }
    #[test]
    fn join_links_need_visible_unreserved_room_even_with_the_exact_id() {
        let friends = |a, b| (a, b) == (Xuid(1), Xuid(2));
        let viewer = Some(Xuid(2));
        let mut s = session("observed", "203.0.113.5", Visibility::Public);
        assert!(s.check_join_link(None, friends).is_ok());
        assert!(s.check_join_link(Some(s.host_xuid), friends).is_err());
        s.advertisement.visibility = Visibility::Friends;
        assert!(s.check_join_link(viewer, friends).is_ok());
        assert!(s.check_join_link(None, friends).is_err());
        assert_eq!(
            s.check_join_link(Some(Xuid(3)), friends),
            Err("Only Host's friends can join this game.".into())
        );
        s.advertisement.visibility = Visibility::Invite;
        assert_eq!(
            s.check_join_link(viewer, friends),
            Err("Host's game is invite-only.".into())
        );
        s.advertisement.visibility = Visibility::Public;
        s.endpoint.source = "declared".into();
        assert!(
            s.check_join_link(viewer, friends).is_err(),
            "unlisted address"
        );
        s.endpoint.source = "observed".into();
        s.advertisement.slots.public_open = 0;
        assert_eq!(
            s.check_join_link(viewer, friends),
            Err("Host's game is full.".into())
        );
        s.advertisement.slots.private_open = 1;
        assert!(
            s.check_join_link(viewer, friends)
                .unwrap_err()
                .contains("invitation")
        );
        s.advertisement.slots.public_open = 1;
        s.players = [Xuid(1), Xuid(4), Xuid(5)]
            .into_iter()
            .map(|x| (x, String::new()))
            .collect();
        assert_eq!(
            s.check_join_link(viewer, friends),
            Err("Host's game is full.".into())
        );
        s.players.clear();
        s.state = "closed".into();
        assert!(s.check_join_link(viewer, friends).is_err());
    }
    #[test]
    fn a_public_custom_lease_can_be_joined_without_a_player_host() {
        let mut row = session("observed", "198.51.100.1", Visibility::Public);
        row.host_xuid = Xuid(0);
        row.host_gamertag.clear();
        assert!(row.check_join_link(None, |_, _| false).is_err());
        row.host = format!("host:{}", crate::hosts::HostLease::new_id());
        assert!(row.check_join_link(Some(Xuid(5)), |_, _| false).is_ok());
        row.advertisement.visibility = Visibility::Invite;
        assert_eq!(row.check_join_link(None, |_, _| false).unwrap_err(), "Dedicated Server's game is invite-only.");
    }

    #[test]
    fn declared_internet_addresses_are_never_listed() {
        let none = |_: Xuid, _: Xuid| false;
        assert!(!session("declared", "198.51.100.7", Visibility::Public).listed_for(None, none));
        for local in [
            "192.168.1.50",
            "10.0.0.2",
            "172.16.4.4",
            "127.0.0.1",
            "169.254.1.1",
            "100.64.0.9",
        ] {
            assert!(
                session("declared", local, Visibility::Public).listed_for(None, none),
                "{local}"
            );
        }
        assert!(!is_local_ipv4("100.128.0.1".parse().unwrap()));
        assert!(session("observed", "198.51.100.7", Visibility::Public).listed_for(None, none));
        // Switching such a session to public changes the field, not the gate.
        let mut s = session("declared", "198.51.100.7", Visibility::Invite);
        assert!(
            s.apply(UPDATED, &json!({"visibility":"public"}), "", 101)
                .unwrap()
        );
        assert!(!s.listed_for(None, none));
        let mut s = session("observed", "198.51.100.7", Visibility::Invite);
        assert!(
            s.apply(UPDATED, &json!({"visibility":"friends"}), "", 101)
                .unwrap()
        );
        assert_eq!(s.advertisement.visibility, Visibility::Friends);
    }
    #[test]
    fn a_reader_behind_the_hosts_nat_is_given_its_lan_address_first() {
        let mut s = session("observed", "203.0.113.9", Visibility::Public);
        // The host's XNADDR: its LAN address and base port.
        s.advertisement.host_address[..4].copy_from_slice(&[10, 0, 3, 7]);
        s.advertisement.host_address[4..8].copy_from_slice(&[10, 0, 3, 7]);
        s.advertisement.host_address[8..10].copy_from_slice(&3074u16.to_be_bytes());
        let lan = s.lan_for("203.0.113.9".parse().unwrap()).unwrap();
        assert_eq!(lan.addr, Ipv4Addr::new(10, 0, 3, 7));
        assert_eq!((lan.port, lan.source.as_str()), (3074, LAN_SOURCE));
        // Another network gets nothing.
        assert_eq!(s.lan_for("198.51.100.7".parse().unwrap()), None);
        // A public XNADDR address is no LAN one.
        s.advertisement.host_address[..4].copy_from_slice(&[198, 51, 100, 8]);
        assert_eq!(s.lan_for("203.0.113.9".parse().unwrap()), None);
        // Nor is a host already on a local endpoint (a LAN-only server).
        let mut local = session("observed", "10.0.3.7", Visibility::Public);
        local.advertisement.host_address[..4].copy_from_slice(&[10, 0, 3, 7]);
        local.advertisement.host_address[8..10].copy_from_slice(&3074u16.to_be_bytes());
        assert_eq!(local.lan_for("10.0.3.7".parse().unwrap()), None);

        s.lan = Some(lan);
        let at = |a: &str| a.parse::<std::net::SocketAddrV4>().unwrap();
        assert_eq!(s.reach_order(), vec![at("10.0.3.7:3074"), at("203.0.113.9:3074")]);
        s.lan = None;
        assert_eq!(s.reach_order(), vec![at("203.0.113.9:3074")]);
        // Never stored: absent from the wire unless a read set it.
        assert!(serde_json::to_value(&s).unwrap().get("lan").is_none());
    }
}

/// A u64 that survives canonical JSON ([`AttributeValue::Integer`]): a
/// number while a double holds it exactly, a decimal string beyond. Reads
/// a number, a string, or a double already rounded by an older writer
/// (saturating, so `u64::MAX` written as `18446744073709552000` reads back).
mod safe_u64 {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    const EXACT: u64 = 1 << 53;

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        if *v <= EXACT {
            s.serialize_u64(*v)
        } else {
            s.serialize_str(&v.to_string())
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Int(u64),
        Text(String),
        Float(f64),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        match Wire::deserialize(d)? {
            Wire::Int(v) => Ok(v),
            Wire::Text(t) => t.parse().map_err(D::Error::custom),
            Wire::Float(f) if f.is_finite() && f >= 0.0 && f.fract() == 0.0 => Ok(f as u64),
            Wire::Float(f) => Err(D::Error::custom(format!("{f} is not a u64"))),
        }
    }
}

#[cfg(test)]
mod safe_u64_tests {
    use super::AttributeValue;

    #[test]
    fn large_integers_survive_canonical_json() {
        for v in [0, 1, 32767, (1 << 53) - 1, 1 << 53, (1 << 53) + 1, u64::MAX] {
            let a = AttributeValue::Integer(v);
            let text = crate::jcs::to_canonical(&a).unwrap();
            let back: AttributeValue = serde_json::from_str(&text).unwrap();
            assert_eq!(back, a, "{text}");
        }
        // A double an older writer rounded u64::MAX to still reads.
        let old: AttributeValue =
            serde_json::from_str(r#"{"type":"integer","value":18446744073709552000}"#).unwrap();
        assert_eq!(old, AttributeValue::Integer(u64::MAX));
        let small: AttributeValue = serde_json::from_str(r#"{"type":"integer","value":15}"#).unwrap();
        assert_eq!(small, AttributeValue::Integer(15));
    }
}

/// Peer properties carry two independently supplied, NUL-terminated UTF-16 names.
/// Keep code units intact, even when truncation splits a surrogate pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerNames {
    short_name: [u16; 16],
    long_name: [u16; 32],
}

impl PeerNames {
    pub fn set_local_name(
        &mut self,
        short_name: impl IntoIterator<Item = u16>,
        long_name: impl IntoIterator<Item = u16>,
    ) {
        self.short_name = Self::terminated(short_name);
        self.long_name = Self::terminated(long_name);
    }

    fn terminated<const N: usize>(source: impl IntoIterator<Item = u16>) -> [u16; N] {
        let mut name = [0; N];
        for (slot, unit) in name[..N - 1].iter_mut().zip(source) {
            if unit == 0 {
                break;
            }
            *slot = unit;
        }
        name
    }

    pub fn short_name(&self) -> &[u16; 16] {
        &self.short_name
    }

    pub fn long_name(&self) -> &[u16; 32] {
        &self.long_name
    }
}

#[cfg(test)]
mod peer_name_tests {
    use super::PeerNames;

    #[test]
    fn shorter_names_clear_the_old_suffix_and_stop_at_nul() {
        let mut names = PeerNames::default();
        names.set_local_name([1; 16], [2; 32]);
        assert_eq!(names.short_name()[..15], [1; 15]);
        assert_eq!(names.short_name()[15], 0);
        assert_eq!(names.long_name()[..31], [2; 31]);
        assert_eq!(names.long_name()[31], 0);

        names.set_local_name([], [4, 0, 5]);
        assert_eq!(*names.short_name(), [0; 16]);
        assert_eq!(names.long_name()[0], 4);
        assert_eq!(names.long_name()[1..], [0; 31]);
    }

    #[test]
    fn exactly_full_fields_do_not_read_an_extra_unit() {
        let mut names = PeerNames::default();
        let past_end = || std::iter::from_fn(|| panic!("read past field limit"));
        names.set_local_name(
            [7; 15].into_iter().chain(past_end()),
            [8; 31].into_iter().chain(past_end()),
        );
        assert_eq!(&names.short_name()[14..], &[7, 0]);
        assert_eq!(&names.long_name()[30..], &[8, 0]);
    }

    #[test]
    fn truncation_counts_utf16_units() {
        let tag = format!("{}\u{1f680}", "a".repeat(14));
        let mut names = PeerNames::default();
        names.set_local_name(tag.encode_utf16(), tag.encode_utf16());
        assert_eq!(&names.short_name()[14..], &[0xd83d, 0]);
        assert_eq!(&names.long_name()[14..17], &[0xd83d, 0xde80, 0]);
    }
}
