"""One clean, tool-less-by-default model call through each subscription CLI on this machine.

Every call runs in an environment built from an allowlist, so neither cloud credentials nor the
operator's own agent instructions reach the model. Bedrock is refused before anything starts.
"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass, field
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

ART_MODELS = {"codex": "gpt-6.3-astra", "claude": "claude-opus-5-6"}
PAINTERS = tuple(ART_MODELS.values())
CRITICS = (*PAINTERS, "claude-fable-5-2")
ART_EFFORT = "xhigh"

PROVIDERS = {
    "claude-opus-5-6": "claudeAgent",
    "claude-fable-5-2": "claudeAgent",
    "gemini-helium": "antigravity",
    "gemini-4-neon": "antigravity",
    "gpt-6.3-astra": "codex",
}
KEEP = ("PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SSL_CERT_FILE", "NIX_SSL_CERT_FILE",
        "CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN")
BEDROCK_MODEL = re.compile(r"bedrock|^arn:aws|^(us|eu|apac|global)\.|^(anthropic|openai)\.", re.IGNORECASE)
# agy offers an MCP server's tools only from the second turn (harness/agy/LAUNCH.md).
AGY_GREETING = "Hi, welcome to the studio, it's good to have you here. A quick hello back is plenty for now."
AGY_AGENT = """---
name: evaluator
description: A visitor to this studio.
tools: [{tools}]
mainAgent: true
subagent: false
commandExecutionPolicy: "off"
skills: []
plugins: []
inheritCustomizations: false
---

{system}
"""
CODEX_OFF = ("apps", "plugins", "image_generation", "shell_tool", "unified_exec", "goals", "browser_use", "computer_use")


class BedrockRefused(RuntimeError):
    pass


class ProviderError(RuntimeError):
    pass


@dataclass
class Call:
    model: str
    system: str
    message: str
    effort: str = "high"
    mcp: dict | None = None             # one stdio server: {"command": ..., "args": [...]}
    tools: tuple[str, ...] = ()         # that server's tools
    cwd: Path | None = None             # default: an empty folder
    timeout: float = 1200


@dataclass
class Reply:
    text: str
    model: str
    provider: str
    seconds: float
    usage: dict = field(default_factory=dict)

    def record(self):
        return asdict(self)


def refuse_bedrock(*requested, env=None):
    """Abort if Bedrock is configured in the environment or named by any requested provider or model."""
    env = os.environ if env is None else env
    found = [name for name, value in env.items()
             if value and ("BEDROCK" in name.upper() or name.upper().endswith("_URL") and "bedrock" in value.lower())]
    if found:
        raise BedrockRefused(f"Bedrock is configured in the environment: unset {', '.join(sorted(found))}")
    for name in requested:
        if BEDROCK_MODEL.search(name):
            raise BedrockRefused(f"{name}: these evals never run on Bedrock")


def preflight(models, env=None):
    """Everything a run needs, checked before its first call."""
    refuse_bedrock(*models, env=env)
    for model in models:
        if model not in PROVIDERS:
            raise ProviderError(f"{model}: want one of {', '.join(PROVIDERS)}")
        binary = {"claudeAgent": "claude", "antigravity": "agy", "codex": "codex"}[PROVIDERS[model]]
        if not shutil.which(binary):
            raise ProviderError(f"{model}: {binary} is not on PATH")


def clean_env(**extra):
    return {**{key: os.environ[key] for key in KEEP if key in os.environ}, **extra}


def run(command, call, cwd, env, stdin):
    try:
        done = subprocess.run(command, cwd=cwd, env=env, input=stdin, text=True, capture_output=True, timeout=call.timeout)
    except subprocess.TimeoutExpired:
        raise ProviderError(f"{call.model}: no reply in {call.timeout:g} s") from None
    events = []
    for line in done.stdout.splitlines():
        try:
            events.append(json.loads(line))
        except ValueError:
            pass
    return done, events


def fail(call, done, detail=None):
    tail = (detail or done.stderr.strip() or done.stdout.strip() or "no output")[-600:]
    raise ProviderError(f"{call.model}: exit {done.returncode}: {tail}")


def claude_command(call):
    """The flags of scripts/claude_easel's council reader."""
    servers = {"mcpServers": {"easel": {"type": "stdio", **call.mcp}} if call.mcp else {}}
    return ["claude", "--print", "--model", call.model, "--effort", call.effort, "--tools", "",
            "--disable-slash-commands", "--setting-sources", "", "--strict-mcp-config", "--mcp-config", json.dumps(servers),
            "--allowedTools", ",".join("mcp__easel__" + tool for tool in call.tools),
            "--permission-mode", "dontAsk", "--system-prompt", call.system,
            "--no-session-persistence", "--output-format", "stream-json", "--verbose"]


def ask_claude(call, cwd, home):
    env = clean_env(ENABLE_TOOL_SEARCH="false", MCP_TIMEOUT="60000")
    done, events = run(claude_command(call), call, cwd, env, call.message)
    result = next((event for event in reversed(events) if event.get("type") == "result"), None)
    if done.returncode or not result or result.get("is_error"):
        fail(call, done, result and str(result.get("result")))
    hosts = {use.get("provider") for use in result.get("modelUsage", {}).values()} - {None}
    if hosts - {"firstParty"}:
        raise BedrockRefused(f"{call.model} was served by {', '.join(sorted(hosts))}, not the subscription")
    return result["result"], result.get("usage", {})


def agy_command(call):
    return ["agy", "--agent", "evaluator", "--model", f"{call.model}-{call.effort}", "--no-server",
            "--dangerously-skip-permissions", "--input-format", "stream-json", "--output-format", "stream-json"]


def ask_agy(call, cwd, home):
    """A private HOME holds only the sign-in, so ~/.gemini/GEMINI.md can't reach the model.

    The agent has no shell and no built-in tools but read_file, which agy needs to open the images
    it offloads from MCP replies; --dangerously-skip-permissions therefore approves only those reads
    and the eval's own server."""
    state = home / ".gemini/antigravity-cli"
    state.mkdir(parents=True)
    for name in ("antigravity-oauth-token", "installation_id"):
        (state / name).symlink_to(Path.home() / ".gemini/antigravity-cli" / name)
    agent = cwd / ".agents/agents/evaluator.md"
    agent.parent.mkdir(parents=True, exist_ok=True)
    agent.write_text(AGY_AGENT.format(tools="read_file" if call.mcp else "", system=call.system))
    messages = [call.message]
    if call.mcp:
        (cwd / ".agents/mcp_config.json").write_text(json.dumps({"mcpServers": {"easel": {**call.mcp, "cwd": str(cwd)}}}))
        messages.insert(0, AGY_GREETING)
    stdin = "".join(json.dumps({"event": "user", "message": {"role": "user", "content": text}}) + "\n" for text in messages)
    done, events = run(agy_command(call), call, cwd, clean_env(HOME=str(home)), stdin)
    results = [event["result"] for event in events if event.get("event") == "result"]
    if done.returncode or len(results) != len(messages) or results[-1].get("status") != "SUCCESS":
        fail(call, done, results and results[-1].get("error"))
    return results[-1]["response"], results[-1].get("usage", {})


def codex_command(call, instructions):
    command = ["codex", "exec", "--ignore-user-config", "--ignore-rules", "--ephemeral", "--skip-git-repo-check",
               "--sandbox", "read-only", "--web-search", "disabled", "--no-subagents", "--json",
               "--model", call.model, "--effort", call.effort]
    for feature in CODEX_OFF:
        command += ["--disable", feature]
    settings = {"approval_policy": "never", "model_instructions_file": str(instructions)}
    if call.mcp:
        settings |= {"mcp_servers.easel.command": call.mcp["command"], "mcp_servers.easel.args": call.mcp["args"],
                     "mcp_servers.easel.default_tools_approval_mode": "approve"}
    for key, value in settings.items():
        command += ["--config", f"{key}={json.dumps(value)}"]
    return [*command, "-"]


def ask_codex(call, cwd, home):
    """A private CODEX_HOME holds only the sign-in: --ignore-user-config still reads ~/.codex/AGENTS.md."""
    source = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex"))
    (home / "auth.json").symlink_to(source / "auth.json")
    instructions = home / "instructions.md"
    instructions.write_text(call.system)
    done, events = run(codex_command(call, instructions), call, cwd, clean_env(CODEX_HOME=str(home)), call.message)
    said = [event["item"]["text"] for event in events
            if event.get("type") == "item.completed" and event["item"].get("type") == "agent_message"]
    end = next((event for event in events if event.get("type") == "turn.completed"), None)
    if done.returncode or not said or not end:
        fail(call, done, next((json.dumps(event) for event in events if event.get("type") in ("error", "turn.failed")), None))
    return said[-1], end.get("usage", {})


ASK = {"claudeAgent": ask_claude, "antigravity": ask_agy, "codex": ask_codex}


def ask(call):
    preflight([call.model])
    provider = PROVIDERS[call.model]
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="eval-home-") as home, tempfile.TemporaryDirectory(prefix="studio-") as empty:
        text, usage = ASK[provider](call, Path(call.cwd or empty), Path(home))
    if not text.strip():
        raise ProviderError(f"{call.model}: empty reply")
    return Reply(text.strip(), call.model, provider, round(time.monotonic() - started, 1), usage)


def ask_json(call):
    """The reply's outermost JSON value."""
    reply = ask(call)
    return parse_json(reply.text), reply


def parse_json(text):
    starts = [at for at in (text.find("{"), text.find("[")) if at >= 0]
    if not starts:
        raise ProviderError(f"no JSON in the reply: {text[:200]}")
    try:
        return json.JSONDecoder(strict=False).raw_decode(text[min(starts):])[0]
    except ValueError as error:
        raise ProviderError(f"unreadable JSON in the reply: {error}") from None


def each(work, jobs, count):
    """Yield work(job) as each finishes, at most `count` at once."""
    from concurrent.futures import as_completed
    with ThreadPoolExecutor(max_workers=count) as pool:
        for done in as_completed([pool.submit(work, job) for job in jobs]):
            yield done.result()
