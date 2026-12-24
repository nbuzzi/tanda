"""Cycles per turn of int_loop for several builds of Tanda, on Windows:
    python bench/tries/cycles.py ROUNDS NAME=PATH/tanda.exe NAME=PATH/tanda.exe ...
The builds run in turns, in each round in the other order. int_loop divides by numbers that are written in the program, int_var
by the same numbers in variables. Counted are the cycles of the whole process, start included (QueryProcessCycleTime)."""
import ctypes, os, statistics, subprocess, sys, winreg

here = os.path.dirname(os.path.abspath(__file__))
kernel = ctypes.windll.kernel32
kernel.QueryProcessCycleTime.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint64)]


def load():
    idle, system, user = (ctypes.c_uint64() for _ in range(3))
    kernel.GetSystemTimes(ctypes.byref(idle), ctypes.byref(system), ctypes.byref(user))
    return idle.value, system.value + user.value


def main():
    rounds, builds = int(sys.argv[1]), [arg.split("=", 1) for arg in sys.argv[2:]]
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
        print(winreg.QueryValueEx(key, "ProcessorNameString")[0].strip())
    found, said, before = {}, {}, load()
    for turn in range(rounds):
        for program in ("int_loop", "int_var"):
            for name, path in builds if turn % 2 else builds[::-1]:
                file = os.path.join(here, program + ".tanda")
                process = subprocess.Popen([path, "run", file], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                text, cycles = process.communicate()[0], ctypes.c_uint64()
                assert process.returncode == 0, text
                assert kernel.QueryProcessCycleTime(int(process._handle), ctypes.byref(cycles))
                assert said.setdefault(program, text) == text, (name, program, text)
                found.setdefault((program, name), []).append(cycles.value / 5e6)
    after = load()
    print("machine busy: %.0f%%" % (100 - 100 * (after[0] - before[0]) / (after[1] - before[1])))
    for (program, name), runs in sorted(found.items()):
        print(f"{program:9} {name:8} least {min(runs):6.1f}  median {statistics.median(runs):6.1f}  most {max(runs):6.1f}  ({len(runs)} runs)")


if len(sys.argv) < 3:
    sys.exit(__doc__)
main()
