import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

const FRAMING = "A message from the person who runs this studio:";
type Message = { id: string; text: string };
type Attachment = { ids: string[]; failed?: boolean; opening?: { text: string; original: string }; steer?: { text: string } };

function messageText(content: unknown): string {
	if (typeof content === "string") return content;
	if (!Array.isArray(content)) return "";
	return content
		.filter((b): b is { type: string; text?: string } => Boolean(b) && typeof b === "object" && (b as { type?: unknown }).type === "text")
		.map((b) => b.text ?? "")
		.join("\n");
}

export function registerInbox(pi: ExtensionAPI) {
	const run = process.env.PAINTER_INBOX_DIR;
	const sitting = process.env.PAINTER_INBOX_SITTING;
	delete process.env.PAINTER_INBOX_DIR;
	delete process.env.PAINTER_INBOX_SITTING;
	if (!run) return;
	if (!sitting) throw new Error("PAINTER_INBOX_SITTING is required with PAINTER_INBOX_DIR");
	const helper = join(import.meta.dirname, "inbox.py");
	const call = (operation: string, target?: object): Message[] => {
		if (!existsSync(join(run, "painter-inbox.json"))) return [];
		return JSON.parse(execFileSync("uv", ["run", "--no-project", "python", helper, operation, run,
			...(target ? [JSON.stringify(target)] : [])], { encoding: "utf8", maxBuffer: Number.POSITIVE_INFINITY }));
	};
	const receive = (session: string | undefined, channel: "opening" | "steer") => {
		if (!existsSync(join(run, "painter-inbox.json"))) return [];
		if (!session) throw new Error("Painter inbox requires a persistent pi session");
		return call("receive", { session, sitting, tool_call: null, tool: null, channel, pid: process.pid });
	};
	const frame = (messages: Message[]) => messages.map((m) => `${FRAMING}\n\n${m.text}\n\nEnd of message.`).join("\n\n");
	let attachments: Attachment[] = [];
	const settle = () => {
		const released = new Set(call("settle", { pid: process.pid }).map((m) => m.id));
		attachments = attachments.filter((a) => a.failed ||= a.ids.some((id) => released.has(id)));
	};
	const deliverMidSitting = async (ctx: ExtensionContext) => {
		const messages = receive(ctx.sessionManager.getSessionFile(), "steer");
		if (!messages.length) return;
		const text = frame(messages);
		attachments.push({ ids: messages.map((m) => m.id), steer: { text } });
		pi.sendUserMessage(text, { deliverAs: "steer", expandPromptTemplates: false });
		// pi.sendUserMessage queues asynchronously via _runInputHandlers; yield a turn so
		// agent.steer() lands before agent-loop polls getSteeringMessages().
		await new Promise<void>((resolve) => setImmediate(resolve));
	};
	let opening = true;
	pi.on("input", (event, ctx) => {
		if (!opening || event.streamingBehavior) return;
		opening = false;
		const messages = receive(ctx.sessionManager.getSessionFile(), "opening");
		if (!messages.length) return;
		const text = `${frame(messages)}\n\n${event.text}`;
		attachments.push({ ids: messages.map((m) => m.id), opening: { text, original: event.text } });
		return { action: "transform", text, images: event.images };
	});
	pi.on("tool_result", async (event, ctx) => {
		if (event.parentToolCallId) return;
		await deliverMidSitting(ctx);
	});
	pi.on("turn_end", async (_event, ctx) => {
		await deliverMidSitting(ctx);
	});
	pi.on("context", (event) => {
		settle();
		if (!attachments.length) return;
		const messages = [];
		for (let message of event.messages) {
			let drop = false;
			for (const a of attachments) {
				if (a.opening && message.role === "user") {
					const { text, original } = a.opening;
					message = { ...message, content: typeof message.content === "string"
						? (message.content === text ? original : message.content)
						: message.content.map((b) => b.type === "text" && b.text === text ? { ...b, text: original } : b) };
				} else if (a.steer && message.role === "user" && messageText(message.content) === a.steer.text) {
					drop = true;
					break;
				}
			}
			if (!drop) messages.push(message);
		}
		return { messages };
	});
	pi.on("agent_end", settle);
}
