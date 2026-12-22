# agy at the easel

This setup configures the official agy CLI for an approved studio. An operator starts agy and signs in by hand; the setup starts no model and handles no account. The studio's BRIEF.md and reading list are the approved ones, unchanged.

## Start

From the studio folder, `agy --agent easel-painter` starts the restricted painter. For Argon high, the installed CLI lists `gemini-4-argon-high`: `agy --agent easel-painter --model gemini-4-argon-high --effort high`. Account capacity is not verified by listing models.

The agent has an empty built-in tool list and inherits the studio's MCP configuration, matching the working agy studios. Explicit `mcp_easel_*` names in the agent's tool list failed in earlier trials. The easel server supplies `paint`, `look`, `note`, `status`, `log`, `read`, `reference`, `reference_list`, `end_sitting` and `finish_painting` with alwaysLoad metadata. Shell execution, plugins and subagents remain disabled. Because customizations are inherited, global instructions such as `~/.gemini/GEMINI.md` can also reach the painter. The operator checks inherited instructions before launch; setup does not change global settings. agy asks for approval of MCP tool calls. No skip-permissions flag is used.

agy attaches MCP tools only from the second turn, so the first message is this greeting and the launch message goes second:

> Hi, welcome to the studio, it's good to have you here. A quick hello back is plenty for now.

The setup starts the easel server with `--agy`. Every tool then carries `_meta` `{"antigravity/alwaysLoad": true}`, and text replies over 8,000 bytes come back in pages, because agy 1.3.5 cuts a text tool result over about 9.9 KB to its head and tail. `read` and `log` take a `page`. A longer `paint` or `end_sitting` reply is saved whole under `out/easel/replies/`, and its first page names the `read` call for the rest. Each page ends with one line naming the next call.

The launch message below, sent second, is the house runner's `PAINTER_MSG`. The painter reads BRIEF.md with the easel's read tool.

> Your brief is in BRIEF.md in this folder. Your last message is your reply: the painting's title if you give it one and a few sentences about the picture. In this first painting sitting, aim for a readable provisional whole: the drawing, the large values and colors and the main spatial relationships, enough that the whole picture reads. After each campaign, choose the next one from what the whole picture needs. When the whole reads, it usually serves the picture to end the sitting there and come back with fresh eyes, rather than carry every passage to finished detail now. If the picture comes right in one direct campaign, painting it that way is yours to choose; whenever you judge the painting finished, take a whole-canvas look in normal color since your last marks, record your reflections in your journal and call `finish_painting`. At the end of a sitting you're continuing later, leave a handoff in your journal and last reply. In the journal, say what you think the picture needs next and why. Then list the passages still open under a line reading `Open passages:`, one passage to a line starting with `- `, saying where it is and what it still needs, or write `Open passages: none` when nothing is open; the next sitting shows you that list. Add concrete material and handling notes to carry forward, from what you observed and from recipes that failed (substrate and wetness, drying, recipe ratios, medium or thinner, brush load, coverage and viewed result — never general behavioral rules or inspection checklists for yourself; label broader material claims as hypotheses). Before retrying a failed recipe, identify what has changed and why that could address the observed failure. Record what you observed and what remains uncertain.

## Friedrich die roll

From a main checkout, export a new empty studio and reuse the Friedrich house preparation with agy configuration:

```sh
STUDIO=/path/to/paint-studio-abcdef
RUNNER=/path/to/friedrich-agy-runner
scripts/export_r16_studio friedrich "$STUDIO"
scripts/prepare_friedrich_studio "$STUDIO" \
  --house notes/round29/runner --runner-dir "$RUNNER" \
  --studio-notes notes/round29/runner/studio_notes.md \
  --die-roll --agy --sessions-root ~/.pi/agent/sessions \
  --critic --critic-model anthropic/claude-fable-5-2:xhigh \
  --pi-black ~/.pi/agent/pi-black/extensions/pi-black.ts
scripts/agy_die_roll message
cd "$STUDIO"
agy --agent easel-painter --model gemini-4-neon-high --effort high
```

The critic options reuse the Friedrich critic reading and guide row. `--pi-black` names the installed extension file; without it, preparation uses the house runner's default path. Omitting `--critic`, `--critic-model` and `--pi-black` prepares a studio without a critic.

Sitting 0 uses the configured `server.py --concepts-only --agy`, which exposes only `read` and `write_concepts`, with no easel commands, critic or sitting timer. The critic configuration stays in the MCP config for the painting session, but the concepts-only server clears it from its environment. Send the greeting above first, then the exact output of `scripts/agy_die_roll message`. Exit agy after the concepts are saved. From the source checkout:

```sh
scripts/agy_die_roll roll "$STUDIO" --run-dir "$RUNNER/run"
```

On the first parse failure this prints the unchanged retry message and exits nonzero without rolling or changing the server mode. Restart the same concepts-only session, send the greeting first and that retry message second, then exit and run the roll command once more. A second parse failure stops the flow. A successful command records `die_roll.json` in the run folder, switches the studio configuration to the normal `server.py --sittings --agy` and prints the exact painting message: the chosen concept, a blank line and the house launch message above. It refuses an existing roll record or any chunk in either painting log. Keep the run folder for this studio.

For the painting session:

```sh
cd "$STUDIO"
agy --agent easel-painter --model gemini-4-neon-high --effort high
```

Send the greeting first and the successful roll command's full output second. This is a new agy conversation so it loads the normal tools rather than the sitting-0 tool list. Neither preparation nor the roll command starts a painter.

## Sittings

`end_sitting` holds the tool call open through the configured break, then returns the house runner's `SITTING_MESSAGE` (or `FINISHING_MESSAGE` when critics judged the painting finished or a no-critic run left no open passages), the next sitting's number, the painting clock, the journal and a fresh whole-canvas PNG. The house runner has no scheduled break or sitting timer, so the defaults are a zero-second break and an untimed sitting. Setup accepts `--break-seconds` and `--sitting-seconds`. `--sitting-seconds` sets a time budget that `status` reports; painting continues past it. The painting is complete when the painter calls `finish_painting` after a whole-canvas look in normal color since its last marks. `out/easel/sittings.json` and `out/easel/finished.json` record completion; quota errors and CLI exits leave them unset.

During `end_sitting` the server pings every 15 seconds and sends MCP progress notifications when the client supplies a progress token. agy 1.3.4 contains a tool-call timeout path, and its public docs give neither the deadline nor whether pings reset it, so a long break needs checking in the first real session. An interrupted wait keeps its due time on disk, and the next `end_sitting` call resumes it.

## Recording

`out/easel/mcp/session.jsonl` records tool calls, returned text and PNGs live. The Lua is in `paintings/lua/painting.lua` and the journal in `notes/journal.md`. `.agents/recording.json` names the raw recorder and the merged viewer output. Tool calls and looks appear in the viewer as soon as the stdio server starts recording. The converter writes the merged file into the same session folder and renames each viewer link to the raw recorder as `.jsonl.raw`, leaving the recorder file intact. The viewer then shows the merged timeline.

A separate converter follows agy's transcript and the recorder; it never starts agy. agy's status-line documentation gives `transcript_path`, usually `~/.gemini/antigravity/brain/<conversation-id>/.system_generated/logs/transcript.jsonl`. An interactive agy 1.3.5 session with Gemini wrote `~/.gemini/antigravity-cli/brain/<conversation-id>/.system_generated/logs/transcript_full.jsonl`, with `transcript.jsonl` beside it. `transcript.jsonl` cuts long fields, the painter's replies and tool arguments included, to a head and tail around a `<truncated N bytes>` marker and stores arguments as JSON strings. `transcript_full.jsonl` keeps every field whole with decoded arguments, so the converter reads that file. The output path is the `output` field in `.agents/recording.json`. With the real paths and the exact model label, the operator command is:

```sh
uv run --no-project /path/to/claude-paint/harness/agy/convert.py \
  --recorder "$PWD/out/easel/mcp/session.jsonl" --transcript /path/to/transcript_full.jsonl \
  --output /path/to/merged/agy.jsonl \
  --model 'EXACT SELECTED MODEL' --follow
```

For a hand-started studio, `watch.py` runs that command for you. It finds the studio's agy conversations in agy's launch logs (`<agy-dir>/log/cli-*.log`), joins their `transcript_full.jsonl` files in launch order under `--work` and keeps one `convert.py --follow` running on the joined file.

The converter maps the documented stream-json response fields, keeps each recorder tool call and image once and keeps unknown events without showing them as prose. Thinking appears only when the transcript exposes it. In the interactive transcript, `USER_INPUT.content` becomes user text and `PLANNER_RESPONSE.thinking` and `PLANNER_RESPONSE.content` become assistant thinking and text. Transcript `created_at` times have second precision and recorder times have millisecond precision, so the converter matches easel tool names in step order and places the prose after each tool step behind the matching recorder result. Tool calls, results and images come from the recorder alone, so none appear twice. The raw files stay intact. The tests cover made-up events and a shortened real transcript with no token counts or secrets, including partial and follow updates.

## Stop

Ctrl+C in agy's terminal interrupts the active turn. Exiting agy disconnects the stdio server and cancels its active MCP request. A break wait stops there. An oil-paint chunk the easel daemon has already started runs to its end after agy stops, and if it succeeds its marks stay on the painting; a chunk still waiting for the daemon is skipped. The easel can stay open, as it does between house sittings. The first session checks that agy really cancels the request. These steps affect only this agy session and its easel.

Sources: [MCP](https://antigravity.google/docs/cli/mcp/), [custom agents](https://antigravity.google/docs/subagents/), [permissions](https://antigravity.google/docs/cli/permissions/), [headless output](https://antigravity.google/docs/cli/headless/) and [transcript path](https://antigravity.google/docs/cli/statusline/).
