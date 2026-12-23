//! Path building and search (lane 3).

pub mod block;
pub mod build;
pub mod build2;
pub mod discs;
pub mod gm;
pub mod head;
pub mod hints;
pub mod net;
pub mod obstacles;
pub mod refs;
pub mod region;
pub mod route;
pub mod search;
pub mod smooth;
pub mod state;
#[cfg(test)]
pub(crate) mod test_guest;

/// Drives a future that never suspends: a test's mock answers every call at once.
#[cfg(test)]
pub(crate) fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}
