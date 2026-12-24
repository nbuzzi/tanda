"""What run.py asks the system: how busy the machine is, what machine it is, and what a program may see of it. Linux and Windows."""
import ctypes
import os
import platform
import re
import shutil
import sys
import time
from pathlib import Path

WINDOWS = os.name == "nt"
TICKS = 10_000_000 if WINDOWS else None  # the units of `processor_time` in one second; on Linux the system says it


def supported() -> bool:
    return sys.maxsize > 2**32 and (sys.platform.startswith("linux") or (WINDOWS and platform.machine() == "AMD64"))


def processor_time() -> tuple[int, int]:
    """Busy and all time of all processors since the start of the system. Time taken by other virtual machines counts as busy."""
    if WINDOWS:
        idle, kernel, user = (ctypes.c_uint64() for _ in range(3))
        if not ctypes.windll.kernel32.GetSystemTimes(ctypes.byref(idle), ctypes.byref(kernel), ctypes.byref(user)):
            raise ctypes.WinError()
        return kernel.value + user.value - idle.value, kernel.value + user.value  # Windows counts the idle time as time of the kernel, too.
    parts = [int(n) for n in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    return sum(parts) - parts[3] - parts[4], sum(parts)


def own_time() -> float:
    """Seconds of processor time of this program and, on Linux, of all that it has started and waited for."""
    return sum(os.times()[:4])


class Load:
    """How much of all processors other programs use, from here to `others`."""

    def __init__(self):
        self.before, self.own, self.children = processor_time(), own_time(), 0.0

    def ran(self, milliseconds: float):
        """Windows does not add up the time of programs that ended, so each run says what it used."""
        if WINDOWS:
            self.children += milliseconds / 1000

    def others(self) -> float:
        busy, total = (now - then for now, then in zip(processor_time(), self.before))
        own = (own_time() - self.own + self.children) * (TICKS or os.sysconf("SC_CLK_TCK"))
        return round(max(0.0, busy - own) / max(1, total), 3)


def load_average():
    """Windows has none."""
    return None if WINDOWS else round(os.getloadavg()[0], 1)


def system() -> dict:
    """What the numbers depend on. No name and no address of the machine."""
    if WINDOWS:
        return windows()
    info = Path("/proc/cpuinfo").read_text()
    model = re.search(r"^model name\s*:\s*(.+)$", info, re.M)
    memory = int(re.search(r"^MemTotal:\s*(\d+)", Path("/proc/meminfo").read_text(), re.M)[1])
    release = re.search(r'^PRETTY_NAME="?([^"\n]+)', Path("/etc/os-release").read_text(), re.M)
    return {
        "processor": model[1] if model else platform.machine(),
        "cores": os.cpu_count(),
        "memory_gb": round(memory / 2**20, 1),
        "os": release[1] if release else "Linux",
        "kernel": platform.release(),
        "virtual_machine": bool(re.search(r"^flags\s*:.*\bhypervisor\b", info, re.M)),
    }


def windows() -> dict:
    import winreg

    def value(path, name) -> str:
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as key:
                return str(winreg.QueryValueEx(key, name)[0]).strip()
        except OSError:
            return ""

    class Memory(ctypes.Structure):
        _fields_ = [("size", ctypes.c_uint32), ("used", ctypes.c_uint32), ("total", ctypes.c_uint64), ("rest", ctypes.c_uint64 * 6)]

    memory = Memory(size=ctypes.sizeof(Memory))
    ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
    build = sys.getwindowsversion().build
    # Windows itself runs on a hypervisor when some of its protections are on, so the processor cannot tell. The maker of the machine does.
    maker = " ".join(value(r"HARDWARE\DESCRIPTION\System\BIOS", name) for name in ("SystemManufacturer", "SystemProductName"))
    return {
        "processor": value(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString") or platform.machine(),
        "cores": os.cpu_count(),
        "memory_gb": round(memory.total / 2**30, 1),
        "os": "Windows 11" if build >= 22000 else "Windows 10",  # Windows 11 still calls itself 10 in other places.
        "kernel": f"10.0.{build}",
        "virtual_machine": bool(re.search(r"virtual|vmware|qemu|kvm|xen|bochs|parallels|amazon ec2|google", maker, re.I)),
    }


def environment(home: Path) -> dict[str, str]:
    """What a measured program sees: the same on every machine, and nothing of the person who measures. LUA_... say where modules are."""
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "LANG": "C.UTF-8"}
    names = ["LUA_PATH", "LUA_CPATH", "LD_LIBRARY_PATH"]
    if WINDOWS:
        names += ["SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT", "PROGRAMFILES", "PROGRAMDATA", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"]
        env |= dict.fromkeys(["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP"], str(home))
    return env | {name: os.environ[name] for name in names if name in os.environ}


def remove(folder: Path):
    """On Windows another program, such as the virus scanner, can hold a file for a moment."""
    for wait in (0.05, 0.2, 1, 3):
        if not folder.exists():
            return
        try:
            shutil.rmtree(folder)
            return
        except OSError:
            time.sleep(wait)
    shutil.rmtree(folder, ignore_errors=True)
