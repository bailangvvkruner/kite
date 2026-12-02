package cli

// `kite auth` and `kite github` are commands whose answers are mostly about
// files neither test wants to touch, so the projects here are fresh ones and
// every state is reached the way a person reaches it: no account, an account,
// no account again.
//
// A password is handed over with `--stdin` rather than typed, which is the path
// a deployment script takes and the only one a test can take. What is being
// compared is the sentence and the exit code, since the stored file is a hash
// of a random salt on both sides and cannot be equal.

import (
	"bytes"
	"errors"
	"os"
	"os/exec"
	"strings"
	"testing"
)

func TestAuthParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	steps := []struct {
		step string
		args []string
		feed string
	}{
		// No account: the studio is open, and both say so the same way.
		{"status, no account", []string{"auth", "status"}, ""},
		{"status, no account, as json", []string{"auth", "status", "-j"}, ""},
		// Remove with nothing to remove is a refusal, not a success.
		{"remove, no account", []string{"auth", "remove"}, ""},
		// Create one.
		{"set-password", []string{"auth", "set-password", "--stdin"}, "hunter2secret\n"},
		// And report it. The source is the file both wrote.
		{"status, with account", []string{"auth", "status"}, ""},
		{"status, with account, as json", []string{"auth", "status", "-j"}, ""},
		// A second set-password keeps the name it finds.
		{"set-password again", []string{"auth", "set-password", "--stdin"}, "other-password\n"},
		{"status, renamed", []string{"auth", "status"}, ""},
		// Removing it leaves the studio open again.
		{"remove", []string{"auth", "remove"}, ""},
		{"status, removed", []string{"auth", "status"}, ""},
		{"remove, removed", []string{"auth", "remove"}, ""},
	}

	goRoot, rustRoot := t.TempDir(), t.TempDir()
	for _, root := range []string{goRoot, rustRoot} {
		putFile(t, root, "kite.yaml",
			"site:\n  title: Auth\n  baseURL: https://example.com\n  language: en\n")
	}

	var log []string
	for _, s := range steps {
		got := runWithInput(t, rustBin, rustRoot, s.feed, s.args...)
		want := runWithInput(t, goBin, goRoot, s.feed, s.args...)

		log = append(log, "== "+s.step)
		if got.exit != want.exit {
			t.Errorf("%s: exit rust %d, go %d", s.step, got.exit, want.exit)
		}
		if a, b := maskAccount(rustRoot, got.stdout), maskAccount(goRoot, want.stdout); a != b {
			t.Errorf("%s: stdout\n--- go ---\n%s\n--- rust ---\n%s", s.step, b, a)
		}
		if a, b := maskAccount(rustRoot, got.stderr), maskAccount(goRoot, want.stderr); a != b {
			t.Errorf("%s: stderr\n--- go ---\n%s\n--- rust ---\n%s", s.step, b, a)
		}
	}

	// And the two have to have reached the same state, not merely printed the
	// same words on the way: the file exists on both or on neither.
	goHas := fileExists(goRoot, ".kite/secrets/account.json")
	rustHas := fileExists(rustRoot, ".kite/secrets/account.json")
	if goHas != rustHas {
		t.Errorf("after the sequence: go has an account: %v, rust: %v\n%s",
			goHas, rustHas, strings.Join(log, "\n"))
	}
}

func TestGitHubParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	steps := []struct {
		step string
		args []string
	}{
		// A project with no remote and no token: the answer names the token's
		// address and says there is no repository.
		{"github", []string{"github"}},
		{"github, as json", []string{"github", "-j"}},
		// No token stored is the state a disconnect asks for, so it succeeds
		// and then reports the same link.
		{"disconnect", []string{"github", "disconnect"}},
		{"disconnect, as json", []string{"github", "disconnect", "-j"}},
		// A repository that is not one is refused before anything is written.
		{"connect, not a repository", []string{"github", "connect", "nope"}},
	}

	goRoot, rustRoot := t.TempDir(), t.TempDir()
	for _, root := range []string{goRoot, rustRoot} {
		putFile(t, root, "kite.yaml",
			"site:\n  title: GH\n  baseURL: https://example.com\n  language: en\npublish:\n  publisher: git\n")
	}

	for _, s := range steps {
		got := runInProject(t, rustBin, rustRoot, s.args...)
		want := runInProject(t, goBin, goRoot, s.args...)

		if got.exit != want.exit {
			t.Errorf("%s: exit rust %d, go %d\nrust stderr: %s\ngo stderr: %s",
				s.step, got.exit, want.exit, got.stderr, want.stderr)
		}
		if got.stdout != want.stdout {
			t.Errorf("%s: stdout\n--- go ---\n%s\n--- rust ---\n%s", s.step, want.stdout, got.stdout)
		}
		if got.stderr != want.stderr {
			t.Errorf("%s: stderr\n--- go ---\n%s\n--- rust ---\n%s", s.step, want.stderr, got.stderr)
		}
	}
}

// maskAccount blanks what a status report says about where the account is, so
// that a project whose path differs between the two runs still compares: what
// matters is whether an account is configured, not which folder holds it.
func maskAccount(root, text string) string {
	return strings.ReplaceAll(text, root, "<root>")
}

// runWithInput is `runInProject` with something to read on standard input:
// `set-password --stdin` is the one command that needs it, and it is the path a
// deployment script takes.
func runWithInput(t *testing.T, bin, dir, input string, args ...string) result {
	t.Helper()

	var stdout, stderr bytes.Buffer
	cmd := exec.Command(bin, args...)
	cmd.Dir = dir
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if input != "" {
		cmd.Stdin = strings.NewReader(input)
	}

	exit := 0
	if err := cmd.Run(); err != nil {
		var exitErr *exec.ExitError
		if !errors.As(err, &exitErr) {
			t.Fatalf("running %s %v in %s: %v", bin, args, dir, err)
		}
		exit = exitErr.ExitCode()
	}
	return result{stdout: stdout.String(), stderr: stderr.String(), exit: exit}
}

func fileExists(root, name string) bool {
	fi, err := os.Stat(root + "/" + name)
	return err == nil && !fi.IsDir()
}
