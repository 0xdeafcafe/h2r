package main

import (
	"encoding/binary"
	"encoding/json"
	"errors"
	"image/png"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func file(t *testing.T, text string) (*File, []error) {
	t.Helper()
	p := filepath.Join(t.TempDir(), "07-home.steps")
	if err := os.WriteFile(p, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
	return parseFile(p)
}

func TestAFileIsReadLineByLine(t *testing.T) {
	f, bad := file(t, `area Home and first run
c doc.open {"map":"coagulation"}
feature 4 Open a level # from Home
also 5 6
needs 2,3
limit 90
c doc.list          
set NAME [0].name # keep it
want [0].name == coagulation
pic open like home-built
see "the level", whole
c doc.close {"doc":"map"}
left "a person at the window"
`)
	if len(bad) > 0 {
		t.Fatal(bad)
	}
	if len(f.Setup) != 1 || len(f.Features) != 1 {
		t.Fatalf("setup %d, features %d", len(f.Setup), len(f.Features))
	}
	ft := f.Features[0]
	if ft.Num != 4 || len(ft.Also) != 2 || len(ft.Needs) != 2 || len(ft.Steps) != 3 {
		t.Fatalf("%+v", ft)
	}
	if ft.Steps[0].Limit != 90*time.Second || ft.Steps[1].Limit != usualLimit {
		t.Fatal("a limit is for the next step alone")
	}
	a := ft.Steps[0].After
	if len(a) != 4 || a[0].Path != "[0].name" || a[1].Value != "coagulation" || a[2].Value != "home-built" {
		t.Fatalf("%+v", a)
	}
}

func TestPressesHaveTimeToSayWhatIsOnScreen(t *testing.T) {
	f, bad := file(t, "area A\nfeature 1 x\nc shell.press {\"do\":\"until ###a\"}\nlimit 90\nc shell.press {\"do\":\"until ###a\"}\nc doc.list\n")
	if len(bad) > 0 {
		t.Fatal(bad)
	}
	s := f.Features[0].Steps
	if s[0].Limit != pressLimit || s[1].Limit != 90*time.Second || s[2].Limit != usualLimit {
		t.Fatalf("%v %v %v", s[0].Limit, s[1].Limit, s[2].Limit)
	}
}

func TestAStructureIsCutIntoTheDataFolder(t *testing.T) {
	f, bad := file(t, "area A\nfeature 1 x\nlimit 60\nstructure coagulation-base\n")
	if len(bad) > 0 {
		t.Fatal(bad)
	}
	s := f.Features[0].Steps[0]
	if s.Kind != "structure" || s.Method != "coagulation-base" || s.Limit != 60*time.Second {
		t.Fatalf("%+v", s)
	}
	if _, bad := file(t, "area A\nfeature 1 x\nstructure --all\n"); len(bad) != 1 {
		t.Fatal("a key is no switch")
	}
	dir := t.TempDir()
	o := &Options{studio: filepath.Join(dir, "h2studio"), data: filepath.Join(dir, "d"), disc: "x.iso"}
	if err := o.structure(s.Method, s.Limit); err == nil {
		t.Fatal("no h2 to cut it")
	}
	told := filepath.Join(dir, "told")
	script := "#!/bin/sh\necho \"$@\" > '" + told + "'\n[ \"$4\" = coagulation-base ] || { echo no such key; exit 1; }\n"
	if err := os.WriteFile(filepath.Join(dir, "h2"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := o.structure(s.Method, s.Limit); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(told); strings.TrimSpace(string(b)) != "structures pack --only coagulation-base --data "+o.data+" --disc x.iso" {
		t.Fatalf("%s", b)
	}
	if err := o.structure("nothing", s.Limit); err == nil || !strings.Contains(err.Error(), "no such key") {
		t.Fatal(err)
	}
}

func TestUntilIsForTheNextStepAlone(t *testing.T) {
	f, bad := file(t, "area A\nfeature 1 x\nuntil 60\nc make.code.result\nwant .state == done\nc doc.list\n")
	if len(bad) > 0 {
		t.Fatal(bad)
	}
	s := f.Features[0].Steps
	if !s[0].Until || s[0].Limit != time.Minute || s[1].Until || s[1].Limit != usualLimit {
		t.Fatalf("%+v %+v", s[0], s[1])
	}
	r := &Run{vars: map[string]any{}}
	if r.holds(s[0], map[string]any{"state": "running"}) || !r.holds(s[0], map[string]any{"state": "done"}) {
		t.Fatal("asked again until the want holds")
	}
}

func TestTheMadeUpFilesAreWhereAStepLooks(t *testing.T) {
	out, data := t.TempDir(), t.TempDir()
	if err := giveFiles("out", out); err != nil {
		t.Fatal(err)
	}
	if err := giveFiles("data", data); err != nil {
		t.Fatal(err)
	}
	for _, p := range []string{out + "/frames.csv", out + "/dolly.jma", out + "/gen.go", out + "/any.png", out + "/skill/SKILL.md", data + "/studio/profiler/1.h2perf", data + "/studio/profiler/2.h2perf"} {
		if !isFile(p) {
			t.Fatal(p)
		}
	}
	// A recording is a line that says what it is, then the whole of it.
	b, _ := os.ReadFile(data + "/studio/profiler/2.h2perf")
	lines := strings.Split(strings.TrimSpace(string(b)), "\n")
	if len(lines) != 2 || !json.Valid([]byte(lines[0])) || !json.Valid([]byte(lines[1])) {
		t.Fatal("not a recording")
	}
}

func TestFaultsNameTheirLine(t *testing.T) {
	_, bad := file(t, "area A\nfeature 1 x\nfly away\nc nodots\nwant .a =~ 3\n")
	if len(bad) != 3 || !strings.Contains(bad[0].Error(), "steps:3") {
		t.Fatal(bad)
	}
}

func TestNamesGiveTheirValues(t *testing.T) {
	vars := map[string]any{"N": 4.0, "P": `objects\hog`, "L": []any{1.0, 2.0}}
	get := func(n string) (any, bool) { v, ok := vars[n]; return v, ok }
	for in, want := range map[string]string{
		`{"i":"$N"}`:             `{"i":4}`,
		`{"i":$N}`:               `{"i":4}`,
		`{"p":"$P"}`:             `{"p":"objects\\hog"}`,
		`{"p":"bitm:$P","l":$L}`: `{"p":"bitm:objects\\hog","l":[1,2]}`,
		`{"s":"a \"$N\" b"}`:     `{"s":"a \"4\" b"}`,
	} {
		var lack []string
		got := fill(in, get, &lack)
		if got != want || len(lack) > 0 || !json.Valid([]byte(got)) {
			t.Errorf("%s gave %s, wanted %s (%v)", in, got, want, lack)
		}
	}
	var lack []string
	if fill(`{"p":"$GONE"}`, get, &lack); len(lack) != 1 {
		t.Error("a name without a value is said")
	}
}

func TestWants(t *testing.T) {
	var answer any
	json.Unmarshal([]byte(`{"rows":[{"name":"Hog","at":[1,2.0004]},{"name":"Ghost","n":3}],"open":true,"words":"Saved to Mine","none":[]}`), &answer)
	for line, holds := range map[string]bool{
		`.rows.# == 2`:             true,
		`.rows[name=Ghost].n >= 3`: true,
		`.rows[name~gho].n < 3`:    false,
		`.rows[-1].name != Hog`:    true,
		`.rows[0].at ~ [1,2]`:      true,
		`.rows has Hog`:            true,
		`.rows hasnt Hog`:          false,
		`.words has "to mine"`:     true,
		`.open`:                    true,
		`.none`:                    false,
		`.gone == 1`:               false,
	} {
		l, err := parseLine("want", line)
		if err != nil {
			t.Fatal(line, err)
		}
		if why := judge(l, answer, l.Value); (why == "") != holds {
			t.Errorf("%s: %q", line, why)
		}
	}
}

func TestTheSourceIsRead(t *testing.T) {
	has, err := ickMethods("../..")
	if err != nil {
		t.Skip(err)
	}
	if m := has["doc.open"]; len(has) < 1000 || !strings.Contains(m.Params, "map?") {
		t.Fatalf("%d methods, doc.open %q", len(has), m.Params)
	}
	if bad := checkKeys(has["doc.close"], map[string]any{"doc": "map", "dscard": true}); len(bad) != 1 {
		t.Fatal(bad)
	}
}

func TestGamesAndAccountsAreHeldBack(t *testing.T) {
	ask := &Step{Kind: "c", Method: "assistant.send"}
	play := &Step{Kind: "c", Method: "playtest.run"}
	o := &Options{}
	if o.held(ask) == "" || o.held(play) == "" {
		t.Fatal("a plain run starts no game and asks nobody")
	}
	for _, here := range []string{"doc.open", "plan.generate"} {
		if why := o.held(&Step{Kind: "c", Method: here}); why != "" {
			t.Fatalf("%s is done here, and was held: %s", here, why)
		}
	}
	o = &Options{ickGame: true, outside: true}
	if o.held(ask) != "" || o.held(play) != "" {
		t.Fatal("asked for by name, they are made")
	}
}

func TestASharedNameIsReadFromTheProtocol(t *testing.T) {
	// activity.rs has a PACKAGE_BUILD of its own, which is no method.
	has, err := ickMethods("../..")
	if err != nil {
		t.Skip(err)
	}
	if _, there := has["package.build"]; !there {
		t.Fatal("package.build is not found")
	}
}

func TestAPlaceMayBeNamedByAPathWithBrackets(t *testing.T) {
	answer := map[string]any{"rows": []any{
		map[string]any{"path": "a[0].run", "value": 1.0},
		map[string]any{"path": "a[0].walk", "value": 2.0},
	}}
	got, err := look(answer, ".rows[path=a[0].walk].value")
	if err != nil || got != 2.0 {
		t.Fatal(got, err)
	}
}

func TestALevelMadeOnceMoreTakesTheFirstOnesPlace(t *testing.T) {
	if got := onceMore("map.new", `{"name":"run-ground"}`); got != `{"name":"run-ground","replace":true}` {
		t.Fatal(got)
	}
	if got := onceMore("doc.open", `{"map":"lockout"}`); got != `{"map":"lockout"}` {
		t.Fatal(got)
	}
}

func TestAPackageMadeBeforeAResetIsStillThere(t *testing.T) {
	said := errors.New(`package "run-ground" exists`)
	if !stillThere("package.new", said) || stillThere("map.new", said) || stillThere("package.new", errors.New("no room")) {
		t.Fatal("only a package that is there already is as good as made")
	}
}

func TestAPressThatDidPartOfItsWorkIsNotDoneAgain(t *testing.T) {
	for said, again := range map[string]bool{
		`step 1: the level is still being read`:                           true,
		`step 6: the level is still being read`:                           false,
		`step 1: no widget "x" drawn. On screen: Lockout | still opening`: false,
	} {
		if waits("shell.press", said) != again {
			t.Errorf("%q: want %v", said, again)
		}
	}
}

func TestWorkUnderWayIsWaitedFor(t *testing.T) {
	for said, wait := range map[string]bool{
		"the ground is still opening, 3 of 5 steps done":                                     true,
		"the Building tool is at work (Making buildings, 48 of 1500): ask again in a little": true,
		"Open a level first": false,
	} {
		if waits("ground.dig", said) != wait {
			t.Errorf("%q: want %v", said, wait)
		}
	}
}

func TestAnotherMapInThePlaceOfTheDiscIsSeen(t *testing.T) {
	for _, c := range []struct {
		answer any
		is     bool
	}{
		{map[string]any{"source": "/d/halo2.iso"}, true},
		{map[string]any{"source": "/d/../d/halo2.iso"}, true},
		{map[string]any{"source": "/out/zan-mix.map"}, false},
		{map[string]any{"source": nil}, false},
		{nil, false},
	} {
		if got := isSource(c.answer, "/d/halo2.iso"); got != c.is {
			t.Errorf("%v: %v", c.answer, got)
		}
	}
}

func TestARestartKeepsTheLevelThatWasMade(t *testing.T) {
	if !makes("map.new") || makes("doc.open") || makes("package.target") {
		t.Fatal("after a restart only the level is not made again")
	}
	level := &Step{Kind: "c", Method: "map.new", Params: `{"name":"run-ground"}`}
	r := &Run{keeps: true}
	if why := ""; !r.quietly([]*Step{level}, &why) {
		t.Fatal(why)
	}
}

func TestAQuestionLeftOpenIsSeen(t *testing.T) {
	var v any
	json.Unmarshal([]byte(`{"dialogs":[{"id":"new","open":true},{"id":"unsaved","open":true,"asks":"Save 1 change before opening another level?"}]}`), &v)
	if got := question(v); got != "Save 1 change before opening another level?" {
		t.Fatal(got)
	}
	json.Unmarshal([]byte(`{"dialogs":[{"id":"package-import","open":true,"asks":"Import Pages?"}]}`), &v)
	if got := question(v); got != "Import Pages?" {
		t.Fatal(got)
	}
	json.Unmarshal([]byte(`{"dialogs":[{"id":"new","open":true}]}`), &v)
	if got := question(v); got != "" {
		t.Fatal(got)
	}
}

func TestAPressKeepsItsOwnPicture(t *testing.T) {
	r := &Run{o: &Options{out: t.TempDir()}}
	f, ft := &File{Name: "60-x"}, &Feature{Num: 7}
	s := &Step{Kind: "c", Method: "shell.press", Params: `{"do":"click a"}`}
	if r.pictured(f, ft, s) != s {
		t.Error("a press with no pic line is as it was written")
	}
	s.After = []*Line{{Kind: "pic", Name: "found"}}
	got, err := checkJSON(r.pictured(f, ft, s).Params)
	if err != nil {
		t.Fatal(err)
	}
	if got["do"] != "click a" || got["out"] != r.pictureFile(f, ft, s.After[0]) {
		t.Errorf("not the press with its picture: %v", got)
	}
	if s.Params != `{"do":"click a"}` {
		t.Error("the step itself was changed")
	}
	s.Method = "shell.open"
	if r.pictured(f, ft, s) != s {
		t.Error("another call takes no out")
	}
}

func TestTheMadeUpMatchReadsBack(t *testing.T) {
	data := t.TempDir()
	if err := giveMatch(data); err != nil {
		t.Fatal(err)
	}
	film, err := os.ReadFile(data + "/films/made-up.h2film")
	if err != nil {
		t.Fatal(err)
	}
	// The header is longer than 255 bytes and the index is not: both kinds of
	// frame are here. Each holds its JSON as it is, behind its own header.
	size := binary.LittleEndian.Uint32(film[4:])
	head, index := film[8:8+size], film[16+size:]
	if string(film[:4]) != "HEAD" || string(film[8+size:12+size]) != "INDX" {
		t.Fatal("the chunks are not where the reader looks")
	}
	for name, frame := range map[string][]byte{"head": head, "index": index} {
		at, said := 6, int(frame[5])
		if frame[4] == 0x60 {
			at, said = 7, 256+int(binary.LittleEndian.Uint16(frame[5:]))
		}
		block := int(frame[at]) | int(frame[at+1])<<8 | int(frame[at+2])<<16
		body := frame[at+3:]
		if said != len(body) || block != len(body)<<3|1 || !json.Valid(body) {
			t.Fatalf("%s: %d bytes said, %d there", name, said, len(body))
		}
	}
	f, err := os.Open(data + "/screenshots/made-up.png")
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	if _, err := png.Decode(f); err != nil {
		t.Fatal(err)
	}
	b, _ := os.ReadFile(data + "/screenshots/made-up.png")
	if !strings.Contains(string(b), "h2:map\x00coagulation") || !strings.Contains(string(b), "h2:camera\x00"+pictureFrom) {
		t.Fatal("the picture does not say where it was taken")
	}
}
