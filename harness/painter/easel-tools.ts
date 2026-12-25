/**
 * The painter's tools: the easel, and reading the studio's notes. No shell.
 *
 * Each tool runs the studio's `bin/easel` client (no shell, a bare environment but for RAYON_NUM_THREADS) and returns
 * what it printed. `look` hands the PNG the easel wrote to pi's own read tool, so the image
 * reaches the model exactly as a read image does (resized to the model's limits). `read` is
 * pi's read tool, refused outside the studio folder and given the checked path.
 *
 * The easel is opened by the runner before the painter starts and stays open across sittings;
 * if it isn't (a first run, a crash), the first tool call opens it, which replays the log.
 */
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { Type } from "@earendil-works/pi-ai";
import { createReadToolDefinition, defineTool, type ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { JOURNAL, reviseJournal } from "./journal.ts";
import { isFinished, markFinished } from "./finish.ts";
import { notePath } from "./note-publication.ts";
import { writeNotebook } from "./notebook.ts";
import { reference, referenceList } from "./references.ts";
import { atEasel, directoryListing, hideCounters, logFind, logReply, paintReply, probeArgs, renameLook, renameLooks, statusReply, studioPath, lookArgs, tail, text, toolWords, surveyReply } from "./easel-client.ts";
import type { PruneLimits } from "./context-images.ts";

const FIND =
	"Text to look for, in any case. Only the lines that hold it come back, each after its line number in the log's file and a colon, " +
	"with the two lines before and after it, numbered with a dash.";

const scratch = Type.Optional(
	Type.Boolean({
		description:
			"true: the scratch canvas beside the painting instead of the painting. It is set up as the painting's canvas was, with its own palette, brushes and variables, and its own log; nothing done there reaches the painting. It keeps its own clock: time spent or waited there doesn't pass for the painting.",
	}),
);
const on = (p: { scratch?: boolean }) => (p.scratch ? ["--scratch"] : []);
const label = (scratch?: boolean) => (scratch ? "[scratch canvas]" : "[painting]");
const tag = (p: { scratch?: boolean }, t: string) => `${label(p.scratch)}\n${t}`;

export const FINISH_PAINTING_DESCRIPTION =
	"Finish the painting and end work on it. Can only be called in a fresh sitting in which you have made no marks on the painting, after taking a whole-canvas look in normal color. " +
	"If you painted in this sitting, end the sitting first so you can return with fresh eyes (and let any critic visit). " +
	"After calling finish_painting, give the painting's title (if you give it one) and a few sentences about the picture in your final reply.";

/** Engine-recorded mark counts from painting-effects.json when valid for painting.lua, else undefined. */
function paintingEffects(studio: string): { effects: number; chunks: number } | undefined {
	const source = join(studio, "paintings/lua/painting.lua");
	if (!existsSync(source)) return { effects: 0, chunks: 0 };
	const evidencePath = join(studio, "out/easel/painting/painting-effects.json");
	if (!existsSync(evidencePath)) return undefined;
	try {
		const text = readFileSync(source);
		const evidence = JSON.parse(readFileSync(evidencePath, "utf8")) as { source_sha256?: unknown; mark_effects?: unknown };
		const chunks = text.toString("utf8").split("\n").filter((line) => line.startsWith("--@ chunk ")).length;
		if (
			evidence.source_sha256 !== createHash("sha256").update(text).digest("hex") ||
			!Array.isArray(evidence.mark_effects) ||
			evidence.mark_effects.length !== chunks ||
			evidence.mark_effects.some((n) => typeof n !== "number" || !Number.isInteger(n) || n < 0)
		) {
			return undefined;
		}
		return { effects: (evidence.mark_effects as number[]).reduce((a, b) => a + b, 0), chunks };
	} catch {
		return undefined;
	}
}

export function registerEaselTools(
	pi: ExtensionAPI,
	studio: string,
	limits: PruneLimits,
	options: { paintedInSitting?: boolean } = {},
): void {
	const read = createReadToolDefinition(studio);
	let wholeLook = false;
	let paintedInSitting = Boolean(options.paintedInSitting);
	pi.registerTool({
		...defineTool({
			name: "reference_list",
			label: "reference_list",
			description: "List the studio's available references after choosing a subject or technical question. Read an entry with reference using its id.",
			parameters: Type.Object({}, { additionalProperties: false, required: [] }),
			async execute(_id, p) {
				return text(JSON.stringify(referenceList(studio, p)));
			},
		}),
		executionMode: "sequential",
	});
	pi.registerTool({
		...defineTool({
			name: "reference",
			label: "reference",
			description: "Search the studio's reference library after choosing a subject or technical question. Give query to find notes, then id to read a result. Text comes in pages; follow next_page until it is null.",
			parameters: Type.Object({
				query: Type.Optional(Type.String({ description: "Words to find in the reference text." })),
				id: Type.Optional(Type.String({ description: "The id of a search result to read." })),
				page: Type.Optional(Type.Integer({ minimum: 1, description: "The page to read, starting at 1." })),
			}, { additionalProperties: false, required: [] }),
			async execute(_id, p) {
				return text(JSON.stringify(reference(studio, p)));
			},
		}),
		executionMode: "sequential",
	});

	const physical = existsSync(join(studio, "bin", "physical"));
	pi.registerTool({
		...defineTool({
			name: "paint",
			label: "paint",
			description:
				"Run a chunk of Lua at the easel (notes/easel_guide.md). The reply is what the chunk printed, the painting's current clock (and live palette count/names when piles are on the board), then `ok`. " +
				"A chunk that stops with an error changes nothing, with one exception: new_scratch replaces the scratch canvas before its chunk runs, so the old trial stays put aside even when the chunk fails. " +
				(physical
					? "This studio uses direct physical tools only (brushes, knives, rags and dry drawing tools): there are no masks, clipping, work, blend, stipple or geometry helpers."
					: "In `work`, `coverage` counts layers of strokes over each point, except for the `glaze` and `scumble` hands, where it is the share of the mask their thin film reaches (1: all of it)."),
			parameters: Type.Object({
				lua: Type.String({ description: "the chunk" }),
				scratch,
				new_scratch: Type.Optional(Type.Boolean({ description: "with scratch: put the scratch canvas aside and start a fresh one already set up from the painting's canvas{} before this chunk (do not call canvas{} again), even if the chunk then stops with an error" })),
			}),
			async execute(_id, p, signal) {
				if (p.new_scratch && !p.scratch) throw new Error("paint: new_scratch goes with scratch: true");
				if (!p.scratch && isFinished(studio)) throw new Error("paint: the painting is already finished");
				try {
					const before = !p.scratch ? paintingEffects(studio) : undefined;
					const reply = text(tag(p, paintReply(await atEasel(studio, ["do", "-", ...on(p), ...(p.new_scratch ? ["--new"] : [])], p.lua, signal))));
					if (!p.scratch) {
						const after = paintingEffects(studio);
						const marked = before === undefined || after === undefined || after.chunks <= before.chunks || after.effects > before.effects;
						if (marked) {
							wholeLook = false;
							paintedInSitting = true;
						}
					}
					return reply;
				} catch (e) {
					throw new Error(hideCounters((e as Error).message));
				}
			},
		}),
		executionMode: "sequential",
	});

	registerLook(pi, studio, limits, undefined, () => { wholeLook = true; });

	pi.registerTool({
		...defineTool({
			name: "finish_painting",
			label: "finish_painting",
			description: FINISH_PAINTING_DESCRIPTION,
			parameters: Type.Object({}, { additionalProperties: false, required: [] }),
			async execute() {
				if (isFinished(studio)) {
					return text("The painting is finished. Give the painting's title (if you give it one) and a few sentences about the picture in your final reply.");
				}
				if (paintedInSitting) {
					throw new Error("finish_painting: you painted in this sitting; end this sitting so you can return with fresh eyes (and let any critic visit), then take a whole-canvas look in normal color and call finish_painting");
				}
				if (!wholeLook) {
					throw new Error("finish_painting: take a whole-canvas look in normal color since your last marks before finishing");
				}
				markFinished(studio);
				return text("The painting is finished. Give the painting's title (if you give it one) and a few sentences about the picture in your final reply.");
			},
		}),
		executionMode: "sequential",
	});

	pi.registerTool({
		...defineTool({
			name: "probe",
			label: "probe",
			description:
				"The paint on the canvas as it is now, in numbers. at: \"x,y\" in canvas units, a point; or crop: \"x0,y0,x1,y1\" (two opposite corners), the average over that area. " +
				"The reply gives the paint's color as red, green and blue from 0 to 255 and its value from 0 (black) to 255 (white), twice. " +
				"The line \"color\" has them without the gallery's light; that color is what a look without a mode shows. " +
				"The line \"in gallery light\" has them in the gallery's light; that color is what mode \"gallery\" shows, and that value is what the gray mode \"value\" shows. " +
				"Last, whether the paint there is open, setting, tacky or dry (over an area, the share of each). " +
				"It doesn't say which piles the paint came from: the canvas keeps the color, not the piles.",
			parameters: Type.Object({ scratch, at: Type.Optional(Type.String()), crop: Type.Optional(Type.String()) }),
			async execute(_id, p, signal) {
				const where = probeArgs(p);
				try {
					return text(tag(p, await atEasel(studio, ["probe", ...on(p), ...where], undefined, signal)));
				} catch (e) {
					throw new Error(toolWords((e as Error).message));
				}
			},
		}),
		executionMode: "sequential",
	});

	pi.registerTool({
		...defineTool({
			name: "note",
			label: "note",
			description: "Add an entry to your journal, notes/journal.md, stamped with the painting's time. " +
				"To revise what is already there, give the exact passage to change as `replaces`: `text` takes its place.",
			parameters: Type.Object({ text: Type.String(), replaces: Type.Optional(Type.String()) }),
			async execute(_id, p, signal) {
				if (p.replaces !== undefined) return text(reviseJournal(studio, p.replaces, p.text));
				notePath(studio, JOURNAL, "note");
				return text(await atEasel(studio, ["note", "-"], p.text, signal));
			},
		}),
		executionMode: "sequential",
	});

	// the atelier's painters only (atelier/run.py lists it in --tools): notebook.md carries over between paintings
	pi.registerTool({
		...defineTool({
			name: "notebook",
			label: "notebook",
			description: "Add to your notebook, notebook.md. It carries over from one painting to the next. " +
				"To revise what is already there, give the exact passage to change as `replaces`: `text` takes its place.",
			parameters: Type.Object({ text: Type.String(), replaces: Type.Optional(Type.String()) }),
			async execute(_id, p) {
				return text(writeNotebook(studio, p.text, p.replaces));
			},
		}),
		executionMode: "sequential",
	});

	pi.registerTool({
		...defineTool({
			name: "status",
			label: "status",
			description: "The canvas's setup. While a chunk is still running, how far it has got; while the easel rebuilds the painting from its log, how many of its chunks are done.",
			parameters: Type.Object({ scratch }),
			async execute(_id, p, signal) {
				return text(tag(p, statusReply(await atEasel(studio, ["status", ...on(p)], undefined, signal))));
			},
		}),
		executionMode: "sequential",
	});

	pi.registerTool({
		...defineTool({
			name: "log",
			label: "log",
			description: "The painting so far: every chunk that ran, in order (paintings/lua/painting.lua).",
			parameters: Type.Object({ scratch, find: Type.Optional(Type.String({ description: FIND })) }),
			async execute(_id, p, signal) {
				const whole = p.scratch ? "paintings/lua/scratch.lua" : "paintings/lua/painting.lua";
				const log = logReply(await atEasel(studio, ["log", ...on(p)], undefined, signal));
				return text(tag(p, p.find ? logFind(log, p.find, whole) : tail(log, 50_000, whole)));
			},
		}),
		executionMode: "sequential",
	});

	// read gets the path that was checked, so it can't resolve the painter's spelling to another file
	pi.registerTool({
		...read,
		async execute(id, p, signal, onUpdate, ctx) {
			const real = studioPath(studio, p.path);
			if (!real) throw new Error(`${p.path} is outside the studio`);
			if (!existsSync(real)) throw new Error(`${p.path}: no such file in the studio`);
			const listing = directoryListing(real);
			if (listing !== undefined) return text(listing);
			return read.execute(id, { ...p, path: real }, signal, onUpdate, ctx);
		},
		executionMode: "sequential",
	});
}

/** `look`, as the painter has it; the critic's session (critic.ts) has the same tool. */
export function registerLook(pi: ExtensionAPI, studio: string, limits: PruneLimits, critic?: { resolve: (path: string) => string; description: string }, onWholeLook?: () => void): void {
	const physical = existsSync(join(studio, "bin", "physical"));
	const read = createReadToolDefinition(studio);
	const viewOptions = ["crop", "mode", "light", "size", "grid", "survey", "compare"] as const;
	const tool = defineTool({
		name: "look",
		label: "look",
		description: critic?.description ??
			"Look at the canvas as it is now. Without options: the whole canvas, scaled down. " +
			"crop: \"x0,y0,x1,y1\" in canvas units (two opposite corners), at full detail up to 1200 pixels a side; larger crops are scaled down. The reply gives the scale in pixels per canvas unit. " +
			(physical ? "" : "mask: a global mask's name (or several, comma-separated), shown as outlines and a light fill over the view. ") +
			"mode: \"value\" (the picture in grays, its lightness alone, in the gallery light), \"squint\", \"edges\" (the picture's edges drawn over a dim gray of it: orange where an edge is hard, blue where it is soft, brighter the more the lightness changes across it; hard and soft as they read at the size of the image the look returns), \"mirror\", \"relief\" (a raking light on the paint's ridges and furrows), \"gallery\" (the light the picture hangs in) or several, comma-separated. " +
			"light: \"azimuth,elevation\" in degrees for the relief light (default \"135,25\", from the upper left). size: the long side in pixels. " +
			"grid: true, or a spacing in canvas units. " +
			"survey: true surveys the whole canvas at full detail, as several tiles (with mode, not crop or size); a partial reply lists remaining tiles to read in separate turns. " +
			"compare: the path of an image in this studio, usually an earlier look, resized to the current view's height and shown left of it; to compare an earlier look, supply matching crop, mode and light options explicitly. " +
			"ref: the path of a picture of the motif in this studio (a photograph, a study), fitted to the canvas's shape (scaled to cover it and centered, so a picture of another shape loses its edges) and shown left of the same view of the canvas: the same crop, size, mode and grid, as a picture pinned beside the easel. " +
			"hold: the name of a knife (what is on it) or a pile (a fresh load), with at: \"x,y\" (canvas units): the loaded knife held up to the canvas there, its paint thick on the blade (crop sets the passage). Supports mode value, squint, relief or gallery" + (physical ? " and light;" : ", light and mask;") + " size, grid, mirror and edges are unavailable with hold. It shows the paint on the knife, not how it would look laid. " +
			"palette: true shows the palette board instead: each pile knifed out thick and smeared thin across a black stripe.",
		parameters: Type.Object({
			scratch,
			crop: Type.Optional(Type.String()),
			...(physical ? {} : { mask: Type.Optional(Type.String()) }),
			mode: Type.Optional(Type.String()),
			light: Type.Optional(Type.String()),
			survey: Type.Optional(Type.Boolean()),
			compare: Type.Optional(Type.String()),
			ref: Type.Optional(Type.String()),
			hold: Type.Optional(Type.String()),
			at: Type.Optional(Type.String()),
			pose: Type.Optional(Type.String()),
			side: Type.Optional(Type.String()),
			palette: Type.Optional(Type.Boolean()),
			size: Type.Optional(Type.Number()),
			grid: Type.Optional(Type.Union([Type.Boolean(), Type.Number()])),
		}),
		async execute(id, p, signal, onUpdate, ctx) {
			if (critic && Object.keys(p).some((key) => !(viewOptions as readonly string[]).includes(key))) {
				throw new Error("look: you can view the painting and its earlier looks, not the scratch canvas, masks, knives or the palette");
			}
			const { scratch: onScratch, ...view } = p;
			let said: string;
			lookArgs(view); // validate combinations before resolving compare paths
			if (p.survey && p.compare) throw new Error("look: survey and compare are two looks; ask for one");
			if (p.ref && (p.survey || p.compare || p.hold)) throw new Error("look: ref is a look of its own: no survey, compare or hold");
			// ref: a picture of the motif in this studio, nothing outside it (as `read`)
			let ref = p.ref || undefined;
			if (ref !== undefined) {
				ref = studioPath(studio, ref);
				if (ref === undefined) throw new Error("look: ref is the path of a picture of the motif in this studio");
			}
			// compare: an image in this studio, nothing outside it (as `read`)
			let compare = p.compare || undefined; // (an empty path is none)
			if (compare !== undefined) {
				compare = critic ? critic.resolve(compare) : studioPath(studio, compare);
				if (compare === undefined) throw new Error("look: compare is the path of an image in this studio");
			}
			try {
				said = await atEasel(studio, ["look", ...on(p), ...lookArgs({ ...view, compare, ref })], undefined, signal);
			} catch (e) {
				throw new Error(toolWords((e as Error).message)); // the easel's messages name its command-line flags
			}
			let paths: string[];
			({ said, paths } = renameLooks(studio, said));
			said = `${label(onScratch)}\n${said}`;
			if (paths.length === 0) throw new Error(said);
			// (a survey names several looks: each is read, in order)
			const reads = [];
			for (const path of paths) reads.push(await read.execute(id, { path: critic ? critic.resolve(path) : path }, signal, onUpdate, ctx));
			const images = reads.flatMap((r) => r.content.filter((c) => c.type === "image"));
			if (!onScratch && !p.crop && !p.palette && !p.hold && !p.survey && (!p.mode || p.mode === "color") && images.length > 0) {
				onWholeLook?.();
			}
			if (p.survey) return { ...reads[0], ...surveyReply(said, paths, images, limits) };
			return { ...reads[0], content: [{ type: "text" as const, text: said }, ...images] };
		},
	});
	if (critic) tool.parameters = Type.Pick(tool.parameters, viewOptions, { additionalProperties: false }) as typeof tool.parameters;
	pi.registerTool({
		...tool,
		executionMode: "sequential",
	});
}
