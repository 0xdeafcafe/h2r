package main

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"io"
	"strings"
	"testing"
)

type sliceSource struct {
	frames []Frame
	i      int
}

func (s *sliceSource) Next() (Frame, error) {
	if s.i >= len(s.frames) {
		return Frame{}, io.EOF
	}
	f := s.frames[s.i]
	s.i++
	return f, nil
}
func (s *sliceSource) Close() error { return nil }

type nopCloser struct{ *bytes.Buffer }

func (nopCloser) Close() error { return nil }

func seq(a, b int) []int {
	var out []int
	for i := a; i < b; i++ {
		out = append(out, i)
	}
	return out
}

// A dropped picture holds the previous frame without losing sound.
func TestDroppedPictureHoldsPreviousFrame(t *testing.T) {
	const ticks = 13
	var steps int
	call := func(method string, p map[string]any) (map[string]any, error) {
		switch method {
		case "session.status":
			return map[string]any{"at": map[string]any{"tick": 50.0, "present": 400.0}}, nil
		case "session.step":
			steps++
			return nil, nil
		case "audio.pcm":
			if len(p) == 0 {
				return map[string]any{"next": 100.0}, nil
			}
			start := p["from"].(int64)
			end := 100 + 1600*int64(steps)
			stop := min(end, start+4096)
			samples := make([]any, 0, 2*(stop-start))
			for i := start; i < stop; i++ {
				samples = append(samples, 40.0, -40.0)
			}
			return map[string]any{"from": float64(start), "next": float64(stop), "end": float64(end),
				"rate": 48000.0, "channels": 2.0, "samples": samples}, nil
		}
		t.Fatalf("unexpected call %s", method)
		return nil, nil
	}
	// The first picture supplies both the size and frame zero. The feed sees
	// a repeated present, then a gap at frame 2.
	want := append([]int{0, 1, 1}, seq(3, ticks)...)
	var frames []Frame
	for _, i := range want {
		frames = append(frames, Frame{Tick: uint64(50 + i), Present: uint64(400 + i), W: 2, H: 2, Pixels: bytes.Repeat([]byte{byte(i)}, 16)})
	}
	pipe := &bytes.Buffer{}
	r := &recorder{
		call: call, source: &sliceSource{frames: frames},
		encoder: func(string, int, int, string) (io.WriteCloser, error) { return nopCloser{pipe}, nil },
		mux:     func(string, string, string) error { return nil },
	}
	rep, err := r.record("out.mp4", ticks, "x264")
	if err != nil {
		t.Fatal(err)
	}
	if steps != ticks {
		t.Errorf("steps %d", steps)
	}
	if rep.Held != 1 {
		t.Errorf("held %d", rep.Held)
	}
	if rep.AudioFrames != ticks*1600 {
		t.Errorf("audio %d", rep.AudioFrames)
	}
	var got []int
	for i := 0; i < pipe.Len(); i += 16 {
		got = append(got, int(pipe.Bytes()[i]))
	}
	if fmt.Sprint(got) != fmt.Sprint(want) {
		t.Errorf("frames %v, want %v", got, want)
	}
}

type fakeWav struct{ got [][]byte }

func (w *fakeWav) writeFrames(p []byte) error { w.got = append(w.got, p); return nil }

// pcm checks continuity and channel order.
func TestPCMChecksContinuityAndChannelOrder(t *testing.T) {
	block := map[string]any{"from": 44.0, "next": 45.0, "end": 45.0, "rate": 48000.0,
		"channels": 2.0, "samples": []any{-320.0, 120.0}}
	call := func(string, map[string]any) (map[string]any, error) { return block, nil }
	w := &fakeWav{}
	if c, err := pcm(call, 44, w); err != nil || c != 45 {
		t.Fatalf("%d %v", c, err)
	}
	var want bytes.Buffer
	binary.Write(&want, binary.LittleEndian, [2]int16{-320, 120})
	if len(w.got) != 1 || !bytes.Equal(w.got[0], want.Bytes()) {
		t.Errorf("samples %v", w.got)
	}
	if _, err := pcm(call, 43, w); err == nil || !strings.Contains(err.Error(), "contiguous") {
		t.Errorf("contiguous: %v", err)
	}
	stuck := func(string, map[string]any) (map[string]any, error) {
		return map[string]any{"from": 44.0, "next": 44.0, "end": 45.0, "rate": 48000.0, "channels": 2.0, "samples": []any{}}, nil
	}
	if _, err := pcm(stuck, 44, w); err == nil || !strings.Contains(err.Error(), "Invalid audio cursor") {
		t.Errorf("cursor: %v", err)
	}
	block["samples"] = []any{-320.0}
	if _, err := pcm(call, 44, w); err == nil || !strings.Contains(err.Error(), "Incomplete") {
		t.Errorf("incomplete: %v", err)
	}
}
