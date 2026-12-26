# Xbox entries outside the desktop call graph

Status: Built for the desktop boot profiles.
Code: `crates/extensions/game/src/registration/retired_xbox.rs` and `crates/recompiler/analyze/src/prune.rs`.
Tests: `retired_xbox_entries_have_an_installed_answer_without_an_original` and `numeric_slots_do_not_discard_real_pointers_to_the_same_function`.

Desktop input bypasses USB bus enumeration through the overrides in
`crates/platform/xapi/src/register.rs`. The headset transport ends at
`crates/platform/voice/src/hle.rs`. Chat, mail and their codecs still run.
Display setup ends at `crates/engine/render-bridge/src/guest_entries.rs`.
The XDK export addresses in the image's library records describe the
library. They do not register callbacks.

Each row in `ENTRIES` declares a replacement with `replaces_guest_at`
and installs a named gap. An unexpected call logs once and returns the
entry's unavailable result with its argument cleanup. The test setting
for [gaps](../../runtime/switches.md) makes that call panic.

To restore an entry, remove its row from `ENTRIES`, which removes both
the gap and the replacement declaration. Connect the caller in the last
column, restore any dependencies it uses and rebuild the image. Verify
the resulting calls with the [pruning checks](lift-pruning.md).
All addresses below are hexadecimal.

## contsig

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `002d2f6d` | `xloadcontentsignatureswithfilename` | contsig | Load a content signature file | Only wrapper 2d30d5 calls it. Slots 584ecc and 584ed4 describe exports | Remove the entry and reconnect signature I/O |
| `002d3100` | `xclosecontentsignatures` | contsig | Close the signature handle | Only library record 584edc refers to it | Remove the entry and reconnect signature I/O |

## hawk2

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `004104a8` | `hawkadddevice` | hawk2 | Attach a headset | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `00410646` | `setsamplerate` | hawk2 | Set headset sample rate | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `00410755` | `setagc` | hawk2 | Set automatic gain control | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `0041088c` | `allocatestreamingresources` | hawk2 | Allocate headset stream buffers | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `004109de` | `programtransfer` | hawk2 | Program a headset USB transfer | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `004110c7` | `closeendpointcomplete` | hawk2 | Finish closing a headset endpoint | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `00411173` | `closeendpoint` | hawk2 | Close a headset endpoint | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |
| `00411295` | `hawkremovedevice` | hawk2 | Detach a headset | Native headset creation, processing and release bypass USB streaming. No hub enumeration | Remove the entry and reconnect headset USB transport |

## hub

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `0040dd7a` | `usbhub_relatchportspeed` | hub | Latch the port speed again | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040de0d` | `usbhub_watchdogtimerproc` | hub | Handle a hub timeout | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040dee1` | `usbhub_portprocesschange` | hub | Process a port change | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e02f` | `usbhub_removehubcomplete` | hub | Finish removing a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e092` | `usbhub_disableresetport` | hub | Disable or reset a hub port | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e179` | `usbhub_removehubstage2` | hub | Continue removing a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e19b` | `usbhub_removehubstage1` | hub | Begin removing a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e1cd` | `usbhub_clearinterruptstallcomplete` | hub | Finish clearing an interrupt stall | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e25e` | `usbhub_portstatuschange2` | hub | Continue processing port status | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e2b9` | `usbhub_clearhubfeaturecomplete` | hub | Finish clearing a hub feature | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e364` | `usbhub_changenotifycomplete` | hub | Finish a hub change notification | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e430` | `usbhub_hubstatuschange` | hub | Process hub status | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e4f0` | `usbhub_poweringports` | hub | Power the hub ports | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e55b` | `usbhub_portstatuschange1` | hub | Read port status | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e65e` | `usbhub_relatchportspeedcomplete` | hub | Finish latching the port speed | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e6de` | `usbhub_enumhubcomplete` | hub | Finish enumerating a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e789` | `usbhub_enumhubstage2` | hub | Continue enumerating a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e805` | `usbhub_enumhubstage1` | hub | Begin enumerating a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040e92b` | `usbhub_adddevice` | hub | Attach a hub | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |

## mpintr

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `003feea0` | `servicetimerinterrupt` | mpintr | Service a GPU timer interrupt | CreateDevice override prevents NV2A timer setup via 3fbc10 and 3fe005 | Remove the entry and reconnect NV2A setup |

## mrb

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `0040cfec` | `mu_mrbtimeout` | mrb | Time out a storage request | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d027` | `mu_fmrberrorhandler` | mrb | Handle a storage request error | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d12d` | `mu_cswcompletion` | mrb | Finish reading command status | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d1b1` | `mu_fcswtransfer` | mrb | Transfer command status | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d23a` | `mu_datacompletion` | mrb | Finish a data transfer | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d337` | `mu_fdatatransfer` | mrb | Transfer storage data | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d3fd` | `mu_cbwcompletion` | mrb | Finish sending a command | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d465` | `mu_fcbwtransfer` | mrb | Send a command block | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `0040d50e` | `mu_resetdevicecompletionroutine` | mrb | Finish resetting a memory unit | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |

## mu

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `00409c55` | `mu_adddevice` | mu | Attach a memory unit | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `00409d08` | `mu_closeendpointcompletion` | mu | Finish closing a memory unit endpoint | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |
| `00409e96` | `mu_createdeviceobject` | mu | Create a memory unit device | XReadMUMetaData override at 41136f bypasses 409e96 and USB enumeration is off | Remove the entry and reconnect USB enumeration |

## present

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `003f9580` | `swaprestoresurfaces` | present | Restore swap surfaces | CreateDevice override prevents NV2A interrupts through 3ff240 | Remove the entry and reconnect NV2A setup |
| `003f9f00` | `gpuscale` | present | Scale the display surface | CreateDevice override prevents NV2A interrupts through 3ff240 | Remove the entry and reconnect NV2A setup |

## shadersnapshot

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `00401690` | `handleshadersnapshotopcode` | shadersnapshot | Decode a shader snapshot command | CreateDevice override prevents NV2A interrupts through 3ff240 | Remove the entry and reconnect NV2A setup |

## state

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `003f6520` | `commonsetmultisamplemodeandscale` | state | Set multisampling and scaling | Render bridge handles 3f5a60, 3f5a90 and 3f7870 | Remove the entry and reconnect NV2A setup |

## tree

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `0040c263` | `free_device` | tree | Return the device to the free list | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c295` | `deviceconnected` | tree | Notify the bus of a new device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c428` | `free_address` | tree | Release a bus address | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c45c` | `hub_busy` | tree | Mark the hub busy | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c463` | `hub_idle` | tree | Mark the hub idle | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c4e6` | `remove_complete` | tree | Finish removing the device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c55c` | `usbd_completedevicedisconnected` | tree | Finish disconnecting a device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040c8b2` | `addcomplete` | tree | Finish attaching a device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040ca3e` | `usbd_loadclassdriver` | tree | Load a USB class driver | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |

## usbdev

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `0040b395` | `findchild` | usbdev | Find a child device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040b3c6` | `insertchild` | usbdev | Link a child device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040b40e` | `removechild` | usbdev | Unlink a child device | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |

## xid

| Address | Symbol | Module | Operation | Why desktop bypasses it | Restore |
|---|---|---|---|---|---|
| `0040a09d` | `xid_watchdogtimerproc` | xid | Handle a controller timeout | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a0ae` | `xid_fremovedevicecomplete` | xid | Finish removing a controller | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a13b` | `xid_fopenendpoints` | xid | Open controller endpoints | XInputOpen and GetCapabilities overrides bypass 409932 and 409994 | Remove the entry and reconnect USB enumeration |
| `0040a1e6` | `xid_closeendpointstatemachine` | xid | Advance endpoint closure | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a297` | `xid_newinterruptdata` | xid | Accept interrupt data | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a353` | `xid_clearinputstallcomplete` | xid | Finish clearing an input stall | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a453` | `xid_foutputcomplete1` | xid | Finish an output transfer | XInputSetState override at 409bdf bypasses report submission | Remove the entry and reconnect USB enumeration |
| `0040a480` | `xid_clearoutputstallcomplete` | xid | Finish clearing an output stall | XInputSetState override at 409bdf bypasses report submission | Remove the entry and reconnect USB enumeration |
| `0040a4f7` | `xid_fwaitforurb` | xid | Wait for a USB request | XInputOpen and GetCapabilities overrides bypass 409932 and 409994 | Remove the entry and reconnect USB enumeration |
| `0040a544` | `xid_enumkeyboardcomplete` | xid | Finish keyboard enumeration | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a5ce` | `xid_enummousecomplete` | xid | Finish mouse enumeration | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a689` | `xid_outputcomplete` | xid | Handle output completion | XInputSetState override at 409bdf bypasses report submission | Remove the entry and reconnect USB enumeration |
| `0040a70d` | `xid_enumkeyboard` | xid | Enumerate a keyboard | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a798` | `xid_enummouse` | xid | Enumerate a mouse | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040a8f2` | `xid_fsenddevicereport` | xid | Send a controller report | XInputSetState override at 409bdf bypasses report submission | Remove the entry and reconnect USB enumeration |
| `0040aa20` | `xid_enumlegacy1` | xid | Enumerate a legacy controller | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040aafe` | `xid_enumstage1` | xid | Begin controller enumeration | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
| `0040abf2` | `xid_fopendevice` | xid | Open a controller | XInputOpen and GetCapabilities overrides bypass 409932 and 409994 | Remove the entry and reconnect USB enumeration |
| `0040ae42` | `xid_adddevice` | xid | Attach a controller | XInitDevices override bypasses bus startup at 4090db | Remove the entry and reconnect USB enumeration |
