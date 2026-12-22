import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { registerInbox } from "../inbox.ts";

const TELL = resolve(import.meta.dirname, "../../../scripts/tell-painter");

function harness(enabled = true) {
	assert.ok(process.env.TMPDIR, "set TMPDIR to a scratch directory");
	const run = mkdtempSync(join(process.env.TMPDIR, "inbox-hooks-"));
	process.env.PAINTER_INBOX_DIR = enabled ? run : "";
	process.env.PAINTER_INBOX_SITTING = "2";
	const handlers: Record<string, (...args: any[]) => any> = {};
	const steered: { content: unknown; options: unknown }[] = [];
	registerInbox({
		on: (name: string, handler: (...args: any[]) => any) => { handlers[name] = handler; },
		sendUserMessage: (content: unknown, options?: unknown) => { steered.push({ content, options }); },
	} as never);
	const session = join(run, "session.jsonl");
	return { run, session, handlers, steered, ctx: { sessionManager: { getSessionFile: () => session } },
		send: (text: string) => execFileSync(TELL, [run, text]),
		log: () => JSON.parse(readFileSync(join(run, "painter-inbox.json"), "utf8")) };
}

test("disabled inbox registers nothing; empty inbox transforms nothing and writes nothing", async () => {
	assert.deepEqual(harness(false).handlers, {});
	const { handlers, steered, ctx, run } = harness();
	assert.equal(handlers.input({ text: "Opening." }, ctx), undefined);
	assert.equal(await handlers.tool_result({ content: [{ type: "text", text: "ok" }] }, ctx), undefined);
	assert.equal(await handlers.turn_end({}, ctx), undefined);
	assert.deepEqual(steered, []);
	handlers.context({ messages: [] });
	handlers.agent_end();
	assert.deepEqual(readdirSync(run), []);
});

test("mid-sitting delivery leaves tool result untouched and steers a role:user message with receipt", async () => {
	const { handlers, steered, ctx, session, send, log } = harness();
	handlers.input({ text: "Opening." }, ctx);
	send("Mid-sitting.");
	const event = { toolCallId: "call-1", toolName: "status", content: [{ type: "text", text: "ok" }], details: { kept: true } };
	assert.equal(await handlers.tool_result({ ...event, parentToolCallId: "parent" }, ctx), undefined);
	assert.deepEqual(steered, []);
	assert.equal(await handlers.tool_result(event, ctx), undefined);
	assert.equal(steered.length, 1);
	assert.equal(steered[0].content, "A message from the person who runs this studio:\n\nMid-sitting.\n\nEnd of message.");
	assert.deepEqual(steered[0].options, { deliverAs: "steer", expandPromptTemplates: false });
	assert.equal(log()[0].delivery.state, "attaching");
	assert.equal(log()[0].delivery.channel, "steer");
	assert.equal(log()[0].delivery.tool_call, null);
	// turn_end in the same turn does not duplicate the attaching message
	await handlers.turn_end({}, ctx);
	assert.equal(steered.length, 1);
	writeFileSync(session, JSON.stringify({ message: { role: "user", timestamp: 1234567890000, content: [{ type: "text", text: steered[0].content }] } }) + "\n");
	handlers.context({ messages: [] });
	assert.equal(log()[0].delivery.state, "delivered");
	assert.equal(log()[0].delivery.time, "2009-02-13T23:31:30+00:00");
	assert.equal(log()[0].delivery.sitting, "2");
	assert.equal(await handlers.tool_result({ ...event, toolCallId: "call-2" }, ctx), undefined);
	assert.equal(steered.length, 1);
});

test("tool-less turn_end delivers pending mid-sitting messages via steer", async () => {
	const { handlers, steered, ctx, session, send, log } = harness();
	handlers.input({ text: "Opening." }, ctx);
	send("Wrap up soon.");
	await handlers.turn_end({}, ctx);
	assert.equal(steered.length, 1);
	assert.equal(steered[0].content, "A message from the person who runs this studio:\n\nWrap up soon.\n\nEnd of message.");
	writeFileSync(session, JSON.stringify({ message: { role: "user", content: [{ type: "text", text: steered[0].content }] } }) + "\n");
	handlers.agent_end();
	assert.equal(log()[0].delivery.state, "delivered");
	assert.equal(log()[0].delivery.channel, "steer");
});

test("between-sitting messages precede the complete opening and retain images", () => {
	const { handlers, ctx, send, session, log } = harness();
	send("First.");
	send("Second.");
	const images = [{ type: "image", data: "unchanged" }];
	const reply = handlers.input({ text: "Recovery and opening.", images }, ctx);
	assert.equal(reply.action, "transform");
	assert.equal(reply.images, images);
	assert.match(reply.text, /^A message from the person who runs this studio:\n\nFirst\.\n\nEnd of message\.\n\nA message/);
	assert.ok(reply.text.endsWith("Second.\n\nEnd of message.\n\nRecovery and opening."));
	// Extension-steered input events never re-enter opening handling
	assert.equal(handlers.input({ text: "Steered.", streamingBehavior: "steer" }, ctx), undefined);
	writeFileSync(session, JSON.stringify({ message: { role: "user", content: reply.text } }) + "\n");
	handlers.agent_end();
	assert.deepEqual(log().map((m: any) => [m.delivery.state, m.delivery.tool_call]), [["delivered", null], ["delivered", null]]);
});

test("a backlog larger than the default subprocess buffer still reaches the opening", () => {
	const { handlers, ctx, run, log } = harness();
	writeFileSync(join(run, "painter-inbox.json"), JSON.stringify(Array.from({ length: 40 }, (_, i) => ({
		id: String(i), timestamp: new Date(0).toISOString(), text: "x".repeat(30000),
	}))));
	const reply = handlers.input({ text: "Opening." }, ctx);
	assert.ok(reply.text.length > 1024 * 1024);
	assert.equal(reply.text.split("End of message.").length - 1, 40);
	assert.equal(log().filter((m: any) => m.delivery.state === "attaching").length, 40);
});

test("failed transcript writes release live attachments before the painter sees them", async () => {
	for (const opening of [true, false]) {
		const { handlers, steered, ctx, session, send, log } = harness();
		const missingSession = join(session, "missing.jsonl");
		ctx.sessionManager.getSessionFile = () => missingSession;
		if (!opening) handlers.input({ text: "Opening." }, ctx);
		send("Retry this message.");
		const event = { toolCallId: "failed-call", toolName: "status", content: [{ type: "text", text: "ok" }], details: { kept: true } };
		const reply = opening ? handlers.input({ text: "Opening." }, ctx) : await handlers.tool_result(event, ctx);
		const message = opening
			? { role: "user", content: reply.text }
			: { role: "user", content: [{ type: "text", text: steered[0].content }] };
		assert.throws(() => writeFileSync(missingSession, JSON.stringify({ message })), { code: "ENOENT" });
		const request = handlers.context({ messages: [{ role: "assistant", content: [] }, message] });
		assert.deepEqual(
			request.messages,
			opening ? [{ role: "assistant", content: [] }, { role: "user", content: "Opening." }] : [{ role: "assistant", content: [] }],
		);
		assert.equal(log()[0].delivery, undefined);
		await handlers.tool_result({ ...event, toolCallId: "retry-call" }, ctx);
		assert.equal(steered.length, opening ? 1 : 2);
		handlers.agent_end();
		assert.equal(log()[0].delivery, undefined);
		assert.deepEqual(handlers.context({ messages: [{ role: "assistant", content: [] }, message] }), request);
	}
});
