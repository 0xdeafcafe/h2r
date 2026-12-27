//! An item of a package, open before any map holds the tag it makes: a tag,
//! a picture, and in h2studio a sound, a model and a grip as well.

use std::path::Path;

use ::workspace::{Loaded, added_tag};
use content::package::Kind as ItemKind;
use tags::defs::{fourcc_text, parse_fourcc};
use tags::repo::TagKey;

#[cfg(feature = "native")]
use super::audition::Clip;
use super::into_package::package_dir;
use super::{App, Doc};

/// The id of a tag.
pub fn tag_id(key: &TagKey) -> String {
    format!("tag:{}:{}", fourcc_text(key.group), key.path)
}

/// The tag `<group>:<path>` names.
pub(crate) fn group_ref(text: &str) -> Option<TagKey> {
    let (g, path) = text.split_once(':')?;
    Some(TagKey::new(parse_fourcc(g)?, path.replace('/', "\\")))
}

/// What an item of a package is shown as.
pub(crate) enum SourceView {
    Tag(String),
    #[cfg(feature = "native")]
    Sound { clip: Clip, peaks: Vec<[i16; 2]> },
    #[cfg(feature = "native")]
    Model(content_kit::mesh::Mesh),
    /// A picture, by its PNG in the package (`app::own_picture`).
    Picture(String),
    #[cfg(feature = "native")]
    VrGrip(Box<super::assets::vr_grip::GripSource>),
    #[cfg(feature = "native")]
    CampaignEvolved { scan: u64, container: String, name: String, metadata: serde_json::Value },
}

/// An item of a package, open as a document of its own.
pub(crate) struct SourceAsset {
    pub id: String,
    pub package: String,
    pub key: Option<TagKey>,
    pub view: SourceView,
}

impl SourceAsset {
    pub fn asset(&self) -> String {
        self.key.as_ref().map_or_else(|| self.id.clone(), tag_id)
    }

    pub fn title(&self) -> &str {
        match &self.view {
            #[cfg(feature = "native")]
            SourceView::VrGrip(grip) => grip.source_name(),
            #[cfg(feature = "native")]
            SourceView::CampaignEvolved { name, .. } => name.rsplit('/').next().unwrap_or(name),
            SourceView::Picture(_) => self.key.as_ref().map_or("", |key| key.path.rsplit('\\').next().unwrap_or("")),
            #[cfg(feature = "native")]
            SourceView::Sound { .. } | SourceView::Model(_) => self.key.as_ref().map_or("", |key| key.path.as_str()),
            SourceView::Tag(_) => self.key.as_ref().map_or("", |key| key.path.as_str()),
        }
    }
}

/// Item `index` of the local package `package`, read for its tab. None when
/// the item opens as nothing, or its file did not read.
pub(crate) fn source_asset(data: &Path, package: &str, index: usize) -> Option<SourceAsset> {
    let dir = package_dir(data, package).ok()?;
    let loaded = Loaded::from_dir(&dir).ok()?;
    let item = loaded.package.manifest.items.get(index)?;
    let key = added_tag(item)?;
    let bytes = loaded.files.get(item.source.as_ref()?)?;
    let view = match item.kind {
        ItemKind::Tag => SourceView::Tag(std::str::from_utf8(bytes).ok()?.to_owned()),
        #[cfg(feature = "native")]
        ItemKind::Sound => {
            let clip = ::workspace::import::read_wav(bytes).ok()?;
            let clip = Clip {
                rate: clip.rate,
                channels: clip.channels,
                pcm: clip.pcm.into(),
            };
            let peaks = clip.peaks(512);
            SourceView::Sound { clip, peaks }
        }
        #[cfg(feature = "native")]
        ItemKind::Model => {
            let source = content_kit::source::parse(std::str::from_utf8(bytes).ok()?).ok()?;
            SourceView::Model(content_kit::mesh::build(&source).ok()?)
        }
        ItemKind::Bitmap => {
            ::workspace::decode_png(bytes).ok()?;
            SourceView::Picture(item.source.clone()?)
        }
        _ => return None,
    };
    Some(SourceAsset {
        id: format!("item:{package}:{index}"),
        package: package.into(),
        key: Some(key),
        view,
    })
}

impl App {
    /// What document `doc` shows, when it is an item of a package.
    pub(crate) fn source_asset(&self, doc: Doc) -> Option<&SourceAsset> {
        let Doc::SourceAsset(index) = doc else {
            return None;
        };
        self.source_assets.get(index)?.as_ref()
    }

    /// Keeps `source` among the open ones, in the place of the one it was
    /// read again of. Its document.
    pub(super) fn hold_source_asset(&mut self, source: SourceAsset) -> Doc {
        let open = self.source_assets.iter().position(|s| s.as_ref().is_some_and(|s| s.id == source.id));
        let at = open.unwrap_or_else(|| {
            self.source_assets.push(None);
            self.source_assets.len() - 1
        });
        self.source_assets[at] = Some(source);
        Doc::SourceAsset(at)
    }
}
