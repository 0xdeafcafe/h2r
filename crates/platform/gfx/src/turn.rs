//! The device's turn: the render thread's command-buffer finish and submit
//! and the window's present go through the device one at a time
//! (docs/platform/gfx/graphics.md, "The device's turn").
//!
//! wgpu-core holds the device's snatch lock (a `parking_lot` `RwLock`) for
//! reading through the whole of `CommandEncoder::finish`, where a frame's
//! passes are encoded, and takes it for writing in `Queue::present`. That
//! lock is task-fair: once the window's present waits to write, every new
//! reader waits behind it, the render thread's next `Queue::submit`
//! included, and both threads spin on `thread_yield` before they sleep.
//! A present that comes in while the render thread finishes an encoder
//! therefore stalls the render thread's next submit for the present's
//! wait, its wake-up and the spin. Holding [`hold`] around the render
//! thread's finish and submit and around the window's present keeps a
//! present out of that span: it waits on this mutex instead, and comes in
//! between the render thread's submits, where the render thread's reads
//! are short.
//!
//! The turn orders nothing on the GPU: each thread's submissions keep
//! their order, and the window reads the frame the render thread
//! published only after that frame's submit, as before.

use std::sync::{Mutex, MutexGuard};

static TURN: Mutex<()> = Mutex::new(());

/// The device's turn, held until the guard drops. Take it around a
/// finish and submit of a long encoder, or around a present; never while
/// holding it already (it does not nest), and never inside a wgpu callback.
pub fn hold() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// `encoder` finished and submitted after `before` (the upload copies that
/// go ahead of it), on the device's turn.
pub fn submit(queue: &wgpu::Queue, before: impl IntoIterator<Item = wgpu::CommandBuffer>, encoder: wgpu::CommandEncoder) -> wgpu::SubmissionIndex {
    let _turn = hold();
    let before: Vec<wgpu::CommandBuffer> = before.into_iter().collect();
    queue.submit(before.into_iter().chain([encoder.finish()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    #[test]
    fn a_second_holder_waits_for_the_first_to_let_go() {
        let first = hold();
        let entered = Arc::new(AtomicBool::new(false));
        let started = Arc::new(Barrier::new(2));
        let other = std::thread::spawn({
            let (entered, started) = (Arc::clone(&entered), Arc::clone(&started));
            move || {
                started.wait();
                let _turn = hold();
                entered.store(true, Ordering::SeqCst);
            }
        });
        started.wait();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!entered.load(Ordering::SeqCst), "the present waits while the render thread holds the turn");
        drop(first);
        other.join().unwrap();
        assert!(entered.load(Ordering::SeqCst));
    }

    #[test]
    fn a_holder_that_panicked_does_not_lock_the_device_out() {
        let _ = std::thread::spawn(|| {
            let _turn = hold();
            panic!("test: a panic while holding the turn");
        })
        .join();
        drop(hold());
    }

    #[test]
    fn a_submit_on_the_turn_runs_the_uploads_and_the_encoder() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let buffer = |usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor { label: Some("turn test"), size: 4, usage, mapped_at_creation: false })
        };
        let (src, mid, dst) = (
            buffer(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST),
            buffer(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST),
            buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        );
        ctx.queue.write_buffer(&src, 0, &[1, 2, 3, 4]);
        // The upload copy goes first: the encoder's copy reads what it wrote.
        let mut upload = ctx.device.create_command_encoder(&Default::default());
        upload.copy_buffer_to_buffer(&src, 0, &mid, 0, 4);
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&mid, 0, &dst, 0, 4);
        submit(&ctx.queue, [upload.finish()], encoder);
        let slice = dst.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_eq!(slice.get_mapped_range().unwrap().to_vec(), [1, 2, 3, 4]);
    }
}
