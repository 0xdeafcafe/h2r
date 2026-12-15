package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"strings"
	"testing"
)

func stations(level string, areas ...float64) string {
	var buf strings.Builder
	for i, a := range areas {
		fmt.Fprintf(&buf, "{\"game\":\"halo2\",\"map\":%q,\"bsp\":0,\"run\":\"r\",\"step\":%d,\"area\":%g,\"degree\":%d,\"rise\":%g}\n", level, i, a, i+1, float64(i)*.25)
	}
	return buf.String()
}

func TestExplicitGameAndContiguousRuns(t *testing.T) {
	good := stations("m", 1, 2, 3)
	for _, bad := range []string{
		good + good, stations("m", 1, 2),
		strings.Replace(good, "\"halo2\"", "\"halo1\"", 1),
		strings.Replace(good, "\"halo2\"", "\"halo3\"", 1),
		strings.Replace(good, "\"game\":\"halo2\",", "", 1),
		strings.Replace(good, "\"step\":1", "\"step\":3", 1),
		strings.Replace(good, "\"bsp\":0", "\"bsp\":2", 1),
		strings.Replace(good, "\"area\":1", "\"area\":-1", 1),
		strings.Replace(good, "\"rise\":0", "\"rise\":null", 1),
	} {
		if _, _, err := parse([]byte(bad)); err == nil {
			t.Fatalf("accepted invalid records %s", bad)
		}
	}
	rows, n, err := parse([]byte(good + strings.ReplaceAll(good, "\"bsp\":0", "\"bsp\":2")))
	if err != nil || n != 2 || len(rows) != 4 {
		t.Fatal(n, rows, err)
	}
}

func TestCausalInputsInBothDirections(t *testing.T) {
	rows, _, err := parse([]byte(stations("m", 1, 2, 3)))
	if err != nil || len(rows) != 2 {
		t.Fatal(rows, err)
	}
	a, b := rows[0], rows[1]
	if a.target != opening || b.target != compression || a.x[4] != math.Tanh(.25) || b.x[4] != math.Tanh(-.5) {
		t.Fatal(a, b)
	}
	if a.x[1] != -.75 || b.x[1] != -.25 || a.x[3] != -.5 || b.x[3] != -.5 {
		t.Fatal(a, b)
	}
	for _, reverse := range []bool{false, true} {
		prior, cur := station{area: 4, degree: 3, rise: .2}, station{area: 8, degree: 4, rise: 1}
		up := observe("m", prior, cur, station{area: 14, rise: 1, degree: 8}, reverse)
		down := observe("other", prior, cur, station{area: 1, rise: -1, degree: 1}, reverse)
		if up.x != down.x || up.bin != down.bin || up.target != opening || down.target != compression {
			t.Fatal(up, down)
		}
	}
	for _, ratio := range []float64{threshold, 1 / threshold, 1} {
		if observe("m", station{area: 1}, station{area: 1}, station{area: ratio}, false).target != steady {
			t.Fatal(ratio)
		}
	}
}

func TestWholeDeltaGroupHeldOut(t *testing.T) {
	a := stations("05a_deltaapproach", 1, 3, 6)
	b := stations("05b_deltatowers", 4, 4, 4)
	if _, err := profile([]byte(a+b), false); err == nil {
		t.Fatal("split Delta across training and validation")
	}
	c := stations("m", 4, 4, 4, 4)
	rows, _, err := parse([]byte(a + b + c))
	if err != nil {
		t.Fatal(err)
	}
	f := train(rows, group("05b_deltatowers"), false)
	if f.pooled != (probs{0, 1, 0}) || f.area[0] != f.pooled {
		t.Fatal(f)
	}
	for i := range rows {
		if rows[i].level != "m" {
			rows[i].target = opening
			rows[i].x = input{2, 3, 4, 5, 6}
		}
	}
	if train(rows, group("05a_deltaapproach"), false) != f {
		t.Fatal("Delta rows affected training")
	}
	report, err := profile([]byte(a+b+c), false)
	if err != nil {
		t.Fatal(err)
	}
	val := report["validation"].(dict)
	if val["groups"] != 2 || val["maps"] != 3 || report["game"] != "halo2" {
		t.Fatal(report)
	}
	folds := val["folds"].(dict)
	for _, metric := range []string{"brier", "area_brier", "pooled_brier"} {
		total := 0.
		for _, k := range []string{"05a_deltaapproach", "05b_deltatowers", "m"} {
			total += folds[k].(dict)[metric].(float64)
		}
		if math.Abs(total/3-val[metric].(float64)) > 1e-12 {
			t.Fatal(metric, val)
		}
	}
}

func TestMatchedFrequenciesAndReplay(t *testing.T) {
	data := stations("a", 1, 2, 4) + stations("b", 16, 16, 16, 16)
	rows, _, err := parse([]byte(data))
	if err != nil {
		t.Fatal(err)
	}
	f := train(rows, "", false)
	if f.pooled != (probs{.25, .5, .25}) || f.area[0] != (probs{.5, 0, .5}) || f.area[3] != (probs{0, 1, 0}) {
		t.Fatal(f)
	}
	if brier(probs{1, 0, 0}, compression) != 2 {
		t.Fatal("Brier must sum all three classes")
	}
	var a, b bytes.Buffer
	for _, out := range []*bytes.Buffer{&a, &b} {
		if err := run(strings.NewReader(data), out, false); err != nil {
			t.Fatal(err)
		}
	}
	if !bytes.Equal(a.Bytes(), b.Bytes()) {
		t.Fatal("unstable profile")
	}
}

func TestZeroFootprintNeverBridgesMissingData(t *testing.T) {
	if _, _, err := parse([]byte(stations("m", 1, 2, 0, 4, 5, 6))); err == nil {
		t.Fatal("accepted undefined area ratio")
	}
}

func TestTutorialSharesSpaceStationFold(t *testing.T) {
	a := stations("01a_tutorial", 1, 2, 4)
	b := stations("01b_spacestation", 4, 4, 4)
	if _, err := profile([]byte(a+b), false); err == nil {
		t.Fatal("split shared space station")
	}
}

func TestTrainingOnlyLogPrior(t *testing.T) {
	rows, _, err := parse([]byte(stations("m", 4, 4, 4, 4) + stations("held", 1, 4, 16)))
	if err != nil {
		t.Fatal(err)
	}
	f := train(rows, "held", false)
	plain := train(rows, "held", true)
	if plain.model.BaseLogits != ([len(areaCuts) + 1]probs{}) || plain.area != f.area || plain.pooled != f.pooled {
		t.Fatal("unmatched baseline")
	}
	// Strip the learned correction and recover the smoothed training distribution.
	m := net{BaseLogits: f.model.BaseLogits}
	for i := range m.BaseLogits {
		_, p := m.predict(input{}, i)
		want := probs{1. / 3, 1. / 3, 1. / 3}
		if i == 1 {
			want = probs{1. / 7, 5. / 7, 1. / 7}
		}
		for c, q := range p {
			if !(math.Abs(q-want[c]) < 1e-12) {
				t.Fatal(i, p, want)
			}
		}
	}
}

func TestHighCharityLocationFold(t *testing.T) {
	a := stations("07a_highcharity", 1, 2, 4)
	b := stations("07b_forerunnership", 4, 4, 4)
	if _, err := profile([]byte(a+b), false); err == nil {
		t.Fatal("split High Charity location")
	}
}

func TestPairReplay(t *testing.T) {
	data := stations("a", 1, 2, 4) + stations("b", 16, 16, 16, 16)
	pair := strings.Split(stations("m", 4, 5, 6), "\n")
	rows, _, err := parse([]byte(stations("m", 4, 5, 6)))
	if err != nil {
		t.Fatal(err)
	}
	for _, plain := range []bool{false, true} {
		report, err := profile([]byte(data), plain)
		if err != nil {
			t.Fatal(err)
		}
		model, err := json.Marshal(report)
		if err != nil {
			t.Fatal(err)
		}
		m := report["weights"].(net)
		for i, first := range []int{0, 2} {
			var out bytes.Buffer
			if err := predict(model, strings.NewReader(pair[first]+"\n"+pair[1]), &out); err != nil {
				t.Fatal(err)
			}
			var scored struct{ Probabilities probs }
			if err := json.Unmarshal(out.Bytes(), &scored); err != nil {
				t.Fatal(err)
			}
			_, want := m.predict(rows[i].x, rows[i].bin)
			if scored.Probabilities != want {
				t.Fatal(scored, want)
			}
		}
		for _, bad := range []string{pair[0], pair[0] + "\n" + pair[2], pair[0] + "\n" + pair[0], pair[0] + "\n" + strings.Replace(pair[1], `"run":"r"`, `"run":"s"`, 1)} {
			if err := predict(model, strings.NewReader(bad), &bytes.Buffer{}); err == nil {
				t.Fatal("accepted", bad)
			}
		}
		for _, bad := range []string{strings.Replace(string(model), "halo2", "halo3", 1), strings.Replace(string(model), `"Hidden":[[`, `"Hidden":[[0,`, 1), strings.Replace(string(model), `"Readout":[[`, `"Readout":[[null,`, 1), strings.Replace(string(model), "opening", "unknown", 1)} {
			if _, _, err := load([]byte(bad)); err == nil {
				t.Fatal("accepted incompatible weights")
			}
		}
	}
}
