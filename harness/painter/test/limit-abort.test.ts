import assert from "node:assert/strict";
import { getEventListeners } from "node:events";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";

const hooks = registerHooks({
	resolve(specifier, context, nextResolve) {
		const source = specifier === "@earendil-works/pi-ai" ? "export const Type = { Object: x => x, Optional: x => x, String: () => ({}) };"
			: specifier === "@earendil-works/pi-coding-agent" ? "export class AgentSession {} export const createReadToolDefinition = () => ({}); export const defineTool = x => x;"
			: specifier === "./easel-tools.ts" ? "export const registerEaselTools = () => {};" : undefined;
		return source ? { url: `data:text/javascript,${encodeURIComponent(source)}`, shortCircuit: true } : nextResolve(specifier, context);
	},
});
const { default: painter } = await import("../painter.ts");
hooks.deregister();

test("already canceled recovery handles input without querying the easel", async (t) => {
	for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
	process.env.PAINTER_SITTING_RECOVERY = "1";
	const handlers: Record<string, (...args: any[]) => any> = {};
	painter({ on: (name, handler) => { handlers[name] = handler; }, registerTool() {} } as never);
	const controller = new AbortController();
	controller.abort();
	assert.deepEqual(await handlers.input({ text: "Back." }, { signal: controller.signal }), { action: "handled" });
});

test("the token pacing context wait respects host cancellation", async (t) => {
	for (const mode of ["abort during wait", "already aborted", "timer completes", "no signal", "shutdown"]) {
		await t.test(mode, async (t) => {
			for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
			process.env.PAINTER_INPUT_TPM = "100";
			t.mock.method(Date, "now", () => 1_000);
			const handlers: Record<string, (...args: any[]) => any> = {};
			painter({ on: (name, handler) => { handlers[name] = handler; }, appendEntry: () => {} } as never);
			handlers.message_end({ message: { role: "assistant", usage: { input: 100 } } });
			const controller = new AbortController();
			const signal = mode === "no signal" || mode === "shutdown" ? undefined : controller.signal;
			const timer = {} as ReturnType<typeof setTimeout>;
			let fire: (() => void) | undefined;
			const schedule = t.mock.method(globalThis, "setTimeout", (callback: () => void) => { fire = callback; return timer; });
			const clear = t.mock.method(globalThis, "clearTimeout", () => {});
			if (mode === "already aborted") controller.abort();
			let settled = false;
			const pending = handlers.context({ messages: [] }, { signal })
				.then((result: unknown) => { settled = true; return result; });
			if (mode !== "already aborted") {
				assert.ok(fire, "the production hook scheduled its token pacing wait");
				assert.equal(schedule.mock.calls[0]?.arguments[1], 60_000);
				assert.equal(settled, false);
				if (signal) assert.equal(getEventListeners(signal, "abort").length, 1);
				if (mode === "abort during wait") controller.abort();
				else if (mode === "shutdown") handlers.session_shutdown();
				else fire();
			}
			await setImmediate();
			assert.equal(settled, true, "the hook must settle without firing its timer after an abort");
			assert.equal(await pending, undefined);
			if (mode === "already aborted") assert.equal(schedule.mock.calls.length, 0);
			if (mode === "abort during wait") assert.equal(clear.mock.calls[0]?.arguments[0], timer);
			if (signal) assert.equal(getEventListeners(signal, "abort").length, 0);
		});
	}
});

test("only an intentional new turn resets the continuous usage-limit deadline", async (t) => {
	for (const newTurn of [false, true]) await t.test(newTurn ? "new intentional turn" : "continuous retry", async (t) => {
		for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
		t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 0 });
		const handlers: Record<string, (...args: any[]) => any> = {};
		painter({ on: (name, handler) => { handlers[name] = handler; } } as never);
		const message = { role: "assistant", stopReason: "error", errorMessage: "Usage limit reached" };
		const event = { context: { contextEntries: [{ sourceEntry: { type: "message", id: "limit", message } }] } };
		const controller = new AbortController();
		handlers.message_end({ message });
		const first = handlers.agent_before_settle(event, { signal: controller.signal });
		if (newTurn) controller.abort();
		else t.mock.timers.tick(30 * 60_000);
		await first;
		if (newTurn) handlers.agent_settled();
		t.mock.timers.setTime(24 * 3_600_000);
		if (newTurn) handlers.before_agent_start({ systemPromptOptions: {} });
		handlers.message_end({ message });
		const schedule = t.mock.method(globalThis, "setTimeout");
		const second = handlers.agent_before_settle(event, {});
		assert.equal(schedule.mock.callCount(), newTurn ? 1 : 0);
		if (newTurn) {
			assert.equal(schedule.mock.calls[0].arguments[1], 30 * 60_000);
			handlers.session_shutdown();
		}
		assert.equal(await second, undefined);
	});
});

test("the usage-limit settle wait respects host cancellation", async (t) => {
	for (const mode of ["abort during wait", "already aborted", "timer completes", "no signal"]) {
		await t.test(mode, async (t) => {
			for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
			const handlers: Record<string, (...args: any[]) => any> = {};
			painter({ on: (name, handler) => { handlers[name] = handler; } } as never);
			const message = { role: "assistant", stopReason: "error", errorMessage: "Usage limit reached. Resets in 2hr 15min" };
			handlers.message_end({ message });
			const controller = new AbortController();
			const signal = mode === "no signal" ? undefined : controller.signal;
			const timer = {} as ReturnType<typeof setTimeout>;
			let fire: (() => void) | undefined;
			t.mock.method(globalThis, "setTimeout", (callback: () => void) => { fire = callback; return timer; });
			const clear = t.mock.method(globalThis, "clearTimeout", () => {});
			if (mode === "already aborted") controller.abort();
			let settled = false;
			const pending = handlers.agent_before_settle({ context: { contextEntries: [{ sourceEntry: { type: "message", id: "limit", message } }] } }, { signal })
				.then((result: unknown) => { settled = true; return result; });
			if (mode === "abort during wait") {
				assert.ok(fire, "the production hook scheduled its limit wait");
				assert.equal(settled, false);
				controller.abort();
			} else if (mode !== "already aborted") {
				assert.ok(fire);
				fire();
			}
			await setImmediate();
			assert.equal(settled, true, "the hook must settle without firing its timer after an abort");
			assert.deepEqual(await pending, mode.includes("abort") ? undefined : {
				entries: [{ type: "context_edit", targetId: "limit", replacement: null }], continue: true,
			});
			if (mode === "already aborted") assert.equal(fire, undefined);
			if (mode === "abort during wait") assert.equal(clear.mock.calls[0]?.arguments[0], timer);
			if (signal) assert.equal(getEventListeners(signal, "abort").length, 0);
		});
	}
});

test("session shutdown cancels the usage-limit wait without a host signal", async (t) => {
	for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
	const handlers: Record<string, (...args: any[]) => any> = {};
	painter({ on: (name, handler) => { handlers[name] = handler; } } as never);
	const message = { role: "assistant", stopReason: "error", errorMessage: "Usage limit reached" };
	handlers.message_end({ message });
	const timer = {} as ReturnType<typeof setTimeout>;
	const pendingTimers = new Set<ReturnType<typeof setTimeout>>();
	const schedule = t.mock.method(globalThis, "setTimeout", () => { pendingTimers.add(timer); return timer; });
	t.mock.method(globalThis, "clearTimeout", (handle) => { pendingTimers.delete(handle); });
	let settled = false;
	const pending = handlers.agent_before_settle({ context: { contextEntries: [{ sourceEntry: { type: "message", id: "limit", message } }] } }, {})
		.then((result: unknown) => { settled = true; return result; });
	assert.equal(schedule.mock.callCount(), 1);
	assert.equal(schedule.mock.calls[0].arguments[1], 30 * 60_000);
	assert.equal(pendingTimers.size, 1);
	assert.equal(settled, false);
	handlers.session_shutdown();
	await setImmediate();
	assert.equal(settled, true, "shutdown must settle the hook without firing its timer");
	assert.equal(await pending, undefined);
	assert.equal(pendingTimers.size, 0, "shutdown must clear the pending limit timer");
});

test("monthly usage-limit waits schedule bounded timers without retrying immediately", async (t) => {
	for (const mode of ["timer completes", "abort during wait", "remaining give-up duration"]) {
		await t.test(mode, async (t) => {
			const env = { ...process.env };
			t.after(() => { process.env = env; });
			for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) delete process.env[key];
			process.env.PAINTER_LIMIT_GIVE_UP_H = "744";
			t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 0 });
			const schedule = t.mock.method(globalThis, "setTimeout");
			const handlers: Record<string, (...args: any[]) => any> = {};
			painter({ on: (name, handler) => { handlers[name] = handler; } } as never);
			const message = { role: "assistant", stopReason: "error", errorMessage: "Usage limit reached. Resets in 30 days" };
			handlers.message_end({ message });
			if (mode === "remaining give-up duration") t.mock.timers.tick(30 * 86_400_000);
			const wait = mode === "remaining give-up duration" ? 86_400_000 : 2_147_483_647;
			const controller = new AbortController();
			const event = { context: { contextEntries: [{ sourceEntry: { type: "message", id: "limit", message } }] } };
			let settled = false;
			const pending = handlers.agent_before_settle(event, { signal: controller.signal })
				.then((result: unknown) => { settled = true; return result; });
			assert.equal(schedule.mock.callCount(), 1);
			assert.equal(schedule.mock.calls[0].arguments[1], wait);
			assert.ok(schedule.mock.calls.every(({ arguments: args }) => Number.isFinite(args[1]) && args[1] > 0 && args[1] <= 2_147_483_647));
			t.mock.timers.tick(1);
			await setImmediate();
			assert.equal(settled, false);
			if (mode === "abort during wait") controller.abort();
			else {
				t.mock.timers.tick(wait - 2);
				await setImmediate();
				assert.equal(settled, false);
				t.mock.timers.tick(1);
			}
			assert.deepEqual(await pending, mode === "abort during wait" ? undefined : {
				entries: [{ type: "context_edit", targetId: "limit", replacement: null }], continue: true,
			});
			assert.equal(getEventListeners(controller.signal, "abort").length, 0);
			if (mode === "remaining give-up duration") {
				handlers.message_end({ message });
				assert.equal(await handlers.agent_before_settle(event, { signal: controller.signal }), undefined);
				assert.equal(schedule.mock.callCount(), 1);
			}
		});
	}
});

test("a usage limit rewritten after painter message_end still waits instead of running a critic visit", async (t) => {
	for (const key of Object.keys(process.env).filter((key) => key.startsWith("PAINTER_"))) t.mock.env(key, undefined);
	const resetIso = "2026-12-24T02:40:00.000Z";
	const nowMs = Date.parse("2026-12-24T02:10:00.000Z");
	t.mock.method(Date, "now", () => nowMs);
	const handlers: Record<string, (...args: any[]) => any> = {};
	const entries: unknown[] = [];
	process.env.PAINTER_CRITIC = JSON.stringify({ args: [], dir: "/nonexistent-must-not-run" });
	painter({ on: (name, handler) => { handlers[name] = handler; }, registerTool() {}, appendEntry: (...a: unknown[]) => entries.push(a) } as never);
	// painter.ts's message_end sees only the raw 429 before a later extension rewrites errorMessage.
	handlers.message_end({ message: { role: "assistant", stopReason: "error", errorMessage: '429 {"type":"error","error":{"type":"rate_limit_error"}}' } });
	const rewritten = {
		role: "assistant",
		stopReason: "error",
		errorMessage: `Account quota exceeded: 5-hour subscription usage limit reached (resets ${resetIso}). 429 {}`,
	};
	let waitMs: number | undefined;
	t.mock.method(globalThis, "setTimeout", ((cb: () => void, ms?: number) => {
		waitMs = ms;
		cb();
		return {} as ReturnType<typeof setTimeout>;
	}) as typeof setTimeout);
	const result = await handlers.agent_before_settle(
		{ context: { contextEntries: [{ sourceEntry: { type: "message", id: "rewritten-limit", message: rewritten } }] } },
		{},
	);
	assert.equal(waitMs, 31 * 60_000);
	assert.deepEqual(result, {
		entries: [{ type: "context_edit", targetId: "rewritten-limit", replacement: null }],
		continue: true,
	});
	assert.deepEqual(entries, []);
});
