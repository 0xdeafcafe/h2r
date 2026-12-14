package main

// Record a local, private game at 30 ticks/s via render.picture and audio.pcm.
//
//	scripts/agent-hook record SOCKET OUTPUT.mp4 [--ticks N] [--encoder apple|x264]
//
// The recorder steps once per picture, streams RGBA to FFmpeg and reads the
// mixer every 12 ticks, then multiplexes the stereo PCM from the same ticks.
// A missing tick holds the preceding picture; the report counts those holds.

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sync"
	"syscall"
	"time"
)

// Frame is one picture from the game.
type Frame struct {
	Tick, Present uint64
	W, H          int
	Pixels        []byte
}

// PictureSource delivers pictures. Close wakes a blocked Next.
type PictureSource interface {
	Next() (Frame, error)
	Close() error
}

// EncoderFactory starts a video encoder for frames of this size.
type EncoderFactory func(path string, w, h int, codec string) (io.WriteCloser, error)

// Muxer joins the video and sound into the output.
type Muxer func(video, sound, out string) error

type recorder struct {
	call    Call
	source  PictureSource
	encoder EncoderFactory
	mux     Muxer
	steps   any
	observe func(tick int, call Call)
}

type recordReport struct {
	Start       int64   `json:"start"`
	Ticks       int     `json:"ticks"`
	Unique      int     `json:"unique"`
	Held        int     `json:"held"`
	AudioFrames int64   `json:"audio_frames"`
	Size        [2]int  `json:"size"`
	Seconds     float64 `json:"seconds"`
	frames      [][2]int64
}

// wavWriter writes 16-bit stereo 48 kHz PCM and patches the header on close.
type wavWriter struct {
	f      *os.File
	size   uint32
	closed bool
}

func newWav(path string) (*wavWriter, error) {
	f, err := os.Create(path)
	if err != nil {
		return nil, err
	}
	w := &wavWriter{f: f}
	return w, w.header()
}

func (w *wavWriter) header() error {
	var b bytes.Buffer
	b.WriteString("RIFF")
	binary.Write(&b, binary.LittleEndian, 36+w.size)
	b.WriteString("WAVEfmt ")
	binary.Write(&b, binary.LittleEndian, struct {
		Size                uint32
		Format, Channels    uint16
		Rate, ByteRate      uint32
		BlockAlign, BitsPer uint16
	}{16, 1, 2, 48000, 48000 * 4, 4, 16})
	b.WriteString("data")
	binary.Write(&b, binary.LittleEndian, w.size)
	_, err := w.f.WriteAt(b.Bytes(), 0)
	return err
}

func (w *wavWriter) writeFrames(p []byte) error {
	_, err := w.f.WriteAt(p, 44+int64(w.size))
	w.size += uint32(len(p))
	return err
}

func (w *wavWriter) Close() error {
	if w.closed {
		return nil
	}
	w.closed = true
	err := w.header()
	if cerr := w.f.Close(); err == nil {
		err = cerr
	}
	return err
}

// pcm reads audio until the cursor reaches the mixer's end, and returns it.
func pcm(call Call, cursor int64, wav interface{ writeFrames([]byte) error }) (int64, error) {
	for {
		block, err := call("audio.pcm", map[string]any{"from": cursor})
		if err != nil {
			return cursor, err
		}
		next, end := integer(block["next"]), integer(block["end"])
		if integer(block["from"]) != cursor || integer(block["channels"]) != 2 || integer(block["rate"]) != 48000 {
			return cursor, errors.New("Expected contiguous 48 kHz stereo")
		}
		raw, _ := block["samples"].([]any)
		if !(cursor <= next && next <= end) || (next == cursor && cursor != end) {
			return cursor, errors.New("Invalid audio cursor")
		}
		if int64(len(raw)) != 2*(next-cursor) {
			return cursor, errors.New("Incomplete PCM block")
		}
		buf := make([]byte, 2*len(raw))
		for i, s := range raw {
			binary.LittleEndian.PutUint16(buf[2*i:], uint16(int16(num(s))))
		}
		if err := wav.writeFrames(buf); err != nil {
			return cursor, err
		}
		cursor = next
		if cursor == end {
			return cursor, nil
		}
	}
}

type picState struct {
	mu     sync.Mutex
	stamps [][2]int64
	err    error
	done   bool
	wake   chan struct{}
}

func (s *picState) notify() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}

// waitFor blocks until ready (called under the lock) or the timeout.
func (s *picState) waitFor(timeout time.Duration, ready func() bool) {
	deadline := time.After(timeout)
	for {
		s.mu.Lock()
		ok := ready()
		s.mu.Unlock()
		if ok {
			return
		}
		select {
		case <-s.wake:
		case <-deadline:
			return
		}
	}
}

// record: the caller owns the pause. Pixels stay out of the simulation RPC
// stream.
func (r *recorder) record(out string, ticks int, codec string) (rep *recordReport, err error) {
	temp, err := os.MkdirTemp("", "h2-record")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(temp)
	video, sound := filepath.Join(temp, "frames.mp4"), filepath.Join(temp, "mix.wav")
	defer r.source.Close()

	initial, err := r.source.Next()
	if err != nil {
		return nil, err
	}
	w, h := initial.W, initial.H
	status, err := r.call("session.status", nil)
	if err != nil {
		return nil, err
	}
	startTick, startPresent := integer(at(status, "at", "tick")), integer(at(status, "at", "present"))
	if r.steps != nil {
		if _, err := r.call("input.pad", map[string]any{"player": 0, "steps": r.steps}); err != nil {
			return nil, err
		}
	}
	first, err := r.call("audio.pcm", nil)
	if err != nil {
		return nil, err
	}
	cursor := integer(first["next"])
	origin := cursor
	then := time.Now()

	pipe, err := r.encoder(video, w, h, codec)
	if err != nil {
		return nil, err
	}
	pipeClosed := false
	defer func() {
		if !pipeClosed {
			if cerr := pipe.Close(); err == nil {
				err = cerr
			}
		}
	}()
	wav, err := newWav(sound)
	if err != nil {
		return nil, err
	}
	defer func() {
		if cerr := wav.Close(); err == nil {
			err = cerr
		}
	}()

	st := &picState{wake: make(chan struct{}, 1)}
	finished := make(chan struct{})
	consume := func() {
		var cerr error
		defer func() {
			st.mu.Lock()
			if cerr != nil {
				st.err = cerr
			}
			st.done = true
			st.mu.Unlock()
			st.notify()
			close(finished)
		}()
		var last []byte
		frame := initial
		for {
			if frame.W != w || frame.H != h {
				cerr = errors.New("Game resized during recording")
				return
			}
			if int64(frame.Tick) >= startTick {
				// The capture worker can read the tick on either side of
				// present. A one-frame discrepancy is normal.
				i := int64(frame.Tick) - startTick
				j := int64(frame.Present) - startPresent
				if d := i - j; d >= -1 && d <= 1 {
					i = j
				}
				f := min(i, int64(ticks-1))
				st.mu.Lock()
				n := len(st.stamps)
				var lastStamp int64 = -1
				if n > 0 {
					lastStamp = st.stamps[n-1][0]
				}
				st.mu.Unlock()
				if !(n > 0 && f <= lastStamp) {
					for k := int64(0); k < f-lastStamp-1; k++ {
						p := frame.Pixels
						if n > 0 {
							p = last
						}
						if _, err := pipe.Write(p); err != nil {
							cerr = err
							return
						}
					}
					if _, err := pipe.Write(frame.Pixels); err != nil {
						cerr = err
						return
					}
					last = frame.Pixels
					st.mu.Lock()
					st.stamps = append(st.stamps, [2]int64{f, int64(frame.Present)})
					st.mu.Unlock()
					st.notify()
					if f == int64(ticks-1) {
						return
					}
				}
			}
			var nerr error
			frame, nerr = r.source.Next()
			if nerr != nil {
				cerr = nerr
				return
			}
		}
	}
	go consume()

	firstErr := func() error {
		st.mu.Lock()
		defer st.mu.Unlock()
		return st.err
	}
	runErr := func() error {
		for i := 0; i < ticks; i += 12 {
			if e := firstErr(); e != nil {
				return e
			}
			n := min(12, ticks-i)
			// Let the picture worker deliver each present before advancing.
			// A slow encoder must not skip the impact.
			for tick := i; tick < i+n; tick++ {
				if _, err := r.call("session.step", map[string]any{"ticks": 1}); err != nil {
					return err
				}
				st.waitFor(350*time.Millisecond, func() bool {
					return st.done || (len(st.stamps) > 0 && st.stamps[len(st.stamps)-1][0] >= int64(tick+1))
				})
				if e := firstErr(); e != nil {
					return e
				}
			}
			c, err := pcm(r.call, cursor, wav)
			if err != nil {
				return err
			}
			cursor = c
			if r.observe != nil {
				r.observe(i+n, r.call)
			}
			if (i+n)%120 == 0 {
				if _, err := r.call("session.pause", map[string]any{"max_ms": 600000}); err != nil {
					return err
				}
			}
		}
		st.waitFor(10*time.Second, func() bool { return st.done })
		st.mu.Lock()
		done := st.done
		st.mu.Unlock()
		if !done {
			return errors.New("Last game picture did not arrive")
		}
		return firstErr()
	}()
	// Closing the picture source wakes a reader still blocked on it.
	select {
	case <-finished:
	default:
		r.source.Close()
		select {
		case <-finished:
		case <-time.After(5 * time.Second):
		}
	}
	if runErr != nil {
		return nil, runErr
	}
	pipeClosed = true
	if err := pipe.Close(); err != nil {
		return nil, err
	}
	if err := wav.Close(); err != nil {
		return nil, err
	}
	if d := cursor - origin - int64(ticks)*1600; d > 1600 || d < -1600 {
		return nil, errors.New("Audio drifted by over a tick. Use logical audio time.")
	}
	if err := r.mux(video, sound, out); err != nil {
		return nil, err
	}
	st.mu.Lock()
	defer st.mu.Unlock()
	return &recordReport{
		Start: startTick, Ticks: ticks, Unique: len(st.stamps), Held: ticks - len(st.stamps),
		AudioFrames: cursor - origin, Size: [2]int{w, h}, Seconds: time.Since(then).Seconds(),
		frames: st.stamps,
	}, nil
}

// The deferred closes above run again after the explicit ones on the
// success path; make them harmless.

type ffmpegPipe struct {
	cmd   *exec.Cmd
	stdin io.WriteCloser
	done  bool
}

func (p *ffmpegPipe) Write(b []byte) (int, error) { return p.stdin.Write(b) }

func (p *ffmpegPipe) Close() error {
	if p.done {
		return nil
	}
	p.done = true
	p.stdin.Close()
	if err := p.cmd.Wait(); err != nil {
		return errors.New("ffmpeg failed to encode the picture feed")
	}
	return nil
}

func startFFmpeg(path string, w, h int, codec string) (io.WriteCloser, error) {
	settings := []string{"-c:v", "libx264", "-crf", "17", "-preset", "veryfast"}
	if codec == "apple" {
		settings = []string{"-c:v", "h264_videotoolbox", "-b:v", "22M", "-realtime", "1"}
	}
	args := []string{"-v", "error", "-f", "rawvideo", "-pixel_format", "rgba",
		"-video_size", fmt.Sprintf("%dx%d", w, h), "-framerate", "30", "-i", "pipe:0",
		"-vf", "crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,scale=out_color_matrix=bt709:in_range=full:out_range=tv,format=yuv420p",
		"-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"}
	cmd := exec.Command("ffmpeg", append(append(args, settings...), path)...)
	cmd.Stderr = os.Stderr
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	return &ffmpegPipe{cmd: cmd, stdin: stdin}, nil
}

func muxFFmpeg(video, sound, out string) error {
	c := exec.Command("ffmpeg", "-v", "error", "-n", "-i", video, "-i", sound,
		"-c:v", "copy", "-c:a", "aac", "-b:a", "224k", "-movflags", "+faststart", out)
	c.Stdout, c.Stderr = os.Stdout, os.Stderr
	return c.Run()
}

// ringSource reads pictures from the game's shared-memory ring.
type ringSource struct {
	agent *rpcConn
	file  *os.File
	data  []byte
	seen  uint64
}

func openRing(socket string) (*ringSource, error) {
	agent, err := dialAgent(socket)
	if err != nil {
		return nil, err
	}
	// The maximum ring width, so common native sizes need no CPU rescale.
	reply, err := agent.Call("render.picture.open", map[string]any{"width": 2560, "fps": 60, "transport": "ring"})
	if err != nil {
		agent.Close()
		return nil, err
	}
	f, err := os.OpenFile(str(reply["path"]), os.O_RDWR, 0)
	if err != nil {
		agent.Close()
		return nil, err
	}
	st, err := f.Stat()
	if err != nil {
		agent.Close()
		f.Close()
		return nil, err
	}
	data, err := syscall.Mmap(int(f.Fd()), 0, int(st.Size()), syscall.PROT_READ|syscall.PROT_WRITE, syscall.MAP_SHARED)
	if err != nil {
		agent.Close()
		f.Close()
		return nil, err
	}
	if len(data) < 256 || string(data[:8]) != "H2PICT\x00\x01" {
		agent.Close()
		f.Close()
		return nil, errors.New("Unexpected picture ring version")
	}
	return &ringSource{agent: agent, file: f, data: data}, nil
}

func (s *ringSource) Close() error {
	// Closing the socket wakes the event reader; the mapping stays until
	// the process exits.
	return s.agent.Close()
}

func (s *ringSource) Next() (Frame, error) {
	le := binary.LittleEndian
	capacity := le.Uint64(s.data[32:])
	for {
		ev, err := s.agent.read()
		if err != nil {
			return Frame{}, err
		}
		if str(obj(ev["params"])["kind"]) != "picture" {
			continue
		}
		newest := le.Uint64(s.data[40:])
		if newest <= s.seen {
			continue
		}
		slot := newest % 3
		header := 64 + 48*slot
		seq, n := le.Uint64(s.data[header:]), le.Uint64(s.data[header+8:])
		tick, present := le.Uint64(s.data[header+16:]), le.Uint64(s.data[header+24:])
		w, h := int(le.Uint32(s.data[header+40:])), int(le.Uint32(s.data[header+44:]))
		size := uint64(w) * uint64(h) * 4
		if n != newest || seq%2 != 0 || !(size > 0 && size <= capacity) {
			continue
		}
		start := 256 + slot*capacity
		if start+size > uint64(len(s.data)) {
			continue
		}
		pixels := make([]byte, size)
		copy(pixels, s.data[start:start+size])
		if le.Uint64(s.data[header:]) != seq {
			continue
		}
		s.seen = newest
		le.PutUint64(s.data[48:], newest)
		return Frame{Tick: tick, Present: present, W: w, H: h, Pixels: pixels}, nil
	}
}

// parseInterspersed parses flags that may follow positional arguments.
func parseInterspersed(fs *flag.FlagSet, args []string) ([]string, error) {
	var pos []string
	for {
		if err := fs.Parse(args); err != nil {
			return nil, err
		}
		args = fs.Args()
		if len(args) == 0 {
			return pos, nil
		}
		pos = append(pos, args[0])
		args = args[1:]
	}
}

func runRecord(args []string) error {
	fs := flag.NewFlagSet("record", flag.ContinueOnError)
	ticks := fs.Int("ticks", 300, "ticks to record")
	defCodec := "x264"
	if runtime.GOOS == "darwin" {
		defCodec = "apple"
	}
	codec := fs.String("encoder", defCodec, "apple or x264")
	pos, err := parseInterspersed(fs, args)
	if err != nil {
		return err
	}
	if len(pos) != 2 {
		return errors.New("usage: record SOCKET OUTPUT [--ticks N] [--encoder apple|x264]")
	}
	if *codec != "apple" && *codec != "x264" {
		return fmt.Errorf("--encoder must be apple or x264")
	}
	socket, out := pos[0], pos[1]
	if _, statErr := os.Stat(out); *ticks < 1 || statErr == nil {
		return errors.New("Choose a positive tick count and a new output file")
	}
	agent, err := dialAgent(socket)
	if err != nil {
		return err
	}
	defer agent.Close()
	call := agent.Call
	if _, err := call("session.claim", nil); err != nil {
		return err
	}
	defer call("session.release", nil)
	status, err := call("session.status", nil)
	if err != nil {
		return err
	}
	if truthy(at(status, "at", "paused")) {
		return errors.New("Resume the game before starting a recording")
	}
	if _, err := call("session.pause", map[string]any{"max_ms": 600000}); err != nil {
		return err
	}
	defer call("session.resume", nil)
	src, err := openRing(socket)
	if err != nil {
		return err
	}
	r := &recorder{call: call, source: src, encoder: startFFmpeg, mux: muxFFmpeg}
	rep, err := r.record(out, *ticks, *codec)
	if err != nil {
		return err
	}
	b, _ := json.Marshal(rep)
	fmt.Println(string(b))
	return nil
}
