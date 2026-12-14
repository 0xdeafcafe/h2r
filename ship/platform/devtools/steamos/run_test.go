package steamos

import (
	"reflect"
	"strings"
	"testing"
)

func TestParseRun(t *testing.T) {
	o, err := ParseRun([]string{"--package", "pkg", "--disc=halo2.iso", "--devkit-utils", "du", "--device", "deck.local",
		"--no-launch", "--env", "A=1", "--env=B=x=y", "--", "--map", "lockout", "-v"})
	if err != nil {
		t.Fatal(err)
	}
	want := Options{Package: "pkg", Disc: "halo2.iso", DevkitUtils: "du", Device: "deck.local", NoLaunch: true,
		Env: [][2]string{{"A", "1"}, {"B", "x=y"}}, GameArgs: []string{"--map", "lockout", "-v"}}
	if !reflect.DeepEqual(o, want) {
		t.Errorf("got %+v\nwant %+v", o, want)
	}
}

func TestParseRunErrors(t *testing.T) {
	for _, c := range []struct {
		args []string
		want string
	}{
		{[]string{"--package", "p"}, "the following arguments are required: --disc, --devkit-utils"},
		{[]string{"--package"}, "argument --package: expected one argument"},
		{[]string{"--package", "p", "--disc", "d", "--devkit-utils", "u", "--env", "bad"}, "argument --env: expected KEY=VALUE, got 'bad'"},
		{[]string{"--package", "p", "--disc", "d", "--devkit-utils", "u", "--env", "=v"}, "expected KEY=VALUE"},
	} {
		_, err := ParseRun(c.args)
		var usage UsageError
		if err == nil || !asUsage(err, &usage) || !strings.Contains(string(usage), c.want) {
			t.Errorf("%v: got %v, want %q", c.args, err, c.want)
		}
	}
	if _, err := ParseRun([]string{"--help"}); err != ErrHelp {
		t.Errorf("help: %v", err)
	}
}

func asUsage(err error, u *UsageError) bool {
	got, ok := err.(UsageError)
	*u = got
	return ok
}

func TestParseAvahi(t *testing.T) {
	output := "+;eth0;IPv6;deck;_steamos-devkit._tcp;local\n" +
		"=;eth0;IPv6;deck;_steamos-devkit._tcp;local;deck.local;fe80::1;32000;\n" +
		"=;eth0;IPv4;deck;_steamos-devkit._tcp;local;deck.local;192.168.1.9;32000;\n"
	name, address, ok := ParseAvahi(output)
	if !ok || name != "deck" || address != "192.168.1.9" {
		t.Errorf("got %q %q %v", name, address, ok)
	}
	if _, _, ok := ParseAvahi("+;eth0;IPv4;x\n"); ok {
		t.Error("announce line accepted")
	}
}

func TestEnvFileAndShortcut(t *testing.T) {
	if got := EnvFile([][2]string{{"H2_OPT", "2"}, {"X", "a b"}}); got != "H2_OPT=2\nX=a b\n" {
		t.Errorf("env %q", got)
	}
	got, err := ShortcutParameters("/home/deck/devkit-game/h2r", []string{"--map", "a<b"})
	if err != nil {
		t.Fatal(err)
	}
	want := `{"gameid":"h2r","directory":"/home/deck/devkit-game/h2r","argv":["./launch.sh","--map","a<b"],"env":{},` +
		`"settings":{"steam_play":"0","compat_tool":"SteamLinuxRuntime_4"},"force_appid":null,"lepton_args":null}`
	if got != want {
		t.Errorf("got  %s\nwant %s", got, want)
	}
}

func TestSSHCommandReadsNoConfig(t *testing.T) {
	got := SSHCommand("/k", "deck", "1.2.3.4")
	if got[0] != "ssh" || got[1] != "-F" || got[2] != "/dev/null" || got[len(got)-1] != "deck@1.2.3.4" {
		t.Errorf("got %v", got)
	}
}
