#!/usr/bin/env python3
"""A loopback-only OBS source for selected easels. See LIVE.md."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys
import threading
import time
from urllib.parse import urlsplit


def latest(root, previous):
    """The recorder installs the JPEG before publishing its index row."""
    frames = Path(root).expanduser() / "out/easel/painting/frames"
    index = frames / "index.tsv"
    stamp = index.stat().st_mtime_ns
    if stamp == previous:
        return None
    rows = index.read_text().splitlines()
    if len(rows) < 2:
        return None
    number, seconds, painted = rows[-1].split("\t")
    jpeg = (frames / f"{int(number):06}.jpg").read_bytes()
    if not jpeg.startswith(b"\xff\xd8") or not jpeg.endswith(b"\xff\xd9"):
        return None
    return dict(frame=int(number), seconds=int(float(seconds)), painted=painted == "1",
                version=str(stamp)), jpeg


def watch(root):
    previous = None
    while True:
        try:
            update = latest(root, previous)
        except (FileNotFoundError, ValueError):
            update = None
        if update:
            previous = int(update[0]["version"])
        yield update
        time.sleep(2)


def send(root):
    for update in watch(root):
        if not update:
            print(flush=True)  # let a disconnected receiver close an idle sender
            continue
        meta, jpeg = update
        print(json.dumps([meta, len(jpeg)]), flush=True)
        sys.stdout.buffer.write(jpeg)
        sys.stdout.buffer.flush()


def remote(host, root):
    # A read-only sibling of the painting process. Never open a second easel.
    cmd = ["ssh", "-T", "-oBatchMode=yes", "-oConnectTimeout=6",
           "-oServerAliveInterval=10", "-oServerAliveCountMax=3", "--", host,
           "python3 -u - --send " + shlex.quote(root)]
    with Path(__file__).open("rb") as source, subprocess.Popen(cmd, stdin=source, stdout=subprocess.PIPE) as proc:
        try:
            for line in proc.stdout:
                if line == b"\n":
                    continue
                meta, size = json.loads(line)
                if not 0 < size <= 16 << 20:
                    raise ValueError("unexpected frame size")
                jpeg = proc.stdout.read(size)
                if len(jpeg) != size:
                    break
                yield meta, jpeg
        finally:
            proc.terminate()


class Canvas:
    def __init__(self, name, artist, root):
        self.label = dict(name=name, artist=artist)
        self.root = root
        self.current = ({}, None)
        self.connected = False

    def follow(self):
        host, _, root = self.root.rpartition(":")
        while True:
            try:
                for update in remote(host, root) if host else watch(root):
                    if update:
                        self.current = update
                        self.connected = True
            except (OSError, ValueError) as err:
                print(self.label["name"], err, file=sys.stderr)
            self.connected = False
            time.sleep(5)

    def summary(self):
        return {**self.label, **self.current[0], "connected": self.connected}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = urlsplit(self.path).path
        feeds = self.server.feeds
        match = re.fullmatch(r"/frame/([0-9]{1,3})", path)
        if path == "/":
            data = Path(__file__).with_suffix(".html").read_bytes()
            mime = "text/html; charset=utf-8"
        elif path == "/canvases":
            data = json.dumps([f.summary() for f in feeds]).encode()
            mime = "application/json"
        elif match and int(match[1]) < len(feeds):
            data = feeds[int(match[1])].current[1]
            mime = "image/jpeg"
        else:
            data = None
        if not data:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("Content-Security-Policy", "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8766)
    parser.add_argument("--send", help=argparse.SUPPRESS)
    parser.add_argument("--canvas", nargs=3, action="append", metavar=("NAME", "ARTIST", "[HOST:]STUDIO"))
    args = parser.parse_args()
    if args.send:
        try:
            send(args.send)
        except BrokenPipeError:
            pass
    else:
        if not 1 <= len(args.canvas or []) <= 9:
            parser.error("choose one through nine canvases")
        with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
            server.feeds = [Canvas(*c) for c in args.canvas]
            for feed in server.feeds:
                threading.Thread(target=feed.follow, daemon=True).start()
            print(f"http://127.0.0.1:{server.server_port}/", flush=True)
            server.serve_forever()
