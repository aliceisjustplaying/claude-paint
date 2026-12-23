import { readFileSync } from "node:fs";
import { join } from "node:path";
import { isFinished } from "./finish.ts";
import { alreadyReviewed, CRITIQUE, criticFromEnv, leaveNote, parseVerdicts, passagesToTakeUp, visitReport } from "./visit.ts";

const controller = new AbortController();
for (const signal of ["SIGTERM", "SIGINT"] as const) process.on(signal, () => controller.abort());

try {
	let input = "";
	for await (const chunk of process.stdin) input += chunk;
	const { occasion, note } = JSON.parse(input);
	if (occasion !== "asked" && occasion !== "sitting") throw new Error("invalid visit occasion");
	if (note !== undefined && typeof note !== "string") throw new Error("invalid critic note");
	const critic = criticFromEnv();
	if (!critic) throw new Error("PAINTER_CRITIC is not set");
	const studio = process.cwd();
	const count = critic.council ? critic.council.length : 1;
	if (occasion === "sitting" && (isFinished(studio) || alreadyReviewed(studio, critic))) {
		const notes = isFinished(studio) ? "" : readFileSync(join(studio, CRITIQUE), "utf8");
		const verdicts = notes ? parseVerdicts(notes) : [];
		process.stdout.write(JSON.stringify({
			skipped: isFinished(studio) ? "painting-finished" : "canvas-unchanged",
			notes,
			verdicts,
			opening: passagesToTakeUp(studio, count),
		}) + "\n");
		process.exit(0);
	}
	if (occasion === "asked" && note?.trim()) leaveNote(studio, critic, note);
	const { notes, labels, verdicts } = await visitReport(studio, critic, occasion, controller.signal);
	process.stdout.write(JSON.stringify({ notes, labels, verdicts, opening: passagesToTakeUp(studio, count) }) + "\n");
} catch (error) {
	console.error((error as Error).message);
	process.exitCode = 1;
}
