/**
 * The critic's visits (painter.ts), without pi imports so node --test can load it.
 *
 * Each critic has its own read-only pi session (critic.ts, critic_system_prompt.md),
 * run in the studio at the end of each sitting and whenever the painter calls `ask_critic`. It sees
 * the painting with `look` and reads the painter's journal and the painter's note to it; it has no
 * paint tools. Its last message goes to notes/critic.md: the painter gets it as `ask_critic`'s
 * reply, or at the start of its next sitting.
 *
 * PAINTER_CRITIC turns it on (the runner sets it, run_friedrich.py): JSON
 * `{"args": [the model's pi arguments], "dir": a folder outside the studio}`. The folder keeps the
 * critic's sessions, a copy of every visit's notes and of every note the painter left, and its log.
 */
import { createHash, randomInt } from "node:crypto";
import { spawn } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { studioPath } from "./easel-client.ts";
import { JOURNAL, OPEN_PASSAGES, openPassages } from "./journal.ts";
import { LIMIT_WAIT, limitWaitFromEnv, limitWaitMs, sleepForLimit, usageLimit, type LimitWait } from "./limits.ts";
import { notePath, publishNotes } from "./note-publication.ts";
import { quote } from "./summary.ts";

export const CRITIQUE = "notes/critic.md";
export const TO_CRITIC = "notes/to_critic.md";
const VISIT_FAILED = "out/easel/critic-visit.failed";
const LAST_REVIEWED = "last-reviewed.json";
const COUNCIL_SPLIT = /^##\s+Critic\s+[A-Z]\s*$/m;
const VERDICT_LINE = /^verdict\s*:\s*(finished|not\s+finished)$/i;

/** SHA-256 of the painting's committed Lua log (or painting.lua), or undefined if neither exists yet. */
export function canvasHash(studio: string): string | undefined {
	for (const rel of ["out/easel/painting/committed.lua", "paintings/lua/painting.lua"]) {
		const path = join(studio, rel);
		if (existsSync(path)) return createHash("sha256").update(readFileSync(path)).digest("hex");
	}
	return undefined;
}

/** Parse one verdict per critic section from a critic report (`"finished"`, `"not finished"`, or `null`). */
export function parseVerdicts(notes: string): (string | null)[] {
	const body = notes.replace(/^From the critic's visit[^\n]*\n+/, "");
	const sections = COUNCIL_SPLIT.test(body) ? body.split(COUNCIL_SPLIT).slice(1) : [body];
	return sections.map((sec) => {
		const first = sec.split(/\r?\n/).find((line) => line.trim()) ?? "";
		const clean = first.replace(/[*_`]/g, "").trim().replace(/[.!?;:,]+$/, "").trim();
		const m = VERDICT_LINE.exec(clean);
		return m ? m[1].toLowerCase().replace(/\s+/g, " ") : null;
	});
}

/** True when a prior successful visit already covered this exact canvas state (no new marks since). */
export function alreadyReviewed(studio: string, critic: Critic): boolean {
	if (existsSync(join(studio, VISIT_FAILED)) || !existsSync(join(studio, CRITIQUE))) return false;
	const statePath = join(critic.dir, LAST_REVIEWED);
	if (!existsSync(statePath)) return false;
	const current = canvasHash(studio);
	if (!current) return false;
	try {
		const saved = JSON.parse(readFileSync(statePath, "utf8")) as { canvasSha256?: string };
		return typeof saved.canvasSha256 === "string" && saved.canvasSha256 === current;
	} catch {
		return false;
	}
}

export function visitCount(critic: Critic): number {
	if (!existsSync(critic.dir)) return 0;
	try {
		return readdirSync(critic.dir).filter((f) => /-(?:asked|sitting)\.md$/.test(f)).length;
	} catch {
		return 0;
	}
}

function recordReview(studio: string, critic: Critic, occasion: Occasion, at: string, notes: string): (string | null)[] {
	const verdicts = parseVerdicts(notes);
	const hash = canvasHash(studio);
	const statePath = join(critic.dir, LAST_REVIEWED);
	const tmp = `${statePath}.${process.pid}.${Date.now()}.tmp`;
	writeFileSync(tmp, JSON.stringify({ canvasSha256: hash ?? null, occasion, at, verdicts }) + "\n");
	renameSync(tmp, statePath);
	return verdicts;
}

interface Member { label: string; args: string[]; host?: "claude-code" }

export interface Critic {
	council?: Member[];
	args: string[];
	dir: string;
}

/** "sitting": at the end of a sitting; "asked": the painter called ask_critic. */
export type Occasion = "sitting" | "asked";

const HEADER: Record<Occasion, string> = {
	sitting: "From the critic's visit at the end of a sitting:",
	asked: "From the critic's visit you asked for:",
};

export function criticFromEnv(env: Record<string, string | undefined> = process.env): Critic | undefined {
	if (!env.PAINTER_CRITIC) return undefined;
	const c = JSON.parse(env.PAINTER_CRITIC);
	if (!Array.isArray(c?.args) || !c.args.every((a: unknown) => typeof a === "string") || typeof c.dir !== "string" || !c.dir) {
		throw new Error(`PAINTER_CRITIC: want {"args": [pi arguments], "dir": "a folder"}`);
	}
	if (c.council !== undefined) {
		if (!Array.isArray(c.council) || c.council.length < 2 || c.council.length > 26 ||
			c.council.some((m: Member) => !m || typeof m.label !== "string" || !m.label.trim() ||
				(m.host !== undefined && m.host !== "claude-code") ||
				!Array.isArray(m.args) || !m.args.every(a => typeof a === "string")) ||
			new Set(c.council.map((m: Member) => m.label.trim())).size !== c.council.length) throw new Error("Expected 2 to 26 distinct critics");
		return { args: c.args, dir: c.dir, council: c.council };
	}
	return { args: c.args, dir: c.dir };
}

/** What the critic may read: the journal, the painter's note to it and the easel's looks; the file, or undefined. */
export function criticReadable(studio: string, path: string): string | undefined {
	const real = studioPath(studio, path);
	if (!real) return undefined;
	const rel = relative(realpathSync(studio), real).split(sep).join("/");
	return real === studioPath(studio, JOURNAL) || real === studioPath(studio, TO_CRITIC) || (rel.startsWith("out/easel/") && rel.endsWith(".png")) ? real : undefined;
}

/** The journal's latest list of open passages (journal.ts), or undefined. */
function journalPassages(studio: string): string | undefined {
	const path = join(studio, JOURNAL);
	return existsSync(path) ? openPassages(readFileSync(path, "utf8")) : undefined;
}

/** The message that opens a visit. */
export function visitMessage(studio: string, occasion: Occasion, visitNumber = 1): string {
	const why = occasion === "sitting"
		? "The painter has just ended a sitting at the easel, and you've come to see the painting."
		: "The painter has asked you to visit while it works, and you've come to see the painting.";
	const revisit = visitNumber >= 4
		? ` This is visit ${visitNumber} on this painting. After settling your verdict from the canvas, check the journal so you do not reopen a choice the painter weighed and defended unless a visible structural break remains.`
		: "";
	const read = existsSync(join(studio, TO_CRITIC))
		? `read the painter's journal, ${JOURNAL}, and its note to you, ${TO_CRITIC}.`
		: `read the painter's journal, ${JOURNAL}. The painter hasn't left you a note.`;
	const gets = occasion === "sitting"
		? `It is saved in the studio as ${CRITIQUE}, and the painter gets it at the start of its next sitting.`
		: `The painter reads it as soon as you finish, and it is saved in the studio as ${CRITIQUE}.`;
	return [
		why + revisit,
		"First use `look` on the whole canvas, finish your visual checks, and settle your verdict privately. Only then " + read +
			" Read through the last page of the journal for context without letting its tone flip your verdict.",
		"Open your reply with exactly `Verdict: finished` or `Verdict: not finished`. " +
			"Reject for visible structural breaks — unfinished coverage, ungrounded forms, broken light/reflection/value, accidental seams/patches, or an unresolved major passage. Approve cleanly when structure holds and remaining ideas are only polish or how you would paint it differently. " +
			"Before calling it finished, check the entire painting at full detail with `look` and `survey: true`. " +
			"Say what holds the picture together and what you would protect. " +
			"If finished, write one short paragraph (2-4 sentences) and stop. No caveats, optional tweaks, or recheck requests. " +
			"Otherwise write two short paragraphs: lead with the single most important concrete structural defect, locate it, explain its effect on the whole, " +
			"and offer a method only as one way to try. The painter knows the code, masks and mixtures and decides how to proceed. " +
			"Add at most one genuinely independent second concern — never a third, and never micro-nits. " +
			"Leave your report unsigned and omit model names. Your last message is your report. " + gets,
	].join("\n\n");
}

/** pi's arguments for a visit; sessions is the visit's own session folder, here is this folder. */
export function criticArgs(studio: string, critic: Critic, occasion: Occasion, sessions: string, here = import.meta.dirname, visitNumber = 1): string[] {
	return ["--print", "--no-extensions", "-e", join(here, "critic.ts"), "--system-prompt", join(here, "critic_system_prompt.md"),
		"--tools", "look,read", "--no-context-files", "--no-skills", "--no-prompt-templates", "--no-approve", "--no-mcp",
		"--session-dir", sessions, ...critic.args, visitMessage(studio, occasion, visitNumber)];
}

const stamp = () => new Date().toISOString().replace(/[:.]/g, "-");

/**
 * The visit's reply from its session: the last assistant message that is text with no pending tool
 * call (the house runner's session_reply). On the Anthropic/pi-black path pi --print has left stdout
 * empty while the session kept the text (notes/handoff-2026-10-02.md), so the session comes first.
 */
export function sessionReply(sessions: string): string | undefined {
	if (!existsSync(sessions)) return undefined;
	let lastAssistant = true;
	for (const f of readdirSync(sessions).filter((f) => f.endsWith(".jsonl")).sort().reverse()) {
		for (const line of readFileSync(join(sessions, f), "utf8").split("\n").reverse()) {
			let m: { role?: string; stopReason?: string; errorMessage?: string; content?: { type?: string; text?: string }[] } | undefined;
			try {
				m = JSON.parse(line).message;
			} catch {
				continue;
			}
			if (m?.role !== "assistant") continue;
			if (lastAssistant && (m.stopReason === "error" || m.stopReason === "aborted")) {
				throw new Error(`the critic couldn't visit: ${m.errorMessage || m.stopReason}`);
			}
			lastAssistant = false;
			if (m.stopReason === "error" || m.stopReason === "aborted" || !Array.isArray(m.content)) continue;
			if (m.content.some((p) => p.type === "toolCall")) continue;
			const text = m.content.filter((p) => p.type === "text").map((p) => p.text ?? "").join("\n").trim();
			if (text) return text;
		}
	}
	return undefined;
}

function sessionError(sessions: string): string | undefined {
	if (!existsSync(sessions)) return undefined;
	for (const f of readdirSync(sessions).filter((f) => f.endsWith(".jsonl")).sort().reverse()) {
		for (const line of readFileSync(join(sessions, f), "utf8").split("\n").reverse()) {
			let m: { role?: string; stopReason?: string; errorMessage?: string } | undefined;
			try {
				m = JSON.parse(line).message;
			} catch {
				continue;
			}
			if (m?.role !== "assistant") continue;
			return m.stopReason === "error" ? (m.errorMessage || "error") : undefined;
		}
	}
	return undefined;
}

/** Keep the painter's note to the critic (ask_critic's note) for this and later visits. */
export function leaveNote(studio: string, critic: Critic, note: string): void {
	mkdirSync(critic.dir, { recursive: true });
	const history = join(critic.dir, "notes-to-critic.jsonl");
	publishNotes(studio, "to-critic", "ask_critic", [
		{ path: join(studio, TO_CRITIC), slot: "current", text: note.trimEnd() + "\n" },
		{ path: history, root: critic.dir, slot: "history", text: (existsSync(history) ? readFileSync(history, "utf8") : "") + JSON.stringify({ at: new Date().toISOString(), note }) + "\n", independent: true },
	]);
}

async function review(studio: string, critic: Critic, occasion: Occasion, signal: AbortSignal | undefined, pi: string, sessions: string, visitNumber: number, host?: Member["host"], limitWait: LimitWait = LIMIT_WAIT, label?: string) {
	let attempt = 0;
	let refreshedAuth = false;
	let limitSince: number | undefined;
	while (true) {
		const dir = attempt === 0 ? sessions : join(sessions, `retry-${attempt}`);
		try {
			return await runReview(studio, critic, occasion, signal, pi, dir, visitNumber, host);
		} catch (error) {
			if (signal?.aborted) throw error;
			const e = error as Error & { stderr?: string; stdout?: string };
			const limitText = [e.message, e.stderr, e.stdout].find((text) => usageLimit(text));
			if (limitText) {
				const now = Date.now();
				limitSince ??= now;
				const wait = limitWaitMs(limitText, limitSince, now, limitWait);
				const who = label ? `${label}: ` : "";
				if (wait === undefined) {
					console.error(`critic: ${who}usage limit since ${new Date(limitSince).toISOString()}; giving up`);
					throw error;
				}
				const mins = Math.round(wait / 60_000);
				console.error(`critic: ${who}usage limit; trying again in ${mins} min`);
				appendFileSync(join(critic.dir, "visits.log"), `${stamp()} ${occasion}: ${who}usage limit; trying again in ${mins} min\n`);
				if (!(await sleepForLimit(wait, signal)) || signal?.aborted) throw new Error("Operation aborted");
				attempt += 1;
				continue;
			}
			// Codex can reject a token while Pi still sees over a day left on it.
			const codex = critic.args.some((arg, i) => arg === "--provider" && critic.args[i + 1] === "openai-codex");
			if (refreshedAuth || host || !codex || !/authentication token has expired/i.test(String(error))) throw error;
			refreshedAuth = true;
			const refreshed = await new Promise<boolean>(resolve => {
				const auth = spawn(pi, ["auth", "print-bearer-token", "--provider", "openai-codex", "--min-expiry", "48h"],
					{ cwd: studio, stdio: "ignore", signal, timeout: 30000 });
				auth.on("error", () => resolve(false));
				auth.on("close", code => resolve(code === 0));
			});
			if (!refreshed || signal?.aborted) throw error;
			attempt += 1;
		}
	}
}

async function runReview(studio: string, critic: Critic, occasion: Occasion, signal: AbortSignal | undefined, pi: string, sessions: string, visitNumber: number, host?: Member["host"]) {
	if (signal?.aborted) throw new Error("Operation aborted");
	let timedOut = false;
	const { code, out, err, reply } = await new Promise<{ code: number | null; out: string; err: string }>((done, fail) => {
		const command = host === "claude-code"
			? ["claude", ...critic.args, visitMessage(studio, occasion, visitNumber)]
			: [pi, ...criticArgs(studio, critic, occasion, sessions, import.meta.dirname, visitNumber)];
		const p = spawn("node", [join(import.meta.dirname, "visit-process.ts"), ...command],
			{ cwd: studio, stdio: ["pipe", "pipe", "pipe"], detached: true });
		const kill = () => p.stdin.end();
		const timeout = setTimeout(() => {
			timedOut = true;
			kill();
		}, 20 * 60_000);
		const cleanup = () => {
			clearTimeout(timeout);
			signal?.removeEventListener("abort", kill);
		};
		signal?.addEventListener("abort", kill, { once: true });
		p.stdin.on("error", () => {});
		let out = "";
		let err = "";
		p.stdout.on("data", (d) => (out += d));
		p.stderr.on("data", (d) => (err += d));
		p.on("error", (e) => (cleanup(), fail(e)));
		p.on("close", (code) => (cleanup(), done({ code, out, err })));
	}).then((result) => ({
		...result,
		reply: (result.code === 0 ? sessionReply(sessions) : undefined) ?? result.out.trim(),
	}));
	const failure = signal?.aborted ? "Operation aborted"
		: timedOut ? "critic timed out after 20 minutes and was stopped"
		: code !== 0 || !reply
			? `the critic couldn't visit: ${(code !== 0 ? sessionError(sessions) : undefined) || err.trim().split("\n").at(-1) || (code !== 0 ? out.trim().split("\n").at(-1) : "") || `exit ${code}`}`
			: undefined;
	if (failure) {
		const error = new Error(failure) as Error & { stderr?: string; stdout?: string };
		error.stderr = err;
		error.stdout = out;
		throw error;
	}
	return { reply, err, chars: out.trim().length };
}

function countWord(n: number, capital = false): string {
	const word = n === 2 ? "two" : n === 3 ? "three" : String(n);
	return capital ? word[0].toUpperCase() + word.slice(1) : word;
}

async function reports(studio: string, critic: Critic, occasion: Occasion, signal: AbortSignal | undefined, pi: string, sessions: string, visitNumber: number, limitWait: LimitWait) {
	if (!critic.council) return { ...await review(studio, critic, occasion, signal, pi, sessions, visitNumber, undefined, limitWait), labels: undefined };
	// ask_critic is sequential. Each reader gets its own session, and neither
	// report is published until both have returned.
	const canvas = join(studio, "out/easel/painting/committed.lua");
	const before = readFileSync(canvas);
	// The letters belong to this visit only. Keep attribution out of all studio files.
	const members = [...critic.council];
	for (let i = members.length - 1; i > 0; i--) {
		const j = randomInt(i + 1);
		[members[i], members[j]] = [members[j], members[i]];
	}
	const results = await Promise.allSettled(members.map((member, i) =>
		review(studio, {args: member.args, dir: critic.dir}, occasion, signal, pi, join(sessions, String(i + 1)), visitNumber, member.host, limitWait, member.label)));
	if (signal?.aborted) throw new Error("Operation aborted");
	if (!before.equals(readFileSync(canvas))) throw new Error("Canvas changed during review. Ask again on the current painting.");
	const err = results.map((r, i) => members[i].label + ": " + (r.status === "fulfilled" ? r.value.err || "ok" : String(r.reason))).join("\n");
	const failed = results.filter(r => r.status === "rejected").length;
	const succeeded = members.length - failed;
	if (!succeeded) {
		throw new Error(members.length === 2 ? "Neither critic could visit." : "None of the critics could visit.", { cause: err });
	}
	const others = failed === 1 ? "The other" : "The others";
	const intro = failed
		? `${succeeded === 1 ? "Only one critic" : `${succeeded} of ${members.length} critics`} returned a report. ${others} gave no opinion.`
		: `${countWord(members.length, true)} independent readings in random order. The letters apply only to this visit. You decide which observations matter.`;
	const sections = results.map((r, i) => `## Critic ${String.fromCharCode(65 + i)}\n\n` +
		(r.status === "fulfilled" ? r.value.reply : "Visit unavailable. No verdict from this critic."));
	const reply = [intro, ...sections].join("\n\n");
	return { reply, err: err + "\n", labels: members.map(m => m.label), chars: reply.length };
}

/** Pi serializes only content to the model. The viewer reads attribution from session metadata. */
export async function askCritic(studio: string, critic: Critic, signal?: AbortSignal, pi = "pi", limitWait = limitWaitFromEnv()) {
	const { notes, labels } = await visitReport(studio, critic, "asked", signal, pi, limitWait).catch(error => {
		if (signal?.aborted) throw error;
		// Provider errors can contain a model name. The full diagnostic stays in visits.log.
		throw new Error("The critic could not leave a report.");
	});
	return { content: [{ type: "text" as const, text: notes }], details: labels ? { criticLabels: labels } : {} };
}

export async function visit(studio: string, critic: Critic, occasion: Occasion, signal?: AbortSignal, pi = "pi", limitWait = limitWaitFromEnv()): Promise<string> {
	return (await visitReport(studio, critic, occasion, signal, pi, limitWait)).notes;
}

export async function visitReport(studio: string, critic: Critic, occasion: Occasion, signal: AbortSignal | undefined, pi = "pi", limitWait = limitWaitFromEnv()) {
	if (signal?.aborted) throw new Error("Operation aborted");
	mkdirSync(critic.dir, { recursive: true });
	const visitNumber = visitCount(critic) + 1;
	const started = stamp();
	const sessions = join(critic.dir, "sessions", started);
	try {
		const { reply, err, labels, chars } = await reports(studio, critic, occasion, signal, pi, sessions, visitNumber, limitWait);
		const notes = `${HEADER[occasion]}\n\n${reply}\n`;
		rmSync(notePath(studio, VISIT_FAILED, "ask_critic"), { force: true });
		publishNotes(studio, "critic", "ask_critic", [
			{ path: join(studio, CRITIQUE), slot: "current", text: notes },
			{ path: join(critic.dir, `${started}-${occasion}.md`), root: critic.dir, slot: `${started}-${occasion}.md`, text: notes, independent: true },
		], signal);
		const verdicts = recordReview(studio, critic, occasion, started, notes);
		appendFileSync(join(critic.dir, "visits.log"), `${started} ${occasion}: exit 0, ${chars} characters\n${err}`);
		return { notes, labels, verdicts };
	} catch (error) {
		appendFileSync(join(critic.dir, "visits.log"), `${started} ${occasion}: failed: ${(error as Error).cause ?? (error as Error).message}\n`);
		const path = notePath(studio, VISIT_FAILED, "ask_critic");
		mkdirSync(dirname(path), { recursive: true });
		writeFileSync(path, "");
		throw error;
	}
}

/**
 * What opens a later sitting with PAINTER_OPEN_PASSAGES=1 (the house runner from r41), after the runner's
 * message: the journal's latest list of open passages and, with a critic, its latest notes.
 */
export function passagesToTakeUp(studio: string, critic: boolean | number): string {
	const count = typeof critic === "number" ? critic : (critic ? 1 : 0);
	const passages = journalPassages(studio);
	const parts = ["## Passages you left open"];
	parts.push(passages
		? `Your open passages, from your journal handoff (${JOURNAL}), quoted as you wrote them. They are what you noted last time, not the order of work: weigh each against the picture as a whole.\n\n${quote(passages)}`
		: `Your journal has no \`${OPEN_PASSAGES}\` list yet. Any passages your last handoff left open are in your journal, quoted below under "Your journal".`);
	const path = join(studio, CRITIQUE);
	const failed = count > 0 && existsSync(join(studio, VISIT_FAILED));
	if (count > 0 && existsSync(path)) {
		const isCouncil = count >= 2;
		const heading = isCouncil ? "## The critics' last visit" : "## The critic's last visit";
		const lead = isCouncil
			? (failed
				? `The critics' last visit failed, so they left no new notes. Notes from an earlier visit (${CRITIQUE}) are below, quoted as they wrote them. They don't cover anything you've painted since that visit. `
				: `The critics' notes from their last visit (${CRITIQUE}), quoted as they wrote them. `) +
				`They are ${countWord(count)} independent readings, not your list, and they need no answer. If one of them names a large weakness you can see too, especially in drawing, light, depth or paint handling, that is a good next campaign. Leave the rest. ` +
				"A point isn't first just because it is named: it competes with whatever would do most for the picture now. They don't see your code, masks or mixtures, so a method " + (count === 2 ? "either" : "any of them") + " suggests is one way to try, at the passage's real scale. " +
				"If the critics call the picture finished and you genuinely agree without making new marks in this sitting, take a whole-canvas look in normal color, record your reflections in your journal and call `finish_painting`; if you paint, end this sitting so you return with fresh eyes and a fresh critic visit before finishing."
			: (failed
				? `The critic's last visit failed, so it left no new notes. Its notes from an earlier visit (${CRITIQUE}) are below, quoted as the critic wrote them. They don't cover anything you've painted since that visit. `
				: `The critic's notes from its last visit (${CRITIQUE}), quoted as the critic wrote them. `) +
				"They are its view of the picture, not your list, and they need no answer. If it names a large weakness you can see too, especially in drawing, light, depth or paint handling, that is a good next campaign. Leave the rest. " +
				"A point isn't first just because it is named: it competes with whatever would do most for the picture now. It doesn't see your code, masks or mixtures, so a method it suggests is one way to try, at the passage's real scale. " +
				"When it says the picture is finished and you genuinely agree without making new marks in this sitting, take a whole-canvas look in normal color, record your reflections in your journal and call `finish_painting`; if you paint, end this sitting so you return with fresh eyes and a fresh critic visit before finishing.";
		parts.push(heading, `${lead}\n\n${quote(readFileSync(path, "utf8").trimEnd())}`);
	} else if (failed) {
		parts.push(count >= 2 ? "## The critics' last visit" : "## The critic's last visit",
			count >= 2 ? "The critics' last visit failed, so they left no notes." : "The critic's last visit failed, so it left no notes.");
	}
	return parts.join("\n\n");
}

/** What a later sitting's opening or compaction handoff adds after the summary: the critic's latest notes, if there are any. */
export function sittingCritique(studio: string, options: { compaction?: boolean } = {}): string {
	const path = join(studio, CRITIQUE);
	const failed = existsSync(join(studio, VISIT_FAILED));
	if (!existsSync(path)) return failed ? "\n\n## The critic's notes\n\nThe critic's last visit failed, so it left no notes." : "";
	const lead = failed
		? "The critic's last visit failed, so it left no new notes. These are from an earlier visit and don't cover anything you've painted since. Quoted as the critic wrote them:"
		: options.compaction
			? "Notes from an earlier critic visit. They may predate marks you painted since that visit; weigh them against the current canvas as you see it. Quoted as the critic wrote them:"
			: "Quoted as the critic wrote them:";
	return `\n\n## The critic's notes (${CRITIQUE})\n\n${lead}\n\n${quote(readFileSync(path, "utf8").trimEnd())}`;
}
