//! Published Forge map variants (docs/live/live-server/api/live-api.md,
//! "Map variants"; docs/extensions/forge/forge-map-variants-files.md, "Live").
//!
//! A map variant is a Forge document at the variant tier
//! (`forge_doc::ForgeDoc::check_variant`): scenario edits only, at most
//! 1 MiB. A signed-in account publishes one; the server parses it with
//! `forge-doc`'s validator, screens its name and description, and keeps its
//! canonical form under its own SHA-256 id in a server-signed
//! `ForgePublished` event on `forge-<id>`. A `ForgeDeleted` event on the
//! same stream takes it down. A preview picture is a content blob
//! (`PUT /v1/content/{sha256}`, PNG or JPEG, at most 512 KB) the event
//! names by hash. The projection below is rebuilt from the log on both
//! homes.
//!
//! A host whose lobby picks a variant Live lacks uploads it unlisted: it
//! answers by id and by the map it builds
//! (`GET /v1/map-variants/by-map/{map_id}`, how a joiner turns a session's
//! `MapId` into a document) and is in no list but its author's own, read
//! with their token, until someone lists it. An
//! account keeps others' listed variants in its own list with
//! `PUT /v1/map-variants/{id}/saved` (the site's Download).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use forge_doc::{Edit, ForgeDoc, Limits, Placement, Refusal};
use live_proto::map_variants::{
    self as wire, Author as WireAuthor, DELETED, Deleted, KINDS, MAX_DOCUMENT, MAX_PER_AUTHOR,
    MAX_PREVIEW, MAX_SAVED, MapVariant, MapVariantList, PUBLISHED, Published, SAVED, Saved, UNSAVED,
};
use live_proto::maps::MapId;
use live_proto::{Author, ErrorCode, Gamertag, Xuid, lxm, maps};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{ApiError, Live, conflict, forbidden, invalid, not_found};
use crate::content::gone;
use crate::dispatch::Subscriber;
use crate::http::{bearer, body_bytes};
use crate::store::{RecordedEvent, StoreError};

type ApiResult<T> = Result<T, ApiError>;

/// A request body: the document, possibly as a JSON string of itself,
/// with the envelope.
pub const MAX_BODY: usize = 2 * MAX_DOCUMENT + 4096;

// ---------- the projection ----------

#[derive(Debug, Clone)]
struct Kept {
    published: Published,
    created: String,
    deleted: bool,
    /// Deleted by somebody other than its author: an admin.
    taken_down: bool,
}

/// Every published map variant, by id.
#[derive(Debug, Default)]
pub struct MapVariantsState {
    by_id: BTreeMap<String, Kept>,
    /// Events on each variant's stream: the version the next append
    /// expects.
    versions: HashMap<String, u64>,
    /// Each author's ids, by publish, oldest first.
    by_author: HashMap<Xuid, Vec<String>>,
    /// Every id, by publish, oldest first.
    order: Vec<String>,
    /// The id of the variant that builds each map.
    by_map: HashMap<MapId, String>,
    /// The ids each account keeps in its list of others' variants, by
    /// save, oldest first.
    saved: HashMap<Xuid, Vec<String>>,
}

impl MapVariantsState {
    /// An author's variants that are not deleted.
    pub fn count_by(&self, author: Xuid) -> usize {
        self.by_author
            .get(&author)
            .into_iter()
            .flatten()
            .filter(|id| self.by_id.get(*id).is_some_and(|k| !k.deleted))
            .count()
    }

    /// A variant that is up, listed or not.
    fn live(&self, id: &str) -> Option<&Kept> {
        self.by_id.get(id).filter(|k| !k.deleted)
    }

    /// A variant the lists and the saves may have.
    fn listed(&self, id: &str) -> Option<&Kept> {
        self.live(id).filter(|k| !k.published.unlisted)
    }

    fn next_version(&self, id: &str) -> u64 {
        self.versions.get(&wire::stream(id)).copied().unwrap_or(0)
    }

    fn apply(&mut self, e: &RecordedEvent) {
        if !e.body.stream.starts_with(wire::STREAM_PREFIX) {
            return;
        }
        *self.versions.entry(e.body.stream.clone()).or_default() += 1;
        if e.body.kind == PUBLISHED {
            let Ok(p) = serde_json::from_value::<Published>(e.body.data.clone()) else {
                return;
            };
            // An unlisted variant may be published again, listed, by
            // whoever shares it.
            if let Some(k) = self.live(&p.id) {
                if !k.published.unlisted || p.unlisted {
                    return;
                }
                let before = k.published.author;
                if let Some(ids) = self.by_author.get_mut(&before) {
                    ids.retain(|i| *i != p.id);
                }
            }
            if let Some(map) = wire::map_id(&p.base, &p.id) {
                self.by_map.insert(map, p.id.clone());
            }
            let ids = self.by_author.entry(p.author).or_default();
            ids.retain(|i| *i != p.id);
            ids.push(p.id.clone());
            self.order.retain(|i| *i != p.id);
            self.order.push(p.id.clone());
            self.by_id.insert(
                p.id.clone(),
                Kept {
                    published: p,
                    created: e.body.at.clone(),
                    deleted: false,
                    taken_down: false,
                },
            );
        } else if e.body.kind == DELETED {
            let Ok(d) = serde_json::from_value::<Deleted>(e.body.data.clone()) else {
                return;
            };
            if let Some(k) = self.by_id.get_mut(&d.id) {
                k.deleted = true;
                k.taken_down = d.by != k.published.author;
            }
        } else if e.body.kind == SAVED || e.body.kind == UNSAVED {
            let Ok(d) = serde_json::from_value::<Saved>(e.body.data.clone()) else {
                return;
            };
            let ids = self.saved.entry(d.by).or_default();
            ids.retain(|i| *i != d.id);
            if e.body.kind == SAVED {
                ids.push(d.id);
            }
        }
    }
}

/// The published map variants' projection.
#[derive(Default)]
pub struct MapVariants {
    state: RwLock<MapVariantsState>,
}

impl MapVariants {
    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, MapVariantsState> {
        self.state.read().unwrap()
    }
}

impl Subscriber for MapVariants {
    fn name(&self) -> &str {
        "map-variants"
    }

    fn apply(&self, event: &RecordedEvent) {
        if KINDS.contains(&event.body.kind.as_str()) {
            self.state.write().unwrap().apply(event);
        }
    }
}

// ---------- checks ----------

/// What the document places and edits, by kind: each block's added
/// entries by its name, then `entry edits` and `forge edits`.
fn counts(doc: &ForgeDoc) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    for op in &doc.ops {
        let key = match &op.edit {
            Edit::Placement(Placement::Add { block, .. }) => block.name(),
            Edit::Entry(_) => "entry edits",
            Edit::Forge(_) => "forge edits",
            _ => continue,
        };
        *out.entry(key.to_owned()).or_default() += 1;
    }
    out
}

/// Whether player text is fit to list. A name and a description are held
/// to what a gamertag is: nothing that hides itself (zero-width and
/// direction-changing characters) and nothing that sends a player
/// elsewhere (a link), on top of `forge-doc`'s own limits. Taking one
/// down is an admin's `DELETE`, as for any published thing.
pub fn screen(what: &str, text: &str) -> Result<(), String> {
    let hidden = |c: char| {
        matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    if text.chars().any(hidden) {
        return Err(format!("the {what} holds a character that does not show"));
    }
    let lower = text.to_ascii_lowercase();
    if ["http://", "https://", "www."].iter().any(|l| lower.contains(l)) {
        return Err(format!("the {what} may not hold a link"));
    }
    Ok(())
}

fn refused(r: Refusal) -> ApiError {
    match r {
        Refusal::Limit { .. } => ApiError::new(ErrorCode::TooLarge, r.to_string()),
        r => invalid(r.to_string()),
    }
}

// ---------- the service ----------

impl Live {
    /// A signed-in account's `content.write` token.
    fn map_variant_author(&self, bearer: Option<&str>) -> ApiResult<(Author, Xuid)> {
        let author = self.authenticate(bearer, lxm::CONTENT_WRITE)?;
        let xuid = match &author {
            Author::Account { xuid, .. } => *xuid,
            _ => return Err(forbidden("only an account publishes a map variant")),
        };
        if self.catalog.read().uploads_off.contains(&xuid) {
            return Err(forbidden(
                "an admin has switched off uploads for this account",
            ));
        }
        self.rate_limit(&author, lxm::CONTENT_WRITE)?;
        Ok((author, xuid))
    }

    /// The preview picture `hash` names: stored content, a PNG or JPEG of
    /// at most [`MAX_PREVIEW`] bytes.
    async fn check_preview(&self, hash: &str) -> ApiResult<()> {
        let (_, bytes) = self
            .content(hash)
            .await
            .map_err(|_| invalid(format!("the preview {hash} is not stored content: PUT it to /v1/content first")))?;
        if bytes.len() > MAX_PREVIEW {
            return Err(ApiError::new(
                ErrorCode::TooLarge,
                format!("a preview picture is at most {} KB", MAX_PREVIEW / 1024),
            ));
        }
        match maps::image_type(&bytes) {
            Some("image/png" | "image/jpeg") => Ok(()),
            _ => Err(invalid("a preview picture is a PNG or JPEG")),
        }
    }

    /// Publishes a document as `xuid`, `unlisted` for a lobby's members
    /// alone. Returns the variant and whether this request published it: a
    /// document already published is returned as it is, unless it is
    /// unlisted and this lists it. One an admin took down only an admin
    /// publishes again.
    pub async fn publish_map_variant(
        &self,
        xuid: Xuid,
        document: &[u8],
        preview: Option<&str>,
        unlisted: bool,
    ) -> ApiResult<(MapVariant, bool)> {
        if document.len() > MAX_DOCUMENT {
            return Err(ApiError::new(
                ErrorCode::TooLarge,
                format!("a map variant is at most {} KiB", MAX_DOCUMENT / 1024),
            ));
        }
        let doc = ForgeDoc::from_bytes(document, &Limits::default()).map_err(refused)?;
        doc.check_variant().map_err(refused)?;
        screen("name", &doc.title).map_err(invalid)?;
        screen("description", &doc.description).map_err(invalid)?;
        let id = doc.id().map_err(refused)?.to_string();
        let text = doc.canonical_json().map_err(refused)?;
        if text.len() > MAX_DOCUMENT {
            return Err(ApiError::new(
                ErrorCode::TooLarge,
                format!("a map variant is at most {} KiB", MAX_DOCUMENT / 1024),
            ));
        }
        if let Some(p) = preview {
            if !wire::valid_id(p) {
                return Err(invalid("preview is a SHA-256 in lowercase hex"));
            }
            self.check_preview(p).await?;
        }
        let _guard = self.map_variant_writes.lock().await;
        if let Some(v) = self.published_map_variant(&id)
            && (!v.unlisted || unlisted)
        {
            return Ok((v, false));
        }
        let admin = self.admins.is_admin_xuid(xuid, &self.model.read());
        let expect = {
            let s = self.map_variants.read();
            // A lobby uploads its host's pick by itself, which would put a
            // variant an admin took down back up.
            if !admin && s.by_id.get(&id).is_some_and(|k| k.taken_down) {
                return Err(gone(format!("{} was taken down by an admin", doc.title)));
            }
            // Listing one's own unlisted variant adds none.
            let own = s.live(&id).is_some_and(|k| k.published.author == xuid);
            if !own && s.count_by(xuid) >= MAX_PER_AUTHOR {
                return Err(conflict(format!(
                    "an account publishes at most {MAX_PER_AUTHOR} map variants"
                )));
            }
            s.next_version(&id)
        };
        let data = Published {
            id: id.clone(),
            author: xuid,
            base_map: doc.base.map.clone(),
            base: doc.base.sha256.to_string(),
            name: doc.title.clone(),
            description: doc.description.clone(),
            tier: doc.tier().name().to_owned(),
            counts: counts(&doc),
            document: text,
            preview: preview.map(str::to_owned),
            unlisted,
        };
        let stream = wire::stream(&id);
        let event = self.server_event(
            stream.clone(),
            PUBLISHED,
            serde_json::to_value(data).expect("serializes"),
        );
        match self.store.append(vec![event], &[(stream, expect)]).await {
            Ok(recorded) => self.wait_applied(recorded[0].position).await?,
            // Another server on the log wrote this stream first: its
            // variant is the answer, if it is what this asked for.
            Err(StoreError::Conflict { .. }) => {
                self.wait_applied(self.store.head().await?).await?;
                return match self.published_map_variant(&id) {
                    Some(v) if !v.unlisted || unlisted => Ok((v, false)),
                    _ => Err(conflict("the map variant changed; try again")),
                };
            }
            Err(e) => return Err(e.into()),
        }
        self.published_map_variant(&id)
            .map(|v| (v, true))
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the map variant is not yet readable"))
    }

    fn map_variant_view(&self, k: &Kept) -> MapVariant {
        let p = &k.published;
        let base = p.base.parse().unwrap_or(maps::Sha256([0; 32]));
        let id = p.id.parse().unwrap_or(maps::Sha256([0; 32]));
        MapVariant {
            id: p.id.clone(),
            map_id: MapId::forge(base, id),
            name: p.name.clone(),
            description: p.description.clone(),
            author: WireAuthor {
                xuid: p.author,
                gamertag: self.who_is(p.author).gamertag,
            },
            base_map: p.base_map.clone(),
            base: p.base.clone(),
            tier: p.tier.clone(),
            counts: p.counts.clone(),
            created: k.created.clone(),
            document_url: format!("/v1/map-variants/{}/document", p.id),
            preview_url: p.preview.as_ref().map(|h| format!("/v1/content/{h}")),
            unlisted: p.unlisted,
        }
    }

    /// `GET /v1/map-variants/{id}`: a variant that is not deleted.
    pub fn published_map_variant(&self, id: &str) -> Option<MapVariant> {
        let s = self.map_variants.read();
        Some(self.map_variant_view(s.live(id)?))
    }

    /// `GET /v1/map-variants/by-map/{map_id}`: the variant that builds the
    /// map a session or a playlist entry names, listed or not.
    pub fn map_variant_of(&self, map: &MapId) -> Option<MapVariant> {
        let s = self.map_variants.read();
        Some(self.map_variant_view(s.live(s.by_map.get(map)?)?))
    }

    /// The name of the variant that built `map` and was taken down.
    fn taken_down(&self, map: &MapId) -> Option<String> {
        let s = self.map_variants.read();
        let k = s.by_id.get(s.by_map.get(map)?)?;
        k.deleted.then(|| k.published.name.clone())
    }

    /// The canonical document of a variant that is not deleted.
    pub fn map_variant_document(&self, id: &str) -> Option<String> {
        let s = self.map_variants.read();
        Some(s.live(id)?.published.document.clone())
    }

    /// `GET /v1/map-variants`: the listed variants `of` picks, newest first.
    pub fn map_variants_of(&self, of: &ListQuery) -> MapVariantList {
        let s = self.map_variants.read();
        let items = s
            .order
            .iter()
            .rev()
            .filter_map(|id| s.listed(id))
            .filter(|k| of.takes(&k.published))
            .take(MAX_LISTED)
            .map(|k| self.map_variant_view(k))
            .collect();
        MapVariantList { items }
    }

    /// `GET /v1/accounts/{who}/map-variants`: an account's list, its own
    /// variants newest first, then the ones it saved, the last saved first.
    /// `who` is a gamertag or a 16-digit XUID. Its unlisted ones are there
    /// only when `caller` is that account, which can delete them.
    pub fn map_variants_by(&self, who: &str, caller: Option<Xuid>) -> ApiResult<MapVariantList> {
        let xuid = match Xuid::parse(who) {
            Ok(x) if who.len() == 16 => x,
            _ => {
                let tag = Gamertag::new(who).map_err(|_| not_found("no such account"))?;
                self.model
                    .read()
                    .account_by_tag(&tag)
                    .map(|a| a.xuid)
                    .ok_or_else(|| not_found("no such account"))?
            }
        };
        let s = self.map_variants.read();
        let newest = |ids: &HashMap<Xuid, Vec<String>>| -> Vec<String> {
            ids.get(&xuid).into_iter().flatten().rev().cloned().collect()
        };
        let own = newest(&s.by_author);
        let saved = newest(&s.saved).into_iter().filter(|id| !own.contains(id));
        let items = own
            .iter()
            .cloned()
            .chain(saved)
            .filter_map(|id| s.live(&id))
            .filter(|k| !k.published.unlisted || (caller == Some(xuid) && k.published.author == xuid))
            .map(|k| self.map_variant_view(k))
            .collect();
        Ok(MapVariantList { items })
    }

    /// `PUT` and `DELETE /v1/map-variants/{id}/saved`: puts a listed
    /// variant in the account's own list, or takes it out. The author's own
    /// is in its list already, so saving it writes nothing.
    pub async fn save_map_variant(&self, bearer: Option<&str>, id: &str, save: bool) -> ApiResult<()> {
        let (_, xuid) = self.map_variant_author(bearer)?;
        let _guard = self.map_variant_writes.lock().await;
        let expect = {
            let s = self.map_variants.read();
            let kept = s.saved.get(&xuid).is_some_and(|ids| ids.iter().any(|i| i == id));
            if save {
                let k = s
                    .listed(id)
                    .ok_or_else(|| not_found("no such map variant"))?;
                if kept || k.published.author == xuid {
                    return Ok(());
                }
                let up = |ids: &Vec<String>| ids.iter().filter(|i| s.listed(i).is_some()).count();
                if s.saved.get(&xuid).map_or(0, up) >= MAX_SAVED {
                    return Err(conflict(format!(
                        "an account keeps at most {MAX_SAVED} map variants of others"
                    )));
                }
            } else if !kept {
                return Ok(());
            }
            s.next_version(id)
        };
        let stream = wire::stream(id);
        let event = self.server_event(
            stream.clone(),
            if save { SAVED } else { UNSAVED },
            serde_json::to_value(Saved {
                id: id.to_string(),
                by: xuid,
            })
            .expect("serializes"),
        );
        match self.store.append(vec![event], &[(stream, expect)]).await {
            Ok(recorded) => self.wait_applied(recorded[0].position).await,
            Err(StoreError::Conflict { .. }) => Err(conflict("the map variant changed; try again")),
            Err(e) => Err(e.into()),
        }
    }

    /// `DELETE /v1/map-variants/{id}`: its author, or an admin, takes it
    /// down.
    pub async fn delete_map_variant(&self, bearer: Option<&str>, id: &str) -> ApiResult<()> {
        let (author, xuid) = self.map_variant_author(bearer)?;
        let _guard = self.map_variant_writes.lock().await;
        let expect = {
            let s = self.map_variants.read();
            let k = s
                .live(id)
                .ok_or_else(|| not_found("no such map variant"))?;
            if k.published.author != xuid && crate::admin::require_admin(self, &author).is_err() {
                return Err(forbidden("only its author deletes a map variant"));
            }
            s.next_version(id)
        };
        let stream = wire::stream(id);
        let event = self.server_event(
            stream.clone(),
            DELETED,
            serde_json::to_value(Deleted {
                id: id.to_string(),
                by: xuid,
            })
            .expect("serializes"),
        );
        match self.store.append(vec![event], &[(stream, expect)]).await {
            Ok(recorded) => self.wait_applied(recorded[0].position).await,
            Err(StoreError::Conflict { .. }) => Err(conflict("the map variant changed; try again")),
            Err(e) => Err(e.into()),
        }
    }
}

// ---------- route handlers ----------

type Shared = State<Arc<Live>>;

#[derive(Debug, Deserialize)]
struct PublishBody {
    /// The Forge document, as an object or a string of it.
    document: Value,
    /// The content hash of a preview picture already uploaded.
    #[serde(default)]
    preview: Option<String>,
    /// Kept for a lobby's members, in no list.
    #[serde(default)]
    unlisted: bool,
}

async fn post_publish(
    State(live): Shared,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let bytes = body_bytes(body)?;
    let b: PublishBody =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    let (_, xuid) = live.map_variant_author(bearer(&headers))?;
    let text = match b.document {
        Value::String(s) => s,
        other => other.to_string(),
    };
    let (v, new) = live
        .publish_map_variant(xuid, text.as_bytes(), b.preview.as_deref(), b.unlisted)
        .await?;
    let status = if new { StatusCode::CREATED } else { StatusCode::OK };
    Ok(crate::http::json(status, &v))
}

/// The most variants `GET /v1/map-variants` answers.
pub const MAX_LISTED: usize = 500;

/// `GET /v1/map-variants`'s filters: every map's variants without one.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// The base map's SHA-256: the variants an installed map can build.
    base: Option<String>,
    /// The base map's name (`lockout`), of any release of it.
    map: Option<String>,
}

impl ListQuery {
    fn takes(&self, p: &Published) -> bool {
        self.base.as_ref().is_none_or(|b| *b == p.base)
            && self
                .map
                .as_ref()
                .is_none_or(|m| m.eq_ignore_ascii_case(&p.base_map))
    }
}

async fn get_list(
    State(live): Shared,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    if q.base.as_ref().is_some_and(|b| !wire::valid_id(b)) {
        return Err(invalid("?base= is the base map's SHA-256, lowercase hex"));
    }
    Ok(crate::http::json(StatusCode::OK, &live.map_variants_of(&q)))
}

fn id_param(id: &str) -> ApiResult<&str> {
    if wire::valid_id(id) {
        Ok(id)
    } else {
        Err(not_found("no such map variant"))
    }
}

async fn get_one(
    State(live): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let v = live
        .published_map_variant(id_param(&id)?)
        .ok_or_else(|| not_found("no such map variant"))?;
    Ok(crate::http::json(StatusCode::OK, &v))
}

async fn get_by_map(
    State(live): Shared,
    headers: HeaderMap,
    Path(map): Path<String>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let unknown = || not_found("no map variant builds that map");
    let map = map.parse::<MapId>().map_err(|_| unknown())?;
    let v = live.map_variant_of(&map).ok_or_else(|| match live.taken_down(&map) {
        // What a member is told: `variant_missing`.
        Some(name) => gone(format!("{name} is not available.")),
        None => unknown(),
    })?;
    Ok(crate::http::json(StatusCode::OK, &v))
}

async fn put_saved(
    State(live): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    live.save_map_variant(bearer(&headers), id_param(&id)?, true).await?;
    Ok(crate::http::json(StatusCode::OK, &json!({"saved": true, "id": id})))
}

async fn delete_saved(
    State(live): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    live.save_map_variant(bearer(&headers), id_param(&id)?, false).await?;
    Ok(crate::http::json(StatusCode::OK, &json!({"saved": false, "id": id})))
}

/// The document: the canonical bytes its id hashes (without `expect`).
/// Not kept by shared caches, so a delete takes it down at once.
async fn get_document(
    State(live): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let text = live
        .map_variant_document(id_param(&id)?)
        .ok_or_else(|| not_found("no such map variant"))?;
    let mut resp = text.into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(resp)
}

async fn delete_one(
    State(live): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    live.delete_map_variant(bearer(&headers), id_param(&id)?).await?;
    Ok(crate::http::json(StatusCode::OK, &json!({"ok": true, "id": id})))
}

/// An account's map variants: what the game fetches into `live/` at
/// sign-in.
async fn get_account_list(
    State(live): Shared,
    headers: HeaderMap,
    Path(gamertag): Path<String>,
) -> ApiResult<Response> {
    let caller = live.read_caller(bearer(&headers))?;
    Ok(crate::http::json(StatusCode::OK, &live.map_variants_by(gamertag.trim(), caller)?))
}

/// The map variant routes, with their own body cap.
pub(crate) fn routes() -> Router<Arc<Live>> {
    Router::new()
        .route("/v1/map-variants", get(get_list).post(post_publish))
        .route("/v1/map-variants/{id}", get(get_one).delete(delete_one))
        .route("/v1/map-variants/by-map/{map_id}", get(get_by_map))
        .route("/v1/map-variants/{id}/document", get(get_document))
        .route("/v1/map-variants/{id}/saved", put(put_saved).delete(delete_saved))
        .route("/v1/accounts/{gamertag}/map-variants", get(get_account_list))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_hides_or_links_is_screened() {
        assert!(screen("name", "Castle Siege").is_ok());
        assert!(screen("description", "Hold the keep.\nNo camping.").is_ok());
        assert!(screen("name", "Cas\u{200B}tle").is_err());
        assert!(screen("name", "gnp\u{202E}").is_err());
        assert!(screen("description", "see HTTPS://example.net").is_err());
        assert!(screen("description", "visit www.example.net").is_err());
    }
}
