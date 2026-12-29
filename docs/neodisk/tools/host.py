#!/usr/bin/env python3
"""Does the system slow down what is started from here? Run it the same way as
a measurement. Prints how long a 28 ms sleep and a fixed piece of work take, as
started and after this thread asks for the class every app's main thread has
(user-interactive, 0x21). 0x9 is background: slow cores, lazy timers.
"""
import ctypes
import json
import os
import statistics
import time

libc = ctypes.CDLL(None, use_errno=True)


def timed(f, n):
    t = []
    for _ in range(n):
        a = time.perf_counter()
        f()
        t.append((time.perf_counter() - a) * 1000)
    return {"p50": round(statistics.median(t), 2), "max": round(max(t), 2)}


def work():
    x = 0
    for i in range(200_000):
        x += i * i


def now():
    return {"qos_class": hex(libc.qos_class_self()), "sleep_28ms": timed(lambda: time.sleep(0.028), 40), "work_ms": timed(work, 20)}


print(json.dumps({"as_started": now(), "load": os.getloadavg()}))
r = libc.pthread_set_qos_class_self_np(0x21, 0)
print(json.dumps({"asked": r, "user_interactive": now()}))
