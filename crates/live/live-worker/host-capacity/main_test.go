package main

import (
	"fmt"
	"strings"
	"testing"
)

const wrangler = "../wrangler.toml"

func sizes(t *testing.T, cap any, settings map[string]string) ([]int64, error) {
	t.Helper()
	vars := newObj()
	vars.Set("LIVE_MAX_HOSTS", fmt.Sprint(cap))
	for k, v := range settings {
		vars.Set(k, v)
	}
	section := newObj()
	section.Set("vars", vars)
	var apps []any
	for _, name := range []string{"HostRoom", "LargeHostRoom"} {
		app := newObj()
		app.Set("class_name", name)
		apps = append(apps, app)
	}
	section.Set("containers", apps)
	if err := applyCapacity(section, false, ""); err != nil {
		return nil, err
	}
	var out []int64
	if c, ok := section.Get("containers"); ok {
		for _, a := range c.([]any) {
			v, _ := a.(*Obj).Get("max_instances")
			out = append(out, v.(int64))
		}
	}
	return out, nil
}

func equal(a, b []int64) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestEachStepForASingleRegion(t *testing.T) {
	for cap, want := range map[int][]int64{0: nil, 4: {2, 2}, 16: {5, 3}, 64: {16, 9}, 256: {58, 30}, 1024: {227, 114}} {
		got, err := sizes(t, cap, nil)
		if err != nil || !equal(got, want) {
			t.Errorf("cap %d: got %v, %v; want %v", cap, got, err, want)
		}
	}
}

func TestConfiguredRegionsAndSlotsOfEachClass(t *testing.T) {
	cases := []struct {
		cap      int
		settings map[string]string
		want     []int64
	}{
		{16, map[string]string{"LIVE_HOST_REGIONS": `{"weur":null,"enam":null}`, "LIVE_HOST_PACK_MATCHES": "4"}, []int64{7, 7}},
		{64, map[string]string{"LIVE_HOST_PACK_MATCHES": "8"}, []int64{16, 10}},
		{16, map[string]string{"LIVE_HOST_PACK_MATCHES": "1"}, []int64{19, 19}},
	}
	for _, c := range cases {
		got, err := sizes(t, c.cap, c.settings)
		if err != nil || !equal(got, c.want) {
			t.Errorf("%+v: got %v, %v; want %v", c, got, err, c.want)
		}
	}
	for _, invalid := range []any{5, 65, 1025, -1, "bad"} {
		if _, err := sizes(t, invalid, nil); err == nil {
			t.Errorf("%v: want an error", invalid)
		}
	}
}

func sectionsOf(config *Obj) map[string]*Obj {
	out := map[string]*Obj{"local": config}
	env, _ := config.Get("env")
	for _, k := range env.(*Obj).keys {
		out[k] = env.(*Obj).vals[k].(*Obj)
	}
	return out
}

func TestAllEnvironmentsAndNoHosts(t *testing.T) {
	for _, disabled := range []bool{false, true} {
		config, err := render(wrangler, disabled, "")
		if err != nil {
			t.Fatal(err)
		}
		for name, section := range sectionsOf(config) {
			vars, _ := section.Get("vars")
			cap, _ := vars.(*Obj).Get("LIVE_MAX_HOSTS")
			containers, has := section.Get("containers")
			if disabled {
				if cap != "0" || has {
					t.Errorf("%s: cap %v, containers %v", name, cap, has)
				}
			} else {
				if cap != "4" {
					t.Errorf("%s: cap %v", name, cap)
				}
				for _, a := range containers.([]any) {
					if v, _ := a.(*Obj).Get("max_instances"); v != int64(2) {
						t.Errorf("%s: max_instances %v", name, v)
					}
				}
			}
			for _, key := range []string{"r2_buckets", "durable_objects"} {
				if _, ok := section.Get(key); !ok {
					t.Errorf("%s: missing %s", name, key)
				}
			}
		}
	}
}

func TestARegistryImageReplacesTheDockerfileEverywhere(t *testing.T) {
	image := "registry.cloudflare.com/account/h2-live-host:0123456789abcdef"
	config, err := render(wrangler, false, image)
	if err != nil {
		t.Fatal(err)
	}
	for name, section := range sectionsOf(config) {
		containers, _ := section.Get("containers")
		for _, a := range containers.([]any) {
			if v, _ := a.(*Obj).Get("image"); v != image {
				t.Errorf("%s: image %v", name, v)
			}
		}
	}
	disabled, err := render(wrangler, true, image)
	if err != nil {
		t.Fatal(err)
	}
	var b strings.Builder
	writeJSON(&b, disabled, 2, 0)
	if strings.Contains(b.String(), image) {
		t.Error("the image appears with hosts disabled")
	}
}
