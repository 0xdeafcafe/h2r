package main

import (
	"bytes"
	"strings"
	"testing"
)

const notes = `{"id":"book-001","source":"a","text":"Lake bridge, vertical shaft","faction":"forerunner"}
{"id":"h2-001","source":"b","text":"Interior framing a doorway","faction":"covenant"}
{"id":"h3-001","source":"c","text":"walking route"}
`

func TestMentionFeatures(t *testing.T) {
	for _, c := range contexts {
		for _, m := range motifs {
			for _, w := range strings.Fields(c.Terms) {
				if matches(map[string]bool{w: true}, m.Terms) == 1 {
					t.Fatalf("%s leaked", w)
				}
			}
		}
	}
	records, inv, err := extract([]byte(notes + `{"id":"bible-x","source":"d","text":"lake"}
{"id":"h3-002","source":"a","text":"bay"}
{"id":"book-002","source":"e","text":"WALKING! Route"}
`))
	if err != nil || inv.Secondary != 1 || inv.Repeated != 2 || inv.Used != 3 {
		t.Fatal(err, inv)
	}
	if records[0].y != (output{1, 0, 1, 0, 0}) || records[0].x[len(factions)+1] != 1 || records[2].x[3] != 1 {
		t.Fatal(records)
	}
}
func TestHeldFamily(t *testing.T) {
	rows, _, err := extract([]byte(notes))
	if err != nil {
		t.Fatal(err)
	}
	folds, score, err := evaluate(rows)
	if err != nil || score.Rows != 3 || len(folds) != 3 {
		t.Fatal(err, score)
	}
	if folds[0].Prior != (output{0, .5, 0, .5, .5}) || folds[0].Train.Rows != 2 || folds[0].Test.Rows != 1 {
		t.Fatal(folds[0])
	}
	if _, _, err := evaluate(rows[:2]); err == nil {
		t.Fatal("missing family accepted")
	}
	a, err := study([]byte(notes))
	if err != nil {
		t.Fatal(err)
	}
	b, err := study([]byte(notes))
	if err != nil || !bytes.Equal(a, b) {
		t.Fatal("unstable fit", err)
	}
}
