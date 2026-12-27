//! The network storage queue's fixed request table.

pub const REQUESTS: u32 = 32;

pub trait RequestTable {
    type Error;
    fn begin_requests(&mut self);
    fn request_state(&mut self, request: u32) -> Result<u32, Self::Error>;
    fn select_request(&mut self, request: u32);
    fn next_request(&mut self, request: u32);
    fn requests_exhausted(&mut self);
}

/// The first request whose state is clear.
pub fn free_request<S: RequestTable>(table: &mut S) -> Result<Option<u32>, S::Error> {
    table.begin_requests();
    for request in 0..REQUESTS {
        let free = table.request_state(request)? == 0;
        if free {
            table.select_request(request);
        }
        table.next_request(request);
        if free {
            return Ok(Some(request));
        }
    }
    table.requests_exhausted();
    Ok(None)
}

#[derive(Clone, Copy, Debug)]
pub struct EmptyQueue {
    /// Every entry of the queue's order, one per request.
    pub order: u32,
    pub state: u32,
    pub handle: u32,
    pub data: [u32; 2],
}

pub const EMPTY_QUEUE: EmptyQueue = EmptyQueue {
    order: u32::MAX,
    state: 0,
    handle: u32::MAX,
    data: [0; 2],
};
