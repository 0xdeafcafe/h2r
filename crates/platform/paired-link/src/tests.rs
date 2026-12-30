use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use super::*;
use crate::tls::{ServerStream, Speaks};

const TEST: Speaks = Speaks {
    alpn: b"h2test/1",
    other: "device",
};

/// Answers one connection with `then`; the address and the pin to ask with.
fn listens<T: Send + 'static>(
    then: impl FnOnce(ServerStream) -> Result<T> + Send + 'static,
) -> (SocketAddr, Key, JoinHandle<Result<T>>) {
    let (identity, pin) = new_identity().unwrap();
    let (same, tls) = tls::identity(TEST, identity).unwrap();
    assert_eq!(pin, same);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let task =
        thread::spawn(move || then(tls::accept(TEST, Arc::clone(&tls), listener.accept()?.0)?));
    (addr, pin, task)
}

fn answers(key: Key) -> impl FnOnce(ServerStream) -> Result<bool> {
    move |mut stream| {
        assert_eq!(read_array::<1>(&mut stream)?, [AUTH]);
        challenge(&mut stream, &key)
    }
}

#[test]
fn only_the_key_of_the_pairing_is_let_in() {
    let key: Key = random().unwrap();
    for (asks, let_in) in [(key, true), ([7; 32], false)] {
        let (addr, pin, task) = listens(answers(key));
        let (mut stream, found) = tls::connect(TEST, addr, vec![pin]).unwrap();
        assert_eq!(found, pin);
        assert_eq!(ask(&mut stream, &asks).unwrap(), let_in);
        assert_eq!(task.join().unwrap().unwrap(), let_in);
    }
}

#[test]
fn another_listener_is_not_spoken_to() {
    let (addr, _, task) = listens(answers([1; 32]));
    let (_, other) = new_identity().unwrap();
    let why = format!("{:#}", tls::connect(TEST, addr, vec![other]).err().unwrap());
    assert!(why.contains("device"), "{why}");
    assert!(task.join().unwrap().is_err(), "nothing was said over it");
}

#[test]
fn another_protocol_is_refused() {
    let (addr, pin, task) = listens(answers([1; 32]));
    let other = Speaks {
        alpn: b"h2lab/1",
        other: "device",
    };
    let asked = tls::connect(other, addr, vec![pin]).and_then(|(mut s, _)| ask(&mut s, &[1; 32]));
    assert!(asked.unwrap_err().is::<tls::OtherVersion>());
    assert!(task.join().unwrap().is_err());
}

/// Both ends write more than any buffer between them holds before either
/// reads the end of it.
#[test]
fn both_ends_write_at_once_and_neither_waits_for_the_other() {
    const MUCH: usize = 12 << 20;
    fn exchange(
        (mut reads, mut writes, _ends): (duplex::Reads, duplex::Writes, duplex::Ends),
        byte: u8,
    ) -> usize {
        let sender = thread::spawn(move || {
            writes.write_all(&vec![byte; MUCH]).unwrap();
            writes.flush().unwrap();
            writes
        });
        let mut got = vec![0; MUCH];
        reads.read_exact(&mut got).unwrap();
        let wrong = got.iter().filter(|b| **b != !byte).count();
        sender.join().unwrap();
        wrong
    }
    let (addr, pin, task) = listens(|mut stream| {
        stream.sock.authenticated(None)?;
        Ok(exchange(duplex::of_server(stream)?, 0x0f))
    });
    let (mut stream, _) = tls::connect(TEST, addr, vec![pin]).unwrap();
    stream.sock.authenticated(None).unwrap();
    assert_eq!(exchange(duplex::of_client(stream).unwrap(), 0xf0), 0);
    assert_eq!(task.join().unwrap().unwrap(), 0);
}

#[test]
fn an_end_that_closes_is_the_end_of_what_is_read() {
    let (addr, pin, task) = listens(|mut stream| {
        stream.sock.authenticated(None)?;
        let (_reads, mut writes, _) = duplex::of_server(stream)?;
        writes.write_all(b"the last line\n")?;
        writes.close();
        Ok(())
    });
    let (mut stream, _) = tls::connect(TEST, addr, vec![pin]).unwrap();
    stream.sock.authenticated(None).unwrap();
    let (mut reads, _writes, _) = duplex::of_client(stream).unwrap();
    let mut text = String::new();
    reads.read_to_string(&mut text).unwrap();
    assert_eq!(text, "the last line\n");
    task.join().unwrap().unwrap();
}

#[test]
fn hexadecimal_goes_both_ways() {
    let bytes: Key = random().unwrap();
    assert_eq!(from_hex(&to_hex(&bytes)).unwrap(), bytes);
    for bad in ["0", "0g", "\u{e9}"] {
        assert!(from_hex(bad).is_err(), "{bad}");
    }
}
