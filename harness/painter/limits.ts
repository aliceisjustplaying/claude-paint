/**
 * Usage limits that reset with time (OpenCode Go, Claude subscription 5-hour/7-day, and
 * ChatGPT/Codex usage windows).
 *
 * When a painter request ends on such a limit, painter.ts holds the run open at `agent_before_settle`
 * until the limit should have lifted, then asks pi for one more request (`continue: true`).
 * Pi leaves the errored response out of what the model sees, so the painter's next request is
 * its conversation as it was, with nothing added: no message about a connection or a wait.
 * If the limit is still there, that request fails the same way and the wait repeats. After
 * giveUpMs of limits in a row the run settles on the error, and the runner's own handling of
 * a limited sitting (r21_chains.py) takes over. Critic visits (visit.ts) wait out these limits
 * the same way between attempts so a temporary quota window doesn't drop critics from a visit.
 *
 * The patterns are the runner's (usage_limit, limit_reset_s): an empty credit balance or
 * admin-only workplace cap is not a usage limit, since waiting doesn't clear it.
 */

const USAGE_LIMIT = /GoUsageLimitError|FreeUsageLimitError|\busage limit (?:exceeded|reached)\b|\busage_limit_reached\b|\bhit (?:your |the )?(?:[\w-]+\s+)?usage limit\b|\bsubscription_sharing_usage_limit_exceeded\b/i;
const RESETS_IN = /(?:resets?|try again) in ~?((?:\s*[\d.]+\s*(?:days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)\b)+)/i;
const RESETS_AT = /\bresets?(?:\s+at)?\s+(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2}))/i;
const UNIT: Record<string, number> = { d: 86_400_000, h: 3_600_000, m: 60_000, s: 1_000 };

export function usageLimit(text: string | undefined): boolean {
	return !!text && USAGE_LIMIT.test(text);
}

/**
 * Milliseconds until the limit resets, from "Resets in 2hr 15min", "Try again in ~42 min",
 * or an ISO timestamp like "(resets 2026-12-24T02:40:00.000Z)", or undefined.
 */
export function limitResetMs(text: string, now = Date.now()): number | undefined {
	const rel = RESETS_IN.exec(text);
	if (rel) {
		let ms = 0;
		for (const [, v, u] of rel[1].matchAll(/([\d.]+)\s*([a-z]+)/gi)) ms += Number(v) * UNIT[u[0].toLowerCase()];
		return ms;
	}
	const abs = RESETS_AT.exec(text);
	if (abs) {
		const at = Date.parse(abs[1]);
		if (Number.isFinite(at)) return Math.max(0, at - now);
	}
	return undefined;
}

export interface LimitWait {
	probeMs: number;     // the wait when the error names no reset time (the runner's LIMIT_PROBE_S)
	giveUpMs: number;    // limits in a row for this long: settle on the error (the runner's LIMIT_GIVE_UP_H)
}

export const LIMIT_WAIT: LimitWait = { probeMs: 30 * 60_000, giveUpMs: 24 * 3_600_000 };

const MAX_TIMER_MS = 2_147_483_647;

/** LIMIT_WAIT with PAINTER_LIMIT_PROBE_S and PAINTER_LIMIT_GIVE_UP_H from `env` where set. */
export function limitWaitFromEnv(env: NodeJS.ProcessEnv = process.env): LimitWait {
	const probe = env.PAINTER_LIMIT_PROBE_S, giveUp = env.PAINTER_LIMIT_GIVE_UP_H;
	const w = { ...LIMIT_WAIT };
	if (probe !== undefined) {
		const ms = Number(probe) * 1000;
		if (!(ms >= 0 && ms <= MAX_TIMER_MS)) throw new Error(`PAINTER_LIMIT_PROBE_S=${probe}: want seconds, at most ${MAX_TIMER_MS / 1000}`);
		w.probeMs = ms;
	}
	if (giveUp !== undefined) {
		const ms = Number(giveUp) * 3_600_000;
		if (!(ms >= 0 && Number.isFinite(ms))) throw new Error(`PAINTER_LIMIT_GIVE_UP_H=${giveUp}: want finite hours`);
		w.giveUpMs = ms;
	}
	return w;
}

/**
 * How long to wait before asking again after a limit error with `text`, or undefined to settle
 * on the error: the limit has held since `since` for giveUpMs or more.
 */
export function limitWaitMs(text: string, since: number, now: number, w: LimitWait): number | undefined {
	if (now - since >= w.giveUpMs) return undefined;
	const reset = limitResetMs(text, now);
	return Math.min(reset !== undefined ? reset + 60_000 : w.probeMs, w.giveUpMs - (now - since), MAX_TIMER_MS);
}

/** Sleep for `ms` milliseconds, returning false immediately if `signal` aborts. */
export function sleepForLimit(ms: number, signal?: AbortSignal): Promise<boolean> {
	if (signal?.aborted) return Promise.resolve(false);
	return new Promise<boolean>((resolve) => {
		let settled = false;
		let timer: ReturnType<typeof setTimeout> | undefined;
		const finish = (completed: boolean) => {
			if (settled) return;
			settled = true;
			if (timer !== undefined) clearTimeout(timer);
			signal?.removeEventListener("abort", onAbort);
			resolve(completed);
		};
		const onAbort = () => finish(false);
		timer = setTimeout(() => finish(true), ms);
		signal?.addEventListener("abort", onAbort, { once: true });
	});
}
