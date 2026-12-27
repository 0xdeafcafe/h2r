//! Both ends of a pairing and of a connection. The host's end here only
//! speaks the wire: who is let in is tested with the host (`h2-lab`'s `lan`).

use std::net::TcpListener;
use std::slice::from_ref;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ring::signature::Ed25519KeyPair;

use super::*;
use crate::private;

fn host() -> (Key, Arc<rustls::ServerConfig>) {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    tls::identity(key.as_ref().to_vec()).unwrap()
}

/// Answers one connection with `host`.
fn once<T: Send + 'static>(
    tls: &Arc<rustls::ServerConfig>,
    host: impl FnOnce(&mut tls::ServerStream) -> Result<T> + Send + 'static,
) -> (SocketAddr, JoinHandle<Result<T>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let tls = Arc::clone(tls);
    let task = thread::spawn(move || host(&mut tls::accept(tls, listener.accept()?.0)?));
    (addr, task)
}

/// The host's side of the proof: whether it was `key`'s.
fn challenge(stream: &mut tls::ServerStream, key: Key) -> Result<bool> {
    assert_eq!(read_array::<1>(stream)?, [AUTH]);
    let challenge: Key = random()?;
    send(stream, &challenge)?;
    let good = verify(&key, &challenge, &read_array(stream)?);
    send(stream, &[if good { ACCEPTED } else { DENIED }])?;
    Ok(good)
}

#[test]
fn a_driver_pairs_and_then_proves_its_key() {
    let (pin, tls) = host();
    let secret = [5; 16];
    let code = pair_code(pin, secret);
    assert_eq!(parse_pair_code(&format!(" {code}\n")).unwrap(), (pin, secret));
    assert!(parse_pair_code(&code[1..]).is_err());

    let peer = Peer { pin, key: [3; 32] };
    let (addr, task) = once(&tls, |stream| {
        assert_eq!(read_array::<1>(stream)?, [PAIR]);
        let got: (PairSecret, Key) = (read_array(stream)?, read_array(stream)?);
        send(stream, &[ACCEPTED])?;
        Ok(got)
    });
    pair_with(addr, &peer, &secret).unwrap();
    assert_eq!(task.join().unwrap().unwrap(), (secret, peer.key));

    let (addr, task) = once(&tls, |stream| {
        assert!(challenge(stream, [3; 32])?);
        let request: [u8; 7] = read_array(stream)?;
        send(stream, b"answer")?;
        Ok(request)
    });
    let mut stream = authenticate(addr, from_ref(&peer)).unwrap();
    send(&mut stream, b"request").unwrap();
    assert_eq!(&read_array::<6>(&mut stream).unwrap(), b"answer");
    assert_eq!(&task.join().unwrap().unwrap(), b"request");

    // A key the host does not know, and a host that is not the paired one.
    let (addr, task) = once(&tls, |stream| challenge(stream, [4; 32]));
    let refused = authenticate(addr, from_ref(&peer)).err().unwrap();
    assert!(refused.to_string().contains("authentication refused"), "{refused:#}");
    assert!(!task.join().unwrap().unwrap());
    let (addr, task) = once(&host().1, |_| Ok(()));
    assert!(authenticate(addr, from_ref(&peer)).is_err());
    assert!(task.join().unwrap().is_err());
}

#[test]
fn a_name_is_trusted_by_its_own_pairing_and_an_address_by_any() {
    let root = std::env::temp_dir().join(live_proto::sign::random_id());
    private::dir(&root).unwrap();
    let peers = &root;
    assert!(peers::trusted_peers_in(peers, "192.0.2.7").is_err());
    for (host, byte) in [("Studio Mac", 1), ("laptop", 2)] {
        let peer = Peer { pin: [byte; 32], key: [byte; 32] };
        private::write_json(&peers::peer_path(peers, host), &peer).unwrap();
    }
    let pins = |host: &str| -> Vec<u8> {
        peers::trusted_peers_in(peers, host).unwrap().iter().map(|peer| peer.pin[0]).collect()
    };
    assert_eq!(pins("studio mac"), [1]);
    assert_eq!(pins("laptop"), [2]);
    for address in ["192.0.2.7", "192.0.2.7:30000", "[2001:db8::7]:30000"] {
        assert_eq!(pins(address).len(), 2);
    }
    assert!(peers::trusted_peers_in(peers, "stranger").is_err());
    std::fs::remove_dir_all(root).unwrap();
}
