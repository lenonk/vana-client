#!/usr/bin/env python3
"""Drives the virtual headset's controllers (scripts/vr/sim.sh: Monado's remote driver, Index-type controllers),
for testing VR input without hardware. Connects to the driver's socket (port 4242), keeps the head as the driver has
it, and sends both controllers 50 times a second while the steps run:

    scripts/vr/controllers.py right.a=1 wait:0.2 right.a=0 left.stick=0,-1 wait:1 left.stick=0,0

Steps: HAND.FIELD=VALUE (hand left / right; fields a, b, trigger, squeeze, click, system: 0 / 1 or a value; stick:
X,Y; aim: yaw,pitch in degrees, where the controller points; pos: X,Y,Z metres from the head's centre),
head=X,Y,Z (the head moved that far from where it started, metres; the hands stay put), wait:SECONDS.
Both controllers are on, held at chest height in front, pointing ahead.
"""

import math
import socket
import struct
import sys
import threading
import time

PORT = 4242
HEAD = "<Q" + ("4f7fI" * 2) + "7f?3x"
HAND = "<7f3f3f5f f f f 2f f 2f 13?3x".replace(" ", "")
SIZE_HEAD = struct.calcsize(HEAD)
SIZE_HAND = struct.calcsize(HAND)
SIZE = SIZE_HEAD + 2 * SIZE_HAND
assert SIZE == 376, SIZE


def quat(yaw, pitch):
    """A rotation turning -Z by yaw (left positive) then pitch (up positive), as x, y, z, w."""
    cy, sy = math.cos(yaw / 2), math.sin(yaw / 2)
    cp, sp = math.cos(pitch / 2), math.sin(pitch / 2)
    return (cy * sp, sy * cp, -sy * sp, cy * cp)


class Hand:
    def __init__(self, head, x):
        self.head = head
        self.pos = (head[0] + x, head[1] - 0.35, head[2] - 0.35)
        self.aim = (0.0, 0.0)
        self.v = dict(a=0, b=0, trigger=0.0, squeeze=0.0, click=0, system=0)
        self.stick = (0.0, 0.0)

    def pack(self):
        q = quat(math.radians(self.aim[0]), math.radians(self.aim[1]))
        t = float(self.v["trigger"])
        return struct.pack(
            HAND,
            *q, *self.pos,
            0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0,
            t, float(self.v["squeeze"]), 0.0,
            *self.stick,
            0.0, 0.0, 0.0,
            False, True,
            bool(self.v["system"]), False,
            bool(self.v["a"]), False,
            bool(self.v["b"]), False,
            t > 0.9, t > 0.0,
            bool(self.v["click"]), self.stick != (0.0, 0.0),
            False,
        )


def read_exact(s, n):
    b = b""
    while len(b) < n:
        c = s.recv(n - len(b))
        if not c:
            raise SystemExit("the driver closed the connection")
        b += c
    return b


def main(steps):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=10)
    read_exact(s, SIZE)  # reset
    head = read_exact(s, SIZE)[:SIZE_HEAD]  # latest
    fields = list(struct.unpack(HEAD, head))
    # The head's centre (its pose's position) is where the hands are held from.
    centre = tuple(fields[29:32])
    hands = {"left": Hand(centre, -0.2), "right": Hand(centre, 0.2)}
    lock = threading.Lock()
    done = threading.Event()

    def send():
        while not done.is_set():
            with lock:
                s.sendall(head + hands["left"].pack() + hands["right"].pack())
            time.sleep(0.02)

    t = threading.Thread(target=send)
    t.start()
    try:
        for step in steps:
            if step.startswith("wait:"):
                time.sleep(float(step[5:]))
                continue
            key, value = step.split("=", 1)
            if key == "head":
                with lock:
                    fields[29:32] = [c + float(v) for c, v in zip(centre, value.split(","))]
                    head = struct.pack(HEAD, *fields)
                print(f"{time.strftime('%H:%M:%S')} {step}", flush=True)
                continue
            hand, field = key.split(".")
            with lock:
                h = hands[hand]
                if field == "stick":
                    h.stick = tuple(float(v) for v in value.split(","))
                elif field == "aim":
                    h.aim = tuple(float(v) for v in value.split(","))
                elif field == "pos":
                    h.pos = tuple(c + float(v) for c, v in zip(h.head, value.split(",")))
                else:
                    h.v[field] = float(value)
            print(f"{time.strftime('%H:%M:%S')} {step}", flush=True)
        time.sleep(0.2)
    finally:
        done.set()
        t.join()
        s.close()


if __name__ == "__main__":
    main(sys.argv[1:])
