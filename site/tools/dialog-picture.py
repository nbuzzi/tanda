"""Runs a program that shows a window of Windows, takes its picture and presses a button. All of it on a desktop of its own that nobody sees, so
the screen and the keyboard of the person stay free. Windows only, and nothing to install. It writes a PNG.

usage: dialog-picture.py PICTURE.png BUTTON PROGRAM ARGUMENT...     BUTTON is the number of the button: 6 is Yes, 7 is No"""
import ctypes
import os
import struct
import subprocess
import sys
import time
import zlib
from ctypes import wintypes as w

user = ctypes.WinDLL("user32", use_last_error=True)
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
gdi = ctypes.WinDLL("gdi32", use_last_error=True)
FOUND = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPVOID, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID]
user.SetThreadDesktop.argtypes = [w.HANDLE]
user.EnumDesktopWindows.argtypes = [w.HANDLE, FOUND, w.LPARAM]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.GetDC.argtypes, user.GetDC.restype = [w.HWND], w.HDC
user.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
gdi.CreateCompatibleDC.argtypes, gdi.CreateCompatibleDC.restype = [w.HDC], w.HDC
gdi.CreateCompatibleBitmap.argtypes, gdi.CreateCompatibleBitmap.restype = [w.HDC, ctypes.c_int, ctypes.c_int], w.HBITMAP
gdi.SelectObject.argtypes = [w.HDC, w.HGDIOBJ]
gdi.GetDIBits.argtypes = [w.HDC, w.HBITMAP, w.UINT, w.UINT, w.LPVOID, w.LPVOID, w.UINT]


class Startup(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("r1", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR)] + [
        (n, w.DWORD) for n in ("x", "y", "xs", "ys", "xc", "yc", "fill", "flags")
    ] + [("show", w.WORD), ("r2", w.WORD), ("r3", w.LPVOID), ("i", w.HANDLE), ("o", w.HANDLE), ("e", w.HANDLE)]


class Process(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


def picture(window: int, path: str) -> None:
    box = w.RECT()
    user.GetWindowRect(window, ctypes.byref(box))
    wide, high = box.right - box.left, box.bottom - box.top
    screen = user.GetDC(None)
    memory = gdi.CreateCompatibleDC(screen)
    bitmap = gdi.CreateCompatibleBitmap(screen, wide, high)
    gdi.SelectObject(memory, bitmap)
    if not user.PrintWindow(window, memory, 2):
        raise ctypes.WinError(ctypes.get_last_error())
    head = ctypes.create_string_buffer(struct.pack("<IiiHHIIiiII", 40, wide, -high, 1, 32, 0, 0, 0, 0, 0, 0), 64)
    data = ctypes.create_string_buffer(wide * high * 4)
    gdi.GetDIBits(memory, bitmap, 0, high, data, head, 0)
    pixel = lambda x, y: data.raw[(y * wide + x) * 4 : (y * wide + x) * 4 + 3][::-1]
    # Around a window there is an edge that nobody sees. In the picture it is black, but not beside the title.
    left, top, right, bottom = 0, 0, wide, high
    black = lambda points: all(pixel(x, y) == b"\0\0\0" for x, y in points)
    while black((left, y) for y in range(high // 2, high)):
        left += 1
    while black((right - 1, y) for y in range(high // 2, high)):
        right -= 1
    while black((x, bottom - 1) for x in range(left, right)):
        bottom -= 1
    rows = b"".join(b"\0" + b"".join(pixel(x, y) for x in range(left, right)) for y in range(top, bottom))
    wide, high = right - left, bottom - top
    part = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", wide, high, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows, 9)) + part(b"IEND", b""))


def main() -> int:
    if len(sys.argv) < 4:
        raise SystemExit(__doc__)
    target, button, command = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    name = f"tanda-picture-{os.getpid()}"
    desktop = user.CreateDesktopW(name, None, None, 0, 0x10000000, None)
    if not desktop or not user.SetThreadDesktop(desktop):
        raise ctypes.WinError(ctypes.get_last_error())
    startup, process = Startup(desktop=name, flags=1, show=0), Process()
    startup.cb = ctypes.sizeof(startup)
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
    if not kernel.CreateProcessW(None, line, None, None, False, 0, None, None, ctypes.byref(startup), ctypes.byref(process)):
        raise ctypes.WinError(ctypes.get_last_error())
    dialogs = []

    def one(window, _):
        kind = ctypes.create_unicode_buffer(20)
        user.GetClassNameW(window, kind, 20)
        if kind.value == "#32770" and user.IsWindowVisible(window):
            dialogs.append(window)
        return True

    try:
        end = time.time() + 15
        while not dialogs and time.time() < end:
            time.sleep(0.2)
            user.EnumDesktopWindows(desktop, FOUND(one), 0)
        if not dialogs:
            raise SystemExit("no window came")
        time.sleep(0.5)
        picture(dialogs[0], target)
        user.PostMessageW(dialogs[0], 0x0111, button, 0)  # WM_COMMAND, as the button sends it
        if kernel.WaitForSingleObject(w.HANDLE(process.process), 10000):
            raise SystemExit("the program did not end")
        code = w.DWORD()
        kernel.GetExitCodeProcess(w.HANDLE(process.process), ctypes.byref(code))
        return code.value
    finally:
        kernel.TerminateProcess(w.HANDLE(process.process), 1)


sys.exit(main())
