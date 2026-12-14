// Command host-capacity renders the Worker config with each container
// application's lease-derived limit (docs/live/live-worker/live-worker-deploy.md).
//
//	go -C crates/live/live-worker/host-capacity run . --config ../wrangler.toml [--no-hosts] [--host-image REF] [--deploy-file]
//
// Without --deploy-file it prints the effective config as JSON. With it, it
// writes a temporary sibling of wrangler.toml (Wrangler resolves image, main
// and asset paths relative to the config file) and prints its path.
package main

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

var classSlots = map[string]int64{"HostRoom": 5, "LargeHostRoom": 10}

// pyError is an error formatted as the Python tool's exception text.
type pyError struct{ msg string }

func (e *pyError) Error() string { return e.msg }

func keyError(key string) error { return &pyError{"'" + key + "'"} }

func pyInt(v any) (int64, error) {
	switch v := v.(type) {
	case int64:
		return v, nil
	case string:
		n, err := strconv.ParseInt(strings.TrimSpace(v), 10, 64)
		if err != nil {
			return 0, &pyError{fmt.Sprintf("invalid literal for int() with base 10: '%s'", v)}
		}
		return n, nil
	}
	return 0, &pyError{fmt.Sprintf("int() argument must be a string or a number, not '%T'", v)}
}

func str(v any) string {
	switch v := v.(type) {
	case string:
		return v
	case int64:
		return strconv.FormatInt(v, 10)
	}
	return fmt.Sprint(v)
}

func applyCapacity(section *Obj, disabled bool, image string) error {
	rawVars, ok := section.Get("vars")
	if !ok {
		return keyError("vars")
	}
	settings, ok := rawVars.(*Obj)
	if !ok {
		return &pyError{"vars is not a table"}
	}
	var cap int64
	if !disabled {
		raw, ok := settings.Get("LIVE_MAX_HOSTS")
		if !ok {
			raw = "4"
		}
		var err error
		if cap, err = pyInt(raw); err != nil {
			return err
		}
	}
	if !(0 <= cap && cap <= 4 || cap == 16 || cap == 64 || cap == 256 || cap == 1024) {
		return errors.New("LIVE_MAX_HOSTS must be 0–4, 16, 64, 256 or 1024")
	}
	settings.Set("LIVE_MAX_HOSTS", strconv.FormatInt(cap, 10))
	if cap == 0 {
		section.Delete("containers")
		return nil
	}

	regionCount := int64(1)
	regionsRaw := "{}"
	if v, ok := settings.Get("LIVE_HOST_REGIONS"); ok {
		regionsRaw = str(v)
	}
	var regions map[string]json.RawMessage
	if err := json.Unmarshal([]byte(regionsRaw), &regions); err != nil {
		var generic any
		if json.Unmarshal([]byte(regionsRaw), &generic) == nil {
			return errors.New("LIVE_HOST_REGIONS must be a JSON object")
		}
		return err
	}
	// An unconfigured region table uses a single regional pool.
	if n := int64(len(regions)); n > 1 {
		regionCount = n
	}
	pack := "auto"
	if v, ok := settings.Get("LIVE_HOST_PACK_MATCHES"); ok {
		pack = str(v)
	}
	pack = strings.TrimSpace(pack)
	rawContainers, ok := section.Get("containers")
	if !ok {
		return keyError("containers")
	}
	apps, _ := rawContainers.([]any)
	for _, raw := range apps {
		app, ok := raw.(*Obj)
		if !ok {
			return &pyError{"containers entry is not a table"}
		}
		if image != "" {
			// A pushed registry image in place of the Dockerfile: no build.
			app.Set("image", image)
		}
		rawClass, ok := app.Get("class_name")
		if !ok {
			return keyError("class_name")
		}
		maximum, ok := classSlots[str(rawClass)]
		if !ok {
			return keyError(str(rawClass))
		}
		slots := maximum
		if pack != "auto" {
			n, err := pyInt(pack)
			if err != nil {
				return err
			}
			slots = min(max(1, n), maximum)
		}
		// ceil(1.1 * cap / slots), using integers even at exact multiples.
		app.Set("max_instances", (11*cap+10*slots-1)/(10*slots)+regionCount)
	}
	return nil
}

func render(path string, disabled bool, image string) (*Obj, error) {
	config, err := parseOrdered(path)
	if err != nil {
		return nil, err
	}
	sections := []*Obj{config}
	if env, ok := config.Get("env"); ok {
		if envs, ok := env.(*Obj); ok {
			for _, k := range envs.keys {
				if s, ok := envs.vals[k].(*Obj); ok {
					sections = append(sections, s)
				}
			}
		}
	}
	for _, s := range sections {
		if err := applyCapacity(s, disabled, image); err != nil {
			return nil, err
		}
	}
	return config, nil
}

func main() {
	configPath := flag.String("config", "wrangler.toml", "the Worker config to read")
	noHosts := flag.Bool("no-hosts", false, "omit the container applications and set the lease cap to zero")
	image := flag.String("host-image", "", "run this registry image in every container application")
	deployFile := flag.Bool("deploy-file", false, "write a temporary sibling of wrangler.toml and print its path")
	flag.Parse()
	if abs, err := filepath.Abs(*configPath); err == nil {
		*configPath = abs
	}

	config, err := render(*configPath, *noHosts, *image)
	if err != nil {
		fmt.Fprintf(os.Stderr, "host capacity in %s: %v\n", filepath.Base(*configPath), err)
		os.Exit(1)
	}
	var out strings.Builder
	if *deployFile {
		writeJSON(&out, config, -1, 0)
		file, err := os.CreateTemp(filepath.Dir(*configPath), ".wrangler-hosts-*.json")
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		if _, err := file.WriteString(out.String()); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		file.Close()
		fmt.Println(file.Name())
		return
	}
	writeJSON(&out, config, 2, 0)
	fmt.Println(out.String())
}
