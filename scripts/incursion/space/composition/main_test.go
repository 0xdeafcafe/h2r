package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"strings"
	"testing"
)

var legacy = cohort{game: "halo2"}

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
		if _, _, _, err := legacy.parse([]byte(bad)); err == nil {
			t.Fatalf("accepted invalid records %s", bad)
		}
	}
	rows, n, _, err := legacy.parse([]byte(good + strings.ReplaceAll(good, "\"bsp\":0", "\"bsp\":2")))
	if err != nil || n != 2 || len(rows) != 4 {
		t.Fatal(n, rows, err)
	}
}

func TestCausalInputsInBothDirections(t *testing.T) {
	rows, _, _, err := legacy.parse([]byte(stations("m", 1, 2, 3)))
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
	if _, err := legacy.profile([]byte(a+b), false); err == nil {
		t.Fatal("split Delta across training and validation")
	}
	c := stations("m", 4, 4, 4, 4)
	rows, _, _, err := legacy.parse([]byte(a + b + c))
	if err != nil {
		t.Fatal(err)
	}
	f := legacy.train(rows, legacy.group("05b_deltatowers"), false)
	if f.pooled != (probs{0, 1, 0}) || f.area[0] != f.pooled {
		t.Fatal(f)
	}
	for i := range rows {
		if rows[i].level != "m" {
			rows[i].target = opening
			rows[i].x = input{2, 3, 4, 5, 6}
		}
	}
	if legacy.train(rows, legacy.group("05a_deltaapproach"), false) != f {
		t.Fatal("Delta rows affected training")
	}
	report, err := legacy.profile([]byte(a+b+c), false)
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
	rows, _, _, err := legacy.parse([]byte(data))
	if err != nil {
		t.Fatal(err)
	}
	f := legacy.train(rows, "", false)
	if f.pooled != (probs{.25, .5, .25}) || f.area[0] != (probs{.5, 0, .5}) || f.area[3] != (probs{0, 1, 0}) {
		t.Fatal(f)
	}
	if brier(probs{1, 0, 0}, compression) != 2 {
		t.Fatal("Brier must sum all three classes")
	}
	var a, b bytes.Buffer
	for _, out := range []*bytes.Buffer{&a, &b} {
		if err := legacy.run(strings.NewReader(data), out, false); err != nil {
			t.Fatal(err)
		}
	}
	if !bytes.Equal(a.Bytes(), b.Bytes()) {
		t.Fatal("unstable profile")
	}
}

func TestZeroFootprintNeverBridgesMissingData(t *testing.T) {
	if _, _, _, err := legacy.parse([]byte(stations("m", 1, 2, 0, 4, 5, 6))); err == nil {
		t.Fatal("accepted undefined area ratio")
	}
}

func TestTutorialSharesSpaceStationFold(t *testing.T) {
	a := stations("01a_tutorial", 1, 2, 4)
	b := stations("01b_spacestation", 4, 4, 4)
	if _, err := legacy.profile([]byte(a+b), false); err == nil {
		t.Fatal("split shared space station")
	}
}

func TestTrainingOnlyLogPrior(t *testing.T) {
	rows, _, _, err := legacy.parse([]byte(stations("m", 4, 4, 4, 4) + stations("held", 1, 4, 16)))
	if err != nil {
		t.Fatal(err)
	}
	f := legacy.train(rows, "held", false)
	plain := legacy.train(rows, "held", true)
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
	if _, err := legacy.profile([]byte(a+b), false); err == nil {
		t.Fatal("split High Charity location")
	}
}

func TestPairReplay(t *testing.T) {
	data := stations("a", 1, 2, 4) + stations("b", 16, 16, 16, 16)
	pair := strings.Split(stations("m", 4, 5, 6), "\n")
	rows, _, _, err := legacy.parse([]byte(stations("m", 4, 5, 6)))
	if err != nil {
		t.Fatal(err)
	}
	for _, plain := range []bool{false, true} {
		report, err := legacy.profile([]byte(data), plain)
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
			if err := legacy.predict(model, strings.NewReader(pair[first]+"\n"+pair[1]), &out); err != nil {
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
			if err := legacy.predict(model, strings.NewReader(bad), &bytes.Buffer{}); err == nil {
				t.Fatal("accepted", bad)
			}
		}
		for _, bad := range []string{strings.Replace(string(model), "halo2", "halo3", 1), strings.Replace(string(model), `"Hidden":[[`, `"Hidden":[[0,`, 1), strings.Replace(string(model), `"Readout":[[`, `"Readout":[[null,`, 1), strings.Replace(string(model), "opening", "unknown", 1)} {
			if _, _, err := legacy.load([]byte(bad), nativeSource); err == nil {
				t.Fatal("accepted incompatible weights")
			}
		}
	}
}

func TestCohortIsolation(t *testing.T) {
	source := stations("a", 1, 2, 4) + stations("b", 4, 4, 4, 4)
	for _, game := range []string{"halo1", "halo2", "halo3"} {
		for _, mode := range []string{"sp", "mp"} {
			q := cohort{game, mode}
			rows := strings.ReplaceAll(source, `"halo2"`, fmt.Sprintf(`%q,"mode":%q`, game, mode))
			report, err := q.profile([]byte(rows), false)
			if err != nil {
				t.Fatal(err)
			}
			if report["mode"] != mode || report["game"] != game || report["validation"].(dict)["decisions"] == nil {
				t.Fatal(report)
			}
			model, _ := json.Marshal(report)
			pair := strings.Join(strings.Split(rows, "\n")[:2], "\n")
			var buf bytes.Buffer
			if err := q.predict(model, strings.NewReader(pair), &buf); err != nil {
				t.Fatal(err)
			}
			wrong := cohort{game, "sp"}
			if mode == "sp" {
				wrong.mode = "mp"
			}
			if _, _, err := wrong.load(model, nativeSource); err == nil {
				t.Fatal("cross-mode prediction")
			}
			if _, _, _, err := legacy.parse([]byte(rows)); err == nil {
				t.Fatal("tagged data accepted in legacy mode")
			}
			for _, bad := range []string{source, strings.Replace(rows, `"mode":"`+mode+`"`, `"mode":"`+wrong.mode+`"`, 1), strings.Replace(rows, game, "halo4", 1)} {
				if _, _, _, err := q.parse([]byte(bad)); err == nil {
					t.Fatal("cross-cohort input", q, bad)
				}
			}
		}
	}
	if r, err := legacy.profile([]byte(source), false); err != nil || r["mode"] != nil || r["validation"].(dict)["decisions"] != nil {
		t.Fatal(err, r)
	}
}

func TestCampaignGroupsByTitle(t *testing.T) {
	for _, q := range []cohort{{"halo1", "sp"}, {"halo3", "sp"}, {"halo2", "mp"}, {"halo2", "sp"}} {
		for _, pair := range [][2]string{{"06a_sentinelwalls", "06b_floodzone"}, {"05a_deltaapproach", "05b_deltatowers"}} {
			if (q.group(pair[0]) == q.group(pair[1])) != (q.game == "halo2" && q.mode == "sp") {
				t.Fatal(q, pair)
			}
		}
	}
}

func TestDecisionMetrics(t *testing.T) {
	var d, summary decisions
	d.observe(probs{.3, .6, .1}, probs{.1, .8, .1}, probs{.1, .7, .2}, opening)
	d.observe(probs{.1, .8, .1}, probs{.1, .8, .1}, probs{.1, .7, .2}, steady)
	summary.addMap(d, 2)
	summary.addMap(d, 2)
	if summary[0][0].Precision[steady] != .5 || summary[0][0].Recall[opening] != 0 || summary[1][0].MacroF1 != 2./3 || summary[1][1].F1[opening] != 0 || summary[1][0].Counts[opening][opening] != 2 {
		t.Fatal(summary)
	}
	if choose(probs{.9, .05, .05}, probs{0, .4, .6}, true) != steady {
		t.Fatal("absent class won")
	}
}

func TestSourceIsolation(t *testing.T) {
	q := cohort{"halo2", "mp"}
	rows := stations("a", 1, 2, 4) + stations("b", 4, 4, 4)
	native := strings.ReplaceAll(rows, `"halo2"`, `"halo2","mode":"mp"`)
	tag := func(s, src string) string { return strings.ReplaceAll(s, `"mode":"mp"`, `"mode":"mp","source":`+src) }
	tagged := tag(native, `"nav.pathfinding"`)
	bots := tag(native, `"nav.bots"`)
	for _, bad := range []string{
		strings.Replace(bots, `"source":"nav.bots",`, "", 1),
		strings.Replace(tagged, nativeSource, botSource, 1),
		tag(native, "null"), tag(native, `""`), tag(native, `"other"`),
	} {
		if _, err := q.profile([]byte(bad), false); err == nil {
			t.Fatal("mixed or invalid source accepted", bad)
		}
	}
	if _, err := legacy.profile([]byte(strings.ReplaceAll(bots, `"mode":"mp",`, "")), false); err == nil {
		t.Fatal("bot paths treated as legacy native stations")
	}
	pair := func(rows string) string { return strings.Join(strings.Split(rows, "\n")[:2], "\n") }
	for _, input := range []string{native, tagged, bots} {
		expected := nativeSource
		if input == bots {
			expected = botSource
		}
		doc, err := q.profile([]byte(input), false)
		if err != nil || doc["source"] != expected {
			t.Fatal(err, doc)
		}
		model, _ := json.Marshal(doc)
		for _, sample := range []string{native, tagged, bots} {
			var out bytes.Buffer
			err := q.predict(model, strings.NewReader(pair(sample)), &out)
			if (sample == bots) != (input == bots) {
				if err == nil {
					t.Fatal("mismatched model and stations accepted")
				}
				continue
			}
			var receipt struct{ Source string }
			if err != nil || json.Unmarshal(out.Bytes(), &receipt) != nil || receipt.Source != expected {
				t.Fatal(err, out.String())
			}
		}
	}
}

func TestCampaignAliasHoldouts(t *testing.T) {
	for _, tc := range [][3]string{
		{"halo1", "a10", "d40"}, {"halo1", "a50", "d20"}, {"halo1", "b40", "c40"},
		{"halo2", "01a_tutorial", "01b_spacestation"}, {"halo2", "05a_deltaapproach", "05b_deltatowers"},
		{"halo2", "06a_sentinelwalls", "06b_floodzone"}, {"halo2", "07a_highcharity", "07b_forerunnership"},
		{"halo2", "03a_oldmombasa", "03b_newmombasa"}, {"halo2", "04a_gasgiant", "04b_floodlab"},
		{"halo2", "00a_introduction", "07a_highcharity"}, {"halo2", "08a_deltacliffs", "08b_deltacontrol"},
		{"halo3", "040_voi", "050_floodvoi"}, {"halo3", "050_floodvoi", "110_hc"},
		{"halo3", "040_voi", "110_hc"},
	} {
		game, a, b := tc[0], tc[1], tc[2]
		sp, mp := cohort{game, "sp"}, cohort{game, "mp"}
		for _, prefix := range []string{"", game + "_", "game/" + game + "/sp/", "game/" + game + "/sp/" + game + "_"} {
			if sp.group(a) != sp.group(prefix+b) || sp.group(prefix+a) != sp.group(b) || mp.group(a) == mp.group(prefix+b) {
				t.Fatal(tc, prefix)
			}
		}
		rows := strings.ReplaceAll(stations(a, 1, 2, 4)+stations(game+"_"+b, 4, 4, 4), `"halo2"`, fmt.Sprintf(`%q,"mode":"sp"`, game))
		if _, err := sp.profile([]byte(rows), false); err == nil || !strings.Contains(err.Error(), "independent map groups") {
			t.Fatal(tc, err)
		}
	}
	if legacy.group("06a_sentinelwalls") == legacy.group("06b_floodzone") || legacy.group("halo2_05a_deltaapproach") == legacy.group("05b_deltatowers") {
		t.Fatal("legacy holdouts changed")
	}
	for _, name := range []string{"00a_introduction", "03a_oldmombasa", "04a_gasgiant", "08a_deltacliffs"} {
		if legacy.group(name) != name {
			t.Fatal("legacy holdout merged", name)
		}
	}
}
