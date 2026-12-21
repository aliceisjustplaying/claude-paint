/**
 * Provider history has two different budgets. A survey is one batch of images.
 * It must not become a sliding window over all prior batches: changing an earlier
 * tool reply invalidates subsequent reasoning on Astra and Opus.
 */
import type { ExtensionAPI, ExtensionContext, TurnEndEvent } from "@earendil-works/pi-coding-agent";
import { type PruneLimits, limitsFromEnv, pruneImages } from "./context-images.ts";
import { buildSummary, fallbackSummary, quote, HEADER } from "./summary.ts";
import { sittingCritique } from "./visit.ts";

type Entry = TurnEndEvent["context"]["contextEntries"][number];
type Model = { provider: string; id: string };
type Images = { images: number; chars: number };

// Count base64 bytes independently of the context token meter. Leave room for
// text, signatures, JSON, and the extra canvas view attached after compaction.
export function historyLimits(model: Model | undefined, overrides: Record<string, string | undefined>) {
	const provider = model?.provider;
	const stable = provider === "anthropic" || provider === "openai-codex" || provider === "openai";
	if (!stable && !overrides.PAINTER_HISTORY_MB) return undefined;
	return limitsFromEnv({
		PAINTER_MAX_IMAGES: overrides.PAINTER_MAX_IMAGES?.trim() || "480",
		PAINTER_MAX_IMAGE_MB: overrides.PAINTER_HISTORY_MB?.trim() || overrides.PAINTER_MAX_IMAGE_MB?.trim() || "96",
	});
}

function count(content: unknown, size: Images) {
	if (!Array.isArray(content)) return;
	for (const block of content) if (block?.type === "image") {
		size.chars += block.data.length;
		size.images++;
	}
}

export function imageUsage(messages: readonly { role: string }[]): Images {
	const size = { images: 0, chars: 0 };
	for (const m of messages) if (m.role !== "assistant" && "content" in m) count(m.content, size);
	return size;
}

function fits(size: Images, limits: PruneLimits) {
	return size.images <= limits.maxImages && size.chars <= limits.maxImageChars;
}

// Work backwards by whole assistant/tool exchanges. Do not split a multi-call
// response, resurrect an older compaction, or keep an unbounded suffix of text.
export function recentStart(entries: readonly Entry[], latest: string, limits: PruneLimits) {
	let start = latest;
	let turns = 0;
	const size = { images: 0, chars: 0 };
	for (let i = entries.length - 1; i >= 0; i--) {
		const { sourceEntry: e, messages } = entries[i];
		if (e.type === "compaction") break;
		if (e.type !== "message") continue;
		for (const m of messages) if (m.role !== "assistant" && "content" in m) count(m.content, size);
		if (e.message.role !== "assistant") continue;
		if (size.images > limits.maxImages / 4 || size.chars > limits.maxImageChars / 4 || ++turns > 6) break;
		start = e.id;
	}
	return start;
}

type Branch = ReturnType<ExtensionContext["sessionManager"]["getBranch"]>;
function opening(branch: Branch) {
	for (const e of branch) {
		if (e.type !== "message" || e.message.role !== "user") continue;
		const c = e.message.content;
		const text = typeof c === "string" ? c : c.filter(b => b.type === "text").map(b => b.text).join("\n");
		// Recovery may already have appended the previous journal and painting.
		return text.split(/\n\n## (?:Passages you left open|BRIEF\.md)/)[0].slice(0, 8000);
	}
	return "";
}

// Carry the delivered messages, never their private metadata or a model's reasoning.
function reminders(branch: Branch, role: "painter" | "critic") {
	const lines: string[] = [];
	for (const e of branch) {
		if (e.type !== "message" || e.message.role !== "toolResult") continue;
		const m = e.message;
		if (role === "critic") {
			if (m.toolName !== "look" || m.isError) continue;
			const description = m.content.find(b => b.type === "text")?.text;
			if (description) lines.push(description.slice(-1200));
		} else if ((m.details as { painterInbox?: unknown })?.painterInbox) {
			const last = m.content.at(-1);
			if (last?.type === "text") lines.push(last.text);
		}
	}
	return lines.length ? "\n\n## " + (role === "critic" ? "Recent look receipts" : "Earlier studio messages") +
		"\n\n" + quote(lines.join("\n\n").slice(-8000)) : "";
}

export async function handoff(ctx: ExtensionContext, role: "painter" | "critic", signal?: AbortSignal, header = HEADER) {
	const branch = ctx.sessionManager.getBranch();
	const task = opening(branch);
	const recent = reminders(branch, role);
	if (role === "critic") {
		// No access to private painter files or the other critic's review.
		return { summary: "This is the same review, continued after compaction. Earlier images may be absent. " +
			"Reopen individual views as needed.\n\n" + quote(task) + recent, facts: {} };
	}
	const { cwd } = ctx;
	let summary: string;
	let facts: Record<string, unknown> = {};
	try {
		({ summary, facts } = await buildSummary(cwd, branch, signal, header));
	} catch (error) {
		summary = fallbackSummary(cwd);
		facts.error = String(error);
	}
	if (task) summary += "\n\n## Opening of this sitting\n\n" + quote(task);
	try {
		summary += sittingCritique(cwd, { compaction: true });
	} catch (error) {
		facts.critiqueError = String(error);
	}
	return { summary: summary + recent, facts };
}

// A single enormous exchange or a session resumed with a smaller budget may
// already exceed the limit before turn_end can run. Admission is chronological:
// appending another message can never change the projection of an earlier one.
function admit<M extends { role: string }>(messages: M[], limits: PruneLimits) {
	let images = 0, keptChars = 0, dropped = 0;
	const projected = messages.map(m => {
		if (m.role === "assistant" || !("content" in m) || !Array.isArray(m.content)) return m;
		const before = dropped;
		const content = m.content.map(b => {
			if (b?.type !== "image") return b;
			images++;
			if (images - dropped <= limits.maxImages && keptChars + b.data.length <= limits.maxImageChars) {
				keptChars += b.data.length;
				return b;
			}
			dropped++;
			return { type: "text", text: "[This image did not fit the request and was not shown. Reopen it separately if needed.]" };
		});
		return dropped === before ? m : { ...m, content };
	});
	return { messages: projected, images, dropped, keptChars };
}

export function imageHistory(pi: ExtensionAPI, role: "painter" | "critic") {
	const { PAINTER_MAX_IMAGES, PAINTER_MAX_IMAGE_MB, PAINTER_HISTORY_MB } = process.env;
	const overrides = { PAINTER_MAX_IMAGES, PAINTER_MAX_IMAGE_MB, PAINTER_HISTORY_MB };
	delete process.env.PAINTER_HISTORY_MB;
	if (PAINTER_HISTORY_MB) historyLimits(undefined, overrides);
	const batch = limitsFromEnv(overrides);
	pi.on("turn_end", async (event, ctx) => {
		const limits = historyLimits(ctx.model, overrides);
		if (!limits || event.outcome !== "completed" || !event.toolResults.length || ctx.signal?.aborted) return;
		const size = imageUsage(event.context.contextMessages);
		// The saved canvas is injected by the context hook, outside Pi's history.
		if (role === "painter" && event.context.contextMessages.some(m => m.role === "compactionSummary")) {
			size.images++;
			size.chars += Math.min(5_000_000, limits.maxImageChars / 4);
		}
		if (fits(size, limits)) return;
		const start = recentStart(event.context.contextEntries, event.messageEntryId, limits);
		const { summary, facts } = await handoff(ctx, role, ctx.signal);
		if (ctx.signal?.aborted) return;
		return { entries: [{
			type: "compaction" as const, summary, firstKeptEntryId: start,
			details: { type: "paint-image-budget", role, ...size, limits, ...facts },
		}] };
	});
	if (role === "critic") {
		pi.on("session_before_compact", async ({ preparation, signal }, ctx) => {
			const { summary } = await handoff(ctx, role, signal);
			return { compaction: { summary, firstKeptEntryId: preparation.firstKeptEntryId, tokensBefore: preparation.tokensBefore } };
		});
	}
	return {
		batch,
		prepare<M extends { role: string }>(messages: M[], model: Model | undefined) {
			const limits = historyLimits(model, overrides);
			const size = imageUsage(messages);
			// Other providers keep the existing policy. A legacy oversized resume
			// or a single oversized turn must still fit the transport.
			const cap = limits ?? batch;
			const result = fits(size, cap)
				? { messages, images: size.images, keptChars: size.chars, dropped: 0 }
				: limits ? admit(messages, limits) : pruneImages(messages, cap);
			const { images, keptChars, dropped } = result;
			pi.appendEntry(role + "-request-images", { images, kept: images - dropped, dropped, keptChars,
				maxImages: cap.maxImages, maxImageChars: cap.maxImageChars });
			return result;
		},
	};
}
