//! Shared by the Mac packer and the device at launch. Keep game runtime
//! dependencies in h2host so packaging only builds the image generator.
pub mod layout;
pub mod maps;

/// Both ends use the complete guest image with the same instruction
/// boundaries. No game or graphics registration runs on the build host.
pub fn register_image_entries() {
    recomp::register_retail_entries(guest_layout::points::image_entries());
    recomp::prune::register_full_image();
}

#[cfg(test)]
mod tests {
    #[test]
    fn boot_registration_preserves_the_device_stamp() {
        super::register_image_entries();
        let entries = guest_layout::points::image_entries().collect::<Vec<_>>();
        assert_eq!(recomp::retail_entries(), Some(entries.as_slice()));
        let stamp = recomp::build_stamp(b"device disc");

        // Boot re-registers the same sites and supplies the desktop registry.
        recomp::register_retail_entries(entries);
        recomp::register_lift_replaced(|| panic!("device boot requested desktop pruning"));
        super::register_image_entries();
        assert_eq!(stamp, recomp::build_stamp(b"device disc"));
        assert_ne!(stamp, recomp::build_stamp(b"different disc"));
    }
}
