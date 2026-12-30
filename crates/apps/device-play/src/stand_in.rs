//! A device that is nobody's, for the tests: its app is the device's real
//! end of the link in this process, with folders of its own, and its game
//! answers the few calls that are made. Nothing leaves this computer.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use device_link::host::{App as DeviceApp, Host, Next, begin};
use device_link::pairing::{Listens, Where};
use device_link::store::Places as DevicePlaces;
use device_link::wire::Start;
use serde_json::{Value, json};

use crate::build::{App, Job};
use crate::board::Reach;
use crate::driver::{Awake, Driver};
use crate::route::{By, Route};
use crate::temp::Temp;
use crate::tools::Fail;

#[derive(Default)]
pub struct Counts {
    pub builds: AtomicUsize,
    pub installs: AtomicUsize,
    pub starts: AtomicUsize,
    pub reloads: AtomicUsize,
}

pub struct StandIn {
    dir: PathBuf,
    pub counts: Counts,
    /// The sources changed: the next build makes another app.
    pub version: AtomicUsize,
    installed: Mutex<String>,
    pub started: Mutex<Option<Start>>,
    host: Mutex<Option<Host>>,
    /// The device has room for nothing.
    pub locked: AtomicBool,
    /// Its game ends before the first frame.
    pub ends: AtomicBool,
    /// It is off.
    pub away: AtomicBool,
    /// The app is open behind another, and its port is shut.
    pub behind: AtomicBool,
    /// This many of the next connections are lost after a megabyte and a half.
    pub cuts: AtomicUsize,
    /// It is reached by a tunnel as well, which takes this many bytes in a
    /// hundredth of a second; nothing for none.
    pub tunnel: AtomicUsize,
    /// This many bytes went through the tunnel.
    pub tunnelled: Arc<AtomicUsize>,
    /// Its own address is not to be reached from here.
    pub walled: AtomicBool,
    /// This many of the next installs lose the device on the way.
    pub drops: AtomicUsize,
    calls: Arc<Mutex<Vec<Value>>>,
}

/// An address that leads to `port` once, and loses the connection.
fn cut(port: u16) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let at = listener.local_addr().unwrap();
    thread::spawn(move || {
        let Ok((here, _)) = listener.accept() else { return };
        let there = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (mut from, mut to) = (there.try_clone().unwrap(), here.try_clone().unwrap());
        thread::spawn(move || std::io::copy(&mut from, &mut to));
        let _ = std::io::copy(&mut (&here).take(1_500_000), &mut &there);
        let _ = (here.shutdown(Shutdown::Both), there.shutdown(Shutdown::Both));
    });
    at
}

/// An address that leads to `port` and takes no more than `most` bytes in a
/// hundredth of a second.
fn slow(port: u16, most: usize, went: Arc<AtomicUsize>) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let at = listener.local_addr().unwrap();
    thread::spawn(move || {
        for here in listener.incoming() {
            let (Ok(mut here), went) = (here, Arc::clone(&went)) else {
                return;
            };
            let Ok(mut there) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else {
                return;
            };
            let (mut from, mut to) = (there.try_clone().unwrap(), here.try_clone().unwrap());
            thread::spawn(move || {
                let _ = std::io::copy(&mut from, &mut to);
                let _ = to.shutdown(Shutdown::Both);
            });
            thread::spawn(move || {
                let mut bytes = vec![0; most];
                while let Ok(n @ 1..) = here.read(&mut bytes) {
                    if there.write_all(&bytes[..n]).is_err() {
                        break;
                    }
                    went.fetch_add(n, Ordering::Relaxed);
                    thread::sleep(Duration::from_millis(10));
                }
                let _ = there.shutdown(Shutdown::Write);
            });
        }
    });
    at
}

impl StandIn {
    pub fn new(temp: &Temp) -> Arc<Self> {
        let dir = temp.0.join("d");
        let cache = temp.0.join("cache");
        for dir in [&dir, &cache] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(cache.join("analysis.h2a"), b"analysis").unwrap();
        Arc::new(Self {
            dir,
            counts: Counts::default(),
            version: AtomicUsize::new(1),
            installed: Mutex::default(),
            started: Mutex::default(),
            host: Mutex::default(),
            locked: AtomicBool::new(false),
            ends: AtomicBool::new(false),
            away: AtomicBool::new(false),
            behind: AtomicBool::new(false),
            cuts: AtomicUsize::new(0),
            tunnel: AtomicUsize::new(0),
            tunnelled: Arc::default(),
            walled: AtomicBool::new(false),
            drops: AtomicUsize::new(0),
            calls: Arc::default(),
        })
    }

    pub fn asked(&self, method: &str) -> usize {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|c| c["method"] == method).count()
    }

    /// Its end of the link, as of the last start.
    pub fn host(&self) -> Host {
        self.host
            .lock()
            .unwrap()
            .clone()
            .expect("the app was opened")
    }

    pub fn path(&self, of: &str) -> PathBuf {
        self.dir.join(of)
    }

    fn places(&self) -> DevicePlaces {
        DevicePlaces {
            content: self.dir.join("c"),
            data: self.dir.join("data"),
            module: None,
        }
    }

    fn app(&self, job: &Job) -> App {
        App {
            id: format!("app{}", self.version.load(Ordering::Relaxed)),
            commit: "abc1234".into(),
            path: self.dir.join("app"),
            bundle: "stand-in".into(),
            module: None,
            cache: job.places.root.parent().unwrap().join("cache"),
        }
    }
}

fn add(count: &AtomicUsize) {
    count.fetch_add(1, Ordering::Relaxed);
}

/// The game's agent API, as much of it as is asked.
fn game(listener: UnixListener, calls: Arc<Mutex<Vec<Value>>>) {
    for came in listener.incoming() {
        let Ok(stream) = came else { return };
        let calls = Arc::clone(&calls);
        thread::spawn(move || {
            let mut to = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { return };
                // The connection became a picture's: a line is one more.
                if line == "next" {
                    calls.lock().unwrap().push(json!({ "method": "next" }));
                    if to.write_all(&small()).is_err() {
                        return;
                    }
                    continue;
                }
                let ask: Value = serde_json::from_str(&line).unwrap();
                calls.lock().unwrap().push(ask.clone());
                let result = match ask["method"].as_str().unwrap() {
                    "session.status" => json!({ "at": { "map": "coagulation" }, "fps": 50.0 }),
                    "session.methods" => json!([{ "name": "session.step" }]),
                    "host.memory" => json!({ "footprint_bytes": 104_857_600, "hard": 209_715_200 }),
                    "map.reload" => json!({ "map": "coagulation", "activation": 2 }),
                    "host.screenshot" => {
                        let path = ask["params"]["path"].as_str().unwrap();
                        let path = std::path::Path::new(path);
                        fs::create_dir_all(path.parent().unwrap()).unwrap();
                        fs::write(path, picture()).unwrap();
                        json!({ "path": path, "width": 1, "height": 1 })
                    }
                    _ => json!({}),
                };
                let answer = json!({ "jsonrpc": "2.0", "id": ask["id"], "result": result });
                if writeln!(to, "{answer}").is_err() {
                    return;
                }
            }
        });
    }
}

/// A frame of the picture stream: two pixels by one.
fn small() -> Vec<u8> {
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode(&[200; 6], 2, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    let event = agent_proto::picture::PictureEvent {
        id: 1,
        frame: 1,
        tick: None,
        present: 1,
        time_ms: 0.0,
        width: 2,
        height: 1,
    };
    agent_proto::picture::encode_stream_frame(&event, &jpeg)
}

fn picture() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[9, 8, 7, 255]).unwrap();
    writer.finish().unwrap();
    bytes
}

/// The driver of the stand-in. The clones share the one device.
#[derive(Clone)]
pub struct Drives(pub Arc<StandIn>);

impl Driver for Drives {
    fn check(&self, _: &Job) -> Result<(), Fail> {
        if self.0.locked.load(Ordering::Relaxed) {
            return Err(Fail::Said("error: device unauthorized.".into()));
        }
        Ok(())
    }

    fn build(&self, job: &Job) -> Result<App, Fail> {
        let app = self.0.app(job);
        if *self.0.installed.lock().unwrap() != app.id {
            add(&self.0.counts.builds);
            (job.told)("Building", None);
        }
        Ok(app)
    }

    fn current(&self, job: &Job) -> Result<Option<String>, Fail> {
        Ok(Some(self.0.app(job).id))
    }

    fn known(&self, job: &Job) -> Result<Option<App>, Fail> {
        let installed = !self.0.installed.lock().unwrap().is_empty();
        Ok(installed.then(|| self.0.app(job)))
    }

    fn has(&self, _: &Job, app: &App) -> Result<bool, Fail> {
        Ok(*self.0.installed.lock().unwrap() == app.id)
    }

    fn install(&self, _: &Job, app: &App) -> Result<(), Fail> {
        let drops = &self.0.drops;
        if drops.load(Ordering::Relaxed) > 0 {
            drops.fetch_sub(1, Ordering::Relaxed);
            return Err(Fail::Said("ERROR: Broken pipe (os error 32)".into()));
        }
        add(&self.0.counts.installs);
        app.id.clone_into(&mut self.0.installed.lock().unwrap());
        // A system ends the app it replaces.
        let _ = fs::remove_dir_all(self.0.dir.join("shared"));
        Ok(())
    }

    fn listens(&self) -> Listens {
        Listens::Inside
    }

    fn give(&self, _: &Job, _: &App, name: &str, bytes: &[u8]) -> Result<(), Fail> {
        let shared = self.0.dir.join("shared");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join(name), bytes).unwrap();
        Ok(())
    }

    fn take(&self, _: &Job, _: &App, name: &str) -> Result<Vec<u8>, Fail> {
        fs::read(self.0.dir.join("shared").join(name)).map_err(|e| Fail::Said(e.to_string()))
    }

    fn start(&self, _: &Job, _: &App) -> Result<(), Fail> {
        add(&self.0.counts.starts);
        let app = DeviceApp {
            shared: self.0.dir.join("shared"),
            private: self.0.dir.join("private"),
            places: self.0.places(),
            commit: "abc1234".into(),
        };
        let host = begin(app, None)
            .map_err(|e| Fail::Said(format!("{e:#}")))?
            .expect("the pairing was given first");
        *self.0.host.lock().unwrap() = Some(host.clone());
        let of = Arc::clone(&self.0);
        let n = self.0.counts.starts.load(Ordering::Relaxed);
        thread::spawn(move || {
            let start = loop {
                match host.next(|| true) {
                    Next::Go(start) => break start,
                    Next::Wait(_) => thread::sleep(Duration::from_millis(5)),
                }
            };
            host.tail().add("boot: Coagulation is ready");
            *of.started.lock().unwrap() = Some(start);
            if of.ends.load(Ordering::Relaxed) {
                host.ended("no picture");
                return;
            }
            let socket = of.dir.join(format!("{n}.sock"));
            let listener = UnixListener::bind(&socket).unwrap();
            host.runs(socket, "stamp".into());
            game(listener, Arc::clone(&of.calls));
        });
        Ok(())
    }

    fn wake(&self, _: &Job) -> Result<Awake, Fail> {
        if self.0.away.load(Ordering::Relaxed) {
            return Err(Fail::Said("the device is not there".into()));
        }
        Ok(Awake {
            reach: Reach::Usb,
            tunnel: None,
        })
    }

    fn runs(&self, _: &Job, _: &App) -> Result<bool, Fail> {
        Ok(self.0.counts.starts.load(Ordering::Relaxed) > 0)
    }

    fn bring(&self, _: &Job, _: &App) -> Result<(), Fail> {
        self.0.behind.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn reach(&self, _: &Job, at: &Where) -> Result<Vec<Route>, Fail> {
        let own = |at: SocketAddr| Route {
            at,
            by: By::Network,
        };
        if self.0.behind.load(Ordering::Relaxed) {
            // One that nothing listens on: it was free a moment ago.
            let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            return Ok(vec![own(free.local_addr().unwrap())]);
        }
        let left = &self.0.cuts;
        if left.load(Ordering::Relaxed) > 0 {
            left.fetch_sub(1, Ordering::Relaxed);
            return Ok(vec![own(cut(at.port))]);
        }
        let mut out = Vec::new();
        let most = self.0.tunnel.load(Ordering::Relaxed);
        if most > 0 {
            let at = slow(at.port, most, Arc::clone(&self.0.tunnelled));
            out.push(Route { at, by: By::Tunnel });
        }
        if !self.0.walled.load(Ordering::Relaxed) {
            out.push(own((Ipv4Addr::LOCALHOST, at.port).into()));
        }
        Ok(out)
    }
}
