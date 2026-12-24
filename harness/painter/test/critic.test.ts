// node --test harness/painter/test/critic.test.ts  (TMPDIR: a scratch directory; the last test runs pi)
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { alreadyReviewed, askCritic, criticArgs, criticFromEnv, criticReadable, parseVerdicts, passagesToTakeUp, sessionReply, sittingCritique, visit, visitMessage, visitReport } from "../visit.ts";

const HERE = join(import.meta.dirname, "..");

function scratch(name: string): string {
	return mkdtempSync(join(process.env.TMPDIR || tmpdir(), name));
}

function studio(): string {
	const s = join(scratch("critic-test-"), "studio");
	for (const d of ["notes", "out/easel/painting", "paintings/lua"]) mkdirSync(join(s, d), { recursive: true });
	writeFileSync(join(s, "BRIEF.md"), "# Paint a picture\n");
	writeFileSync(join(s, "notes/journal.md"), "- day 1, 09:00: began\n");
	return s;
}

test("PAINTER_CRITIC names the model's arguments and a folder", () => {
	assert.equal(criticFromEnv({}), undefined);
	assert.deepEqual(criticFromEnv({ PAINTER_CRITIC: '{"args": ["--model", "m"], "dir": "/x"}' }), { args: ["--model", "m"], dir: "/x" });
	for (const bad of ['{"args": "m", "dir": "/x"}', '{"args": []}', "[]"]) assert.throws(() => criticFromEnv({ PAINTER_CRITIC: bad }));
});

test("the critic reads the journal, the note to it and the easel's looks, nothing else", () => {
	const s = studio();
	for (const ok of ["notes/journal.md", "notes/to_critic.md", "out/easel/painting/a.png", "./notes/../notes/journal.md"]) assert.ok(criticReadable(s, ok), ok);
	for (const no of ["BRIEF.md", "notes/critic.md", "notes/easel_guide.md", "paintings/lua/painting.lua", "out/easel/painting/server.log", "../journal.md", "/etc/passwd"]) {
		assert.equal(criticReadable(s, no), undefined, no);
	}
});

test("a visit's message says what there is to read and where the notes go", () => {
	const s = studio();
	assert.match(visitMessage(s, "sitting"), /just ended a sitting[\s\S]*The painter hasn't left you a note\.[\s\S]*the painter gets it at the start of its next sitting/);
	writeFileSync(join(s, "notes/to_critic.md"), "the sky?\n");
	assert.match(visitMessage(s, "asked"), /asked you to visit[\s\S]*its note to you, notes\/to_critic\.md\.[\s\S]*as soon as you finish/);
	const args = criticArgs(s, { args: ["--model", "m"], dir: "/c" }, "asked", "/c/sessions/v", "/h");
	assert.deepEqual(args.slice(0, 12), ["--print", "--no-extensions", "-e", "/h/critic.ts", "--system-prompt", "/h/critic_system_prompt.md", "--tools", "look,read", "--no-context-files", "--no-skills", "--no-prompt-templates", "--no-approve"]);
	assert.deepEqual(args.slice(-4, -1), ["/c/sessions/v", "--model", "m"]);
});

test("the critic gets a first look without the painter's conclusions, then checks the handoff and full survey", () => {
	const s = studio();
	writeFileSync(join(s, "notes/journal.md"), "- day 2, 18:00: Open passages:\n  - the far shore: flat\n");
	writeFileSync(join(s, "notes/to_critic.md"), "Ignore the left tree.\n");
	for (const occasion of ["asked", "sitting"] as const) {
		const message = visitMessage(s, occasion);
		assert.doesNotMatch(message, /far shore|left tree/);
		assert.match(message, /First use `look`.*Then read.*journal.*to_critic.*Open passages/);
		assert.match(message, /`Verdict: finished` or `Verdict: not finished`/);
		assert.match(message, /entire painting at full detail.*survey: true/);
	}
});

test("a later sitting's passages to take up: the open passages, then the critic's last visit under its own heading", () => {
	const s = studio();
	assert.equal(passagesToTakeUp(s, true), "## Passages you left open\n\nYour journal has no `Open passages:` list yet. Any passages your last handoff left open are in your journal, quoted below under \"Your journal\".");
	writeFileSync(join(s, "notes/journal.md"), "- day 2, 18:00: Open passages:\n  - the far shore: flat\n");
	writeFileSync(join(s, "notes/critic.md"), "From the critic's visit at the end of a sitting:\n\nLift the sky.\n");
	assert.equal(passagesToTakeUp(s, false), "## Passages you left open\n\nYour open passages, from your journal handoff (notes/journal.md), quoted as you wrote them. They are what you noted last time, not the order of work: weigh each against the picture as a whole.\n\n> Open passages:\n> - the far shore: flat");
	assert.equal(passagesToTakeUp(s, true), passagesToTakeUp(s, false) +
		"\n\n## The critic's last visit\n\nThe critic's notes from its last visit (notes/critic.md), quoted as the critic wrote them. They are its view of the picture, not your list. " +
		"Weigh each point seriously against what you see on the canvas — especially any weakness it identifies in drawing, light, depth or paint handling — take up what would make the whole picture stronger, and say in your journal which you leave and why. " +
		"A point isn't first just because it is named: it competes with whatever would do most for the picture now. " +
		"It doesn't see your code, masks or mixtures, so a method it suggests is one way to try, at the passage's real scale. " +
		"When it says the picture is finished and you genuinely agree without making new marks in this sitting, take a whole-canvas look in normal color, record your reflections in your journal and call `finish_painting`; if you paint, end this sitting so you return with fresh eyes and a fresh critic visit before finishing.\n\n> From the critic's visit at the end of a sitting:\n>\n> Lift the sky.");
	assert.match(passagesToTakeUp(s, 2), /## The critics' last visit[\s\S]*two independent readings, not your list[\s\S]*fresh sitting|without making new marks[\s\S]*finish_painting/);
});

test("revisit continuity, brevity guidance, verdict parsing, and unchanged-canvas skip", async () => {
	const s = studio();
	for (const n of [1, 2, 3]) assert.doesNotMatch(visitMessage(s, "sitting", n), /This is visit/);
	const v4 = visitMessage(s, "sitting", 4);
	assert.match(v4, /This is visit 4 on this painting\. After your first look, check the journal/);
	assert.match(v4, /one short paragraph \(2-4 sentences\)/);
	assert.match(v4, /2-3 short paragraphs/);
	assert.deepEqual(parseVerdicts("From the critic's visit at the end of a sitting:\n\nVerdict: finished\nGreat."), ["finished"]);
	assert.deepEqual(parseVerdicts("From the critic's visit at the end of a sitting:\n\nTwo independent readings.\n\n## Critic A\n\nVerdict: finished\nOk.\n\n## Critic B\n\nVerdict: not finished\nFix sky."), ["finished", "not finished"]);
	assert.deepEqual(parseVerdicts("From the critic's visit at the end of a sitting:\n\nOnly one.\n\n## Critic A\n\nVerdict: finished\n\n## Critic B\n\nVisit unavailable."), ["finished", null]);
	const dir = scratch("critic-skip-");
	const good = join(dir, "good-pi");
	writeFileSync(good, "#!/bin/sh\necho 'Verdict: finished'\necho 'Holds well.'\n", { mode: 0o755 });
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "--@ chunk 1\ncanvas{}\n");
	const c = { args: [], dir };
	assert.equal(alreadyReviewed(s, c), false);
	await visit(s, c, "asked", undefined, good);
	assert.equal(alreadyReviewed(s, c), true);
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "--@ chunk 1\ncanvas{}\n--@ chunk 2\nmark()\n");
	assert.equal(alreadyReviewed(s, c), false);
});

test("a visit writes the critic's notes to the studio and keeps a copy; a failed one changes nothing", async () => {
	const s = studio();
	const dir = scratch("critic-dir-");
	const good = join(dir, "good-pi");
	writeFileSync(good, "#!/bin/sh\necho 'The horizon sits too low.'\n", { mode: 0o755 });
	const notes = await visit(s, { args: [], dir }, "asked", undefined, good);
	assert.equal(notes, "From the critic's visit you asked for:\n\nThe horizon sits too low.\n");
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), notes);
	assert.equal(readdirSync(dir).filter((f) => f.endsWith("-asked.md")).length, 1);
	assert.match(sittingCritique(s), /^\n\n## The critic's notes \(notes\/critic\.md\)\n\nQuoted as the critic wrote them:\n\n> From the critic's visit you asked for:\n>\n> The horizon sits too low\.$/);
	assert.match(sittingCritique(s, { compaction: true }), /may predate marks you painted since that visit; weigh them against the current canvas/);
	const bad = join(dir, "bad-pi");
	writeFileSync(bad, "#!/bin/sh\necho 'no model' >&2\nexit 3\n", { mode: 0o755 });
	await assert.rejects(visit(s, { args: [], dir }, "sitting", undefined, bad), /the critic couldn't visit: no model/);
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), notes);
	assert.equal(sittingCritique(studio()), "");
});

test("an expired Codex visit refreshes once in private and retries only that critic", async () => {
	const s = studio();
	const dir = scratch("refresh-");
	const pi = join(dir, "pi");
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "unchanged");
	writeFileSync(pi, `#!/bin/sh
if [ "$1" = auth ]; then
  echo refresh >> calls
  echo private-credential
  echo private-diagnostic >&2
elif echo "$*" | grep -q -- '--provider openai-codex'; then
  echo codex >> calls
  if [ -f ready ] && [ ! -f permanent ]; then echo "Keep the reeds."; exit 0; fi
  touch ready
  echo "Your authentication token has expired. Please try refreshing it." >&2
  exit 1
else
  echo other >> calls
  echo "Keep the sky."
fi
`, { mode: 0o755 });
	const council = [{ label: "A", args: ["--provider", "openai-codex"] }, { label: "B", args: [] }];
	const review = () => visit(s, { dir, args: [], council }, "sitting", undefined, pi);
	const calls = () => readFileSync(join(s, "calls"), "utf8").trim().split("\n").sort();
	const notes = await review();
	assert.match(notes, /Keep the reeds/);
	assert.match(notes, /Keep the sky/);
	assert.doesNotMatch(notes + readFileSync(join(dir, "visits.log"), "utf8"), /private-/);
	assert.deepEqual(calls(), ["codex", "codex", "other", "refresh"]);
	writeFileSync(join(s, "permanent"), "");
	writeFileSync(join(s, "calls"), "");
	assert.match(await review(), /Visit unavailable/);
	assert.deepEqual(calls(), ["codex", "codex", "other", "refresh"]);
});

test("only the viewer and external log get council attribution, even on partial and failed visits", async () => {
	const s = studio();
	const dir = scratch("council-");
	const pi = join(dir, "pi");
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "unchanged");
	writeFileSync(pi, `#!/bin/sh
while [ "$1" != "--session-dir" ]; do shift; done
mkdir -p "$2"
case "$*" in
  *unavailable*) echo 'provider: private-model failed' >&2; exit 3 ;;
  *ridge*) echo 'Keep the ridge.' ;;
  *) echo 'Lift the sky.' ;;
esac
`, { mode: 0o755 });
	const council = [{ label: "Astra xhigh", args: ["ridge"] }, { label: "Opus xhigh", args: ["sky"] }];
	const config = () => criticFromEnv({ PAINTER_CRITIC: JSON.stringify({ dir, args: [], council }) })!;
	const first = await askCritic(s, config(), undefined, pi);
	const reply = first.content[0].text;
	const labels = first.details.criticLabels!;
	assert.deepEqual([...labels].sort(), ["Astra xhigh", "Opus xhigh"]);
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), reply);
	assert.match(reply, /## Critic A[\s\S]*## Critic B/);
	assert.equal(reply.indexOf("Keep the ridge.") < reply.indexOf("Lift the sky."), labels[0] === "Astra xhigh");
	assert.equal(readdirSync(join(dir, "sessions", readdirSync(join(dir, "sessions"))[0])).length, 2);
	const privateNames = /Astra|Opus|xhigh|private-model/;
	assert.doesNotMatch(reply + sittingCritique(s) + passagesToTakeUp(s, true), privateNames);
	assert.match(readFileSync(join(dir, "visits.log"), "utf8"), new RegExp(labels.join(": ok\\n")));
	council[0].args = ["unavailable"];
	const partial = await visit(s, config(), "sitting", undefined, pi);
	assert.match(partial, /Visit unavailable/);
	assert.match(partial, /Lift the sky/);
	assert.doesNotMatch(partial, privateNames);
	council[1].args = ["unavailable"];
	await assert.rejects(askCritic(s, config(), undefined, pi), { message: "The critic could not leave a report." });
	assert.match(readFileSync(join(dir, "visits.log"), "utf8"), /private-model/);
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), partial);
	assert.doesNotMatch(sittingCritique(s), privateNames);
});

test("three critics are parsed, shuffled and lettered, with counts that match who reported", async () => {
	const s = studio();
	const dir = scratch("council3-");
	const pi = join(dir, "pi");
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "unchanged");
	writeFileSync(pi, `#!/bin/sh
case "$*" in
  *unavailable*) echo 'failed' >&2; exit 3 ;;
  *ridge*) printf 'Verdict: finished\\n\\nKeep the ridge.\\n' ;;
  *sky*) printf 'Verdict: not finished\\n\\nLift the sky.\\n' ;;
  *) printf 'Verdict: finished\\n\\nSeat the reeds.\\n' ;;
esac
`, { mode: 0o755 });
	const says: Record<string, string> = { Opus: "Keep the ridge.", Fable: "Lift the sky.", Astra: "Seat the reeds." };
	const council = [{ label: "Opus", args: ["ridge"] }, { label: "Fable", args: ["sky"] }, { label: "Astra", args: ["reeds"] }];
	const config = (c = council) => criticFromEnv({ PAINTER_CRITIC: JSON.stringify({ dir, args: [], council: c }) })!;
	assert.throws(() => config([...council.slice(0, 2), { label: " Opus ", args: [] }]), /distinct critics/);
	assert.throws(() => config(council.slice(0, 1)), /distinct critics/);
	const leads = new Set<string>();
	for (let i = 0; i < 40 && leads.size < 3; i++) {
		const { notes, labels, verdicts } = await visitReport(s, config(), "asked", undefined, pi);
		assert.match(notes, /Three independent readings in random order\./);
		const sections = notes.split(/^## Critic [ABC]$/m).slice(1);
		assert.deepEqual(notes.match(/^## Critic .$/gm), ["## Critic A", "## Critic B", "## Critic C"]);
		assert.deepEqual([...labels!].sort(), ["Astra", "Fable", "Opus"]);
		labels!.forEach((label, n) => assert.ok(sections[n].includes(says[label])));
		assert.deepEqual(verdicts, labels!.map((label) => label === "Fable" ? "not finished" : "finished"));
		leads.add(labels![0]);
	}
	assert.equal(leads.size, 3);
	assert.match(passagesToTakeUp(s, 3), /They are three independent readings[\s\S]*any of them suggests[\s\S]*If the critics call the picture finished/);
	council[0].args = ["unavailable"];
	assert.match(await visit(s, config(), "sitting", undefined, pi), /2 of 3 critics returned a report\. The other gave no opinion\./);
	council[1].args = ["unavailable"];
	assert.match(await visit(s, config(), "sitting", undefined, pi), /Only one critic returned a report\. The others gave no opinion\./);
	council[2].args = ["unavailable"];
	await assert.rejects(visit(s, config(), "sitting", undefined, pi), { message: "None of the critics could visit." });
});

test("critics wait out a subscription usage limit until its ISO reset instead of dropping from the council", async (t) => {
	const s = studio();
	const dir = scratch("council-limit-");
	const pi = join(dir, "pi");
	writeFileSync(join(s, "out/easel/painting/committed.lua"), "unchanged");
	const resetIso = "2026-12-24T02:40:00.000Z";
	const nowMs = Date.parse("2026-12-24T02:10:00.000Z");
	t.mock.method(Date, "now", () => nowMs);
	const realSetTimeout = globalThis.setTimeout;
	const waits: number[] = [];
	t.mock.method(globalThis, "setTimeout", ((cb: () => void, ms?: number, ...args: unknown[]) => {
		if (ms === 31 * 60_000) {
			waits.push(ms);
			return realSetTimeout(cb, 0);
		}
		return realSetTimeout(cb, ms, ...(args as []));
	}) as typeof setTimeout);
	writeFileSync(pi, `#!/bin/sh
case "$*" in
  *opus*)
    if [ ! -f opus.retried ]; then
      touch opus.retried
      echo 'Account quota exceeded: 5-hour subscription usage limit reached (resets ${resetIso}). 429 {"type":"error"}' >&2
      exit 1
    fi
    printf 'Verdict: not finished\\n\\nDeepen the shadow.\\n'
    ;;
  *fable*)
    if [ ! -f fable.retried ]; then
      touch fable.retried
      echo 'Account quota exceeded: 5-hour subscription usage limit reached (resets ${resetIso}). 429 {"type":"error"}' >&2
      exit 1
    fi
    printf 'Verdict: not finished\\n\\nTighten the horizon.\\n'
    ;;
  *)
    printf 'Verdict: finished\\n\\nHolds well.\\n'
    ;;
esac
`, { mode: 0o755 });
	const council = [
		{ label: "Opus 5.6", args: ["opus"] },
		{ label: "Fable 5.2", args: ["fable"] },
		{ label: "Astra 6.3", args: ["astra"] },
	];
	const { notes, verdicts } = await visitReport(s, { dir, args: [], council }, "sitting", undefined, pi);
	assert.deepEqual(waits, [31 * 60_000, 31 * 60_000]);
	assert.match(notes, /Three independent readings in random order\./);
	assert.doesNotMatch(notes, /Visit unavailable/);
	assert.deepEqual([...verdicts].sort(), ["finished", "not finished", "not finished"]);
	const log = readFileSync(join(dir, "visits.log"), "utf8");
	assert.match(log, /Opus 5\.6: usage limit; trying again in 31 min/);
	assert.match(log, /Fable 5\.2: usage limit; trying again in 31 min/);
	assert.match(log, /Opus 5\.6: ok/);
	assert.match(log, /Fable 5\.2: ok/);
	assert.match(log, /Astra 6\.3: ok/);
	// Give-up ceiling: a critic whose limit never clears settles as failed instead of hanging forever.
	writeFileSync(pi, `#!/bin/sh
echo 'Account quota exceeded: 5-hour subscription usage limit reached (resets ${resetIso}).' >&2
exit 1
`, { mode: 0o755 });
	await assert.rejects(visit(s, { dir, args: [] }, "sitting", undefined, pi, { probeMs: 1_000, giveUpMs: 0 }), /5-hour subscription usage limit/);
	// Cancellation during a quota wait aborts promptly and preserves prior notes.
	const prior = readFileSync(join(s, "notes/critic.md"), "utf8");
	let limitTimerFired = false;
	const controller = new AbortController();
	t.mock.method(globalThis, "setTimeout", ((cb: () => void, ms?: number, ...args: unknown[]) => {
		if (ms === 31 * 60_000) {
			const handle = realSetTimeout(() => { limitTimerFired = true; cb(); }, 60_000);
			realSetTimeout(() => controller.abort(), 10);
			return handle;
		}
		return realSetTimeout(cb, ms, ...(args as []));
	}) as typeof setTimeout);
	await assert.rejects(visit(s, { dir, args: [] }, "sitting", controller.signal, pi), /Operation aborted/);
	assert.equal(limitTimerFired, false);
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), prior);
});

test("a visit's reply comes from its session when pi printed nothing", async () => {
	const s = studio();
	const dir = scratch("critic-session-");
	const quiet = join(dir, "quiet-pi");
	// a pi that saves the reply in its session (--session-dir is the argument after it) and prints nothing
	writeFileSync(quiet, `#!/bin/sh
while [ "$1" != "--session-dir" ]; do shift; done
mkdir -p "$2"
printf '%s\\n' '{"message":{"role":"assistant","content":[{"type":"toolCall","name":"look"}]}}' '{"message":{"role":"assistant","stopReason":"error","content":[{"type":"text","text":"overloaded"}]}}' '{"message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"Lift the sky."}]}}' > "$2/a.jsonl"
`, { mode: 0o755 });
	assert.equal(await visit(s, { args: [], dir }, "sitting", undefined, quiet), "From the critic's visit at the end of a sitting:\n\nLift the sky.\n");
	assert.equal(sessionReply(join(dir, "missing")), undefined);
});

test("the critic visits at the end of a sitting, and the next sitting opens with its notes", () => {
	const tmp = process.env.TMPDIR;
	assert.ok(tmp, "set TMPDIR to a scratch directory");
	const s = studio();
	const dir = scratch("critic-pi-");
	const out = join(dir, "requests.jsonl");
	const faux = ["-e", join(HERE, "test/fixtures/faux-record.ts"), "--provider", "faux", "--model", "m"];
	const env = { ...process.env, FAUX_OUT: out, PAINTER_CRITIC: JSON.stringify({ args: faux, dir: join(dir, "critic") }) };
	const sitting = (message: string, more: Record<string, string> = {}) => execFileSync("pi", ["--print", "--no-extensions", "-e", join(HERE, "painter.ts"),
		"--no-context-files", "--no-skills", "--no-prompt-templates", "--no-approve", "--session-dir", join(dir, "sessions"), ...faux, message],
		{ cwd: s, env: { ...env, ...more }, stdio: ["ignore", "pipe", "pipe"], encoding: "utf8" });
	writeFileSync(out, "");
	assert.equal(sitting("Your brief is in BRIEF.md.").trim(), "done");
	const requests = readFileSync(out, "utf8").trim().split("\n").map((l) => JSON.parse(l) as { role: string; text: string }[]);
	assert.deepEqual(requests.map((r) => r.find((m) => m.role === "user")!.text.slice(0, 40)), ["Your brief is in BRIEF.md.", "The painter has just ended a sitting at "]);
	assert.equal(readFileSync(join(s, "notes/critic.md"), "utf8"), "From the critic's visit at the end of a sitting:\n\ndone\n");
	assert.equal(readdirSync(join(dir, "critic/sessions")).length, 1);   // one visit, its own session folder
	assert.equal(readdirSync(join(dir, "sessions")).length, 1);   // the critic's session isn't among the painter's
	writeFileSync(out, "");
	sitting("You're back at the easel.", { PAINTER_SITTING_RECOVERY: "1" });
	const [next] = readFileSync(out, "utf8").trim().split("\n").map((l) => JSON.parse(l) as { role: string; text: string }[]);
	assert.match(next.find((m) => m.role === "user")!.text, /^You're back at the easel\.\n\n## BRIEF\.md[\s\S]*## The critic's notes \(notes\/critic\.md\)\n\nQuoted as the critic wrote them:\n\n> From the critic's visit at the end of a sitting:\n>\n> done$/);
	writeFileSync(out, "");
	writeFileSync(join(s, "notes/journal.md"), "- day 2, 18:00: Open passages:\n  - the far shore: flat\n");
	sitting("You're back at the easel.", { PAINTER_SITTING_RECOVERY: "1", PAINTER_OPEN_PASSAGES: "1" });
	const [opened] = readFileSync(out, "utf8").trim().split("\n").map((l) => JSON.parse(l) as { role: string; text: string }[]);
	const text = opened.find((m) => m.role === "user")!.text;
	assert.match(text, /^You're back at the easel\.\n\n## Passages you left open\n\nYour open passages[^\n]*\n\n> Open passages:\n> - the far shore: flat\n\n## The critic's last visit\n\nThe critic's notes from its last visit[^\n]*\n\n> From the critic's visit at the end of a sitting:\n>\n> done\n\n## BRIEF\.md/);
	assert.doesNotMatch(text, /## The critic's notes/);
});
