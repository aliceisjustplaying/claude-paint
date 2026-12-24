import asyncio
import base64
from datetime import datetime, timezone
import io
import json
import math
from pathlib import Path
import re
import time
from uuid import uuid4

from mcp import types

from painting_chunks import WATERCOLOR_METHODS, WATERCOLOR_VERBS, count_painting_chunks
from server import LOG_PAGE, READ_PAGE, REPLY_PAGE, Easel, critic_cli, page_of, studio_path, text_pages


def pi_image(data, max_side=2000, max_bytes=4.5 * 1024 * 1024, quality=80):
    """A PNG as pi's read tool gives it to the house painter (pi-coding-agent utils/image-resize-core.js):
    within 2000x2000 and under 4.5 MiB of base64 it goes as it is; otherwise it is scaled to fit and sent as
    PNG or JPEG (quality 80, then 85, 70, 55, 40), the first under the limit, shrinking by 0.75 until one is."""
    from PIL import Image, ImageOps
    opened = Image.open(io.BytesIO(data))
    image = ImageOps.exif_transpose(opened)
    original = image.size
    if max(original) <= max_side and math.ceil(len(data) / 3) * 4 < max_bytes:
        mime = Image.MIME.get(opened.format, "image/png")
        return [types.TextContent(type="text", text=f"Read image file [{mime}]"),
                types.ImageContent(type="image", mimeType=mime, data=base64.b64encode(data).decode())]
    width, height = original
    if width > max_side:
        width, height = max_side, max(1, math.floor(height * max_side / width + 0.5))
    if height > max_side:
        width, height = max(1, math.floor(width * max_side / height + 0.5)), max_side
    while True:
        resized = image.resize((width, height), Image.LANCZOS)
        for quality_step in [None, *dict.fromkeys((quality, 85, 70, 55, 40))]:
            out = io.BytesIO()
            if quality_step is None:
                resized.save(out, "PNG")
            else:
                resized.convert("RGB").save(out, "JPEG", quality=quality_step)
            encoded = base64.b64encode(out.getvalue()).decode()
            if len(encoded) < max_bytes:
                mime = "image/png" if quality_step is None else "image/jpeg"
                note = (f"Read image file [{mime}]\n[Image: original {original[0]}x{original[1]}, displayed at {width}x{height}. "
                        f"Multiply coordinates by {original[0] / width:.2f} to map to original image.]")
                return [types.TextContent(type="text", text=note), types.ImageContent(type="image", mimeType=mime, data=encoded)]
        if (width, height) == (1, 1):
            raise ValueError("read: this image can't be made small enough to send")
        width, height = max(1, math.floor(width * 0.75)), max(1, math.floor(height * 0.75))


class ReadingEasel(Easel):
    async def call(self, name, params):
        if name != "read":
            return await super().call(name, params)
        path = studio_path(self.studio, params["path"])
        if path is not None and path.is_relative_to(self.studio / "out/easel/mcp"):
            raise ValueError("read: the recorder is private to the viewer")
        folder = path is not None and path.is_dir()
        if path is None or not (folder or path.is_file()):
            raise ValueError("read: the path must be a file or a folder in this studio")
        if not folder and path.suffix.lower() == ".png":
            if self.page_bytes:
                return pi_image(path.read_bytes())
            return [types.ImageContent(type="image", mimeType="image/png", data=base64.b64encode(path.read_bytes()).decode())]
        if folder:
            text = "\n".join(sorted(entry.name + ("/" if entry.is_dir() else "") for entry in path.iterdir())) or "empty folder"
        else:
            text = path.read_text()
        if self.page_bytes:
            shown = str(path.relative_to(self.studio))
            text = page_of(text, params.get("page"), lambda n, total: READ_PAGE.format(n=n, total=total, path=json.dumps(shown), next=n + 1), "read", self.page_bytes)
        return [types.TextContent(type="text", text=text)]


class CriticEasel(ReadingEasel):
    """Keep the visiting painter inside the Pi critic's read boundary."""
    ALLOWED_LOOK = frozenset({"crop", "mode", "light", "size", "grid", "survey", "compare"})

    async def call(self, name, params):
        if name == "look":
            if set(params) - self.ALLOWED_LOOK:
                raise ValueError("look: you can view the painting and its earlier looks, not the scratch canvas, masks, knives or the palette")
            if params.get("compare"):
                self.check_image(params["compare"])
        elif name == "read":
            if params["path"] not in ("notes/journal.md", "notes/to_critic.md"):
                self.check_image(params["path"])
        else:
            raise ValueError("Only look and read are available to the critic")
        return await super().call(name, params)

    def check_image(self, name):
        path = studio_path(self.studio, name)
        if not (path and path.is_relative_to(self.studio / "out/easel") and
                path.suffix.lower() == ".png" and path.is_file()):
            raise ValueError("Only the journal, the painter's note and easel images are available")


MAX_ASK_CRITIC_PER_SITTING = 3
JOURNAL_STAMP = re.compile(r"^- day \d+, (?:[01]\d|2[0-3]):[0-5]\d: ?")
OPEN_PASSAGES_HEADING = re.compile(r"^[#*_\s]*open passages\s*[*_]*:(.*)$", re.I)


def journal_open_passages_none(journal):
    lines = journal.splitlines()
    last = None
    for i, line in enumerate(lines):
        m = OPEN_PASSAGES_HEADING.match(JOURNAL_STAMP.sub("", line))
        if m:
            last = (i, m.group(1))
    if last is None:
        return False
    idx, rest = last
    rest_clean = re.sub(r"[*_`]", "", rest).strip().rstrip(".").strip().lower()
    if rest_clean == "none":
        return True
    if rest_clean:
        return False
    for line in lines[idx + 1:]:
        if JOURNAL_STAMP.match(line):
            break
        if not line.strip():
            continue
        return re.sub(r"[*_`]", "", line).strip().rstrip(".").strip().lower() == "none"
    return False


class SittingEasel(ReadingEasel):
    def __init__(self, studio, break_seconds=0, sitting_seconds=None):
        super().__init__(studio)
        self.watercolor = (self.studio / "bin/watercolor-studio").is_file()
        self.break_seconds = break_seconds
        self.sitting_seconds = sitting_seconds
        self.state_path = self.studio / "out/easel/sittings.json"
        self.finished_path = self.studio / "out/easel/finished.json"
        self.state = json.loads(self.state_path.read_text()) if self.state_path.exists() else {
            "sitting": 1, "started": time.time(), "painting_before": 0 if self.watercolor else self.painting_count(),
            "whole": False, "detail": False, "due": None, "complete": False,
        }
        if self.finished_path.exists() and not self.state.get("complete"):
            self.state["complete"] = True
        self.save()

    def painting_count(self):
        if self.watercolor:
            return self.state.get("marks", 0)
        path = self.studio / "paintings/lua/painting.lua"
        return count_painting_chunks(path.read_text()) if path.exists() else 0

    def save(self):
        self.state_path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self.state_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.state) + "\n")
        tmp.replace(self.state_path)

    def mark_finished(self):
        self.finished_path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self.finished_path.with_suffix(".tmp")
        tmp.write_text(json.dumps({"at": datetime.now(timezone.utc).isoformat()}) + "\n")
        tmp.replace(self.finished_path)

    def next_sitting_message(self, journal, painted):
        has_critic = bool(critic_cli(self.studio))
        verdicts = self.state.get("critic_verdicts") if has_critic else None
        if painted and verdicts and all(v == "finished" for v in verdicts):
            name = "finishing-message-council.txt" if len(verdicts) >= 2 else "finishing-message.txt"
            return Path(__file__).with_name(name).read_text().strip()
        if not has_critic and (journal_open_passages_none(journal) or not painted):
            return Path(__file__).with_name("finishing-message-self.txt").read_text().strip()
        return Path(__file__).with_name("sitting-message.txt").read_text().strip()

    async def call(self, name, params):
        if name == "finish_painting":
            if self.state["complete"]:
                return self.completion()
            if self.painting_count() > self.state["painting_before"]:
                raise ValueError("finish_painting: you painted in this sitting; call end_sitting so you can return with fresh eyes (and let any critic visit), then take a whole-canvas look in normal color and call finish_painting")
            if not self.state["whole"]:
                raise ValueError("finish_painting: take a whole-canvas look in normal color since your last marks before finishing")
            self.state["complete"] = True
            self.save()
            self.mark_finished()
            return self.completion()
        if name == "end_sitting":
            if self.state["complete"]:
                return self.completion()
            if self.state["due"] is None:
                self.state["due"] = time.time() + self.break_seconds
                self.save()
            await self.visit_critic()
            await asyncio.sleep(max(0, self.state["due"] - time.time()))
            said = await self.at(["status"]) if self.watercolor else (await super().call("paint", {"lua": "print(wait(0))"}))[0].text
            clock = re.findall(r"^day \d+, \d\d:\d\d$", said, re.MULTILINE)[-1]
            look = await super().call("look", {})
            painted = self.painting_count() > self.state["painting_before"]
            self.state.update(sitting=self.state["sitting"] + 1, started=time.time(),
                              painting_before=self.painting_count(), whole=False, detail=False, due=None, asks=0)
            self.save()
            journal = self.journal()
            message = self.next_sitting_message(journal, painted)
            if critic_cli(self.studio) and self.state.get("critic_opening"):
                message = self.state["critic_opening"] + "\n\n" + message
            text = f"{message}\n\nSitting {self.state['sitting']}\nPainting clock: {clock}\n\nYour journal (notes/journal.md):\n{journal}"
            return [types.TextContent(type="text", text=self.reply(text)), *look]
        if name == "paint" and not params.get("scratch") and (self.state["due"] is not None or self.state["complete"]):
            raise ValueError("paint: the painting is already finished" if self.state["complete"] else "paint: this sitting has ended; end_sitting starts the next one")
        if name == "ask_critic" and self.state.get("asks", 0) >= MAX_ASK_CRITIC_PER_SITTING:
            raise ValueError(
                f"ask_critic: you have already asked the critic {MAX_ASK_CRITIC_PER_SITTING} times in sitting {self.state['sitting']}; "
                "call end_sitting to step back with fresh eyes and get the end-of-sitting critic visit"
            )
        before = self.painting_count() if name == "paint" and not params.get("scratch") else None
        result = await super().call(name, params)
        if name == "ask_critic":
            self.state["asks"] = self.state.get("asks", 0) + 1
            self.save()
        if self.page_bytes and name == "ask_critic":
            result[0] = types.TextContent(type="text", text=self.reply(result[0].text))
        if before is not None and self.watercolor and count_painting_chunks("--@ chunk 1\n" + params["lua"], WATERCOLOR_VERBS, WATERCOLOR_METHODS):
            self.state["marks"] = before + 1
        if before is not None and self.painting_count() > before:
            self.state.update(whole=False, detail=False)
            self.save()
        if name == "look" and not any(params.get(key) for key in ("scratch", "palette", "hold", "survey")) and params.get("mode") in (None, "", "color"):
            if any(item.type == "image" for item in result):
                self.state["detail" if params.get("crop") else "whole"] = True
                self.save()
        if self.page_bytes and name == "paint":
            result[0] = types.TextContent(type="text", text=self.reply(result[0].text))
        if self.page_bytes and name == "log":
            again = {"scratch": bool(params.get("scratch")), **({"find": params["find"]} if params.get("find") else {})}
            result[0] = types.TextContent(type="text", text=page_of(result[0].text, params.get("page"), lambda n, total: LOG_PAGE.format(n=n, total=total, next=n + 1, call=json.dumps({**again, "page": n + 1}, ensure_ascii=False)), "log", self.page_bytes))
        if name == "status":
            remaining = "untimed" if self.sitting_seconds is None else f"{max(0, self.sitting_seconds - (time.time() - self.state['started'])):.0f} of {self.sitting_seconds:.0f} seconds left"
            result.append(types.TextContent(type="text", text=f"Sitting {self.state['sitting']}, {remaining}"))
        return result

    async def visit_critic(self):
        if not critic_cli(self.studio) or self.state.get("complete"):
            return
        from critic import visit
        if self.state.get("critic_sitting") == self.state["sitting"]:
            return
        result = await visit(self.studio, "sitting")
        if result is not None:
            if not result.get("skipped"):
                self.viewer_review = result
            self.state.update(
                critic_sitting=self.state["sitting"],
                critic_opening=result["opening"],
                critic_verdicts=result.get("verdicts"),
            )
            self.save()

    def reply(self, text):
        if not self.page_bytes or len(text.encode()) <= self.page_bytes:
            return text
        path = self.studio / "out/easel/replies" / f"{uuid4().hex[:12]}.txt"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        pages = text_pages(text, self.page_bytes)
        shown = str(path.relative_to(self.studio))
        return f"{pages[0]}\n" + REPLY_PAGE.format(file=shown, total=len(pages), path=json.dumps(shown))

    def journal(self):
        path = self.studio / "notes/journal.md"
        return path.read_text() if path.exists() else ""

    def completion(self):
        return [types.TextContent(type="text", text=self.reply(f"The painting is finished. Give the painting's title (if you give it one) and a few sentences about the picture in your final reply.\n\nYour journal (notes/journal.md):\n{self.journal()}"))]
