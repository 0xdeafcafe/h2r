package steamos

import (
	"fmt"
	"strings"
)

// Usage is the help text of `h2steamos run`.
const Usage = `usage: h2steamos run --package PACKAGE --disc DISC --devkit-utils DEVKIT_UTILS
                    [--device DEVICE] [--no-launch] [--env KEY=VALUE] ...

Copy the SteamOS package and the disc to a Steam Machine and launch it.

Uses the SteamOS devkit service that Developer Mode enables, as Valve's
devkit client does: the same pairing key (~/.config/steamos-devkit/devkit_rsa),
the devkit-utils scripts on the device, and a Steam shortcut launched in the
Steam Linux Runtime 4 container. Run through ` + "`buck2 run //ship/platform/steamos:run`" + `.

options:
  --package PACKAGE          the built SteamOS package directory
  --disc DISC                the Halo 2 disc image
  --devkit-utils DIR         Valve's devkit-utils directory
  --device DEVICE            host name or address; discovered over mDNS when empty
  --no-launch                copy and register without launching
  --env KEY=VALUE            environment for the game (repeatable)

Every other argument goes to ` + "`h2 play`" + `.
`

// UsageError is a bad command line; the command exits 2.
type UsageError string

func (e UsageError) Error() string { return string(e) }

// ErrHelp is returned for -h and --help.
var ErrHelp = fmt.Errorf("help requested")

// ParseRun reads the flags of `h2steamos run`. Every argument it does not
// take goes to `h2 play`, except a bare "--".
func ParseRun(args []string) (Options, error) {
	var o Options
	value := func(i *int, name, inline string, hasInline bool) (string, error) {
		if hasInline {
			return inline, nil
		}
		*i++
		if *i >= len(args) {
			return "", UsageError(fmt.Sprintf("argument %s: expected one argument", name))
		}
		return args[*i], nil
	}
	seen := map[string]bool{}
	for i := 0; i < len(args); i++ {
		name, inline, hasInline := strings.Cut(args[i], "=")
		switch name {
		case "-h", "--help":
			return o, ErrHelp
		case "--no-launch":
			if hasInline {
				return o, UsageError("argument --no-launch: ignored explicit argument '" + inline + "'")
			}
			o.NoLaunch = true
		case "--package", "--disc", "--devkit-utils", "--device":
			v, err := value(&i, name, inline, hasInline)
			if err != nil {
				return o, err
			}
			seen[name] = true
			switch name {
			case "--package":
				o.Package = v
			case "--disc":
				o.Disc = v
			case "--devkit-utils":
				o.DevkitUtils = v
			default:
				o.Device = v
			}
		case "--env":
			v, err := value(&i, name, inline, hasInline)
			if err != nil {
				return o, err
			}
			key, setting, ok := strings.Cut(v, "=")
			if key == "" || !ok {
				return o, UsageError(fmt.Sprintf("argument --env: expected KEY=VALUE, got %s", pyRepr(v)))
			}
			o.Env = append(o.Env, [2]string{key, setting})
		default:
			if args[i] != "--" {
				o.GameArgs = append(o.GameArgs, args[i])
			}
		}
	}
	var missing []string
	for _, name := range []string{"--package", "--disc", "--devkit-utils"} {
		if !seen[name] {
			missing = append(missing, name)
		}
	}
	if len(missing) > 0 {
		return o, UsageError("the following arguments are required: " + strings.Join(missing, ", "))
	}
	return o, nil
}

func pyRepr(s string) string {
	if strings.Contains(s, "'") && !strings.Contains(s, `"`) {
		return `"` + s + `"`
	}
	return "'" + strings.ReplaceAll(s, "'", `\'`) + "'"
}
