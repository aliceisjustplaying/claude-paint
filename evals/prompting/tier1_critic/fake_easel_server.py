#!/usr/bin/env -S uv run --quiet --no-project --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["mcp==1.30.0", "Pillow==12.3.0"]
# ///
"""The critic's easel MCP server over a frozen snapshot, with no easel process.

This runs the real harness/easel_mcp/server.py in its --critic-only mode, so tool names, wording,
read limits, paging and image budgets are the ones a critic meets in the studio. Only the pixels
come from elsewhere: frozen_look.py draws them from painting.png.

    fake_easel_server.py --studio <folder> [--harness <harness folder>] [--calls <log.jsonl>] [--brief]

The studio folder holds painting.png, optionally relief.png and gallery.png, and notes/journal.md,
notes/to_critic.md and BRIEF.md as the arm needs them. A studio critic can't read BRIEF.md;
--brief serves it anyway.
"""
import argparse
import asyncio
import json
from pathlib import Path
import sys
import time

from frozen_look import Frozen

HARNESS = Path(__file__).resolve().parents[3] / "harness"


def frozen_easel(CriticEasel, calls, brief):
    class FrozenEasel(CriticEasel):
        def __init__(self, studio):
            super().__init__(studio)
            self.frozen = Frozen(self.studio)

        async def at(self, args, text=None):
            return self.frozen.look(args[1:])

        def check_image(self, name):
            if not (brief and name == "BRIEF.md"):
                super().check_image(name)

        async def call(self, name, params):
            started, error = time.time(), None
            try:
                return await super().call(name, params)
            except Exception as caught:
                error = str(caught)
                raise
            finally:
                if calls:
                    with calls.open("a") as log:
                        log.write(json.dumps({"tool": name, "args": params, "started": started,
                                              "ended": time.time(), "error": error}) + "\n")
    return FrozenEasel


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--harness", type=Path, default=HARNESS)
    parser.add_argument("--calls", type=Path, help="append every tool call here, outside the studio")
    parser.add_argument("--brief", action="store_true")
    args = parser.parse_args()
    if not (args.studio / "painting.png").is_file():
        parser.error(f"{args.studio} has no painting.png")
    sys.path.insert(0, str(args.harness / "easel_mcp"))
    import server
    import sittings
    sittings.CriticEasel = frozen_easel(sittings.CriticEasel, args.calls, args.brief)
    sys.argv = ["server.py", "--studio", str(args.studio), "--critic-only", "--agy"]
    asyncio.run(server.main())


if __name__ == "__main__":
    main()
