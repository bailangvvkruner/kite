// Package api serves the read model over HTTP.
//
// The admin has no private channel into the core: it calls the same endpoints
// a third-party client would. That costs a little — admin-only features have
// to be designed as public API too — and buys the guarantee that anything the
// admin can do, a script or another front end can also do.
package api

import (
	"log/slog"
	"net/http"
	"net/http/httputil"
	"net/url"

	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/setup"
)

// Prefix is where the API is mounted. It is versioned in the path so that a
// breaking change can be introduced alongside, never in place.
const Prefix = "/api/v1"

// Options configures a server.
type Options struct {
	Site   SiteSource
	Logger *slog.Logger

	// Auth decides who may call. A guard with no account behind it is an
	// open server, which is what a local preview of a project that has never
	// had a password is.
	Auth *auth.Guard

	// Setup is the first run this server is in the middle of, and nil for
	// every server that is not: one with an account, and a local preview
	// where an open studio is nobody else's business.
	Setup *setup.Flow

	// Account changes the account and profile of the person using the
	// studio. Nil leaves them as they are, and the endpoints that would
	// change them answer that this server cannot.
	Account *auth.Keeper

	// Upstream answers this API's routes instead of this program.
	//
	// It exists for one reason: the API is being rewritten in Rust one route
	// at a time, and a rewrite that lands all at once is a rewrite nobody can
	// review. While it is set, this program keeps everything a caller cannot
	// see it owns -- who is asking, the cross-origin check, the error shape --
	// and hands the answer to the implementation that has it.
	//
	// Nil on every normal start.
	Upstream *url.URL
}

// Server answers API requests.
type Server struct {
	src    SiteSource
	log    *slog.Logger
	auth   *auth.Guard
	setup  *setup.Flow
	keeper *auth.Keeper

	// forward is where a request goes when another implementation owns the
	// handler. Nil is the normal case, and is read-only after New.
	forward http.HandlerFunc
}

// Routes lists the endpoints this server registers, for tests that check the
// published description against what is actually served.
func (s *Server) Routes() []string {
	out := make([]string, 0, len(s.routes()))
	for _, rt := range s.routes() {
		out = append(out, rt.Method+" "+rt.Path)
	}
	return out
}

// New returns a server reading through src.
func New(opts Options) *Server {
	log := opts.Logger
	if log == nil {
		log = discardLogger()
	}
	guard := opts.Auth
	if guard == nil {
		// An open server still gets a guard, because the cross-origin check
		// is not about who is calling: a page on the internet can post to a
		// server listening on localhost, and an admin with no password is
		// exactly the one that would do as it was told.
		guard = auth.New(nil)
	}
	return &Server{
		src:     opts.Site,
		log:     log,
		auth:    guard,
		setup:   opts.Setup,
		keeper:  opts.Account,
		forward: newForward(opts.Upstream, opts.Site, log),
	}
}

// Handler returns the API's own routes, addressed without [Prefix].
//
// The routes live on a mux of their own so that the prefix is stripped before
// matching. Putting them on a shared mux next to the site's catch-all would
// let the catch-all answer first, and every API request that missed would come
// back as one of the site's HTML pages.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()

	// Patterns carry their method, so a write gets 405 from the router rather
	// than from a handler that remembered to check.
	for _, rt := range s.routes() {
		mux.HandleFunc(rt.Method+" "+rt.Path, rt.Handler)
	}

	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		// Who is asking is settled before the router is consulted, so that a
		// caller with no session cannot learn which endpoints exist by
		// reading which ones answer 404.
		if !s.allow(w, r) {
			return
		}

		// An empty pattern means the router itself matched nothing, so no
		// handler of ours will run and whatever is written is the router's
		// own refusal. Anything else is a handler's answer and must reach the
		// client untouched: a handler's "no such content" is not the router's
		// "no such endpoint".
		if _, pattern := mux.Handler(r); pattern == "" {
			mux.ServeHTTP(&jsonErrors{ResponseWriter: w, req: r}, r)
			return
		}
		mux.ServeHTTP(w, r)
	})
}

// jsonErrors restates the router's own plain-text refusals in the API's error
// shape.
//
// A catch-all route would be the obvious way to do this, but a catch-all
// matches every method, which takes away the router's chance to distinguish
// "this endpoint does not exist" from "this endpoint is read-only" -- exactly
// the distinction a client needs when writes arrive alongside reads.
type jsonErrors struct {
	http.ResponseWriter
	req     *http.Request
	replied bool
}

func (w *jsonErrors) WriteHeader(status int) {
	switch status {
	case http.StatusNotFound:
		w.replied = true
		fail(w.ResponseWriter, status, CodeNotFound, "no such endpoint: "+Prefix+w.req.URL.Path)
	case http.StatusMethodNotAllowed:
		w.replied = true
		fail(w.ResponseWriter, status, CodeInvalidRequest,
			w.req.Method+" is not allowed on "+Prefix+w.req.URL.Path)
	default:
		w.ResponseWriter.WriteHeader(status)
	}
}

// Write drops the router's own message once this wrapper has answered.
func (w *jsonErrors) Write(b []byte) (int, error) {
	if w.replied {
		return len(b), nil
	}
	return w.ResponseWriter.Write(b)
}

// Mount registers the API under [Prefix] on an existing mux.
func (s *Server) Mount(mux *http.ServeMux) {
	mux.Handle(Prefix+"/", http.StripPrefix(Prefix, s.Handler()))
}

// route is one endpoint.
type route struct {
	Method  string
	Path    string
	Handler http.HandlerFunc
}

// routes is the table the router and the OpenAPI document are both built
// from, so that an endpoint cannot exist without being described or be
// described without existing.
func (s *Server) routes() []route {
	routes := []route{
		{http.MethodGet, OpenAPIPath, s.handleOpenAPI},
		{http.MethodGet, "/setup", s.handleSetupState},
		{http.MethodPost, "/setup", s.handleSetup},
		{http.MethodGet, "/auth/session", s.handleSession},
		{http.MethodPost, "/auth/login", s.handleLogin},
		{http.MethodPost, "/auth/logout", s.handleLogout},
		{http.MethodGet, "/account", s.handleAccount},
		{http.MethodPut, "/account/profile", s.handleUpdateProfile},
		{http.MethodGet, "/account/avatar", s.handleAvatar},
		{http.MethodPut, "/account/avatar", s.handleUploadAvatar},
		{http.MethodDelete, "/account/avatar", s.handleRemoveAvatar},
		{http.MethodPut, "/account/credentials", s.handleSetCredentials},
		{http.MethodDelete, "/account/credentials", s.handleRemoveCredentials},
		{http.MethodDelete, "/account/sessions", s.handleEndSessions},
		{http.MethodGet, "/site", s.handleSite},
		{http.MethodPost, "/site/pin", s.handlePin},
		{http.MethodGet, "/content-types", s.handleContentTypes},
		{http.MethodGet, "/publish", s.handlePublishState},
		{http.MethodPost, "/publish", s.handlePublish},
		{http.MethodPost, "/publish/preflight", s.handlePreflight},
		{http.MethodPost, "/publish/push", s.handlePush},
		{http.MethodGet, "/github", s.handleGitHub},
		{http.MethodPut, "/github", s.handleConnectGitHub},
		{http.MethodDelete, "/github", s.handleDisconnectGitHub},
		{http.MethodPost, "/export", s.handleExport},
		{http.MethodGet, "/settings", s.handleSettings},
		{http.MethodPut, "/settings", s.handleUpdateSettings},
		{http.MethodGet, "/contents", s.handleContents},
		{http.MethodPost, "/contents", s.handleCreate},
		{http.MethodGet, "/contents/{id}", s.handleContent},
		{http.MethodPut, "/contents/{id}", s.handleUpdate},
		{http.MethodDelete, "/contents/{id}", s.handleDelete},
		{http.MethodPost, "/contents/{id}/restore", s.handleRestore},
		{http.MethodPost, "/preview", s.handlePreview},
		{http.MethodPost, "/wordcount", s.handleWordCount},
		{http.MethodGet, "/contents/{id}/media", s.handleListMedia},
		{http.MethodPost, "/contents/{id}/media", s.handleUpload},
		{http.MethodPut, "/contents/{id}/media/{name}", s.handleReplaceMedia},
		{http.MethodDelete, "/contents/{id}/media/{name}", s.handleDeleteMedia},
		{http.MethodGet, "/taxonomies", s.handleTaxonomies},
		{http.MethodGet, "/taxonomies/{taxonomy}/terms", s.handleTerms},
		{http.MethodGet, "/taxonomies/{taxonomy}/terms/{term}", s.handleTerm},
		{http.MethodPut, "/taxonomies/{taxonomy}/terms/{term}", s.handleRenameTerm},
		{http.MethodDelete, "/taxonomies/{taxonomy}/terms/{term}", s.handleRemoveTerm},
		{http.MethodPost, "/media", s.handleUploadSiteMedia},
		{http.MethodGet, "/themes", s.handleThemes},
		{http.MethodPost, "/themes", s.handleInstallTheme},
		{http.MethodGet, "/themes/{name}", s.handleTheme},
		{http.MethodDelete, "/themes/{name}", s.handleRemoveTheme},
		{http.MethodGet, "/themes/{name}/screenshot", s.handleThemeScreenshot},
		{http.MethodGet, "/plugins", s.handlePlugins},
		{http.MethodPost, "/plugins", s.handleInstallPlugin},
		{http.MethodGet, "/plugins/{id}", s.handlePlugin},
		{http.MethodDelete, "/plugins/{id}", s.handleRemovePlugin},
		{http.MethodPut, "/plugins/{id}/enabled", s.handleSwitchPlugin},
		{http.MethodGet, "/apps", s.handleApps},
		{http.MethodGet, "/apps/{kind}/{id}", s.handleApp},
		{http.MethodGet, "/apps/{kind}/{id}/screenshot", s.handleAppScreenshot},
		{http.MethodGet, "/apps/{kind}/{id}/icon", s.handleAppIcon},
		{http.MethodPost, "/apps/{kind}/{id}/install", s.handleInstallApp},
		{http.MethodGet, "/apps/{kind}/{id}/update", s.handleUpdatePlan},
		{http.MethodPost, "/apps/{kind}/{id}/update", s.handleUpdateApp},
		{http.MethodPost, "/previews", s.handleOpenPreview},
		{http.MethodPut, "/previews/{token}", s.handleUpdatePreview},
		{http.MethodDelete, "/previews/{token}", s.handleClosePreview},
		{http.MethodGet, "/previews/{token}/{path...}", s.handlePreviewPage},
	}

	// Every route, or none: the flag is a switch between two implementations
	// of the same API, not a mixer. A half-forwarded API would answer some
	// requests from a project this one has loaded and the rest from one the
	// other has, and a caller cannot tell which it got.
	if s.forward != nil {
		for i := range routes {
			routes[i].Handler = s.forward
		}
	}
	return routes
}

// newForward sends a request on to the implementation that owns the handler.
//
// A reverse proxy rather than a second client, so that an answer reaches the
// caller as it was written -- status, headers, body -- instead of being decoded
// and re-encoded by Go and differing in the places nobody looks.
func newForward(upstream *url.URL, src SiteSource, log *slog.Logger) http.HandlerFunc {
	if upstream == nil {
		return nil
	}
	proxy := &httputil.ReverseProxy{
		Rewrite: func(r *httputil.ProxyRequest) {
			// The upstream is addressed at the prefix, because the routes on
			// this side are matched without it.
			r.SetURL(upstream)
			// The host the caller asked for, which is what the implementation
			// behind this proxy has to compare an `Origin` against: the standard
			// library's cross-origin check allows a request when the host inside
			// `Origin` is the host the request was sent to, and `r.Out.Host`
			// below is the proxy's own. Without this the implementation would
			// refuse every browser write the studio makes -- the ones from the
			// studio's own page included -- or, worse, would compare against a
			// string the page can choose.
			//
			// It is a header rather than the `Host` field because the request
			// has to arrive at the proxy's address; nothing a page can set under
			// this name survives `Rewrite`, which strips forwarding headers first.
			if host := r.In.Host; host != "" {
				r.Out.Header.Set("X-Forwarded-Host", host)
			}
			r.Out.Host = upstream.Host
			// The reverse proxy drops X-Forwarded-Proto along with the rest of the
			// forwarding headers, and the implementation behind it decides whether a
			// cookie is Secure from that header alone. Without this, every session
			// this proxy handed on would be a plain one -- a browser on https would
			// then be storing a cookie it should have refused.
			//
			// A header that reached us already says where the visitor is; trusting
			// it costs nothing, since the worst a forged one can do is mark a cookie
			// Secure on a plain connection.
			switch proto := r.In.Header.Get("X-Forwarded-Proto"); {
			case proto != "":
				r.Out.Header.Set("X-Forwarded-Proto", proto)
			case r.In.TLS != nil:
				r.Out.Header.Set("X-Forwarded-Proto", "https")
			default:
				r.Out.Header.Set("X-Forwarded-Proto", "http")
			}
		},
		ModifyResponse: func(resp *http.Response) error {
			// A write that landed is a write this server has not read yet, and
			// the index behind every read is this server's. The Go handlers
			// refresh before answering (see [View.Refresh]); a handler that lives
			// in another process cannot, so the frame does it on the way back.
			// Without this, a create followed at once by a read answers "no such
			// content" -- which is exactly what the studio does after a save.
			if isWrite(resp.Request.Method) && resp.StatusCode < http.StatusMultipleChoices {
				if refresh := src().Refresh; refresh != nil {
					if err := refresh(resp.Request.Context()); err != nil {
						log.Error("refresh after forwarded write failed", "err", err)
					}
				}
			}
			return nil
		},
		ErrorHandler: func(w http.ResponseWriter, r *http.Request, err error) {
			log.Error("upstream did not answer", "url", r.URL.String(), "err", err)
			fail(w, http.StatusBadGateway, CodeInternal, "the implementation of this endpoint is not answering")
		},
	}
	return proxy.ServeHTTP
}

// isWrite reports whether a method changes the project, which is when the read
// model has to be brought up to date before the next question is answered.
func isWrite(method string) bool {
	switch method {
	case http.MethodGet, http.MethodHead, http.MethodOptions:
		return false
	}
	return true
}
