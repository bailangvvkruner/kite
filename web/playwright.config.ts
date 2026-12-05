import { defineConfig, devices } from "@playwright/test";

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
        // Three flags, and one of them is honest about being a guess.
        //
        // `--no-sandbox` is the one Playwright already passes; it is written out
        // here so every argument can be read in one place.
        //
        // `--disable-gpu` / `--disable-software-rasterizer` are the right thing
        // to ask for in a container, but they did **not** fix the arm64 crash:
        // the flags reach the command line (verified in the stage log -- the
        // argv ends `--disable-gpu --disable-software-rasterizer
        // --user-data-dir=... --remote-debugging-pipe`) and the browser still
        // dies at launch, still nine times, still taking all 21 tests with it.
        //
        // The crash, in full:
        //
        //   ERROR:content/browser/gpu/gpu_process_host.cc:1048]
        //     GPU process launch failed: error_code=1002
        //   FATAL:gpu_data_manager_impl_private.cc:417] GPU process isn't
        //     usable. Goodbye.
        //   [pid=2843][err] Received signal 11 SEGV_MAPERR 000000000000
        //   Error: browserType.launch: Target page, context or browser has been
        //     closed
        //
        // error_code=1002 is the platform refusing to make a process at all,
        // and `--disable-gpu` does not stop Chromium asking -- the GPU process
        // is still launched and still fails. So these flags are kept because
        // they are correct for a container, **not** because they are the cure.
        //
        // What actually diagnoses it is the preflight in the Dockerfile's e2e
        // stage (docker/browsers-preflight.sh): it asks the browser to answer
        // `--version` on this node, under these flags, before the suite runs,
        // and prints the kernel release, its mmap randomisation and the CPU
        // alongside the answer. A node that cannot answer that in seconds
        // stops the build there instead of failing twenty-one tests with one
        // cause.
        launchOptions: {
          args: ["--no-sandbox", "--disable-gpu", "--disable-software-rasterizer"],
        },
      },
    },
  ],
});
