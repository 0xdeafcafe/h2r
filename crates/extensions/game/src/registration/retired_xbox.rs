//! Desktop never enumerates the Xbox USB bus or starts the NV2A.
//! The operator-facing recovery table is in docs/recompiler/emit/retired-xbox.md.

use guest_layout::{
    entry::Ret,
    point_shapes,
    points::{Point, Sig},
};

pub(super) struct RetiredXbox;

struct Entry {
    point: Point,
    pop: u16,
    unavailable: u32,
}

impl Entry {
    const fn new(address: u32, name: &'static str, pop: u16, unavailable: u32) -> Self {
        Self {
            point: Point::new(
                name,
                address,
                Sig::Opaque,
                "docs/recompiler/emit/retired-xbox.md",
            ),
            pop,
            unavailable,
        }
    }

    fn answer(&self) -> Ret {
        logging::gap!(
            Ret::new(self.unavailable, self.pop),
            "retired Xbox entry {} ({:#010x}) is unavailable on desktop",
            self.point.name,
            self.point.base
        )
    }
}

impl hooks::Feature for RetiredXbox {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new("retired-xbox", "Unused Xbox hardware entries").always_on()
    }

    fn build(&self, b: &mut hooks::Builder<'_>) -> Result<(), hooks::BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        for entry in ENTRIES {
            b.replaces_guest_at(entry.point.base, entry.point.name);
            // A before hook alone requires an original at install time.
            b.raw().implement_async(
                &entry.point,
                "report unavailable Xbox hardware",
                move |_| Box::pin(async move { Ok(entry.answer()) }),
            );
        }
        Ok(())
    }
}

const DEVICE_NOT_CONNECTED: u32 = 0x48f;
const STATUS_DEVICE_NOT_CONNECTED: u32 = 0xc000_009d;

// Return widths follow the image's ret instructions. A void operation does
// nothing, a pointer or boolean yields null or false, and status APIs fail.
static ENTRIES: &[Entry] = &[
    Entry::new(0x003f_6520, "commonsetmultisamplemodeandscale", 4, 0),
    Entry::new(0x003f_9580, "swaprestoresurfaces", 0, 0),
    Entry::new(0x003f_9f00, "gpuscale", 12, 0),
    Entry::new(0x003f_eea0, "servicetimerinterrupt", 0, 0),
    Entry::new(0x0040_1690, "handleshadersnapshotopcode", 0, 0),
    Entry::new(0x0040_9c55, "mu_adddevice", 4, 0),
    Entry::new(0x0040_9d08, "mu_closeendpointcompletion", 8, 0),
    Entry::new(
        0x0040_9e96,
        "mu_createdeviceobject",
        12,
        STATUS_DEVICE_NOT_CONNECTED,
    ),
    Entry::new(0x0040_a09d, "xid_watchdogtimerproc", 16, 0),
    Entry::new(0x0040_a0ae, "xid_fremovedevicecomplete", 0, 0),
    Entry::new(0x0040_a13b, "xid_fopenendpoints", 0, 0),
    Entry::new(0x0040_a1e6, "xid_closeendpointstatemachine", 8, 0),
    Entry::new(0x0040_a297, "xid_newinterruptdata", 8, 0),
    Entry {
        point: point_shapes::XID_CLEAR_INPUT_STALL_COMPLETE,
        pop: 8,
        unavailable: 0,
    },
    Entry {
        point: point_shapes::XID_OUTPUT_COMPLETE,
        pop: 0,
        unavailable: 0,
    },
    Entry::new(0x0040_a480, "xid_clearoutputstallcomplete", 8, 0),
    Entry::new(
        0x0040_a4f7,
        "xid_fwaitforurb",
        4,
        STATUS_DEVICE_NOT_CONNECTED,
    ),
    Entry::new(0x0040_a544, "xid_enumkeyboardcomplete", 8, 0),
    Entry::new(0x0040_a5ce, "xid_enummousecomplete", 8, 0),
    Entry::new(0x0040_a689, "xid_outputcomplete", 8, 0),
    Entry::new(0x0040_a70d, "xid_enumkeyboard", 8, 0),
    Entry::new(0x0040_a798, "xid_enummouse", 8, 0),
    Entry::new(
        0x0040_a8f2,
        "xid_fsenddevicereport",
        0,
        DEVICE_NOT_CONNECTED,
    ),
    Entry::new(0x0040_aa20, "xid_enumlegacy1", 8, 0),
    Entry::new(0x0040_aafe, "xid_enumstage1", 8, 0),
    Entry::new(0x0040_abf2, "xid_fopendevice", 8, DEVICE_NOT_CONNECTED),
    Entry::new(0x0040_ae42, "xid_adddevice", 4, 0),
    Entry {
        point: point_shapes::USB_FIND_CHILD,
        pop: 4,
        unavailable: 0,
    },
    Entry::new(0x0040_b3c6, "insertchild", 4, 0),
    Entry::new(0x0040_b40e, "removechild", 4, 0),
    Entry::new(0x0040_c263, "free_device", 4, 0),
    Entry::new(0x0040_c295, "deviceconnected", 8, 0),
    Entry::new(0x0040_c428, "free_address", 0, 0),
    Entry::new(0x0040_c45c, "hub_busy", 0, 0),
    Entry::new(0x0040_c463, "hub_idle", 0, 0),
    Entry {
        point: point_shapes::USB_REMOVE_COMPLETE,
        pop: 0,
        unavailable: 0,
    },
    Entry::new(0x0040_c55c, "usbd_completedevicedisconnected", 4, 0),
    Entry::new(0x0040_c8b2, "addcomplete", 4, 0),
    Entry::new(0x0040_ca3e, "usbd_loadclassdriver", 4, 0),
    Entry::new(0x0040_cfec, "mu_mrbtimeout", 16, 0),
    Entry::new(0x0040_d027, "mu_fmrberrorhandler", 0, 0),
    Entry::new(0x0040_d12d, "mu_cswcompletion", 8, 0),
    Entry::new(0x0040_d1b1, "mu_fcswtransfer", 0, 0),
    Entry::new(0x0040_d23a, "mu_datacompletion", 8, 0),
    Entry::new(0x0040_d337, "mu_fdatatransfer", 0, 0),
    Entry::new(0x0040_d3fd, "mu_cbwcompletion", 8, 0),
    Entry::new(0x0040_d465, "mu_fcbwtransfer", 0, 0),
    Entry::new(0x0040_d50e, "mu_resetdevicecompletionroutine", 8, 0),
    Entry::new(0x0040_dd7a, "usbhub_relatchportspeed", 4, 0),
    Entry::new(0x0040_de0d, "usbhub_watchdogtimerproc", 16, 0),
    Entry::new(0x0040_dee1, "usbhub_portprocesschange", 4, 0),
    Entry::new(0x0040_e02f, "usbhub_removehubcomplete", 8, 0),
    Entry::new(0x0040_e092, "usbhub_disableresetport", 16, 0),
    Entry::new(0x0040_e179, "usbhub_removehubstage2", 8, 0),
    Entry::new(0x0040_e19b, "usbhub_removehubstage1", 4, 0),
    Entry::new(0x0040_e1cd, "usbhub_clearinterruptstallcomplete", 8, 0),
    Entry::new(0x0040_e25e, "usbhub_portstatuschange2", 8, 0),
    Entry::new(0x0040_e2b9, "usbhub_clearhubfeaturecomplete", 8, 0),
    Entry::new(0x0040_e364, "usbhub_changenotifycomplete", 8, 0),
    Entry::new(0x0040_e430, "usbhub_hubstatuschange", 8, 0),
    Entry::new(0x0040_e4f0, "usbhub_poweringports", 8, 0),
    Entry::new(0x0040_e55b, "usbhub_portstatuschange1", 4, 0),
    Entry::new(0x0040_e65e, "usbhub_relatchportspeedcomplete", 8, 0),
    Entry::new(0x0040_e6de, "usbhub_enumhubcomplete", 8, 0),
    Entry::new(0x0040_e789, "usbhub_enumhubstage2", 8, 0),
    Entry::new(0x0040_e805, "usbhub_enumhubstage1", 8, 0),
    Entry::new(0x0040_e92b, "usbhub_adddevice", 4, 0),
];

#[cfg(test)]
mod tests {
    use super::*;
    use hooks::Feature;

    #[test]
    #[ignore = "requires H2_XBE"]
    fn retired_xbox_entries_install_on_the_original_image() {
        let bytes = std::fs::read(std::env::var_os("H2_XBE").expect("H2_XBE")).unwrap();
        let image = runtime::load_xbe(&bytes).unwrap();
        let mut registry = hooks::Registry::new(hooks::Switches::parse("").unwrap());
        registry.add(&RetiredXbox).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let installed = plan.install(&image.runtime).unwrap();
        let mem = image.runtime.memory();
        for entry in ENTRIES {
            let at = entry.point.base;
            assert!(installed.placed.contains(&at), "{}", entry.point.name);
            assert_eq!(
                point_shapes::verify(&entry.point, at, &|address, buf| {
                    mem.read_bytes(address, buf, 1).is_ok()
                }),
                point_shapes::Verdict::Holds,
                "{}",
                entry.point.name
            );
        }
    }

    #[test]
    fn retired_xbox_entries_have_an_installed_answer_without_an_original() {
        let mut registry = hooks::Registry::new(hooks::Switches::parse("").unwrap());
        registry.add(&RetiredXbox).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let runtime = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let installed = plan.install(&runtime).unwrap();
        assert_eq!(plan.replaced_at.len(), ENTRIES.len());
        for entry in ENTRIES {
            let at = entry.point.base;
            assert!(installed.placed.contains(&at), "{}", entry.point.name);
            assert_eq!(plan.replaced_at[&at].1, RetiredXbox.manifest().id);
            let result = logging::gap::carry_on(|| entry.answer());
            assert_eq!(result, Ret::new(entry.unavailable, entry.pop));
        }
    }
}
