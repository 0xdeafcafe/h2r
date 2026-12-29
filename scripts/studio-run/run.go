package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync/atomic"
	"time"
)

// A Result is one line of result.jsonl.
type Result struct {
	Area    string   `json:"area"`
	File    string   `json:"file"`
	Feature int      `json:"feature"`
	Also    []int    `json:"also,omitempty"`
	Words   string   `json:"words"`
	Step    int      `json:"step"` // the line of the steps file
	Kind    string   `json:"kind"`
	Call    string   `json:"call"`
	State   string   `json:"state"` // ok, failed, crashed, notrun, left
	OK      bool     `json:"ok"`
	TookMS  int64    `json:"took_ms"`
	Answer  string   `json:"answer,omitempty"`
	Wants   int      `json:"wants,omitempty"` // how many held
	Pics    []Pic    `json:"pictures,omitempty"`
	See     []string `json:"see,omitempty"`
	Why     string   `json:"why,omitempty"`
	Log     string   `json:"log,omitempty"`
}

// A Pic is one picture, with the drawing it is set beside.
type Pic struct {
	File string `json:"file"` // the light copy, from OUT
	Like string `json:"like,omitempty"`
	// What ick itself found in the picture: words cut, one thing over another.
	Found []string `json:"found,omitempty"`
	// What was still being read when the picture had to be taken.
	Pending []string `json:"pending,omitempty"`
}

// settling is how long a picture may wait until ick says all of it is drawn.
const settling = 6 * time.Second

// Run is the state of one go through the files.
type Run struct {
	copies    *Copies // where the run's own tags go at the end
	o         *Options
	files     []*File
	book      *Book
	dir       string
	ick, game *Program
	vars      map[string]any
	last      any    // the last answer
	lastKind  string // c or g
	results   []*Result
	jsonl     *os.File
	whole     *os.File
	pics      *shrinker
	began     time.Time
	paged     time.Time
	calls     int
	crashes   int
	age       int           // grows whenever what was open is lost
	unready   string        // why what the area needs first could not be done again
	resets    time.Duration // spent on resets after failures
	keeps     bool          // the setup after a `restart` makes no level again
	stopping  atomic.Bool
	missing   map[string]bool
	has       map[string]bool // ick's own list of methods
}

func newRun(o *Options, files []*File) (*Run, error) {
	r := &Run{o: o, files: files, book: readBook(o), vars: map[string]any{}, began: time.Now()}
	if err := os.MkdirAll(filepath.Join(o.out, "pics"), 0o755); err != nil {
		return nil, err
	}
	if err := r.keepOthers(); err != nil {
		return nil, err
	}
	var err error
	if r.dir, err = os.MkdirTemp("", "run."); err != nil {
		return nil, err
	}
	// A socket's path has room for about 100 letters.
	if n := len(filepath.Join(r.dir, "s")); n > 100 {
		return nil, fmt.Errorf("TMPDIR is too long for a socket: %s", r.dir)
	}
	own := o.data == ""
	if err := giveFiles("out", o.out); err != nil {
		return nil, err
	}
	if own {
		o.data = filepath.Join(r.dir, "d")
		if err := giveFiles("data", o.data); err != nil {
			return nil, err
		}
	}
	for _, d := range []string{o.data, filepath.Join(r.dir, "c"), filepath.Join(r.dir, "f")} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			return nil, err
		}
	}
	if tags := filepath.Join(o.data, "tags"); o.tags != "" {
		if _, err := os.Stat(tags); err != nil {
			t := time.Now()
			copies := &Copies{from: o.tags}
			n, err := copies.take(tags)
			if err != nil {
				return nil, err
			}
			if own {
				r.copies = copies
			}
			if n < 0 {
				fmt.Printf("tags copied in %s\n", seconds(time.Since(t)))
			} else {
				fmt.Printf("tags of an earlier run used again, %d mended, in %s\n", n, seconds(time.Since(t)))
			}
		}
	}
	if o.imports != "" {
		if err := copyImports(o.imports, o.data); err != nil {
			return nil, err
		}
	}
	r.vars["O"], r.vars["DATA"], r.vars["DISC"], r.vars["H2_DISC"] = o.out, o.data, o.disc, o.disc
	r.vars["GAME"] = filepath.Join(r.dir, "g")
	r.pics = newShrinker(o.out)
	r.ick, r.game = ick(o, r.dir), game(o, r.dir)
	return r, nil
}

// keepOthers opens result.jsonl. A run of some areas only keeps what is
// already there of the others, so one page holds the whole.
func (r *Run) keepOthers() error {
	path := filepath.Join(r.o.out, "result.jsonl")
	now := map[string]bool{}
	for _, f := range r.files {
		now[f.Name] = true
	}
	if r.o.only != "" || r.o.from > 0 {
		if f, err := os.Open(path); err == nil {
			in := bufio.NewScanner(f)
			in.Buffer(nil, 16<<20)
			for in.Scan() {
				res := &Result{}
				if json.Unmarshal(in.Bytes(), res) == nil && !now[res.File] {
					r.results = append(r.results, res)
				}
			}
			f.Close()
		}
	}
	var err error
	if r.jsonl, err = os.Create(path); err != nil {
		return err
	}
	for _, res := range r.results {
		b, _ := json.Marshal(res)
		r.jsonl.Write(append(b, '\n'))
	}
	if r.o.answers {
		r.whole, err = os.Create(filepath.Join(r.o.out, "answers.jsonl"))
	}
	return err
}

func (r *Run) all() error {
	t := time.Now()
	if err := r.ick.start(180 * time.Second); err != nil {
		return err
	}
	fmt.Printf("ick is up in %s, process %d\n", seconds(time.Since(t)), r.ick.cmd.Process.Pid)
	r.askMethods()
	for _, f := range r.files {
		if err := r.file(f); err != nil {
			return err
		}
		if r.stopping.Load() {
			return errors.New("stopped")
		}
	}
	return nil
}

// askMethods keeps what this ick can do, so a call it lacks is said to be
// missing and is no fault of the feature.
func (r *Run) askMethods() {
	v, err := r.ick.conn.call("session.methods", []byte(`{"brief":true}`), 60*time.Second)
	if err != nil {
		return
	}
	r.has = map[string]bool{}
	var walk func(v any)
	walk = func(v any) {
		switch t := v.(type) {
		case []any:
			for _, x := range t {
				walk(x)
			}
		case map[string]any:
			if n, ok := t["name"].(string); ok && methodName.MatchString(n) {
				r.has[n] = true
				return
			}
			for k, x := range t {
				if methodName.MatchString(k) {
					r.has[k] = true
				}
				walk(x)
			}
		case string:
			if n, _, _ := strings.Cut(t, " "); methodName.MatchString(strings.TrimSuffix(n, ":")) {
				r.has[strings.TrimSuffix(n, ":")] = true
			}
		}
	}
	walk(v)
	if len(r.has) < 100 {
		r.has = nil
	}
}

// How a feature went, for the features that need it.
type done struct {
	ok  bool
	age int
	ft  *Feature
}

func (r *Run) file(f *File) error {
	t, from := time.Now(), len(r.results)
	r.vars["AREA"] = f.Name
	head := &Feature{Words: "what the area needs first"}
	r.unready = ""
	fine, err := r.steps(f, head, f.Setup)
	if err != nil {
		return err
	}
	was := map[int]*done{}
	for _, ft := range f.Features {
		if ft.Optional && !r.o.all {
			continue
		}
		if r.stopping.Load() {
			return nil
		}
		d := &done{ft: ft}
		if !fine && !r.o.goOn {
			r.skip(f, ft, "what the area needs first failed")
		} else if n := r.ready(f, ft, was); n != 0 && !r.o.goOn {
			r.skip(f, ft, fmt.Sprintf("it stands on feature %d, which failed", n))
		} else {
			if d.ok, err = r.steps(f, ft, ft.Steps); err != nil {
				return err
			}
			if asks := r.asking(); d.ok && asks != "" {
				d.ok = false
				res := r.blank(f, ft, &Step{Kind: "note", Line: ft.Line})
				res.State, res.OK, res.Call = "failed", false, ""
				res.Why = "it left a question open over the window: " + asks
				r.write(res)
			}
			if !d.ok && !r.o.goOn {
				t := time.Now()
				if err := r.clean(f); err != nil {
					return err
				}
				r.resets += time.Since(t)
			}
			d.age = r.age
		}
		was[ft.Num] = d
		r.page(false)
	}
	good, bad, look := 0, 0, 0
	for _, s := range r.results[from:] {
		switch s.State {
		case "ok":
			good++
		case "failed", "crashed":
			bad++
		}
		look += len(s.Pics)
	}
	fmt.Printf("%-22s %4d ok %3d failed %3d pictures %8s\n", f.Name, good, bad, look, seconds(time.Since(t)))
	return nil
}

// asking is the question that waits in ick's window, or "". Nothing after it
// is seen in a picture, so a feature that leaves one open failed.
func (r *Run) asking() string {
	v, err := r.ick.conn.call("shell.dialogs", json.RawMessage("{}"), usualLimit)
	if err != nil {
		return ""
	}
	return question(v)
}

func question(v any) string {
	for _, d := range rowsOf(v) {
		if open, _ := d["open"].(bool); open && d["asks"] != nil {
			return short(plain(d["asks"]), 160)
		}
	}
	return ""
}

// ready says which feature this one stands on did not work, or 0. What was
// lost to a reset since is done again, without pictures.
func (r *Run) ready(f *File, ft *Feature, was map[int]*done) int {
	for _, n := range ft.Needs {
		d := was[n]
		if d == nil || !d.ok {
			return n
		}
		if d.age == r.age {
			continue
		}
		if back := r.ready(f, d.ft, was); back != 0 {
			return back
		}
		if !r.quiet(d.ft.Steps) {
			return n
		}
		d.age = r.age
	}
	return 0
}

// quiet does the calls and sets of steps once more and writes nothing down.
func (r *Run) quiet(steps []*Step) bool { return r.quietly(steps, new(string)) }

// quietly is quiet, and puts the first call that did not work in why.
func (r *Run) quietly(steps []*Step, why *string) bool {
	good := true
	bad := func(s *Step, said string) {
		good = false
		if *why == "" {
			*why = s.Method + ": " + said
		}
	}
	for _, s := range steps {
		if s.Kind != "c" && s.Kind != "g" {
			continue
		}
		if r.keeps && makes(s.Method) {
			continue
		}
		params, lack := r.fill(s.Params)
		if lack != "" {
			bad(s, "$"+lack+" has no value")
			continue
		}
		if held := r.o.held(s); held != "" {
			bad(s, held)
			continue
		}
		v, err := r.call(s.Kind, s.Method, onceMore(s.Method, params), s.Limit)
		if err != nil {
			if !wantsRefusal(s) && !stillThere(s.Method, err) {
				bad(s, err.Error())
			}
			if errors.Is(err, errGone) || errors.Is(err, errSlow) {
				return false
			}
			continue
		}
		for _, l := range s.After {
			if l.Kind == "set" {
				if v, err := r.kept(l, v); err == nil {
					r.vars[l.Name] = v
				}
			}
		}
	}
	return good
}

// stillThere is a package made before the reset: a reset closes levels, and
// the package is there as it was wanted.
func stillThere(method string, err error) bool {
	return method == "package.new" && strings.HasSuffix(err.Error(), " exists")
}

// makes is a call that makes the level of an area. After `restart` it is not
// done again: what was saved in the first one is what the steps then look for.
func makes(method string) bool { return method == "map.new" }

// onceMore is a call's params when it is done again: the level the first one
// made is there, and the new one takes its place.
func onceMore(method, params string) string {
	if method != "map.new" {
		return params
	}
	var p map[string]any
	if json.Unmarshal([]byte(params), &p) != nil {
		return params
	}
	p["replace"] = true
	b, _ := json.Marshal(p)
	return string(b)
}

func (r *Run) kept(l *Line, answer any) (any, error) {
	if l.Op == "=" {
		text, lack := r.fill(l.Value)
		if lack != "" {
			return nil, fmt.Errorf("$%s has no value", lack)
		}
		return value(text), nil
	}
	path, lack := r.words(l.Path)
	if lack != "" {
		return nil, fmt.Errorf("$%s has no value", lack)
	}
	return look(answer, path)
}

func (r *Run) fill(s string) (string, string) {
	var lack []string
	out := fill(s, func(n string) (any, bool) { v, ok := r.vars[n]; return v, ok }, &lack)
	if len(lack) > 0 {
		return out, lack[0]
	}
	return out, ""
}

// words fills the names of a want or a file name, where no JSON quotes go.
func (r *Run) words(s string) (string, string) {
	lack := ""
	out := varName.ReplaceAllStringFunc(s, func(m string) string {
		v, ok := r.vars[m[1:]]
		if !ok {
			lack = m[1:]
			return m
		}
		return plain(v)
	})
	return out, lack
}

// opensLevel are the calls whose level comes to the front with the next frame.
var opensLevel = map[string]bool{"doc.open": true, "map.new": true, "source.open": true}

// frame draws once, small. A person sees a level come up before his next
// press; without it a page asked for next would go behind the level.
func (r *Run) frame() {
	b, _ := json.Marshal(map[string]any{"out": filepath.Join(r.dir, "frame.png"), "size": []int{960, 600}, "items": false})
	r.ick.conn.call("shell.capture", b, 60*time.Second)
}

var stillReading = regexp.MustCompile(`still (being read|being looked in|opening|reading)|ask again in a little`)

// laterPress is a press refused after its first part was done.
var laterPress = regexp.MustCompile(`step ([2-9]|[1-9][0-9]+): `)

// waits says a refusal is only for now. The words on the screen that a press
// lists are not the refusal, and a press that did some of its parts is not
// done again: its first part would meet what the last one opened.
func waits(method, said string) bool {
	said, _, _ = strings.Cut(said, " On screen: ")
	if method == "shell.press" && laterPress.MatchString(said) {
		return false
	}
	return stillReading.MatchString(said)
}

func (r *Run) call(kind, method, params string, limit time.Duration) (any, error) {
	p := r.ick
	if kind == "g" {
		p = r.game
		if r.o.ickGame {
			// ick runs the game, so the line is asked of that one.
			if err := p.join(filepath.Join(r.dir, "c", "editor-*")); err != nil {
				return nil, err
			}
		} else if p.cmd == nil {
			if err := p.start(300 * time.Second); err != nil {
				return nil, err
			}
			fmt.Printf("the game is up, process %d\n", p.cmd.Process.Pid)
		}
	}
	r.calls++
	if r.calls == r.o.crashAt {
		p.cmd.Process.Kill()
	}
	// A level goes on being read after it is opened. What cannot be done until
	// then is asked again inside the step's own limit, as a person would.
	for end := time.Now().Add(limit); ; time.Sleep(200 * time.Millisecond) {
		v, err := p.conn.call(method, json.RawMessage(params), limit)
		var said *rpcError
		if !errors.As(err, &said) || !waits(method, said.Message) || time.Now().After(end) {
			if err == nil && kind == "c" && opensLevel[method] {
				r.frame()
			}
			return v, err
		}
	}
}

func wantsRefusal(s *Step) bool {
	for _, l := range s.After {
		if l.Kind == "want" && l.Op == "refused" {
			return true
		}
	}
	return false
}

func (r *Run) write(res *Result) {
	r.results = append(r.results, res)
	b, _ := json.Marshal(res)
	r.jsonl.Write(append(b, '\n'))
}

func (r *Run) blank(f *File, ft *Feature, s *Step) *Result {
	res := &Result{Area: f.Area, File: f.Name, Feature: ft.Num, Also: ft.Also, Words: ft.Words, Step: s.Line, Kind: s.Kind, State: "ok", OK: true}
	switch s.Kind {
	case "c", "g":
		res.Call = s.Method + " " + s.Params
	case "left":
		res.State, res.OK, res.Why = "left", false, s.Why
	case "structure":
		res.Call = "structure " + s.Method
	default:
		res.Call = s.Kind
	}
	return res
}

func (r *Run) skip(f *File, ft *Feature, why string) {
	s := &Step{Kind: "note", Line: ft.Line}
	res := r.blank(f, ft, s)
	res.State, res.OK, res.Why, res.Call = "notrun", false, why, ""
	r.write(res)
	for _, s := range ft.Steps {
		if s.Kind == "left" {
			r.write(r.blank(f, ft, s))
		}
	}
}

// steps does the steps of one feature and says whether all of them held.
// The first that does not ends the feature; its left lines are still kept.
func (r *Run) steps(f *File, ft *Feature, steps []*Step) (bool, error) {
	good := true
	for i, s := range steps {
		res := r.blank(f, ft, s)
		if s.Kind == "left" {
			r.write(res)
			continue
		}
		if !good && !r.o.goOn {
			continue
		}
		var err error
		t := time.Now()
		switch s.Kind {
		case "reset":
			if ft.Num == 0 {
				r.age++
				if r.empty() != nil || s.All && r.alone() != nil {
					err = r.again(f, "c")
				}
			} else {
				err = r.clean(f)
			}
		case "restart":
			r.ick.stop()
			if err = r.ick.start(180 * time.Second); err == nil {
				r.age++
				r.keeps = true
				r.setup(f)
				r.keeps = false
			}
		case "structure":
			if why := r.o.structure(s.Method, s.Limit); why != nil {
				res.State, res.OK, res.Why = "failed", false, why.Error()
			}
		case "c", "g":
			good = r.one(res, r.pictured(f, ft, s))
		}
		if err != nil {
			return false, err
		}
		if s.Kind != "c" && s.Kind != "g" {
			res.TookMS = time.Since(t).Milliseconds()
		}
		if res.State != "crashed" {
			r.lines(f, ft, res, s, i)
		}
		good = good && res.OK
		if !res.OK && r.unready != "" {
			res.Why += " (since the reset before this, what the area needs first is not all there. " + r.unready + ")"
		}
		r.write(res)
		if res.State == "crashed" {
			if err := r.again(f, s.Kind); err != nil {
				return false, err
			}
		}
	}
	return good, nil
}

// one makes one call and judges the bare answer.
func (r *Run) one(res *Result, s *Step) bool {
	bad := func(state, why string) bool {
		res.State, res.OK, res.Why = state, false, why
		return false
	}
	params, lack := r.fill(s.Params)
	if lack != "" {
		return bad("notrun", "$"+lack+" has no value: the step that finds it did not work")
	}
	res.Call = s.Method + " " + params
	if s.Kind == "c" && r.has != nil && !r.has[s.Method] {
		return bad("notrun", "this ick has no "+s.Method)
	}
	if why := r.o.held(s); why != "" {
		return bad("notrun", why)
	}
	t := time.Now()
	v, err := r.call(s.Kind, s.Method, params, s.Limit)
	for end := t.Add(s.Limit); s.Until && err == nil && !r.holds(s, v) && time.Now().Before(end); {
		time.Sleep(500 * time.Millisecond)
		v, err = r.call(s.Kind, s.Method, params, max(time.Until(end), usualLimit))
	}
	res.TookMS = time.Since(t).Milliseconds()
	r.lastKind = s.Kind
	r.last = v
	if r.whole != nil {
		text := any(v)
		if err != nil {
			text = map[string]any{"error": err.Error()}
		}
		b, _ := json.Marshal(map[string]any{"file": res.File, "step": s.Line, "call": res.Call, "answer": text})
		r.whole.Write(append(b, '\n'))
	}
	res.Answer = short(plain(v), 600)
	var said *rpcError
	switch {
	case err == nil:
		if wantsRefusal(s) {
			return bad("failed", "it was done, and should have been refused")
		}
	case errors.As(err, &said):
		res.Answer = short(said.Message, 600)
		r.last = map[string]any{"message": said.Message, "code": float64(said.Code), "data": said.Data}
		if !wantsRefusal(s) {
			return bad("failed", "refused: "+short(said.Message, 600))
		}
	case errors.Is(err, errSlow):
		return bad("failed", fmt.Sprintf("%v (%v)", err, s.Limit))
	default:
		p := r.ick
		if s.Kind == "g" {
			p = r.game
		}
		how := err.Error()
		// The system may take a moment to say how it ended.
		for i := 0; i < 40; i++ {
			if h, gone := p.gone(); gone {
				how = p.name + " ended: " + h
				break
			}
			time.Sleep(50 * time.Millisecond)
		}
		res.Log = tail(p.log, 12)
		return bad("crashed", how)
	}
	return true
}

// holds says whether every want of a step is so in this answer. One that
// needs a value nobody kept is left for [Run.lines] to speak of.
func (r *Run) holds(s *Step, v any) bool {
	for _, l := range s.After {
		if l.Kind != "want" || l.Op == "ok" || l.Op == "refused" {
			continue
		}
		right, lack := r.words(l.Value)
		now := *l
		if lack == "" {
			now.Path, lack = r.words(l.Path)
		}
		if lack == "" && judge(&now, v, right) != "" {
			return false
		}
	}
	return true
}

// lines goes through a step's set, want, pic and see. A want that does not
// hold fails the step, and its pictures are taken all the same.
func (r *Run) lines(f *File, ft *Feature, res *Result, s *Step, nth int) {
	bad := func(why string) {
		if res.OK {
			res.State, res.OK, res.Why = "failed", false, why
		}
	}
	answered := res.OK
	for _, l := range s.After {
		switch l.Kind {
		case "see":
			res.See = append(res.See, l.Value)
		case "set":
			if !answered {
				continue
			}
			v, err := r.kept(l, r.last)
			if err != nil {
				bad(fmt.Sprintf("no $%s: %v", l.Name, err))
				continue
			}
			r.vars[l.Name] = v
		case "want":
			if !answered || l.Op == "ok" {
				continue
			}
			right, lack := r.words(l.Value)
			now := *l
			if lack == "" {
				now.Path, lack = r.words(l.Path)
			}
			if lack != "" {
				bad("$" + lack + " has no value")
				continue
			}
			if l.Op == "refused" {
				said := plain(r.last)
				if m, ok := r.last.(map[string]any); ok {
					said, _ = m["message"].(string)
				}
				if !strings.Contains(strings.ToLower(said), strings.ToLower(strings.Trim(right, `"`))) {
					bad(fmt.Sprintf("refused in other words than %q", right))
					continue
				}
			} else if why := judge(&now, r.last, right); why != "" {
				bad(fmt.Sprintf("line %d: %s", l.Line, why))
				continue
			}
			res.Wants++
		case "pic":
			if !answered && res.State == "notrun" {
				continue
			}
			p, err := r.picture(f, ft, l, s)
			if err != nil {
				bad("no picture: " + err.Error())
				continue
			}
			res.Pics = append(res.Pics, p)
		}
	}
}

// presses are the calls that draw the page themselves: an open menu and the
// words in a search box are gone after them, so their picture is theirs.
const presses = "shell.press"

func (r *Run) pictureFile(f *File, ft *Feature, l *Line) string {
	return filepath.Join(r.o.out, "pics", f.Name, fmt.Sprintf("%02d-%s.png", ft.Num, l.Name))
}

// pictured is s, and for a press with a pic line the same press asked to keep
// its last frame there.
func (r *Run) pictured(f *File, ft *Feature, s *Step) *Step {
	if s.Kind != "c" || s.Method != presses {
		return s
	}
	for _, l := range s.After {
		if l.Kind != "pic" {
			continue
		}
		file := r.pictureFile(f, ft, l)
		os.MkdirAll(filepath.Dir(file), 0o755)
		os.Remove(file)
		b, _ := json.Marshal(file)
		drawn := *s
		drawn.Params = strings.TrimSuffix(strings.TrimSpace(s.Params), "}") + `,"size":[1440,900],"scale":2,"out":` + string(b) + "}"
		return &drawn
	}
	return s
}

func (r *Run) picture(f *File, ft *Feature, l *Line, s *Step) (Pic, error) {
	file := r.pictureFile(f, ft, l)
	var found, pending []string
	if s.Kind == "c" && s.Method == presses {
		if !isFile(file) {
			return Pic{}, errors.New("the press left none")
		}
		found, pending = findings(r.last)
		return Pic{File: r.pics.add(file), Like: r.like(f, ft, l), Found: found, Pending: pending}, nil
	}
	if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
		return Pic{}, err
	}
	os.Remove(file)
	if s.Kind != "g" {
		b, _ := json.Marshal(map[string]any{"out": file, "size": []int{1440, 900}, "scale": 2, "items": false, "settle_timeout_ms": settling.Milliseconds()})
		v, err := r.ick.conn.call("shell.capture", b, 90*time.Second)
		if err != nil {
			return Pic{}, err
		}
		found, pending = findings(v)
	} else {
		b, _ := json.Marshal(map[string]any{"path": file})
		if _, err := r.game.conn.call("host.screenshot", b, 30*time.Second); err != nil {
			// A game with no window draws a frame for the asking.
			v, err := r.game.conn.call("render.capture", []byte("{}"), 60*time.Second)
			if err != nil {
				return Pic{}, err
			}
			from := findPNG(v)
			if from == "" {
				return Pic{}, fmt.Errorf("render.capture named no picture: %s", short(plain(v), 200))
			}
			if out, err := exec.Command("cp", from, file).CombinedOutput(); err != nil {
				return Pic{}, fmt.Errorf("%v: %s", err, out)
			}
		}
	}
	return Pic{File: r.pics.add(file), Like: r.like(f, ft, l), Found: found, Pending: pending}, nil
}

// like is the drawing a picture is set beside: the one its line names, else
// the feature's own.
func (r *Run) like(f *File, ft *Feature, l *Line) string {
	like := l.Value
	if like == "" {
		if row := r.book.find(f.Area, ft.Num); row != nil {
			like = row.Drawing
		}
	}
	if like == "" {
		return ""
	}
	return r.pics.drawing(r.o.design, like)
}

// findings reads what shell.capture says of its own picture.
func findings(v any) (found, pending []string) {
	m, _ := v.(map[string]any)
	list, _ := m["findings"].([]any)
	for i, x := range list {
		if i == 12 {
			found = append(found, fmt.Sprintf("and %d more", len(list)-i))
			break
		}
		f, _ := x.(map[string]any)
		line := plain(f["kind"]) + ": " + plain(f["item"])
		if o, ok := f["other"].(string); ok && o != "" {
			line += " and " + o
		}
		found = append(found, short(line, 160))
	}
	if m["settled"] == false {
		list, _ := m["pending"].([]any)
		for _, x := range list {
			pending = append(pending, short(plain(x), 160))
		}
		if len(pending) == 0 {
			pending = []string{"the picture was still changing"}
		}
	}
	return found, pending
}

func findPNG(v any) string {
	switch t := v.(type) {
	case string:
		if strings.HasSuffix(t, ".png") {
			return t
		}
	case []any:
		for _, x := range t {
			if p := findPNG(x); p != "" {
				return p
			}
		}
	case map[string]any:
		for _, x := range t {
			if p := findPNG(x); p != "" {
				return p
			}
		}
	}
	return ""
}

// clean is `reset`: nothing open, nothing unsaved, no stand-ins, Home in
// front, then what the area needs first once more. An ick that does not
// answer even to that is ended and started again.
func (r *Run) clean(f *File) error {
	r.age++
	if err := r.empty(); err != nil {
		return r.again(f, "c")
	}
	if !r.setup(f) {
		if _, gone := r.ick.gone(); gone {
			return r.again(f, "c")
		}
	}
	return nil
}

func (r *Run) setup(f *File) bool {
	r.unready = ""
	why := ""
	good := r.quietly(f.Setup, &why)
	if !good {
		r.unready = why
	}
	return good
}

func (r *Run) empty() error {
	ask := func(method, params string) (any, error) {
		v, err := r.ick.conn.call(method, json.RawMessage(params), usualLimit)
		if errors.Is(err, errGone) || errors.Is(err, errSlow) {
			return nil, err
		}
		return v, nil
	}
	v, err := ask("shell.dialogs", "{}")
	if err != nil {
		return err
	}
	for _, d := range rowsOf(v) {
		if open, _ := d["open"].(bool); open {
			b, _ := json.Marshal(map[string]any{"id": d["id"], "open": false})
			if _, err := ask("shell.dialog", string(b)); err != nil {
				return err
			}
		}
	}
	if v, err = ask("shell.tabs", "{}"); err != nil {
		return err
	}
	for _, t := range rowsOf(v) {
		name := t["key"]
		if name == nil {
			name = t["doc"]
		}
		if name == nil {
			continue
		}
		b, _ := json.Marshal(map[string]any{"doc": name, "discard": true})
		if _, err := ask("shell.close", string(b)); err != nil {
			return err
		}
	}
	// The strip holds pages as well, which are no documents.
	strip, _ := look(v, ".frame.strip")
	for _, t := range rowsOf(strip) {
		if t["key"] == "home" || t["key"] == "world" {
			continue
		}
		b, _ := json.Marshal(map[string]any{"page": t["key"], "discard": true})
		if _, err := ask("shell.close", string(b)); err != nil {
			return err
		}
	}
	for _, c := range [][2]string{
		{"tour.stand_in", `{"clear":true}`},
		{"forge.mode", `{"on":false}`},
		{"doc.close", `{"doc":"map","discard":true}`},
		// A picture painted on outlives its level, and ick asks about it before it opens another.
		{"doc.close", `{"doc":"bitmaps","discard":true}`},
		{"shell.front", `{"tab":"home"}`},
	} {
		if c[0] == "shell.front" {
			if err := r.discBack(); err != nil {
				return err
			}
		}
		if _, err := ask(c[0], c[1]); err != nil {
			return err
		}
	}
	return nil
}

// discBack opens the disc again when something else stands in its place: a map
// opened from its file, or one a call made and opened itself, as
// sandbox.preview does.
func (r *Run) discBack() error {
	v, err := r.ick.conn.call("source.maps", []byte("{}"), usualLimit)
	if err != nil || isSource(v, r.o.disc) {
		return err
	}
	b, _ := json.Marshal(map[string]any{"path": r.o.disc})
	_, err = r.ick.conn.call("source.open", b, 60*time.Second)
	return err
}

// isSource reads from an answer of source.maps whether ick reads from path.
func isSource(v any, path string) bool {
	m, _ := v.(map[string]any)
	now, _ := m["source"].(string)
	return now != "" && filepath.Clean(now) == filepath.Clean(path)
}

// alone turns off the packages earlier areas made, so an area finds the disc
// as it is.
func (r *Run) alone() error {
	v, err := r.ick.conn.call("package.list", []byte("{}"), usualLimit)
	if err != nil {
		return err
	}
	for _, p := range rowsOf(v) {
		if p["on"] != true || p["editable"] != true || p["always_on"] == true {
			continue
		}
		b, _ := json.Marshal(map[string]any{"id": p["id"], "on": false})
		if _, err := r.ick.conn.call("package.enable", b, usualLimit); err != nil {
			return err
		}
	}
	return nil
}

// rowsOf finds the list of rows in an answer.
func rowsOf(v any) []map[string]any {
	var out []map[string]any
	switch t := v.(type) {
	case []any:
		for _, x := range t {
			if m, ok := x.(map[string]any); ok {
				out = append(out, m)
			}
		}
	case map[string]any:
		for _, k := range []string{"tabs", "dialogs", "docs", "packages"} {
			if l, ok := t[k]; ok {
				return rowsOf(l)
			}
		}
	}
	return out
}

const mostCrashes = 25

// again starts a program that ended or hangs once more, with the same data.
func (r *Run) again(f *File, kind string) error {
	if r.stopping.Load() {
		return errors.New("stopped")
	}
	r.crashes++
	if r.crashes > mostCrashes {
		return fmt.Errorf("%d crashes: this build cannot be tested", r.crashes)
	}
	r.age++
	if kind == "g" {
		r.game.stop()
		return nil // the next g line starts it
	}
	r.ick.stop()
	if err := r.ick.start(180 * time.Second); err != nil {
		return err
	}
	fmt.Printf("ick was started again, process %d\n", r.ick.cmd.Process.Pid)
	r.setup(f)
	return nil
}

func (r *Run) close() error {
	r.ick.stop()
	r.game.stop()
	r.pics.wait()
	r.page(true)
	r.jsonl.Close()
	if r.whole != nil {
		r.whole.Close()
	}
	fmt.Printf("%d calls in %s, ick started %d times and connected to %d times, %d crashes, %s of it resets\n%s\n",
		r.calls, seconds(time.Since(r.began)), r.ick.starts, r.ick.dials, r.crashes, seconds(r.resets), filepath.Join(r.o.out, "result.html"))
	if r.copies != nil {
		if err := r.copies.give(filepath.Join(r.o.data, "tags")); err != nil {
			fmt.Fprintln(os.Stderr, "the copy of the tags is not kept:", err)
		}
	}
	return os.RemoveAll(r.dir)
}
