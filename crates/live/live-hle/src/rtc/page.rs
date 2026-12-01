//! A WebRTC peer in the browser: the page's `RTCPeerConnection`, reached as
//! a page socket (`live_net::page::rtc`; web/src/halo2/rtcPage.ts holds the
//! connection, rtcProxy.ts relays it to the game worker). A text is one
//! signalling message, a binary one datagram frame. Nothing arrives while a
//! step runs: [`PagePeer::received`] takes what the page queued, once a
//! frame (`crate::Hle::tick`). Compiled natively too, for its tests.

use live_net::page::{Message, WebSocket};
use live_proto::rtc::Signal;

use super::{Phase, Role, Transport};

pub(crate) struct PagePeer {
    socket: Box<dyn WebSocket>,
    phase: Phase,
    signals: Vec<Signal>,
    frames: Vec<Vec<u8>>,
}

/// The page's own word on the link, beside the signals.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum PageWord {
    Open,
    Closed,
}

impl PagePeer {
    pub(crate) fn new(socket: Box<dyn WebSocket>) -> Self {
        Self { socket, phase: Phase::Connecting, signals: Vec::new(), frames: Vec::new() }
    }

    /// Opens a peer through the page.
    pub(crate) fn open(role: Role, stun: &[String]) -> Result<Self, String> {
        let config = serde_json::json!({
            "role": match role { Role::Offer => "offer", Role::Answer => "answer" },
            "ice": stun,
        });
        live_net::page::rtc(&config.to_string()).map(Self::new)
    }

    /// Takes what the page sent since the last call.
    fn pump(&mut self) {
        while self.phase != Phase::Closed {
            match self.socket.try_recv() {
                Ok(Some(Message::Binary(frame))) => self.frames.push(frame),
                Ok(Some(Message::Text(text))) => {
                    if let Ok(word) = serde_json::from_str::<PageWord>(&text) {
                        self.phase = match word {
                            PageWord::Open => Phase::Open,
                            PageWord::Closed => Phase::Closed,
                        };
                    } else if let Ok(signal) = serde_json::from_str::<Signal>(&text) {
                        self.signals.push(signal);
                    }
                }
                Ok(Some(Message::Close(_))) | Err(_) => self.phase = Phase::Closed,
                Ok(None) => break,
            }
        }
    }
}

impl Transport for PagePeer {
    fn signal(&mut self, signal: Signal) {
        if let Ok(text) = serde_json::to_string(&signal)
            && self.socket.send(Message::Text(text)).is_err()
        {
            self.phase = Phase::Closed;
        }
    }
    fn signals(&mut self) -> Vec<Signal> {
        self.pump();
        std::mem::take(&mut self.signals)
    }
    fn send(&mut self, frame: &[u8]) -> bool {
        self.phase == Phase::Open && self.socket.send(Message::Binary(frame.to_vec())).is_ok()
    }
    fn received(&mut self) -> Vec<Vec<u8>> {
        self.pump();
        std::mem::take(&mut self.frames)
    }
    fn phase(&mut self) -> Phase {
        self.pump();
        self.phase
    }
    fn close(&mut self) {
        if self.phase != Phase::Closed {
            self.phase = Phase::Closed;
            self.socket.close();
        }
    }
}

impl Drop for PagePeer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    #[derive(Clone, Default)]
    struct Stand(Arc<Mutex<(VecDeque<Message>, Vec<Message>, bool)>>);

    impl WebSocket for Stand {
        fn send(&mut self, m: Message) -> Result<(), String> {
            self.0.lock().unwrap().1.push(m);
            Ok(())
        }
        fn try_recv(&mut self) -> Result<Option<Message>, String> {
            Ok(self.0.lock().unwrap().0.pop_front())
        }
        fn close(&mut self) {
            self.0.lock().unwrap().2 = true;
        }
    }

    /// Signals go out as texts and come back as texts; the page's `open`
    /// lets frames through both ways and its `closed` ends the link.
    #[test]
    fn a_page_peer_signals_in_text_and_carries_frames_once_open() {
        let stand = Stand::default();
        let mut peer = PagePeer::new(Box::new(stand.clone()));
        peer.signal(Signal::Answer { sdp: "v=0".into() });
        assert!(!peer.send(&[0, 1]), "nothing goes before the channel opens");
        {
            let mut s = stand.0.lock().unwrap();
            s.0.push_back(Message::Text(r#"{"kind":"offer","sdp":"o"}"#.into()));
            s.0.push_back(Message::Text(r#"{"kind":"open"}"#.into()));
            s.0.push_back(Message::Binary(vec![3, 9]));
        }
        assert_eq!(peer.signals(), vec![Signal::Offer { sdp: "o".into() }]);
        assert_eq!(peer.phase(), Phase::Open);
        assert_eq!(peer.received(), vec![vec![3, 9]]);
        assert!(peer.send(&[1, 2]));
        assert_eq!(
            stand.0.lock().unwrap().1,
            vec![
                Message::Text(r#"{"kind":"answer","sdp":"v=0"}"#.into()),
                Message::Binary(vec![1, 2])
            ]
        );
        stand.0.lock().unwrap().0.push_back(Message::Text(r#"{"kind":"closed"}"#.into()));
        assert_eq!(peer.phase(), Phase::Closed);
        assert!(!peer.send(&[1]));
        drop(peer);
    }
}
