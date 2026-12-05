/**
 * Finds out whether a browser can run on this node, by running it.
 *
 * WHY THIS EXISTS AT ALL
 *
 * The arm64 node failed all 21 tests, twice, and neither time was the code at
 * fault:
 *
 *   ERROR:content/browser/gpu/gpu_process_host.cc:1048]
 *     GPU process launch failed: error_code=1002
 *   FATAL:gpu_data_manager_impl_private.cc:417] GPU process isn't usable. Goodbye.
 *   [pid=2846][err] Received signal 11 SEGV_MAPERR 000000000000
 *
 * Two earlier attempts to diagnose this both failed in instructive ways. The
 * first added `--disable-gpu`, which reached the browser's command line and
 * changed nothing, because the GPU process is still *launched* -- error_code=1002
 * is the platform refusing to create it, not the browser asking to use it.
 * The second asked the browser to answer `--version`, which passed on the node
 * whose browser cannot start, because printing a version never creates a GPU
 * process. Both were asking questions the browser could answer without doing
 * the thing that breaks.
 *
 * So this asks what the suite asks -- open a page and read from it -- and it
 * asks it once per candidate flag set. Whichever set works is written to
 * /tmp/kite-browser-args.json and the suite uses it. A node where nothing works
 * stops the build in seconds with the node's own kernel and the browser's own
 * words, instead of reproducing one crash twenty-one times.
 *
 * WHY EACH CANDIDATE IS A CHILD PROCESS
 *
 * On the arm64 node Playwright does not merely report the launch as failed: the
 * browser's crash arrives on its protocol handler asynchronously, the handler
 * asserts, and the assertion takes down the Node process from outside any
 * `try`/`catch`:
 *
 *   Error: Assertion error
 *       at _CRSession._onMessage (.../coreBundle.js:35014:11)
 *
 * A measurement harness that dies with its subject measures nothing. So each
 * candidate runs in a child of this file, and a child that dies is a failed
 * candidate rather than the end of the run.
 *
 * USAGE
 *
 *   node browsers-preflight.mjs            run the candidates
 *   node browsers-preflight.mjs --try 0    attempt one candidate (internal)
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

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
 * tryOne attempts a single candidate and prints its answer as one JSON line.
 *
 * It is the child half. Everything it can throw is caught, and anything it
 * cannot throw -- the protocol handler's assertion -- ends the child with a
 * non-zero status, which the parent reads as a failed candidate.
 */
async function tryOne(index) {
	const candidate = candidates[index];
	const { chromium } = await import("@playwright/test");
	const result = await (async () => {
		let browser;
		try {
			browser = await chromium.launch({ args: candidate.args, timeout: 30_000 });
			const page = await browser.newPage();
			await page.setContent("<h1 id=t>the page rendered</h1>");
			const text = await page.textContent("#t");
			if (text !== "the page rendered") {
				return { ok: false, why: `the page read back as ${JSON.stringify(text)}` };
			}
			return { ok: true };
		} catch (error) {
			const message = String(error?.message ?? error);
			// The interesting lines name a cause; the rest is a stack. Keeping
			// them is the whole point: the next reader should not need a
			// screenshot of a dashboard to learn what this node says.
			const interesting = message
				.split("\n")
				.filter((line) =>
					/(browserType\.launch|Received signal|SEGV|FATAL|ERROR:|error_code|Assertion)/i.test(
						line,
					),
				)
				.slice(0, 5)
				.map((line) => line.trim());
			return { ok: false, why: interesting.length > 0 ? interesting.join("\n      ") : message.slice(0, 400) };
		} finally {
			await browser?.close().catch(() => {});
		}
	})();
	process.stdout.write(`${JSON.stringify(result)}\n`);
	// A browser that could not start can leave Playwright's protocol handler in
	// a state that asserts on the way out. The answer has already been printed,
	// so leaving immediately is correct and avoids turning a failed candidate
	// into a failed run.
	process.exit(result.ok ? 0 : 1);
}

/**
 * The parent half: the node's facts, one child per candidate, the answer.
 */
function describeNode() {
	const say = (line = "") => console.log(line);
	say("the node this runs on");
	say(`  kernel:         ${os.release()} ${os.arch()}`);
	say(`  cpus:           ${os.cpus().length}`);
	say(`  memory:         ${Math.round(os.totalmem() / 1024 / 1024)} MiB`);
	// Read rather than assumed: whether this kernel randomises more than the
	// browser can live with is one of the few facts that could settle the crash.
	// Absent is a fact too, and saying nothing would make the report look
	// complete when it is not.
	for (const knob of [
		"/proc/sys/vm/mmap_rnd_bits",
		"/proc/sys/vm/mmap_rnd_compat_bits",
		"/proc/sys/kernel/unprivileged_userns_clone",
	]) {
		let value = "(not present)";
		try {
			value = fs.readFileSync(knob, "utf8").trim();
		} catch {
			// kept as the default above
		}
		say(`  ${path.basename(knob)}: ${value}`);
	}
	try {
		const status = fs.readFileSync("/proc/self/status", "utf8");
		const seccomp = /Seccomp:\s*(\d+)/.exec(status);
		if (seccomp) say(`  seccomp:        ${seccomp[1]}`);
	} catch {
		say("  seccomp:        (not readable)");
	}
	say();
}

function runCandidate(index) {
	const self = path.resolve(process.argv[1]);
	const child = spawnSync(process.execPath, [self, "--try", String(index)], {
		encoding: "utf8",
		timeout: 90_000,
		// A browser that cannot start sometimes says so on stderr and exits; both
		// streams are kept because the cause is not always on the same one.
	});
	const out = `${child.stdout ?? ""}${child.stderr ?? ""}`;
	const line = (child.stdout ?? "")
		.split("\n")
		.reverse()
		.find((candidate) => candidate.trim().startsWith("{")) ?? "";
	let answer;
	try {
		answer = JSON.parse(line);
	} catch {
		// The child died before it could answer -- a segfault, an assertion, a
		// timeout. Its own words are the answer.
		const interesting = out
			.split("\n")
			.filter((candidate) =>
				/(Received signal|SEGV|FATAL|ERROR:|error_code|Assertion|Error:)/i.test(candidate),
			)
			.slice(0, 5)
			.map((text) => text.trim());
		answer = {
			ok: false,
			why: interesting.length > 0 ? interesting.join("\n      ") : `the attempt died (exit ${child.status}) without an answer`,
		};
	}
	return answer;
}

if (process.argv.includes("--try")) {
	const index = Number(process.argv[process.argv.indexOf("--try") + 1]);
	await tryOne(index);
} else {
	describeNode();
	console.log("can it open a page, under each flag set?");
	let winner = null;
	for (const [index, candidate] of candidates.entries()) {
		process.stdout.write(`  ${candidate.name.padEnd(34)} `);
		const started = Date.now();
		const answer = runCandidate(index);
		const took = `${((Date.now() - started) / 1000).toFixed(1)}s`;
		if (answer.ok) {
			console.log(`ok (${took})`);
			winner = candidate;
			break;
		}
		console.log(`FAILED (${took})`);
		console.log(`      ${answer.why}`);
	}
	console.log();

	if (!winner) {
		console.error(
			[
				"no flag set lets the browser open a page on this node.",
				"",
				"That is not a test failure, and running the suite would only reproduce",
				"it once per test. Every candidate was launched for real and every one",
				"failed; the node's kernel and the browser's own words are above.",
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
	fs.writeFileSync(
		"/tmp/kite-browser-args.json",
		`${JSON.stringify(
			{ args: winner.args, chosen: winner.name, node: `${os.arch()} ${os.release()}` },
			null,
			2,
		)}\n`,
	);
	console.log(`the browser opens a page with: ${winner.name}`);
	console.log(`  args: ${JSON.stringify(winner.args)}`);
	console.log("  written to /tmp/kite-browser-args.json; the suite runs next");
}
