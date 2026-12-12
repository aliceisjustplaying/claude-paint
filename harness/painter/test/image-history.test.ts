import assert from "node:assert/strict";
import { test } from "node:test";
import { historyLimits, imageHistory, recentStart, handoff } from "../image-history.ts";

const view = (length: number) => ({ role: "toolResult", content: [{ type: "image", data: { length } }] });
const pi = { on() {}, appendEntry() {} } as never;

for (const provider of ["anthropic", "openai-codex", "openai"]) {
	test(provider + " keeps prior tool results byte-for-byte across the old rolling cutoff", () => {
		const model = { provider, id: "painter" };
		assert.equal(historyLimits(model, {})?.maxImageChars, 96_000_000);
		for (const role of ["painter", "critic"] as const) {
			const history = imageHistory(pi, role);
			const views = Array.from({ length: 43 }, () => view(650_000));
			const first = history.prepare(views, model);
			assert.equal(first.dropped, 0);
			assert.equal(first.messages, views);
			const huge = history.prepare([...views, view(80_000_000)], model);
			assert.equal(huge.dropped, 1);
			assert.deepEqual(huge.messages.slice(0, views.length), views);
			assert.match(JSON.stringify(huge.messages.at(-1)), /not shown/);
			const next = history.prepare([...views, view(80_000_000), view(1)], model);
			assert.deepEqual(next.messages.slice(0, -1), huge.messages);
		}
	});
}
test("the metered Gemini lane keeps its explicit limits", () => {
	assert.equal(historyLimits({ provider: "google", id: "g" }, { PAINTER_MAX_IMAGES: "8" }), undefined);
});

test("keep whole exchanges across multiple tool results, stopping at an earlier boundary", () => {
	const assistant = { role: "assistant" };
	const entries = [assistant, view(10), assistant, view(9), view(9), assistant, view(5), view(4)].map((m, i) =>
		({ sourceEntry: { type: "message", message: m, id: String(i) }, messages: [m] }));
	const limits = { maxImages: 100, maxImageChars: 100, step: 5 };
	assert.equal(recentStart(entries as never, "5", limits), "5");
	assert.equal(recentStart(entries as never, "5", { ...limits, maxImageChars: 120 }), "2");
	entries[2].sourceEntry.type = "compaction";
	assert.equal(recentStart(entries as never, "5", { ...limits, maxImageChars: 200 }), "5");
});

test("only the painter gets delivered studio messages, without private attribution", async () => {
	const ctx = { cwd: "/nonexistent-paint-studio", sessionManager: { getBranch: () => [
		{ type: "message", message: { role: "user", content: "Snow in the valley" } },
		{ type: "message", message: { role: "toolResult", toolName: "status",
			content: [{ type: "text", text: "Other data" }, { type: "text", text: "Check the left spruce" }],
			details: { painterInbox: ["private-id"], criticLabels: ["secret"] } } }
	] } } as never;
	const painter = await handoff(ctx, "painter");
	assert.match(painter.summary, /Check the left spruce/);
	assert.doesNotMatch(painter.summary, /Other data|private-id|secret/);
	assert.doesNotMatch((await handoff(ctx, "critic")).summary, /spruce|private-id|secret/);
});
