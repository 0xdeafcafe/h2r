//! The `package.*` calls the Package page makes, by the agent API's names.
//! The browser's Studio has no socket and none of `studio-proto`.

pub const PACKAGE_NEW: &str = "package.new";
pub const PACKAGE_SET: &str = "package.set";
pub const PACKAGE_PATCH_ADD: &str = "package.patch.add";
pub const PACKAGE_ITEM_REMOVE: &str = "package.item.remove";
pub const PACKAGE_TARGET: &str = "package.target";
pub const PACKAGE_ENABLE: &str = "package.enable";
pub const PACKAGE_CHECK: &str = "package.check";
pub const PACKAGE_BUILD: &str = "package.build";
pub const PACKAGE_EXPORT: &str = "package.export";
pub const PACKAGE_PICTURE: &str = "package.picture";
pub const PACKAGE_PLAY: &str = "package.play";

#[cfg(all(test, feature = "native"))]
mod tests {
    use studio_proto::method as api;

    #[test]
    fn they_are_the_agent_apis() {
        let ours = [
            (super::PACKAGE_NEW, api::PACKAGE_NEW),
            (super::PACKAGE_SET, api::PACKAGE_SET),
            (super::PACKAGE_PATCH_ADD, api::PACKAGE_PATCH_ADD),
            (super::PACKAGE_ITEM_REMOVE, api::PACKAGE_ITEM_REMOVE),
            (super::PACKAGE_TARGET, api::PACKAGE_TARGET),
            (super::PACKAGE_ENABLE, api::PACKAGE_ENABLE),
            (super::PACKAGE_CHECK, api::PACKAGE_CHECK),
            (super::PACKAGE_BUILD, api::PACKAGE_BUILD),
            (super::PACKAGE_EXPORT, api::PACKAGE_EXPORT),
            (super::PACKAGE_PICTURE, api::PACKAGE_PICTURE),
            (super::PACKAGE_PLAY, api::PACKAGE_PLAY),
        ];
        for (ours, api) in ours {
            assert_eq!(ours, api);
        }
    }
}
