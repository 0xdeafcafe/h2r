package main

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"hash/crc32"
	"os"
	"path/filepath"
)

// A film of two minutes on Lockout that nobody played, and a picture that says
// it was taken on Coagulation, for the steps on Captures. The film holds its
// header and nothing to replay (`film::Writer`, crates/live/film/src/lib.rs).

const (
	filmTicks = 120 * 30
	filmDay   = 1_765_000_000_000
	// x, y, z, yaw, pitch and the field of view: `films::Pose::parse`.
	pictureFrom = "40.0000,-150.0000,20.0000,0.50000,-0.30000,70.00"
)

// giveMatch writes both under a data folder, where ick looks for them.
func giveMatch(data string) error {
	film, err := madeUpFilm()
	if err != nil {
		return err
	}
	var plain bytes.Buffer
	if err := paint(&plain); err != nil {
		return err
	}
	picture := says(plain.Bytes(), "h2:map", "coagulation", "h2:camera", pictureFrom)
	for name, b := range map[string][]byte{"films/made-up.h2film": film, "screenshots/made-up.png": picture} {
		at := filepath.Join(data, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(at), 0o755); err != nil {
			return err
		}
		if err := os.WriteFile(at, b, 0o644); err != nil {
			return err
		}
	}
	return nil
}

// madeUpFilm is a version 1 film: chunks of a four letter tag, a length and a
// zstd frame of JSON, the last the index of the others.
func madeUpFilm() ([]byte, error) {
	type object = map[string]any
	head, err := json.Marshal(object{
		"version": 1,
		"meta": object{
			"id": "made-up", "map": `scenarios\multi\lockout\lockout`, "variant": "slayer",
			"started_ms": uint64(filmDay), "length_ticks": filmTicks,
			"players": []object{{"name": "Chief", "team": 0, "score": 15}, {"name": "Arbiter", "team": 1, "score": 12}},
			"source":  "Local", "image_stamp": "made-up",
		},
		"title_id": 0x4d530064, "xbe_sha256": "made-up", "epoch_100ns": 0, "lease_id": nil,
		"xnet_addr": "127.0.0.1:3074", "transfers_per_slice": 10,
		"lobby": false, "lobby_machine_start": true, "host_bots": false,
		"telemetry": false, "live_service": false, "features": "",
	})
	if err != nil {
		return nil, err
	}
	first := stored(head)
	index, err := json.Marshal([]object{{"tag": []int{'H', 'E', 'A', 'D'}, "offset": 0, "size": len(first)}})
	if err != nil {
		return nil, err
	}
	return append(chunk("HEAD", first), chunk("INDX", stored(index))...), nil
}

func chunk(tag string, body []byte) []byte {
	return append(binary.LittleEndian.AppendUint32([]byte(tag), uint32(len(body))), body...)
}

// stored is a zstd frame that holds up to 65791 bytes as they are: its length,
// then one block that is not packed (RFC 8878, 3.1.1).
func stored(b []byte) []byte {
	const single, twoBytes, lastBlock = 1 << 5, 1 << 6, 1
	out := []byte{0x28, 0xb5, 0x2f, 0xfd}
	if n := len(b); n < 256 {
		out = append(out, single, byte(n))
	} else {
		out = binary.LittleEndian.AppendUint16(append(out, single|twoBytes), uint16(n-256))
	}
	block := uint32(len(b))<<3 | lastBlock
	return append(append(out, byte(block), byte(block>>8), byte(block>>16)), b...)
}

// says puts words into a PNG, a name and what it holds in turn, after its
// first chunk.
func says(png []byte, words ...string) []byte {
	const first = 8 + 12 + 13
	out := bytes.Clone(png[:first])
	for i := 0; i+1 < len(words); i += 2 {
		body := []byte("tEXt" + words[i] + "\x00" + words[i+1])
		out = binary.BigEndian.AppendUint32(out, uint32(len(body)-4))
		out = binary.BigEndian.AppendUint32(append(out, body...), crc32.ChecksumIEEE(body))
	}
	return append(out, png[first:]...)
}
