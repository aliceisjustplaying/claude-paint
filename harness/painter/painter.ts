/**
 * Painter session hygiene. Load with `pi --no-extensions -e harness/painter/painter.ts ...`.
 *
 * 1. The system prompt is only what we give the painter: `--system-prompt` supplies the
 *    preamble, and this handler drops everything pi would otherwise add around it from the
 *    machine's global setup (the agent-directory APPEND_SYSTEM.md "addendum", context files,
 *    skills, tool guidelines). Pi's own <cwd> section stays.
 * 2. The painter's tools are the easel's (easel-tools.ts: paint, look, note, status, log) and
 *    `read` inside the studio. No shell: no network, no other studios, no processes to see,
 *    nothing of this machine's setup in the environment. They run one at a time (pi runs the
 *    tool calls of one message in parallel; two chunks must not race).
 * 3. image-history.ts budgets the complete image history separately from one survey.
 *    Painter and critic share the same turn-boundary compaction policy.
 * 4. Input tokens per minute (pace.ts): with PAINTER_INPUT_TPM set, each request waits until
 *    the input tokens of the last minute's requests plus its own fit that budget; and a
 *    per-minute quota 429 (Google's `...PerMinute` quota ids) is made retryable for pi's
 *    retry, which otherwise skips it for mentioning "quota exceeded" and "billing".
 * 5. Every painter sees its looks at its provider's best image resolution (vision.ts): Gemini's
 *    ultra-high media resolution, OpenAI's `detail: "high"`.
 * 6. After a compaction the painter sees the canvas as it was when the summary was written: the
 *    summary names a fresh whole-canvas look (summary.ts), and each request shows that image
 *    right after the summary. A later sitting (PAINTER_SITTING_RECOVERY=1, set by the runner)
 *    opens with the same sections as a compaction summary and the same fresh look.
 * 7. A usage limit that resets with time (limits.ts) doesn't end the sitting: the run waits until
 *    the limit should have lifted and then asks again with the conversation as it was, nothing
 *    added (PAINTER_LIMIT_PROBE_S and PAINTER_LIMIT_GIVE_UP_H change the waits).
 * 8. With PAINTER_CRITIC (visit.ts), a critic visits: at the end of each sitting and when the painter
 *    calls ask_critic. A later sitting opens with the critic's latest notes after the summary.
 * 9. With PAINTER_OPEN_PASSAGES=1 (the house runner from r41 sets it with PAINTER_SITTING_RECOVERY), a later
 *    sitting opens with the passages to take up (visit.ts): the open passages from the painter's journal
 *    handoff and, with a critic, its latest notes, after the runner's message; the summary follows them.
 * The PAINTER_* variables are read once and removed from the environment.
 */
import { Type } from "@earendil-works/pi-ai";
import { createReadToolDefinition, defineTool, type ExtensionAPI, type ExtensionContext } from "@earendil-works/pi-coding-agent";
import { buildSummary, CANVAS_VIEW } from "./summary.ts";
import { registerEaselTools } from "./easel-tools.ts";
import vision from "./vision.ts";
import { imageHistory } from "./image-history.ts";
import { requestTokens, retryablePerMinuteQuota, TokenPace, tokensPerMinuteFromEnv } from "./pace.ts";
import { limitWaitFromEnv, limitWaitMs, sleepForLimit, usageLimit } from "./limits.ts";
import { alreadyReviewed, askCritic, CRITIQUE, criticFromEnv, leaveNote, passagesToTakeUp, sittingCritique, TO_CRITIC, visitReport } from "./visit.ts";
import { isFinished } from "./finish.ts";
import { registerInbox } from "./inbox.ts";
import { bindHostCancellation } from "./host-cancellation.ts";

/** The system prompt is only what --system-prompt gives (the critic's session uses this too). */
export function onlyOurSystemPrompt(pi: ExtensionAPI) {
	pi.on("before_agent_start", (event) => {
		const options = event.systemPromptOptions;
		// system_prompt.md may open with an HTML comment for us (e.g. its DRAFT marker): not for the painter.
		if (options.customPrompt) options.customPrompt = options.customPrompt.replace(/^\s*<!--[\s\S]*?-->\s*/, "");
		options.appendSystemPrompt = "";
		options.contextFiles = [];
		options.skills = [];
		options.promptGuidelines = [];
		options.toolGuidelines = {};
	});
}

export default function painter(pi: ExtensionAPI) {
	onlyOurSystemPrompt(pi);

	const history = imageHistory(pi, "painter");
	const limits = history.batch;
	const tpm = tokensPerMinuteFromEnv();
	const limitWait = limitWaitFromEnv();
	let sittingRecovery = process.env.PAINTER_SITTING_RECOVERY === "1";
	const sittingPainted = process.env.PAINTER_SITTING_PAINTED === "1";
	const passagesMode = process.env.PAINTER_OPEN_PASSAGES;
	const critic = criticFromEnv();
	let sitting = new AbortController();
	let openingPrepared = false;
	let recovery: Promise<unknown> | undefined;
	let unbind: (() => void) | undefined;
	function bindCancellation(ctx?: ExtensionContext) {
		if (unbind || !ctx?.sessionManager) return;
		unbind = bindHostCancellation(ctx.sessionManager, () => {
			sitting.abort();
			return recovery?.then(() => {}, () => {});
		});
	}
	pi.on("session_start", (_event, ctx) => bindCancellation(ctx));
	pi.on("before_agent_start", (_event, ctx) => {
		bindCancellation(ctx);
		if (!openingPrepared) sitting = new AbortController();
		openingPrepared = false;
		limited = undefined;
		pendingLimit = false;
	});
	pi.on("agent_settled", () => sitting.abort());
	pi.on("session_shutdown", async () => {
		sitting.abort();
		await recovery?.catch(() => {});
		unbind?.();
		unbind = undefined;
	});
	for (const k of ["PAINTER_MAX_IMAGES", "PAINTER_MAX_IMAGE_MB", "PAINTER_INPUT_TPM", "PAINTER_LIMIT_PROBE_S", "PAINTER_LIMIT_GIVE_UP_H", "PAINTER_SITTING_RECOVERY", "PAINTER_SITTING_PAINTED", "PAINTER_OPEN_PASSAGES", "PAINTER_CRITIC"]) delete process.env[k];
	const studio = process.cwd();
	const read = createReadToolDefinition(studio);
	const views = new Map<string, unknown[]>();
	/** The image blocks of a canvas view in the studio (successful reads cached). */
	async function viewImages(path: string, ctx: Parameters<typeof read.execute>[4], signal?: AbortSignal): Promise<unknown[]> {
		if (signal?.aborted) return [];
		let imgs = views.get(path);
		if (!imgs) {
			try {
				const r = await read.execute("canvas-view", { path }, signal, undefined, ctx);
				imgs = r.content.filter((c) => c.type === "image");
			} catch {
				imgs = [];
			}
			if (imgs.length) {
				views.clear();
				views.set(path, imgs);
			}
		}
		return imgs;
	}
	const unavailableView = (path: string) => `Canvas image unavailable: the summary names a saved canvas PNG at ${path}, but it could not be attached, so that image has not been shown.`;

	// a later sitting opens with what a compaction summary holds, and the canvas as it is
	pi.on("input", async (event, ctx) => {
		bindCancellation(ctx);
		if (!event.streamingBehavior && ctx.isIdle?.() !== false) {
			sitting = new AbortController();
			openingPrepared = true;
		}
		if (!sittingRecovery) return { action: "continue" as const };
		sittingRecovery = false;
		const signal = ctx.signal ? AbortSignal.any([sitting.signal, ctx.signal]) : sitting.signal;
		const opening = (async () => {
			if (signal.aborted) return { action: "handled" as const };
			// Mode 1 already puts the list beside the critique. Mode 0 opts out.
			const { summary } = await buildSummary(studio, [], signal, "", passagesMode === undefined);
			if (signal.aborted) return { action: "handled" as const };
			const view = CANVAS_VIEW.exec(summary)?.[1];
			const images = view ? await viewImages(view, ctx, signal) : [];
			if (signal.aborted) return { action: "handled" as const };
			let text = passagesMode === "1"
				? `${event.text}\n\n${passagesToTakeUp(studio, critic ? (critic.council ? critic.council.length : 1) : 0)}\n\n${summary}`
				: `${event.text}\n\n${summary}${critic ? sittingCritique(studio) : ""}`;
			if (view && !images.length) text += `\n\n${unavailableView(view)}`;
			return { action: "transform" as const, text, images: [...(event.images ?? []), ...(images as never[])] };
		})();
		recovery = opening;
		try {
			return await opening;
		} finally {
			recovery = undefined;
			if (signal.aborted) {
				sittingRecovery = true;
				openingPrepared = false;
			}
		}
	});
	registerInbox(pi);
	const pace = tpm ? new TokenPace(tpm) : undefined;
	let lastRequest = 0;
	// the latest usage-limit error of this run, and since when the limit has held
	let limited: { text: string; since: number } | undefined;
	let pendingLimit = false;

	pi.on("context", async (event, ctx) => {
		const signal = ctx.signal ? AbortSignal.any([sitting.signal, ctx.signal]) : sitting.signal;
		// after each compaction summary, the canvas view it names (the session file holds the summary only)
		let shown = false;
		const withViews: typeof event.messages = [];
		for (const m of event.messages) {
			withViews.push(m);
			const summary = (m as { role?: string; summary?: string }).role === "compactionSummary" ? (m as { summary?: string }).summary : undefined;
			const view = summary ? CANVAS_VIEW.exec(summary)?.[1] : undefined;
			const images = view ? await viewImages(view, ctx, signal) : [];
			if (view) {
				withViews.push({ role: "custom", customType: "painter-canvas-view", display: false, timestamp: (m as { timestamp?: number }).timestamp ?? 0,
					content: [{ type: "text", text: images.length ? `The canvas as it was when this was written (${view}):` : unavailableView(view) }, ...images] } as never);
				shown = true;
			}
		}
		const { messages, dropped } = history.prepare(withViews, ctx.model);
		if (pace) {
			const wait = pace.waitMs(lastRequest, Date.now());
			if (wait > 0) await new Promise<void>((resolve) => {
				if (signal?.aborted) return resolve();
				const signals = ctx.signal ? [sitting.signal, ctx.signal] : [sitting.signal];
				const done = () => {
					clearTimeout(timer);
					for (const signal of signals) signal.removeEventListener("abort", done);
					resolve();
				};
				const timer = setTimeout(done, wait);
				for (const signal of signals) signal.addEventListener("abort", done, { once: true });
			});
		}
		return dropped > 0 || shown ? { messages } : undefined;
	});

	pi.on("message_end", (event) => {
		const m = event.message as { role?: string; stopReason?: string; errorMessage?: string; usage?: Parameters<typeof requestTokens>[0] };
		if (m.role !== "assistant") return undefined;
		const tokens = requestTokens(m.usage);
		if (tokens > 0) {
			lastRequest = tokens;
			pace?.record(tokens, Date.now());
		}
		if (m.stopReason === "error" && usageLimit(m.errorMessage)) {
			limited = { text: m.errorMessage!, since: limited?.since ?? Date.now() };
			pendingLimit = true;
		} else if (m.stopReason !== "error") limited = undefined;
		const retryable = m.stopReason === "error" ? retryablePerMinuteQuota(m.errorMessage) : undefined;
		return retryable ? { message: { ...event.message, errorMessage: retryable } as typeof event.message } : undefined;
	});

	// a run that ended on a usage limit waits, then goes on with nothing added to the conversation:
	// the errored response is left out of the model's context (a context_edit; the session file
	// keeps it), so the next request is the conversation as it was before the limit
	pi.on("agent_before_settle", async (event, ctx) => {
		const last = event.context.contextEntries.at(-1);
		const m = last?.sourceEntry.type === "message"
			? (last.sourceEntry as { message: { role?: string; stopReason?: string; errorMessage?: string } }).message
			: undefined;
		// A later extension (e.g. pi-black) may rewrite errorMessage after painter.ts's message_end ran.
		if (!pendingLimit && m?.role === "assistant" && m.stopReason === "error" && usageLimit(m.errorMessage)) {
			limited = { text: m.errorMessage!, since: limited?.since ?? Date.now() };
			pendingLimit = true;
		}
		if (!pendingLimit || !limited) {
			// the end of the sitting: the critic's visit (not after a usage limit, after finish_painting,
			// or when the canvas has not changed since the last completed visit)
			if (critic) {
				if (isFinished(studio)) {
					pi.appendEntry?.("claude-paint-critic", { occasion: "sitting", skipped: "painting-finished" });
				} else if (alreadyReviewed(studio, critic)) {
					pi.appendEntry?.("claude-paint-critic", { occasion: "sitting", skipped: "canvas-unchanged" });
				} else {
					try {
						const { notes, labels } = await visitReport(studio, critic, "sitting", ctx.signal ? AbortSignal.any([sitting.signal, ctx.signal]) : sitting.signal, "pi", limitWait);
						pi.appendEntry?.("claude-paint-critic", { occasion: "sitting", notes, ...(labels ? { labels } : {}) });
					} catch (e) {
						pi.appendEntry?.("claude-paint-critic", { occasion: "sitting", error: (e as Error).message });
						console.error(`painter: ${(e as Error).message}`);
					}
				}
			}
			return undefined;
		}
		pendingLimit = false;
		const wait = limitWaitMs(limited.text, limited.since, Date.now(), limitWait);
		if (wait === undefined || !last || m?.role !== "assistant" || m.stopReason !== "error") {
			console.error(`painter: usage limit since ${new Date(limited.since).toISOString()}; settling on it`);
			return undefined;
		}
		const signal = ctx.signal ? AbortSignal.any([sitting.signal, ctx.signal]) : sitting.signal;
		if (signal?.aborted) return undefined;
		console.error(`painter: usage limit; asking again in ${Math.round(wait / 60_000)} min`);
		if (!(await sleepForLimit(wait, signal)) || signal?.aborted) return undefined;
		return { entries: [{ type: "context_edit" as const, targetId: last.sourceEntry.id, replacement: null }], continue: true };
	});

	registerEaselTools(pi, process.cwd(), limits, { paintedInSitting: sittingPainted });
	if (critic) {
		let askCount = 0;
		const MAX_ASKS_PER_SITTING = 3;
		pi.registerTool({
			...defineTool({
				name: "ask_critic",
				label: "ask_critic",
				description:
					"Ask the critic to visit the studio now. The critic looks at the painting and reads your journal and your note, " +
					`then writes back whether it thinks the picture is finished and, if not, what matters most to the picture and why. Its notes are this tool's reply, and are saved as ${CRITIQUE}. ` +
					"Use sparingly (at most 3 times per sitting; end this sitting for a fresh sitting and visit after that). " +
					`note: what you'd like the critic to know or look at; it stays in ${TO_CRITIC} for later visits until you leave another.`,
				parameters: Type.Object({ note: Type.Optional(Type.String()) }),
				async execute(_id, p, signal) {
					if (askCount >= MAX_ASKS_PER_SITTING) {
						throw new Error(`ask_critic: you have already asked the critic ${MAX_ASKS_PER_SITTING} times in this sitting; end this sitting to return with fresh eyes and the end-of-sitting critic visit`);
					}
					if (p.note?.trim()) leaveNote(studio, critic, p.note);
					const reply = await askCritic(studio, critic, signal ? AbortSignal.any([sitting.signal, signal]) : sitting.signal, "pi", limitWait);
					askCount += 1;
					return reply;
				},
			}),
			executionMode: "sequential",
		});
	}
	vision(pi);
}
