package main

import (
	"bytes"
	"encoding/json"
	"strconv"
	"testing"
)

func TestPlacement(t *testing.T) {
	i, j := 0, 1
	s := S{Index: 7, Bsp: 3, Surface: 11, Instance: &i}
	if s.key("level") != "level-3-instance0-11" || !sameGround(s, &s) || sameGround(s, nil) {
		t.Fatal(s)
	}
	for _, a := range []S{{Index: 7, Bsp: 3, Surface: 11}, {Index: 7, Bsp: 3, Surface: 11, Instance: &j}, {Index: 7, Bsp: 2, Surface: 11, Instance: &i}, {Index: 7, Bsp: 3, Surface: 12, Instance: &i}} {
		if sameGround(s, &a) || s.key("level") == a.key("level") {
			t.Fatal(a)
		}
	}
	a := s
	a.Index++
	if sameGround(s, &a) || s.key("level") != a.key("level") {
		t.Fatal("global index is checked during sampling only")
	}
}

func TestSelection(t *testing.T) {
	var samples []capture
	for i := 0; i < 36; i++ {
		row := J{}
		if i >= 18 {
			row["ceiling"] = 16
		} else if i == 17 {
			row["ceiling"] = 20
		}
		samples = append(samples, capture{rankID: strconv.Itoa(i), data: row, covered: i >= 18})
	}
	mp := selectAngles(samples, false)
	if len(mp) != 24 {
		t.Fatal(len(mp))
	}
	for i, c := range mp {
		if c.covered != (i%2 == 1) || i >= 2 && rank(mp[i-2].rankID) > rank(c.rankID) {
			t.Fatal(i)
		}
	}
	campaign := selectAngles(samples, true)
	if len(campaign) != 24 || campaign[0].rankID != "17" || campaign[18].rankID != "35" || campaign[19].rankID != "0" {
		t.Fatal(campaign)
	}
}

func TestRPCFixture(t *testing.T) {
	var input, requests, primary, views bytes.Buffer
	enc, dec, id = json.NewEncoder(&requests), json.NewDecoder(&input), 0
	base, angles = json.NewEncoder(&primary), json.NewEncoder(&views)
	n := 0
	answer := func(row J) {
		n++
		if err := json.NewEncoder(&input).Encode(J{"id": n, "result": row}); err != nil {
			t.Fatal(err)
		}
	}
	answer(J{"docs": []J{{"open": false, "dirty": false}}})
	answer(J{})
	surface := S{Index: 3, Bsp: 0, Surface: 6, Area: 4, Covered: 1, Plane: [4]float64{0, 0, 1, 0}, Ring: []P{{0, 0, 0}, {2, 0, 0}, {1, 1, 0}}}
	answer(J{"matching": 1, "surfaces": []S{surface}})
	answer(J{"distance": .6, "surface": surface})
	answer(J{"distance": 15.95})
	for i := 0; i < 8; i++ {
		answer(J{"distance": 2 + i})
		answer(J{"distance": nil})
	}
	answer(J{})
	options{"test", "human", "mp"}.collect(-1)
	if n != id {
		t.Fatal(n, id)
	}
	var row J
	if err := json.Unmarshal(primary.Bytes(), &row); err != nil || row["ceiling"] != 16.0 || row["id"] != "test-0-structure-6" || row["angle"] != nil {
		t.Fatal(row, err)
	}
	d := json.NewDecoder(&views)
	for i := 0; i < 8; i++ {
		if err := d.Decode(&row); err != nil || row["angle"] != float64(i) || row["left"] != float64(i+2) || row["right"] != nil {
			t.Fatal(row, err)
		}
	}
	if d.More() {
		t.Fatal("extra rows")
	}
}
