package cli

// `kite ping` told two binaries apart by what they put on the wire, not by
// what they print: the printed line is a sentence a service wrote, and the
// call is the thing the service acts on. So each side is run against a
// listener that records the request body, and the bodies are compared byte
// for byte -- a `<params>` around every `<param>` instead of one around all
// of them is a call a reader would have taken as two siblings, and a line in
// the report would not have shown it.
//
// The answers are canned here rather than fetched, which is what makes the
// reading side comparable at all: an update service is somebody else's
// server, and whether it is up is not a fact about this port.

import (
	"io"
	"net/http"
	"net/http/httptest"
	"regexp"
	"strings"
	"testing"
)

// pingerProject is a site with one update service and a feed to name.
func pingerProject(t *testing.T, endpoint string) string {
	t.Helper()
	root := t.TempDir()
	putFile(t, root, "kite.yaml",
		"site:\n  title: Vane & Co\n  baseURL: https://example.com\nbuild:\n  feed: true\n"+
			"publish:\n  ping:\n    - "+endpoint+"\n")
	return root
}

// heard runs one binary against a listening service and returns what the
// service was sent, and what the binary printed.
func heard(t *testing.T, bin, root, answer string, args ...string) (request, result) {
	t.Helper()

	var got request
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, err := io.ReadAll(r.Body)
		if err != nil {
			t.Errorf("reading the ping: %v", err)
		}
		got = request{
			method: r.Method,
			ctype:  r.Header.Get("Content-Type"),
			body:   string(body),
		}
		w.Header().Set("Content-Type", "text/xml")
		_, _ = io.WriteString(w, answer)
	}))
	defer server.Close()

	// The endpoint in kite.yaml is the server's address, so the project has to
	// be written once the server knows where it listens.
	putFile(t, root, "kite.yaml",
		"site:\n  title: Vane & Co\n  baseURL: https://example.com\nbuild:\n  feed: true\n"+
			"publish:\n  ping:\n    - "+server.URL+"/\n")

	return got, runInProject(t, bin, root, args...)
}

// request is what a service heard: the three things a ping is judged by.
type request struct {
	method string
	ctype  string
	body   string
}

func TestPingParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	// The answer a service gives when it took the ping, and the one it gives
	// when it did not. Both are XML-RPC the Go side reads, so the printed line
	// and the exit code come from the same code path on both sides.
	const tookIt = `<?xml version="1.0"?><methodResponse><params><param><value><struct>` +
		`<member><name>flerror</name><value><boolean>0</boolean></value></member>` +
		`<member><name>message</name><value>Thanks for the ping.</value></member>` +
		`</struct></value></param></params></methodResponse>`
	const refused = `<?xml version="1.0"?><methodResponse><params><param><value><struct>` +
		`<member><name>flerror</name><value><boolean>1</boolean></value></member>` +
		`<member><name>message</name><value>Your site is not indexed.</value></member>` +
		`</struct></value></param></params></methodResponse>`
	const fault = `<?xml version="1.0"?><methodResponse><fault><value><struct>` +
		`<member><name>faultCode</name><value><int>4</int></value></member>` +
		`<member><name>faultString</name><value>Too many pings.</value></member>` +
		`</struct></value></fault></methodResponse>`

	cases := []struct {
		name   string
		answer string
		args   []string
	}{
		{"took the ping", tookIt, nil},
		{"took the ping, as json", tookIt, []string{"-j"}},
		{"refused the ping", refused, nil},
		{"refused the ping, as json", refused, []string{"-j"}},
		{"a fault", fault, nil},
		{"a fault, as json", fault, []string{"-j"}},
	}

	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			// The address a service is reached at differs between the two runs,
			// so each project is written for its own listener and the addresses
			// are taken out of what is compared. What is left is the call.
			goRoot := t.TempDir()
			rustRoot := t.TempDir()

			goReq, goRes := heard(t, goBin, goRoot, c.answer, append([]string{"ping"}, c.args...)...)
			rustReq, rustRes := heard(t, rustBin, rustRoot, c.answer, append([]string{"ping"}, c.args...)...)

			if rustReq.method != goReq.method {
				t.Errorf("method: rust %q, go %q", rustReq.method, goReq.method)
			}
			if rustReq.ctype != goReq.ctype {
				t.Errorf("content type: rust %q, go %q", rustReq.ctype, goReq.ctype)
			}
			// The user agent names the version, which is stamped differently in
			// a dev build; the shape is what the service reads.
			if a, b := shape(rustReq.body), shape(goReq.body); a != b {
				t.Errorf("the call differs\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}

			if rustRes.exit != goRes.exit {
				t.Errorf("exit code: rust %d, go %d\nstderr: %s\n%s",
					rustRes.exit, goRes.exit, rustRes.stderr, goRes.stderr)
			}
			// The endpoint is the listener's address and the two runs have two
			// listeners, so it is the one thing spelled out of the report.
			if a, b := withoutURLs(rustRes.stdout), withoutURLs(goRes.stdout); a != b {
				t.Errorf("stdout differs\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
			if a, b := withoutURLs(rustRes.stderr), withoutURLs(goRes.stderr); a != b {
				t.Errorf("stderr differs\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
		})
	}
}

// shape is the call with the address of the listener taken out, since the two
// runs listen on two ports.
func shape(body string) string {
	lines := strings.Split(body, "\n")
	for i, line := range lines {
		for _, part := range strings.Split(line, "<string>")[1:] {
			if at := strings.Index(part, "</string>"); at >= 0 {
				value := part[:at]
				if strings.HasPrefix(value, "http://127.0.0.1:") {
					lines[i] = strings.ReplaceAll(lines[i], value, "<listener>")
				}
			}
		}
	}
	return strings.Join(lines, "\n")
}

// withoutURLs takes the listener's address out of a report, wherever it was
// said. The two runs listen on two ports, and a port is not a fact about this
// port.
func withoutURLs(text string) string {
	var out []string
	for _, line := range strings.Split(text, "\n") {
		out = append(out, listenerToken.ReplaceAllString(line, "<listener>"))
	}
	return strings.Join(out, "\n")
}

// listenerToken matches the whole address a test listener answers at, and no
// more: the endpoint's path is part of the report, and only the address is the
// test's own.
var listenerToken = regexp.MustCompile(`http://127\.0\.0\.1:[0-9]+`)

func TestPingSaysNothingToPing(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	for _, json := range []bool{false, true} {
		root := t.TempDir()
		putFile(t, root, "kite.yaml", "site:\n  title: Vane\n  baseURL: https://example.com\npublish:\n  ping: []\n")

		args := []string{"ping"}
		if json {
			args = append(args, "-j")
		}
		got := runInProject(t, rustBin, root, args...)
		want := runInProject(t, goBin, root, args...)

		if got.exit != want.exit {
			t.Errorf("json=%v exit: rust %d, go %d", json, got.exit, want.exit)
		}
		if got.stdout != want.stdout {
			t.Errorf("json=%v stdout\n--- go ---\n%s\n--- rust ---\n%s", json, want.stdout, got.stdout)
		}
		if got.stderr != want.stderr {
			t.Errorf("json=%v stderr\n--- go ---\n%s\n--- rust ---\n%s", json, want.stderr, got.stderr)
		}
	}
}

func TestPingRefusesASiteWithNoAddress(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	for _, json := range []bool{false, true} {
		root := t.TempDir()
		putFile(t, root, "kite.yaml", "site:\n  title: Vane\npublish:\n  ping:\n    - http://127.0.0.1:1/\n")

		args := []string{"ping"}
		if json {
			args = append(args, "-j")
		}
		got := runInProject(t, rustBin, root, args...)
		want := runInProject(t, goBin, root, args...)

		if got.exit != want.exit || got.stdout != want.stdout || got.stderr != want.stderr {
			t.Errorf("json=%v\n--- go (exit %d) ---\n%s%s\n--- rust (exit %d) ---\n%s%s",
				json, want.exit, want.stdout, want.stderr, got.exit, got.stdout, got.stderr)
		}
	}
}

func TestPingWithoutAFeedIsAPlainCall(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	var bodies []string
	for _, bin := range []string{goBin, rustBin} {
		root := t.TempDir()
		var got request
		server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			body, _ := io.ReadAll(r.Body)
			got = request{method: r.Method, ctype: r.Header.Get("Content-Type"), body: string(body)}
			_, _ = io.WriteString(w, `<?xml version="1.0"?><methodResponse><params><param><value>`+
				`<struct><member><name>flerror</name><value><boolean>0</boolean></value></member>`+
				`<member><name>message</name><value>Thanks for the ping.</value></member>`+
				`</struct></value></param></params></methodResponse>`)
		}))
		putFile(t, root, "kite.yaml",
			"site:\n  title: Vane\n  baseURL: https://example.com\nbuild:\n  feed: false\n"+
				"publish:\n  ping:\n    - "+server.URL+"/\n")
		runInProject(t, bin, root, "ping")
		server.Close()
		bodies = append(bodies, shape(got.body))
	}

	if bodies[0] != bodies[1] {
		t.Errorf("the plain call differs\n--- go ---\n%s\n--- rust ---\n%s", bodies[0], bodies[1])
	}
	// And it is the plain one: no feed to name.
	if strings.Contains(bodies[1], "extendedPing") {
		t.Errorf("a site with no feed was pinged with extendedPing:\n%s", bodies[1])
	}
}
