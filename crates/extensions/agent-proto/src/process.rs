//! Other processes on Windows, where there is no `getppid` that changes, no
//! signal 0 and no process group: what a tool uses to end with the one that
//! started it, and to end everything a child started. The one copy is
//! host-shell's (docs/platform/host-shell/host-shell.md).

pub use host_shell::process::{Job, alive, ended};
