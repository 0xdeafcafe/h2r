//! HTTP for Live's clients, natively: ureq over the operating system's
//! sockets, with rustls for HTTPS. The browser's build has the same names
//! over the page's fetch (`http_web.rs`).

pub use ureq::{Agent, AgentBuilder, Error, Request, Response, Transport, delete, get, post, put, request};
