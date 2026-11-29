//! HTTP for Live's clients in the browser: the calls they make on ureq
//! natively (`http.rs`), carried by the page's fetch ([`crate::page`]).
//! Statuses of 400 and up are [`Error::Status`], as ureq makes them; no
//! transport, or a fetch that fails, is [`Error::Transport`].

use std::fmt;
use std::io::{self, Read};
use std::time::Duration;

use crate::page::{self, HttpRequest};

/// ureq follows this many redirects unless told otherwise.
const DEFAULT_REDIRECTS: u32 = 5;

/// Settings shared by an agent's requests.
#[derive(Debug, Clone, Copy)]
struct Settings {
    timeout: Option<Duration>,
    redirects: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentBuilder {
    settings: Settings,
}

impl Default for AgentBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentBuilder {
    pub fn new() -> Self {
        Self {
            settings: Settings {
                timeout: None,
                redirects: DEFAULT_REDIRECTS,
            },
        }
    }

    /// The most a whole request may take.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.settings.timeout = Some(timeout);
        self
    }

    /// The page's fetch has no separate connect limit; the whole request's
    /// limit, when set, covers it.
    pub fn timeout_connect(self, _timeout: Duration) -> Self {
        self
    }

    /// As [`AgentBuilder::timeout_connect`]: no per-read limit on a fetch.
    pub fn timeout_read(self, _timeout: Duration) -> Self {
        self
    }

    /// As [`AgentBuilder::timeout_connect`]: no per-write limit on a fetch.
    pub fn timeout_write(self, _timeout: Duration) -> Self {
        self
    }

    pub fn redirects(mut self, n: u32) -> Self {
        self.settings.redirects = n;
        self
    }

    pub fn build(self) -> Agent {
        Agent {
            settings: self.settings,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Agent {
    settings: Settings,
}

impl Agent {
    pub fn request(&self, method: &str, url: &str) -> Request {
        Request {
            method: method.to_owned(),
            url: url.to_owned(),
            headers: Vec::new(),
            query: Vec::new(),
            settings: self.settings,
        }
    }

    pub fn get(&self, url: &str) -> Request {
        self.request("GET", url)
    }

    pub fn post(&self, url: &str) -> Request {
        self.request("POST", url)
    }

    pub fn put(&self, url: &str) -> Request {
        self.request("PUT", url)
    }

    pub fn delete(&self, url: &str) -> Request {
        self.request("DELETE", url)
    }
}

/// A request on a default agent.
pub fn request(method: &str, url: &str) -> Request {
    AgentBuilder::new().build().request(method, url)
}

pub fn get(url: &str) -> Request {
    request("GET", url)
}

pub fn post(url: &str) -> Request {
    request("POST", url)
}

pub fn put(url: &str) -> Request {
    request("PUT", url)
}

pub fn delete(url: &str) -> Request {
    request("DELETE", url)
}

#[derive(Debug, Clone)]
pub struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    query: Vec<(String, String)>,
    settings: Settings,
}

impl Request {
    /// Set a header, replacing one of the same name.
    pub fn set(mut self, name: &str, value: &str) -> Self {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Append a query pair to the URL.
    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.query.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The most this request may take.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.settings.timeout = Some(timeout);
        self
    }

    pub fn method(&self) -> &str {
        &self.method
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn call(self) -> Result<Response, Error> {
        self.dispatch(&[])
    }

    pub fn send_bytes(self, body: &[u8]) -> Result<Response, Error> {
        self.dispatch(body)
    }

    pub fn send_string(self, body: &str) -> Result<Response, Error> {
        self.dispatch(body.as_bytes())
    }

    pub fn send_json(self, body: impl serde::Serialize) -> Result<Response, Error> {
        let bytes = serde_json::to_vec(&body).map_err(|e| Error::Transport(Transport::new(e.to_string())))?;
        let request = if self.header("content-type").is_some() {
            self
        } else {
            self.set("Content-Type", "application/json")
        };
        request.dispatch(&bytes)
    }

    pub fn send(self, mut reader: impl Read) -> Result<Response, Error> {
        let mut body = Vec::new();
        reader
            .read_to_end(&mut body)
            .map_err(|e| Error::Transport(Transport::new(e.to_string())))?;
        self.dispatch(&body)
    }

    fn full_url(&self) -> Result<String, Error> {
        if self.query.is_empty() {
            return Ok(self.url.clone());
        }
        let mut url = url::Url::parse(&self.url).map_err(|e| Error::Transport(Transport::new(format!("{}: {e}", self.url))))?;
        url.query_pairs_mut()
            .extend_pairs(self.query.iter().map(|(n, v)| (n.as_str(), v.as_str())));
        Ok(url.into())
    }

    fn dispatch(self, body: &[u8]) -> Result<Response, Error> {
        let Some(transport) = page::transport() else {
            return Err(Error::Transport(Transport::new(crate::NOT_CONNECTED.to_owned())));
        };
        let url = self.full_url()?;
        let answer = transport
            .http(&HttpRequest {
                method: &self.method,
                url: &url,
                headers: &self.headers,
                body,
                timeout: self.settings.timeout,
                redirects: self.settings.redirects,
            })
            .map_err(|e| Error::Transport(Transport::new(e)))?;
        let response = Response {
            status: answer.status,
            status_text: answer.status_text,
            url: if answer.url.is_empty() { url } else { answer.url },
            headers: answer.headers,
            body: answer.body,
        };
        if response.status >= 400 {
            Err(Error::Status(response.status, response))
        } else {
            Ok(response)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    status: u16,
    status_text: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    pub fn status(&self) -> u16 {
        self.status
    }

    pub fn status_text(&self) -> &str {
        &self.status_text
    }

    pub fn get_url(&self) -> &str {
        &self.url
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn into_reader(self) -> Box<dyn Read + Send + Sync + 'static> {
        Box::new(io::Cursor::new(self.body))
    }

    pub fn into_string(self) -> io::Result<String> {
        String::from_utf8(self.body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn into_json<T: serde::de::DeserializeOwned>(self) -> io::Result<T> {
        serde_json::from_slice(&self.body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

/// Why the request failed to reach the server, or never left the page.
#[derive(Debug, Clone)]
pub struct Transport {
    message: String,
}

impl Transport {
    fn new(message: String) -> Self {
        Self { message }
    }

    pub fn message(&self) -> Option<&str> {
        Some(&self.message)
    }
}

impl fmt::Display for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Transport {}

/// As ureq's: an answer with a status of 400 or more, or no answer.
#[derive(Debug)]
pub enum Error {
    Status(u16, Response),
    Transport(Transport),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Status(code, response) => write!(f, "{}: status code {code}", response.url),
            Error::Transport(t) => write!(f, "{t}"),
        }
    }
}

impl std::error::Error for Error {}
