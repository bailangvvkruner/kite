package cli

// The parity checks are the reason this branch can claim to be a migration
// rather than a rewrite: every command the Rust binary grows is run beside the
// Go binary and diffed. They are skipped unless the harness points at both, so
// `make test` stays a Go-only affair.

import (
	"bytes"
	"errors"
	"os"
	"os/exec"
	"regexp"
	"strings"
	"testing"
)

// toolchainToken matches what each compiler calls itself, in the one slot where
// the two binaries are allowed to differ: "go1.27.4" and "rust1.100.0" say the
// same thing about two different toolchains, and say nothing else about the
// output.
var toolchainToken = regexp.MustCompile(`\b(?:go|rust)\d+\.\d+(?:\.\d+)?\b`)

// parityCase is one invocation both binaries must answer identically.
type parityCase struct {
	args []string
}

func TestParity(t *testing.T) {
	goBin := os.Getenv("KITE_GO_BIN")
	rustBin := os.Getenv("KITE_RUST_BIN")
	if goBin == "" || rustBin == "" {
		t.Skip("KITE_GO_BIN and KITE_RUST_BIN must both be set; run `make parity`")
	}

	cases := []parityCase{
		{args: []string{"version"}},
		// The identity stamps are passed to both builds by the harness, so
		// these are compared for real rather than normalised away.
		{args: []string{"version", "--json"}},
	}

	for _, c := range cases {
		t.Run(strings.Join(c.args, " "), func(t *testing.T) {
			want := runBinary(t, goBin, c)
			got := runBinary(t, rustBin, c)

			if got.exit != want.exit {
				t.Errorf("exit code: rust %d, go %d", got.exit, want.exit)
			}
			if a, b := normalise(got.stdout), normalise(want.stdout); a != b {
				t.Errorf("stdout differs after normalising the toolchain name\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
			if a, b := normalise(got.stderr), normalise(want.stderr); a != b {
				t.Errorf("stderr differs after normalising the toolchain name\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
		})
	}
}

type result struct {
	stdout, stderr string
	exit           int
}

func runBinary(t *testing.T, bin string, c parityCase) result {
	t.Helper()

	var stdout, stderr bytes.Buffer
	cmd := exec.Command(bin, c.args...)
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr

	exit := 0
	if err := cmd.Run(); err != nil {
		var exitErr *exec.ExitError
		if !errors.As(err, &exitErr) {
			t.Fatalf("running %s %v: %v", bin, c.args, err)
		}
		exit = exitErr.ExitCode()
	}
	return result{stdout: stdout.String(), stderr: stderr.String(), exit: exit}
}

func normalise(s string) string {
	return toolchainToken.ReplaceAllString(s, "<toolchain>")
}
