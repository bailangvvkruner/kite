package serve_test

import (
	"bytes"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/serve"
)

// The origin check is the other half of the door: a cookie travels with a
// request whoever caused it, so a session cannot be what decides a write on its
// own. It was the one check the Go side owned that this port had written down as
// an assumption (HANDOFF §7-59), and it is checked here in the shape a caller
// meets it: a real request, to a real implementation, answered in bytes.
//
// The comparison is not "both refuse" but "both say the same thing": a studio
// that read `cross_origin` from one implementation and `unauthorized` from the
// other would draw two different screens for one situation.
//
// Both implementations are asked as the child is reached in production, through
// this server's own forward, which says in `X-Forwarded-Host` which host the
// caller asked for. The Go implementation is asked with that host as its `Host`,
// which is what the same request means to it.

// claimed is both implementations over one project with an account, the child
// this server forwards to, and a session that account signed.
func claimed(t *testing.T, root string) (fromGo http.Handler, child *url.URL, cookie string) {
	t.Helper()
	account, err := auth.SetPassword(root, "admin", "correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	rust := rustImpl(t, root)
	handler := newServer(t, root, serve.Options{Admin: true, Auth: auth.New(account)}).Handler()
	token, _, err := account.Issue(time.Now().UTC(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	return handler, rust, "kite_session=" + token
}

// asForwarded says to the child what this server's forward says: the host the
// caller asked for, beside the address the request was sent to.
func asForwarded(headers map[string]string) map[string]string {
	out := map[string]string{}
	for name, value := range headers {
		out[name] = value
	}
	out["X-Forwarded-Host"] = "example.com"
	return out
}

// childAnswer is the implementation answering for itself: the request is sent to
// its own address, with no forward in between.
func childAnswer(t *testing.T, base *url.URL, method, path string,
	headers map[string]string) *httptest.ResponseRecorder {
	t.Helper()
	status, given, body := fetchRust(t, origin(t, base), path, method, headers)
	rec := httptest.NewRecorder()
	rec.Code = status
	for name, values := range given {
		rec.Header()[name] = values
	}
	_, _ = rec.Body.Write(body)
	return rec
}

// fromWhere is the Go implementation answering a request as a browser makes it:
// it carries the cookie the browser holds, and says where it came from.
func fromWhere(t *testing.T, h http.Handler, method, path, cookie string,
	headers map[string]string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, nil)
	req.Header.Set("Content-Type", "application/json")
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	for name, value := range headers {
		req.Header.Set(name, value)
	}
	// The host the studio's page was loaded from, which is the host inside every
	// `Origin` a browser sends to it.
	req.Host = "example.com"
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// A cross-site write is refused before anybody's state is consulted -- the
// cookie included -- and the refusal says where it came from.
func TestTheRustApiRefusesARequestFromAnotherSiteAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 1)
	fromGo, child, cookie := claimed(t, root)

	for _, ask := range []struct {
		name    string
		method  string
		path    string
		cookie  string
		headers map[string]string
	}{
		// The header every browser has sent since 2023, which is the check that
		// matters: a page on another site posting to this one.
		{"a cross-site save by the fetch metadata header", http.MethodPost, "/api/v1/contents",
			cookie, map[string]string{"Sec-Fetch-Site": "cross-site"}},
		// Another site on the same registrable domain is another site.
		{"a same-site save", http.MethodPost, "/api/v1/contents",
			cookie, map[string]string{"Sec-Fetch-Site": "same-site"}},
		// An older browser, which sends only `Origin`.
		{"a save whose origin is another host", http.MethodPost, "/api/v1/contents",
			cookie, map[string]string{"Origin": "https://evil.example"}},
		// An origin that is not a URL this side can read is not this site either.
		{"a save whose origin cannot be parsed", http.MethodPut, "/api/v1/settings",
			cookie, map[string]string{"Origin": "http://ex%41mple.com"}},
		// The same host on another port is another origin: a port is part of who
		// answers, which is `net/url`'s `Host` and not its hostname.
		{"a save whose origin is this host on another port", http.MethodPost, "/api/v1/contents",
			cookie, map[string]string{"Origin": "https://example.com:8443"}},
		// Signing in is itself a write: a form on another site must not be able
		// to put its own session into somebody's browser.
		{"a cross-site sign-in", http.MethodPost, "/api/v1/auth/login",
			cookie, map[string]string{"Sec-Fetch-Site": "cross-site"}},
		// A cross-site sign-out takes a session away without its owner asking.
		{"a cross-site sign-out", http.MethodPost, "/api/v1/auth/logout",
			cookie, map[string]string{"Sec-Fetch-Site": "cross-site"}},
		// And with no cookie at all the answer is the same, which is what shows
		// the check runs before the session is read.
		{"a cross-site save with no cookie", http.MethodPost, "/api/v1/contents",
			"", map[string]string{"Sec-Fetch-Site": "cross-site"}},
		// A null origin is what a sandboxed frame sends, and it names no host.
		{"a save from a sandboxed frame", http.MethodPost, "/api/v1/contents",
			cookie, map[string]string{"Origin": "null"}},
	} {
		t.Run(ask.name, func(t *testing.T) {
			want := fromWhere(t, fromGo, ask.method, ask.path, ask.cookie, ask.headers)
			if ask.cookie != "" {
				ask.headers["Cookie"] = ask.cookie
			}
			got := childAnswer(t, child, ask.method, ask.path, asForwarded(ask.headers))
			sameRecorded(t, ask.method+" "+ask.path, want, got)
			if want.Code != http.StatusForbidden {
				t.Fatalf("%s: the go side answered %d, so this is not the check",
					ask.path, want.Code)
			}
			if !strings.Contains(want.Body.String(), "cross_origin") {
				t.Fatalf("the go side refused for another reason: %s", want.Body)
			}
		})
	}
}

// A request from this site's own page gets through the origin check, and is
// refused by the next one instead -- which is how a test tells the two apart: the
// refusal that arrives is the one that comes after the check being compared.
func TestTheRustApiLetsThisSiteThroughTheOriginCheckAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 1)
	fromGo, child, cookie := claimed(t, root)

	for _, ask := range []struct {
		name    string
		headers map[string]string
	}{
		// The browser saying this is this site's own request.
		{"a same-origin save", map[string]string{"Sec-Fetch-Site": "same-origin"}},
		// A request the browser made itself, which is the studio's own fetch().
		{"a save the browser made itself", map[string]string{"Sec-Fetch-Site": "none"}},
		// An origin that is this host, which is what an older browser sends.
		{"a save with this host as its origin", map[string]string{"Origin": "https://example.com"}},
		// An origin with no port that names this host, and a scheme this server
		// has never heard of: `net/url` folds the scheme and compares hosts.
		{"a save with an unusual scheme", map[string]string{"Origin": "ftp://example.com"}},
		// Neither header: curl, and every script written against the API.
		{"a save from a script", nil},
	} {
		t.Run(ask.name, func(t *testing.T) {
			want := fromWhere(t, fromGo, http.MethodPost, "/api/v1/contents", cookie, ask.headers)
			headers := asForwarded(ask.headers)
			headers["Cookie"] = cookie
			got := childAnswer(t, child, http.MethodPost, "/api/v1/contents", headers)
			sameRecorded(t, "POST /api/v1/contents", want, got)
			if want.Code == http.StatusForbidden {
				t.Fatalf("the go side refused for where it came from: %s", want.Body)
			}
			// Read-only, which is this server: the handler's own refusal, which
			// is what says the door was opened.
			if !strings.Contains(want.Body.String(), "read_only") {
				t.Fatalf("the go side did not reach the handler: %s", want.Body)
			}
		})
	}

	// A read changes nothing, so a cross-site page is allowed it: refusing one
	// here would take the studio's own pages away, and `GET` is what a page on
	// another site can already do by linking here.
	for _, path := range []string{"/api/v1/contents", "/api/v1/site", "/api/v1/auth/session"} {
		t.Run("a cross-site read "+path, func(t *testing.T) {
			headers := asForwarded(map[string]string{"Sec-Fetch-Site": "cross-site"})
			want := fromWhere(t, fromGo, http.MethodGet, path, "", headers)
			got := childAnswer(t, child, http.MethodGet, path, headers)
			sameRecorded(t, "GET "+path, want, got)
			if strings.Contains(want.Body.String(), "cross_origin") {
				t.Fatalf("the go side refused a read for where it came from: %s", want.Body)
			}
		})
	}
}

// The door runs before the route is decided, so a caller with no session cannot
// learn which endpoints exist by watching which ones are refused for another
// reason. This is the order, asked of both implementations.
func TestTheRustApiAsksWhereARequestCameFromBeforeWhoIsAsking(t *testing.T) {
	root := newProject(t, 1)
	fromGo, child, cookie := claimed(t, root)

	// No cookie, and another site's page behind it: the origin check answers,
	// whichever path was asked for, even one no route of this server matches.
	for _, ask := range []struct{ method, path string }{
		{http.MethodPost, "/api/v1/nope"},
		{http.MethodPost, "/api/v1/contents"},
		// A route that exists under another verb only, which the router would
		// refuse with a 405 of its own.
		{http.MethodPost, "/api/v1/site"},
	} {
		t.Run("another site "+ask.method+" "+ask.path, func(t *testing.T) {
			headers := asForwarded(map[string]string{"Sec-Fetch-Site": "cross-site"})
			want := fromWhere(t, fromGo, ask.method, ask.path, "", headers)
			got := childAnswer(t, child, ask.method, ask.path, headers)
			sameRecorded(t, ask.method+" "+ask.path, want, got)
			if !strings.Contains(want.Body.String(), "cross_origin") {
				t.Fatalf("the go side answered %s, not the origin check", want.Body)
			}
		})
	}

	// From this site with no session, the door is next: a path nobody wrote and a
	// route that exists are told the same thing, which is what keeps the endpoint
	// list out of reach of a caller who may not call anything.
	for _, ask := range []struct{ method, path string }{
		{http.MethodPost, "/api/v1/nope"},
		{http.MethodPost, "/api/v1/contents"},
		{http.MethodPost, "/api/v1/site"},
	} {
		t.Run("this site "+ask.method+" "+ask.path, func(t *testing.T) {
			headers := asForwarded(map[string]string{"Sec-Fetch-Site": "same-origin"})
			want := fromWhere(t, fromGo, ask.method, ask.path, "", headers)
			got := childAnswer(t, child, ask.method, ask.path, headers)
			sameRecorded(t, ask.method+" "+ask.path, want, got)
			if !strings.Contains(want.Body.String(), "unauthorized") {
				t.Fatalf("%s answered %s, want the door", ask.path, want.Body)
			}
		})
	}

	// With a session the router answers last, and it answers differently for a
	// path nobody wrote and a route under another verb: those are the answers of
	// a caller who has already been let in.
	for _, ask := range []struct{ method, path, code string }{
		{http.MethodPost, "/api/v1/nope", "not_found"},
		{http.MethodPost, "/api/v1/site", "invalid_request"},
	} {
		t.Run("signed in "+ask.method+" "+ask.path, func(t *testing.T) {
			headers := asForwarded(map[string]string{"Sec-Fetch-Site": "same-origin"})
			headers["Cookie"] = cookie
			want := fromWhere(t, fromGo, ask.method, ask.path, cookie, headers)
			got := childAnswer(t, child, ask.method, ask.path, headers)
			sameRecorded(t, ask.method+" "+ask.path, want, got)
			if strings.Contains(want.Body.String(), "unauthorized") ||
				strings.Contains(want.Body.String(), "cross_origin") {
				t.Fatalf("a signed-in caller was stopped at a door: %s", want.Body)
			}
			if !strings.Contains(want.Body.String(), ask.code) {
				t.Fatalf("%s answered %s, want %s", ask.path, want.Body, ask.code)
			}
		})
	}
}

// The origin check belongs to the API and to nothing else: a site's own pages may
// be linked to from anywhere, and a page is not a request that changes anything.
//
// What is compared here is that neither side *refuses* a cross-site read of a
// page, and that the Go side and the child answer the same bytes. The headers
// are not compared, and that is a record rather than a covered-up difference:
// the Go side answers a page `Cache-Control: no-store`, while this build answers
// it `no-cache` with an `ETag`, a `Last-Modified` and `Accept-Ranges` -- the
// deviation the user decided on in S45 (D242, HANDOFF §7-100: "deviate at the
// page layer, stay byte-for-byte at the API layer"). Measured on two real
// binaries by `D:\aaa\tmp\page-hdr-cmp.ps1`: `/` is `no-store` / 19,501 bytes on
// the Go side and `no-cache` + `etag` + `last-modified` on this build's, same
// bytes; `/posts/post-00/` is 404 on both and `no-store` on both.
func TestTheRustSiteIsNotBehindTheOriginCheck(t *testing.T) {
	root := newProject(t, 2)
	child := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()

	headers := map[string]string{
		"Sec-Fetch-Site":   "cross-site",
		"Origin":           "https://evil.example",
		"X-Forwarded-Host": "example.com",
	}
	for _, path := range []string{"/", "/posts/post-00/"} {
		t.Run(path, func(t *testing.T) {
			// The bytes are compared as [sameFile] compares them: a theme keeps
			// its own line endings, and the length of an answer is the HTTP
			// server's business rather than the site's.
			asked := httptest.NewRequest(http.MethodGet, path, nil)
			rec := httptest.NewRecorder()
			fromGo.ServeHTTP(rec, asked)
			status, _, body := fetchRust(t, origin(t, child), path, http.MethodGet, headers)
			if status != http.StatusOK {
				t.Fatalf("the child refused %s behind a cross-site page: %d %s",
					path, status, body)
			}
			if rec.Code != http.StatusOK {
				t.Fatalf("the Go side refused %s behind a cross-site page: %d %s",
					path, rec.Code, rec.Body)
			}
			want := bytes.ReplaceAll(rec.Body.Bytes(), []byte("\r\n"), []byte("\n"))
			got := bytes.ReplaceAll(body, []byte("\r\n"), []byte("\n"))
			if !bytes.Equal(got, want) {
				t.Fatalf("%s: the page is not the same page (%d bytes against %d)",
					path, len(got), len(want))
			}
		})
	}
}

// A proxy in front of the implementation says which host the caller asked for,
// because it rewrote `Host` to reach the implementation. Without that the check
// would compare an origin against the proxy's own address, and the answer would
// be that the studio's own saves came from another site.
func TestTheRustApiComparesTheOriginAgainstTheHostTheCallerAskedFor(t *testing.T) {
	root := newProject(t, 1)
	fromGo, child, cookie := claimed(t, root)

	// The same save, with the header and without it. With it the child agrees
	// with the front; without it the child can only compare an origin against
	// the address it was reached at, and refuses. The pair is what the header
	// is for: one answer alone would pass whether or not it is read.
	headers := map[string]string{"Origin": "https://example.com", "Cookie": cookie}
	want := fromWhere(t, fromGo, http.MethodPost, "/api/v1/contents", cookie, headers)
	withHeader := childAnswer(t, child, http.MethodPost, "/api/v1/contents",
		asForwarded(headers))
	sameRecorded(t, "POST /api/v1/contents with the forwarded host", want, withHeader)
	if !strings.Contains(want.Body.String(), "read_only") {
		t.Fatalf("the forwarded save did not reach the handler: %s", want.Body)
	}
	without := childAnswer(t, child, http.MethodPost, "/api/v1/contents", headers)
	if !strings.Contains(without.Body.String(), "cross_origin") {
		t.Fatalf("the child answered %s with no forwarded host, so the header is "+
			"not what lets this request through", without.Body)
	}

	// The header is a claim about the caller, not a way past the check: an origin
	// naming a third site is another site, whatever came beside it.
	headers["Origin"] = "https://evil.example"
	want = fromWhere(t, fromGo, http.MethodPost, "/api/v1/contents", cookie, headers)
	withHeader = childAnswer(t, child, http.MethodPost, "/api/v1/contents", asForwarded(headers))
	sameRecorded(t, "POST /api/v1/contents with the forwarded host", want, withHeader)
	if want.Code != http.StatusForbidden {
		t.Fatalf("a forged origin got through: %d %s", want.Code, want.Body)
	}
}

// This server's forward is the reason the header exists, so the front is checked
// too: a forward that did not send it would leave the child refusing every
// browser write the studio's own page makes.
func TestTheRustApiMatchesTheForwardThisServerSends(t *testing.T) {
	root := newProject(t, 1)
	account, err := auth.SetPassword(root, "admin", "correct horse battery")
	if err != nil {
		t.Fatal(err)
	}
	child := rustImpl(t, root)
	front := newServer(t, root, serve.Options{
		Admin: true, Auth: auth.New(account), APIUpstream: child,
	}).Handler()
	token, _, err := account.Issue(time.Now().UTC(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	cookie := "kite_session=" + token

	// The studio's own save, which is the one a missing header would refuse.
	headers := map[string]string{"Origin": "https://example.com"}
	want := fromWhere(t, front, http.MethodPost, "/api/v1/contents", cookie, headers)
	got := childAnswer(t, child, http.MethodPost, "/api/v1/contents",
		asForwarded(map[string]string{"Origin": "https://example.com", "Cookie": cookie}))
	sameRecorded(t, "POST /api/v1/contents", want, got)
	// The handler's own refusal, which only a request that got past the door
	// can reach -- and `read_only` is this server.
	if !strings.Contains(want.Body.String(), "read_only") {
		t.Fatalf("the forward did not reach a handler: %d %s", want.Code, want.Body)
	}
}
