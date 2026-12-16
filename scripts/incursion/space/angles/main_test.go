package main

import (
	"bytes"
	"fmt"
	"math"
	"reflect"
	"strings"
	"testing"
)

func TestOrientationAndOpposingRays(t *testing.T) {
	var p sample
	for i := range p.rays {
		p.rays[i] = float64(i) + .25
	}
	for shift := range p.rays {
		for _, d := range []int{-1, 1} {
			var q sample
			for i := range q.rays {
				q.rays[i] = p.rays[(shift+d*i+16)%16]
			}
			if signature(q) != signature(p) || observe("a", q).full != observe("b", p).full {
				t.Fatalf("orientation %d %d", shift, d)
			}
		}
	}
	var through, corner sample
	through.rays[0], through.rays[8] = 16, 16
	corner.rays[0], corner.rays[1] = 16, 16
	if observe("", through).full == observe("", corner).full {
		t.Fatal("lost opposing axis")
	}
	if signature(through) == signature(corner) {
		t.Fatal("incorrectly merged corner")
	}
	a := observe("", p)
	p.ceiling = math.Inf(1)
	b := observe("", p)
	if a.full != b.full || a.pair != b.pair || a.hit != 1 || b.hit != 0 {
		t.Fatal("leaked ceiling")
	}
}

func group(level string, bsp int, delta float64, ceiling string) string {
	var b strings.Builder
	for i := 0; i < 8; i++ {
		fmt.Fprintf(&b, "{\"map\":%q,\"id\":1,\"bsp\":%d,\"angle\":%d,\"left\":%g,\"right\":null,\"ceiling\":%s}\n", level, bsp, i, float64(i)+delta, ceiling)
	}
	return b.String()
}

func TestDedupThresholdAndGrouping(t *testing.T) {
	a := group("A", 1, 1, "16")
	b := group("A", 2, 1, "16.01")
	c := group("B", 1, 1.1, "null")
	d := group("B", 2, 1.15, "null")
	rows, counts, err := parse([]byte(d + c + b + a))
	if err != nil || len(rows) != 3 || counts["a"] != 2 || counts["b"] != 2 {
		t.Fatal(rows, counts, err)
	}
	if rows[0].hit != 1 || rows[1].hit != 0 || rows[2].level != "b" || rows[2].pair[1] != 1 {
		t.Fatal(rows)
	}
	rows2, _, _ := parse([]byte(a + b + c + d))
	if !reflect.DeepEqual(rows, rows2) {
		t.Fatal("row order dependence")
	}
	if _, err := profile([]byte(a + b + c)); err == nil {
		t.Fatal("no map left to hold out")
	}
}

func TestInvalid(t *testing.T) {
	a := group("a", 1, 2, "16")
	for _, bad := range []string{a + a, strings.Split(a, "\n")[0], strings.Replace(a, "\"angle\":1", "\"angle\":8", 1), strings.Replace(a, "\"ceiling\":16", "\"ceiling\":17", 1), strings.Replace(a, "\"left\":2", "\"left\":-1", 1), strings.Replace(a, "\"right\":null,", "", 1)} {
		if _, _, err := parse([]byte(bad)); err == nil {
			t.Fatal("accepted invalid region")
		}
	}
}

func TestLeaveMapOutAndReplay(t *testing.T) {
	data := []byte(group("a", 1, 1, "3") + group("a", 2, 2, "4") + group("b", 1, 3, "null") + group("c", 1, 4, "5"))
	rows, _, err := parse(data)
	if err != nil {
		t.Fatal(err)
	}
	v := evaluate(rows, []string{"a", "b", "c"})
	folds := v["folds"].(dict)
	if folds["c"].(dict)["train_prior"] != .5 {
		t.Fatal("pooled by rows instead of maps")
	}
	for _, metric := range []string{"brier", "two_ray_brier", "pooled_brier"} {
		total := 0.
		for _, k := range []string{"a", "b", "c"} {
			total += folds[k].(dict)[metric].(float64)
		}
		if total/3 != v[metric].(float64) {
			t.Fatal(metric)
		}
	}
	for _, pair := range []bool{false, true} {
		m, base := fit(rows, "c", pair)
		modified := append([]point(nil), rows...)
		modified[len(rows)-1] = point{level: "c"}
		n, base2 := fit(modified, "c", pair)
		if !reflect.DeepEqual(m, n) || base != base2 {
			t.Fatal("held out sample leaked into fit")
		}
	}
	a, err := profile(data)
	if err != nil {
		t.Fatal(err)
	}
	b, err := profile(data)
	if err != nil || !bytes.Equal(a, b) {
		t.Fatal("not deterministic", err)
	}
}
