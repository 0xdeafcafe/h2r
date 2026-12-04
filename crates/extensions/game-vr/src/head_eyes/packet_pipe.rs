//! One HEVC access unit per FFmpeg packet. The tee lists each packet's
//! length on the control pipe before writing its bytes on the video pipe.

use std::io::{self, BufRead, Read};

/// The headset's maximum wire chunk. The encoded picture must fit before
/// the render record and optional HUD layer are added.
const MAX_PACKET_BYTES: usize = 4 << 20;

/// The two tee outputs see the same encoded packet. The data muxer writes
/// the packet verbatim. Each slave flushes so the reader can take a
/// complete packet as soon as the encoder produces it.
pub(super) const TEE_OUTPUT: &str =
    "[f=framecrc:flush_packets=1]pipe:2|[f=data:flush_packets=1]pipe:1";

pub(super) fn read_packets(
    mut rows: impl BufRead,
    mut video: impl Read,
    mut present: impl FnMut(Vec<u8>),
) -> io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        if rows.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        // framecrc emits stream index, DTS, PTS, duration, size and
        // checksum. FFmpeg errors can also arrive on its stderr pipe.
        if !line.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            eprintln!("head eyes: encoder: {line}");
            continue;
        }
        let mut fields = line.split(',').map(str::trim);
        let len = fields
            .next()
            .filter(|&stream| stream == "0")
            .and_then(|_| fields.nth(3))
            .and_then(|len| len.parse().ok())
            .filter(|&len| (1..=MAX_PACKET_BYTES).contains(&len))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid encoder packet row: {line}"),
                )
            })?;
        let mut packet = vec![0; len];
        video.read_exact(&mut packet)?;
        present(packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn two_packets_use_their_own_boundaries() {
        let rows = b"#codec_id 0: hevc\n0, 0, 0, 1, 4, 0x1234\n[hevc_videotoolbox] dropped optional metadata\n0, 1, 1, 1, 2, 0x5678, F=0x0\n";
        let mut seen = Vec::new();
        read_packets(&rows[..], Cursor::new([1, 2, 3, 4, 5, 6]), |packet| {
            seen.push(packet)
        })
        .unwrap();
        assert_eq!(seen, [vec![1, 2, 3, 4], vec![5, 6]]);
    }

    #[test]
    fn truncated_packets_never_reach_the_stream() {
        let rows = b"0, 0, 0, 1, 4, 0x1234\n";
        let error = read_packets(&rows[..], Cursor::new([1, 2, 3]), |_| {
            panic!("sent a partial packet")
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn invalid_lengths_are_rejected_before_reading_video() {
        for row in [
            "0, 0, 0, 1, 0, 0x0000\n",
            "0, 0, 0, 1, 4194305, 0x0000\n",
            "0, 0, 0, 1, broken, 0x0000\n",
        ] {
            let error = read_packets(row.as_bytes(), io::empty(), |_| {
                panic!("accepted an invalid row")
            })
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pause_inside_a_slice_keeps_it_whole_without_waiting_for_the_next_frame() {
        use std::{io::Write, os::unix::net::UnixStream, sync::mpsc, thread, time::Duration};

        let packet = [0, 0, 0, 1, 0x46, 1, 0, 0, 1, 0x02, 1, 7, 9, 10, 11];
        let row = format!("0, 0, 0, 1, {}, 0x1234\n", packet.len());
        let (video, mut writer) = UnixStream::pair().unwrap();
        let (sent, received) = mpsc::channel();
        let worker = thread::spawn(move || {
            read_packets(row.as_bytes(), video, |packet| sent.send(packet).unwrap()).unwrap();
        });

        writer.write_all(&packet[..12]).unwrap();
        assert!(matches!(
            received.recv_timeout(Duration::from_millis(30)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        writer.write_all(&packet[12..]).unwrap();
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            packet
        );
        worker.join().unwrap();
    }
}
