package cli

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/url"
	"os"
	"os/exec"
	"os/signal"
	"runtime"
	"strings"
	"syscall"
	"time"

	"github.com/spf13/cobra"

	"github.com/kite-plus/kite/internal/api"
	"github.com/kite-plus/kite/internal/auth"
	"github.com/kite-plus/kite/internal/project"
	"github.com/kite-plus/kite/internal/serve"
	"github.com/kite-plus/kite/internal/site"
	"github.com/kite-plus/kite/web"
)

func newServeCmd() *cobra.Command {
	return serveCommand(commandShape{
		use:   "serve",
		short: "Serve the site over HTTP, rendering each request from the files",
		long: "Pages are rendered on demand from the same content, the same\n" +
			"templates and the same resolver a build uses, so what is served is\n" +
			"what would be published.",
		defaultWatch:  true,
		defaultReload: true,
		open:          false,
	})
}

func newRunCmd() *cobra.Command {
	return serveCommand(commandShape{
		use:   "run",
		short: "Start writing: serve the site and open it in a browser",
		long: "The shortest path from a checkout to a page on screen. Equivalent\n" +
			"to serve with drafts included and a browser opened.",
		defaultWatch:  true,
		defaultReload: true,
		defaultDrafts: true,
		defaultAdmin:  true,
		defaultWrite:  true,
		open:          true,
		create:        true,
	})
}

type commandShape struct {
	use, short, long string
	defaultWatch     bool
	defaultReload    bool
	defaultDrafts    bool
	defaultAdmin     bool
	defaultWrite     bool
	open             bool

	// create offers to start a site in an empty folder rather than refusing
	// to serve one that is not there.
	create bool
}

func serveCommand(shape commandShape) *cobra.Command {
	var (
		addr       string
		port       int
		watch      bool
		reload     bool
		drafts     bool
		admin      bool
		write      bool
		cache      bool
		cacheQuery string
		pprof      bool
		open       bool
		quiet      bool
		impl       string
		rustBin    string
	)

	cmd := &cobra.Command{
		Use:   shape.use,
		Short: shape.short,
		Long:  shape.long,
		Args:  cobra.NoArgs,
		RunE: func(cmd *cobra.Command, _ []string) error {
			wd, err := os.Getwd()
			if err != nil {
				return err
			}

			// Ctrl-C should stop the server rather than kill it mid-response.
			ctx, stop := signal.NotifyContext(cmd.Context(), os.Interrupt, syscall.SIGTERM)
			defer stop()

			listenAddr, err := resolveAddr(addr, port)
			if err != nil {
				return err
			}

			level := slog.LevelInfo
			if quiet {
				level = slog.LevelWarn
			}
			log := slog.New(slog.NewTextHandler(cmd.ErrOrStderr(), &slog.HandlerOptions{Level: level}))

			if shape.create {
				started, err := startHere(ctx, cmd, wd, listenAddr, open && admin, admin && write, log)
				if err != nil {
					return err
				}
				// The browser is already on the studio it created the
				// site in, and is not sent a second one.
				open = open && !started
			}

			s, err := site.Open(ctx, wd)
			if err != nil {
				return err
			}
			defer func() { _ = s.Close() }()
			pinNotice(cmd, s.Project.Root)
			releases := releaseChecker()
			releaseNotice(cmd, releases)

			// The account is read once, here, so that the server is handed a
			// decision rather than a file to consult. A change made in the
			// studio reaches the running guard too; one made with this
			// command while the server runs takes effect at the next start.
			account, err := auth.Open(s.Project.Root)
			if err != nil && !errors.Is(err, auth.ErrNoAccount) {
				return err
			}
			guard := auth.New(account)

			upstream, stopImpl, err := implementation(ctx, impl, rustBin, s.Project.Root, write, admin, log)
			if err != nil {
				return err
			}
			defer stopImpl()

			srv, err := serve.New(ctx, s, serve.Options{
				Addr:        listenAddr,
				LiveReload:  reload,
				Watch:       watch,
				Drafts:      drafts,
				Admin:       admin,
				Auth:        guard,
				Write:       write,
				CachePages:  cache,
				CacheQuery:  cacheQuery,
				Pprof:       pprof,
				Releases:    releases,
				APIUpstream: upstream,
				Logger:      log,
			})
			if err != nil {
				return err
			}

			url := displayURL(listenAddr)
			// A site published under a path is served under it.
			if home := s.Resolver.ForHome(s.Config.Site.Language); home != "/" {
				printf(cmd, "\n  %s%s\n\n", url, home)
			} else {
				printf(cmd, "\n  %s\n\n", url)
			}
			if drafts {
				printf(cmd, "  drafts included\n")
			}
			if watch {
				printf(cmd, "  watching for changes\n")
			}
			if admin {
				printf(cmd, "  studio at %s%s/\n", url, web.Path)
				printf(cmd, "  api at %s%s\n", url, api.Prefix)
				if upstream != nil {
					printf(cmd, "  api answered by the rust implementation at %s\n", upstream)
				}
				switch flow := srv.Setup(); {
				case flow.Pending():
					printf(cmd, "  not set up yet: nothing but setup will answer\n")
				case guard.Required():
					printf(cmd, "  sign in as %s\n", guard.User())
				default:
					printf(cmd, "  no password set (kite auth set-password)\n")
				}
				if !write {
					printf(cmd, "  read only\n")
				}
				// Kite terminates no TLS of its own, so a studio anyone can
				// reach is a password crossing the network in the clear
				// unless something in front of it is doing that job.
				if !auth.Loopback(listenAddr) {
					printf(cmd, "  reachable from other machines: put it behind HTTPS\n")
				}
			}
			printf(cmd, "  press ctrl-c to stop\n\n")

			// Printed last so that it is the thing still on screen, because
			// until somebody follows it this server answers nothing else --
			// and because the first browser to arrive is the one that gets
			// the account.
			if srv.Setup().Pending() {
				printf(cmd, "  Finish installing this site in a browser:\n\n")
				printf(cmd, "    %s%s/setup\n\n", url, web.Path)
			}

			if open {
				go openBrowser(ctx, url, log)
			}
			return srv.ListenAndServe(ctx)
		},
	}

	cmd.Flags().StringVar(&addr, "addr", "", "address to listen on (default 127.0.0.1)")
	cmd.Flags().IntVarP(&port, "port", "p", 1717, "port to listen on, or 0 to pick a free one")
	cmd.Flags().BoolVar(&watch, "watch", shape.defaultWatch, "reload when the project changes")
	cmd.Flags().BoolVar(&reload, "live-reload", shape.defaultReload, "refresh open pages after a change")
	cmd.Flags().BoolVar(&drafts, "drafts", shape.defaultDrafts, "include unpublished content")
	cmd.Flags().BoolVar(&admin, "admin", shape.defaultAdmin, "serve the read model API")
	cmd.Flags().BoolVar(&write, "write", shape.defaultWrite, "let the API change the project")
	cmd.Flags().BoolVar(&cache, "cache", false, "keep what a page answered and hand it to the next asking, until a change")
	cmd.Flags().StringVar(&cacheQuery, "cache-query", "strict", `with --cache: "ignore" folds any query into the page's key, "a,b" keeps only those parameters, "strict" keeps only plain asks`)
	cmd.Flags().BoolVar(&pprof, "pprof", false, "serve Go's profilers on 127.0.0.1:6060 — heap, goroutines, CPU — for looking at the heat of the work")
	cmd.Flags().BoolVar(&open, "open", shape.open, "open the site in a browser")
	cmd.Flags().BoolVarP(&quiet, "quiet", "q", false, "only log warnings and errors")
	cmd.Flags().StringVar(&impl, "impl", "go", "who answers the API: \"go\", or \"rust\" to run the rust binary beside this one")
	cmd.Flags().StringVar(&rustBin, "rust-bin", "", "path to the rust kite binary, for --impl=rust")
	return cmd
}

// implementation decides who answers the API: this program, or the Rust one
// started beside it.
//
// The flag exists for the migration described in docs/rust/LLM_HANDOFF.md, and
// is not a product feature: it is how one route at a time is moved out of this
// program while every other route keeps working.
//
// write is passed down because a child that answered `/site` from its own
// defaults would tell the studio a writable site is read-only, and the studio
// believes that answer: it is what draws the editor.
//
// admin goes down with it: the child answers the API this server routes, so it
// mounts the same API whenever this one does. A child started without it
// answers every forwarded request with the site's own 404 page.
func implementation(ctx context.Context, impl, bin, root string, write, admin bool, log *slog.Logger) (*url.URL, func(), error) {
	var none = func() {}
	switch impl {
	case "", "go":
		if bin != "" {
			return nil, none, errors.New("serve: --rust-bin means nothing without --impl=rust")
		}
		return nil, none, nil
	case "rust":
		if bin == "" {
			return nil, none, errors.New("serve: --impl=rust needs --rust-bin=<path to the rust kite binary>")
		}
		base, stop, err := serve.StartImpl(ctx, bin, root, write, admin, log)
		if err != nil {
			return nil, none, err
		}
		return base, stop, nil
	default:
		return nil, none, fmt.Errorf("serve: --impl=%q is neither go nor rust", impl)
	}
}

// startHere creates a site in dir through the browser when dir is an empty
// folder with no site above it, and reports whether it did. Anywhere else it
// leaves the refusal to opening the project, which says what to do.
func startHere(ctx context.Context, cmd *cobra.Command, dir, addr string, open, writable bool, log *slog.Logger) (bool, error) {
	if _, err := project.Open(dir); !errors.Is(err, project.ErrNotFound) {
		return false, nil
	}
	empty, err := emptyFolder(dir)
	if err != nil {
		return false, err
	}
	switch {
	case !empty:
		return false, fmt.Errorf("%w\n\n"+
			"run kite run in an empty folder to create a site there, or kite init here", project.ErrNotFound)
	case !writable:
		return false, fmt.Errorf("%w\n\nrun it with --admin and --write to create a site here", project.ErrNotFound)
	case !auth.Loopback(addr):
		// A site anybody on the network could create is a server anybody
		// could claim; making one is a thing to do on this machine.
		return false, fmt.Errorf("%w\n\nrun kite init here, or create the site on localhost first", project.ErrNotFound)
	}
	if err := firstRun(ctx, cmd, dir, addr, open, log); err != nil {
		return false, err
	}
	return true, nil
}

// resolveAddr turns the address flags into something to listen on, asking the
// operating system for a free port when one was not chosen.
func resolveAddr(addr string, port int) (string, error) {
	if addr != "" {
		if _, _, err := net.SplitHostPort(addr); err != nil {
			return "", fmt.Errorf("serve: invalid --addr %q: %w", addr, err)
		}
		return addr, nil
	}
	if port == 0 {
		l, err := net.Listen("tcp", "127.0.0.1:0")
		if err != nil {
			return "", err
		}
		chosen := l.Addr().String()
		// Closing before the server binds leaves a small race, which is the
		// price of letting the OS choose and is fine for a local preview.
		_ = l.Close()
		return chosen, nil
	}
	return fmt.Sprintf("127.0.0.1:%d", port), nil
}

// displayURL is the address to print, which is not always the one being
// listened on.
//
// 0.0.0.0 and :: mean "every interface", and neither is an address anybody
// can open. A container listens on one of them by necessity, and the line it
// prints is the line somebody is about to click.
func displayURL(addr string) string {
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		return "http://" + addr
	}
	switch host {
	case "", "0.0.0.0", "::":
		host = "localhost"
	}
	return "http://" + net.JoinHostPort(host, port)
}

// openBrowser waits for the server to answer before opening a window, so the
// first thing the author sees is the site rather than a connection error.
func openBrowser(ctx context.Context, url string, log *slog.Logger) {
	deadline := time.Now().Add(5 * time.Second)
	for time.Now().Before(deadline) {
		if ctx.Err() != nil {
			return
		}
		conn, err := net.DialTimeout("tcp", trimScheme(url), 200*time.Millisecond)
		if err == nil {
			_ = conn.Close()
			break
		}
		time.Sleep(50 * time.Millisecond)
	}

	var cmd *exec.Cmd
	switch runtime.GOOS {
	case "darwin":
		cmd = exec.CommandContext(ctx, "open", url)
	case "windows":
		cmd = exec.CommandContext(ctx, "rundll32", "url.dll,FileProtocolHandler", url)
	default:
		cmd = exec.CommandContext(ctx, "xdg-open", url)
	}
	if err := cmd.Start(); err != nil {
		log.Warn("could not open a browser", "url", url, "err", err)
	}
}

func trimScheme(url string) string {
	after, _ := strings.CutPrefix(url, "http://")
	return after
}
