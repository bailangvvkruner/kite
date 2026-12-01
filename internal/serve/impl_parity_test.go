package serve_test

import (
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"os"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/api"
	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/serve"
)

// The API is being rewritten in Rust one route at a time, and --impl=rust makes
// this server hand it over to a Rust binary it starts itself. Two things are
// worth proving about that arrangement, and neither of them is "the answers are
// the same": the answers are deliberately not the same yet, because the Rust
// side has nothing behind its routes.

// Everything the Go side refuses on its own -- an unknown path, a verb a route
// does not take -- is refused exactly as before, in the same bytes. The flag
// has to change who answers the API and nothing else, or a bug in the handover
// shows up as a 404 somewhere unrelated.
func TestTheRustApiChangesNothingButWhoAnswers(t *testing.T) {
	root := newProject(t, 1)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, ask := range []struct{ method, path string }{
		{http.MethodGet, "/api/v1/nope"},
		{http.MethodGet, "/api/v1/contents/a/b/c"},
		{http.MethodPost, "/api/v1/"},
		// A route that exists under other verbs only: the mux answers 405
		// here, before either implementation is involved.
		{http.MethodPost, "/api/v1/site"},
		{http.MethodGet, "/api/v1/auth/login"},
		{http.MethodDelete, "/api/v1/contents"},
		// A catch-all pattern, asked for the path above it.
		{http.MethodGet, "/api/v1/previews/token"},
		// A route whose last segment is empty. A wildcard matches a non-empty
		// segment, so `/contents/` is not `/contents/{id}` with an id of nothing:
		// it is no route at all, and answers the router's own refusal. This is
		// the one place where the two routers could disagree without either
		// handler being wrong -- a term whose name holds a slash made the path
		// shape worth asking about.
		{http.MethodGet, "/api/v1/contents/"},
		{http.MethodGet, "/api/v1/taxonomies/tags/terms/"},
		{http.MethodPut, "/api/v1/taxonomies/tags/terms/"},
		// Not the API at all.
		{http.MethodGet, "/nope"},
		{http.MethodGet, "/admin/index.html"},
	} {
		t.Run(ask.method+" "+ask.path, func(t *testing.T) {
			want := call(t, fromGo, ask.method, ask.path, nil)
			got := call(t, fromRust, ask.method, ask.path, nil)

			if want.Code != got.Code {
				t.Fatalf("status: without the flag %d, with it %d", want.Code, got.Code)
			}
			for _, header := range []string{"Content-Type", "Cache-Control", "Location"} {
				if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
					t.Fatalf("%s: without the flag %q, with it %q", header, a, b)
				}
			}
			if a, b := want.Body.String(), got.Body.String(); a != b {
				t.Fatalf("body differs\n  without: %s\n  with:    %s", a, b)
			}
		})
	}
}

// A route the Rust side has a name for but no handler behind says so, in as
// many words -- and says which request it was, which is what proves the request
// arrived whole: the prefix, the verb and the path all had to survive the hop.
//
// It is a 501 rather than a 404 so that the studio can tell "this server is
// unfinished" from "your URL is wrong", and so that a half-finished migration
// is never mistaken for a working one.
//
// It was a list of routes and is now a check that there is nothing left to list:
// every route in the table is answered, so a 501 anywhere is a route this side
// has a name for and no handler behind. The reads are asked for real, which is
// what proves it rather than a list that could fall behind; the writes have
// tests of their own, since asking every one of them would change the project
// they were asked about.
func TestTheRustApiAnswersEveryRouteItHasANameFor(t *testing.T) {
	root := newProject(t, 1)
	rust := rustImplWriting(t, root, true)
	handler := newServer(t, root, serve.Options{
		Admin: true, Write: true, APIUpstream: rust,
	}).Handler()

	// A route's parameters are filled with values a project that has none of
	// them still answers about: an id nobody has is a 404, and a theme nobody
	// installed is one too. What is being asked is whether the handler is
	// there, not whether the thing named exists.
	filled := strings.NewReplacer(
		"{id}", "01J8KQ2P3R4S5T6V7W8X9YZQ99",
		"{name}", "a.png",
		"{taxonomy}", "tags",
		"{term}", "Go",
		"{token}", "t",
		"{*path}", "index.html",
		"{kind}", "theme",
		"{...}", "",
	).Replace

	asked := 0
	srv := api.New(api.Options{Site: func() api.View { return api.View{} }})
	for _, route := range srv.Routes() {
		method, path, ok := strings.Cut(route, " ")
		if !ok || method != http.MethodGet {
			continue
		}
		if path == api.OpenAPIPath {
			continue // the document itself, asked about below
		}
		// A route names its parameters with braces; the filler above is what
		// makes it an address.
		target := api.Prefix + filled(path)
		got := call(t, handler, method, target, nil)
		asked++
		if got.Code == http.StatusNotImplemented {
			t.Fatalf("%s is answered with %d: %s", route, got.Code, got.Body)
		}
	}
	if asked == 0 {
		t.Fatal("the table names no route to ask")
	}

	// And the document, which is the one answer built from the table rather
	// than written by hand.
	got := call(t, handler, http.MethodGet, api.Prefix+api.OpenAPIPath, nil)
	if got.Code != http.StatusOK {
		t.Fatalf("the description: %d %s", got.Code, got.Body)
	}
}

// The door moves with the route: once an implementation stands behind the
// proxy, the sessions it signs are the sessions the whole server honours, so a
// request is stopped by the side that holds the account rather than by the frame
// in front of it, which would only be guessing at a copy that has moved on.
//
// What does not move is that a route is not a way around the door: the check
// happens before the routing, on the side that answers.
func TestTheRustApiIsStillBehindTheGoDoor(t *testing.T) {
	root := newProject(t, 1)
	// The password first, because the door on the other side of the proxy is that
	// file, read when the implementation starts.
	account, err := auth.SetPassword(root, "admin", "correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	rust := rustImpl(t, root)
	handler := newServer(t, root, serve.Options{
		Admin: true, Auth: auth.New(account), APIUpstream: rust,
	}).Handler()

	got := call(t, handler, http.MethodGet, "/api/v1/site", nil)
	if got.Code != http.StatusUnauthorized {
		t.Fatalf("an unauthenticated caller got %d, want %d", got.Code, http.StatusUnauthorized)
	}
	if body := got.Body.String(); strings.Contains(body, "not ported") {
		t.Fatalf("the request reached the rust implementation: %s", body)
	}
}

// A write that landed is a write the next read has to see, even though the
// write happened in another process: the index behind every read is this
// server's, and the handlers that lived here used to refresh before answering.
//
// This is the sequence the studio performs after every save -- create, then ask
// what was created -- so a front that refreshed on its own schedule would leave
// the editor looking at "no such content" a moment after it saved the post.
func TestTheRustApiWritesSomethingTheFrontCanReadAtOnce(t *testing.T) {
	root := newProject(t, 1)
	rust := rustImplWriting(t, root, true)
	handler := newServer(t, root, serve.Options{Admin: true, Write: true, APIUpstream: rust}).Handler()

	// A read first, because the question is what the process that answered it
	// can see afterwards: an index opened before a write is the handle that a
	// reader which never looks at the file again would keep answering from.
	if listed := call(t, handler, http.MethodGet, "/api/v1/contents", nil); listed.Code != http.StatusOK {
		t.Fatalf("the first list got %d: %s", listed.Code, listed.Body)
	}

	created := call(t, handler, http.MethodPost, "/api/v1/contents", map[string]string{
		"kind": "post", "title": "Read me back", "status": "draft", "body": "x",
	})
	if created.Code != http.StatusCreated {
		t.Fatalf("a create got %d: %s", created.Code, created.Body)
	}
	var item struct {
		ID string `json:"id"`
	}
	if err := json.Unmarshal(created.Body.Bytes(), &item); err != nil {
		t.Fatal(err)
	}

	got := call(t, handler, http.MethodGet, "/api/v1/contents/"+item.ID, nil)
	if got.Code != http.StatusOK {
		t.Fatalf("a read straight after the write got %d: %s", got.Code, got.Body)
	}
	if body := got.Body.String(); !strings.Contains(body, `"title":"Read me back"`) {
		t.Fatalf("the item read back is %s", body)
	}
}

// rustImpl starts the Rust implementation, or skips. It is a child process and
// not a handler because the point is that the two are separate programs: a
// shared handler would prove nothing about the way they talk.
func rustImpl(t *testing.T, dir string) *url.URL {
	t.Helper()
	return rustImplWriting(t, dir, false)
}

// rustImplWriting is rustImpl for a server that does or does not take writes,
// which is a fact `/site` reports and a client acts on.
func rustImplWriting(t *testing.T, dir string, writable bool) *url.URL {
	t.Helper()
	return rustImplOn(t, dir, "127.0.0.1", writable)
}

// rustImplOn is rustImplWriting on an address of the caller's choosing: whether
// a studio needs an account, and whether it may answer at all, are decided from
// where it can be reached, so a comparison of that has to be able to start the
// two implementations somewhere other than the loopback. The child says where
// to connect, which is not the address it was asked to listen on.
func rustImplOn(t *testing.T, dir, addr string, writable bool) *url.URL {
	t.Helper()
	bin := os.Getenv("KITE_RUST_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_BIN=rust/target/debug/kite to compare implementations")
	}
	// Started in the project, not in a scratch directory: it reads the project
	// it is asked about, so a child that cannot open one cannot answer either.
	base, stop, err := serve.StartImplOn(context.Background(), bin, dir, addr, writable, true, quietLog())
	if err != nil {
		t.Fatalf("start the rust implementation: %v", err)
	}
	t.Cleanup(stop)
	return base
}

func quietLog() *slog.Logger {
	return slog.New(slog.NewTextHandler(io.Discard, nil))
}
