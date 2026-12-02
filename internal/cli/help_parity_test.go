package cli

// `kite help` is behaviour, not prose. What a script can act on is compared
// here: which topic was answered, which stream the answer went to, and the
// exit code. The prose itself is clap's rather than cobra's -- the two
// renderers word the flag list differently -- and the `Long` descriptions were
// written shorter on the Rust side for several commands. Both are D349 in
// `docs/rust/LLM_HANDOFF.md`.
//
// The gap is measured rather than waved at: `alignedHelp` names the topics
// whose help already carries the Go side's own opening sentence, and the test
// fails if one of those stops matching. Topics not on the list are still
// checked for the things a script depends on (exit code and stream), so a
// missing paragraph is visible as a missing paragraph and nothing more.

import (
	"strings"
	"testing"
)

// alignedHelp are the topics whose help already opens with the Go side's
// sentence. Adding a command's `Long` to the Rust side moves a topic into this
// list; the test does not have to be edited to notice it happening, only to
// record that it happened.
var alignedHelp = map[string]bool{
	// `build` and `doctor` were written with their full descriptions.
	"help build":  true,
	"help doctor": true,
}

func TestHelpParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	cases := [][]string{
		{"help"},
		{"help", "build"},
		{"help", "serve"},
		{"help", "publish"},
		{"help", "index"},
		{"help", "theme"},
		{"help", "plugin"},
		{"help", "doctor"},
		// An unknown topic is answered, not refused: the exit code is zero and
		// the answer names the topic it could not find.
		{"help", "nope"},
	}

	for _, args := range cases {
		name := strings.Join(args, " ")
		t.Run(name, func(t *testing.T) {
			got := runInProject(t, rustBin, t.TempDir(), args...)
			want := runInProject(t, goBin, t.TempDir(), args...)

			if got.exit != want.exit {
				t.Errorf("exit: rust %d, go %d", got.exit, want.exit)
			}

			// A known topic answers on stdout and says nothing on stderr. An
			// unknown one answers on stderr and says nothing on stdout -- and
			// that is the part a script depends on.
			if a, b := !empty(got.stderr), !empty(want.stderr); a != b {
				t.Errorf("stderr: rust wrote %v, go wrote %v\n%s", a, b, got.stderr)
			}
			if a, b := !empty(got.stdout), !empty(want.stdout); a != b {
				t.Errorf("stdout: rust wrote %v, go wrote %v\n%s", a, b, got.stdout)
				return
			}

			// An unknown topic names the topic the same way.
			if !empty(got.stderr) {
				topic := args[len(args)-1]
				for _, out := range []string{got.stderr, want.stderr} {
					if !strings.Contains(out, topic) {
						t.Errorf("an unknown topic's answer does not name %q:\n%s", topic, out)
					}
				}
			}

			// Where the prose is the Go side's, it is not allowed to drift.
			if alignedHelp[name] {
				if a, b := firstLine(got.stdout), firstLine(want.stdout); a != b {
					t.Errorf("the answer's first line\n--- go ---\n%s\n--- rust ---\n%s", b, a)
				}
			}
		})
	}
}

// TestHelpDescribesTheNamedCommand checks the thing a renderer difference would
// hide: `help serve` describes `serve`, and it documents serve's own flags.
func TestHelpDescribesTheNamedCommand(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	got := runInProject(t, rustBin, t.TempDir(), "help", "serve")
	want := runInProject(t, goBin, t.TempDir(), "help", "serve")

	// Both answer about the same command: the second line of each is the usage
	// line, which names it.
	if a, b := secondLine(got.stdout), secondLine(want.stdout); a != "" && b != "" && a != b {
		t.Errorf("usage line\n--- go ---\n%s\n--- rust ---\n%s", b, a)
	}

	// And the flags a person would look up are there to be looked up. cobra
	// writes `--output string` where clap writes `--output <OUTPUT>`, so the
	// flag's name is what is compared.
	//
	// The list is the flags both sides have. `serve` is missing `--cache`,
	// `--cache-query` and `--pprof` (S72 open item), and `--impl` and
	// `--rust-bin` are Go's handover flags that deliberately have no Rust
	// equivalent, so none of them belong here.
	for _, flag := range []string{"--addr", "--port", "--watch", "--live-reload", "--write", "--drafts", "--admin", "--open", "--quiet"} {
		if !strings.Contains(got.stdout, flag) {
			t.Errorf("`help serve` does not document %s:\n%s", flag, got.stdout)
		}
		if !strings.Contains(want.stdout, flag) {
			t.Errorf("the Go side does not document %s either; this list is stale", flag)
		}
	}
}

func empty(s string) bool { return strings.TrimSpace(s) == "" }

func firstLine(s string) string { return nthLine(s, 0) }

func secondLine(s string) string { return nthLine(s, 1) }

func nthLine(s string, n int) string {
	lines := strings.Split(strings.TrimSpace(s), "\n")
	if n >= len(lines) {
		return ""
	}
	return strings.TrimSpace(lines[n])
}
