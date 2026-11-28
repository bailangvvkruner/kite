package serve_test

// POST /api/v1/themes and DELETE /api/v1/themes/{name}: a theme installed from
// the zip archive a person made, and one taken away again.
//
// A theme travels as an archive, and what is compared here is what the archive
// was *made of* rather than how it is framed: the two implementations read a
// zip with different libraries, so a byte comparison of the archive would
// compare somebody else's deflate stream. The form is built once -- a multipart
// boundary is random, and two forms built apart would differ in every line of
// their framing -- and sent to both sides.
//
// The sentences compared here are the refusals, which are the contract a client
// acts on: is this not a zip, does it hold no theme, did its manifest say
// something this build cannot read, is its name one Kite keeps for itself, is
// it already installed and was the request not asking to replace it, is it the
// theme in use, is it the one built into Kite.
//
// Two things about a theme are *not* compared, and both are this build's
// judgement rather than an unfinished port:
//
//   - The layouts a manifest offers. A theme is drawn by this build with its
//     templates at the top of the theme directory and by the Go side under
//     `layouts/`, so a theme the Go side can draw is one this build says it
//     cannot (docs/rust/LLM_HANDOFF.md, D287). A theme used below therefore
//     declares no layouts, which is a theme both sides read the same way.
//   - The picture in an archive this build cannot draw: the Go side serves one
//     from a theme it loaded, and this build has no theme to serve from. The
//     `problem` says so instead.

import (
	"archive/zip"
	"bytes"
	"encoding/json"
	"fmt"
	"mime/multipart"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// shortStraw is a manifest's own words, written the way both sides read it.
//
// `name` and `version` come from the file, so the archive's manifest has to say
// what the theme is: this build checks that the id inside a plugin and the name
// inside a theme are the ones it installs under, and the Go side does too.
func aTheme(name, version string, extra map[string]string) map[string]string {
	files := map[string]string{
		"theme.yaml": fmt.Sprintf("name: %s\nversion: %s\napiVersion: kite/v1\n", name, version),
		"home.html":  "<!doctype html><h1>home</h1>",
	}
	for at, body := range extra {
		files[at] = body
	}
	return files
}

// writeTheme puts a theme's files on disk, which is what an install of it leaves
// behind: a theme uploaded as an archive has no origin, so nothing is recorded
// in kite.lock either.
func writeTheme(t *testing.T, root, name, version string) {
	t.Helper()
	for at, body := range aTheme(name, version, nil) {
		path := filepath.Join(root, "themes", name, filepath.FromSlash(at))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

// zipped packs files into an archive, the way a person's zip tool would: one
// entry per file, at the top of the archive.
func zipped(t *testing.T, files map[string]string) []byte {
	t.Helper()
	var body bytes.Buffer
	w := zip.NewWriter(&body)
	names := make([]string, 0, len(files))
	for name := range files {
		names = append(names, name)
	}
	// A deterministic order, so that two calls of this differ in nothing.
	sortStrings(names)
	for _, name := range names {
		entry, err := w.Create(name)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := entry.Write([]byte(files[name])); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return body.Bytes()
}

// sortStrings sorts in place, since the test package has no such helper.
func sortStrings(list []string) {
	for i := 1; i < len(list); i++ {
		for j := i; j > 0 && list[j] < list[j-1]; j-- {
			list[j], list[j-1] = list[j-1], list[j]
		}
	}
}

// aThemeForm is an upload of one archive under the name the studio uses.
func aThemeForm(t *testing.T, data []byte) upload {
	t.Helper()
	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	part, err := writer.CreateFormFile("file", "theme.zip")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := part.Write(data); err != nil {
		t.Fatal(err)
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	return upload{contentType: writer.FormDataContentType(), body: body.Bytes()}
}

// installedTheme is a manifest written with a custom body, for the cases that
// make it say something a theme has to be refused for.
func installedTheme(name, version string) string {
	return fmt.Sprintf("name: %s\nversion: %s\napiVersion: kite/v1\n", name, version)
}

// TestTheRustApiInstallsAThemeFromAnArchive: an archive is written where a theme
// lives, and the answer describes it.
func TestTheRustApiInstallsAThemeFromAnArchive(t *testing.T) {
	p := newPairLike(t, 1, nil)
	form := aThemeForm(t, zipped(t, aTheme("paper", "1.0.0", nil)))

	want := postUpload(t, p.fromGo, "/api/v1/themes", form)
	got := postUpload(t, p.fromRust, "/api/v1/themes", form)
	sameRecorded(t, "POST /api/v1/themes", want, got)
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	var info struct {
		Name    string `json:"name"`
		Version string `json:"version"`
		Builtin bool   `json:"builtin"`
		Active  bool   `json:"active"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &info); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if info.Name != "paper" || info.Version != "1.0.0" || info.Builtin || info.Active {
		t.Fatalf("the answer describes the theme that was installed: %+v", info)
	}

	// The files are where a theme lives, byte for byte, on both sides.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		for name, body := range aTheme("paper", "1.0.0", nil) {
			kept, err := os.ReadFile(filepath.Join(root, "themes", "paper", filepath.FromSlash(name)))
			if err != nil {
				t.Fatalf("%s: %s: %v", root, name, err)
			}
			if string(kept) != body {
				t.Fatalf("%s: %s differs", root, name)
			}
		}
	}
}

// TestTheRustApiRefusesAnArchiveThatIsNotATheme compares the refusals an upload
// can be given: not a zip, no manifest in it, a manifest this build cannot read,
// a name Kite keeps for itself, and a name that cannot be a directory.
func TestTheRustApiRefusesAnArchiveThatIsNotATheme(t *testing.T) {
	p := newPairLike(t, 1, nil)

	cases := []struct {
		what  string
		form  upload
		field string
	}{
		{
			what:  "not a zip at all",
			form:  aThemeForm(t, []byte("not an archive")),
			field: "the file is not a zip archive",
		},
		{
			what:  "an archive with no theme.yaml",
			form:  aThemeForm(t, zipped(t, map[string]string{"home.html": "hi"})),
			field: "the archive has no theme.yaml at its top or in a single folder",
		},
		{
			what: "a manifest written to another contract",
			form: aThemeForm(t, zipped(t, aTheme("paper", "1.0.0", map[string]string{
				"theme.yaml": "name: paper\nversion: 1.0.0\napiVersion: kite/v2\n",
			}))),
			field: `theme paper declares apiVersion "kite/v2", this build implements "kite/v1"`,
		},
		{
			what: "a theme that cannot be built into a static site",
			form: aThemeForm(t, zipped(t, aTheme("paper", "1.0.0", map[string]string{
				"theme.yaml": "name: paper\nversion: 1.0.0\napiVersion: kite/v1\ncapabilities: [dynamic]\n",
			}))),
			field: "the theme says it cannot be built into a static site",
		},
		{
			what:  "the name of the theme built into Kite",
			form:  aThemeForm(t, zipped(t, aTheme("default", "1.0.0", nil))),
			field: "the name default belongs to the theme built into Kite; the theme needs a name of its own",
		},
		{
			what:  "a name that cannot be a directory",
			form:  aThemeForm(t, zipped(t, aTheme("../escape", "1.0.0", nil))),
			field: `the theme is named "../escape", and a name has to be usable as a directory: letters, digits, dots, - and _`,
		},
	}
	for _, one := range cases {
		t.Run(one.what, func(t *testing.T) {
			want := postUpload(t, p.fromGo, "/api/v1/themes", one.form)
			got := postUpload(t, p.fromRust, "/api/v1/themes", one.form)
			sameRecorded(t, "POST /api/v1/themes: "+one.what, want, got)
			if want.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
			}
			var refusal struct {
				Error struct {
					Code    string `json:"code"`
					Message string `json:"message"`
					Field   string `json:"field"`
				} `json:"error"`
			}
			if err := json.Unmarshal(want.Body.Bytes(), &refusal); err != nil {
				t.Fatalf("decode %s: %v", want.Body, err)
			}
			if refusal.Error.Field != "file" {
				t.Fatalf("the refusal names the file it refused: %s", want.Body)
			}
			if !strings.Contains(refusal.Error.Message, one.field) {
				t.Fatalf("the refusal says %q, want %q", refusal.Error.Message, one.field)
			}
		})
	}
}

// TestTheRustApiAsksBeforeReplacingAnInstalledTheme: the same name twice is a
// 409 that carries both versions, and `replace=true` installs the second.
func TestTheRustApiAsksBeforeReplacingAnInstalledTheme(t *testing.T) {
	p := newPairLike(t, 1, nil)
	first := aThemeForm(t, zipped(t, aTheme("paper", "1.0.0", map[string]string{
		"extra.html": "<!doctype html><h1>only in the first</h1>",
	})))
	second := aThemeForm(t, zipped(t, map[string]string{
		"theme.yaml": installedTheme("paper", "2.0.0"),
		"home.html":  "<!doctype html><h1>two</h1>",
		"page.html":  "<!doctype html><h1>page</h1>",
	}))

	want := postUpload(t, p.fromGo, "/api/v1/themes", first)
	got := postUpload(t, p.fromRust, "/api/v1/themes", first)
	if want.Code != http.StatusCreated {
		t.Fatalf("the first install: %d %s", want.Code, want.Body)
	}
	sameRecorded(t, "POST /api/v1/themes first", want, got)

	want = postUpload(t, p.fromGo, "/api/v1/themes", second)
	got = postUpload(t, p.fromRust, "/api/v1/themes", second)
	sameRecorded(t, "POST /api/v1/themes again", want, got)
	if want.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusConflict, want.Body)
	}
	var exists struct {
		Error     struct{ Code, Message string } `json:"error"`
		Installed struct{ Version string }       `json:"installed"`
		Uploaded  struct{ Version string }       `json:"uploaded"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &exists); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if exists.Error.Code != "conflict" ||
		exists.Error.Message != "paper is already installed; send replace=true to replace it" {
		t.Fatalf("the conflict says which name and how to replace it: %s", want.Body)
	}
	if exists.Installed.Version != "1.0.0" || exists.Uploaded.Version != "2.0.0" {
		t.Fatalf("both versions go out: %+v", exists)
	}

	want = postUpload(t, p.fromGo, "/api/v1/themes?replace=true", second)
	got = postUpload(t, p.fromRust, "/api/v1/themes?replace=true", second)
	sameRecorded(t, "POST /api/v1/themes?replace=true", want, got)
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	// A file the first version had and the second does not is taken away, and a
	// file only the second one has is written: a replace is the whole theme, not
	// the theme with additions.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, "themes", "paper", "extra.html")); !os.IsNotExist(err) {
			t.Fatalf("%s: extra.html was in the first version and not the second", root)
		}
		kept, err := os.ReadFile(filepath.Join(root, "themes", "paper", "home.html"))
		if err != nil {
			t.Fatal(err)
		}
		if string(kept) != "<!doctype html><h1>two</h1>" {
			t.Fatalf("%s: home.html is the second version", root)
		}
		kept, err = os.ReadFile(filepath.Join(root, "themes", "paper", "page.html"))
		if err != nil {
			t.Fatalf("%s: page.html is only in the second version: %v", root, err)
		}
		if string(kept) != "<!doctype html><h1>page</h1>" {
			t.Fatalf("%s: page.html is the second version", root)
		}
	}
}

// TestTheRustApiRemovesAnInstalledTheme: the one in use and the one built into
// Kite stay, with the words each refusal uses.
func TestTheRustApiRemovesAnInstalledTheme(t *testing.T) {
	seed := func(t *testing.T, root string) {
		writeTheme(t, root, "paper", "1.0.0")
	}
	p := newPairLike(t, 1, seed)

	want := call(t, p.fromGo, http.MethodDelete, "/api/v1/themes/default", nil)
	got := call(t, p.fromRust, http.MethodDelete, "/api/v1/themes/default", nil)
	sameRecorded(t, "DELETE /api/v1/themes/default", want, got)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
	}

	want = call(t, p.fromGo, http.MethodDelete, "/api/v1/themes/nope", nil)
	got = call(t, p.fromRust, http.MethodDelete, "/api/v1/themes/nope", nil)
	sameRecorded(t, "DELETE /api/v1/themes/nope", want, got)
	if want.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNotFound, want.Body)
	}

	want = call(t, p.fromGo, http.MethodDelete, "/api/v1/themes/paper", nil)
	got = call(t, p.fromRust, http.MethodDelete, "/api/v1/themes/paper", nil)
	sameRecorded(t, "DELETE /api/v1/themes/paper", want, got)
	if want.Code != http.StatusNoContent {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNoContent, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, "themes", "paper")); !os.IsNotExist(err) {
			t.Fatalf("%s: the theme is still there", root)
		}
	}
}

// TestTheRustApiWillNotRemoveTheThemeInUse: the theme a site is built with is a
// 409, since removing it would leave the site with a name nothing answers to.
func TestTheRustApiWillNotRemoveTheThemeInUse(t *testing.T) {
	seed := func(t *testing.T, root string) {
		writeTheme(t, root, "paper", "1.0.0")
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		// `theme.name` before the rest, so that both sides read the same file.
		written := strings.Replace(string(config), "build:", "theme:\n  name: paper\nbuild:", 1)
		if err := os.WriteFile(filepath.Join(root, "kite.yaml"), []byte(written), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	p := newPairLike(t, 1, seed)

	want := call(t, p.fromGo, http.MethodDelete, "/api/v1/themes/paper", nil)
	got := call(t, p.fromRust, http.MethodDelete, "/api/v1/themes/paper", nil)
	sameRecorded(t, "DELETE /api/v1/themes/paper in use", want, got)
	if want.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusConflict, want.Body)
	}
}
