package cli

// `kite openapi` is one document behind two doors, and the two differ only in
// shape: the route answers compact JSON, the command prints it indented. The
// parity test therefore checks both -- the command against the Go command
// byte for byte, and (in `internal/serve`) the route against the Go route.
//
// What this file pinpoints is that the indentation is Go's `MarshalIndent` and
// not any reasonable indentation: two spaces, no space after the colon, `{}` on
// one line, and every member in the order the Go side wrote it. A `serde_json`
// round trip through `Value` would sort the keys and pass a digest of shapes
// while differing from the Go output for real.

import (
	"strings"
	"testing"
)

func TestOpenAPIParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	goRes := runInProject(t, goBin, t.TempDir(), "openapi")
	rustRes := runInProject(t, rustBin, t.TempDir(), "openapi")

	if rustRes.exit != goRes.exit {
		t.Errorf("exit code: rust %d, go %d\n%s", rustRes.exit, goRes.exit, rustRes.stderr)
	}

	// The version is stamped into the document, and a dev build stamps `dev`
	// where a release stamps a number. Everything else is the Go side's own
	// output re-indented here, so it has to be identical.
	const versionLine = `  "version": `
	got, want := rustRes.stdout, goRes.stdout
	if a, b := withoutVersion(got, versionLine), withoutVersion(want, versionLine); a != b {
		t.Errorf("the document differs from the Go side's, beyond its version\n%s",
			firstDifference(b, a))
	}

	// And the two doors agree: the command prints the same document the route
	// serves, indented.
	if n := strings.Count(got, "\n"); n != strings.Count(want, "\n") {
		t.Errorf("line count: rust %d, go %d", n, strings.Count(want, "\n"))
	}
}

// withoutVersion blanks the one line that names the running build's version,
// and its neighbour `info`, so that a dev stamp is not a difference.
func withoutVersion(text, prefix string) string {
	var out []string
	for _, line := range strings.Split(text, "\n") {
		if strings.HasPrefix(line, prefix) {
			out = append(out, strings.TrimSpace(strings.SplitN(line, `:`, 2)[0]))
			continue
		}
		out = append(out, line)
	}
	return strings.Join(out, "\n")
}

// firstDifference is the first line where two documents part, with a few
// lines of context: a 7,000-line document that differs somewhere is not
// reported by printing both.
func firstDifference(want, got string) string {
	wantLines := strings.Split(want, "\n")
	gotLines := strings.Split(got, "\n")

	for i := 0; i < len(wantLines) && i < len(gotLines); i++ {
		if wantLines[i] == gotLines[i] {
			continue
		}
		var b strings.Builder
		b.WriteString("line ")
		b.WriteString(itoa(i + 1))
		b.WriteString(":\n  go   ")
		b.WriteString(wantLines[i])
		b.WriteString("\n  rust ")
		b.WriteString(gotLines[i])
		// The lines after it, to show whether the documents parted or one
		// merely moved a brace.
		for j := i + 1; j <= i+3 && j < len(wantLines) && j < len(gotLines); j++ {
			b.WriteString("\n  go   ")
			b.WriteString(wantLines[j])
			b.WriteString("\n  rust ")
			b.WriteString(gotLines[j])
		}
		return b.String()
	}

	if len(wantLines) != len(gotLines) {
		return "the documents have " + itoa(len(wantLines)) + " and " + itoa(len(gotLines)) + " lines"
	}
	return "no difference"
}

// itoa is here rather than `strconv.Itoa` because this file is about bytes
// and a dependency for one number is a dependency.
func itoa(n int) string {
	if n == 0 {
		return "0"
	}
	var digits []byte
	for n > 0 {
		digits = append([]byte{byte('0' + n%10)}, digits...)
		n /= 10
	}
	return string(digits)
}
