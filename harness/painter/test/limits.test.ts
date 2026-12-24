// node --test harness/painter/test/limits.test.ts
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { LIMIT_WAIT, limitResetMs, limitWaitFromEnv, limitWaitMs, usageLimit } from "../limits.ts";

const GO_LIMIT = '429: {"type":"GoUsageLimitError","message":"Go usage limit exceeded"}';
const CLAUDE_5H_LIMIT = 'Account quota exceeded: 5-hour subscription usage limit reached (resets 2026-12-24T02:40:00.000Z). 429 {"type":"error","error":{"type":"rate_limit_error","message":"This request would exceed your account\'s rate limit."}}';
const CODEX_LIMIT = "You have hit your ChatGPT usage limit (pro plan). Try again in ~42 min.";

test("a usage limit is the runner's: Go's, Claude's and Codex's limit errors, not empty credits or admin caps", () => {
	assert.ok(usageLimit(GO_LIMIT));
	assert.ok(usageLimit("FreeUsageLimitError: try later"));
	assert.ok(usageLimit("Usage limit reached. Resets in 2hr 15min"));
	assert.ok(usageLimit(CLAUDE_5H_LIMIT));
	assert.ok(usageLimit(CODEX_LIMIT));
	assert.ok(usageLimit("usage_limit_reached"));
	assert.ok(usageLimit("subscription_sharing_usage_limit_exceeded"));
	assert.ok(!usageLimit('402: {"message":"Your credits are depleted"}'));
	assert.ok(!usageLimit("Account quota exceeded: account credits exhausted. 429 {}"));
	assert.ok(!usageLimit("Account quota exceeded: account credits required. 429 {}"));
	assert.ok(!usageLimit("subscription_sharing_workplace_individual_usage_limit_exceeded"));
	assert.ok(!usageLimit("overloaded_error"));
	assert.ok(!usageLimit(undefined));
});

test("the wait is the reset time the error names plus a minute, else the probe interval", () => {
	assert.equal(limitResetMs("Usage limit reached. Resets in 2hr 15min"), (2 * 60 + 15) * 60_000);
	assert.equal(limitResetMs("resets in 2 days"), 2 * 86_400_000);
	assert.equal(limitResetMs(CODEX_LIMIT), 42 * 60_000);
	const beforeReset = Date.parse("2026-12-24T02:04:00.000Z");
	const afterReset = Date.parse("2026-12-24T02:41:00.000Z");
	assert.equal(limitResetMs(CLAUDE_5H_LIMIT, beforeReset), 36 * 60_000);
	assert.equal(limitResetMs(CLAUDE_5H_LIMIT, afterReset), 0);
	assert.equal(limitResetMs(GO_LIMIT), undefined);
	assert.equal(limitWaitMs("usage limit reached, resets in 10 min", 0, 0, LIMIT_WAIT), 11 * 60_000);
	assert.equal(limitWaitMs(CLAUDE_5H_LIMIT, beforeReset, beforeReset, LIMIT_WAIT), 37 * 60_000);
	assert.equal(limitWaitMs(CLAUDE_5H_LIMIT, beforeReset, afterReset, LIMIT_WAIT), 60_000);
	assert.equal(limitWaitMs(CODEX_LIMIT, 0, 0, LIMIT_WAIT), 43 * 60_000);
	assert.equal(limitWaitMs(GO_LIMIT, 0, 0, LIMIT_WAIT), LIMIT_WAIT.probeMs);
});

test("after a day of limits in a row the run settles on the error", () => {
	assert.equal(limitWaitMs(GO_LIMIT, 0, LIMIT_WAIT.giveUpMs - 1, LIMIT_WAIT), 1);
	assert.equal(limitWaitMs(GO_LIMIT, 0, LIMIT_WAIT.giveUpMs, LIMIT_WAIT), undefined);
});

test("each wait is bounded by the remaining give-up duration", () => {
	const w = { probeMs: 2_000, giveUpMs: 1_000 };
	const text = "Usage limit reached. Resets in 2 days";
	assert.equal(limitWaitMs(text, 0, 0, { ...w, probeMs: 1 }), 1_000);
	assert.equal(limitWaitMs(text, 100, 850, w), 250);
	assert.equal(limitWaitMs(GO_LIMIT, 100, 850, w), 250);
	assert.equal(limitWaitMs(text, 100, 1_100, w), undefined);
	assert.equal(limitWaitMs(text, 100, 1_101, w), undefined);
});

test("an accepted monthly reset is bounded by the timer range and remaining give-up duration", () => {
	const w = limitWaitFromEnv({ PAINTER_LIMIT_GIVE_UP_H: "744" });
	const text = "Usage limit reached. Resets in 30 days";
	assert.equal(w.giveUpMs, 31 * 86_400_000);
	assert.equal(limitResetMs(text)! + 60_000, 2_592_060_000);
	assert.equal(limitWaitMs(text, 0, 0, w), 2_147_483_647);
	assert.equal(limitWaitMs(text, 0, 30 * 86_400_000, w), 86_400_000);
	assert.equal(limitWaitMs(text, 0, w.giveUpMs, w), undefined);
});

test("PAINTER_LIMIT_PROBE_S and PAINTER_LIMIT_GIVE_UP_H set the waits; nonsense is refused", () => {
	assert.deepEqual(limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "5", PAINTER_LIMIT_GIVE_UP_H: "1" }), { probeMs: 5_000, giveUpMs: 3_600_000 });
	assert.deepEqual(limitWaitFromEnv({}), LIMIT_WAIT);
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "soon" }), /want seconds/);
});

test("a limit wait the runtime can't honor is refused: nonfinite, negative, or past setTimeout's range", () => {
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "Infinity" }), /want seconds/);
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "2147484" }), /want seconds/);
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "-1" }), /want seconds/);
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_GIVE_UP_H: "Infinity" }), /want finite hours/);
	assert.throws(() => limitWaitFromEnv({ PAINTER_LIMIT_GIVE_UP_H: "1e308" }), /want finite hours/);
	assert.equal(limitWaitFromEnv({ PAINTER_LIMIT_PROBE_S: "2147483" }).probeMs, 2_147_483_000);
});

test("a run cut off by usage limits goes on when they lift, asking with the conversation as it was", () => {
	const tmp = process.env.TMPDIR;
	assert.ok(tmp, "set TMPDIR to a scratch directory");
	const dir = mkdtempSync(join(tmp, "limits-test-"));
	const studio = join(dir, "studio");
	mkdirSync(studio);
	const out = join(dir, "asked.json");
	const here = join(import.meta.dirname, "..");
	const reply = execFileSync("pi", ["--print", "--no-extensions", "-e", join(here, "painter.ts"), "-e", join(here, "test/fixtures/faux-limit.ts"),
		"--no-context-files", "--no-skills", "--no-prompt-templates", "--no-approve", "--session-dir", join(dir, "sessions"),
		"--provider", "faux", "--model", "m", "hello"],
		{ cwd: studio, env: { ...process.env, FAUX_OUT: out, PAINTER_LIMIT_PROBE_S: "0" }, stdio: ["ignore", "pipe", "pipe"], encoding: "utf8" });
	assert.equal(reply.trim(), "done");
	const { calls, asked } = JSON.parse(readFileSync(out, "utf8"));
	assert.equal(calls, 3);
	// nothing about a connection, a wait or an error: the prompt as the painter left it
	assert.deepEqual(asked.filter((m: { role: string }) => m.role !== "system"), [{ role: "user", content: [{ type: "text", text: "hello" }] }]);
	// the session file keeps both errored responses, each left out of the context by an edit
	const [log] = readdirSync(join(dir, "sessions"));
	const entries = readFileSync(join(dir, "sessions", log), "utf8").trim().split("\n").map((l) => JSON.parse(l));
	const errored = entries.filter((e) => e.type === "message" && e.message.stopReason === "error").map((e) => e.id);
	assert.equal(errored.length, 2);
	assert.deepEqual(entries.filter((e) => e.type === "context_edit").map((e) => [e.targetId, e.replacement]), errored.map((id) => [id, null]));
	// each request records what it showed of the images (none here), outside the model's context
	const shown = entries.filter((e) => e.type === "custom" && e.customType === "painter-request-images");
	assert.equal(shown.length, 3);
	assert.deepEqual(shown[0].data, { images: 0, kept: 0, dropped: 0, keptChars: 0, maxImages: 20, maxImageChars: 12_000_000 });
});
