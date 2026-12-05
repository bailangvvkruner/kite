/**
 * Finds out whether a browser can run on this node, by running it.
 *
 * WHY THIS REPLACES AN EARLIER CHECK
 *
 * The arm64 node failed all 21 tests twice, and both times the cause was the
 * same shape and the tests were never the point:
 *
 *   ERROR:content/browser/gpu/gpu_process_host.cc:1048]
 *     GPU process launch failed: error_code=1002
 *   FATAL:gpu_data_manager_impl_private.cc:417] GPU process isn't usable. Goodbye.
 *   [pid=2846][err] Received signal 11 SEGV_MAPERR 000000000000
 *
 * The first version of this check asked `--version`, which the arm64 browser
 * answers happily -- it prints a version and exits without ever creating a GPU
 * process, so it cannot fail the way the suite fails. It passed on the node
 * whose browser cannot start, and the suite went on to fail 21 times. That is
 * the whole lesson of the check having been wrong: it asked a question the
 * browser could answer without doing the thing that breaks.
 *
 * So this asks the question the suite asks -- open a page and read from it --
 * and it asks it once per candidate flag set. Whatever works here is what the
 * suite is told to use, through /tmp/kite-browser-args.json. On a node where
 * nothing works, the build stops here in seconds and prints the node and every
 * answer, instead of reproducing one crash twenty-one times.
 *
 * `--in-process-gpu` leads the candidates because the failure names a *launch*:
 * the GPU process is a separate process, spawning it is what returns
 * error_code=1002, and running it inside the browser takes the launch away
 * rather than asking for it to succeed. That is reasoning from the error, not
 * another flag tried at random -- and it is still only a candidate, which is
 * why every candidate is measured instead of trusted.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// Imported by name, and the file that imports it has to sit beside the
// node_modules pnpm made -- Node resolves a bare specifier from the importing
// file's own directory upwards, not from the working directory. The Dockerfile
// COPYs this beside playwright.config.ts for that reason.
//
// `@playwright/test` and not `playwright-core`: the latter is a transitive
// dependency, so pnpm does not link it into the top-level node_modules, and a
// deep path into .pnpm/ would be depending on pnpm's layout. `@playwright/test`
// is a direct devDependency and re-exports the same `chromium`.
const { chromium } = await import("@playwright/test");

const say = (line = "") => {
	console.log(line);
};

// What the node is, from the node. Read rather than assumed, because the one
// fact that would settle this -- whether the kernel's randomisation or its
// sandbox support differs from the amd64 node -- is only available here.
say("the node this runs on");
say(`  kernel:         ${os.release()} ${os.arch()}`);
say(`  cpus:           ${os.cpus().length}`);
say(`  memory:         ${Math.round(os.totalmem() / 1024 / 1024)} MiB`);
for (const knob of [
	"/proc/sys/vm/mmap_rnd_bits",
	"/proc/sys/vm/mmap_rnd_compat_bits",
	"/proc/sys/kernel/unprivileged_userns_clone",
]) {
	try {
		say(`  ${path.basename(knob)}: ${fs.readFileSync(knob, "utf8").trim()}`);
	} catch {
		// Absent is a fact too, and saying nothing about it would make the
		// report look complete when it is not.
		say(`  ${path.basename(knob)}: (not present)`);
	}
}
try {
	const status = fs.readFileSync("/proc/self/status", "utf8");
	const seccomp = /Seccomp:\s*(\d+)/.exec(status);
	if (seccomp) say(`  seccomp:        ${seccomp[1]}`);
} catch {
	say("  seccomp:        (not readable)");
}
say();

/**
 * The candidates, in the order they are tried. The first that opens a page is
 * the answer; the rest are not tried, because a working browser is working.
 *
 * `container` is the set the suite has been using. It is first among the
 * sandbox-friendly ones but not first overall: it is the set that is known not
 * to work on the arm64 node, so trying it first only spends time when the
 * answer is elsewhere.
 */
const candidates = [
	{
		name: "gpu in the browser's own process",
		args: ["--no-sandbox", "--in-process-gpu", "--disable-software-rasterizer"],
	},
	{
		name: "no zygote, no separate gpu process",
		args: ["--no-sandbox", "--no-zygote", "--in-process-gpu", "--disable-gpu"],
	},
	{
		name: "gpu sandbox off",
		args: ["--no-sandbox", "--disable-gpu-sandbox", "--disable-software-rasterizer"],
	},
	{
		name: "one process",
		args: ["--no-sandbox", "--single-process", "--disable-gpu"],
	},
	{
		name: "container flags (what the suite used)",
		args: ["--no-sandbox", "--disable-gpu", "--disable-software-rasterizer"],
	},
	{
		name: "swiftshader, in process",
		args: [
			"--no-sandbox",
			"--in-process-gpu",
			"--use-gl=swiftshader",
			"--enable-unsafe-swiftshader",
		],
	},
	{ name: "bare", args: [] },
];

/**
 * tryLaunch answers with either { ok: true } or the browser's own words. The
 * page is real -- it is navigated to and read back -- because a browser that
 * can be spawned but cannot render is a browser the suite cannot use either.
 */
async function tryLaunch(args) {
	let browser;
	try {
		browser = await chromium.launch({ args, timeout: 30_000 });
		const page = await browser.newPage();
		await page.setContent("<h1 id=t>the page rendered</h1>");
		const text = await page.textContent("#t");
		if (text !== "the page rendered") {
			return { ok: false, why: `the page read back as ${JSON.stringify(text)}` };
		}
		return { ok: true };
	} catch (error) {
		const message = String(error?.message ?? error);
		// Playwright puts the browser's stderr in the message. The interesting
		// lines are the ones that name a cause; the rest is a stack.
		const interesting = message
			.split("\n")
			.filter((line) =>
				/(browserType\.launch|Received signal|SEGV|FATAL|ERROR:|error_code|cannot|failed)/i.test(
					line,
				),
			)
			.slice(0, 6)
			.map((line) => line.trim());
		return {
			ok: false,
			why: interesting.length > 0 ? interesting.join("\n      ") : message.slice(0, 400),
		};
	} finally {
		await browser?.close().catch(() => {});
	}
}

let winner = null;
say("can it open a page, under each flag set?");
for (const candidate of candidates) {
	process.stdout.write(`  ${candidate.name.padEnd(34)} `);
	const started = Date.now();
	const result = await tryLaunch(candidate.args);
	const took = `${((Date.now() - started) / 1000).toFixed(1)}s`;
	if (result.ok) {
		say(`ok (${took})`);
		winner = candidate;
		break;
	}
	say(`FAILED (${took})`);
	say(`      ${result.why}`);
}
say();

if (!winner) {
	console.error(
		[
			"",
			"no flag set lets the browser open a page on this node.",
			"",
			"That is not a test failure, and running the suite would only reproduce",
			"it once per test. Every candidate was launched for real and every one",
			"failed; the node's kernel, its randomisation knobs and the browser's",
			"own words are above.",
			"",
			"Either this node cannot run this browser, or a flag that is not in the",
			"list can make it. Both are answered by reading the output above, not by",
			"another run of the suite.",
			"",
		].join("\n"),
	);
	process.exit(1);
}

// The suite reads this. A file rather than an environment variable because
// Docker cannot set an ENV from the result of a RUN, and a file written by one
// layer is still there in the next.
const answer = {
	args: winner.args,
	chosen: winner.name,
	node: `${os.arch()} ${os.release()}`,
};
fs.writeFileSync("/tmp/kite-browser-args.json", JSON.stringify(answer, null, 2));
say(`the browser opens a page with: ${winner.name}`);
say(`  args: ${JSON.stringify(winner.args)}`);
say("  written to /tmp/kite-browser-args.json; the suite runs next");
