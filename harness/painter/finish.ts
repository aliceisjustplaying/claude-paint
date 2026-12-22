/**
 * Explicit painting completion marker (`finish_painting` tool).
 * Kept free of pi imports so both painter tools and node --test suites can load it directly.
 */
import { existsSync, mkdirSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export const FINISHED = "out/easel/finished.json";

export function isFinished(studio: string): boolean {
	return existsSync(join(studio, FINISHED));
}

export function markFinished(studio: string, now: Date = new Date()): void {
	const path = join(studio, FINISHED);
	mkdirSync(dirname(path), { recursive: true });
	const tmp = `${path}.${process.pid}.${Date.now()}.tmp`;
	writeFileSync(tmp, JSON.stringify({ at: now.toISOString() }) + "\n");
	renameSync(tmp, path);
}
