import fs from "node:fs";

import { defineConfig, devices } from "@playwright/test";

/**
 * browserArgs is what necessarily works on this node, as measured by
 * docker/browsers-preflight.mjs before the suite runs.
 *
 * The measurement exists because guessing did not work. The arm64 node failed
 * all 21 tests with `GPU process launch failed: error_code=1002`; adding
 * `--disable-gpu` changed nothing (the flags reached the command line -- that
 * was verified), and asking the browser `--version` "passed" on the very node
 * whose browser cannot start, because printing a version never creates a GPU
 * process.
 *
 * So the preflight launches the browser for real, once per candidate flag set,
 * until one opens a page, and writes that set here. Outside the image the file
 * does not exist and there is nothing to read -- the suite then runs with the
 * browser as it is, which is how it has always run on a desktop.
 *
 * Falling back silently would be wrong if the file were missing *inside* the
 * image, because then the node is unmeasured and the next failure would be
 * attributed to the code. The Dockerfile runs the preflight in the same stage
 * as the suite, so a missing file there is a broken build, not a desktop.
 */
function browserArgs(): string[] {
  const file = "/tmp/kite-browser-args.json";
  try {
    const measured = JSON.parse(fs.readFileSync(file, "utf8"));
    if (Array.isArray(measured.args)) {
      return measured.args;
    }
  } catch {
    // No measurement: this is not the image.
  }
  return [];
}

/**
 * The studio driven in a browser against a real kite binary, each test on a
 * throwaway site of its own (e2e/site.ts), so tests run in any order and in
 * parallel.
 */
export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/global-setup.ts",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  // S73 measured this on a desktop that was merely busy: 12 passed / 9 failed
  // in parallel, 13 / 8 at four workers, 21 passed with one, and the *known
  // green* binary from the previous session failed 7 in parallel too. The
  // redness was the machine, not the code. A GitHub runner is a 4-core VM
  // that is busy by definition, and without a retry budget a flaky parallel
  // run reports as a broken product. CI gets one retry; local runs keep zero
  // because there a failure should be seen the first time.
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"], ["html", { open: "never" }]],
  expect: { timeout: 10_000 },
  use: {
    // The studio speaks the browser's language, and the tests read English.
    locale: "en-US",
    timezoneId: "UTC",
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        // The flags are measured, not guessed.
        //
        // `--no-sandbox` is the one Playwright already passes, and it is in
        // every candidate the preflight tries. What follows it is whatever
        // docker/browsers-preflight.mjs found actually opens a page on this
        // node, read from /tmp/kite-browser-args.json.
        //
        // The measurement exists because the guess was wrong twice. First
        // `--disable-gpu --disable-software-rasterizer` went in on the reading
        // that the suite never wanted a GPU. The flags reached the command
        // line (verified in the stage log, so this was not the S95 mistake of
        // a switch that never arrived) and the browser still died at launch:
        //
        //   ERROR:content/browser/gpu/gpu_process_host.cc:1048]
        //     GPU process launch failed: error_code=1002
        //   FATAL:gpu_data_manager_impl_private.cc:417] GPU process isn't
        //     usable. Goodbye.
        //   [pid=2843][err] Received signal 11 SEGV_MAPERR 000000000000
        //
        // error_code=1002 is the platform refusing to create a process, and
        // `--disable-gpu` does not stop Chromium *asking* for one -- the GPU
        // process is still launched and still fails. Then a second check asked
        // the browser `--version`, which passed on the very node that cannot
        // start a browser, because printing a version never creates a GPU
        // process. Both checks were of the same kind: they asked a question the
        // browser could answer without doing the thing that breaks.
        //
        // So the preflight now launches the browser for real and opens a page,
        // once per candidate flag set, and the suite uses whichever set did.
        // On a desktop there is no measurement file and this is empty, which is
        // how these tests have always run there.
        launchOptions: {
          args: browserArgs(),
        },
      },
    },
  ],
});
