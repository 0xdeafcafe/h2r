//! Signed requests against the real embedded memory-backed service. Guest
//! frames and all files are synthetic; no XBE, image build, or game execution.
use live_hle::{
    Hle, LiveConfig, NetworkConfig, SUMMARY_SIZE, ServerOptions, entries::ENTRIES, status::*,
};
use live_proto::{
    CreatedAccount, Discovery, Page, Presence, WireEvent, Xuid, lxm,
    motd::Motd,
    sign::{self, AccountRequest, KeyPair, SignedEvent},
    types,
};
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, Runner, Runtime, exec::HARNESS_EXIT,
    guest::Permissions,
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};
use timeline::host_clock::Instant;
const DATA: u32 = 0x700000;
const OUT: u32 = DATA + 0x1000;
const USERS: u32 = DATA + 0x2000;
const BUFFER: u32 = DATA + 0x6000;
const FRAME: u32 = 0x600f00;
struct Account {
    xuid: Xuid,
    tag: String,
    key: Arc<KeyPair>,
}
impl Account {
    fn json(&self) -> Value {
        json!({"xuid":self.xuid,"gamertag":self.tag,"server":"ignored per-account URL","key":self.key.private_jwk()})
    }
}
struct Server {
    embedded: live_server::Embedded,
    dir: PathBuf,
    agent: ureq::Agent,
    discovery: Discovery,
    operator: KeyPair,
}
impl Server {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "h2-hle-http-{}-{}",
            std::process::id(),
            sign::random_id()
        ));
        let embedded = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir,
            live_server::http::Site::default(),
        )
        .unwrap();
        let operator = live_server::ServerIdentity::load(&dir).unwrap().key;
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();
        let discovery = serde_json::from_reader(
            agent
                .get(&format!("{}/.well-known/h2live.json", embedded.url))
                .call()
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        Self {
            embedded,
            dir,
            agent,
            discovery,
            operator,
        }
    }
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.embedded.url)
    }
    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        serde_json::from_reader(
            self.agent
                .get(&self.url(path))
                .call()
                .unwrap()
                .into_reader(),
        )
        .unwrap()
    }
    fn account(&self, tag: &str) -> Account {
        let key = Arc::new(KeyPair::generate());
        let body = AccountRequest::sign(
            &key,
            tag,
            None,
            &self.discovery.id,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        let created: CreatedAccount = serde_json::from_reader(
            self.agent
                .post(&self.url("/v1/accounts"))
                .set("content-type", "application/jose")
                .send_string(&body)
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        Account {
            xuid: created.xuid,
            tag: created.gamertag.to_string(),
            key,
        }
    }
    fn publish(&self, name: &str, bytes: &[u8]) {
        let token = sign::issue_token(
            &self.operator,
            &format!("server:{}", self.discovery.id),
            &self.discovery.id,
            lxm::TITLES_WRITE,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        self.agent
            .put(&self.url(&format!("/v1/titles/4D530064/files/{name}")))
            .set("authorization", &format!("Bearer {token}"))
            .send_bytes(bytes)
            .unwrap();
    }
    /// GET as the operator (an admin): friends-only and invite-only
    /// sessions' events and presence are hidden from anonymous readers.
    fn get_as_operator<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let token = sign::issue_token(
            &self.operator,
            &format!("server:{}", self.discovery.id),
            &self.discovery.id,
            lxm::READ,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        serde_json::from_reader(
            self.agent
                .get(&self.url(path))
                .set("authorization", &format!("Bearer {token}"))
                .call()
                .unwrap()
                .into_reader(),
        )
        .unwrap()
    }
    /// The operator's view of the player-report queue (all of it).
    fn reports(&self) -> Vec<Value> {
        let token = sign::issue_token(
            &self.operator,
            &format!("server:{}", self.discovery.id),
            &self.discovery.id,
            lxm::REPORTS_MODERATE,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        let v: Value = serde_json::from_reader(
            self.agent
                .get(&self.url("/v1/admin/reports?state=all"))
                .set("authorization", &format!("Bearer {token}"))
                .call()
                .unwrap()
                .into_reader(),
        )
        .unwrap();
        v["items"].as_array().unwrap().clone()
    }
    fn events(&self) -> Vec<WireEvent> {
        self.get_as_operator::<Page<WireEvent>>("/v1/events?from=0&limit=1000")
            .items
    }
    fn presence(&self) -> Vec<Presence> {
        self.get_as_operator::<Page<Presence>>("/v1/presence").items
    }
    fn until(&self, mut condition: impl FnMut() -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < limit, "server observation timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
struct World {
    rt: Arc<Runtime>,
    ctx: ExecCtx,
    cpu: CpuAbi,
    hle: Arc<Hle>,
}
impl World {
    fn new(url: &str, accounts: &[&Account]) -> Self {
        Self::timed(url, accounts, Duration::from_millis(100))
    }
    fn timed(url: &str, accounts: &[&Account], heartbeat: Duration) -> Self {
        Self::raw(
            url,
            json!(accounts.iter().map(|a| a.json()).collect::<Vec<_>>()),
            heartbeat,
        )
    }
    fn raw(url: &str, accounts: Value, heartbeat: Duration) -> Self {
        Self::raw_network(url, accounts, heartbeat, 31000)
    }
    fn raw_network(url: &str, accounts: Value, heartbeat: Duration, port: u16) -> Self {
        Self::configured(
            url,
            accounts,
            port,
            ServerOptions {
                request_timeout: Duration::from_secs(2),
                heartbeat_interval: heartbeat,
                ..Default::default()
            },
        )
    }
    fn with_options(url: &str, accounts: &[&Account], options: ServerOptions) -> Self {
        Self::configured(
            url,
            json!(accounts.iter().map(|a| a.json()).collect::<Vec<_>>()),
            31000,
            options,
        )
    }
    fn configured(url: &str, accounts: Value, port: u16, options: ServerOptions) -> Self {
        let path = std::env::temp_dir().join(format!("h2-hle-accounts-{}.json", sign::random_id()));
        std::fs::write(&path, serde_json::to_vec(&accounts).unwrap()).unwrap();
        let hle = Hle::with_server_options(
            LiveConfig {
                accounts_json: None,
                enabled: true,
                accounts_path: options.publisher.is_none().then(|| path.clone()),
                server_url: Some(url.into()),
                offer_new_account: false,
            },
            NetworkConfig::new(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)),
            options,
        )
        .unwrap();
        std::fs::remove_file(path).unwrap();
        let mut guest = Guest::new();
        guest
            .map_zeroed(0x360000, 0x10000, Permissions::RX)
            .unwrap();
        guest
            .map_zeroed(0x3a0000, 0x40000, Permissions::RX)
            .unwrap();
        guest.map_zeroed(0x600000, 0x1000, Permissions::RW).unwrap();
        guest.map_zeroed(DATA, 0x40000, Permissions::RW).unwrap();
        let mut dispatch = Dispatch::default();
        live_hle::register(&mut dispatch, &hle).unwrap();
        let rt = Runtime::new(guest, dispatch);
        let ctx = ExecCtx::new(rt.clone(), 1);
        Self {
            rt,
            ctx,
            cpu: CpuAbi::default(),
            hle,
        }
    }
    fn raw_call(&mut self, name: &str, args: &[u32]) -> runtime::TransferAbi {
        let e = ENTRIES.iter().find(|e| e.name == name).unwrap();
        assert_eq!(e.stack_words as usize, args.len(), "{name}");
        {
            let mut m = self.rt.memory();
            m.set_u32(FRAME, HARNESS_EXIT).unwrap();
            for (i, a) in args.iter().enumerate() {
                m.set_u32(FRAME + 4 + i as u32 * 4, *a).unwrap();
            }
        }
        self.cpu = CpuAbi {
            esp: FRAME,
            eip: e.va,
            ebx: 1,
            esi: 2,
            edi: 3,
            ebp: 4,
            ecx: 5,
            edx: 6,
            ..CpuAbi::default()
        };
        Runner::default().run(&mut self.cpu, &mut self.ctx, e.va)
    }
    fn call(&mut self, name: &str, args: &[u32]) -> u32 {
        let t = self.raw_call(name, args);
        assert!(
            matches!(self.ctx.event(t.event_id), Some(Event::HarnessExit)),
            "{name}: {:?}",
            self.ctx.event(t.event_id)
        );
        assert_eq!(self.cpu.esp, FRAME + 4 + 4 * args.len() as u32);
        assert_eq!(
            (
                self.cpu.ebx,
                self.cpu.esi,
                self.cpu.edi,
                self.cpu.ebp,
                self.cpu.ecx,
                self.cpu.edx
            ),
            (1, 2, 3, 4, 5, 6)
        );
        self.cpu.eax
    }
    fn put(&self, p: u32, b: &[u8]) {
        self.rt.memory().write_bytes(p, b, 1).unwrap();
    }
    fn word(&self, p: u32, v: u32) {
        self.put(p, &v.to_le_bytes());
    }
    fn u32(&self, p: u32) -> u32 {
        self.rt.memory().u32(p).unwrap()
    }
    fn bytes(&self, p: u32, n: usize) -> Vec<u8> {
        let mut b = vec![0; n];
        self.rt.memory().read_bytes(p, &mut b, 1).unwrap();
        b
    }
    fn prepare_logon(&mut self, slots: &[usize]) {
        assert_eq!(self.call("XNetStartup", &[0]), 0);
        assert_eq!(self.call("WSAStartup", &[2, DATA]), 0);
        assert_eq!(self.call("XOnlineStartup", &[0]), 0);
        assert_eq!(self.call("XOnlineGetUsers", &[DATA, OUT]), 0);
        for (slot, index) in slots.iter().enumerate() {
            self.put(
                USERS + slot as u32 * 112,
                &self.bytes(DATA + *index as u32 * 112, 112),
            );
        }
        self.word(DATA + 0x4000, 2);
    }
    fn begin(&mut self, slots: &[usize]) -> u32 {
        self.prepare_logon(slots);
        assert_eq!(
            self.call("XOnlineLogon", &[USERS, DATA + 0x4000, 1, 0, OUT]),
            0
        );
        self.u32(OUT)
    }
    fn wait(&mut self, h: u32) -> u32 {
        self.wait_for(h, Duration::from_secs(6))
    }
    fn wait_for(&mut self, h: u32, timeout: Duration) -> u32 {
        let limit = Instant::now() + timeout;
        loop {
            let result = self.call("XOnlineTaskContinue", &[h]);
            if result != 0 {
                return result;
            }
            assert!(Instant::now() < limit, "task timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn logon(&mut self) -> u32 {
        let h = self.begin(&[0]);
        assert_eq!(self.wait(h), CONNECTED);
        h
    }
    fn messages(&mut self) -> Vec<u32> {
        self.word(OUT, u32::MAX);
        assert_eq!(self.call("XOnlineMessageEnumerate", &[0, DATA, OUT]), 0);
        (0..self.u32(OUT))
            .map(|i| self.u32(DATA + i * SUMMARY_SIZE as u32 + 32))
            .collect()
    }
    fn storage_path(&mut self, prefix: &str, file: &str) -> u32 {
        let relative = format!("{prefix}/{file}");
        self.put(
            DATA + 0x4000,
            &relative
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        self.word(OUT, 256);
        assert_eq!(
            self.call(
                "XOnlineStorageCreateServerPath",
                &[4, 0, 0, 0, 0, DATA + 0x4000, DATA + 0x4200, OUT]
            ),
            0
        );
        let expected = format!("//title.4d530064/t:4d530064/{relative}");
        assert_eq!(
            self.bytes(DATA + 0x4200, self.u32(OUT) as usize * 2),
            expected
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        );
        DATA + 0x4200
    }
    fn storage_start(&mut self, path: u32, capacity: u32) -> u32 {
        assert_eq!(
            self.call(
                "XOnlineStorageDownloadToMemory",
                &[4, 0, path, BUFFER, capacity, 0, 0, OUT]
            ),
            0
        );
        self.u32(OUT)
    }
    fn storage_results(&mut self, task: u32) -> u32 {
        self.call(
            "XOnlineStorageDownloadToMemoryGetResults",
            &[task, OUT, OUT + 4, OUT + 8, OUT + 12, OUT + 20],
        )
    }
}
fn motd() -> Vec<u8> {
    Motd {
        header: "Welcome".into(),
        messages: vec!["Synthetic client-server integration test".into()],
    }
    .build()
    .unwrap()
}
#[test]
fn external_logon_and_editor_reservation_exclude_each_other() {
    use std::sync::atomic::{AtomicU32, Ordering};

    let server = Server::new();
    let account = server.account("Editor Test");
    let mut w = World::new(&server.embedded.url, &[&account]);
    let status = Arc::new(AtomicU32::new(OK));
    let check = Arc::clone(&status);
    w.hle.set_logon_map_check(Box::new(move || check.load(Ordering::Acquire)));

    let task = w.begin(&[0]);
    let reserve = || -> Result<(), String> { panic!("reserved during external logon") };
    assert!(w.hle.with_editor_reservation(reserve).is_err());
    assert_eq!(w.wait(task), CONNECTED);
    assert!(w.hle.with_editor_reservation(reserve).is_err());
    assert_eq!(w.call("XOnlineTaskClose", &[task]), OK);
    w.hle.with_editor_reservation(|| {
        status.store(TASK_BUSY, Ordering::Release);
        Ok(())
    }).unwrap();
    w.prepare_logon(&[0]);
    let args = [USERS, DATA + 0x4000, 1, 0, OUT];
    w.word(OUT, u32::MAX);
    assert_eq!(w.call("XOnlineLogon", &args), TASK_BUSY);
    assert_eq!(w.u32(OUT), u32::MAX);

    status.store(CANNOT_ACCESS_SERVICE, Ordering::Release);
    for _ in 0..2 {
        let task = w.begin(&[0]);
        assert_eq!(w.wait(task), CANNOT_ACCESS_SERVICE);
        assert_eq!(w.call("XOnlineTaskClose", &[task]), OK);
    }
    assert_eq!(server.events().iter().filter(|e| e.kind == types::SIGNED_IN).count(), 1);
}

#[test]
fn an_unpolled_logon_failure_allows_a_bind_and_a_retry_shows_the_restart_reason() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let server = Server::new();
    let unknown = synthetic_account();
    let mut w = World::new(&server.embedded.url, &[&unknown]);
    let bound = Arc::new(AtomicBool::new(false));
    let check = Arc::clone(&bound);
    w.hle.set_logon_map_check(Box::new(move || {
        if check.load(Ordering::Acquire) {
            CANNOT_ACCESS_SERVICE
        } else {
            OK
        }
    }));
    let failed = w.begin(&[0]);
    server.until(|| {
        w.hle
            .with_editor_reservation(|| {
                bound.store(true, Ordering::Release);
                Ok(())
            })
            .is_ok()
    });
    // Retail still owns the first handle and has never polled its completion.
    let retry = w.begin(&[0]);
    assert_eq!(w.wait(retry), CANNOT_ACCESS_SERVICE);
    assert_eq!(w.wait(failed), INVALID_USER);
    assert!(server.presence().is_empty());
}

#[test]
fn logon_verifies_the_account_key_and_appends_signed_presence() {
    let server = Server::new();
    let account = server.account("Test Player");
    let mut w = World::new(&server.embedded.url, &[&account]);
    let h = w.logon();
    let p = w.call("XOnlineGetLogonUsers", &[]);
    assert_ne!(p, 0);
    assert_eq!(w.bytes(p, 8), account.xuid.0.to_le_bytes());
    assert_eq!(w.u32(p + 108), 0);
    assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), CONNECTED);
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
    let events = server.events();
    let signed = events.iter().find(|e| e.kind == types::SIGNED_IN).unwrap();
    let event = SignedEvent::open(&signed.jws).unwrap();
    event.verify(account.key.public()).unwrap();
    assert_eq!(
        event.body.author,
        format!("acct:{}@{}", account.xuid, server.discovery.id)
    );
    assert_eq!(event.body.data["state"], "online");
    assert_eq!(server.presence()[0].xuid, account.xuid);
    assert!(
        !w.bytes(DATA, 112 * 16)
            .windows(account.key.secret_b64().len())
            .any(|b| b == account.key.secret_b64().as_bytes())
    );
}
#[test]
fn unknown_account_and_wrong_or_missing_key_fail_as_invalid_user() {
    let server = Server::new();
    let known = server.account("Known");
    let cases = [
        Account {
            xuid: Xuid(0x00090000ffffffff),
            tag: "Unknown".into(),
            key: Arc::new(KeyPair::generate()),
        },
        Account {
            xuid: known.xuid,
            tag: known.tag.clone(),
            key: Arc::new(KeyPair::generate()),
        },
    ];
    for account in &cases {
        let mut w = World::new(&server.embedded.url, &[account]);
        let h = w.begin(&[0]);
        assert_eq!(w.wait(h), INVALID_USER);
        assert!(w.hle.with_editor_reservation(|| Ok(())).is_ok());
        assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), INVALID_USER);
        assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
    }
    for key in [
        Value::Null,
        json!({"kty":"OKP", "crv":"Ed25519", "x":"invalid", "d":"private-test-marker"}),
    ] {
        let mut record = known.json();
        record["key"] = key;
        let mut w = World::raw(
            &server.embedded.url,
            json!([record]),
            Duration::from_secs(30),
        );
        let h = w.begin(&[0]);
        assert_eq!(w.wait(h), INVALID_USER);
        assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
    }
    assert!(server.presence().is_empty());
    assert!(!server.events().iter().any(|e| e.kind == types::SIGNED_IN));
}
#[test]
fn unreachable_server_reports_cannot_access_service_through_the_logon_task() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let a = Account {
        xuid: Xuid(0x0009000000000001),
        tag: "Offline".into(),
        key: Arc::new(KeyPair::generate()),
    };
    let mut w = World::new(&format!("http://{addr}"), &[&a]);
    let start = Instant::now();
    let h = w.begin(&[0]);
    assert!(start.elapsed() < Duration::from_millis(200));
    assert_eq!(w.wait(h), CANNOT_ACCESS_SERVICE);
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
}
/// The mod repository's list (docs/formats/content/maps.md §5, "Mod downloads"):
/// read off the game thread with the signed-in account's token, newest
/// first, each entry's author and base map named; before sign-in, said so.
#[test]
fn the_mod_list_reads_published_maps_newest_first() {
    use content::{Manifest, MapId, manifest::Layer};
    use content_hash::Sha256;
    use live_hle::mods::{ModPage, ModsError};
    use live_proto::maps::{MAP_PUBLISHED, MapDocument, package_stream};
    let s = Server::new();
    let a = s.account("Modder");
    let mut w = World::new(&s.embedded.url, &[&a]);
    let ask = |w: &World| -> Result<Result<ModPage, ModsError>, ModsError> {
        let (tx, rx) = mpsc::channel();
        w.hle
            .mod_list(10, None, Box::new(move |r| tx.send(r).unwrap()))
            .map(|()| rx.recv_timeout(Duration::from_secs(10)).unwrap())
    };
    assert_eq!(w.hle.check_mod_list(), Err(ModsError::NotSignedIn));
    assert_eq!(ask(&w).unwrap_err(), ModsError::NotSignedIn);
    let logon = w.begin(&[0]);
    assert_eq!(w.hle.check_mod_list(), Err(ModsError::NotSignedIn));
    assert_eq!(ask(&w).unwrap_err(), ModsError::NotSignedIn);
    assert_eq!(w.wait(logon), CONNECTED);
    assert_eq!(w.hle.check_mod_list(), Ok(()));
    assert!(
        ask(&w).unwrap().unwrap().items.is_empty(),
        "nothing published yet"
    );

    let author = live_proto::Author::Account {
        xuid: a.xuid,
        server: s.discovery.id.clone(),
    }
    .to_string();
    let token = |m: &str| {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        format!(
            "Bearer {}",
            sign::issue_token(&a.key, &author, &s.discovery.id, m, now)
        )
    };
    let mut ids = Vec::new();
    for (name, patch) in [
        ("Lockout Snipers", b"PATCH one, invented".as_slice()),
        ("Lockout Swords", b"PATCH two, invented".as_slice()),
    ] {
        let sha = Sha256::of(patch);
        s.agent
            .put(&s.url(&format!("/v1/content/{sha}")))
            .set("authorization", &token(lxm::CONTENT_WRITE))
            .send_bytes(patch)
            .unwrap();
        let mut m = Manifest::retail("lockout", Sha256([0x42; 32]));
        m.package.name = name.into();
        m.patches = vec![Layer {
            file: "p.ips".into(),
            sha256: sha,
        }];
        let id = MapId::of(&m);
        let doc = MapDocument {
            staged_for: None,
            manifest: m,
            image: None,
            features: vec![],
            gametypes: vec![],
            version: None,
            category: None,
            source_url: None,
            credit: None,
            unlisted: false,
        };
        let jws = sign::EventBody::new(
            &a.key,
            &author,
            &package_stream(&id),
            MAP_PUBLISHED,
            serde_json::to_value(&doc).unwrap(),
            time::OffsetDateTime::now_utc(),
        )
        .sign(&a.key);
        s.agent
            .put(&s.url("/v1/maps"))
            .set("authorization", &token(lxm::CONTENT_WRITE))
            .send_string(&jws)
            .unwrap();
        ids.push(id);
    }
    let page = ask(&w).unwrap().unwrap();
    let names: Vec<&str> = page.items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Lockout Swords", "Lockout Snipers"], "newest first");
    assert_eq!(page.items[0].id, ids[1]);
    for e in &page.items {
        assert_eq!((e.author.as_str(), e.base.as_str()), ("Modder", "lockout"));
        assert_eq!(e.size, 19);
    }
    assert!(page.position > 0);
    assert_eq!(w.call("XOnlineTaskClose", &[logon]), OK);
    assert_eq!(w.hle.check_mod_list(), Err(ModsError::NotSignedIn));
    assert_eq!(ask(&w).unwrap_err(), ModsError::NotSignedIn);
}

#[test]
fn logon_and_task_pumps_do_not_wait_for_a_stalled_http_server() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (entered, seen) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut input = [0; 2048];
        assert_ne!(socket.read(&mut input).unwrap(), 0);
        entered.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let a = Account {
        xuid: Xuid(0x0009000000000001),
        tag: "Waiting".into(),
        key: Arc::new(KeyPair::generate()),
    };
    let mut w = World::timed(&url, &[&a], Duration::from_secs(30));
    let h = w.begin(&[0]);
    seen.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..10 {
        let now = Instant::now();
        assert_eq!(w.call("XOnlineTaskContinue", &[h]), 0);
        assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), 0);
        assert!(now.elapsed() < Duration::from_millis(100));
    }
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
    release.send(()).unwrap();
    assert_eq!(w.wait(h), SERVERS_BUSY);
    thread.join().unwrap();
}
#[test]
fn notifications_presence_tasks_and_game_hook_publish_real_presence_changes() {
    let server = Server::new();
    let a = server.account("Present");
    let mut w = World::new(&server.embedded.url, &[&a]);
    w.logon();
    assert_eq!(
        w.call("XOnlineNotificationSetState", &[0, 0, 0, 0, 0, 0]),
        0
    );
    server.until(|| server.presence().first().is_some_and(|p| p.state == "away"));
    assert_eq!(w.call("XOnlinePresenceInit", &[0, 0, OUT]), 0);
    let p = w.u32(OUT);
    assert_eq!(w.wait(p), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineNotificationSetState", &[0, 3, 0, 0, 0, 0]),
        0
    );
    server.until(|| {
        server
            .presence()
            .first()
            .is_some_and(|p| p.state == "online")
    });
    assert_eq!(w.hle.set_game_id(Some("telemetry-game")), Ok(()));
    server.until(|| {
        server
            .presence()
            .first()
            .is_some_and(|p| p.state == "playing" && p.game_id.as_deref() == Some("telemetry-game"))
    });
    assert_eq!(w.call("XOnlinePresenceSubmit", &[p]), 0);
    assert_eq!(w.wait(p), TASK_SUCCESS);
    assert_eq!(w.hle.set_game_id(None), Ok(()));
    server.until(|| {
        server
            .presence()
            .first()
            .is_some_and(|p| p.state == "online")
    });
    for e in server
        .events()
        .iter()
        .filter(|e| e.kind == types::PRESENCE_CHANGED)
    {
        SignedEvent::open(&e.jws)
            .unwrap()
            .verify(a.key.public())
            .unwrap();
    }
    assert_eq!(w.hle.set_game_id(Some("invalid/id")), Err(INVALID_ARGUMENT));
}
#[test]
fn background_pings_are_accepted_by_the_signed_in_server() {
    let server = Server::new();
    let a = server.account("Heartbeat");
    let mut w = World::new(&server.embedded.url, &[&a]);
    let h = w.logon();
    server.until(|| w.hle.server_status().acknowledged_pings >= 3);
    assert_eq!(server.presence()[0].xuid, a.xuid);
    assert_eq!(w.hle.server_status().last_error, 0);
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    server.until(|| server.presence().is_empty());
    assert!(server.events().iter().any(|e| e.kind == types::SIGNED_OUT));
    assert_eq!(w.hle.server_status().last_error, 0);
}
#[test]
fn a_player_logon_runs_the_sign_in_hooks_once_with_the_state_let_go() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let server = Server::new();
    let account = server.account("Test Player");
    let mut w = World::new(&server.embedded.url, &[&account]);
    let runs = Arc::new(AtomicUsize::new(0));
    let (seen, hle, xuid) = (Arc::clone(&runs), Arc::downgrade(&w.hle), account.xuid.0);
    w.hle.on_sign_in(Arc::new(move || {
        // The HLE's state is free (this read takes it) and the player is
        // in: the game types' list can be asked for from here.
        let hle = hle.upgrade().expect("the HLE is alive");
        assert_eq!(hle.signed_in_account(0).map(|(x, _)| x.0), Some(xuid));
        seen.fetch_add(1, Ordering::SeqCst);
    }));
    let h = w.begin(&[0]);
    assert_eq!(runs.load(Ordering::SeqCst), 0, "not before the server answers");
    assert_eq!(w.wait(h), CONNECTED);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "once the logon is connected");
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
    assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), CONNECTED);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "polling a connected logon runs nothing more");
    // The title signs out (as it does before it loads the main menu) and
    // in again: the hooks run again.
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    assert_eq!(w.call("XOnlineLogon", &[USERS, DATA + 0x4000, 1, 0, OUT]), 0);
    let h = w.u32(OUT);
    assert_eq!(w.wait(h), CONNECTED);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}
#[test]
fn a_sign_in_hooks_fetch_on_a_thread_of_its_own_finds_the_players_session() {
    // What the variant store's hook does (game_variants::on_sign_in): ask
    // for the player's game types and map variants off the game thread,
    // from the client that signed in, while the title keeps pumping.
    let server = Server::new();
    let account = server.account("Fetcher");
    let mut w = World::new(&server.embedded.url, &[&account]);
    let (tx, rx) = mpsc::channel();
    let hle = Arc::downgrade(&w.hle);
    w.hle.on_sign_in(Arc::new(move || {
        let (hle, tx) = (hle.upgrade().expect("the HLE is alive"), tx.clone());
        std::thread::spawn(move || {
            let wait = Duration::from_secs(3);
            let _ = tx.send((hle.my_game_types(wait).map(|v| v.len()), hle.my_map_variants(wait).map(|v| v.len())));
        });
    }));
    let h = w.logon();
    let limit = Instant::now() + Duration::from_secs(10);
    let (types, maps) = loop {
        match rx.try_recv() {
            Ok(got) => break got,
            Err(mpsc::TryRecvError::Empty) => {
                assert!(Instant::now() < limit, "the hook's fetch did not answer");
                assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => panic!("the hook's fetch ended without an answer: {e}"),
        }
    };
    assert_eq!(types, Ok(0), "the player has published no game types");
    assert_eq!(maps, Ok(0), "nor map variants");
}
#[test]
fn a_signed_in_player_uploads_a_map_variant_unlisted_then_shared() {
    let server = Server::new();
    let account = server.account("Builder");
    let mut w = World::new(&server.embedded.url, &[&account]);
    let wait = Duration::from_secs(5);
    let document = |title: &str| {
        serde_json::json!({
            "author": "Builder", "base": {"map": "fixture", "sha256": "1".repeat(64)},
            "builder": {"bots": 3, "forge_build": 1, "pathfind": 2}, "description": "",
            "format": 1, "imports": [], "ops": [], "recipes": [], "sources": [], "title": title,
        })
        .to_string()
    };
    let castle = document("Castle");
    let id = "ab".repeat(32);
    assert!(!w.hle.can_upload(), "signed out");
    assert_eq!(
        w.hle.share_map_variant(&id, &castle, wait),
        Err(live_hle::game_variants::FetchError::NotSignedIn)
    );
    w.logon();
    assert!(w.hle.can_upload());
    // For the lobby's members: in their own list alone, and its document is
    // there. Live has no variant of the id asked about, so it is uploaded.
    let v = w.hle.share_map_variant(&id, &castle, wait).unwrap();
    assert_eq!((v.name.as_str(), v.base_map.as_str()), ("Castle", "fixture"));
    assert!(v.unlisted);
    assert_eq!(w.hle.my_map_variants(wait), Ok(vec![v.clone()]));
    assert!(w.hle.fetch_map_variant(&v.id, wait).is_ok());
    // Shared: in the player's list.
    let listed = live_hle::map_variants::LiveMapVariant { unlisted: false, ..v.clone() };
    assert_eq!(w.hle.upload_map_variant(&castle, wait), Ok(listed.clone()));
    assert_eq!(w.hle.my_map_variants(wait), Ok(vec![listed.clone()]));
    // Another lobby on it finds it there, and it stays listed.
    assert_eq!(w.hle.share_map_variant(&v.id, &castle, wait), Ok(listed.clone()));
    assert_eq!(w.hle.my_map_variants(wait), Ok(vec![listed]));
    // A refusal is the server's sentence.
    let why = w.hle.upload_map_variant(&document(""), wait).unwrap_err();
    assert!(why.to_string().contains("must have a name"), "{why}");
}
#[test]
fn signout_cleanup_and_user_change_remove_only_the_selected_accounts() {
    let server = Server::new();
    let a = server.account("First");
    let b = server.account("Second");
    let mut w = World::new(&server.embedded.url, &[&a, &b]);
    let h = w.logon();
    assert_eq!(server.presence()[0].xuid, a.xuid);
    w.put(USERS, &[0; 448]);
    w.put(USERS, &w.bytes(DATA + 112, 112));
    assert_eq!(w.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]), 0);
    let change = w.u32(OUT);
    assert_eq!(w.wait(change), USER_CHANGE_COMMIT);
    assert_eq!(
        w.call("XOnlineTaskContinue", &[change]),
        USER_CHANGE_COMPLETE
    );
    assert_eq!(
        server.presence().iter().map(|p| p.xuid).collect::<Vec<_>>(),
        vec![b.xuid]
    );
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    server.until(|| server.presence().is_empty());
    // A fresh logon is independent of the cancelled generation.
    w.put(USERS, &w.bytes(DATA, 112));
    assert_eq!(w.call("XOnlineLogon", &[USERS, 0, 0, 0, OUT]), 0);
    let h = w.u32(OUT);
    assert_eq!(w.wait(h), CONNECTED);
    assert_eq!(w.call("XOnlineCleanup", &[]), 0);
    server.until(|| server.presence().is_empty());
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
}
#[test]
fn title_storage_files_reach_both_completion_handlers_with_their_real_caps() {
    let server = Server::new();
    let a = server.account("Reader");
    let motd_file = motd();
    let hopper_file = live_proto::hopper::HopperFile::blank().build();
    server.publish("message_of_the_day.dat", &motd_file);
    server.publish("multiplayer_hopper.dat", &hopper_file);
    let mut w = World::new(&server.embedded.url, &[&a]);
    w.logon();
    assert!(
        w.messages().is_empty(),
        "title resources are not player messages"
    );
    for (name, file, cap, inflated_size) in [
        ("message_of_the_day.dat", &motd_file, 0x8000u32, 0x25224),
        ("multiplayer_hopper.dat", &hopper_file, 0x20000u32, 0x162cc0),
    ] {
        for prefix in ["9809", "test"] {
            let path = w.storage_path(prefix, name);
            w.put(BUFFER, &vec![0xcc; cap as usize + 4]);
            let task = w.storage_start(path, cap);
            assert_eq!(w.wait(task), TASK_SUCCESS);
            w.put(OUT, &[0xdd; 32]);
            assert_eq!(w.storage_results(task), 0);
            let ptr = w.u32(OUT);
            let received = w.u32(OUT + 4);
            assert_eq!(ptr, BUFFER);
            assert_eq!(received, file.len() as u32);
            assert_eq!(received, w.u32(OUT + 8));
            assert_eq!(
                w.bytes(OUT + 12, 16),
                vec![0; 16],
                "shared title owner and unknown creation date"
            );
            assert_eq!(w.bytes(OUT + 28, 4), vec![0xdd; 4]);
            let bytes = w.bytes(ptr, received as usize);
            assert_eq!(&bytes, file);
            assert_eq!(w.bytes(BUFFER + received, 4), vec![0xcc; 4]);
            assert_eq!(
                u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
                inflated_size
            );
            let mut inflated = Vec::new();
            flate2::read::ZlibDecoder::new(&bytes[20..])
                .read_to_end(&mut inflated)
                .unwrap();
            assert_eq!(inflated.len(), inflated_size as usize);
            if name == "message_of_the_day.dat" {
                assert_eq!(Motd::parse(&bytes).unwrap().header, "Welcome");
            } else {
                live_proto::hopper::HopperFile::parse(&bytes).unwrap();
            }
            assert_eq!(
                w.call("XOnlineStorageGetProgress", &[task, OUT, OUT + 4, OUT + 12]),
                TASK_SUCCESS
            );
            assert_eq!(w.u32(OUT), 100);
            assert_eq!(w.bytes(OUT + 4, 8), u64::from(received).to_le_bytes());
            assert_eq!(w.bytes(OUT + 12, 8), u64::from(received).to_le_bytes());
            assert_eq!(
                w.call(
                    "XOnlineStorageDownloadToMemoryGetResults",
                    &[task, 0, 0, 0, 0, 0]
                ),
                0
            );
            // A repeated pump/result read does not copy again into reused memory.
            w.put(BUFFER, &[0x12; 4]);
            assert_eq!(w.call("XOnlineTaskContinue", &[task]), TASK_SUCCESS);
            assert_eq!(w.bytes(BUFFER, 4), vec![0x12; 4]);
            assert_eq!(w.call("XOnlineTaskClose", &[task]), 0);
            assert_eq!(
                w.call(
                    "XOnlineStorageDownloadToMemoryGetResults",
                    &[task, 0, 0, 0, 0, 0]
                ),
                INVALID_ARGUMENT
            );
        }
    }
    assert!(w.messages().is_empty());
    w.put(DATA, &[0xcc; 9]);
    w.word(OUT, u32::MAX);
    assert_eq!(w.call("XOnlineGetNotificationEx", &[0, DATA, OUT]), 0);
    assert_eq!(w.bytes(DATA, 9), vec![0; 9]);
    assert_eq!(w.u32(OUT), 0);
}
#[test]
fn storage_404_and_unrecognized_paths_preserve_buffers_and_optional_results() {
    let server = Server::new();
    let account = server.account("MissingFile");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    let path = w.storage_path("9809", "message_of_the_day.dat");
    let task = w.storage_start(path, 32);
    assert_eq!(w.wait(task), STORAGE_FILE_NOT_FOUND);
    w.put(OUT, &[0xdd; 32]);
    assert_eq!(w.storage_results(task), STORAGE_FILE_NOT_FOUND);
    assert_eq!(w.bytes(OUT, 32), vec![0xdd; 32]);

    server.publish("message_of_the_day.dat", &motd());
    for (facility, path) in [
        (4, "//title.4d530064/t:4d530064/message_of_the_day.dat"),
        (4, "//title.4d530064/t:4d530064/9810/message_of_the_day.dat"),
        (
            4,
            "//title.4d530064/t:4d530064/9809/../message_of_the_day.dat",
        ),
        (
            4,
            "//title.4d530064/t:4d530064/9809/message_of_the_day.dat/extra",
        ),
        (4, "//title.ffffffff/t:4d530064/9809/message_of_the_day.dat"),
        (4, "//title.4d530064/t:4d530064/test/other.dat"),
        (5, "//title.4d530064/t:4d530064/9809/message_of_the_day.dat"),
    ] {
        w.put(
            DATA + 0x4200,
            &path
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        w.put(BUFFER, &[0xcc; 32]);
        assert_eq!(
            w.call(
                "XOnlineStorageDownloadToMemory",
                &[facility, 0, DATA + 0x4200, BUFFER, 32, 0, 0, OUT]
            ),
            0
        );
        let h = w.u32(OUT);
        assert_eq!(w.wait(h), STORAGE_FILE_NOT_FOUND);
        assert_eq!(w.bytes(BUFFER, 32), vec![0xcc; 32]);
        w.put(OUT, &[0xdd; 32]);
        assert_eq!(w.storage_results(h), STORAGE_FILE_NOT_FOUND);
        assert_eq!(w.bytes(OUT, 32), vec![0xdd; 32]);
    }
}
#[test]
fn title_files_are_never_inbox_messages_and_stale_message_handles_are_invalid() {
    let server = Server::new();
    let account = server.account("NotMail");
    server.publish("message_of_the_day.dat", &motd());
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    w.put(DATA, &[0xcc; 64]);
    assert!(w.messages().is_empty());
    assert_eq!(w.bytes(DATA, 64), vec![0xcc; 64]);
    for id in [1, 4] {
        w.word(OUT, 0xdeadbeef);
        assert_eq!(
            w.call("XOnlineMessageDetails", &[0, id, 0x10, 0, 0, OUT]),
            MESSAGE_INVALID_ID
        );
        assert_eq!(w.u32(OUT), 0xdeadbeef);
        assert_eq!(
            w.call("XOnlineMessageDelete", &[0, id, 0]),
            MESSAGE_INVALID_ID
        );
    }
    for name in [
        "XOnlineMessageDetailsGetResultsProperty",
        "XOnlineMessageDownloadAttachmentToMemory",
    ] {
        assert_eq!(
            w.call(name, &[0x7fff0000, 0x9c1, 2048, DATA, OUT, 0]),
            INVALID_ARGUMENT
        );
    }
    assert_eq!(
        w.call(
            "XOnlineMessageDownloadAttachmentToMemoryGetResults",
            &[0x7fff0000, OUT, OUT + 4, OUT + 8]
        ),
        INVALID_ARGUMENT
    );
}

#[test]
fn failed_user_change_preserves_the_connection_and_exposes_per_user_errors() {
    let server = Server::new();
    let a = server.account("Stays");
    let unknown = Account {
        xuid: Xuid(0x00090000ffffffff),
        tag: "Missing".into(),
        key: Arc::new(KeyPair::generate()),
    };
    let mut w = World::new(&server.embedded.url, &[&a, &unknown]);
    let logon = w.logon();
    let users = w.call("XOnlineGetLogonUsers", &[]);
    w.put(USERS, &[0; 448]);
    w.put(USERS, &w.bytes(DATA + 112, 112));
    assert_eq!(w.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]), 0);
    let change = w.u32(OUT);
    assert_eq!(w.wait(change), USER_CHANGE_FAILED);
    w.put(OUT, &[0xcc; 20]);
    assert_eq!(
        w.call("XOnlineChangeLogonUsersTaskGetResults", &[change, OUT]),
        0
    );
    assert_eq!(w.u32(OUT), INVALID_USER);
    assert_eq!(w.bytes(OUT + 4, 12), vec![0; 12]);
    assert_eq!(w.bytes(OUT + 16, 4), vec![0xcc; 4]);
    assert_eq!(w.call("XOnlineTaskContinue", &[logon]), CONNECTED);
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), users);
    assert_eq!(w.bytes(users, 8), a.xuid.0.to_le_bytes());
    assert_eq!(server.presence()[0].xuid, a.xuid);
}

#[test]
fn all_selected_accounts_are_verified_before_any_presence_is_published() {
    let server = Server::new();
    let a = server.account("Exists");
    let unknown = Account {
        xuid: Xuid(0x00090000ffffffff),
        tag: "Absent".into(),
        key: Arc::new(KeyPair::generate()),
    };
    let mut w = World::new(&server.embedded.url, &[&a, &unknown]);
    let h = w.begin(&[0, 1]);
    assert_eq!(w.wait(h), INVALID_USER);
    assert!(server.presence().is_empty());
    assert!(!server.events().iter().any(|e| e.kind == types::SIGNED_IN));
}

#[test]
fn every_selected_account_is_signed_in_pinged_and_signed_out() {
    let server = Server::new();
    let a = server.account("ControllerOne");
    let b = server.account("ControllerTwo");
    let mut w = World::new(&server.embedded.url, &[&a, &b]);
    let h = w.begin(&[0, 1]);
    assert_eq!(w.wait(h), CONNECTED);
    assert_eq!(server.presence().len(), 2);
    server.until(|| w.hle.server_status().acknowledged_pings >= 2);
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    server.until(|| server.presence().is_empty());
    assert_eq!(
        server
            .events()
            .iter()
            .filter(|e| e.kind == types::SIGNED_IN)
            .count(),
        2
    );
    assert_eq!(
        server
            .events()
            .iter()
            .filter(|e| e.kind == types::SIGNED_OUT)
            .count(),
        2
    );
}

#[test]
fn heartbeat_failure_reaches_the_persistent_connection_task() {
    let server = Server::new();
    let a = server.account("Disconnected");
    let mut w = World::with_options(
        &server.embedded.url,
        &[&a],
        ServerOptions {
            request_timeout: Duration::from_secs(2),
            heartbeat_interval: Duration::from_millis(100),
            connection_grace: Duration::from_millis(500),
            ..Default::default()
        },
    );
    let h = w.logon();
    drop(server);
    let deadline = Instant::now() + Duration::from_secs(8);
    while w.call("XOnlineTaskContinue", &[h]) != CONNECTION_LOST {
        assert!(
            Instant::now() < deadline,
            "heartbeat never detected disconnect"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_ne!(w.hle.server_status().last_error, 0);
    assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), CONNECTION_LOST);
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
    // Its HTTP worker can reannounce this account until retail closes the handle.
    assert!(w.hle.with_editor_reservation(|| Ok(())).is_err());
    assert_eq!(w.call("XOnlineTaskClose", &[h]), OK);
    assert!(w.hle.with_editor_reservation(|| Ok(())).is_ok());
}

fn synthetic_account() -> Account {
    Account {
        xuid: Xuid(0x0009000000000001),
        tag: "Synthetic".into(),
        key: Arc::new(KeyPair::generate()),
    }
}
fn receive_headers(socket: &mut std::net::TcpStream) -> Vec<u8> {
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        socket.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        assert!(bytes.len() < 16384);
    }
    bytes
}
fn http_response(socket: &mut std::net::TcpStream, status: &str, extra: &str, body: &[u8]) {
    write!(
        socket,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n",
        body.len()
    )
    .unwrap();
    socket.write_all(body).unwrap();
}

#[test]
fn bearer_redirects_and_cross_origin_discovery_are_rejected() {
    for redirect in [false, true] {
        let destination = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        destination.set_nonblocking(true).unwrap();
        let stolen = format!("http://{}", destination.local_addr().unwrap());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let api = if redirect {
            format!("{url}/v1")
        } else {
            format!("{stolen}/v1")
        };
        let thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let header = receive_headers(&mut socket);
            assert!(header.starts_with(b"GET /.well-known/h2live.json "));
            let discovery = json!({"id":"test-server", "api":api, "keys":[], "software":"test", "federation":false});
            http_response(
                &mut socket,
                "200 OK",
                "Content-Type: application/json\r\n",
                &serde_json::to_vec(&discovery).unwrap(),
            );
            drop(socket);
            if redirect {
                let (mut socket, _) = listener.accept().unwrap();
                let header = receive_headers(&mut socket);
                assert!(header.starts_with(b"GET /v1/accounts/by-xuid/"));
                assert!(
                    String::from_utf8(header)
                        .unwrap()
                        .to_ascii_lowercase()
                        .contains("authorization: bearer ")
                );
                http_response(
                    &mut socket,
                    "302 Found",
                    &format!("Location: {stolen}/stolen\r\n"),
                    b"",
                );
            }
        });
        let account = synthetic_account();
        let mut w = World::new(&url, &[&account]);
        let h = w.begin(&[0]);
        assert_eq!(w.wait(h), CANNOT_ACCESS_SERVICE);
        thread.join().unwrap();
        assert!(
            matches!(destination.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
        );
    }
}

#[test]
fn unsafe_base_urls_fail_without_a_live_connection() {
    let account = synthetic_account();
    for url in [
        "http://example.invalid",
        "file:///accounts",
        "https://user:password@example.invalid",
        "https://example.invalid/?key=secret",
    ] {
        let mut w = World::new(url, &[&account]);
        let h = w.begin(&[0]);
        assert_eq!(w.wait(h), CANNOT_ACCESS_SERVICE);
    }
}

#[test]
fn closing_pending_logon_is_nonblocking_and_publishes_no_users() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (entered, seen) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        receive_headers(&mut socket);
        entered.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        http_response(&mut socket, "503 Service Unavailable", "", b"");
    });
    let account = synthetic_account();
    let mut w = World::new(&url, &[&account]);
    let h = w.begin(&[0]);
    seen.recv_timeout(Duration::from_secs(2)).unwrap();
    let start = Instant::now();
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    assert!(start.elapsed() < Duration::from_millis(100));
    assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), INVALID_ARGUMENT);
    release.send(()).unwrap();
    thread.join().unwrap();
}

#[test]
fn exhausted_guest_storage_does_not_start_a_server_user_change() {
    let server = Server::new();
    let a = server.account("Allocated");
    let b = server.account("Unallocated");
    let mut w = World::timed(&server.embedded.url, &[&a, &b], Duration::from_secs(30));
    w.logon();
    assert_eq!(w.call("XOnlinePresenceInit", &[0, 0, OUT]), 0);
    let presence = w.u32(OUT);
    assert_eq!(w.wait(presence), TASK_SUCCESS);
    let mut allocations = 0;
    loop {
        let result = w.call("XOnlineFriendsEnumerate", &[0, 0, OUT]);
        if result != 0 {
            assert_eq!(result, OUT_OF_MEMORY);
            break;
        }
        allocations += 1;
        assert!(allocations < 10000);
    }
    w.put(USERS, &[0; 448]);
    w.put(USERS, &w.bytes(DATA + 112, 112));
    w.word(OUT, 0xdeadbeef);
    assert_eq!(
        w.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]),
        OUT_OF_MEMORY
    );
    assert_eq!(w.u32(OUT), 0xdeadbeef);
    // This acknowledged request is ordered after the rejected change. An
    // orphaned change would remove account A and make this presence task fail.
    assert_eq!(
        w.call("XOnlineNotificationSetState", &[0, 0, 0, 0, 0, 0]),
        0
    );
    assert_eq!(w.call("XOnlinePresenceSubmit", &[presence]), 0);
    assert_eq!(w.wait(presence), TASK_SUCCESS);
    let current = server.presence();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].xuid, a.xuid);
    assert_eq!(current[0].state, "away");
}

#[test]
fn final_transport_cleanup_and_hle_drop_send_signed_out() {
    let server = Server::new();
    let account = server.account("Cleanup");
    for cleanup in [Some("WSACleanup"), Some("XNetCleanup"), None] {
        let mut w = World::timed(&server.embedded.url, &[&account], Duration::from_secs(30));
        w.logon();
        if let Some(api) = cleanup {
            assert_eq!(w.call(api, &[]), 0);
            assert_eq!(w.call("XOnlineGetLogonUsers", &[]), 0);
        }
        drop(w);
        server.until(|| server.presence().is_empty());
    }
    assert_eq!(
        server
            .events()
            .iter()
            .filter(|e| e.kind == types::SIGNED_OUT)
            .count(),
        3
    );
}

#[test]
fn storage_reads_current_publications_without_logon_and_obeys_each_callers_capacity() {
    let server = Server::new();
    let account = server.account("UpdatedFile");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    // Publishing after sign-in is visible to a new explicit storage request:
    // logon no longer caches a message catalog.
    let file = vec![0x5a; 0x8000];
    server.publish("message_of_the_day.dat", &file);
    let path = w.storage_path("9809", "message_of_the_day.dat");
    w.put(BUFFER, &vec![0xcc; 0x8004]);
    let h = w.storage_start(path, 0x8000);
    assert_eq!(w.wait(h), TASK_SUCCESS);
    assert_eq!(w.storage_results(h), 0);
    assert_eq!(w.bytes(BUFFER, file.len()), file);
    assert_eq!(w.bytes(BUFFER + 0x8000, 4), vec![0xcc; 4]);
    server.publish("message_of_the_day.dat", &vec![0x12; 0x8001]);
    for cap in [0, 32, 0x8000] {
        w.put(BUFFER, &vec![0xcc; 0x8004]);
        let h = w.storage_start(path, cap);
        assert_eq!(w.wait(h), BUFFER_TOO_SMALL);
        assert_eq!(w.bytes(BUFFER, 0x8004), vec![0xcc; 0x8004]);
        w.put(OUT, &[0xdd; 32]);
        assert_eq!(w.storage_results(h), BUFFER_TOO_SMALL);
        assert_eq!(w.bytes(OUT, 32), vec![0xdd; 32]);
    }
    server.publish("multiplayer_hopper.dat", &vec![0x34; 0x20000]);
    let path = w.storage_path("test", "multiplayer_hopper.dat");
    let h = w.storage_start(path, 0x20000);
    assert_eq!(w.wait(h), TASK_SUCCESS);
    assert_eq!(w.storage_results(h), 0);
    assert_eq!(w.u32(OUT + 4), 0x20000);
    assert_eq!(w.bytes(BUFFER, 0x20000), vec![0x34; 0x20000]);
    server.publish("multiplayer_hopper.dat", &vec![0x56; 0x20001]);
    w.put(BUFFER, &vec![0xcc; 0x20004]);
    let h = w.storage_start(path, 0x20000);
    assert_eq!(w.wait(h), BUFFER_TOO_SMALL);
    assert_eq!(w.bytes(BUFFER, 0x20004), vec![0xcc; 0x20004]);
}
#[test]
fn storage_transport_failures_complete_as_service_errors_and_cleanup_invalidates_handles() {
    let server = Server::new();
    let account = server.account("OfflineStorage");
    let mut w = World::timed(&server.embedded.url, &[&account], Duration::from_secs(3600));
    w.logon();
    let path = w.storage_path("9809", "message_of_the_day.dat");
    drop(server);
    w.put(BUFFER, &[0xcc; 32]);
    let h = w.storage_start(path, 32);
    assert_eq!(w.wait(h), CANNOT_ACCESS_SERVICE);
    assert_eq!(w.bytes(BUFFER, 32), vec![0xcc; 32]);
    assert_eq!(w.call("XOnlineCleanup", &[]), 0);
    assert_eq!(w.call("XOnlineStartup", &[0]), 0);
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), INVALID_ARGUMENT);
}

#[test]
fn storage_poll_rechecks_guest_memory_and_result_outputs_are_atomic() {
    let server = Server::new();
    let account = server.account("CheckedBuffers");
    let file = motd();
    server.publish("message_of_the_day.dat", &file);
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    let path = w.storage_path("9809", "message_of_the_day.dat");
    let h = w.storage_start(path, 0x8000);
    w.rt.memory().unmap(BUFFER, 0x1000).unwrap();
    let t = w.raw_call("XOnlineTaskContinue", &[h]);
    assert!(matches!(
        w.ctx.event(t.event_id),
        Some(Event::MemoryFault { .. })
    ));
    w.rt.memory()
        .map_zeroed(BUFFER, 0x1000, Permissions::RW)
        .unwrap();
    assert_eq!(w.wait(h), TASK_SUCCESS);
    assert_eq!(w.bytes(BUFFER, file.len()), file);
    w.put(OUT, &[0xdd; 32]);
    let t = w.raw_call(
        "XOnlineStorageDownloadToMemoryGetResults",
        &[h, OUT, OUT + 4, 0xdead0000, OUT + 12, OUT + 20],
    );
    assert!(matches!(
        w.ctx.event(t.event_id),
        Some(Event::MemoryFault { .. })
    ));
    assert_eq!(w.bytes(OUT, 32), vec![0xdd; 32]);
    assert_eq!(w.storage_results(h), 0);
    assert_eq!(w.u32(OUT), BUFFER);
    assert_eq!(w.u32(OUT + 4), file.len() as u32);
}
#[test]
fn storage_pending_pumps_results_and_close_never_wait_for_http() {
    let server = Server::new();
    let account = server.account("SlowStorage");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let upstream = server.embedded.url.clone();
    let mut discovery = serde_json::to_value(&server.discovery).unwrap();
    discovery["api"] = json!(format!("{url}/v1"));
    let (entered, seen) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    // Forward the logon's requests (discovery, three logon calls and the clanker hoppers), then deliberately hold the file GET.
    let proxy = std::thread::spawn(move || {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();
        for _ in 0..5 {
            let (mut socket, _) = listener.accept().unwrap();
            let header = String::from_utf8(receive_headers(&mut socket)).unwrap();
            let mut lines = header.lines();
            let first = lines.next().unwrap().split_whitespace().collect::<Vec<_>>();
            let method = first[0];
            let path = first[1];
            let fields = lines
                .filter_map(|s| s.split_once(':'))
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut body = vec![
                0;
                fields
                    .get("content-length")
                    .map_or(0, |s| s.parse::<usize>().unwrap())
            ];
            socket.read_exact(&mut body).unwrap();
            if path == "/.well-known/h2live.json" {
                http_response(
                    &mut socket,
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    &serde_json::to_vec(&discovery).unwrap(),
                );
            } else if path.contains("/titles/4D530064/files/") {
                entered.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                http_response(&mut socket, "503 Service Unavailable", "", b"");
            } else {
                let mut req = agent.request(method, &format!("{upstream}{path}"));
                for key in ["authorization", "content-type"] {
                    if let Some(v) = fields.get(key) {
                        req = req.set(key, v);
                    }
                }
                let response = if body.is_empty() {
                    req.call()
                } else {
                    req.send_bytes(&body)
                }
                .unwrap();
                let mut result = Vec::new();
                response.into_reader().read_to_end(&mut result).unwrap();
                http_response(
                    &mut socket,
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    &result,
                );
            }
        }
    });
    let mut w = World::timed(&url, &[&account], Duration::from_secs(3600));
    w.logon();
    let path = w.storage_path("9809", "message_of_the_day.dat");
    w.put(BUFFER, &[0xcc; 32]);
    let start = Instant::now();
    let h = w.storage_start(path, 32);
    assert!(start.elapsed() < Duration::from_millis(200));
    seen.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..3 {
        w.put(OUT, &[0xdd; 32]);
        let start = Instant::now();
        assert_eq!(w.call("XOnlineTaskContinue", &[h]), 0);
        assert_eq!(w.storage_results(h), TASK_BUSY);
        assert!(start.elapsed() < Duration::from_millis(100));
        assert_eq!(w.bytes(OUT, 32), vec![0xdd; 32]);
        assert_eq!(w.bytes(BUFFER, 32), vec![0xcc; 32]);
    }
    let start = Instant::now();
    assert_eq!(w.call("XOnlineTaskClose", &[h]), 0);
    assert!(start.elapsed() < Duration::from_millis(100));
    release.send(()).unwrap();
    proxy.join().unwrap();
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), INVALID_ARGUMENT);
    assert_eq!(
        w.bytes(BUFFER, 32),
        vec![0xcc; 32],
        "a closed request cannot copy late"
    );
}

fn clan_properties(w: &World, name: &str) {
    let mut b = vec![0; 1670];
    for (p, u) in b[..32]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(name.encode_utf16())
    {
        p.copy_from_slice(&u.to_le_bytes());
    }
    w.put(DATA + 0x4000, &b);
    w.put(DATA + 0x4800, &[0; 106]);
    w.word(DATA + 0x4800, u32::MAX);
}
#[test]
fn teams_two_guests_create_recruit_accept_list_edit_member_leave_and_delete_on_the_server() {
    let server = Server::new();
    let alpha = server.account("Alpha");
    let bravo = server.account("Bravo");
    let mut a = World::new(&server.embedded.url, &[&alpha]);
    let mut b = World::new(&server.embedded.url, &[&bravo]);
    a.logon();
    b.logon();
    clan_properties(&a, "HLE Clan");
    assert_eq!(
        a.call(
            "XOnlineTeamCreate",
            &[0, DATA + 0x4000, DATA + 0x4800, 100, 0, OUT]
        ),
        0
    );
    let task = a.u32(OUT);
    assert_eq!(a.wait(task), TASK_SUCCESS);
    let id = a.hle.local_teams().of(alpha.xuid)[0].id;
    let lo = id.0 as u32;
    let hi = (id.0 >> 32) as u32;
    a.word(DATA + 0x4800, 0x10);
    a.put(DATA + 0x4900, b"Bravo\0");
    // Bravo is not in Alpha's host accounts file: worker resolves the name.
    assert_eq!(
        a.call(
            "XOnlineTeamMemberRecruitByName",
            &[0, lo, hi, 0, DATA + 0x4900, DATA + 0x4800, 0, 0, OUT]
        ),
        0
    );
    assert_eq!(a.wait(a.u32(OUT)), TASK_SUCCESS);
    assert_eq!(
        b.call(
            "XOnlineTeamEnumerateByUserXUID",
            &[
                0,
                bravo.xuid.0 as u32,
                (bravo.xuid.0 >> 32) as u32,
                0,
                0,
                OUT
            ]
        ),
        0
    );
    let list = b.u32(OUT);
    assert_eq!(b.wait(list), TASK_SUCCESS);
    assert_eq!(
        b.call(
            "XOnlineTeamEnumerateGetResults",
            &[list, OUT, DATA + 0x5000]
        ),
        0
    );
    assert_eq!(b.u32(OUT), 1);
    assert_eq!(
        b.call("XOnlineTeamGetDetails", &[list, lo, hi, 0, BUFFER]),
        0
    );
    assert_eq!(b.u32(BUFFER + 1682), 1);
    assert_eq!(
        b.call("XOnlineTeamMemberAnswerRecruit", &[0, lo, hi, 0, 0, 0, OUT]),
        0
    );
    assert_eq!(b.wait(b.u32(OUT)), TASK_SUCCESS);
    // The same remote recruit path also resolves a XUID absent from our file.
    assert_eq!(
        a.call(
            "XOnlineTeamMemberRecruit",
            &[
                0,
                lo,
                hi,
                0,
                bravo.xuid.0 as u32,
                (bravo.xuid.0 >> 32) as u32,
                0,
                DATA + 0x4800,
                0,
                0,
                OUT
            ]
        ),
        0
    );
    assert_eq!(a.wait(a.u32(OUT)), TASK_SUCCESS);
    assert_eq!(
        a.call(
            "XOnlineTeamMemberRecruit",
            &[0, lo, hi, 0, 0x777, 0x0009, 0, DATA + 0x4800, 0, 0, OUT]
        ),
        0
    );
    assert_eq!(
        a.wait(a.u32(OUT)),
        live_proto::team::TeamError::UserNotFound.hresult()
    );
    assert_eq!(
        b.call("XOnlineTeamMemberAnswerRecruit", &[0, lo, hi, 0, 1, 0, OUT]),
        0
    );
    assert_eq!(b.wait(b.u32(OUT)), TASK_SUCCESS);
    assert_eq!(b.call("XOnlineTeamDelete", &[0, lo, hi, 0, 0, OUT]), 0);
    assert_eq!(
        b.wait(b.u32(OUT)),
        live_proto::team::TeamError::Privileges.hresult()
    );
    a.word(DATA + 0x4800, 0x1c);
    assert_eq!(
        a.call(
            "XOnlineTeamMemberSetProperties",
            &[
                0,
                lo,
                hi,
                0,
                bravo.xuid.0 as u32,
                (bravo.xuid.0 >> 32) as u32,
                0,
                DATA + 0x4800,
                0,
                OUT
            ]
        ),
        0
    );
    assert_eq!(a.wait(a.u32(OUT)), TASK_SUCCESS);
    assert_eq!(
        b.call("XOnlineTeamMembersEnumerate", &[0, lo, hi, 0, 1, 0, OUT]),
        0
    );
    let members = b.u32(OUT);
    assert_eq!(b.wait(members), TASK_SUCCESS);
    assert_eq!(
        b.call(
            "XOnlineTeamMembersEnumerateGetResults",
            &[members, OUT, DATA + 0x5000]
        ),
        0
    );
    assert_eq!(b.u32(OUT), 2);
    assert_eq!(
        b.call(
            "XOnlineTeamMemberGetDetails",
            &[
                members,
                bravo.xuid.0 as u32,
                (bravo.xuid.0 >> 32) as u32,
                0,
                BUFFER
            ]
        ),
        0
    );
    assert_eq!(b.u32(BUFFER + 28), 0x1c);
    assert_eq!(
        b.call(
            "XOnlineTeamMemberRemove",
            &[
                0,
                lo,
                hi,
                0,
                bravo.xuid.0 as u32,
                (bravo.xuid.0 >> 32) as u32,
                0,
                0,
                OUT
            ]
        ),
        0
    );
    assert_eq!(b.wait(b.u32(OUT)), TASK_SUCCESS);
    assert_eq!(a.call("XOnlineTeamDelete", &[0, lo, hi, 0, 0, OUT]), 0);
    assert_eq!(a.wait(a.u32(OUT)), TASK_SUCCESS);
    let events = server.events();
    assert!(events.iter().any(|e| e.kind == "TeamCreated"));
    assert!(events.iter().any(|e| e.kind == "TeamRecruitReceived"));
    assert!(events.iter().any(|e| e.kind == "TeamDeleted"));
}
#[test]
fn teams_server_failure_finishes_a_task_without_mutating_the_local_cache() {
    let server = Server::new();
    let account = server.account("Alpha");
    let mut w = World::timed(&server.embedded.url, &[&account], Duration::from_secs(3600));
    w.logon();
    drop(server);
    clan_properties(&w, "Unavailable");
    assert_eq!(
        w.call(
            "XOnlineTeamCreate",
            &[0, DATA + 0x4000, DATA + 0x4800, 100, 0, OUT]
        ),
        0
    );
    assert_eq!(w.wait(w.u32(OUT)), CANNOT_ACCESS_SERVICE);
    assert!(w.hle.local_teams().teams.is_empty());
}

/// The host's advertisement says exactly which map it has loaded when the
/// boot's map probe names a package's `MapId` (docs/formats/content/maps.md §5).
#[test]
fn advertisements_carry_the_hosts_map_id_and_clear_it_for_retail() {
    let s = Server::new();
    let a = s.account("Host");
    let mut host = World::new(&s.embedded.url, &[&a]);
    host.logon();
    let id = live_proto::maps::MapId([0x6d; 32]);
    let selected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let probe = selected.clone();
    host.hle
        .set_map_probe(Some(std::sync::Arc::new(move |_: &runtime::Guest| {
            probe
                .load(std::sync::atomic::Ordering::SeqCst)
                .then_some(id)
        })));
    attr(&host, MATCH_ATTR, 1, 101);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(host.hle.local_sessions()[0].map_id, Some(id));
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert_eq!(created.data["advertisement"]["map_id"], id.to_string());
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[create, MATCH_ID, MATCH_KEY]),
        0
    );
    let lo = host.u32(MATCH_ID);
    let hi = host.u32(MATCH_ID + 4);
    selected.store(false, std::sync::atomic::Ordering::SeqCst);
    attr(&host, MATCH_ATTR, 1, 101);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionUpdate",
            &[lo, hi, 1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let update = host.u32(OUT);
    assert_eq!(host.wait(update), TASK_SUCCESS);
    assert_eq!(host.hle.local_sessions()[0].map_id, None);
    let updated = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionUpdated")
        .unwrap();
    assert_eq!(updated.data["clear_map_id"], true);
    assert!(updated.data.get("map_id").is_none());
}

/// The host asks for a bot roster for the session it advertised
/// (docs/live/bots/bots.md §9.1, stage 6c): the server's own bot xuids, the
/// skill asked for, filed under that session; with no session, nothing.
#[test]
fn the_host_asks_for_a_bot_roster_for_its_session() {
    use live_proto::bots;
    let s = Server::new();
    let a = s.account("Host");
    let mut host = World::new(&s.embedded.url, &[&a]);
    assert_eq!(
        host.hle.bot_card(a.xuid, Box::new(|_| panic!("offline lookup was queued"))),
        Err(NO_SESSION)
    );
    host.logon();
    assert_eq!(host.hle.hosted_session(), None, "no advertisement yet");
    attr(&host, MATCH_ATTR, 1, 101);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let session = host.hle.hosted_session().expect("the advertised session");
    assert!(live_proto::session::valid_id(&session), "{session}");

    let hle = Arc::clone(&host.hle);
    let ask = |session: &str| {
        let (tx, rx) = std::sync::mpsc::channel();
        hle.roster_bots(
                bots::RosterRequest {
                    session_id: session.to_owned(),
                    playlist: None,
                    count: 2,
                    skill: Some(bots::HEROIC),
                    teams: false,
                    carry_from: None,
                },
                Box::new(move |r| tx.send(r).unwrap()),
            )
            .unwrap();
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    let roster = ask(&session).expect("a roster");
    assert_eq!(roster.match_id, session);
    assert_eq!(roster.bots.len(), 2);
    let lookup = |xuid| {
        let (tx, rx) = mpsc::channel();
        host.hle
            .bot_card(xuid, Box::new(move |card| tx.send(card).unwrap()))
            .unwrap();
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    assert!(lookup(a.xuid).is_err());
    for b in &roster.bots {
        assert!(bots::is_server_xuid(b.xuid), "{}", b.xuid);
        assert_eq!(b.skill, bots::HEROIC);
        assert_eq!(b.team, None);
        let card = lookup(b.xuid).unwrap();
        assert_eq!(card.xuid, b.xuid);
        assert_eq!(card.gamertag, b.gamertag);
        assert_eq!(card.skill, Some(bots::HEROIC));
    }
    assert!(
        s.events()
            .iter()
            .any(|e| e.kind == bots::ROSTERED && e.data["session_id"] == session.as_str())
    );
    // Not this console's session: refused, and said so, after the
    // confirmation read found the server without it.
    let refused = ask("0123456789abcdef").unwrap_err();
    assert!(refused.contains("0x80155100"), "{refused}");
    // Asked at once after each advertise, with no pause between: the
    // request only goes out once the server has the session, so it is
    // rostered every time.
    for _ in 0..3 {
        assert_eq!(
            host.call(
                "XOnlineMatchSessionCreate",
                &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
            ),
            0
        );
        let create = host.u32(OUT);
        assert_eq!(host.wait(create), TASK_SUCCESS);
        let session = host.hle.hosted_session().expect("the advertised session");
        let roster = ask(&session).expect("a roster straight after the advertise");
        assert_eq!(roster.match_id, session);
    }
}

/// A Clanker signed in as a bot account the server leased to this console
/// (docs/live/bots/bots.md §9.5): a user change with the roster's bot xuid is
/// taken without a key, beside the human, and asks the server nothing for
/// it; a bot xuid no roster gave this console is refused.
#[test]
fn a_leased_bot_account_passes_a_user_change_and_an_unleased_one_does_not() {
    use live_proto::bots;
    let s = Server::new();
    let a = s.account("Host");
    let mut host = World::new(&s.embedded.url, &[&a]);
    host.logon();
    attr(&host, MATCH_ATTR, 1, 101);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let session = host.hle.hosted_session().unwrap();
    let bot_user = |xuid: Xuid, tag: &str| {
        let mut r = [0u8; 112];
        r[..8].copy_from_slice(&xuid.0.to_le_bytes());
        r[12..12 + tag.len()].copy_from_slice(tag.as_bytes());
        r
    };
    let human = host.bytes(DATA, 112);

    // Before any roster, a bot xuid is nobody's.
    let stranger = Xuid(bots::SERVER_XUID_MARK | 0x1234);
    host.put(USERS, &[0; 448]);
    host.put(USERS, &human);
    host.put(USERS + 112, &bot_user(stranger, "Rusty Lugnut"));
    assert_eq!(
        host.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]),
        INVALID_USER
    );

    let (tx, rx) = std::sync::mpsc::channel();
    host.hle
        .roster_bots(
            bots::RosterRequest {
                session_id: session,
                playlist: None,
                count: 1,
                skill: None,
                teams: false,
                carry_from: None,
            },
            Box::new(move |r| tx.send(r).unwrap()),
        )
        .unwrap();
    let roster = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    let bot = &roster.bots[0];

    host.put(USERS + 112, &bot_user(bot.xuid, bot.gamertag.as_str()));
    assert_eq!(host.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]), 0);
    let change = host.u32(OUT);
    assert_eq!(host.wait(change), USER_CHANGE_COMMIT);
    let users = host.call("XOnlineGetLogonUsers", &[]);
    assert_eq!(host.bytes(users, 8), a.xuid.0.to_le_bytes());
    assert_eq!(host.bytes(users + 112, 8), bot.xuid.0.to_le_bytes());
    assert_eq!(
        host.bytes(users + 112 + 8, 4),
        vec![0; 4],
        "its own player, not a guest"
    );
    assert_eq!(
        &host.bytes(users + 112 + 12, bot.gamertag.as_str().len())[..],
        bot.gamertag.as_str().as_bytes()
    );
    // The human stays on; the bot has no presence of its own.
    assert_eq!(
        s.presence().iter().map(|p| p.xuid).collect::<Vec<_>>(),
        vec![a.xuid]
    );

    // Still refused: a bot xuid the roster did not name.
    host.put(USERS + 112, &bot_user(stranger, "Rusty Lugnut"));
    assert_eq!(
        host.call("XOnlineChangeLogonUsers", &[USERS, 0, OUT]),
        INVALID_USER
    );
}

// The same nine match entry points the retail wrappers drive, over two separate
// guest memories and the actual HTTP worker. Values and frames are synthetic.
const MATCH_ATTR: u32 = DATA + 0x5000;
const MATCH_ID: u32 = DATA + 0x5800;
const MATCH_KEY: u32 = DATA + 0x5820;
const MATCH_SPEC: u32 = DATA + 0x5900;
fn attr(w: &World, at: u32, id: u32, value: u64) {
    w.word(at, id);
    w.word(at + 4, 1);
    w.put(at + 8, &value.to_le_bytes());
}
fn match_search(w: &mut World, procedure: u32, params: u32, cap: u32) -> (u32, u32, u32) {
    assert_eq!(
        w.call(
            "XOnlineMatchSearch",
            &[procedure, 50, params, MATCH_ATTR, cap, 0, OUT]
        ),
        0
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineMatchSearchGetResults", &[task, OUT, OUT + 4]),
        0
    );
    (task, w.u32(OUT), w.u32(OUT + 4))
}
#[test]
fn leased_publication_logs_on_and_writes_without_a_player() {
    use live_proto::{hosts, session};
    let s = Server::new();
    let live = &s.embedded.live;
    let lease: hosts::HostLease = serde_json::from_value(json!({
        "id": hosts::HostLease::new_id(), "assignment_id":"custom-test",
        "provider":"local", "class":"small", "map":"lockout", "transport":"udp",
        "max_players":4, "roster":[], "bots":[],
        "created_ms":time::OffsetDateTime::now_utc().unix_timestamp() * 1000
    }))
    .unwrap();
    let requested = sign::EventBody::new(
        &s.operator,
        &format!("server:{}", s.discovery.id),
        hosts::STREAM,
        hosts::HOST_REQUESTED,
        json!({"lease": &lease}),
        time::OffsetDateTime::now_utc(),
    );
    let event = live_server::store::NewEvent {
        jws: requested.sign(&s.operator).into(),
        jws_index: None,
        body: requested,
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(live.store().append(vec![event], &[]))
        .unwrap();
    s.until(|| live.host_view(&lease.id).is_some());
    let token = live.issue_host_token(&lease);
    let mut different_lease = lease.clone();
    different_lease.id = hosts::HostLease::new_id();
    assert!(live_hle::HostPublisher::new(different_lease, token.clone()).is_err());
    let publisher = live_hle::HostPublisher::new(lease.clone(), token).unwrap();
    let mut w = World::with_options(
        &s.embedded.url,
        &[],
        ServerOptions {
            publisher: Some(publisher),
            ..Default::default()
        },
    );
    assert_eq!(w.call("XNetStartup", &[0]), OK);
    assert_eq!(w.call("WSAStartup", &[2, DATA]), OK);
    assert_eq!(w.call("XOnlineStartup", &[0]), OK);
    assert_eq!(w.call("XOnlineGetUsers", &[DATA, OUT]), OK);
    assert_eq!(w.u32(OUT), 0);

    // The dedicated lobby never visits the controller sign-in screen.
    assert_eq!(
        w.call("XOnlineMatchSessionCreate", &[0, 4, 0, 0, 0, 0, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineMatchSessionGetInfo", &[task, MATCH_ID, MATCH_KEY]),
        OK
    );
    let id = sign::hex(&w.bytes(MATCH_ID, 8));
    assert_eq!(w.hle.hosted_session().as_deref(), Some(id.as_str()));
    let (lo, hi) = (w.u32(MATCH_ID), w.u32(MATCH_ID + 4));
    let detail = || s.get_as_operator::<Value>(&format!("/v1/sessions/{id}"))["session"].clone();
    let row = detail();
    assert_eq!(row["host"], format!("host:{}", lease.id));
    assert_eq!(row["host_gamertag"], "");
    assert_eq!(row["players"], json!({}));
    assert_eq!(row["advertisement"]["slots"]["public_filled"], 0);

    assert_eq!(w.call("XOnlineLogon", &[USERS, DATA, 0, 0, OUT]), OK);
    let logon = w.u32(OUT);
    assert_eq!(w.wait(logon), CONNECTED);
    let slots = w.call("XOnlineGetLogonUsers", &[]);
    assert_ne!(slots, 0);
    assert_eq!(w.bytes(slots, 4 * 112), vec![0; 4 * 112]);
    assert_eq!(w.call("XOnlineFriendsStartup", &[0, OUT]), NO_SESSION);
    assert_eq!(w.call("XOnlinePresenceInit", &[0, 0, OUT]), NO_SESSION);

    assert_eq!(
        w.call(
            "XOnlineMatchSessionUpdate",
            &[lo, hi, 0, 3, 0, 0, 0, 0, 0, OUT]
        ),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(detail()["advertisement"]["slots"]["public_open"], 3);
    assert_eq!(w.call("XOnlineMatchSessionDelete", &[lo, hi, 0, OUT]), OK);
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.hle.hosted_session(), None);
    assert_eq!(detail()["state"], "deleted");
    assert!(s.presence().is_empty());
    assert!(!s.events().iter().any(|e| e.kind == types::SIGNED_IN));
    assert!(
        s.events()
            .iter()
            .any(|e| e.kind == session::DELETED && e.author == format!("host:{}", lease.id))
    );
}

#[test]
fn sessions_two_guests_publish_find_parse_update_and_delete() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Joiner");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut peer = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    peer.logon();
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert!(
        host.hle.local_sessions().is_empty(),
        "not cached until the guest polls completion"
    );
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[create, MATCH_ID, MATCH_KEY]),
        0
    );
    let id = host.bytes(MATCH_ID, 8);
    let key = host.bytes(MATCH_KEY, 16);
    assert_eq!(id[0] & 0xf0, 0x80);
    assert_ne!(key, vec![0; 16]);
    let lo = host.u32(MATCH_ID);
    let hi = host.u32(MATCH_ID + 4);
    assert_eq!(host.hle.local_sessions()[0].id.to_vec(), id);
    let rows: Page<live_proto::session::Session> = s.get_as_operator("/v1/sessions");
    assert_eq!(rows.items.len(), 1);
    assert_eq!(rows.items[0].xnkid, sign::hex(&id));
    assert_eq!(rows.items[0].endpoint.port, 31000);
    let wire_id = rows.items[0].session_id.clone();
    let cap = peer.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (search, table, count) = match_search(&mut peer, 1, 0, cap);
    assert_eq!(count, 1);
    let row = peer.u32(table);
    assert_eq!(peer.bytes(row + 4, 8), id);
    assert_eq!(peer.bytes(row + 12, 4), Ipv4Addr::LOCALHOST.octets());
    assert_eq!(peer.bytes(row + 20, 2), 31000u16.to_be_bytes());
    assert_eq!(
        peer.bytes(row + 0x30, 16),
        vec![0; 16],
        "exchange key never published"
    );
    assert_eq!(peer.u32(row + 0x40), 7);
    assert_eq!(peer.u32(row + 0x48), 1);
    assert_eq!(peer.u32(row + 0x50), 7);
    peer.put(BUFFER, &[0xcc; 64]);
    assert_eq!(
        peer.call("XOnlineMatchSearchParse", &[row, 7, MATCH_SPEC, BUFFER]),
        0
    );
    let values: Vec<u8> = [1, 2, 3, 5, 6, 7, 8]
        .into_iter()
        .flat_map(|id| (100u64 + id).to_le_bytes())
        .collect();
    assert_eq!(peer.bytes(BUFFER, 56), values);
    assert_eq!(peer.bytes(BUFFER + 56, 8), vec![0xcc; 8]);
    assert_eq!(
        peer.call("XOnlineMatchSessionFindFromID", &[lo, hi, 0, OUT]),
        0
    );
    let find = peer.u32(OUT);
    assert_eq!(peer.wait(find), TASK_SUCCESS);
    assert_eq!(
        peer.call("XOnlineMatchSearchGetResults", &[find, OUT, OUT + 4]),
        0
    );
    assert_eq!(peer.u32(OUT + 4), 1);
    attr(&host, MATCH_ATTR, 3, 333);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionUpdate",
            &[lo, hi, 2, 6, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let update = host.u32(OUT);
    assert_eq!(host.wait(update), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[update, MATCH_ID, MATCH_KEY]),
        0
    );
    assert_eq!(host.bytes(MATCH_ID, 8), id);
    assert_eq!(host.bytes(MATCH_KEY, 16), key);
    assert_eq!(host.u32(MATCH_ATTR + 4), 0);
    let (_, table2, count) = match_search(&mut peer, 1, 0, cap);
    assert_eq!(count, 1);
    let row2 = peer.u32(table2);
    assert_eq!(peer.u32(row2 + 0x40), 6);
    assert_eq!(
        peer.call("XOnlineMatchSearchParse", &[row2, 7, MATCH_SPEC, BUFFER]),
        0
    );
    assert_eq!(peer.rt.memory().u64(BUFFER + 16).unwrap(), 333);
    // Completed searches retain their original task-owned snapshot.
    assert_eq!(peer.u32(row + 0x40), 7);
    attr(&peer, MATCH_ATTR, 3, 333);
    assert_eq!(match_search(&mut peer, 42, 1, cap).2, 1);
    attr(&peer, MATCH_ATTR, 3, 334);
    assert_eq!(match_search(&mut peer, 42, 1, cap).2, 0);
    assert_eq!(
        peer.call("XOnlineMatchSearch", &[1, 50, 0, 0, 0x5c, 0, OUT]),
        0
    );
    let small = peer.u32(OUT);
    assert_eq!(peer.wait(small), BUFFER_TOO_SMALL);
    peer.word(OUT, 0xdeadbeef);
    assert_eq!(
        peer.call("XOnlineMatchSearchGetResults", &[small, OUT, OUT + 4]),
        BUFFER_TOO_SMALL
    );
    assert_eq!(peer.u32(OUT), 0xdeadbeef);
    assert_eq!(host.call("XOnlineMatchSessionDelete", &[lo, hi, 0, OUT]), 0);
    let delete = host.u32(OUT);
    assert_eq!(host.wait(delete), TASK_SUCCESS);
    assert!(host.hle.local_sessions().is_empty());
    assert_eq!(match_search(&mut peer, 1, 0, cap).2, 0);
    assert_eq!(
        peer.call("XOnlineMatchSearchGetResults", &[search, OUT, OUT + 4]),
        0
    );
    assert_eq!(peer.u32(OUT + 4), 1);
    assert_eq!(peer.call("XOnlineTaskClose", &[search]), 0);
    assert_eq!(
        peer.call("XOnlineMatchSearchGetResults", &[search, OUT, OUT + 4]),
        INVALID_ARGUMENT
    );
    let kinds: Vec<_> = s
        .events()
        .into_iter()
        .filter(|e| e.stream == format!("session-{wire_id}"))
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        kinds,
        vec!["SessionCreated", "SessionUpdated", "SessionDeleted"]
    );
}

/// Clanker Team Skirmish through the title's calls (docs/live/bots/bots.md §8.4):
/// the console hosts a four-seat match session of descriptor 10, which
/// reads as a 2 v 2 clanker hopper, and the round the full lobby makes
/// registers on the server for the host and for a party member's console,
/// so neither console's arbitration status fails the match (result 0x11).
#[test]
fn a_clanker_doubles_lobby_registers_its_round_for_each_console_of_the_party() {
    use live_proto::optimatch::attr as attr_id;
    const HOPPER: u32 = 10;
    const ROUND: u32 = DATA + 0x12000;

    let server = Server::new();
    let host_account = server.account("Host");
    let guest_account = server.account("Guest");
    let mut host = World::new(&server.embedded.url, &[&host_account]);
    host.logon();
    server.until(|| host.hle.clanker_hoppers().contains(HOPPER));

    let path = host.storage_path("9809", "multiplayer_hopper.dat");
    let download = host.storage_start(path, 0x20000);
    assert_eq!(host.wait(download), TASK_SUCCESS);
    assert_eq!(host.storage_results(download), OK);
    let file = live_proto::hopper::HopperFile::parse(&host.bytes(
        host.u32(OUT), host.u32(OUT + 4) as usize,
    )).unwrap();
    assert_eq!(host.call("XOnlineTaskClose", &[download]), OK);
    let marks = host.hle.clanker_hoppers();
    let selected = marks.hoppers.iter().find(|m| {
        file.text(m.hopper_id as usize).unwrap().title == "Clanker Doubles"
    }).expect("Clanker Doubles in the downloaded lineup");
    assert_eq!((selected.hopper_id, selected.playlist_id), (HOPPER, 11));
    // The playlist press searches with the descriptor index from the row.
    // A Clanker search is held empty before the title creates its target.
    for (i, value) in [Some(selected.hopper_id), Some(1), None, None, Some(1),
        None, None, None, None, None, None, None].into_iter().enumerate()
    {
        attr(&host, MATCH_ATTR + i as u32 * 16,
             if value.is_some() { 0 } else { 0x00f0_0000 }, u64::from(value.unwrap_or(0)));
    }
    let cap = host.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    assert_eq!(host.call("XOnlineMatchSearch", &[1, 50, 12, MATCH_ATTR, cap, 0, OUT]), OK);
    let search = host.u32(OUT);
    assert_eq!(host.wait_for(search, Duration::from_secs(25)), TASK_SUCCESS);
    assert_eq!(host.call("XOnlineMatchSearchGetResults", &[search, OUT, OUT + 4]), OK);
    assert_eq!(host.u32(OUT + 4), 0, "an empty search lets the title host");
    assert_eq!(host.call("XOnlineTaskClose", &[search]), OK);
    attr(&host, MATCH_ATTR, attr_id::HOPPER, u64::from(selected.hopper_id));
    attr(&host, MATCH_ATTR + 16, attr_id::OPEN, 2);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[2, 2, 0, 0, 2, MATCH_ATTR, 0, OUT]
        ),
        OK
    );
    let target = host.u32(OUT);
    assert_eq!(host.wait(target), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[target, MATCH_ID, MATCH_KEY]),
        OK
    );
    let target_id = sign::hex(&host.bytes(MATCH_ID, 8));
    let (id, mark) = host.hle.clanker_hosted().expect("a clanker hopper hosted");
    assert_eq!(id, target_id);
    assert_eq!(
        (mark.hopper_id, mark.players, mark.teams, mark.bots_for(2)),
        (HOPPER, 4, 2, 2),
        "2 v 2: a party of two leaves two seats"
    );

    // The round the host makes, and each console's registration of it.
    let session: [u8; 8] = host.bytes(MATCH_ID, 8).try_into().unwrap();
    host.put(ROUND, &session);
    assert_eq!(host.call("XOnlineArbitrationCreateRoundID", &[ROUND + 8]), OK);
    let round: [u8; 16] = host.bytes(ROUND, 16).try_into().unwrap();
    assert_eq!(
        host.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = host.u32(OUT);
    assert_eq!(host.wait(task), TASK_SUCCESS, "the host's registration");

    let mut guest = World::new(&server.embedded.url, &[&guest_account]);
    guest.logon();
    guest.put(ROUND, &round);
    assert_eq!(
        guest.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = guest.u32(OUT);
    assert_eq!(guest.wait(task), TASK_SUCCESS, "the party member's registration");

    let round_hex = sign::hex(&round[8..]);
    let stream = live_proto::arbitration::stream(&target_id, &round_hex);
    let registered = server
        .events()
        .into_iter()
        .filter(|e| e.stream == stream && e.kind == "ArbitrationRegistered")
        .count();
    assert_eq!(registered, 2);
}

#[test]
fn a_full_clankermatch_target_stays_advertised_until_the_guest_deletes_it() {
    use live_proto::{optimatch::attr as attr_id, session::Session};

    const HOPPER: u32 = 8;
    const CAPACITY: u32 = 8;
    const SQUAD_ID: u32 = MATCH_ID + 8;
    const SQUAD_KEY: u32 = MATCH_KEY + 16;

    let server = Server::new();
    let account = server.account("Host");
    let mut host = World::new(&server.embedded.url, &[&account]);
    host.logon();
    server.until(|| host.hle.clanker_hoppers().contains(HOPPER));

    assert_eq!(
        host.call("XOnlineMatchSessionCreate", &[1, 15, 0, 0, 0, 0, 0, OUT]),
        OK
    );
    let squad = host.u32(OUT);
    assert_eq!(host.wait(squad), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[squad, SQUAD_ID, SQUAD_KEY]),
        OK
    );
    assert_eq!(host.call("XNetRegisterKey", &[SQUAD_ID, SQUAD_KEY]), OK);
    let squad_id: [u8; 8] = host.bytes(SQUAD_ID, 8).try_into().unwrap();

    attr(&host, MATCH_ATTR, attr_id::HOPPER, u64::from(HOPPER));
    attr(&host, MATCH_ATTR + 16, attr_id::OPEN, u64::from(CAPACITY - 1));
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, CAPACITY - 1, 0, 0, 2, MATCH_ATTR, 0, OUT]
        ),
        OK
    );
    let target = host.u32(OUT);
    assert_eq!(host.wait(target), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[target, MATCH_ID, MATCH_KEY]),
        OK
    );
    assert_eq!(host.call("XNetRegisterKey", &[MATCH_ID, MATCH_KEY]), OK);
    let target_id = sign::hex(&host.bytes(MATCH_ID, 8));
    let (lo, hi) = (host.u32(MATCH_ID), host.u32(MATCH_ID + 4));

    // Advertise a slot change for each phantom the guest seats.
    for filled in 2..=CAPACITY {
        let open = CAPACITY - filled;
        attr(&host, MATCH_ATTR + 16, attr_id::OPEN, u64::from(open));
        assert_eq!(
            host.call(
                "XOnlineMatchSessionUpdate",
                &[lo, hi, filled, open, 0, 0, 1, MATCH_ATTR + 16, 0, OUT]
            ),
            OK
        );
        let update = host.u32(OUT);
        assert_eq!(host.wait(update), TASK_SUCCESS, "filled={filled}");
        assert_eq!(
            host.hle.clanker_hosted().map(|(id, _)| id).as_deref(),
            Some(target_id.as_str())
        );
    }
    let page: Page<Session> = server.get_as_operator("/v1/sessions");
    let full = page
        .items
        .iter()
        .find(|row| row.session_id == target_id)
        .unwrap();
    assert_eq!(full.advertisement.slots.public_filled, CAPACITY);
    assert_eq!(full.advertisement.slots.public_open, 0);

    // Unregister consumes the still-registered target key. The independent
    // advertisement remains until the guest's delete completes.
    assert_eq!(host.call("XNetUnregisterKey", &[MATCH_ID]), OK);
    assert_eq!(
        host.call("XNetUnregisterKey", &[MATCH_ID]),
        WSA_INVALID_ARGUMENT
    );
    assert_eq!(
        host.hle.hosted_session().as_deref(),
        Some(target_id.as_str())
    );
    assert_eq!(host.call("XOnlineMatchSessionDelete", &[lo, hi, 0, OUT]), OK);
    let delete = host.u32(OUT);
    assert_eq!(host.wait(delete), TASK_SUCCESS);
    assert_eq!(host.hle.clanker_hosted(), None);

    let local = host.hle.local_sessions();
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].id, squad_id);
    let page: Page<Session> = server.get_as_operator("/v1/sessions");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].session_id, sign::hex(&squad_id));
    // The squad key survived the target's teardown.
    assert_eq!(host.call("XNetUnregisterKey", &[SQUAD_ID]), OK);
}

/// A host's multiplayer skulls ride on its advertisement (docs/extensions/game/skulls.md
/// "In multiplayer"): a guest that found and joined the session reads them
/// at game start, asking the server again, so a change the host made after
/// the join is what the guest applies.
#[test]
fn guests_read_the_skulls_their_host_advertises() {
    use live_hle::HostSkulls;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    guest.logon();
    let wait = Duration::from_secs(5);
    assert_eq!(guest.hle.host_skulls(wait), HostSkulls::NotJoined);
    // What the boot installs: the signed-in profiles' choice, read when the
    // game advertises.
    host.hle
        .set_skulls_probe(Some(std::sync::Arc::new(|_: &runtime::Guest| {
            Some(vec![6])
        })));
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(host.hle.local_sessions()[0].skulls, Some(vec![6]));
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert_eq!(created.data["advertisement"]["skulls"], json!([6]));
    // The host's own key is not a joined session.
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[create, MATCH_ID, MATCH_KEY]),
        0
    );
    assert_eq!(host.call("XNetRegisterKey", &[MATCH_ID, MATCH_KEY]), 0);
    assert_eq!(host.hle.host_skulls(wait), HostSkulls::NotJoined);
    // The guest finds it in the browser and joins (registers its key).
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    let session = live_proto::sign::hex(&host.hle.local_sessions()[0].id);
    assert_eq!(
        guest.hle.host_skulls(wait),
        HostSkulls::Known {
            session: session.clone(),
            skulls: vec![6],
            refreshed: true
        }
    );
    // The host turns Famine on too, then all off: open lobbies follow at
    // once, without waiting for the game's next update.
    host.hle.set_skulls_probe(None);
    host.hle.set_session_skulls(Some(vec![4, 6]));
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items[0]
            .advertisement
            .skulls
            == Some(vec![4, 6])
    });
    assert_eq!(
        guest.hle.host_skulls(wait),
        HostSkulls::Known {
            session: session.clone(),
            skulls: vec![4, 6],
            refreshed: true
        }
    );
    host.hle.set_session_skulls(None);
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items[0]
            .advertisement
            .skulls
            .is_none()
    });
    assert_eq!(
        guest.hle.host_skulls(wait),
        HostSkulls::Known {
            session,
            skulls: vec![],
            refreshed: true
        }
    );
}
/// A lobby in FORGE marks its session, new or open, and a member that
/// joined it reads the mark (docs/extensions/game/party-lobby.md, "Other
/// machines"); a shared Forge session that ends leaves the lobby's mark.
#[test]
fn a_member_reads_a_forge_lobby_from_its_hosts_session() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    guest.logon();
    let wait = Duration::from_secs(5);
    let flags = || {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions").items[0]
            .advertisement
            .flags
            .clone()
    };
    // The lobby is in FORGE before the game advertises it.
    host.hle.set_forge_lobby(true);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(flags(), "forge");

    assert!(!guest.hle.cached_host_forge(), "nothing joined");
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    assert!(guest.hle.cached_host_forge());
    assert!(!host.hle.cached_host_forge(), "its own session is not a joined one");

    // A shared session starts and ends: the lobby is still in FORGE.
    host.hle.set_forge(true);
    host.hle.set_forge(false);
    assert_eq!(flags(), "forge");
    host.hle.set_forge_lobby(false);
    s.until(|| flags() == "custom");
    guest.hle.host_skulls(wait); // reads the session again
    assert!(!guest.hle.cached_host_forge());
}
/// A Live host's variant options for its next game ride on its
/// advertisement (docs/extensions/game/game-options.md section 3): a joined guest reads
/// them at its own game start, asking the server again, and a host that
/// sets none leaves the field out.
#[test]
fn guests_read_the_variant_options_their_host_advertises() {
    use live_hle::HostVariantExt;
    use live_proto::session::VariantExt;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    guest.logon();
    let wait = Duration::from_secs(5);
    assert_eq!(guest.hle.host_variant_ext(wait), HostVariantExt::NotJoined);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert!(created.data["advertisement"].get("variant_ext").is_none());
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    let session = live_proto::sign::hex(&host.hle.local_sessions()[0].id);
    assert_eq!(
        guest.hle.host_variant_ext(wait),
        HostVariantExt::Known {
            session: session.clone(),
            ext: None,
            refreshed: true
        }
    );
    // The host starts a game: its options go out at once.
    let mut block = [0u8; live_proto::session::VARIANT_EXT_LEN];
    block[..3].copy_from_slice(b"hx\x01");
    let ext = VariantExt::new(&block, 42);
    host.hle.set_session_variant_ext(Some(ext.clone()));
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items[0]
            .advertisement
            .variant_ext
            .is_some()
    });
    assert_eq!(host.hle.local_sessions()[0].variant_ext, Some(ext.clone()));
    assert_eq!(
        guest.hle.host_variant_ext(wait),
        HostVariantExt::Known {
            session,
            ext: Some(ext),
            refreshed: true
        }
    );
}
/// A Live host's rules IR hash rides on its advertisement beside the variant
/// options (docs/formats/rules/rules-engine.md, "Carrying a script"): a joined guest
/// reads it at its own game start, and a host that sets none leaves it out.
#[test]
fn guests_read_the_rules_hash_their_host_advertises() {
    use live_hle::HostRules;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    guest.logon();
    let wait = Duration::from_secs(5);
    assert_eq!(guest.hle.host_rules(wait), HostRules::NotJoined);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert!(created.data["advertisement"].get("rules").is_none());
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    let session = live_proto::sign::hex(&host.hle.local_sessions()[0].id);
    assert_eq!(
        guest.hle.host_rules(wait),
        HostRules::Known {
            session: session.clone(),
            rules: None,
            refreshed: true
        }
    );
    let hash = "5e".repeat(32);
    host.hle.set_session_rules(Some(hash.clone()));
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items[0]
            .advertisement
            .rules
            .is_some()
    });
    assert_eq!(
        host.hle.local_sessions()[0].rules.as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(
        guest.hle.host_rules(wait),
        HostRules::Known {
            session,
            rules: Some(hash),
            refreshed: true
        }
    );
}
/// A host's Firefight match (docs/formats/firefight/firefight.md, "Live") reaches its
/// open session at once and its guests read it back; leaving Firefight
/// clears it on the server and for the guests.
#[test]
fn guests_read_the_firefight_match_their_host_advertises() {
    use live_hle::HostFirefight;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    guest.logon();
    let wait = Duration::from_secs(5);
    assert_eq!(guest.hle.host_firefight(wait), HostFirefight::NotJoined);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert!(created.data["advertisement"].get("firefight").is_none());
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    let session = live_proto::sign::hex(&host.hle.local_sessions()[0].id);
    assert_eq!(
        guest.hle.host_firefight(wait),
        HostFirefight::Known {
            session: session.clone(),
            firefight: None,
            refreshed: true
        }
    );
    let crossfire = live_proto::session::Firefight {
        set: "Crossfire".into(),
        id: "5e".repeat(32),
        teams: 2,
        difficulty: 1,
        kit: 2,
    };
    host.hle.set_session_firefight(Some(crossfire.clone()));
    let advertised = || {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items[0]
            .advertisement
            .firefight
            .clone()
    };
    s.until(|| advertised().is_some());
    assert_eq!(advertised(), Some(crossfire.clone()));
    assert_eq!(
        host.hle.local_sessions()[0].firefight,
        Some(crossfire.clone())
    );
    assert_eq!(
        guest.hle.host_firefight(wait),
        HostFirefight::Known {
            session: session.clone(),
            firefight: Some(crossfire),
            refreshed: true
        }
    );
    // The host's next game is not Firefight: the session drops it.
    host.hle.set_session_firefight(None);
    s.until(|| advertised().is_none());
    assert_eq!(host.hle.local_sessions()[0].firefight, None);
    assert_eq!(
        guest.hle.host_firefight(wait),
        HostFirefight::Known {
            session,
            firefight: None,
            refreshed: true
        }
    );
}
/// Every presence set carries the console's build and capabilities
/// (docs/extensions/game/game-options.md section 3, "Older builds"), and a host names
/// the players whose build lacks one: here a guest on an older build.
#[test]
fn presence_says_what_a_build_can_do_and_the_host_names_older_players() {
    use live_hle::Lacking;
    use live_proto::capability::VARIANT_EXT;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Oldie");
    let c = s.account("Newbie");
    let world = |acc: &Account, port, build: Option<&str>, caps: &[&str]| {
        World::configured(
            &s.embedded.url,
            json!([acc.json()]),
            port,
            ServerOptions {
                request_timeout: Duration::from_secs(2),
                heartbeat_interval: Duration::from_millis(100),
                build: build.map(str::to_string),
                capabilities: caps.iter().map(|c| c.to_string()).collect(),
                ..Default::default()
            },
        )
    };
    let wait = Duration::from_secs(5);
    let mut host = world(&a, 31000, Some("a65fa01"), &[VARIANT_EXT]);
    assert_eq!(
        host.hle.players_lacking(VARIANT_EXT, &[b.xuid], wait),
        Lacking::Unknown("not signed in to a Live server")
    );
    let mut old = world(&b, 32000, None, &[]);
    // A bad build is left out rather than refused by the server.
    let mut new = world(&c, 33000, Some("NOT-HEX"), &[VARIANT_EXT]);
    host.logon();
    old.logon();
    new.logon();
    let signed_in = |x: Xuid| {
        s.events()
            .into_iter()
            .rfind(|e| e.kind == "SignedIn" && e.stream == live_proto::streams::presence(x))
            .unwrap()
            .data
    };
    let h = signed_in(a.xuid);
    assert_eq!(h["build"], "a65fa01");
    assert_eq!(h["capabilities"], json!([VARIANT_EXT]));
    let o = signed_in(b.xuid);
    assert!(o.get("build").is_none() && o.get("capabilities").is_none());
    let n = signed_in(c.xuid);
    assert!(n.get("build").is_none());
    assert_eq!(n["capabilities"], json!([VARIANT_EXT]));
    // A later presence change carries them too.
    host.hle.set_activity(Some("Slayer")).unwrap();
    s.until(|| {
        s.events().into_iter().any(|e| {
            e.kind == "PresenceChanged"
                && e.stream == live_proto::streams::presence(a.xuid)
                && e.data["build"] == "a65fa01"
        })
    });
    // An unknown xuid (a bot) is not named; the older guest is.
    assert_eq!(
        host.hle.players_lacking(
            VARIANT_EXT,
            &[c.xuid, b.xuid, Xuid(0x000b_0000_0000_0001)],
            wait
        ),
        Lacking::Known(vec!["Oldie".into()])
    );
    assert_eq!(
        host.hle.players_lacking(VARIANT_EXT, &[c.xuid], wait),
        Lacking::Known(Vec::new())
    );
}
/// The join gate refuses a co-op session whose level this console cannot
/// play when the title registers its key, so the title is never admitted to
/// it; a gate that accepts, or no gate, lets the join through.
#[test]
fn the_join_gate_refuses_a_coop_session_before_its_key_is_registered() {
    use live_hle::Joined;
    use live_proto::session::Campaign;
    use std::sync::Arc;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    friend_pair(&s, &a, &b);
    let port = game_port();
    let mut peer_port = game_port();
    while peer_port.abs_diff(port) <= 6 {
        peer_port = game_port();
    }
    let mut host = World::raw_network(&s.embedded.url, json!([a.json()]), Duration::from_secs(30), port);
    let mut guest = World::raw_network(&s.embedded.url, json!([b.json()]), Duration::from_secs(30), peer_port);
    host.logon();
    guest.logon();
    let campaign = Campaign {
        level: "zeta_a10".into(),
        campaign: Some("zeta".into()),
        name: None,
        difficulty: 1,
        fingerprint: Some("aa01".into()),
        skull_strengths: None,
        pools: None,
    };
    let other = Campaign { fingerprint: Some("bb02".into()), ..campaign.clone() };
    host.hle.set_coop(Some(other.clone()), None);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(host.call("XOnlineMatchSessionCreate", &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]), 0);
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    // The guest's gate: refuses a fingerprint it does not hold.
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    guest.hle.set_join_gate(Some(Arc::new(move |session: &str, c: &Campaign| {
        seen.lock().unwrap().push((session.to_owned(), c.clone()));
        if c.fingerprint.as_deref() == Some("aa01") {
            Ok(())
        } else {
            Err("other content".into())
        }
    })));
    let wait = Duration::from_secs(5);
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    // Refused: an error, no key, no joined session.
    assert_ne!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    assert_eq!(guest.hle.joined(wait), Joined::NotJoined);
    assert_eq!(asked.lock().unwrap().last().map(|(_, c)| c.clone()), Some(other));
    // The host's level matches now: the same call joins.
    host.hle.set_coop(Some(campaign.clone()), None);
    s.until(|| {
        s.events().into_iter().any(|e| {
            e.kind == "SessionUpdated" && e.data["campaign"]["fingerprint"] == json!("aa01")
        })
    });
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, _) = match_search(&mut guest, 1, 0, cap);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    assert_eq!(guest.hle.joined(wait).campaign(), Some(&campaign));
}
/// Co-op over Live (docs/live/coop/live-coop.md, "Co-op over Live built"): the
/// co-op screen arms a campaign on the host, so its lobby advertises as a
/// friends-only `coop` session naming the level and difficulty and presence
/// says "Co-op: <level>"; the screen's friends list and Invite send a game
/// invitation to that lobby; the invited guest finds the lobby and, once
/// joined, reads the campaign for its join screen. Leaving the co-op screen
/// turns the lobby back into a custom one.
#[test]
fn a_coop_lobby_advertises_its_campaign_and_the_invited_guest_reads_it() {
    use live_hle::Joined;
    use live_proto::session::{Campaign, Visibility};
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    let c = s.account("Stranger");
    friend_pair(&s, &a, &b);
    let port = game_port();
    let mut peer_port = game_port();
    while peer_port.abs_diff(port) <= 6 {
        peer_port = game_port();
    }
    let mut host = World::raw_network(
        &s.embedded.url,
        json!([a.json()]),
        Duration::from_secs(30),
        port,
    );
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_secs(30),
        peer_port,
    );
    let mut stranger = World::new(&s.embedded.url, &[&c]);
    host.logon();
    guest.logon();
    stranger.logon();
    let campaign = Campaign {
        level: "03a_oldmombasa".into(),
        campaign: None,
        name: Some("Outskirts".into()),
        difficulty: 2,
        fingerprint: None,
        skull_strengths: None,
        pools: None,
    };
    host.hle.set_coop(Some(campaign.clone()), Some(vec![0, 4]));
    assert_eq!(host.hle.coop(), Some(campaign.clone()));
    assert_eq!(host.hle.activity().as_deref(), Some("Co-op: Outskirts"));
    // The lobby the game advertises is a coop session, friends-only.
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let local = &host.hle.local_sessions()[0];
    assert_eq!(local.campaign, Some(campaign.clone()));
    assert_eq!(local.visibility, Visibility::Friends);
    assert_eq!(
        local.skulls,
        Some(vec![0, 4]),
        "the campaign skulls, not multiplayer ones"
    );
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert_eq!(created.data["advertisement"]["flags"], json!("coop"));
    assert_eq!(
        created.data["advertisement"]["campaign"],
        json!({"level": "03a_oldmombasa", "name": "Outskirts", "difficulty": 2})
    );
    assert_eq!(
        created.data["advertisement"]["visibility"],
        json!("friends")
    );
    let local_id = local.id;
    let session = live_proto::sign::hex(&local_id);
    // A stranger's browser does not list it; the friend's does.
    let cap = stranger.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    assert_eq!(match_search(&mut stranger, 1, 0, cap).2, 0);
    // The co-op screen's friends list, then Invite.
    let deadline = Instant::now() + Duration::from_secs(6);
    let friends = loop {
        let f = host.hle.friends(0);
        if f.iter().any(|f| f.xuid == b.xuid && f.online) {
            break f;
        }
        assert!(Instant::now() < deadline, "the friends list never filled");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(friends[0].gamertag, "Guest");
    assert_eq!(host.hle.friends(4), vec![], "no such controller");
    assert_eq!(host.hle.invite_to_lobby(0, b.xuid), Ok(session.clone()));
    assert_eq!(
        host.hle.invite_to_lobby(1, b.xuid).unwrap_err(),
        INVALID_USER
    );
    assert_eq!(guest.call("XOnlineFriendsStartup", &[0, OUT]), 0);
    let background = guest.u32(OUT);
    guest_until(&mut guest, |w| {
        w.call("XOnlineTaskContinue", &[background]) == TASK_RESULTS_AVAILABLE
    });
    let f = invited_friend(&mut guest, a.xuid);
    assert_eq!(f[40..48], local_id, "the invite names the co-op lobby");
    // The guest joins (registers the lobby's key) and reads the campaign.
    let wait = Duration::from_secs(5);
    assert_eq!(guest.hle.joined(wait), Joined::NotJoined);
    let cap = guest.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut guest, 1, 0, cap);
    assert_eq!(count, 1);
    let row = guest.u32(table);
    assert_eq!(guest.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    let joined = guest.hle.joined(wait);
    assert_eq!(joined.campaign(), Some(&campaign));
    let Joined::Known { session: read, .. } = &joined else {
        panic!("{joined:?}")
    };
    assert_eq!(read.host_gamertag, "Host");
    assert_eq!(read.advertisement.skulls, Some(vec![0, 4]));
    // Ping: the host's QoS responder echoes the guest's pings at the
    // session's endpoint; the guest's next ping carries its last round
    // trip, which the host shows and advertises.
    let fresh = Duration::from_secs(6);
    assert_eq!(
        host.hle.guest_ping(fresh),
        None,
        "no guest has reported yet"
    );
    let to = std::net::SocketAddrV4::new(read.endpoint.addr, read.endpoint.port);
    let timeout = Duration::from_secs(2);
    let first = guest
        .hle
        .ping_host(to, None, timeout)
        .expect("the host echoes");
    assert!((1..=live_proto::session::PING_MAX_MS).contains(&first));
    assert_eq!(
        host.hle.guest_ping(fresh),
        None,
        "the first ping reports nothing"
    );
    guest
        .hle
        .ping_host(to, Some(first), timeout)
        .expect("the host echoes");
    let reported = host.hle.guest_ping(fresh);
    assert_eq!(reported, Some(first));
    host.hle.set_coop_ping(reported);
    assert_eq!(host.hle.local_sessions()[0].ping_ms, Some(first));
    s.until(|| {
        s.events().into_iter().any(|e| {
            e.kind == "SessionUpdated"
                && e.stream == format!("session-{session}")
                && e.data["ping_ms"] == json!(first)
        })
    });
    // Nothing answers on a port with no responder.
    let nobody = std::net::SocketAddrV4::new(read.endpoint.addr, game_port());
    assert_eq!(
        guest
            .hle
            .ping_host(nobody, None, Duration::from_millis(200)),
        None
    );
    // Presence says what the host is doing.
    s.until(|| {
        s.presence()
            .iter()
            .any(|p| p.xuid == a.xuid && p.activity.as_deref() == Some("Co-op: Outskirts"))
    });
    // Leaving co-op turns the lobby back into a custom game.
    host.hle.set_coop(None, None);
    s.until(|| {
        s.events().into_iter().any(|e| {
            e.kind == "SessionUpdated"
                && e.stream == format!("session-{session}")
                && e.data["flags"] == json!("custom")
        })
    });
    assert_eq!(host.hle.local_sessions()[0].campaign, None);
    assert_eq!(
        host.hle.local_sessions()[0].ping_ms,
        None,
        "a custom game has no co-op ping"
    );
    assert_eq!(host.hle.activity(), None);
    assert!(guest.hle.joined(wait).campaign().is_none());
}
#[test]
fn browser_filters_stay_with_the_retail_search_and_refresh_host_metadata() {
    use live_proto::{
        optimatch::{PARAMS, Query, attr::HOPPER},
        session::{AttributeValue, BrowserFilters, BrowserMetadata, MapCategory},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Browser");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut reader = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    reader.logon();

    let clankers = Arc::new(AtomicBool::new(true));
    let flag = clankers.clone();
    host.hle.set_browser_probe(Arc::new(move |_, _| {
        Some(BrowserMetadata {
            clankers: Some(flag.load(Ordering::Relaxed)),
            game_type: Some(2),
            variant: Some("Short Team Night".into()),
            map_category: Some(MapCategory::Halo2),
        })
    }));
    attr(&host, MATCH_ATTR, HOPPER, u64::MAX);
    assert_eq!(
        host.call("XOnlineMatchSessionCreate", &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert!(s.events().iter().any(|event| {
        event.kind == "SessionCreated"
            && event.data["advertisement"]["browser"]["clankers"] == json!(true)
    }));

    let query = Query {
        hopper: -1,
        average: 0,
        lowest: None,
        highest: None,
        party: None,
        has_map_pack: false,
    };
    for (i, value) in query.to_params().into_iter().enumerate() {
        let at = MATCH_ATTR + i as u32 * 16;
        match value {
            AttributeValue::Integer(value) => attr(&reader, at, 0, value),
            AttributeValue::Null => attr(&reader, at, 0x00f0_0000, 0),
            other => panic!("unexpected browser parameter {other:?}"),
        }
    }
    let cap = reader.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let params = PARAMS as u32;
    let without = BrowserFilters { clankers: Some(false), ..Default::default() };
    reader.hle.set_browser_filters(without.clone());
    assert_eq!(match_search(&mut reader, 1, params, cap).2, 0);
    let status = reader.hle.browser_status();
    assert_eq!(status.matching, Some(0));
    assert_eq!(status.variants, ["Short Team Night"]);
    assert_eq!(status.filtering_supported, Some(true));
    assert_eq!(match_search(&mut reader, 1, 0, cap).2, 1);

    // A pending search cannot hand its old rows back after the filter changes,
    // even if the worker finished before the guest polled the handle.
    reader.hle.set_browser_filters(BrowserFilters::default());
    assert_eq!(
        reader.call("XOnlineMatchSearch", &[1, 50, params, MATCH_ATTR, cap, 0, OUT]),
        0
    );
    let stale = reader.u32(OUT);
    reader.hle.set_browser_filters(without);
    assert_eq!(reader.wait(stale), TASK_SUCCESS);
    assert_eq!(
        reader.call("XOnlineMatchSearchGetResults", &[stale, OUT, OUT + 4]),
        0
    );
    assert_eq!(reader.u32(OUT + 4), 0);
    assert_eq!(reader.hle.browser_status().matching, None);

    clankers.store(false, Ordering::Relaxed);
    host.hle.lobby_browser_changed(&host.rt.memory());
    s.until(|| {
        s.events().iter().any(|event| {
            event.kind == "SessionUpdated" && event.data["browser"]["clankers"] == json!(false)
        })
    });
    assert_eq!(match_search(&mut reader, 1, params, cap).2, 1);
    assert_eq!(reader.hle.browser_status().matching, Some(1));
}

/// The custom games browser (docs/live/live-custom-games.md) is the retail
/// System Link browser in its Live mode: its search is `0x0008fa80`'s
/// procedure 1 with 50 results, and `0x0008fb30` keeps rows with exactly
/// seven columns. The host's visibility setting decides who gets the row.
#[test]
fn browser_search_rows_follow_the_hosts_visibility_setting() {
    use live_hle::Visibility;
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Friend");
    let c = s.account("Stranger");
    friend_pair(&s, &a, &b);
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut friend = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    let mut stranger = World::raw_network(
        &s.embedded.url,
        json!([c.json()]),
        Duration::from_millis(100),
        33000,
    );
    host.logon();
    friend.logon();
    stranger.logon();
    assert_eq!(host.hle.session_visibility(), Visibility::Public);
    host.hle.set_session_visibility(Visibility::Friends);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 100 + u64::from(id));
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(host.hle.local_sessions()[0].visibility, Visibility::Friends);
    // The advertisement says so on the server.
    let doc: Value = s.get_as_operator("/v1/sessions?state=open&visibility=friends");
    assert_eq!(
        doc["items"],
        json!([]),
        "anonymous reads never see friends-only"
    );
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert_eq!(created.data["advertisement"]["visibility"], "friends");
    let cap = friend.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let (_, table, count) = match_search(&mut friend, 1, 0, cap);
    assert_eq!(count, 1, "the friend's browser lists it");
    let row = friend.u32(table);
    assert_eq!(
        friend.u32(row + 0x50),
        7,
        "seven columns, as 0x0008fb30 needs"
    );
    assert_eq!(friend.bytes(row + 20, 2), 31000u16.to_be_bytes());
    assert_eq!(
        match_search(&mut stranger, 1, 0, cap).2,
        0,
        "a stranger's does not"
    );
    // Changing the setting updates the open lobby at once, with a signed event.
    host.hle.set_session_visibility(Visibility::Public);
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items
            .len()
            == 1
    });
    assert_eq!(match_search(&mut stranger, 1, 0, cap).2, 1);
    host.hle.set_session_visibility(Visibility::Invite);
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items
            .is_empty()
    });
    assert_eq!(
        match_search(&mut friend, 1, 0, cap).2,
        0,
        "invite only: unlisted"
    );
    // The game's own updates carry the setting only when it changed.
    attr(&host, MATCH_ATTR, 3, 333);
    let id = host.hle.local_sessions()[0].id;
    let (lo, hi) = (
        u32::from_le_bytes(id[..4].try_into().unwrap()),
        u32::from_le_bytes(id[4..].try_into().unwrap()),
    );
    assert_eq!(
        host.call(
            "XOnlineMatchSessionUpdate",
            &[lo, hi, 2, 6, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let update = host.u32(OUT);
    assert_eq!(host.wait(update), TASK_SUCCESS);
    let updates: Vec<_> = s
        .events()
        .into_iter()
        .filter(|e| e.kind == "SessionUpdated")
        .map(|e| e.data.get("visibility").cloned())
        .collect();
    assert_eq!(
        updates,
        vec![Some(json!("public")), Some(json!("invite")), None]
    );
    // An invitation still finds it by id.
    assert_eq!(
        friend.call("XOnlineMatchSessionFindFromID", &[lo, hi, 0, OUT]),
        0
    );
    let find = friend.u32(OUT);
    assert_eq!(friend.wait(find), TASK_SUCCESS);
    assert_eq!(
        friend.call("XOnlineMatchSearchGetResults", &[find, OUT, OUT + 4]),
        0
    );
    assert_eq!(friend.u32(OUT + 4), 1);
}
/// The title's own party privacy, read through the embedder's probe when a
/// lobby is advertised, wins over the setting.
#[test]
fn the_titles_privacy_probe_decides_a_new_advertisement() {
    use live_hle::Visibility;
    const PRIVACY: u32 = DATA + 0x14000;
    let s = Server::new();
    let a = s.account("Host");
    let mut host = World::new(&s.embedded.url, &[&a]);
    host.logon();
    host.hle.set_session_visibility(Visibility::Public);
    host.hle
        .set_visibility_probe(Some(std::sync::Arc::new(|g: &runtime::Guest| {
            match g.u32(PRIVACY).ok()? {
                0 => Some(Visibility::Public),
                1 => Some(Visibility::Friends),
                2 => Some(Visibility::Invite),
                _ => None,
            }
        })));
    host.word(PRIVACY, 2);
    for (i, id) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, id, 1);
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 7, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    assert_eq!(host.hle.session_visibility(), Visibility::Invite);
    let created = s
        .events()
        .into_iter()
        .find(|e| e.kind == "SessionCreated")
        .unwrap();
    assert_eq!(created.data["advertisement"]["visibility"], "invite");
    assert!(
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items
            .is_empty()
    );
}
#[test]
fn sessions_typed_results_are_owned_bounded_and_signout_closes_advertisement() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Peer");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut peer = World::new(&s.embedded.url, &[&b]);
    let logon = host.logon();
    peer.logon();
    host.put(
        BUFFER,
        &"Héllo"
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    attr(&host, MATCH_ATTR, 0x100001, u64::from(BUFFER));
    host.put(BUFFER + 100, &[10, 20, 30]);
    attr(
        &host,
        MATCH_ATTR + 16,
        0x200002,
        (3u64 << 32) | u64::from(BUFFER + 100),
    );
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 2, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let task = host.u32(OUT);
    assert_eq!(host.wait(task), TASK_SUCCESS);
    host.put(BUFFER, &[0xff; 120]); // No guest pointers escape into the worker.
    let (_, table, n) = match_search(&mut peer, 42, 0, 0x2000);
    assert_eq!(n, 1);
    let row = peer.u32(table);
    peer.word(MATCH_SPEC, 0x100000);
    peer.word(MATCH_SPEC + 4, 20);
    peer.word(MATCH_SPEC + 8, 0x200000);
    peer.word(MATCH_SPEC + 12, 8);
    peer.put(BUFFER, &[0xcc; 40]);
    assert_eq!(
        peer.call("XOnlineMatchSearchParse", &[row, 2, MATCH_SPEC, BUFFER]),
        0
    );
    let expected: Vec<_> = "Héllo"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(peer.bytes(BUFFER, expected.len()), expected);
    assert_eq!(
        peer.bytes(BUFFER + 20, 10),
        vec![3, 0, 10, 20, 30, 0, 0, 0, 0, 0]
    );
    assert_eq!(peer.bytes(BUFFER + 30, 10), vec![0xcc; 10]);
    peer.word(MATCH_SPEC + 4, 2);
    peer.put(BUFFER, &[0xcc; 40]);
    assert_eq!(
        peer.call("XOnlineMatchSearchParse", &[row, 2, MATCH_SPEC, BUFFER]),
        BUFFER_TOO_SMALL
    );
    assert_eq!(peer.bytes(BUFFER, 40), vec![0xcc; 40]);
    assert_eq!(host.call("XOnlineTaskClose", &[logon]), 0);
    s.until(|| {
        s.get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items
            .is_empty()
    });
    assert!(s.events().iter().any(|e| e.kind == "SessionDeleted"));
}

// Invitations are discovered over HTTP only; the transport proof uses no
// broadcast peers or synthetic networking bypass.
const INV_FRIEND: u32 = DATA + 0x11000;
const INV_RECORD: u32 = DATA + 0x12000;
const INV_ANSWER: u32 = DATA + 0x13000;
fn friend_pair(server: &Server, a: &Account, b: &Account) {
    for (signer, kind) in [(a, types::FRIEND_REQUESTED), (b, types::FRIEND_ACCEPTED)] {
        let author = format!("acct:{}@{}", signer.xuid, server.discovery.id);
        let event = live_proto::sign::EventBody::at_unix(
            &signer.key,
            &author,
            &live_proto::streams::account(signer.xuid),
            kind,
            json!({"from":a.xuid,"to":b.xuid}),
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .sign(&signer.key);
        let token = sign::issue_token(
            &signer.key,
            &author,
            &server.discovery.id,
            lxm::EVENTS_WRITE,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        server
            .agent
            .post(&server.url("/v1/events"))
            .set("authorization", &format!("Bearer {token}"))
            .set("content-type", "application/jose")
            .send_string(&event)
            .unwrap();
    }
}
fn friend_event(server: &Server, signer: &Account, kind: &str, data: serde_json::Value) {
    let author = format!("acct:{}@{}", signer.xuid, server.discovery.id);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let event = live_proto::sign::EventBody::at_unix(
        &signer.key,
        &author,
        &live_proto::streams::account(signer.xuid),
        kind,
        data,
        now,
    )
    .sign(&signer.key);
    let token = sign::issue_token(
        &signer.key,
        &author,
        &server.discovery.id,
        lxm::EVENTS_WRITE,
        now,
    );
    server
        .agent
        .post(&server.url("/v1/events"))
        .set("authorization", &format!("Bearer {token}"))
        .set("content-type", "application/jose")
        .send_string(&event)
        .unwrap();
}
fn friend_record(w: &World, xuid: Xuid) {
    let mut f = [0; 86];
    f[..8].copy_from_slice(&xuid.0.to_le_bytes());
    w.put(INV_FRIEND, &f);
}
fn friend_events(s: &Server, kind: &str, from: Xuid, to: Xuid) -> bool {
    s.events().iter().any(|e| {
        e.kind == kind
            && e.data["from"] == from.to_string()
            && e.data["to"] == to.to_string()
    })
}
#[test]
fn friend_request_answers_and_removals_are_signed_events() {
    let s = Server::new();
    let a = s.account("Asker");
    let b = s.account("Answerer");
    let c = s.account("Decliner");
    let mut asker = World::new(&s.embedded.url, &[&a]);
    let mut answerer = World::new(&s.embedded.url, &[&b]);
    asker.logon();
    answerer.logon();
    friend_event(&s, &a, types::FRIEND_REQUESTED, json!({"from":a.xuid,"to":b.xuid}));
    friend_event(&s, &c, types::FRIEND_REQUESTED, json!({"from":c.xuid,"to":b.xuid}));

    // Yes (1) accepts and returns at once; the request is the answerer's.
    friend_record(&answerer, a.xuid);
    assert_eq!(answerer.call("XOnlineFriendsAnswerRequest", &[0, INV_FRIEND, 1]), 0);
    guest_until(&mut answerer, |_| {
        friend_events(&s, types::FRIEND_ACCEPTED, a.xuid, b.xuid)
    });
    // No (0) declines; the friends list then shows the first as a friend.
    friend_record(&answerer, c.xuid);
    assert_eq!(answerer.call("XOnlineFriendsAnswerRequest", &[0, INV_FRIEND, 0]), 0);
    guest_until(&mut answerer, |_| {
        friend_events(&s, types::FRIEND_DECLINED, c.xuid, b.xuid)
    });
    guest_until(&mut answerer, |w| {
        let n = w.call("XOnlineFriendsGetLatest", &[0, 100, INV_RECORD]);
        (0..n).any(|i| w.rt.memory().u64(INV_RECORD + i * 86).unwrap() == a.xuid.0)
    });
    // An answer outside the enum is refused.
    assert_ne!(answerer.call("XOnlineFriendsAnswerRequest", &[0, INV_FRIEND, 3]), 0);

    // Remove ends the friendship.
    friend_record(&answerer, a.xuid);
    assert_eq!(answerer.call("XOnlineFriendsRemove", &[0, INV_FRIEND]), 0);
    guest_until(&mut answerer, |_| {
        s.events().iter().any(|e| {
            e.kind == types::FRIEND_REMOVED
                && e.data["by"] == b.xuid.to_string()
                && e.data["friend"] == a.xuid.to_string()
        })
    });
    guest_until(&mut answerer, |w| {
        let n = w.call("XOnlineFriendsGetLatest", &[0, 100, INV_RECORD]);
        (0..n).all(|i| w.rt.memory().u64(INV_RECORD + i * 86).unwrap() != a.xuid.0)
    });
}
#[test]
fn friend_requests_made_in_the_game_reach_the_server_and_can_be_answered() {
    let s = Server::new();
    let a = s.account("Asker");
    let b = s.account("Answerer");
    let c = s.account("Namesake");
    let mut asker = World::new(&s.embedded.url, &[&a]);
    let mut answerer = World::new(&s.embedded.url, &[&b]);
    let mut namesake = World::new(&s.embedded.url, &[&c]);
    asker.logon();
    answerer.logon();
    namesake.logon();

    // By xuid: the task completes once the server has the request.
    let (blo, bhi) = (b.xuid.0 as u32, (b.xuid.0 >> 32) as u32);
    assert_eq!(
        asker.call("XOnlineFriendsRequestEx", &[0, blo, bhi, 0, 0, 0, OUT]),
        0
    );
    let task = asker.u32(OUT);
    assert_eq!(asker.wait(task), TASK_SUCCESS);
    assert!(friend_events(&s, types::FRIEND_REQUESTED, a.xuid, b.xuid));

    // By name.
    asker.put(BUFFER, b"Namesake\0");
    assert_eq!(
        asker.call("XOnlineFriendsRequestByNameEx", &[0, BUFFER, 0, 0, OUT]),
        0
    );
    let task = asker.u32(OUT);
    assert_eq!(asker.wait(task), TASK_SUCCESS);
    assert!(friend_events(&s, types::FRIEND_REQUESTED, a.xuid, c.xuid));

    // An unknown name fails its task with a status, not a crash.
    asker.put(BUFFER, b"Nobody\0");
    assert_eq!(
        asker.call("XOnlineFriendsRequestByNameEx", &[0, BUFFER, 0, 0, OUT]),
        0
    );
    let task = asker.u32(OUT);
    assert_eq!(asker.wait(task), FRIEND_NOT_FOUND);

    // The answerer sees the request pending and accepts it.
    guest_until(&mut answerer, |w| {
        let n = w.call("XOnlineFriendsGetLatest", &[0, 100, INV_RECORD]);
        (0..n).any(|i| {
            w.rt.memory().u64(INV_RECORD + i * 86).unwrap() == a.xuid.0
                && w.u32(INV_RECORD + i * 86 + 28) & 0x80000000 != 0
        })
    });
    friend_record(&answerer, a.xuid);
    assert_eq!(
        answerer.call("XOnlineFriendsAnswerRequest", &[0, INV_FRIEND, 1]),
        0
    );
    guest_until(&mut answerer, |_| {
        friend_events(&s, types::FRIEND_ACCEPTED, a.xuid, b.xuid)
    });
}
fn wide_text(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
/// Composes a generic text message in `w` and sends it to `to` with the
/// game's XOnlineMessageSend; the send's task.
fn send_text(w: &mut World, to: Xuid, text: &str) -> u32 {
    assert_eq!(
        w.call("XOnlineMessageCreate", &[1, 0, 0, 0, 0, 0x08, 0x4ec0, OUT]),
        0
    );
    let msg = w.u32(OUT);
    let bytes = wide_text(text);
    w.put(BUFFER, &bytes);
    assert_eq!(
        w.call(
            "XOnlineMessageSetProperty",
            &[msg, 0x6c4, bytes.len() as u32, BUFFER, 0]
        ),
        0
    );
    w.put(INV_FRIEND, &to.0.to_le_bytes());
    w.word(INV_FRIEND + 8, 0);
    assert_eq!(
        w.call("XOnlineMessageSend", &[0, msg, 1, INV_FRIEND, 0, OUT]),
        0
    );
    let task = w.u32(OUT);
    assert_eq!(w.call("XOnlineMessageDestroy", &[msg]), 0);
    task
}
fn text_events(s: &Server, kind: &str) -> Vec<WireEvent> {
    s.events().into_iter().filter(|e| e.kind == kind).collect()
}
#[test]
fn friends_text_messages_reach_the_inbox_and_delete_on_the_server() {
    let s = Server::new();
    let a = s.account("Sender");
    let b = s.account("Reader");
    let c = s.account("Stranger");
    friend_pair(&s, &a, &b);
    let mut sender = World::new(&s.embedded.url, &[&a]);
    let mut reader = World::new(&s.embedded.url, &[&b]);
    let mut stranger = World::new(&s.embedded.url, &[&c]);
    sender.logon();
    reader.logon();
    stranger.logon();

    // A sends B a message: the task reports the server's answer, and the
    // mailbox has the signed event with the text.
    let text = "Hello \u{96ea} from the game";
    let task = send_text(&mut sender, b.xuid, text);
    assert_eq!(sender.wait(task), TASK_SUCCESS);
    let sent = text_events(&s, live_proto::mailbox::TEXT_SENT);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].data["text"], text);
    assert_eq!(sent[0].data["from"], a.xuid.to_string());
    assert_eq!(sent[0].stream, live_proto::mailbox::stream(b.xuid));

    // B's inbox lists it with the sender and the text.
    guest_until(&mut reader, |w| {
        w.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]) == 0 && w.u32(OUT) == 1
    });
    assert_eq!(reader.bytes(INV_RECORD, 8), a.xuid.0.to_le_bytes());
    assert_eq!(reader.bytes(INV_RECORD + 12, 1), vec![1]);
    assert_eq!(reader.bytes(INV_RECORD + 48, 6), b"Sender");
    let message = reader.u32(INV_RECORD + 32);
    assert_eq!(
        reader.call("XOnlineGetNotificationEx", &[0, OUT, OUT + 16]),
        1
    );
    assert_eq!(reader.bytes(OUT, 1), vec![1]);
    assert_eq!(reader.u32(OUT + 1), message);
    assert_eq!(
        reader.call("XOnlineGetNotificationEx", &[0, OUT, OUT + 16]),
        0,
        "one toast per message"
    );
    assert_eq!(
        reader.call("XOnlineMessageDetails", &[0, message, 0, 0, 0, OUT]),
        0
    );
    let details = reader.u32(OUT);
    assert_eq!(reader.wait(details), TASK_SUCCESS);
    let expected = wide_text(text);
    assert_eq!(
        reader.call(
            "XOnlineMessageDetailsGetResultsProperty",
            &[details, 0x6c4, 256, BUFFER, OUT, OUT + 4]
        ),
        0
    );
    assert_eq!(reader.u32(OUT), expected.len() as u32);
    assert_eq!(reader.bytes(BUFFER, expected.len()), expected);
    assert_eq!(
        reader.call(
            "XOnlineMessageDetailsGetResultsProperty",
            &[details, 0x3c2, 256, BUFFER, OUT, OUT + 4]
        ),
        MESSAGE_PROPERTY_NOT_FOUND
    );
    assert_eq!(reader.call("XOnlineTaskClose", &[details]), 0);

    // Deleting it removes it on the server and from the list.
    assert_eq!(reader.call("XOnlineMessageDelete", &[0, message, 0]), 0);
    guest_until(&mut reader, |_| {
        text_events(&s, live_proto::mailbox::TEXT_DELETED)
            .iter()
            .any(|e| e.data["message_id"] == sent[0].position)
    });
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            reader.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
            0
        );
        assert_eq!(reader.u32(OUT), 0, "still gone after the next refresh");
    }

    // A stranger is refused: the task fails and nothing is stored.
    let task = send_text(&mut stranger, b.xuid, "let me in");
    assert_eq!(stranger.wait(task), FRIEND_NOT_FOUND);
    assert_eq!(text_events(&s, live_proto::mailbox::TEXT_SENT).len(), 1);
}
fn guest_until(w: &mut World, mut condition: impl FnMut(&mut World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !condition(w) {
        assert!(Instant::now() < deadline, "guest invite refresh timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn invite_host(w: &mut World) -> (u32, u32) {
    assert_eq!(
        w.call("XOnlineMatchSessionCreate", &[1, 7, 0, 0, 0, 0, 0, OUT]),
        0
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineMatchSessionGetInfo", &[task, MATCH_ID, MATCH_KEY]),
        0
    );
    (w.u32(MATCH_ID), w.u32(MATCH_ID + 4))
}
fn invited_friend(w: &mut World, from: Xuid) -> Vec<u8> {
    guest_until(w, |w| {
        let count = w.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        (0..count).any(|i| {
            w.rt.memory().u64(INV_FRIEND + i * 86).unwrap() == from.0
                && w.u32(INV_FRIEND + i * 86 + 28) & 0x08000000 != 0
        })
    });
    let count = w.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
    let at = (0..count)
        .find(|i| w.rt.memory().u64(INV_FRIEND + i * 86).unwrap() == from.0)
        .unwrap();
    w.bytes(INV_FRIEND + at * 86, 86)
}
fn game_answer_info(w: &World, f: &[u8]) {
    w.put(INV_ANSWER, &f[..28]);
    w.put(INV_ANSWER + 28, &f[48..52]);
    w.put(INV_ANSWER + 32, &f[40..48]);
    w.put(INV_ANSWER + 40, &f[32..40]);
}
fn game_port() -> u16 {
    loop {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let p = socket.local_addr().unwrap().port();
        if p <= 65529 {
            return p;
        }
    }
}
fn address(ip: Ipv4Addr, port: u16) -> [u8; 16] {
    let mut b = [0; 16];
    b[..2].copy_from_slice(&2u16.to_le_bytes());
    b[2..4].copy_from_slice(&port.to_be_bytes());
    b[4..8].copy_from_slice(&ip.octets());
    b
}
fn udp_socket(w: &mut World) -> u32 {
    let socket = w.call("socket", &[2, 2, 17]);
    assert_ne!(socket, u32::MAX);
    w.put(BUFFER, &address(Ipv4Addr::LOCALHOST, 1000));
    assert_eq!(w.call("bind", &[socket, BUFFER, 16]), 0);
    w.word(OUT, 1000);
    assert_eq!(w.call("setsockopt", &[socket, 0xffff, 0x1006, OUT, 4]), 0);
    socket
}
#[test]
fn invites_message_accept_find_and_join_exchange_datagrams_without_broadcast() {
    let version = live_proto::replication::STOCK;
    exercise_live_invite(version, version);
}

#[test]
fn live_invites_refuse_both_mixed_replication_versions() {
    use live_proto::replication::{CREATURE_PROBE, STOCK};

    exercise_live_invite(STOCK, CREATURE_PROBE);
    exercise_live_invite(CREATURE_PROBE, STOCK);
}

fn exercise_live_invite(host_version: u16, peer_version: u16) {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Joiner");
    friend_pair(&s, &a, &b);
    let port = game_port();
    let mut peer_port = game_port();
    while peer_port.abs_diff(port) <= 6 {
        peer_port = game_port();
    }
    let mut host = World::raw_network(
        &s.embedded.url,
        json!([a.json()]),
        Duration::from_secs(30),
        port,
    );
    let mut peer = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_secs(30),
        peer_port,
    );
    host.hle.set_replication_version(host_version);
    peer.hle.set_replication_version(peer_version);
    host.logon();
    peer.logon();
    let (lo, hi) = invite_host(&mut host);
    host.put(MATCH_ATTR, &b.xuid.0.to_le_bytes());
    host.word(MATCH_ATTR + 8, 0);
    assert_eq!(
        host.call(
            "XOnlineGameInviteSend",
            &[0, 1, MATCH_ATTR, lo, hi, 0, 0, 0, OUT]
        ),
        0
    );
    let send = host.u32(OUT);
    assert_eq!(host.wait(send), TASK_SUCCESS);
    assert_eq!(peer.call("XOnlineFriendsStartup", &[0, OUT]), 0);
    let background = peer.u32(OUT);
    guest_until(&mut peer, |w| {
        w.call("XOnlineTaskContinue", &[background]) == TASK_RESULTS_AVAILABLE
    });
    let f = invited_friend(&mut peer, a.xuid);
    assert_eq!(
        u64::from_le_bytes(f[40..48].try_into().unwrap()),
        u64::from(lo) | (u64::from(hi) << 32)
    );
    assert_eq!(
        peer.call("XOnlineGetNotificationEx", &[0, OUT, OUT + 16]),
        1
    );
    assert_eq!(peer.bytes(OUT, 1), vec![3]);
    let message = peer.u32(OUT + 1);
    assert_eq!(
        peer.call("XOnlineGetNotificationEx", &[0, OUT, OUT + 16]),
        0,
        "one toast per invite"
    );
    assert_eq!(
        peer.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
        0
    );
    assert_eq!(peer.u32(OUT), 1);
    assert_eq!(peer.u32(INV_RECORD + 32), message);
    assert_eq!(peer.bytes(INV_RECORD, 8), a.xuid.0.to_le_bytes());
    assert_eq!(peer.bytes(INV_RECORD + 12, 1), vec![3]);
    assert_eq!(
        peer.call("XOnlineMessageDetails", &[0, message, 0, 0, 0, OUT]),
        0
    );
    let details = peer.u32(OUT);
    assert_eq!(peer.wait(details), TASK_SUCCESS);
    assert_eq!(
        peer.call(
            "XOnlineMessageDetailsGetResultsProperty",
            &[details, 0x581, 8, BUFFER, OUT, OUT + 4]
        ),
        0
    );
    assert_eq!(peer.bytes(BUFFER, 8), f[40..48]);
    assert_eq!(peer.u32(OUT), 8);
    assert_eq!(peer.call("XOnlinePresenceInit", &[0, 0, OUT]), 0);
    let presence = peer.u32(OUT);
    assert_eq!(peer.wait(presence), TASK_SUCCESS);
    peer.put(INV_ANSWER, &a.xuid.0.to_le_bytes());
    peer.word(INV_ANSWER + 8, 0);
    assert_eq!(
        peer.call("XOnlinePresenceAdd", &[presence, 9, 1, INV_ANSWER]),
        0
    );
    assert_eq!(
        peer.call("XOnlinePresenceGetLatest", &[presence, 9, 1, BUFFER]),
        0
    );
    assert_eq!(peer.bytes(BUFFER, 8), a.xuid.0.to_le_bytes());
    assert_ne!(peer.u32(BUFFER + 12) & 0x08000000, 0);
    assert_eq!(peer.bytes(BUFFER + 16, 8), f[40..48]);
    game_answer_info(&peer, &f);
    assert_eq!(
        peer.call("XOnlineGameInviteAnswer", &[0, INV_ANSWER, 1, 0, OUT]),
        0
    );
    let accept = peer.u32(OUT);
    assert_eq!(peer.wait(accept), TASK_SUCCESS);
    peer.put(INV_RECORD, &[0xcc; 160]);
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        0
    );
    assert_eq!(peer.bytes(INV_RECORD, 86), f);
    assert_eq!(peer.bytes(INV_RECORD + 86, 2), vec![0; 2]);
    assert_eq!(peer.bytes(INV_RECORD + 88, 8), b.xuid.0.to_le_bytes());
    assert!(peer.rt.memory().u64(INV_RECORD + 100).unwrap() > 0);
    assert_eq!(peer.bytes(INV_RECORD + 108, 8), b.xuid.0.to_le_bytes());
    assert_eq!(peer.bytes(INV_RECORD + 156, 4), vec![0xcc; 4]);
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE,
        "accepted records are consumed"
    );
    assert_eq!(peer.bytes(INV_RECORD, 156), vec![0; 156]);
    assert_eq!(
        peer.call("XOnlineMessageDelete", &[0, message, 0]),
        0,
        "delete after acceptance acknowledges an already handled ID"
    );
    assert_eq!(
        peer.call("XOnlineMatchSessionFindFromID", &[lo, hi, 0, OUT]),
        0
    );
    let find = peer.u32(OUT);
    assert_eq!(peer.wait(find), TASK_SUCCESS);
    assert_eq!(
        peer.call("XOnlineMatchSearchGetResults", &[find, OUT, OUT + 4]),
        0
    );
    assert_eq!(peer.u32(OUT + 4), 1);
    let row = peer.u32(peer.u32(OUT));
    assert_eq!(peer.call("XNetRegisterKey", &[row + 4, row + 0x30]), 0);
    assert_eq!(
        peer.call("XNetXnAddrToInAddr", &[row + 12, row + 4, OUT]),
        0
    );
    let ip = peer.u32(OUT);
    assert_eq!(peer.call("XNetConnect", &[ip]), 0);
    assert_eq!(peer.call("XNetGetConnectStatus", &[ip]), 2);
    // The session's actual host key and zero remote HLE key still identify
    // the same QoS listener; no exchange key is published by the server.
    assert_eq!(host.call("XNetRegisterKey", &[MATCH_ID, MATCH_KEY]), 0);
    host.put(BUFFER, b"synthetic-lobby");
    assert_eq!(
        host.call(
            "XNetQosListen",
            &[MATCH_ID, BUFFER, 15, 2_000_000, 1 | 4 | 8]
        ),
        0
    );
    peer.word(MATCH_ATTR, row + 12);
    peer.word(MATCH_ATTR + 4, row + 4);
    peer.word(MATCH_ATTR + 8, row + 0x30);
    assert_eq!(
        peer.call(
            "XNetQosLookup",
            &[
                1,
                MATCH_ATTR,
                MATCH_ATTR + 4,
                MATCH_ATTR + 8,
                0,
                0,
                0,
                3,
                0,
                0,
                0,
                OUT
            ]
        ),
        0
    );
    let qos = peer.u32(OUT);
    assert_eq!(peer.u32(qos + 4), 0);
    if host_version != peer_version {
        // The invite reaches FindFromID, but QoS denies the session
        // before the guest can obtain the title's admission data.
        assert_eq!(peer.bytes(qos + 8, 1), vec![7]);
        assert_eq!(peer.bytes(qos + 14, 2), vec![0, 0]);
        assert_eq!(peer.u32(qos + 16), 0);
        assert_eq!(peer.call("XNetQosRelease", &[qos]), 0);
        return;
    }
    assert_eq!(peer.bytes(qos + 8, 1), vec![0xb]);
    assert_eq!(peer.bytes(peer.u32(qos + 16), 15), b"synthetic-lobby");
    assert_eq!(peer.call("XNetQosRelease", &[qos]), 0);
    let hs = udp_socket(&mut host);
    let ps = udp_socket(&mut peer);
    peer.put(BUFFER, b"join");
    peer.put(
        BUFFER + 100,
        &address(Ipv4Addr::from(ip.to_le_bytes()), 1000),
    );
    assert_eq!(
        peer.call("sendto", &[ps, BUFFER, 4, 0, BUFFER + 100, 16]),
        4
    );
    host.word(OUT, 16);
    assert_eq!(
        host.call("recvfrom", &[hs, BUFFER, 64, 0, BUFFER + 100, OUT]),
        4
    );
    assert_eq!(host.bytes(BUFFER, 4), b"join");
    host.put(BUFFER, b"welcome");
    assert_eq!(
        host.call("sendto", &[hs, BUFFER, 7, 0, BUFFER + 100, 16]),
        7
    );
    assert_eq!(peer.call("recv", &[ps, BUFFER, 64, 0]), 7);
    assert_eq!(peer.bytes(BUFFER, 7), b"welcome");
    assert_eq!(host.call("closesocket", &[hs]), 0);
    assert_eq!(peer.call("closesocket", &[ps]), 0);
    for task in [details, accept, find, background, presence] {
        assert_eq!(peer.call("XOnlineTaskClose", &[task]), 0);
    }
    assert_eq!(host.call("XOnlineTaskClose", &[send]), 0);
    assert_eq!(
        peer.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
        0
    );
    assert_eq!(peer.u32(OUT), 0);
    let events = s.events();
    assert!(events.iter().any(|e| e.kind == live_proto::mailbox::SENT));
    assert!(
        events
            .iter()
            .any(|e| e.kind == live_proto::mailbox::ANSWERED && e.data["answer"] == "accept")
    );
}
#[test]
fn invites_friend_send_decline_remove_accept_and_join_are_asynchronous() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Joiner");
    friend_pair(&s, &a, &b);
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut peer = World::new(&s.embedded.url, &[&b]);
    host.logon();
    peer.logon();
    let (lo, hi) = invite_host(&mut host);
    // Two friends prove the retail 86-byte array stride, including the second recipient.
    let c = s.account("Third");
    friend_pair(&s, &a, &c);
    let mut third = World::new(&s.embedded.url, &[&c]);
    third.logon();
    let mut f = [0; 86];
    f[..8].copy_from_slice(&b.xuid.0.to_le_bytes());
    host.put(INV_FRIEND, &f);
    f[..8].copy_from_slice(&c.xuid.0.to_le_bytes());
    host.put(INV_FRIEND + 86, &f);
    assert_eq!(
        host.call("XOnlineFriendsGameInvite", &[0, lo, hi, 2, INV_FRIEND]),
        0
    );
    let _ = invited_friend(&mut third, a.xuid);
    assert_eq!(
        third.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
        0
    );
    assert_eq!(third.u32(OUT), 1);
    let third_message = third.u32(INV_RECORD + 32);
    assert_eq!(
        third.call("XOnlineMessageDelete", &[0, third_message, 0]),
        0
    );
    guest_until(&mut third, |w| {
        assert_eq!(
            w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
            NO_ACCEPTED_INVITE
        );
        s.events().iter().any(|e| {
            e.kind == live_proto::mailbox::ANSWERED
                && e.data["by"] == c.xuid.to_string()
                && e.data["answer"] == "remove"
        })
    });

    let f = invited_friend(&mut peer, a.xuid);
    peer.put(INV_FRIEND, &f);
    assert_eq!(
        peer.call("XOnlineFriendsAnswerGameInvite", &[0, INV_FRIEND, 0]),
        0
    );
    guest_until(&mut peer, |w| {
        w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]);
        s.events().iter().any(|e| {
            e.kind == live_proto::mailbox::ANSWERED
                && e.data["by"] == b.xuid.to_string()
                && e.data["answer"] == "decline"
        })
    });
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    for answer in [2, 1] {
        assert_eq!(
            host.call("XOnlineFriendsGameInvite", &[0, lo, hi, 1, INV_FRIEND]),
            0
        );
        let f = invited_friend(&mut peer, a.xuid);
        peer.put(INV_FRIEND, &f);
        assert_eq!(
            peer.call("XOnlineFriendsAnswerGameInvite", &[0, INV_FRIEND, answer]),
            0
        );
        if answer == 1 {
            guest_until(&mut peer, |w| {
                w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]) == 0
            });
        } else {
            guest_until(&mut peer, |w| {
                w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]);
                s.events().iter().any(|e| {
                    e.kind == live_proto::mailbox::ANSWERED
                        && e.data["by"] == b.xuid.to_string()
                        && e.data["answer"] == "remove"
                })
            });
        }
    }
    // Joining an already playing friend needs no invitation: it resolves the
    // signed-in user's actual friendship and the friend's open session first.
    assert_eq!(peer.call("XOnlineFriendsJoinGame", &[0, INV_FRIEND]), 0);
    guest_until(&mut peer, |w| {
        w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]) == 0
    });
    assert_eq!(peer.bytes(INV_RECORD + 40, 8), host.bytes(MATCH_ID, 8));
}

fn resolve_link(peer: &World, id: &str) -> Result<live_hle::join_resolver::ResolvedJoin, String> {
    let lookup = peer.hle.resolve_join_link(id)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = lookup.poll() {
            return result;
        }
        assert!(Instant::now() < deadline, "join lookup timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_join_link_resolves_as_the_console_account_and_delivers_an_accepted_invite_once() {
    let server = Server::new();
    let a = server.account("Host");
    let b = server.account("Friend");
    let c = server.account("Stranger");
    friend_pair(&server, &a, &b);
    let mut host = World::new(&server.embedded.url, &[&a]);
    let mut peer = World::new(&server.embedded.url, &[&b]);
    let mut stranger = World::new(&server.embedded.url, &[&c]);
    host.logon();
    let logon = peer.logon();
    stranger.logon();
    host.hle
        .set_session_visibility(live_hle::Visibility::Friends);
    invite_host(&mut host);
    let id = live_proto::sign::hex(&host.bytes(MATCH_ID, 8));
    assert!(peer.hle.join_link_ready());
    assert!(peer.hle.resolve_join_link("../bad").is_err());
    assert_eq!(
        resolve_link(&stranger, &id).err().as_deref(),
        Some("Only Host's friends can join this game.")
    );
    let join = resolve_link(&peer, &id).unwrap();
    assert_eq!(join.host(), "Host");
    assert_eq!(join.controller(), 0);
    drop(peer.hle.accept_join_link(join).unwrap());
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    let receipt = peer
        .hle
        .accept_join_link(resolve_link(&peer, &id).unwrap())
        .unwrap();
    assert!(!receipt.consumed());
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        0
    );
    assert!(receipt.consumed());
    assert_eq!(peer.bytes(INV_RECORD + 40, 8), host.bytes(MATCH_ID, 8));
    assert_eq!(peer.bytes(INV_RECORD + 88, 8), b.xuid.0.to_le_bytes());
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    let stale = resolve_link(&peer, &id).unwrap();
    assert_eq!(peer.call("XOnlineTaskClose", &[logon]), 0);
    assert!(peer.hle.accept_join_link(stale).is_err());
    assert!(!peer.hle.join_link_ready());
}

#[test]
fn zero_count_lobby_advertisements_follow_the_host_squad_capacity() {
    let server = Server::new();
    let a = server.account("Host");
    let b = server.account("Joiner");
    let mut host = World::new(&server.embedded.url, &[&a]);
    let mut peer = World::new(&server.embedded.url, &[&b]);
    host.logon();
    peer.logon();
    assert_eq!(
        host.call("XOnlineMatchSessionCreate", &[0, 0, 0, 0, 0, 0, 0, OUT]),
        OK
    );
    let task = host.u32(OUT);
    assert_eq!(host.wait(task), TASK_SUCCESS);
    assert_eq!(
        host.call("XOnlineMatchSessionGetInfo", &[task, MATCH_ID, MATCH_KEY]),
        OK
    );
    let id = live_proto::sign::hex(&host.bytes(MATCH_ID, 8));
    let capacity = |filled, open| live_hle::SessionSlots {
        public_filled: filled,
        public_open: open,
        ..Default::default()
    };
    for slots in [capacity(1, 1), capacity(2, 0)] {
        server.until(|| {
            host.hle.sync_squad_slots(slots);
            host.hle.local_sessions()[0].slots == slots
        });
        let join = resolve_link(&peer, &id);
        if slots.public_open == 0 {
            assert_eq!(join.err().as_deref(), Some("Host's game is full."));
        } else {
            assert!(join.is_ok());
        }
    }
    // A title update with reserved seats takes ownership back.
    let lo = host.u32(MATCH_ID);
    let hi = host.u32(MATCH_ID + 4);
    assert_eq!(
        host.call(
            "XOnlineMatchSessionUpdate",
            &[lo, hi, 1, 0, 0, 3, 0, 0, 0, OUT]
        ),
        OK
    );
    let task = host.u32(OUT);
    assert_eq!(host.wait(task), TASK_SUCCESS);
    host.hle.sync_squad_slots(capacity(1, 2));
    assert!(
        resolve_link(&peer, &id)
            .err()
            .unwrap()
            .contains("invitation")
    );
    host.hle
        .set_session_visibility(live_hle::Visibility::Invite);
    server.until(|| {
        server
            .get_as_operator::<Page<live_proto::session::Session>>("/v1/sessions")
            .items
            .is_empty()
    });
    assert_eq!(
        resolve_link(&peer, &id).err().as_deref(),
        Some("Host's game is invite-only.")
    );
}

#[test]
fn invites_invalid_arguments_faults_and_unreachable_answers_never_launch_a_join() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Joiner");
    let mut host = World::timed(&s.embedded.url, &[&a], Duration::from_secs(3600));
    let mut peer = World::timed(&s.embedded.url, &[&b], Duration::from_secs(3600));
    host.logon();
    peer.logon();
    let (lo, hi) = invite_host(&mut host);
    host.put(INV_FRIEND, &b.xuid.0.to_le_bytes());
    assert_eq!(
        host.call("XOnlineFriendsGameInvite", &[0, lo, hi, 101, INV_FRIEND]),
        INVALID_ARGUMENT
    );
    let event = host.raw_call("XOnlineFriendsGameInvite", &[0, lo, hi, 1, 0xfffffff0]);
    assert!(matches!(
        host.ctx.event(event.event_id),
        Some(Event::MemoryFault { .. })
    ));
    assert_eq!(
        host.call("XOnlineFriendsGameInvite", &[0, lo, hi, 1, INV_FRIEND]),
        0
    );
    let f = invited_friend(&mut peer, a.xuid);
    peer.put(INV_FRIEND, &f);
    game_answer_info(&peer, &f);
    peer.word(OUT, 0xdeadbeef);
    for args in [
        [0, INV_ANSWER, 3, 0, OUT],
        [0, INV_ANSWER, 1, 1, OUT],
        [4, INV_ANSWER, 1, 0, OUT],
    ] {
        let code = peer.call("XOnlineGameInviteAnswer", &args);
        assert!(matches!(code, INVALID_ARGUMENT | INVALID_USER));
        assert_eq!(peer.u32(OUT), 0xdeadbeef);
    }
    let event = peer.raw_call(
        "XOnlineGameInviteAnswer",
        &[0, INV_ANSWER, 1, 0, 0xfffffff0],
    );
    assert!(matches!(
        peer.ctx.event(event.event_id),
        Some(Event::MemoryFault { .. })
    ));
    assert_eq!(
        peer.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
        0
    );
    assert_eq!(
        peer.u32(OUT),
        1,
        "bad caller data did not consume the invite"
    );
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    drop(s);
    assert_eq!(
        peer.call("XOnlineGameInviteAnswer", &[0, INV_ANSWER, 1, 0, OUT]),
        0
    );
    let task = peer.u32(OUT);
    assert_eq!(peer.wait(task), CANNOT_ACCESS_SERVICE);
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    assert_eq!(peer.call("XOnlineTaskClose", &[task]), 0);
    assert_eq!(peer.call("XOnlineTaskContinue", &[task]), INVALID_ARGUMENT);
    assert_eq!(
        peer.call("XOnlineMessageEnumerate", &[0, INV_RECORD, OUT]),
        0
    );
    assert_eq!(
        peer.u32(OUT),
        1,
        "failed answer restores the cached invitation"
    );
}
#[test]
fn invites_nonfriend_join_is_refused_and_peer_never_answer_blocks_future_invitations() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Joiner");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut peer = World::new(&s.embedded.url, &[&b]);
    host.logon();
    peer.logon();
    let (lo, hi) = invite_host(&mut host);
    let mut friend = [0; 86];
    friend[..8].copy_from_slice(&a.xuid.0.to_le_bytes());
    friend[40..48].copy_from_slice(&host.bytes(MATCH_ID, 8));
    peer.put(INV_FRIEND, &friend);
    assert_eq!(peer.call("XOnlineFriendsJoinGame", &[0, INV_FRIEND]), 0);
    guest_until(&mut peer, |w| {
        assert_eq!(
            w.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
            NO_ACCEPTED_INVITE
        );
        w.hle.server_status().last_error != 0
    });
    host.put(INV_FRIEND, &b.xuid.0.to_le_bytes());
    assert_eq!(
        host.call("XOnlineFriendsGameInvite", &[0, lo, hi, 1, INV_FRIEND]),
        0
    );
    let f = invited_friend(&mut peer, a.xuid);
    game_answer_info(&peer, &f);
    assert_eq!(
        peer.call("XOnlineGameInviteAnswer", &[0, INV_ANSWER, 2, 0, OUT]),
        0
    );
    let task = peer.u32(OUT);
    assert_eq!(peer.wait(task), TASK_SUCCESS);
    assert_eq!(
        peer.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        NO_ACCEPTED_INVITE
    );
    host.put(MATCH_ATTR, &b.xuid.0.to_le_bytes());
    assert_eq!(
        host.call(
            "XOnlineGameInviteSend",
            &[0, 1, MATCH_ATTR, lo, hi, 0, 0, 0, OUT]
        ),
        0
    );
    let task = host.u32(OUT);
    assert_eq!(host.wait(task), INVALID_ARGUMENT);
    assert!(
        s.events()
            .iter()
            .any(|e| e.kind == live_proto::mailbox::ANSWERED && e.data["answer"] == "block")
    );
}

/// A lobby that re-advertises gets a new session id; the invitation and
/// the guest's acceptance follow the newest, whatever the ids' order (the
/// smallest id was once taken for the lobby's).
#[test]
fn coop_auto_invites_to_the_lobbys_current_session_not_the_smallest_id() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    friend_pair(&s, &a, &b);
    let port = game_port();
    let mut peer_port = game_port();
    while peer_port.abs_diff(port) <= 6 {
        peer_port = game_port();
    }
    let mut host = World::raw_network(
        &s.embedded.url,
        json!([a.json()]),
        Duration::from_secs(30),
        port,
    );
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_secs(30),
        peer_port,
    );
    host.logon();
    guest.logon();
    // Advertise until the newest session isn't the smallest id.
    let mut ids = Vec::new();
    loop {
        invite_host(&mut host);
        let id = u64::from_be_bytes(host.bytes(MATCH_ID, 8).try_into().unwrap());
        ids.push(id);
        if ids.len() > 1 && ids.iter().any(|&old| old < id) {
            break;
        }
        assert!(ids.len() < 16, "ids {ids:x?}");
    }
    let current = host.bytes(MATCH_ID, 8);
    host.hle.set_coop_auto(Some("guest"), None);
    guest.hle.set_coop_auto(None, Some("HOST"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        host.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        guest.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        if guest.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]) == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "no accepted invitation");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(guest.bytes(INV_RECORD + 40, 8), current);
    let sent: Vec<_> = s
        .events()
        .into_iter()
        .filter(|e| e.kind == live_proto::mailbox::SENT)
        .collect();
    assert_eq!(sent.len(), 1, "one invitation, to the current session");
}
#[test]
fn coop_auto_invites_the_named_friend_and_the_guest_accepts_by_itself() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Guest");
    friend_pair(&s, &a, &b);
    let port = game_port();
    let mut peer_port = game_port();
    while peer_port.abs_diff(port) <= 6 {
        peer_port = game_port();
    }
    let mut host = World::raw_network(
        &s.embedded.url,
        json!([a.json()]),
        Duration::from_secs(30),
        port,
    );
    let mut guest = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_secs(30),
        peer_port,
    );
    host.hle.set_coop_auto(Some("guest"), None);
    guest.hle.set_coop_auto(None, Some("HOST"));
    host.logon();
    guest.logon();
    invite_host(&mut host);
    // Nobody presses anything: the host's and the guest's ordinary friends
    // polling is all that runs.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        host.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        guest.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        if guest.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]) == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "no accepted invitation");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(guest.rt.memory().u64(INV_RECORD).unwrap(), a.xuid.0);
    assert_eq!(guest.bytes(INV_RECORD + 40, 8), host.bytes(MATCH_ID, 8));
    // Once: no second invitation, no second acceptance.
    for _ in 0..50 {
        host.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        guest.call("XOnlineFriendsGetLatest", &[0, 100, INV_FRIEND]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(
        guest.call("XOnlineFriendsGetAcceptedGameInvite", &[INV_RECORD]),
        0
    );
    let sent = s
        .events()
        .into_iter()
        .filter(|e| e.kind == live_proto::mailbox::SENT)
        .count();
    assert_eq!(sent, 1);
}
/// The title's OptiMatch search over the real HTTP worker: a host advertises
/// the fifteen attributes `0x000b4b80` writes (playlist 3, levels 9..13, room
/// for 1 to 3), and a second guest searches with procedure 1's twelve
/// positional parameters as `0x000b4a90` builds them. The window and the
/// party size decide whether the session comes back. Values are synthetic.
#[test]
fn optimatch_searches_find_sessions_in_the_partys_level_window() {
    let s = Server::new();
    let a = s.account("Host");
    let b = s.account("Searcher");
    let mut host = World::new(&s.embedded.url, &[&a]);
    let mut peer = World::raw_network(
        &s.embedded.url,
        json!([b.json()]),
        Duration::from_millis(100),
        32000,
    );
    host.logon();
    peer.logon();
    let room: u64 = 0b111;
    let mut advert: Vec<(u32, u64)> =
        vec![(1, 3), (2, 11), (3, 3), (5, 9), (6, 13), (7, 0), (8, room)];
    advert.extend((0..7).map(|k| (9 + k, (room >> k) & 1)));
    advert.push((16, 0));
    for (i, (id, value)) in advert.iter().enumerate() {
        attr(&host, MATCH_ATTR + i as u32 * 16, *id, *value);
    }
    assert_eq!(
        host.call(
            "XOnlineMatchSessionCreate",
            &[1, 3, 0, 0, advert.len() as u32, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = host.u32(OUT);
    assert_eq!(host.wait(create), TASK_SUCCESS);
    let cap = peer.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let search = |peer: &mut World, hopper: i64, window: Option<(i64, i64)>, party: u32| {
        let put = |peer: &World, i: u32, v: Option<i64>| {
            let at = MATCH_ATTR + i * 16;
            match v {
                Some(v) => attr(peer, at, 0, v as u64),
                None => {
                    attr(peer, at, 0x00f0_0000, 0);
                }
            }
        };
        put(peer, 0, Some(hopper));
        put(peer, 1, Some(10));
        put(peer, 2, window.map(|w| w.0));
        put(peer, 3, window.map(|w| w.1));
        for k in 1..=8 {
            put(peer, 3 + k, (k == party.min(8)).then_some(1));
        }
        match_search(peer, 1, 12, cap).2
    };
    assert_eq!(search(&mut peer, 3, Some((8, 14)), 2), 1);
    assert_eq!(
        search(&mut peer, 3, Some((10, 14)), 2),
        0,
        "a level 9 player is below the window"
    );
    assert_eq!(
        search(&mut peer, 3, Some((8, 12)), 2),
        0,
        "a level 13 player is above it"
    );
    assert_eq!(
        search(&mut peer, 3, Some((8, 14)), 4),
        0,
        "no room for four"
    );
    assert_eq!(search(&mut peer, 4, None, 1), 0, "another playlist");
    assert_eq!(
        search(&mut peer, 3, None, 3),
        1,
        "no window once widening ends"
    );
    assert_eq!(
        search(&mut peer, -1, None, 0),
        0,
        "the custom games browser"
    );
}

/// A search that ends with this console hosting reads the playlist's map
/// variants first: a party's, which queues nowhere, and a clanker hopper's,
/// which finds no one.
#[test]
fn a_party_and_a_clanker_search_read_the_playlists_map_variants() {
    use live_hle::{maps::{Bases, MapGate}, playlist_variants::Known};
    struct NoDisc;
    impl Bases for NoDisc {
        fn disc_hash(&self, _: &str) -> Option<content_hash::Sha256> {
            None
        }
    }
    let s = Server::new();
    let a = s.account("Leader");
    let maps = s.dir.join("console-maps");
    std::fs::create_dir_all(&maps).unwrap();
    let mut w = World::with_options(
        &s.embedded.url,
        &[&a],
        ServerOptions {
            request_timeout: Duration::from_secs(2),
            heartbeat_interval: Duration::from_millis(100),
            maps: Some(Arc::new(MapGate::new(&maps, Arc::new(NoDisc)))),
            ..Default::default()
        },
    );
    w.logon();
    s.until(|| w.hle.clanker_hoppers().contains(8));
    let cap = w.call("XOnlineMatchSearchResultsLen", &[50, 7, MATCH_SPEC]);
    let query = |w: &World, hopper: u64, party: u32| {
        attr(w, MATCH_ATTR, 0, hopper);
        attr(w, MATCH_ATTR + 16, 0, 10);
        for i in 2..12 {
            let at = MATCH_ATTR + i * 16;
            if i == 3 + party { attr(w, at, 0, 1) } else { attr(w, at, 0x00f0_0000, 0) }
        }
    };
    for (hopper, party) in [(3, 2), (8, 1)] {
        assert_eq!(w.hle.playlist_variants(hopper), Known::Unread);
        query(&w, u64::from(hopper), party);
        assert_eq!(w.call("XOnlineMatchSearch", &[1, 50, 12, MATCH_ATTR, cap, 0, OUT]), OK);
        s.until(|| w.hle.playlist_variants(hopper) == Known::Read(Vec::new()));
    }
}

/// `XOnlineFeedbackSend` as the title's wrapper 0x0008d3d0 calls it:
/// controller, the target's XUID by value, the feedback type, a params
/// block, no event, the task output.
fn feedback(w: &mut World, target: Xuid, kind: u32, params: u32) -> u32 {
    w.call(
        "XOnlineFeedbackSend",
        &[
            0,
            target.0 as u32,
            (target.0 >> 32) as u32,
            0,
            kind,
            params,
            0,
            OUT,
        ],
    )
}

#[test]
fn feedback_reaches_the_admins_as_player_reports() {
    let server = Server::new();
    let reporter = server.account("Reporter");
    let target = server.account("Target");
    let mut w = World::new(&server.embedded.url, &[&reporter]);
    w.logon();
    // A params block with no string, as Halo sends it.
    w.word(DATA + 0x5000, 0);
    let params = DATA + 0x5000;

    // Harassment (3): a task that completes once the server has it.
    assert_eq!(feedback(&mut w, target.xuid, 3, params), 0);
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.call("XOnlineTaskClose", &[task]), 0);
    let reports = server.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["kind"], "harassment");
    assert_eq!(reports[0]["target"]["gamertag"], "Target");
    assert_eq!(reports[0]["by"]["gamertag"], "Reporter");

    // A repeat completes at once without a request, as retail does.
    assert_eq!(feedback(&mut w, target.xuid, 3, params), 0);
    assert_eq!(w.call("XOnlineTaskContinue", &[w.u32(OUT)]), TASK_SUCCESS);
    // A commendation (5), and type 12 twice: types from 8 up have no
    // local memory, so the server folds the second into the first.
    for kind in [5, 12, 12] {
        assert_eq!(feedback(&mut w, target.xuid, kind, params), 0);
        let task = w.u32(OUT);
        assert_eq!(w.wait(task), TASK_SUCCESS, "type {kind}");
    }
    let kinds: Vec<_> = server
        .reports()
        .iter()
        .map(|r| r["kind"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kinds, ["type_12", "good_attitude", "harassment"]);

    // A string in the params block is the report's reason.
    let text: Vec<u8> = "Rude words"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    w.put(DATA + 0x5100, &text);
    w.word(DATA + 0x5010, DATA + 0x5100);
    assert_eq!(feedback(&mut w, target.xuid, 4, DATA + 0x5010), 0);
    assert_eq!(w.wait(w.u32(OUT)), TASK_SUCCESS);
    assert_eq!(server.reports()[0]["reason"], "Rude words");

    // An account the server doesn't know fails the task, and is not
    // remembered as sent: the retry goes to the server again.
    for _ in 0..2 {
        assert_eq!(feedback(&mut w, Xuid(0x0009_ffff_ffff_ffff), 1, params), 0);
        assert_eq!(w.wait(w.u32(OUT)), INVALID_USER);
    }
    // Types Halo never sends are refused at the call.
    assert_eq!(feedback(&mut w, target.xuid, 7, params), INVALID_ARGUMENT);
    assert_eq!(server.reports().len(), 4);
    // Nobody but admins reads them in the log.
    assert!(
        server
            .get::<Page<WireEvent>>("/v1/events?from=0&limit=1000")
            .items
            .iter()
            .all(|e| e.kind != live_proto::reports::PLAYER_REPORTED)
    );
}
#[test]
fn stat_reads_of_a_ranked_playlist_answer_with_the_players_rank() {
    // Leaderboard 1 is the default hopper file's Rumble Pit (ranked);
    // 99 is no playlist, so it has no rows.
    const SPECS: u32 = DATA + 0x10000;
    const VALUES: u32 = DATA + 0x11000;
    let server = Server::new();
    let account = server.account("Ranked Player");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    let spec = |w: &World, i: u32, board: u32, ids: &[u16]| {
        let p = SPECS + i * 24;
        w.put(p, &[0; 24]);
        w.put(p, &account.xuid.0.to_le_bytes());
        w.word(p + 12, board);
        w.word(p + 16, ids.len() as u32);
        w.word(p + 20, VALUES + i * 0x100);
        for (j, id) in ids.iter().enumerate() {
            let s = VALUES + i * 0x100 + j as u32 * 16;
            w.put(s, &[0xcc; 16]);
            w.put(s, &id.to_le_bytes());
        }
    };
    spec(&w, 0, 1, &[1, 2, 3, 6, 9]);
    spec(&w, 1, 99, &[2]);
    assert_eq!(w.call("XOnlineStatRead", &[2, SPECS, 0, OUT]), 0);
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineStatReadGetResult", &[task, 2, SPECS, 0, 0]),
        0
    );
    let stat = |w: &World, i: u32, j: u32| {
        let b = w.bytes(VALUES + i * 0x100 + j * 16 + 4, 8);
        (
            u32::from_le_bytes(b[..4].try_into().unwrap()),
            u32::from_le_bytes(b[4..].try_into().unwrap()),
        )
    };
    // A player with no ranked games: experience 0, level 1 and highest 1
    // (stored from 0), all LONGs; stat 9 is not a rank stat.
    for j in 0..4 {
        assert_eq!(stat(&w, 0, j), (1, 0), "stat {j}");
    }
    assert_eq!(stat(&w, 0, 4), (0, 0));
    assert_eq!(stat(&w, 1, 0), (0, 0));
    assert_eq!(w.call("XOnlineTaskClose", &[task]), 0);
}

impl Server {
    /// Bans `who` as the operator (docs/live/live-server/admin/live-admin.md "Bans").
    fn ban(&self, who: &Account) {
        let token = sign::issue_token(
            &self.operator,
            &format!("server:{}", self.discovery.id),
            &self.discovery.id,
            lxm::REPORTS_MODERATE,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        self.agent
            .post(&self.url(&format!("/v1/admin/bans/{}", who.xuid)))
            .set("authorization", &format!("Bearer {token}"))
            .send_string(r#"{"reason":"testing"}"#)
            .unwrap();
    }
}

#[test]
fn a_banned_account_signs_in_to_the_account_dialog() {
    let server = Server::new();
    let banned = server.account("Banned");
    server.ban(&banned);
    let mut w = World::new(&server.embedded.url, &[&banned]);
    let h = w.begin(&[0]);
    // 0x80151200: the game's result 2, dialog 0x27 (docs/retail/live-boundary.md).
    assert_eq!(w.wait(h), ACCOUNT_REQUIRES_MANAGEMENT);
    assert_eq!(
        w.call("XOnlineLogonTaskGetResults", &[h]),
        ACCOUNT_REQUIRES_MANAGEMENT
    );
    assert!(!server.events().iter().any(|e| e.kind == types::SIGNED_IN));
}

#[test]
fn a_ban_mid_session_reaches_the_persistent_connection_task() {
    let server = Server::new();
    let player = server.account("Player");
    let mut w = World::new(&server.embedded.url, &[&player]);
    let h = w.logon();
    server.ban(&player);
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let status = w.call("XOnlineTaskContinue", &[h]);
        if status == ACCOUNT_REQUIRES_MANAGEMENT {
            break;
        }
        assert_eq!(
            status & 0x8000_0000,
            0,
            "{status:#x} until the next heartbeat"
        );
        assert!(Instant::now() < deadline, "the heartbeat never saw the ban");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        w.call("XOnlineLogonTaskGetResults", &[h]),
        ACCOUNT_REQUIRES_MANAGEMENT
    );
    assert_eq!(
        w.hle.server_status().last_error,
        ACCOUNT_REQUIRES_MANAGEMENT
    );
}

impl Server {
    /// `who`'s mute list on the server, as the operator reads it.
    fn mutes(&self, who: &Account) -> Vec<Xuid> {
        let list: live_proto::mutes::MuteList =
            self.get_as_operator(&format!("/v1/accounts/by-xuid/{}/mutes", who.xuid));
        list.items.into_iter().map(|e| e.xuid).collect()
    }
}

/// `XOnlineMutelistGet` for controller 0 as the title calls it (0x58b70):
/// the 250-entry buffer and the count, then the task run to its end. The
/// entries, as (XUID, flags).
fn mute_get(w: &mut World) -> Vec<(u64, u32)> {
    let (buffer, count) = (DATA + 0x8000, DATA + 0x7ff0);
    w.word(count, u32::MAX);
    assert_eq!(
        w.call("XOnlineMutelistGet", &[0, 250, 0, OUT, buffer, count]),
        0
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.call("XOnlineTaskClose", &[task]), 0);
    (0..w.u32(count))
        .map(|i| {
            let e = w.bytes(buffer + i * 16, 16);
            (
                u64::from_le_bytes(e[..8].try_into().unwrap()),
                u32::from_le_bytes(e[8..12].try_into().unwrap()),
            )
        })
        .collect()
}

fn mute_change(w: &mut World, name: &str, who: Xuid, flags: u32) -> u32 {
    w.call(name, &[0, who.0 as u32, (who.0 >> 32) as u32, flags])
}

#[test]
fn the_mute_list_is_the_servers_and_get_returns_what_add_was_given() {
    let server = Server::new();
    let me = server.account("Muter");
    let loud = server.account("Loud");
    let rude = server.account("Rude");
    let mut w = World::new(&server.embedded.url, &[&me]);
    w.logon();

    // Startup loads the list (empty); Get reads it.
    assert_eq!(w.call("XOnlineMutelistStartup", &[0, OUT]), 0);
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.call("XOnlineTaskClose", &[task]), 0);
    assert_eq!(mute_get(&mut w), []);

    // Add answers at once and Get reflects it straight away, flags and all;
    // the server has it soon after.
    assert_eq!(
        mute_change(&mut w, "XOnlineMutelistAdd", loud.xuid, 0x40),
        0
    );
    assert_eq!(mute_get(&mut w), [(loud.xuid.0, 0x40)]);
    server.until(|| server.mutes(&me) == [loud.xuid]);
    assert_eq!(mute_change(&mut w, "XOnlineMutelistAdd", rude.xuid, 0), 0);
    assert_eq!(
        mute_change(&mut w, "XOnlineMutelistRemove", loud.xuid, 0x40),
        0
    );
    assert_eq!(mute_get(&mut w), [(rude.xuid.0, 0)]);
    server.until(|| server.mutes(&me) == [rude.xuid]);
    // Muting yourself is refused at the call.
    assert_eq!(
        mute_change(&mut w, "XOnlineMutelistAdd", me.xuid, 0),
        INVALID_ARGUMENT
    );
    drop(w);

    // Another machine signs in with the same account and loads it.
    let mut other = World::new(&server.embedded.url, &[&me]);
    other.logon();
    assert_eq!(mute_get(&mut other), [(rude.xuid.0, 0)]);
}
#[test]
fn arbitration_registers_and_reports_the_round_as_the_signed_in_account() {
    const ROUND: u32 = DATA + 0x12000;
    const PROCEDURES: u32 = DATA + 0x13000;
    let server = Server::new();
    let account = server.account("Arbiter");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    // A round of a session the server knows: the one this console hosts.
    attr(&w, MATCH_ATTR, 1, 101);
    assert_eq!(
        w.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = w.u32(OUT);
    assert_eq!(w.wait(create), TASK_SUCCESS);
    let session_hex = w.hle.hosted_session().expect("the advertised session");
    let session_id: Vec<u8> = (0..8)
        .map(|i| u8::from_str_radix(&session_hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    w.put(ROUND, &session_id);
    assert_eq!(w.call("XOnlineArbitrationCreateRoundID", &[ROUND + 8]), OK);
    let round_id = u64::from_le_bytes(w.bytes(ROUND + 8, 8).try_into().unwrap());
    let round_hex = sign::hex(&round_id.to_le_bytes());

    assert_eq!(
        w.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.call("XOnlineTaskClose", &[task]), OK);
    w.put(PROCEDURES, &[0; 0x88]);
    w.put(PROCEDURES, &0x8001u16.to_le_bytes());
    assert_eq!(
        w.call(
            "XOnlineArbitrationReport",
            &[ROUND, 1, PROCEDURES, 0, 3, 0, OUT]
        ),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);

    let stream = live_proto::arbitration::stream(&session_hex, &round_hex);
    let events: Vec<WireEvent> = server
        .events()
        .into_iter()
        .filter(|e| e.stream == stream)
        .collect();
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["ArbitrationRegistered", "ArbitrationReported"]);
    let body = SignedEvent::open(&events[1].jws).unwrap().body;
    assert_eq!(body.data["xuid"], account.xuid.to_string());
    assert_eq!(body.data["procedures"], json!([0x8001]));
}

/// A matchmaking host's target session runs on a network key of its own
/// (`XNetCreateKey`), registered beside the Live session it advertises,
/// and its round names that key: the round is registered under the Live
/// session, the one the game record carries.
#[test]
fn a_round_naming_the_hosts_network_key_registers_under_its_live_session() {
    const ROUND: u32 = DATA + 0x12000;
    const GAME_KEY: u32 = DATA + 0x12100;
    let server = Server::new();
    let account = server.account("Arbiter");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    assert_eq!(w.call("XNetCreateKey", &[ROUND, GAME_KEY]), OK);
    assert_eq!(w.call("XNetRegisterKey", &[ROUND, GAME_KEY]), OK);
    let network_key = sign::hex(&w.bytes(ROUND, 8));
    attr(&w, MATCH_ATTR, 1, 101);
    assert_eq!(
        w.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = w.u32(OUT);
    assert_eq!(w.wait(create), TASK_SUCCESS);
    let session_hex = w.hle.hosted_session().expect("the advertised session");
    assert_ne!(session_hex, network_key);
    assert_eq!(w.call("XOnlineArbitrationCreateRoundID", &[ROUND + 8]), OK);
    let round_hex = sign::hex(&w.bytes(ROUND + 8, 8));

    assert_eq!(
        w.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);

    let stream = live_proto::arbitration::stream(&session_hex, &round_hex);
    let kinds: Vec<String> = server
        .events()
        .into_iter()
        .filter(|e| e.stream == stream)
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, ["ArbitrationRegistered"]);
}

/// The game deletes a matchmaking lobby's advertisement once its match
/// session takes over, long before the game ends: the round's report
/// still goes to the Live session it was registered under.
#[test]
fn a_rounds_report_follows_its_registration_after_the_advertisement_goes() {
    const ROUND: u32 = DATA + 0x12000;
    const GAME_KEY: u32 = DATA + 0x12100;
    const PROCEDURES: u32 = DATA + 0x13000;
    let server = Server::new();
    let account = server.account("Arbiter");
    let mut w = World::new(&server.embedded.url, &[&account]);
    w.logon();
    assert_eq!(w.call("XNetCreateKey", &[ROUND, GAME_KEY]), OK);
    assert_eq!(w.call("XNetRegisterKey", &[ROUND, GAME_KEY]), OK);
    attr(&w, MATCH_ATTR, 1, 101);
    assert_eq!(
        w.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        0
    );
    let create = w.u32(OUT);
    assert_eq!(w.wait(create), TASK_SUCCESS);
    assert_eq!(
        w.call("XOnlineMatchSessionGetInfo", &[create, MATCH_ID, MATCH_KEY]),
        OK
    );
    let session_hex = w.hle.hosted_session().expect("the advertised session");
    assert_eq!(sign::hex(&w.bytes(MATCH_ID, 8)), session_hex);
    let (lo, hi) = (w.u32(MATCH_ID), w.u32(MATCH_ID + 4));
    assert_eq!(w.call("XOnlineArbitrationCreateRoundID", &[ROUND + 8]), OK);
    let round_hex = sign::hex(&w.bytes(ROUND + 8, 8));
    assert_eq!(
        w.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.call("XOnlineTaskClose", &[task]), OK);

    assert_eq!(w.call("XOnlineMatchSessionDelete", &[lo, hi, 0, OUT]), OK);
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(w.hle.hosted_session(), None);

    w.put(PROCEDURES, &[0; 0x88]);
    w.put(PROCEDURES, &0x8001u16.to_le_bytes());
    assert_eq!(
        w.call(
            "XOnlineArbitrationReport",
            &[ROUND, 1, PROCEDURES, 0, 3, 0, OUT]
        ),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);

    let stream = live_proto::arbitration::stream(&session_hex, &round_hex);
    let kinds: Vec<String> = server
        .events()
        .into_iter()
        .filter(|e| e.stream == stream)
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, ["ArbitrationRegistered", "ArbitrationReported"]);
}

// Outages (docs/live/live.md "Outages"): a Worker deploy or a dropped
// connection is ridden out; only a real outage, past the grace, loses the
// connection.

/// What [`Flaky`] does with one request.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    /// A Worker mid-deploy: 503 with `Retry-After: 0`, not passed on.
    Busy,
    /// The connection drops before the request reaches the server.
    Drop,
    /// The server takes the request, but its answer is lost.
    Lost,
    /// 404: the server has no presence for the player.
    NotFound,
}
/// A proxy in front of a [`Server`] that fails requests on cue.
struct Flaky {
    url: String,
    /// Faults for requests whose path contains the key, used up in order.
    faults: Arc<std::sync::Mutex<Vec<(String, Fault)>>>,
    /// While set, every request is answered 503 (the server is down).
    down: Arc<std::sync::atomic::AtomicBool>,
    /// Every request seen: method and path.
    seen: Arc<std::sync::Mutex<Vec<(String, String)>>>,
}
impl Flaky {
    fn new(upstream: &str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let flaky = Self {
            url,
            faults: Default::default(),
            down: Default::default(),
            seen: Default::default(),
        };
        let (faults, down, seen) = (flaky.faults.clone(), flaky.down.clone(), flaky.seen.clone());
        let upstream = upstream.to_string();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(socket) = socket else { return };
                let (faults, down, seen, upstream) =
                    (faults.clone(), down.clone(), seen.clone(), upstream.clone());
                std::thread::spawn(move || flaky_request(socket, &upstream, &faults, &down, &seen));
            }
        });
        flaky
    }
    fn fail(&self, path: &str, fault: Fault) {
        self.faults.lock().unwrap().push((path.into(), fault));
    }
    fn set_down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::SeqCst);
    }
    fn count(&self, method: &str, path: &str) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p)| m == method && p.contains(path))
            .count()
    }
}
fn flaky_request(
    mut socket: std::net::TcpStream,
    upstream: &str,
    faults: &std::sync::Mutex<Vec<(String, Fault)>>,
    down: &std::sync::atomic::AtomicBool,
    seen: &std::sync::Mutex<Vec<(String, String)>>,
) {
    let header = String::from_utf8(receive_headers(&mut socket)).unwrap();
    let mut lines = header.lines();
    let first = lines.next().unwrap().split_whitespace().collect::<Vec<_>>();
    let (method, path) = (first[0].to_string(), first[1].to_string());
    let fields = lines
        .filter_map(|s| s.split_once(':'))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut body = vec![
        0;
        fields
            .get("content-length")
            .map_or(0, |s| s.parse::<usize>().unwrap())
    ];
    socket.read_exact(&mut body).unwrap();
    seen.lock().unwrap().push((method.clone(), path.clone()));
    let fault = if down.load(std::sync::atomic::Ordering::SeqCst) {
        Some(Fault::Busy)
    } else {
        let mut faults = faults.lock().unwrap();
        faults
            .iter()
            .position(|(p, _)| path.contains(p.as_str()))
            .map(|i| faults.remove(i).1)
    };
    match fault {
        Some(Fault::Busy) => {
            http_response(
                &mut socket,
                "503 Service Unavailable",
                "Retry-After: 0\r\n",
                b"",
            );
            return;
        }
        Some(Fault::Drop) => return,
        Some(Fault::NotFound) => {
            http_response(
                &mut socket,
                "404 Not Found",
                "Content-Type: application/json\r\n",
                br#"{"error":"not_found","message":"not signed in: append SignedIn first"}"#,
            );
            return;
        }
        Some(Fault::Lost) | None => {}
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(3))
        .build();
    let mut req = agent.request(&method, &format!("{upstream}{path}"));
    for key in ["authorization", "content-type"] {
        if let Some(v) = fields.get(key) {
            req = req.set(key, v);
        }
    }
    let response = if body.is_empty() && method == "GET" {
        req.call()
    } else {
        req.send_bytes(&body)
    };
    let (code, response) = match response {
        Ok(r) => (r.status(), r),
        Err(ureq::Error::Status(code, r)) => (code, r),
        Err(e) => panic!("upstream: {e}"),
    };
    let mut result = Vec::new();
    response.into_reader().read_to_end(&mut result).unwrap();
    if fault == Some(Fault::Lost) {
        return;
    }
    http_response(
        &mut socket,
        &format!("{code} Proxied"),
        "Content-Type: application/json\r\n",
        &result,
    );
}
/// A client with a quick heartbeat and quick retries, through `proxy`.
fn outage_world(proxy: &Flaky, account: &Account, heartbeat: Duration, grace: Duration) -> World {
    World::with_options(
        &proxy.url,
        &[account],
        ServerOptions {
            request_timeout: Duration::from_secs(2),
            heartbeat_interval: heartbeat,
            connection_grace: grace,
            retry: live_hle::Retry {
                attempts: 3,
                backoff: Duration::from_millis(10),
                max_wait: Duration::from_millis(50),
            },
            ..Default::default()
        },
    )
}
fn kinds(server: &Server, kind: &str) -> Vec<WireEvent> {
    server
        .events()
        .into_iter()
        .filter(|e| e.kind == kind)
        .collect()
}

#[test]
fn an_outage_shorter_than_the_grace_keeps_the_player_signed_in() {
    let server = Server::new();
    let a = server.account("Deployed");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_millis(50),
        Duration::from_secs(2),
    );
    let h = w.logon();
    // The Worker is redeployed: every request fails for a second.
    let pinged = proxy.count("POST", "/v1/presence/ping");
    proxy.set_down(true);
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        proxy.count("POST", "/v1/presence/ping") >= pinged + 6,
        "the heartbeat kept trying, and retried, through the outage"
    );
    assert_eq!(w.hle.server_status().last_error, SERVERS_BUSY);
    // Back up: heartbeats are answered again and the player never left.
    proxy.set_down(false);
    let acknowledged = w.hle.server_status().acknowledged_pings;
    let deadline = Instant::now() + Duration::from_secs(3);
    while w.hle.server_status().acknowledged_pings <= acknowledged {
        assert!(Instant::now() < deadline, "no heartbeat after the outage");
        assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
        std::thread::sleep(Duration::from_millis(5));
    }
    // The grace starts again after a good heartbeat: a second short outage
    // is ridden out as well.
    proxy.set_down(true);
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
        std::thread::sleep(Duration::from_millis(5));
    }
    // A real outage: once the grace has run out, the connection is lost.
    let deadline = Instant::now() + Duration::from_secs(6);
    while w.call("XOnlineTaskContinue", &[h]) != CONNECTION_LOST {
        assert!(
            Instant::now() < deadline,
            "a real outage never lost the connection"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(w.call("XOnlineLogonTaskGetResults", &[h]), CONNECTION_LOST);
}

#[test]
fn a_presence_change_whose_answer_is_lost_is_sent_once() {
    let server = Server::new();
    let a = server.account("LostAnswer");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_secs(3600),
        Duration::from_secs(90),
    );
    let h = w.logon();
    let posted = proxy.count("POST", "/v1/events");
    // The first send lands but its answer is lost; the second meets a
    // deploy; the third is refused as a replay: the event is in.
    proxy.fail("/v1/events", Fault::Lost);
    proxy.fail("/v1/events", Fault::Busy);
    assert_eq!(w.hle.set_game_id(Some("lost-answer")), Ok(()));
    server.until(|| proxy.count("POST", "/v1/events") >= posted + 3);
    server.until(|| {
        server
            .presence()
            .first()
            .is_some_and(|p| p.game_id.as_deref() == Some("lost-answer"))
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(kinds(&server, types::PRESENCE_CHANGED).len(), 1);
    assert_eq!(w.hle.server_status().last_error, 0);
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
}

/// A matchmaking lobby ends when this console's arbitration registration
/// fails (docs/live/bots/bots.md §8.4, `0x72260`), so a registration rides out a
/// deploy and a lost answer: the server writes a second one as nothing.
/// An extension writes each time, so it is sent once.
#[test]
fn an_arbitration_registration_rides_out_a_deploy_and_a_lost_answer() {
    const ROUND: u32 = DATA + 0x12000;
    let server = Server::new();
    let a = server.account("Registrar");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_secs(3600),
        Duration::from_secs(90),
    );
    w.logon();
    attr(&w, MATCH_ATTR, 1, 101);
    assert_eq!(
        w.call(
            "XOnlineMatchSessionCreate",
            &[1, 7, 0, 0, 1, MATCH_ATTR, 0, OUT]
        ),
        OK
    );
    let create = w.u32(OUT);
    assert_eq!(w.wait(create), TASK_SUCCESS);
    let session_hex = w.hle.hosted_session().expect("the advertised session");
    let session_id: Vec<u8> = (0..8)
        .map(|i| u8::from_str_radix(&session_hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    w.put(ROUND, &session_id);
    assert_eq!(w.call("XOnlineArbitrationCreateRoundID", &[ROUND + 8]), OK);

    proxy.fail("/register", Fault::Busy);
    proxy.fail("/register", Fault::Lost);
    assert_eq!(
        w.call("XOnlineArbitrationRegister", &[ROUND, 300, 0xc, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), TASK_SUCCESS);
    assert_eq!(proxy.count("POST", "/register"), 3);
    assert_eq!(kinds(&server, "ArbitrationRegistered").len(), 1);

    proxy.fail("/extend", Fault::Busy);
    assert_eq!(
        w.call("XOnlineArbitrationExtendRound", &[ROUND, 300, 0, OUT]),
        OK
    );
    let task = w.u32(OUT);
    assert_eq!(w.wait(task), SERVERS_BUSY);
    assert_eq!(proxy.count("POST", "/extend"), 1);
}

#[test]
fn reads_and_logon_ride_out_dropped_connections_and_a_deploy() {
    let server = Server::new();
    let a = server.account("Rider");
    server.publish("message_of_the_day.dat", &motd());
    let proxy = Flaky::new(&server.embedded.url);
    proxy.fail("/.well-known/h2live.json", Fault::Busy);
    proxy.fail("/keys", Fault::Drop);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_secs(3600),
        Duration::from_secs(90),
    );
    w.logon();
    assert_eq!(proxy.count("GET", "/.well-known/h2live.json"), 2);
    proxy.fail("/files/message_of_the_day.dat", Fault::Drop);
    proxy.fail("/files/message_of_the_day.dat", Fault::Busy);
    let path = w.storage_path("9809", "message_of_the_day.dat");
    let h = w.storage_start(path, 0x8000);
    assert_eq!(w.wait(h), TASK_SUCCESS);
    assert_eq!(w.bytes(BUFFER, motd().len()), motd());
    assert_eq!(proxy.count("GET", "/files/message_of_the_day.dat"), 3);
}

#[test]
fn retries_give_up_with_the_servers_answer() {
    let server = Server::new();
    let a = server.account("GiveUp");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_secs(3600),
        Duration::from_secs(90),
    );
    let h = w.logon();
    proxy.set_down(true);
    let path = w.storage_path("9809", "message_of_the_day.dat");
    let task = w.storage_start(path, 0x8000);
    assert_eq!(w.wait(task), SERVERS_BUSY);
    assert_eq!(proxy.count("GET", "/files/message_of_the_day.dat"), 3);
    // A failed read is not a lost connection.
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
}

#[test]
fn a_player_the_server_forgot_during_an_outage_signs_back_in_as_it_was() {
    let server = Server::new();
    let a = server.account("Forgotten");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_millis(50),
        Duration::from_secs(90),
    );
    let h = w.logon();
    assert_eq!(w.hle.set_game_id(Some("still-playing")), Ok(()));
    server.until(|| kinds(&server, types::PRESENCE_CHANGED).len() == 1);
    // The presence expired while the server could not be reached.
    proxy.fail("/v1/presence/ping", Fault::NotFound);
    server.until(|| kinds(&server, types::SIGNED_IN).len() == 2);
    server.until(|| kinds(&server, types::PRESENCE_CHANGED).len() == 2);
    let last = kinds(&server, types::PRESENCE_CHANGED).pop().unwrap();
    let body = SignedEvent::open(&last.jws).unwrap().body;
    assert_eq!(body.data["game_id"], "still-playing");
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
}

#[test]
fn presence_set_during_an_outage_reaches_the_server_after_it() {
    let server = Server::new();
    let a = server.account("Patient");
    let proxy = Flaky::new(&server.embedded.url);
    let mut w = outage_world(
        &proxy,
        &a,
        Duration::from_millis(50),
        Duration::from_secs(90),
    );
    let h = w.logon();
    let posted = proxy.count("POST", "/v1/events");
    proxy.set_down(true);
    assert_eq!(w.hle.set_game_id(Some("set-while-down")), Ok(()));
    server.until(|| proxy.count("POST", "/v1/events") >= posted + 3);
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
    assert!(kinds(&server, types::PRESENCE_CHANGED).is_empty());
    proxy.set_down(false);
    server.until(|| {
        server
            .presence()
            .first()
            .is_some_and(|p| p.game_id.as_deref() == Some("set-while-down"))
    });
    assert_eq!(w.call("XOnlineTaskContinue", &[h]), CONNECTED);
}
