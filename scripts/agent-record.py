#!/usr/bin/env python3
"""Record a local, private game at 30 ticks/s via render.picture and audio.pcm."""

import argparse
import array
import itertools
import json
import mmap
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import wave
from contextlib import ExitStack, contextmanager


class Agent:
    def __init__(self, stack, path):
        self.sock = stack.enter_context(socket.socket(socket.AF_UNIX))
        self.sock.settimeout(120)
        self.sock.connect(str(path))
        self.reader = stack.enter_context(self.sock.makefile("rb"))
        self.seq = 0

    def read(self):
        line = self.reader.readline()
        if not line:
            raise EOFError("Game disconnected")
        response = json.loads(line)
        if "error" in response:
            raise RuntimeError(response["error"])
        return response

    def call(self, method, **params):
        self.seq += 1
        request = dict(jsonrpc="2.0", id=self.seq, method=method, params=params)
        self.sock.sendall((json.dumps(request) + "\n").encode())
        while True:
            response = self.read()
            if response.get("id") == self.seq:
                return response["result"]


def pictures(stack, agent):
    """Use the maximum ring width so common native sizes need no CPU rescale."""
    reply = agent.call("render.picture.open", width=2560, fps=60, transport="ring")
    file = stack.enter_context(open(reply["path"], "r+b"))
    data = stack.enter_context(mmap.mmap(file.fileno(), 0))
    if data[:8] != b"H2PICT\0\1":
        raise ValueError("Unexpected picture ring version")
    capacity, = struct.unpack_from("<Q", data, 32)
    seen = 0
    while True:
        if agent.read().get("params", {}).get("kind") != "picture":
            continue
        newest, = struct.unpack_from("<Q", data, 40)
        if newest <= seen:
            continue
        slot = newest % 3
        header = 64 + 48 * slot
        seq, n, tick, present, _, w, h = struct.unpack_from("<QQQQQII", data, header)
        if n != newest or seq % 2 or not (0 < w*h*4 <= capacity):
            continue
        start = 256 + slot * capacity
        pixels = data[start:start + w*h*4]
        if struct.unpack_from("<Q", data, header)[0] != seq:
            continue
        seen = newest
        struct.pack_into("<Q", data, 48, newest)
        yield tick, present, (w, h), pixels


def pcm(call, cursor, wav):
    while True:
        block = call("audio.pcm", **{"from": cursor})
        if (block["from"], block["channels"], block["rate"]) != (cursor, 2, 48000):
            raise ValueError("Expected contiguous 48 kHz stereo")
        samples = array.array("h", block["samples"])
        if not cursor <= block["next"] <= block["end"] or (
            block["next"] == cursor and cursor != block["end"]
        ):
            raise ValueError("Invalid audio cursor")
        if len(samples) != 2 * (block["next"] - cursor):
            raise ValueError("Incomplete PCM block")
        if sys.byteorder != "little":
            samples.byteswap()
        wav.writeframesraw(samples.tobytes())
        cursor = block["next"]
        if cursor == block["end"]:
            return cursor


@contextmanager
def encoder(path, size, codec):
    w, h = size
    settings = (["-c:v", "h264_videotoolbox", "-b:v", "22M", "-realtime", "1"]
                if codec == "apple" else ["-c:v", "libx264", "-crf", "17", "-preset", "veryfast"])
    cmd = ["ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgba",
           "-video_size", f"{w}x{h}", "-framerate", "30", "-i", "pipe:0",
           "-vf", "crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,scale=out_color_matrix=bt709:in_range=full:out_range=tv,format=yuv420p",
           "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
           *settings, str(path)]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as proc:
        try:
            yield proc.stdin
        finally:
            proc.stdin.close()
            if proc.wait():
                raise RuntimeError("ffmpeg failed to encode the picture feed")


def record(call, path, out, ticks, codec, steps=None, observe=None):
    """Caller owns the pause. Keep pixels out of the simulation RPC stream."""
    with tempfile.TemporaryDirectory() as temp, ExitStack() as stack:
        video, sound = Path(temp)/"frames.mp4", Path(temp)/"mix.wav"
        picture = Agent(stack, path)
        feed = pictures(stack, picture)
        initial = next(feed)
        size = initial[2]
        at = call("session.status")["at"]
        start = at["tick"]
        if steps:
            call("input.pad", player=0, steps=steps)
        cursor = origin = call("audio.pcm")["next"]
        stamps, errors = [], []
        done = threading.Event()
        written = threading.Condition()
        then = time.monotonic()
        with encoder(video, size, codec) as pipe, wave.open(str(sound), "wb") as wav:
            wav.setparams((2, 2, 48000, 0, "NONE", ""))
            def consume():
                try:
                    for tick, present, current, pixels in itertools.chain((initial,), feed):
                        if current != size:
                            raise RuntimeError("Game resized during recording")
                        if tick < start:
                            continue
                        # The capture worker can read the tick on either
                        # side of present. A one-frame discrepancy is normal.
                        i = tick - start
                        j = present - at["present"]
                        if abs(i - j) <= 1:
                            i = j
                        frame = min(i, ticks - 1)
                        if stamps and frame <= stamps[-1][0]:
                            continue
                        previous = stamps[-1][0] if stamps else -1
                        for _ in range(frame - previous - 1):
                            pipe.write(last if stamps else pixels)
                        pipe.write(pixels)
                        last = pixels
                        with written:
                            stamps.append((frame, present))
                            written.notify_all()
                        if frame == ticks - 1:
                            break
                except Exception as e:
                    errors.append(e)
                finally:
                    with written:
                        done.set()
                        written.notify_all()

            worker = threading.Thread(target=consume, daemon=True)
            worker.start()
            try:
                for i in range(0, ticks, 12):
                    if errors:
                        raise errors[0]
                    n = min(12, ticks-i)
                    # Let the picture worker deliver each present before
                    # advancing. A slow encoder must not skip the impact.
                    for tick in range(i, i+n):
                        call("session.step", ticks=1)
                        with written:
                            written.wait_for(
                                lambda: done.is_set() or (stamps and stamps[-1][0] >= tick+1),
                                timeout=0.35,
                            )
                        if errors:
                            raise errors[0]
                    cursor = pcm(call, cursor, wav)
                    if observe:
                        observe(i+n, call)
                    if (i+n) % 120 == 0:
                        call("session.pause", max_ms=600000)
                if not done.wait(10):
                    raise TimeoutError("Last game picture did not arrive")
                if errors:
                    raise errors[0]
            finally:
                if worker.is_alive():
                    # Closing the picture socket wakes the event reader.
                    picture.sock.shutdown(socket.SHUT_RDWR)
                worker.join(5)
        if abs(cursor - origin - ticks * 1600) > 1600:
            raise RuntimeError("Audio drifted by over a tick. Use logical audio time.")
        subprocess.run(["ffmpeg", "-v", "error", "-n", "-i", str(video), "-i", str(sound),
                        "-c:v", "copy", "-c:a", "aac", "-b:a", "224k",
                        "-movflags", "+faststart", str(out)], check=True)
        return dict(start=start, ticks=ticks, unique=len(stamps), held=ticks-len(stamps),
                    audio_frames=cursor-origin, size=size, seconds=time.monotonic()-then, frames=stamps)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("socket", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--ticks", type=int, default=300)
    parser.add_argument("--encoder", choices=["apple", "x264"], default="apple" if sys.platform == "darwin" else "x264")
    args = parser.parse_args()
    if args.ticks < 1 or args.output.exists():
        parser.error("Choose a positive tick count and a new output file")
    with ExitStack() as stack:
        call = Agent(stack, args.socket).call
        call("session.claim")
        stack.callback(call, "session.release")
        if call("session.status")["at"]["paused"]:
            parser.error("Resume the game before starting a recording")
        call("session.pause", max_ms=600000)
        stack.callback(call, "session.resume")
        result = record(call, args.socket, args.output, args.ticks, args.encoder)
        result.pop("frames")
        print(json.dumps(result))


if __name__ == "__main__":
    main()
