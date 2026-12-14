package steamos

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"h2recomp/ship/platform/devtools/shq"
)

const (
	gameID     = "h2r"
	devkitPort = 32000
	// Sent with the key when pairing; the devkit service rejects keys without it.
	devkitMagicPhrase = "900b919520e4cf601998a71eec318fec"
)

// Options are the flags of `h2steamos run`.
type Options struct {
	Package, Disc, DevkitUtils, Device string
	NoLaunch                           bool
	Env                                [][2]string
	// GameArgs go to `h2 play`.
	GameArgs []string
}

// DeployError is a failure that is reported as one "steamos: error:" line.
type DeployError string

func (e DeployError) Error() string { return string(e) }

func deployErr(format string, args ...any) error { return DeployError(fmt.Sprintf(format, args...)) }

func logf(format string, args ...any) {
	fmt.Fprintf(os.Stderr, "steamos: "+format+"\n", args...)
}

func keyPaths() (dir, key string) {
	home, _ := os.UserHomeDir()
	dir = filepath.Join(home, ".config/steamos-devkit")
	return dir, filepath.Join(dir, "devkit_rsa")
}

// ParseAvahi returns the IPv4 address of the first devkit service in
// `avahi-browse --parsable` output, and its name.
func ParseAvahi(output string) (name, address string, ok bool) {
	for _, line := range strings.Split(output, "\n") {
		f := strings.Split(line, ";")
		if len(f) > 7 && f[0] == "=" && f[2] == "IPv4" {
			return f[3], f[7], true
		}
	}
	return "", "", false
}

func runCapture(timeout time.Duration, name string, args ...string) (string, error) {
	cmd := exec.Command(name, args...)
	var out bytes.Buffer
	cmd.Stdout = &out
	done := make(chan error, 1)
	if err := cmd.Start(); err != nil {
		return "", err
	}
	go func() { done <- cmd.Wait() }()
	select {
	case err := <-done:
		return out.String(), err
	case <-time.After(timeout):
		cmd.Process.Kill()
		<-done
		return "", errors.New("timed out")
	}
}

// discoverDevice is the IPv4 address of the first SteamOS devkit service on the local network.
func discoverDevice() (string, error) {
	output, err := runCapture(15*time.Second, "avahi-browse", "--resolve", "--terminate", "--parsable", "_steamos-devkit._tcp")
	if err != nil {
		return "", deployErr("no device given and mDNS discovery failed (%v); set [steamos] device", err)
	}
	if name, address, ok := ParseAvahi(output); ok {
		logf("found %s at %s", name, address)
		return address, nil
	}
	return "", deployErr("no SteamOS devkit service found on the network; set [steamos] device")
}

// resolve is an address for device. Nix's glibc has no mDNS resolver, so
// .local names go through avahi.
func resolve(device string) (string, error) {
	if !strings.HasSuffix(device, ".local") {
		return device, nil
	}
	output, err := runCapture(15*time.Second, "avahi-resolve", "-4", "--name", device)
	if err != nil {
		return "", deployErr("cannot resolve %s over mDNS: %v", device, err)
	}
	fields := strings.Fields(output)
	if len(fields) != 2 {
		return "", deployErr("cannot resolve %s over mDNS", device)
	}
	return fields[1], nil
}

// httpStatusError is a devkit reply with an error status; Body is what it said.
type httpStatusError struct {
	Status int
	Body   string
}

func (e *httpStatusError) Error() string { return fmt.Sprintf("HTTP Error %d", e.Status) }

func devkitHTTP(device, path string, data []byte, timeout time.Duration) (string, error) {
	url := fmt.Sprintf("http://%s/%s", net.JoinHostPort(device, fmt.Sprint(devkitPort)), path)
	method := http.MethodGet
	var body io.Reader
	if data != nil {
		method = http.MethodPost
		body = bytes.NewReader(data)
	}
	request, err := http.NewRequest(method, url, body)
	if err != nil {
		return "", err
	}
	if data != nil {
		request.Header.Set("Content-Type", "text/plain")
	}
	response, err := (&http.Client{Timeout: timeout}).Do(request)
	if err != nil {
		return "", err
	}
	defer response.Body.Close()
	text, err := io.ReadAll(response.Body)
	if err != nil {
		return "", err
	}
	reply := strings.TrimSpace(string(text))
	if response.StatusCode >= 400 {
		return reply, &httpStatusError{response.StatusCode, reply}
	}
	return reply, nil
}

func ensureKey() error {
	dir, key := keyPaths()
	if _, err := os.Stat(key); err == nil {
		return nil
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	cmd := exec.Command("ssh-keygen", "-q", "-t", "rsa", "-b", "4096", "-N", "", "-f", key, "-C", "h2r-devkit")
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("ssh-keygen failed: %w", err)
	}
	return nil
}

// SSHCommand is the ssh command line without a remote command. It reads no
// config file: the host's system ssh_config can carry options this ssh does
// not know, and every option it needs is given here.
func SSHCommand(key, login, device string) []string {
	return []string{
		"ssh", "-F", "/dev/null", "-i", key,
		"-o", "IdentitiesOnly=yes",
		"-o", "BatchMode=yes",
		"-o", "ConnectTimeout=10",
		"-o", "StrictHostKeyChecking=accept-new",
		login + "@" + device,
	}
}

func sshCommand(login, device string) []string {
	_, key := keyPaths()
	return SSHCommand(key, login, device)
}

func ssh(login, device, command string, capture bool, stdin string) (string, error) {
	cmd := exec.Command(sshCommand(login, device)[0], append(sshCommand(login, device)[1:], command)...)
	var out, errOut bytes.Buffer
	if capture {
		cmd.Stdout, cmd.Stderr = &out, &errOut
	} else {
		cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	}
	if stdin != "" {
		cmd.Stdin = strings.NewReader(stdin)
	}
	if err := cmd.Run(); err != nil {
		code := 1
		var exit *exec.ExitError
		if errors.As(err, &exit) {
			code = exit.ExitCode()
		}
		detail := ""
		if capture {
			detail = strings.TrimSpace(errOut.String())
		}
		return "", deployErr("remote command failed (%d): %s %s", code, command, detail)
	}
	return out.String(), nil
}

func canSSH(login, device string) bool {
	args := append(sshCommand(login, device), "true")
	return exec.Command(args[0], args[1:]...).Run() == nil
}

func pair(login, device string) error {
	if canSSH(login, device) {
		return nil
	}
	_, key := keyPaths()
	pub, err := os.ReadFile(key + ".pub")
	if err != nil {
		return err
	}
	logf("pairing: open Settings > Developer > Pair new host on the device, then approve the request")
	reply, err := devkitHTTP(device, "register", []byte(strings.TrimSpace(string(pub))+" "+devkitMagicPhrase+"\n"), 120*time.Second)
	var status *httpStatusError
	if err != nil && !errors.As(err, &status) {
		return deployErr("pairing request failed: %v", err)
	}
	var parsed struct {
		Error string `json:"error"`
	}
	if json.Unmarshal([]byte(reply), &parsed) == nil && parsed.Error != "" {
		return deployErr("the device refused pairing: %s", strings.TrimSpace(parsed.Error))
	}
	logf("devkit service replied: %s", reply)
	for i := 0; i < 30; i++ {
		if canSSH(login, device) {
			return nil
		}
		time.Sleep(2 * time.Second)
	}
	return deployErr("paired, but SSH to %s@%s still fails", login, device)
}

func rsync(login, device, source, destination string, extra ...string) error {
	command := sshCommand(login, device)
	args := []string{"--archive", "--partial", "--human-readable", "--info=progress2",
		"-e", shq.Join(command[:len(command)-1])}
	args = append(args, extra...)
	args = append(args, source, login+"@"+device+":"+destination)
	cmd := exec.Command("rsync", args...)
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if cmd.Run() != nil {
		return deployErr("rsync of %s failed", source)
	}
	return nil
}

func withSlash(path string) string {
	if strings.HasSuffix(path, "/") {
		return path
	}
	return path + "/"
}

// EnvFile is the h2-env contents. Steam does not pass a shortcut's
// environment into the runtime container, so launch.sh exports these lines.
func EnvFile(env [][2]string) string {
	var b strings.Builder
	for _, e := range env {
		b.WriteString(e[0] + "=" + e[1] + "\n")
	}
	return b.String()
}

// ShortcutParameters is the JSON for steam-client-create-shortcut --parms.
func ShortcutParameters(directory string, gameArgs []string) (string, error) {
	type settings struct {
		SteamPlay  string `json:"steam_play"`
		CompatTool string `json:"compat_tool"`
	}
	parameters := struct {
		GameID     string            `json:"gameid"`
		Directory  string            `json:"directory"`
		Argv       []string          `json:"argv"`
		Env        map[string]string `json:"env"`
		Settings   settings          `json:"settings"`
		ForceAppID *string           `json:"force_appid"`
		LeptonArgs *string           `json:"lepton_args"`
	}{gameID, directory, append([]string{"./launch.sh"}, gameArgs...), map[string]string{},
		settings{"0", "SteamLinuxRuntime_4"}, nil, nil}
	var buf bytes.Buffer
	encoder := json.NewEncoder(&buf)
	encoder.SetEscapeHTML(false)
	if err := encoder.Encode(parameters); err != nil {
		return "", err
	}
	return strings.TrimSpace(buf.String()), nil
}

// Deploy copies the package and the disc to the device, registers a Steam
// shortcut and launches it.
func Deploy(o Options) error {
	device := ""
	var err error
	if o.Device != "" {
		device, err = resolve(o.Device)
	} else {
		device, err = discoverDevice()
	}
	if err != nil {
		return err
	}
	if err := ensureKey(); err != nil {
		return err
	}
	login, err := devkitHTTP(device, "login-name", nil, 10*time.Second)
	if err != nil {
		return deployErr("no devkit service at %s:%d (%v); is Developer Mode on?", device, devkitPort, err)
	}
	if err := pair(login, device); err != nil {
		return err
	}

	if err := rsync(login, device, withSlash(o.DevkitUtils), "devkit-utils/", "--delete"); err != nil {
		return err
	}
	out, err := ssh(login, device, "python3 ~/devkit-utils/steamos-prepare-upload --gameid "+gameID, true, "")
	if err != nil {
		return err
	}
	var prepared struct {
		Directory string `json:"directory"`
	}
	if err := json.Unmarshal([]byte(out), &prepared); err != nil {
		return fmt.Errorf("steamos-prepare-upload printed no JSON: %w", err)
	}
	directory := prepared.Directory

	// Steam's run-game does nothing while the shortcut is running, and the
	// running game holds the old module open. The bracket keeps the pattern
	// from matching this command's own shell.
	if _, err := ssh(login, device, "pkill -f "+shq.Quote(directory+"/h2 pla[y]")+" || true", false, ""); err != nil {
		return err
	}

	logf("copying the package to %s", directory)
	if err := rsync(login, device, withSlash(o.Package), directory+"/", "--delete", "--copy-links", "--filter=P /disc/***"); err != nil {
		return err
	}
	logf("copying the disc (only the first run sends all of it)")
	if _, err := ssh(login, device, "mkdir -p "+shq.Quote(directory)+"/disc", false, ""); err != nil {
		return err
	}
	if err := rsync(login, device, o.Disc, directory+"/disc/halo2.iso", "--copy-links"); err != nil {
		return err
	}

	envLines := EnvFile(o.Env)
	if _, err := ssh(login, device, "cat > "+shq.Quote(directory+"/h2-env"), false, envLines); err != nil {
		return err
	}

	parameters, err := ShortcutParameters(directory, o.GameArgs)
	if err != nil {
		return err
	}
	out, err = ssh(login, device, "python3 ~/devkit-utils/steam-client-create-shortcut --parms "+shq.Quote(parameters), true, "")
	if err != nil {
		return err
	}
	var created map[string]any
	if err := json.Unmarshal([]byte(out), &created); err != nil {
		return fmt.Errorf("steam-client-create-shortcut printed no JSON: %w", err)
	}
	if e, bad := created["error"]; bad {
		return deployErr("Steam shortcut: %v", e)
	}

	if o.NoLaunch {
		return nil
	}
	logf("launching")
	_, err = ssh(login, device, "python3 ~/devkit-utils/steam-devkit-rpc run-game gameid="+gameID, false, "")
	return err
}
