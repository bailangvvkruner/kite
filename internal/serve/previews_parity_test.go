package serve_test

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A theme, or a setting, is tried on the whole site before anything is saved:
// the preview's pages link to each other rather than to the site, and the site
// itself goes on as it was.
//
// The side that matters is that the second implementation draws the same site:
// its own arbitrary address is the only difference, so every page is compared
// with the address it was drawn for taken out.
func TestTheRustPreviewDrawsTheWholeSiteAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 7)
	handler := newServer(t, root, serve.Options{Admin: true}).Handler()
	origin := origin(t, rustImpl(t, root))

	trial := map[string]any{
		"settings": map[string]any{"accent": "#a3473b", "footer_text": "TRIAL"},
	}
	goPreview := openPreview(t, handler, trial)
	rustPreview := openPreview(t, proxyOf(t, origin), trial)

	for _, path := range []string{
		"", "posts/", "posts/post-01/", "tags/", "tags/go/", "categories/tech/",
		"no/such/page/", "rss.xml",
	} {
		samePreviewPage(t, handler, origin, goPreview, rustPreview, path)
	}

	// Another setting redraws it at the same address, so a screen trying a form
	// does not have to reopen one every change.
	second := map[string]any{
		"settings": map[string]any{"accent": "#46617c", "footer_text": "SECOND"},
	}
	updatePreview(t, handler, goPreview, second)
	updatePreview(t, proxyOf(t, origin), rustPreview, second)
	_, body := samePreviewPage(t, handler, origin, goPreview, rustPreview, "")
	if !bytes.Contains(body, []byte("#46617c")) || !bytes.Contains(body, []byte("SECOND")) {
		t.Fatalf("the second setting did not reach the page: %s", near(body))
	}

	// Closing it takes it away, and answers nothing: the caller wanted it gone,
	// and it is.
	closePreview(t, handler, goPreview)
	closePreview(t, proxyOf(t, origin), rustPreview)
	status, past := samePreviewPage(t, handler, origin, goPreview, rustPreview, "")
	if status != http.StatusNotFound {
		t.Fatalf("a closed preview answered %d, want 404", status)
	}
	if !bytes.Contains(past, []byte("no such preview")) {
		t.Fatalf("a closed preview does not say it is gone: %s", near(past))
	}
}

// A reader that asks what a preview's page is before asking for it gets the
// same answer as one that asks for the page: the headers of that page, and no
// bytes of it.
//
// The length is held to the page as the side that wrote it spells it, because
// a theme's line endings are not a promise (D172): what must agree is that a
// HEAD is the head of that GET.
func TestTheRustPreviewAnswersAHeadAsItAnswersAGet(t *testing.T) {
	root := newProject(t, 7)
	handler := newServer(t, root, serve.Options{Admin: true}).Handler()
	origin := origin(t, rustImpl(t, root))

	trial := map[string]any{}
	goPreview := openPreview(t, handler, trial)
	rustPreview := openPreview(t, proxyOf(t, origin), trial)

	for _, one := range []struct {
		name    string
		handler http.Handler
		page    preview
	}{
		{"Go", handler, goPreview},
		{"child", proxyOf(t, origin), rustPreview},
	} {
		path := one.page.URL + "posts/post-01/"
		_, whole, body := ask(t, one.handler, http.MethodGet, path, nil)
		if len(body) == 0 {
			t.Fatalf("%s: the page itself is empty", one.name)
		}
		status, header, head := ask(t, one.handler, http.MethodHead, path, nil)
		if status != http.StatusOK {
			t.Fatalf("%s: HEAD answered %d", one.name, status)
		}
		if len(head) != 0 {
			t.Fatalf("%s: HEAD answered %d bytes", one.name, len(head))
		}
		for _, name := range []string{"Content-Type", "Cache-Control", "Content-Length"} {
			if gave, gave_ := header.Get(name), whole.Get(name); gave != gave_ {
				t.Fatalf("%s: HEAD says %s is %q, its own GET says %q", one.name, name, gave, gave_)
			}
		}
	}
}

// A theme this server cannot draw is refused in the words the screen shows, and
// the project is left alone either way.
func TestTheRustPreviewRefusesAThemeItCannotDraw(t *testing.T) {
	root := newProject(t, 1)
	handler := newServer(t, root, serve.Options{Admin: true}).Handler()
	origin := origin(t, rustImpl(t, root))

	for _, theme := range []string{"missing", "../escape"} {
		trial := map[string]any{"theme": theme}
		refused := openPreviewRefusal(t, handler, trial)
		child := openPreviewRefusal(t, proxyOf(t, origin), trial)
		if !bytes.Equal(refused, child) {
			t.Fatalf("%s: Go %s, child %s", theme, near(refused), near(child))
		}
		if code := refusalCode(t, child); code != "invalid_request" {
			t.Fatalf("%s: the child answered %q", theme, code)
		}
	}
}

// A preview serves the site's own files too: what an author put in `static/` is
// part of what they are looking at, and a preview that could not show it would
// show them a site they do not have.
func TestTheRustPreviewServesTheSitesFilesAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	fill(t, root, filepath.Join("static", "logo.svg"), "<svg>preview</svg>\n")
	fill(t, root, filepath.Join("static", "fonts", "readme.txt"), "in a folder\n")
	handler := newServer(t, root, serve.Options{Admin: true}).Handler()
	origin := origin(t, rustImpl(t, root))

	trial := map[string]any{}
	goPreview := openPreview(t, handler, trial)
	rustPreview := openPreview(t, proxyOf(t, origin), trial)

	for _, path := range []string{"logo.svg", "fonts/readme.txt", "missing.svg"} {
		status, header, body := ask(t, handler, http.MethodGet, goPreview.URL+path, nil)
		childStatus, childHeader, child := ask(t, proxyOf(t, origin), http.MethodGet,
			rustPreview.URL+path, nil)
		if childStatus != status {
			t.Errorf("%s: the child answered %d, the Go side %d", path, childStatus, status)
		}
		if !bytes.Equal(normalized(rustPreview, child), normalized(goPreview, body)) {
			t.Errorf("%s: the bytes differ (%d against %d)", path, len(child), len(body))
		}
		if given, expect := childHeader.Get("Content-Type"), header.Get("Content-Type"); given != expect {
			t.Errorf("%s: Content-Type is %q, want %q", path, given, expect)
		}
	}
}

// preview is one site being tried, as the caller that opened it sees it.
type preview struct {
	Token string `json:"token"`
	URL   string `json:"url"`
}

// openPreview opens one on a server and insists it is the shape a screen can
// follow, answering where it is.
func openPreview(t *testing.T, handler http.Handler, trial map[string]any) preview {
	t.Helper()
	status, _, body := ask(t, handler, http.MethodPost, "/api/v1/previews", trial)
	if status != http.StatusCreated {
		t.Fatalf("open: status = %d\n%s", status, body)
	}
	var opened preview
	if err := json.Unmarshal(body, &opened); err != nil {
		t.Fatalf("open: %v\n%s", err, body)
	}
	if want := "/api/v1/previews/" + opened.Token + "/"; opened.URL != want {
		t.Fatalf("open: url = %q, want %q", opened.URL, want)
	}
	return opened
}

// openPreviewRefusal opens one that is expected to be turned down, and answers
// what was said.
func openPreviewRefusal(t *testing.T, handler http.Handler, trial map[string]any) []byte {
	t.Helper()
	status, _, body := ask(t, handler, http.MethodPost, "/api/v1/previews", trial)
	if status != http.StatusBadRequest {
		t.Fatalf("open %v: status = %d, want 400\n%s", trial, status, body)
	}
	return body
}

// refusalCode is the API's own word for what a refusal was.
func refusalCode(t *testing.T, body []byte) string {
	t.Helper()
	var said struct {
		Error struct {
			Code string `json:"code"`
		} `json:"error"`
	}
	if err := json.Unmarshal(body, &said); err != nil {
		t.Fatalf("%v\n%s", err, body)
	}
	return said.Error.Code
}

// updatePreview draws an open preview again with another trial.
func updatePreview(t *testing.T, handler http.Handler, one preview, trial map[string]any) {
	t.Helper()
	status, _, body := ask(t, handler, http.MethodPut, "/api/v1/previews/"+one.Token, trial)
	if status != http.StatusOK {
		t.Fatalf("update: status = %d\n%s", status, body)
	}
}

// closePreview forgets one.
func closePreview(t *testing.T, handler http.Handler, one preview) {
	t.Helper()
	status, _, body := ask(t, handler, http.MethodDelete, "/api/v1/previews/"+one.Token, nil)
	if status != http.StatusNoContent {
		t.Fatalf("close: status = %d\n%s", status, body)
	}
	if len(body) != 0 {
		t.Fatalf("close answered %d bytes", len(body))
	}
}

// samePreviewPage answers one page of two previews and insists they agree,
// with the address each was drawn for taken out.
func samePreviewPage(t *testing.T, handler http.Handler, origin string, goPreview, rustPreview preview,
	path string) (int, []byte) {
	t.Helper()

	status, header, body := ask(t, handler, http.MethodGet, goPreview.URL+path, nil)
	childStatus, childHeader, child := ask(t, proxyOf(t, origin), http.MethodGet, rustPreview.URL+path, nil)
	want := normalized(goPreview, body)
	got := normalized(rustPreview, child)
	if childStatus != status {
		t.Errorf("%s: the child answered %d, the Go side %d", path, childStatus, status)
	}
	if !bytes.Equal(got, want) {
		t.Errorf("%s: the answers differ (%d bytes against %d): %s", path,
			len(got), len(want), apart(got, want))
	}
	for _, name := range []string{"Content-Type", "Cache-Control"} {
		if given, expect := childHeader.Get(name), header.Get(name); given != expect {
			t.Errorf("%s: %s is %q, want %q", path, name, given, expect)
		}
	}
	return status, got
}

// normalized is a preview's page with the address it was drawn for taken out,
// so that two previews of the same site at different addresses compare.
func normalized(one preview, body []byte) []byte {
	body = bytes.ReplaceAll(body, []byte(one.URL), []byte("PV/"))
	return bytes.ReplaceAll(body, []byte("\r\n"), []byte("\n"))
}

// ask sends one request to a handler and answers what came back.
func ask(t *testing.T, handler http.Handler, method, path string, body any) (int, http.Header, []byte) {
	t.Helper()
	var sent *bytes.Reader
	switch value := body.(type) {
	case nil:
		sent = bytes.NewReader(nil)
	default:
		encoded, err := json.Marshal(value)
		if err != nil {
			t.Fatalf("%s %s: %v", method, path, err)
		}
		sent = bytes.NewReader(encoded)
	}
	asked := httptest.NewRequest(method, path, sent)
	asked.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, asked)
	return rec.Code, rec.Header(), rec.Body.Bytes()
}

// proxyOf is the child as a handler, so that one comparison can be written once
// for both sides.
func proxyOf(t *testing.T, origin string) http.Handler {
	t.Helper()
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		proxied(t, w, r, origin)
	})
}

// proxied asks the child for the same request and copies the answer back.
func proxied(t *testing.T, w http.ResponseWriter, r *http.Request, origin string) {
	t.Helper()
	asked, err := http.NewRequest(r.Method, origin+r.URL.RequestURI(), r.Body)
	if err != nil {
		t.Fatalf("%s %s: %v", r.Method, r.URL.Path, err)
	}
	for name, values := range r.Header {
		for _, value := range values {
			asked.Header.Add(name, value)
		}
	}
	answer, err := http.DefaultClient.Do(asked)
	if err != nil {
		t.Fatalf("%s %s: %v", r.Method, r.URL.Path, err)
	}
	defer answer.Body.Close()
	for name, values := range answer.Header {
		for _, value := range values {
			w.Header().Add(name, value)
		}
	}
	w.WriteHeader(answer.StatusCode)
	buffer := make([]byte, 32<<10)
	for {
		read, err := answer.Body.Read(buffer)
		if read > 0 {
			_, _ = w.Write(buffer[:read])
		}
		if err != nil {
			return
		}
	}
}
