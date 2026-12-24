import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const hooks = registerHooks({
	resolve(specifier, context, nextResolve) {
		const source = specifier === "@earendil-works/pi-ai" ? "export const Type = new Proxy({}, { get: () => () => ({}) });"
			: specifier === "@earendil-works/pi-coding-agent"
				? "export const createReadToolDefinition = () => ({ name: 'read', execute: async () => ({ content: [{ type: 'image', data: 'png', mimeType: 'image/png' }] }) }); export const defineTool = x => x;"
				: undefined;
		return source ? { url: `data:text/javascript,${encodeURIComponent(source)}`, shortCircuit: true } : nextResolve(specifier, context);
	},
});
const { registerEaselTools } = await import("../easel-tools.ts");
hooks.deregister();

test("appending a journal note refuses an escaping alias before reaching the easel", async () => {
	const root = mkdtempSync(join(tmpdir(), "note-alias-"));
	const studio = join(root, "studio");
	mkdirSync(join(studio, "bin"), { recursive: true });
	mkdirSync(join(studio, "notes"));
	writeFileSync(join(root, "outside.md"), "old passage\n");
	symlinkSync(join(root, "outside.md"), join(studio, "notes/journal.md"));
	writeFileSync(join(studio, "bin/easel"), `#!${process.execPath}
const fs = require('node:fs');
fs.appendFileSync('calls', process.argv[2] + '\\n');
if (process.argv[2] === 'status') console.log('ready');
else if (process.argv[2] === 'note') fs.appendFileSync('notes/journal.md', fs.readFileSync(0));
`, { mode: 0o755 });
	const tools: Record<string, { execute: (...args: unknown[]) => Promise<unknown> }> = {};
	registerEaselTools({ registerTool: (tool: { name: string }) => { tools[tool.name] = tool as never; } } as never, studio, {} as never);
	await assert.rejects(tools.note.execute("id", { text: "new passage" }), /your journal is outside the studio, so nothing was written/);
	assert.equal(readFileSync(join(root, "outside.md"), "utf8"), "old passage\n");
	assert.equal(existsSync(join(studio, "calls")), false);
});

test("every reply from the painting or the scratch canvas says which canvas it came from", async () => {
	const studio = mkdtempSync(join(tmpdir(), "studio-"));
	mkdirSync(join(studio, "bin"));
	const path = "'" + (process.env.PATH ?? "/usr/bin:/bin").replaceAll("'", "'\\''") + "'";
	writeFileSync(join(studio, "bin", "easel"), `#!/bin/sh
PATH=${path}
case "$1" in
  status) echo "test canvas" ;;
  do) cat >/dev/null; printf 'day 1, 09:00\\nok \\302\\267 chunk 2\\n' ;;
  probe) echo "at 1,2" ;;
  log) printf -- '--@ chunk 1\\ncanvas{}\\n' ;;
esac
`, { mode: 0o755 });
	const tools: Record<string, { execute: (...args: unknown[]) => Promise<{ content: { text: string }[] }> }> = {};
	registerEaselTools({ registerTool: (t: { name: string }) => { tools[t.name] = t as never; } } as never, studio, {} as never);
	try {
		for (const [scratch, label] of [[false, "[painting]"], [true, "[scratch canvas]"]] as const) {
			const said = async (name: string, p: object) => (await tools[name].execute("id", { ...p, scratch })).content[0].text;
			assert.equal(await said("paint", { lua: "print(1)" }), `${label}\nday 1, 09:00\nok`);
			assert.equal(await said("probe", { at: "1,2" }), `${label}\nat 1,2`);
			assert.equal(await said("status", {}), `${label}\ntest canvas`);
			assert.equal(await said("log", {}), `${label}\n--@ chunk\ncanvas{}`);
		}
	} finally {
		rmSync(studio, { recursive: true, force: true });
	}
});

test("finish_painting requires a fresh sitting with no new painting marks and a whole-canvas look in normal color", async () => {
	const studio = mkdtempSync(join(tmpdir(), "finish-tool-"));
	mkdirSync(join(studio, "bin"));
	mkdirSync(join(studio, "out/easel/painting"), { recursive: true });
	mkdirSync(join(studio, "paintings/lua"), { recursive: true });
	const path = "'" + (process.env.PATH ?? "/usr/bin:/bin").replaceAll("'", "'\\''") + "'";
	writeFileSync(join(studio, "bin", "easel"), `#!/bin/sh
PATH=${path}
case "$1" in
  status) echo "test canvas" ;;
  do) cat >/dev/null; printf 'day 1, 09:00\\nok \\302\\267 chunk 1\\n' ;;
  look)
    touch out/easel/painting/view.png
    echo "out/easel/painting/view.png (10x10)"
    ;;
esac
`, { mode: 0o755 });
	const makeTools = (options?: { paintedInSitting?: boolean }) => {
		const tools: Record<string, { execute: (...args: unknown[]) => Promise<{ content: { text?: string }[] }> }> = {};
		registerEaselTools({ registerTool: (t: { name: string }) => { tools[t.name] = t as never; } } as never, studio, {} as never, options);
		return tools;
	};
	try {
		// Painting in a sitting blocks finish_painting even after a fresh whole-canvas look
		const paintedSitting = makeTools();
		await paintedSitting.paint.execute("id", { lua: "b:stroke({{0,0},{10,10}})" });
		await paintedSitting.look.execute("id", {});
		await assert.rejects(paintedSitting.finish_painting.execute("id", {}), /you painted in this sitting/);
		assert.equal(existsSync(join(studio, "out/easel/finished.json")), false);

		// A resumed sitting that already painted marks is also blocked
		const continuedSitting = makeTools({ paintedInSitting: true });
		await continuedSitting.look.execute("id", {});
		await assert.rejects(continuedSitting.finish_painting.execute("id", {}), /you painted in this sitting/);

		// A fresh sitting requires a whole-canvas normal-color look, allows scratch and zero-mark queries, then finishes
		const freshSitting = makeTools();
		await assert.rejects(freshSitting.finish_painting.execute("id", {}), /whole-canvas look in normal color/);
		await freshSitting.look.execute("id", { crop: "0,0,10,10" });
		await freshSitting.look.execute("id", { mode: "value" });
		await freshSitting.look.execute("id", { scratch: true });
		await freshSitting.paint.execute("id", { lua: "b:stroke({{0,0},{10,10}})", scratch: true });
		await assert.rejects(freshSitting.finish_painting.execute("id", {}), /whole-canvas look in normal color/);
		await freshSitting.look.execute("id", {});

		// A non-marking Lua query confirmed by painting-effects.json does not block finishing
		const initialLua = "--@ chunk 1\ncanvas{}\n";
		writeFileSync(join(studio, "paintings/lua/painting.lua"), initialLua);
		writeFileSync(join(studio, "out/easel/painting/painting-effects.json"), JSON.stringify({
			source_sha256: createHash("sha256").update(initialLua).digest("hex"),
			mark_effects: [1],
		}));
		writeFileSync(join(studio, "bin", "easel"), `#!${process.execPath}
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const cmd = process.argv[2];
if (cmd === 'status') console.log('test canvas');
else if (cmd === 'do') {
  const lua = fs.readFileSync(0, 'utf8');
  if (!process.argv.includes('--scratch')) {
    const prev = fs.readFileSync('paintings/lua/painting.lua', 'utf8');
    const next = prev + '--@ chunk 2\\n' + lua + '\\n';
    fs.writeFileSync('paintings/lua/painting.lua', next);
    const marks = /stroke/.test(lua) ? 1 : 0;
    fs.writeFileSync('out/easel/painting/painting-effects.json', JSON.stringify({
      source_sha256: createHash('sha256').update(next).digest('hex'),
      mark_effects: [1, marks],
    }));
  }
  console.log('day 1, 09:00\\nok \\u00b7 chunk 2');
} else if (cmd === 'look') {
  fs.writeFileSync('out/easel/painting/view.png', '');
  console.log('out/easel/painting/view.png (10x10)');
}
`, { mode: 0o755 });
		await freshSitting.paint.execute("id", { lua: "print(wait(0))" });
		const done = await freshSitting.finish_painting.execute("id", {});
		assert.match(done.content[0].text ?? "", /The painting is finished\./);
		assert.equal(existsSync(join(studio, "out/easel/finished.json")), true);
		await assert.rejects(freshSitting.paint.execute("id", { lua: "print(2)" }), /already finished/);
		// idempotent second call
		const again = await freshSitting.finish_painting.execute("id", {});
		assert.match(again.content[0].text ?? "", /The painting is finished\./);
	} finally {
		rmSync(studio, { recursive: true, force: true });
	}
});
