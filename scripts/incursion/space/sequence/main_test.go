package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"strings"
	"testing"
)

func fixture(level string, bsp int, ceilings ...string) string {
	var lines strings.Builder
	for i, ceiling := range ceilings {
		fmt.Fprintf(&lines, `{"map":%q,"bsp":%d,"run":"same","step":%d,"id":"%d","left":%d,"right":null,"ceiling":%s,"label":"unused"}`+"\n", level, bsp, i, i, i+1, ceiling)
	}
	return lines.String()
}

func TestDirectionalWindows(t *testing.T) {
	raw := fixture("A", 0, "null", "17", "16", "2", "3", "4", "null", "null")
	change := fixture("a", 1, "2", "2", "2", "2")
	rows, n, err := parse([]byte(raw + change))
	if err != nil || n != 2 || len(rows) != 16 {
		t.Fatalf("runs=%d rows=%d err=%v", n, len(rows), err)
	}
	for i, target := range []int{1, 0, 1, 0, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 1} {
		if rows[i].target != target {
			t.Errorf("window %d got target %d, want %d", i, rows[i].target, target)
		}
	}
	if rows[0].x[1] != 1 || rows[0].x[2] != 1 || rows[0].x[6] != 0 || rows[2].x[5] != 1 || rows[2].x[6] != 1 {
		t.Fatalf("miss or inclusive horizon mishandled: %v, %v", rows[0], rows[2])
	}
	if measure(8, 3, 7) != measure(3, 8, 7) {
		t.Fatal("side order matters")
	}
}

func TestInputsExcludeFutureAndMetadata(t *testing.T) {
	a := fixture("a", 0, "3", "4", "5", "6")
	b := fixture("b", 7, "3", "4", "null", "6", "6")
	b = strings.ReplaceAll(b, "unused", "mouth")
	b = strings.ReplaceAll(b, "same", "elsewhere")
	b = strings.ReplaceAll(b, `"step":`, `"step":1`)
	b = strings.ReplaceAll(b, `"left":3`, `"left":13`)
	x, _, err := parse([]byte(a))
	if err != nil {
		t.Fatal(err)
	}
	y, _, err := parse([]byte(b))
	if err != nil {
		t.Fatal(err)
	}
	if x[0].x != y[0].x || x[0].target == y[0].target {
		t.Fatal("forward input leaked future or identifiers")
	}
}

func TestWholeMapHoldoutAndBaseline(t *testing.T) {
	trainRun := fixture("train", 0, "null", "null", "4", "4", "4", "4", "null", "null")
	heldRun := fixture("held", 0, "4", "4", "4", "4")
	a, _, err := parse([]byte(trainRun + heldRun))
	if err != nil {
		t.Fatal(err)
	}
	b, _, err := parse([]byte(trainRun + fixture("HELD", 1, "null", "null", "null", "null", "null")))
	if err != nil {
		t.Fatal(err)
	}
	m := train(a, "held")
	if m != train(b, "held") {
		t.Fatal("withheld rows affected training")
	}
	for state, p := range []float64{.5, .75} {
		if math.Abs(m.transition[state]-p) > 1e-12 {
			t.Errorf("transition %d got %v want %v", state, m.transition[state], p)
		}
	}
	if train(a, "train").transition != [2]float64{1, 1} {
		t.Fatal("unobserved state must use training prior")
	}
	v := evaluate(a, []string{"train", "held"})
	if v["folds"].(dict)["held"].(dict)["transition_brier"].(float64) != .0625 {
		t.Fatal("incorrect held-out score")
	}
}

func TestReplay(t *testing.T) {
	data := fixture("A", 0, "3", "4", "5", "6") + fixture("B", 0, "null", "3", "4", "5", "6", "null")
	var a, b bytes.Buffer
	for _, out := range []*bytes.Buffer{&a, &b} {
		if err := run(strings.NewReader(data), out); err != nil {
			t.Fatal(err)
		}
	}
	if !json.Valid(a.Bytes()) || !bytes.Equal(a.Bytes(), b.Bytes()) {
		t.Fatal("output must be deterministic JSON")
	}
}

func TestInvalidInput(t *testing.T) {
	r := fixture("A", 0, "3", "4", "5", "6")
	for _, bad := range []string{"", r + r, strings.Replace(r, `"step":2`, `"step":9`, 1), strings.Replace(r, `"left":1`, `"left":-1`, 1), strings.Replace(r, `"right":null,`, "", 1)} {
		if _, _, err := parse([]byte(bad)); err == nil {
			t.Errorf("accepted invalid survey %q", bad)
		}
	}
	if _, err := profile([]byte(r + fixture("a", 1, "3", "4", "5", "6"))); err == nil {
		t.Fatal("one map cannot validate")
	}
}
