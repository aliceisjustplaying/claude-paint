# Painter harness

A pi setup for the claude-paint painters that gives them only what we give them:
our system prompt, the `bash` and `read` tools, and our own compaction. Nothing
from the machine's global pi setup (packages, `~/.pi/agent/extensions`,
`APPEND_SYSTEM.md`, `AGENTS.md`, skills, prompt templates) reaches the model.

| file | what it is |
|---|---|
| `painter.ts` | extension: drops pi's `APPEND_SYSTEM.md` addendum, context files, skills and guidelines from the system prompt, strips the leading `<!-- -->` comment of `system_prompt.md`, makes `bash`/`read` run one at a time, and manages image history with `image-history.ts` |
| `context-images.ts` | survey limits and legacy provider pruning (see "Images in the request"); `test/context-images.test.ts` tests it (`node --test harness/painter/test/context-images.test.ts`) |
| `pace.ts` | input tokens per minute: with `PAINTER_INPUT_TPM`, `painter.ts` holds each request until the last minute's input tokens plus its own fit that budget; and it makes a per-minute quota 429 (Google's `...PerMinute` quota ids) retryable for pi's retry, which skips errors that mention "quota exceeded" or "billing". `PAINTER_MAX_IMAGES` / `PAINTER_MAX_IMAGE_MB` set `context-images.ts`'s limits for a lane (round 18g's Gemini lane: 8 images, 1.5M tokens a minute under Google's 2M). `test/pace.test.ts` tests it |
| `compaction.ts` | extension: `session_before_compact` with a deterministic summary, no model call; also sets the compaction thresholds (see "Settings") |
| `summary.ts` | the summary `compaction.ts` returns; `test/summary.test.ts` tests it |
| `notebook.ts` | the atelier's `notebook` tool (`atelier/`, listed in its `--tools` only): appends to or revises `notebook.md`, every call kept in `out/easel/notebook-revisions.jsonl`; `test/notebook.test.ts` tests it |
| `system_prompt.md` | the painter's system prompt and journal handoff guidance |

## Recovery

The house and round 29 runners keep a retry deadline with each failed sitting.
A restart waits only for the time remaining, including any longer provider hint.
Six failures without new marks or twelve total stop a run unfinished. Only an
increase in recorded painting effects clears the stall count. A journal edit,
a query or a missing effects file cannot reset it. A critic's verdict alone
cannot end a painting. The painter finishes explicitly by calling
`finish_painting` in a fresh sitting with no new marks on the painting, after a
whole-canvas look in normal color.

Keep the latest `Open passages:` list short and complete. The harness quotes it
before the brief when a sitting resumes or the conversation is condensed, even
if the journal is long enough to be clipped. For sitting recovery,
`PAINTER_OPEN_PASSAGES=1` groups it with the critique and `0` omits the extra
list. The critic gets the journal through `read` after a first look at the canvas.

## Independent critiques

For several readings, add a `council` array to `PAINTER_CRITIC` with two or more entries,
each containing a distinct `label` and its pi `args`. Each critic sees the same
canvas and reads the journal independently. The painter receives all replies
as Critic A, Critic B and so on, shuffled for each visit. The studio viewer takes
the names from `ask_critic` tool metadata. The lines after each successful
visit in the runner's `visits.log` identify them in letter order, including
visits at the end of a sitting. Keep the log outside the studio.

## Direct messages

New `atelier/run.py` runs enable an inbox by default. `--no-inbox` disables
delivery for that run (`configure(..., inbox=False)` does the same in a runner
configuration). Existing or already-running painters aren't changed.

```sh
scripts/tell-painter /path/to/run/OPUS "Your message"
scripts/tell-painter /path/to/paint-studio-ab12 "Your message"
```

The studio form uses `.painter-run`, written by the runner when it starts a
sitting. The command appends timestamped plain text from the studio operator to
`painter-inbox.json` in that run directory. It never writes painting logs,
journals or critic notes. Anyone with write access to that directory can
write messages; this is a local channel, not an authenticated remote service.

After each top-level tool call (or at the end of a tool-less turn), the harness
delivers waiting messages as a `role: "user"` steering message via
`pi.sendUserMessage(..., { deliverAs: "steer" })`, so the painter receives them
on the user channel rather than inside tool output. Messages left when a sitting
ends go at the top of the next sitting's opening user message, before its
recovery text. Each message has this framing, with its text unchanged:

```text
A message from the person who runs this studio:

<message text>

End of message.
```

`painter-inbox.json` is both the inbox and its delivery log. Every entry has
an `id`, `timestamp` and `text`. A committed `delivery` records `time`,
`sitting`, `session`, `channel` (`"opening"` or `"steer"`), `tool_call` and
`tool` (both null for user-message deliveries). The session transcript contains
the text too.

Writers share a file lock and atomically replace the inbox/log. An
`attaching` delivery reserves the message while pi writes its transcript.
The next request or the end of the agent turn confirms the persisted
receipt and marks it `delivered`. A restart or a later send reconciles an
interrupted attachment: a persisted receipt is committed once; an attachment
whose process died before writing its receipt becomes pending again.
This records delivery into the conversation, not whether the model read or
acted on it. No inbox means no added prompt text or changed tool results.

For another launcher, set `PAINTER_INBOX_DIR` to the run directory and
`PAINTER_INBOX_SITTING` to the sitting number. Both are removed from the
painter's environment after the harness reads them. Persistent pi sessions
are required for delivery receipts.

Tests: `scripts/test` runs the Python inbox tests and
`test/inbox-hooks.test.ts`. The real-pi integration check is
`node --test harness/painter/test/inbox.test.ts` (with `pi` on PATH and
`TMPDIR` pointing to scratch), like the other pi integration checks here.

## Launch commands

Run from the studio folder (pi's cwd is the studio). `H` is this folder,
`BLACK` is Alice's installed pi-black extension, `TEMP_GUARD` her persistent-temp
extension (sets TMPDIR under ~/tmp and blocks writes to OS temp folders, with the
reason shown to the painter; it adds no prompt text):

```sh
H=~/src/a/claude-paint/harness/painter
BLACK=~/.pi/agent/git/github.com/aliceisjustplaying/pi-black/extensions/pi-black.ts
TEMP_GUARD=~/.pi/agent/extensions/persistent-temp.ts

# Opus lane (anthropic, Claude subscription login)
pi --print --no-extensions -e "$H/painter.ts" -e "$H/compaction.ts" -e "$TEMP_GUARD" -e "$BLACK" \
   --system-prompt "$H/system_prompt.md" --tools bash,read \
   --no-context-files --no-skills --no-prompt-templates --no-approve \
   --provider anthropic --model claude-opus-5-5 --thinking high \
   "Your brief is in BRIEF.md in this folder. Your last message is your reply: the paths of the saved painting and its log, its title if you give it one and, if you like, a few sentences about the picture."

# Gemini lane (openrouter, API key): the same without -e "$BLACK"
pi --print --no-extensions -e "$H/painter.ts" -e "$H/compaction.ts" -e "$TEMP_GUARD" \
   --system-prompt "$H/system_prompt.md" --tools bash,read \
   --no-context-files --no-skills --no-prompt-templates --no-approve \
   --provider openrouter --model google/gemini-3.8-flash --thinking high \
   "<same message>"
```

The message is round 19's (`r19_chains.py`; rounds 16 to 18 sent "Complete
your task autonomously. Read BRIEF.md in this folder and follow it exactly.
That file is your whole brief. Your FINAL message is the reply it asks
for."). From a Python launcher, pass the same list with `stdin=DEVNULL`, as
round 16 did.

- `--no-extensions` disables every configured and discovered extension,
  including pi-anthropic-compat's native compaction and pi-codex-compaction;
  the explicit `-e` paths still load.
- `--no-approve` ignores the studio's `.pi/`, so nothing a painter writes
  there takes effect in a later sitting. The studio has no `.pi/` from us:
  `compaction.ts` sets the compaction thresholds. (Round 17 launched with
  `--approve` and a `.pi/settings.json`, which its painters read.)
- pi-black is loaded only for the Anthropic lane: see below.

## Why pi-black, and not pi-anthropic-compat

- **pi-anthropic-compat is compaction only.** It registers
  `session_before_compact` (native Anthropic compaction, the round 16
  summaries), `before_provider_request` (writes system/tools templates and
  replays signed summaries) and `context_with_system` (hides pi's readable
  summary once a signed one exists), plus the `/anthropic-settings` command.
  Its README: "It never replaces the `anthropic` provider." Opus works
  without it (checked below).
- **pi-black is what routes Anthropic OAuth requests through the Claude
  subscription.** `auth.json` holds an `oauth` credential for `anthropic`.
  Without pi-black, pi itself warns: "Anthropic subscription auth is active.
  Third-party harness usage draws from extra usage and is billed per token,
  not your Claude plan limits." pi-black wraps only the built-in Anthropic
  provider and transforms only OAuth requests. It adds no tools, commands or
  compaction. On the wire it prepends Claude Code's billing block and the
  system line "You are a Claude agent, built on Anthropic's Claude Agent
  SDK." (and a model-identity line for Fable 5.1, Opus 5 and Sonnet 5, not
  Opus 5.5). Round 16 painters had the same blocks.
- **OpenRouter needs nothing.** It's pi's built-in provider with an API key.
  None of the global extensions touch it.
- **pi-batch-order is replaced.** Round 16 painters had it globally: it
  serializes conflicting tool calls in one assistant message, for example two
  `bin/easel` commands in one message. `painter.ts` gets the same effect by
  registering pi's own `bash` and `read` with `executionMode: "sequential"`.

## Images in the request

A round 17 painter hit HTTP 413 after 74 looks at 33.7 MB of base64.
The original workaround removed earlier images in batches of five. Changing
a tool result that the provider has already seen can invalidate reasoning
that followed it. A signed block on disk is no guarantee of reuse.

On Anthropic, OpenAI and OpenAI Codex, `image-history.ts` keeps earlier
images in place for painters and critics. The default budget is 480 images
and 96 MB of base64. This is a local guardrail, independent of the token
window. Set `PAINTER_HISTORY_MB` for a smaller transport or to opt another
provider in. Existing explicit `PAINTER_MAX_IMAGES` and `PAINTER_MAX_IMAGE_MB`
apply to surveys and override history defaults. Other lanes keep their
existing rolling limits, including Gemini's input-rate controls.

A survey still delivers up to 20 images and 12 MB by default. Partial
surveys list the remaining files to read. If the complete history goes
over budget, Pi records a `paint-image-budget` compaction at the completed
tool turn. It keeps up to six recent whole exchanges within a quarter
of the budget, always keeping the latest exchange. A single enormous
exchange or an oversized resume may still exceed the cap. In that case
only images that fail to fit in chronological order are explicitly marked
unseen. Appending a new image cannot displace a previously shown one.

The session log keeps the originals. Inspect `painter-request-images` or
`critic-request-images` for counts. A real compaction or a fresh sitting
changes the prefix and can lose earlier reasoning. A fresh sitting starts a
new session with recovery material. Resuming the same session reuses its log.

## Compaction

`compaction.ts` answers every `session_before_compact` (threshold, overflow
and manual) with this summary, built from the studio's files and the session
entries:

1. one neutral line: "Earlier parts of this session were condensed." (to
   round 18: "Earlier parts of this conversation were condensed. Look at
   the canvas to see where the painting stands.", an instruction)
2. `BRIEF.md`, verbatim
3. `notes/journal.md`, verbatim but quoted (every line starts with `> `,
   after a line saying these are the painter's own notes), so a heading in
   the journal can't pass for one of the summary's; only the last 120,000
   characters if it's longer, with a pointer to the file
4. the painting's globals as the easel's Lua state holds them (`easel
   globals`, through the same client and time limit as the tools): name, the
   chunk that last assigned it and what it holds; the 150 most recently
   assigned. If the easel can't answer, the summary says so
5. the canvas clock: chunks in the log, the last valid `day N, HH:MM` line
   a successful `paint` call printed (`wait()` returns it; other tools'
   results and failed chunks don't count), the last valid journal stamp

6. a saved canvas view, the opening task, the latest available critique and
   recent delivered studio messages. The painter attaches the view to requests.
   Critics get only their review prompt and recent look receipts alongside
   retained messages, with no access to the painter's private handoff.

For token-based compaction the painter keeps
`firstKeptEntryId` and `tokensBefore` from pi's preparation, so the recent
`keepRecentTokens` of conversation stay verbatim after the summary. It never
returns nothing, even when a file can't be read, so pi's built-in LLM
summarizer (with its "Next Steps" section) never runs. The entry's
`details.type` is `claude-paint-painter-compaction`, with the resolved
settings, chunk count, clock and number of globals.

### Settings

`compaction.ts` sets them, for every model, in `COMPACTION`:

```ts
export const COMPACTION = { enabled: true, reserveTokens: 100_000, keepRecentTokens: 20_000 } as const;
```

Pi triggers token compaction when context exceeds the configured window
minus `reserveTokens`. A 272K window gives a 172K threshold and a 1M window
gives 900K. Set `PAINTER_COMPACT_RESERVE` in tokens for a different reserve.
Pi also handles HTTP 413 through its overflow compaction path.

`PAINTER_COMPACTION_NOTES=1` adds a paragraph after the summary's header line
(`CARRIES_OVER` in `summary.ts`) saying what carries over and that the
journal does, for a painter whose session is condensed often.

Round 17's painters read the settings file in their studio (`cat
.pi/settings.json` was the first thing both did), so the values moved out of
the studio. Pi has no extension API for settings and no flag or environment
variable for a settings file. `PI_CODING_AGENT_DIR` moves the whole agent
directory, `auth.json` included, and pi locks `auth.json` for an OAuth refresh
at `<path>.lock` without resolving links, so a linked `auth.json` would get a
second lock and two pi processes could refresh the same token at once. So
`compaction.ts` overrides the four compaction getters of pi's `SettingsManager`
(the class `@earendil-works/pi-coding-agent` exports, the same module pi runs)
in the painter's process. Pi's own threshold check, cut point and overflow
recovery then use `COMPACTION`, whatever the global settings or a studio
`.pi/settings.json` say. If pi's `SettingsManager` ever lacks those getters,
it prints a line to stderr and pi's settings apply. Each compaction entry
records `details.settings` (what pi used) and `details.harnessSettings`
(whether that was `COMPACTION`). Everything else in the global settings still
applies (for example `retry`: 120 retries, 60 s apart).

Checked 2026-09-27 with Haiku 4.5 (200K window) on a fake session of about 31K
tokens whose last reply reported 130,010 input tokens, launched as above with
no `.pi/` in the studio: with the committed `compaction.ts` of before this
change (global settings: `reserveTokens` 27200) nothing compacted; with this
one pi compacted before the prompt, `"reason": "threshold"`, `"settings":
{"enabled": true, "reserveTokens": 100000, "keepRecentTokens": 20000}`,
`"harnessSettings": true`, and the reply's input fell from 31,190 to 21,296
tokens. Opus 5.5 with the Opus launch above (pi-black, `--no-approve`)
answered a one-line prompt (`stopReason: "stop"`, $0.0013).

## Verification (2026-09-27)

A fake studio in scratch (BRIEF.md, a three-entry journal, a three-chunk
`painting.lua`, a stub `bin/easel`). Haiku 4.5 ran over RPC with the command
above plus `--session-dir`, and a haiku-only `keepRecentTokens: 1` override
so a short session could compact. Then `{"type":"compact"}`. From the
session `.jsonl`:

- system message: `sections` = `preamble` (the text of `system_prompt.md`,
  then still carrying a DRAFT comment that painter.ts strips) and `cwd`; `toolsAdded` = `bash`, `read`
- compaction entry: `"fromHook": true`,
  `"details": {"type": "claude-paint-painter-compaction", "version": 1, "reason": "manual", "settings": {"enabled": true, "reserveTokens": 100000, "keepRecentTokens": 1}, "chunks": 3, "lastChunk": 3, "globals": 6, "clock": "day 2, 16:05", "journalStamp": "day 2, 16:05"}`
  (`reserveTokens` 100000 is the studio file's; the global value is 27200)
- after compaction, the model quoted the header line back

One-line prompts with the launch commands above: `anthropic/claude-opus-5-5`
answered (`stopReason: "stop"`, $0.0045) and `openrouter/google/gemini-3.8-flash`
answered ($0.0004).
