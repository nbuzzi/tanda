"""Starts a program on a desktop of its own that nobody sees, so that a test takes neither the screen nor the keyboard of the person. Windows only.

usage: desk.py PROGRAM ARGUMENT...
Commands on standard input, one JSON list per line: ["again", ARGUMENT...] starts it once more, ["close"] closes the window as its button does,
["folder", PATH] answers the dialog for folders, ["windows"] names the visible windows. Each gives one line of JSON.
The end of the input ends the program by force. The last line is {"exit": CODE}.
"""
import ctypes
import json
import os
import subprocess
import sys
import threading
import time
from ctypes import wintypes as w

user = ctypes.WinDLL("user32", use_last_error=True)
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
NAME = f"tanda-test-{os.getpid()}"
user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPVOID, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID]
user.SetThreadDesktop.argtypes = [w.HANDLE]
FOUND = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumDesktopWindows.argtypes = [w.HANDLE, FOUND, w.LPARAM]
user.EnumChildWindows.argtypes = [w.HWND, FOUND, w.LPARAM]
user.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPVOID]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.GetDlgItem.argtypes = [w.HWND, ctypes.c_int]
user.GetDlgItem.restype = w.HWND


class Startup(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("r1", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR)] + [
        (n, w.DWORD) for n in ("x", "y", "xs", "ys", "xc", "yc", "fill", "flags")
    ] + [("show", w.WORD), ("r2", w.WORD), ("r3", w.LPVOID), ("i", w.HANDLE), ("o", w.HANDLE), ("e", w.HANDLE)]


class Process(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


def start(command: list[str]) -> Process:
    startup, process = Startup(desktop=NAME), Process()
    startup.cb = ctypes.sizeof(startup)
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
    if not kernel.CreateProcessW(None, line, None, None, False, 0, None, None, ctypes.byref(startup), ctypes.byref(process)):
        raise ctypes.WinError(ctypes.get_last_error())
    return process


def text_of(hwnd: int, call) -> str:
    buffer = ctypes.create_unicode_buffer(500)
    call(hwnd, buffer, 500)
    return buffer.value


def windows() -> list[dict]:
    found = []

    def one(hwnd, _):
        if user.IsWindowVisible(hwnd):
            box = w.RECT()
            user.GetWindowRect(hwnd, ctypes.byref(box))
            found.append({"hwnd": hwnd, "class": text_of(hwnd, user.GetClassNameW), "title": text_of(hwnd, user.GetWindowTextW), "box": [box.left, box.top, box.right, box.bottom]})
        return True

    user.EnumDesktopWindows(desktop, FOUND(one), 0)
    return found


def answer_folder(path: str) -> bool:
    end = time.time() + 15
    while time.time() < end:
        for window in windows():
            if window["class"] != "#32770":
                continue
            edits = []

            def one(hwnd, _):
                if text_of(hwnd, user.GetClassNameW) == "Edit" and user.IsWindowVisible(hwnd):
                    edits.append(hwnd)
                return True

            user.EnumChildWindows(window["hwnd"], FOUND(one), 0)
            ok = user.GetDlgItem(window["hwnd"], 1)
            if edits and ok:
                time.sleep(0.5)
                user.SendMessageW(edits[-1], 0x000C, 0, ctypes.c_wchar_p(path))  # WM_SETTEXT
                user.PostMessageW(ok, 0x00F5, 0, 0)  # BM_CLICK
                return True
        time.sleep(0.1)
    return False


desktop = user.CreateDesktopW(NAME, None, None, 0, 0x10000000, None)  # GENERIC_ALL
if not desktop or not user.SetThreadDesktop(desktop):
    raise ctypes.WinError(ctypes.get_last_error())
process = start(sys.argv[1:])
output = threading.Lock()


def say(value) -> None:
    with output:
        print(json.dumps(value), flush=True)


def wait() -> None:
    kernel.WaitForSingleObject(process.process, 0xFFFFFFFF)
    code = w.DWORD()
    kernel.GetExitCodeProcess(process.process, ctypes.byref(code))
    say({"exit": code.value})
    os._exit(0)


say({"pid": process.pid})
threading.Thread(target=wait, daemon=True).start()
for line in sys.stdin:
    what, *rest = json.loads(line)
    if what == "again":
        second = start([sys.argv[1], *rest])
        kernel.WaitForSingleObject(second.process, 15000)
        code = w.DWORD()
        kernel.GetExitCodeProcess(second.process, ctypes.byref(code))
        say({"again": code.value})
    elif what == "close":
        ours = [x for x in windows() if x["title"] == "Tanda" or x["title"].endswith(" - Tanda")]
        say({"closed": [bool(user.PostMessageW(x["hwnd"], 0x0010, 0, 0)) for x in ours]})  # WM_CLOSE
    elif what == "folder":
        say({"answered": answer_folder(rest[0])})
    elif what == "windows":
        say({"windows": windows()})
kernel.TerminateProcess(process.process, 1)
time.sleep(1)
