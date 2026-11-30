package serve_test

// POST /api/v1/plugins, DELETE /api/v1/plugins/{id} and PUT
// /api/v1/plugins/{id}/enabled: the three writes the studio's plugin page
// performs, compared against the Go side over one project in two copies.
//
// A plugin travels as the same zip a theme does, so the archive is built once
// and sent to both sides: a multipart boundary is random, and two forms built
// apart would differ in every line of their framing. What is compared is the
// answer and the project each answer left behind -- the descriptor on disk, the
// line `plugins.enabled` holds, and whether the directory is there at all.
//
// One thing is *not* compared, and it is this build's judgement rather than an
// unfinished port (docs/rust/LLM_HANDOFF.md, D287-adjacent): a plugin that
// declares a build hook. The Go side compiles its module and says what the
// module exports; this build runs no hooks, so it says the plugin cannot be run
// here. Every plugin used below therefore injects and declares no hook.

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// aPlugin is a descriptor written the way both sides read it: an id that is the
// directory it will live in, a contract, and something it does to a page.
func aPlugin(id, version string, extra map[string]string) map[string]string {
	files := map[string]string{
		"plugin.yaml": "id: " + id + "\nname: Probe\nversion: " + version +
			"\napiVersion: kite/plugin/v1\ninject:\n  - at: head\n    html: <meta name=\"probe\">\n",
	}
	for at, body := range extra {
		files[at] = body
	}
	return files
}

// writePlugin puts a plugin's files on disk, which is what an install of one
// leaves behind: an upload has no origin, so nothing is recorded in kite.lock.
func writePlugin(t *testing.T, root, id, version string) {
	t.Helper()
	for at, body := range aPlugin(id, version, nil) {
		path := filepath.Join(root, "plugins", id, filepath.FromSlash(at))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

// aPluginForm is an upload of one archive under the name the studio uses.
func aPluginForm(t *testing.T, files map[string]string) upload {
	t.Helper()
	return aThemeForm(t, zipped(t, files))
}

// pluginInfo is the fields of an answer this test reads.
type pluginInfo struct {
	ID      string `json:"id"`
	Name    string `json:"name"`
	Version string `json:"version"`
	Enabled bool   `json:"enabled"`
	Problem string `json:"problem"`
	Injects bool   `json:"injects"`
}

// TestTheRustApiInstallsAPluginFromAnArchive: an archive is written where a
// plugin lives, and the answer describes it as not yet turned on.
func TestTheRustApiInstallsAPluginFromAnArchive(t *testing.T) {
	p := newPairLike(t, 1, nil)
	form := aPluginForm(t, aPlugin("probe", "1.0.0", nil))

	want := postUpload(t, p.fromGo, "/api/v1/plugins", form)
	got := postUpload(t, p.fromRust, "/api/v1/plugins", form)
	sameRecorded(t, "POST /api/v1/plugins", want, got)
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	var info pluginInfo
	if err := json.Unmarshal(want.Body.Bytes(), &info); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if info.ID != "probe" || info.Version != "1.0.0" || info.Enabled || !info.Injects {
		t.Fatalf("the answer describes the plugin that was installed: %+v", info)
	}

	// The files are where a plugin lives, byte for byte, on both sides.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		for name, body := range aPlugin("probe", "1.0.0", nil) {
			kept, err := os.ReadFile(filepath.Join(root, "plugins", "probe", filepath.FromSlash(name)))
			if err != nil {
				t.Fatalf("%s: %s: %v", root, name, err)
			}
			if string(kept) != body {
				t.Fatalf("%s: %s differs", root, name)
			}
		}
		// Nothing was turned on by installing it, which is the one thing the
		// studio asks the author to decide separately.
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if strings.Contains(string(config), "probe") {
			t.Fatalf("%s: installing one turned it on: %s", root, config)
		}
	}
}

// TestTheRustApiRefusesAnArchiveThatIsNotAPlugin compares the refusals an
// upload can be given: a form with no file part, not a zip, no descriptor in
// it, a descriptor this build cannot read, an id that is not one, and a plugin
// that neither injects nor declares a hook.
func TestTheRustApiRefusesAnArchiveThatIsNotAPlugin(t *testing.T) {
	p := newPairLike(t, 1, nil)

	cases := []struct {
		what  string
		form  upload
		field string
	}{
		{
			what:  "a body with no file in it",
			form:  valueForm(t, "not a file"),
			field: "send the plugin as a zip archive in multipart form data under the name \"file\"",
		},
		{
			what:  "not a zip at all",
			form:  aThemeForm(t, []byte("not an archive")),
			field: "the file is not a zip archive",
		},
		{
			what:  "an archive with no plugin.yaml",
			form:  aPluginForm(t, map[string]string{"index.html": "hi"}),
			field: "the archive has no plugin.yaml at its top or in a single folder",
		},
		{
			what: "a descriptor written to another contract",
			form: aPluginForm(t, map[string]string{
				"plugin.yaml": "id: probe\nname: Probe\nversion: 1.0.0\napiVersion: kite/plugin/v2\ninject:\n  - at: head\n    html: <meta>\n",
			}),
			field: `plugin probe declares apiVersion "kite/plugin/v2", this build implements "kite/plugin/v1"`,
		},
		{
			what: "a descriptor that does nothing at all",
			form: aPluginForm(t, map[string]string{
				"plugin.yaml": "id: probe\nname: Probe\nversion: 1.0.0\napiVersion: kite/plugin/v1\n",
			}),
			field: "plugin probe neither injects anything nor declares a hook",
		},
		{
			what: "an id that cannot be a directory",
			form: aPluginForm(t, map[string]string{
				"plugin.yaml": "id: ../escape\nname: Probe\nversion: 1.0.0\napiVersion: kite/plugin/v1\ninject:\n  - at: head\n    html: <meta>\n",
			}),
			field: `plugin: id "../escape" is not lowercase words joined by -`,
		},
	}
	for _, one := range cases {
		t.Run(one.what, func(t *testing.T) {
			want := postUpload(t, p.fromGo, "/api/v1/plugins", one.form)
			got := postUpload(t, p.fromRust, "/api/v1/plugins", one.form)
			sameRecorded(t, "POST /api/v1/plugins: "+one.what, want, got)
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

	// Nothing was written by any of those refusals: a plugin directory that
	// half exists would be listed as a plugin nobody can run.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, "plugins", "probe")); !os.IsNotExist(err) {
			t.Fatalf("%s: a refused archive left a plugin behind", root)
		}
	}
}

// TestTheRustApiAsksBeforeReplacingAnInstalledPlugin: the same id twice is a
// 409 that carries both versions, and `replace=true` installs the second -- and
// takes away a file only the first one had.
func TestTheRustApiAsksBeforeReplacingAnInstalledPlugin(t *testing.T) {
	p := newPairLike(t, 1, nil)
	first := aPluginForm(t, aPlugin("probe", "1.0.0", map[string]string{
		"only-first.html": "<h1>one</h1>",
	}))
	second := aPluginForm(t, aPlugin("probe", "2.0.0", map[string]string{
		"only-second.html": "<h1>two</h1>",
	}))

	want := postUpload(t, p.fromGo, "/api/v1/plugins", first)
	got := postUpload(t, p.fromRust, "/api/v1/plugins", first)
	sameRecorded(t, "POST /api/v1/plugins first", want, got)
	if want.Code != http.StatusCreated {
		t.Fatalf("the first install: %d %s", want.Code, want.Body)
	}

	want = postUpload(t, p.fromGo, "/api/v1/plugins", second)
	got = postUpload(t, p.fromRust, "/api/v1/plugins", second)
	sameRecorded(t, "POST /api/v1/plugins again", want, got)
	if want.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusConflict, want.Body)
	}
	var exists struct {
		Error     struct{ Code, Message string } `json:"error"`
		Installed struct {
			Version string
			Enabled bool
		} `json:"installed"`
		Uploaded struct{ Version string } `json:"uploaded"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &exists); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if exists.Error.Code != "conflict" ||
		exists.Error.Message != "probe is already installed; send replace=true to replace it" {
		t.Fatalf("the conflict says which id and how to replace it: %s", want.Body)
	}
	if exists.Installed.Version != "1.0.0" || exists.Uploaded.Version != "2.0.0" {
		t.Fatalf("both versions go out: %s", want.Body)
	}

	want = postUpload(t, p.fromGo, "/api/v1/plugins?replace=true", second)
	got = postUpload(t, p.fromRust, "/api/v1/plugins?replace=true", second)
	sameRecorded(t, "POST /api/v1/plugins?replace=true", want, got)
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		dir := filepath.Join(root, "plugins", "probe")
		if _, err := os.Stat(filepath.Join(dir, "only-first.html")); !os.IsNotExist(err) {
			t.Fatalf("%s: only-first.html was in the first version and not the second", root)
		}
		kept, err := os.ReadFile(filepath.Join(dir, "plugin.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if !strings.Contains(string(kept), "version: 2.0.0") {
			t.Fatalf("%s: the descriptor is the second version: %s", root, kept)
		}
		if _, err := os.Stat(filepath.Join(dir, "only-second.html")); err != nil {
			t.Fatalf("%s: only-second.html is only in the second version: %v", root, err)
		}
	}
}

// TestTheRustApiTurnsAPluginOnAfterTheOnesAlreadyOn: the switch appends to
// `plugins.enabled` rather than sorting, because its order is the order a build
// runs them in, and turning one off takes it out and leaves the rest.
func TestTheRustApiTurnsAPluginOnAfterTheOnesAlreadyOn(t *testing.T) {
	seed := func(t *testing.T, root string) {
		writePlugin(t, root, "first", "1.0.0")
		writePlugin(t, root, "second", "1.0.0")
		// One already on, so that the second one's place is what is measured.
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		written := string(config) + "plugins:\n  enabled:\n    - first\n"
		if err := os.WriteFile(filepath.Join(root, "kite.yaml"), []byte(written), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	p := newPairLike(t, 1, seed)

	// Not installed: the studio's 404, before the body is even read.
	want := call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/ghost/enabled", map[string]any{"enabled": true})
	got := call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/ghost/enabled", map[string]any{"enabled": true})
	sameRecorded(t, "PUT /api/v1/plugins/ghost/enabled", want, got)
	if want.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNotFound, want.Body)
	}

	want = call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/second/enabled", map[string]any{"enabled": true})
	got = call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/second/enabled", map[string]any{"enabled": true})
	sameRecorded(t, "PUT /api/v1/plugins/second/enabled", want, got)
	if want.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	var info pluginInfo
	if err := json.Unmarshal(want.Body.Bytes(), &info); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if info.ID != "second" || !info.Enabled {
		t.Fatalf("the answer says the plugin is now on: %s", want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		// After the one that was already on, not sorted among them.
		if !strings.Contains(string(config), "- first") ||
			!strings.Contains(string(config), "- second") ||
			strings.Index(string(config), "- first") > strings.Index(string(config), "- second") {
			t.Fatalf("%s: the switch appended rather than sorted: %s", root, config)
		}
	}

	// Off again: out of the list, and the one that stayed is still there.
	want = call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/second/enabled", map[string]any{"enabled": false})
	got = call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/second/enabled", map[string]any{"enabled": false})
	sameRecorded(t, "PUT /api/v1/plugins/second/enabled off", want, got)
	if want.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if strings.Contains(string(config), "- second") || !strings.Contains(string(config), "- first") {
			t.Fatalf("%s: turning one off left %s", root, config)
		}
	}

	// Telling it what it already is: an answer, and no write.
	want = call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/first/enabled", map[string]any{"enabled": true})
	got = call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/first/enabled", map[string]any{"enabled": true})
	sameRecorded(t, "PUT /api/v1/plugins/first/enabled already on", want, got)
	if want.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusOK, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		after, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if !strings.Contains(string(after), "- first") {
			t.Fatalf("%s: it is still on: %s", root, after)
		}
	}
}

// TestTheRustApiWillNotTurnOnAPluginItCannotRun: a plugin whose descriptor this
// build refuses is listed with its reason, and switching it on is a 400 that
// repeats that reason rather than a switch that does nothing.
func TestTheRustApiWillNotTurnOnAPluginItCannotRun(t *testing.T) {
	seed := func(t *testing.T, root string) {
		// A descriptor that parses and does nothing: both sides refuse it when
		// they load the site, and for the same reason.
		dir := filepath.Join(root, "plugins", "empty")
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
		written := "id: empty\nname: Empty\nversion: 1.0.0\napiVersion: kite/plugin/v1\n"
		if err := os.WriteFile(filepath.Join(dir, "plugin.yaml"), []byte(written), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	p := newPairLike(t, 1, seed)

	want := call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/empty/enabled", map[string]any{"enabled": true})
	got := call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/empty/enabled", map[string]any{"enabled": true})
	sameRecorded(t, "PUT /api/v1/plugins/empty/enabled", want, got)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
	}
	if !strings.Contains(want.Body.String(), "cannot be used") {
		t.Fatalf("the refusal says why: %s", want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		config, err := os.ReadFile(filepath.Join(root, "kite.yaml"))
		if err != nil {
			t.Fatal(err)
		}
		if strings.Contains(string(config), "empty") {
			t.Fatalf("%s: a plugin that cannot run was turned on: %s", root, config)
		}
	}
}

// TestTheRustApiRefusesASwitchThatIsNotOne: a body naming another key, or one
// that is not an object, is a 400 rather than a switch, because a client that
// spelled `enable` would otherwise be told the plugin was turned on.
func TestTheRustApiRefusesASwitchThatIsNotOne(t *testing.T) {
	seed := func(t *testing.T, root string) {
		writePlugin(t, root, "probe", "1.0.0")
	}
	p := newPairLike(t, 1, seed)

	for _, one := range []struct {
		what string
		body string
	}{
		{"a key nobody declares", `{"enable":true}`},
		{"a value the wrong shape", `{"enabled":"yes"}`},
		{"a body that is not an object", `[true]`},
	} {
		t.Run(one.what, func(t *testing.T) {
			want := putJSON(t, p.fromGo, "/api/v1/plugins/probe/enabled", one.body)
			got := putJSON(t, p.fromRust, "/api/v1/plugins/probe/enabled", one.body)
			sameRecorded(t, "PUT /api/v1/plugins/probe/enabled: "+one.what, want, got)
			if want.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
			}
		})
	}
}

// TestTheRustApiRefusesToRemoveAPluginThatIsOn: a plugin the site runs stays,
// and the refusal says what to do first. Off, it is removed with its directory.
func TestTheRustApiRefusesToRemoveAPluginThatIsOn(t *testing.T) {
	seed := func(t *testing.T, root string) {
		writePlugin(t, root, "probe", "1.0.0")
	}
	p := newPairLike(t, 1, seed)

	want := call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/probe/enabled", map[string]any{"enabled": true})
	got := call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/probe/enabled", map[string]any{"enabled": true})
	sameRecorded(t, "PUT /api/v1/plugins/probe/enabled", want, got)
	if want.Code != http.StatusOK {
		t.Fatalf("turning it on: %d %s", want.Code, want.Body)
	}

	want = call(t, p.fromGo, http.MethodDelete, "/api/v1/plugins/probe", nil)
	got = call(t, p.fromRust, http.MethodDelete, "/api/v1/plugins/probe", nil)
	sameRecorded(t, "DELETE /api/v1/plugins/probe while on", want, got)
	if want.Code != http.StatusConflict {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusConflict, want.Body)
	}
	if want.Body.String() != `{"error":{"code":"conflict","message":"the plugin is turned on; turn it off before removing it"}}`+"\n" {
		t.Fatalf("the refusal says what to do first: %s", want.Body)
	}

	want = call(t, p.fromGo, http.MethodPut, "/api/v1/plugins/probe/enabled", map[string]any{"enabled": false})
	got = call(t, p.fromRust, http.MethodPut, "/api/v1/plugins/probe/enabled", map[string]any{"enabled": false})
	sameRecorded(t, "PUT /api/v1/plugins/probe/enabled off", want, got)

	want = call(t, p.fromGo, http.MethodDelete, "/api/v1/plugins/probe", nil)
	got = call(t, p.fromRust, http.MethodDelete, "/api/v1/plugins/probe", nil)
	sameRecorded(t, "DELETE /api/v1/plugins/probe", want, got)
	if want.Code != http.StatusNoContent {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNoContent, want.Body)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, "plugins", "probe")); !os.IsNotExist(err) {
			t.Fatalf("%s: the plugin's directory is still there", root)
		}
	}

	// And one that is not there at all is a 404, said the same way.
	want = call(t, p.fromGo, http.MethodDelete, "/api/v1/plugins/probe", nil)
	got = call(t, p.fromRust, http.MethodDelete, "/api/v1/plugins/probe", nil)
	sameRecorded(t, "DELETE /api/v1/plugins/probe twice", want, got)
	if want.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusNotFound, want.Body)
	}
}

// sendJSON sends a body as written, so that a refusal can be compared about a
// document neither side would have built from a map. `send` marshals its
// argument, which cannot produce a body of the wrong shape.
func sendJSON(t *testing.T, h http.Handler, method, path, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

func putJSON(t *testing.T, h http.Handler, path, body string) *httptest.ResponseRecorder {
	t.Helper()
	return sendJSON(t, h, http.MethodPut, path, body)
}
