//! How many reads run on threads of their own, whoever asked for them, so a
//! walk's picture and its next press wait for what the page still reads.
//!
//! A reader takes [`BeingRead::begin`] with it onto its thread and lets go of
//! it after it has sent its answer, or when it panics.

use std::sync::atomic::{AtomicUsize, Ordering};

static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// One read, from when it is asked for until its answer is sent.
pub(crate) struct BeingRead(());

impl BeingRead {
    pub(crate) fn begin() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for BeingRead {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How many run now.
#[cfg(test)]
pub(crate) fn running() -> usize {
    RUNNING.load(Ordering::SeqCst)
}
