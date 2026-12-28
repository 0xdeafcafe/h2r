//! The folder the tag tree last picked, and what the side beside it shows for
//! it. The browser's Library has it without the gallery's pictures.

#[cfg(feature = "native")]
use super::ThumbCache;

/// Which of the side's three views is up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideView {
    /// Nothing is selected in the tag tree.
    Empty,
    /// A folder of the tree, by its path.
    Folder(String),
    /// A tag, by its address: its preview and fields.
    Tag(String),
}

impl SideView {
    /// The word the agent API says.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Folder(_) => "folder",
            Self::Tag(_) => "tag",
        }
    }
}

/// The side's state in the frame: the folder the tree last picked and the
/// thumbnails of its gallery.
#[derive(Default)]
pub struct TagsSide {
    /// The folder whose pictures the window last put on the GPU.
    #[cfg(feature = "native")]
    pub uploaded: Option<String>,
    /// The folder picked, and the tag in front of the chain when it was
    /// (the gallery gives way once another tag is in front).
    folder: Option<(String, Option<String>)>,
    #[cfg(feature = "native")]
    pub thumbs: ThumbCache,
}

impl TagsSide {
    /// A click on a folder of the tree, with the tag in front of the chain.
    pub fn pick_folder(&mut self, path: &str, front: Option<&str>) {
        #[cfg(feature = "native")]
        if self.folder.as_ref().is_none_or(|(p, _)| p != path) {
            self.thumbs.new_view();
        }
        self.folder = Some((path.to_owned(), front.map(str::to_owned)));
    }

    /// A tag was picked: the folder's gallery is done.
    pub fn clear_folder(&mut self) {
        if self.folder.take().is_some() {
            #[cfg(feature = "native")]
            self.thumbs.new_view();
        }
    }

    /// The folder the gallery shows for the tag in front of the chain: a
    /// folder picked while another tag was in front is dropped once that
    /// tag is not.
    pub fn settle(&mut self, front: Option<&str>) -> Option<&str> {
        if self.folder.as_ref().is_some_and(|(_, at)| at.as_deref() != front) {
            self.clear_folder();
        }
        self.folder.as_ref().map(|(p, _)| p.as_str())
    }

    /// The view for the tag in front of the chain (`front`), without
    /// dropping anything.
    pub fn view(&self, front: Option<&str>) -> SideView {
        match &self.folder {
            Some((path, at)) if at.as_deref() == front => SideView::Folder(path.clone()),
            _ => front.map_or(SideView::Empty, |a| SideView::Tag(a.to_owned())),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl crate::app::App {
    /// The address of the link in front of the chain: what the side compares a
    /// picked folder against.
    pub fn side_front(&self) -> Option<String> {
        self.frame.chain.current().map(|l| l.address.to_string())
    }
}
