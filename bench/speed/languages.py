"""The languages that run.py measures: where each one is on this machine, how its programs are built, and with which options.

Nothing is installed. A language that is not there, or a program whose library is not there, is left out with the reason.
"""
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

from machine import WINDOWS, environment

HERE = Path(__file__).resolve().parent
TARGET = HERE / "target"
EXE = ".exe" if WINDOWS else ""
NAMES = {
    "tanda": "Tanda", "tanda_native": "Tanda --native", "python": "Python", "node": "Node.js", "rust": "Rust",
    "c": "C", "go": "Go", "csharp": "C#", "java": "Java", "lua": "Lua", "luajit": "LuaJIT",
}


class LeftOut(Exception):
    """The language, or one program of it, cannot be measured here. It says why."""


class DoesNotBuild(Exception):
    pass


def ask(*command, env=None) -> str:
    """The output of a short command. Empty when it fails."""
    try:
        done = subprocess.run([str(c) for c in command], capture_output=True, text=True, errors="replace", env=env, stdin=subprocess.DEVNULL)
    except OSError:
        return ""
    return (done.stdout.strip() or done.stderr.strip()) if done.returncode == 0 else ""


def build(command: list, folder: Path, **env):
    done = subprocess.run([str(c) for c in command], cwd=folder, env=os.environ | env, capture_output=True, text=True, errors="replace", stdin=subprocess.DEVNULL)
    if done.returncode:
        lines = [line for line in (done.stderr + done.stdout).splitlines() if line.strip()]
        raise DoesNotBuild("does not build: " + next((line for line in lines if "error" in line.lower()), lines[-1] if lines else "no message").strip()[:300])


class Language:
    folder, ending, comment = "", "", "//"
    version = options = ""

    def __init__(self, tanda: Path, work: Path):
        """Finds it, or raises LeftOut."""

    def sources(self, program: str) -> list[Path]:
        return [HERE / self.folder / (program + self.ending)]

    def build(self, program: str):
        """Makes the program ready to run. Never counted."""

    def command(self, program: str, args: list[str]) -> list[str]:
        raise NotImplementedError


class Tanda(Language):
    folder, ending = "tanda", ".tanda"
    flags: list[str] = []
    options = "tanda FILE"

    def __init__(self, tanda, work):
        self.binary = str(tanda.resolve())
        self.version = ask(self.binary, "--version").split()[-1]

    def command(self, program, args):
        return [self.binary, *self.flags, str(self.sources(program)[0]), *(["--", *args] if args else [])]


class TandaNative(Tanda):
    flags = ["--native"]
    options = "tanda --native FILE: machine code, made at every start"

    def __init__(self, tanda, work):
        super().__init__(tanda, work)
        if ask(self.binary, "--native", "-e", '"ready"') != "ready":
            raise LeftOut("this binary of Tanda has no --native, or it does not work here")


class Python(Language):
    folder, ending, comment = "python", ".py", "#"
    version = platform.python_version()
    options = "python FILE"

    def __init__(self, tanda, work):
        # The python of a virtual environment on Windows only starts the real one.
        self.binary = getattr(sys, "_base_executable", None) or sys.executable if WINDOWS else sys.executable
        if "WindowsApps" in self.binary:
            self.options += ", the Python of the Microsoft Store and not that of python.org"

    def command(self, program, args):
        return [self.binary, str(self.sources(program)[0]), *args]


class Node(Language):
    folder, ending = "node", ".mjs"
    options = "node FILE"

    def __init__(self, tanda, work):
        self.binary = ask(shutil.which("node") or "node", "-p", "process.execPath")
        if not self.binary:
            raise LeftOut("node is not installed")
        self.version = ask(self.binary, "--version").lstrip("v")

    def command(self, program, args):
        return [self.binary, str(self.sources(program)[0]), *args]


class Rust(Language):
    folder, ending = "rust/src/bin", ".rs"
    options = "cargo build --release, with lto = true and codegen-units = 1; crates serde, serde_json and csv"
    built = HERE / "rust/target/release"

    def __init__(self, tanda, work):
        self.version = ask("rustc", "--version").split()[1]

    def build(self, program):
        build(["cargo", "build", "--release", "--locked", "--quiet", "--bin", program], HERE / "rust")

    def command(self, program, args):
        return [str(self.built / (program + EXE)), *args]


class C(Language):
    folder, ending = "c", ".c"
    flags = ["-std=c11", "-O3", "-DNDEBUG"]  # those of a release of CMake

    def __init__(self, tanda, work):
        found = [name for name in (os.environ.get("CC"), "gcc", "clang", "cc") if name and shutil.which(name)]
        if not found:
            raise LeftOut("no gcc and no clang" + (" (the compiler of Visual Studio lacks the POSIX functions for folders that rename_text needs)" if WINDOWS else ""))
        self.binary = shutil.which(found[0])
        if "msvc" in ask(self.binary, "-dumpmachine"):
            raise LeftOut("this clang uses the library of Visual Studio, which lacks the POSIX functions for folders; use GCC or Clang of MinGW-w64")
        kind = "clang" if "clang" in ask(self.binary, "--version") else "gcc"
        self.version = f"{kind} {ask(self.binary, '-dumpfullversion' if kind == 'gcc' else '-dumpversion')}"
        self.json, json = None, ask("pkg-config", "--modversion", "libcjson")
        if json:
            # The programs include <cjson/cJSON.h>, and some systems give the folder cjson itself.
            self.json = [f"-I{ask('pkg-config', '--variable=includedir', 'libcjson').removesuffix('/cjson')}", *ask("pkg-config", "--libs", "libcjson").split()]
        self.options = f"{kind} {' '.join(self.flags)}; " + (f"JSON with cJSON {json}" if json else "no cJSON")

    def sources(self, program):
        """With the small headers of this folder: C has no map, so its map is part of what one has to write."""
        first = super().sources(program)
        return first + [HERE / "c" / name for name in re.findall(r'^#include "(.+)"', first[0].read_text(encoding="utf-8"), re.M)]

    def build(self, program):
        libraries = ["-lm"]
        if "json" in program:
            if not self.json:
                raise LeftOut("C has no JSON of its own, and pkg-config does not find the library cJSON (libcjson)")
            libraries += self.json
        (TARGET / "c").mkdir(parents=True, exist_ok=True)
        build([self.binary, *self.flags, f"{program}.c", "-o", self.output(program), *libraries], HERE / "c")

    def output(self, program):
        return TARGET / "c" / (program + EXE)

    def command(self, program, args):
        return [str(self.output(program)), *args]


class Go(Language):
    folder = "go"
    options = "go build"

    def __init__(self, tanda, work):
        self.binary = shutil.which("go")
        if not self.binary:
            raise LeftOut("go is not installed")
        self.version = ask(self.binary, "env", "GOVERSION").removeprefix("go").split()[0]

    def sources(self, program):
        return [HERE / "go" / program / "main.go"]  # one folder is one program

    def output(self, program):
        return TARGET / "go" / (program + EXE)

    def build(self, program):
        build([self.binary, "build", "-o", self.output(program), f"./{program}"], HERE / "go", GOTOOLCHAIN="local", GOFLAGS="")

    def command(self, program, args):
        return [str(self.output(program)), *args]


class CSharp(Language):
    folder, ending = "csharp", ".cs"

    def __init__(self, tanda, work):
        found = shutil.which("dotnet")
        sdk = ask(found, "--version") if found else ""
        if not re.match(r"\d+\.", sdk):
            raise LeftOut("the .NET SDK is not installed")
        self.major = int(sdk.split(".")[0])
        if self.major < 8:
            raise LeftOut(f"the programs need .NET 8 or newer, and this is {sdk}")
        self.binary = os.path.realpath(found)
        self.version = re.findall(rf"^Microsoft\.NETCore\.App ({self.major}\.\S+)", ask(found, "--list-runtimes"), re.M)[-1]
        self.options = f"dotnet build -c Release, SDK {sdk}; CSV with CsvHelper 33.1.0"

    def build(self, program):
        target = TARGET / "csharp" / program
        # Without the two servers of the compiler, which would stay and work beside the measurement.
        build([self.binary, "build", "speed.csproj", "-c", "Release", f"-p:Program={program}", f"-p:Net={self.major}",
               f"-p:BaseIntermediateOutputPath={(target / 'obj').as_posix()}/", "-o", target / "out", "-nodeReuse:false", "-p:UseSharedCompilation=false", "-v:q"],
              HERE / "csharp", DOTNET_CLI_TELEMETRY_OPTOUT="1", DOTNET_NOLOGO="1", DOTNET_CLI_UI_LANGUAGE="en")

    def command(self, program, args):
        return [self.binary, str(TARGET / "csharp" / program / "out" / f"{program}.dll"), *args]


class Java(Language):
    folder, ending = "java", ".java"
    # What Maven or Gradle would fetch from the same place. Java itself has no tool for that.
    jackson = [
        ("core/jackson-annotations/2.21/jackson-annotations-2.21.jar", "53ca085f4a150f703f49e1aabd935bd03b43e1ea3d55d135438292af22cef56b"),
        ("core/jackson-core/2.21.10/jackson-core-2.21.10.jar", "2b6b26c0191ec1f6c65229cbaadc14714066f1602b619420d9d619e42ffb68b7"),
        ("core/jackson-databind/2.21.10/jackson-databind-2.21.10.jar", "5cbec414f9ca96c0426fb34ec1620bb5e22e7a1e8c4270105625aaa1da0fa635"),
        ("dataformat/jackson-dataformat-csv/2.21.10/jackson-dataformat-csv-2.21.10.jar", "eb399540b714d6d6569122e565374db74a80957f04b947dae6068b89c6b4d19f"),
    ]
    central = "https://repo1.maven.org/maven2/com/fasterxml/jackson/"

    def __init__(self, tanda, work):
        home = os.environ.get("JAVA_HOME")
        first = Path(home) / "bin" / f"java{EXE}" if home else shutil.which("java")
        # What is on the PATH can be a launcher that starts the real one, so Java says where it is.
        settings = ask(first, "-XshowSettings:properties", "-version") if first else ""
        found = dict(re.findall(r"^\s*(java\.home|java\.version|java\.vm\.name) = (.+)$", settings, re.M))
        if not found:
            raise LeftOut("java is not installed")
        self.home, self.version = Path(found["java.home"]), found["java.version"].strip()
        if not (self.home / "bin" / f"javac{EXE}").is_file():
            raise LeftOut("this Java has no javac; the programs need a JDK")
        if int(self.version.split(".")[0]) < 17:
            raise LeftOut(f"the programs need Java 17 or newer, and this is {self.version}")
        self.options = f"javac, java without options, {found['java.vm.name'].strip()}; JSON and CSV with Jackson 2.21.10"

    def main(self, program):
        return "".join(part.capitalize() for part in program.split("_"))

    def sources(self, program):
        return [HERE / "java" / f"{self.main(program)}.java"]

    def jars(self, program) -> list[Path]:
        return [TARGET / "java/lib" / name.split("/")[-1] for name, _ in self.jackson] if program.startswith(("json", "csv")) else []

    def build(self, program):
        for (name, sha256), path in zip(self.jackson, self.jars(program)):
            if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == sha256:
                continue
            try:
                with urllib.request.urlopen(self.central + name, timeout=60) as answer:
                    content = answer.read()
            except OSError as error:
                raise LeftOut(f"Java has no JSON and no CSV of its own, and the library Jackson cannot be fetched: {error}") from None
            if hashlib.sha256(content).hexdigest() != sha256:
                raise DoesNotBuild(f"{path.name} from Maven Central is not the file that was expected")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        build([self.home / "bin" / f"javac{EXE}", "-encoding", "UTF-8", "-d", TARGET / "java" / program, *self.path(program), self.sources(program)[0]], HERE / "java")

    def path(self, program, *more) -> list[str]:
        entries = [*map(str, more), *map(str, self.jars(program))]
        return ["-cp", os.pathsep.join(entries)] if entries else []

    def command(self, program, args):
        return [str(self.home / "bin" / f"java{EXE}"), *self.path(program, TARGET / "java" / program), self.main(program), *args]


class Lua(Language):
    folder, ending, comment = "lua", ".lua", "--"
    binaries = ["lua5.5", "lua55", "lua5.4", "lua54", "lua5.3", "lua53", "lua"]
    modules = {"json_csv_join": ("cjson", "Lua has no JSON of its own, and the module lua-cjson is not there"),
               "rename_text": ("lfs", "Lua cannot list a folder by itself, and the module LuaFileSystem is not there")}

    def __init__(self, tanda, work):
        self.binary = next(filter(None, map(shutil.which, self.binaries)), None)
        if not self.binary:
            raise LeftOut(f"{self.binaries[-1]} is not installed")
        self.version = re.sub(r"^Lua(JIT)? (\S+).*", r"\2", ask(self.binary, "-v").split("\n")[0])
        self.env = environment(work)
        self.check()
        self.options = f"{Path(self.binary).stem} FILE; JSON with lua-cjson, folders with LuaFileSystem"

    def check(self):
        if tuple(map(int, self.version.split(".")[:2])) < (5, 3):
            raise LeftOut(f"this is Lua {self.version}; whole numbers of 64 bits came with 5.3")

    def build(self, program):
        if program == "json_rewrite":
            raise LeftOut("a table of Lua does not keep the order of its keys, so the file that it writes cannot be the same")
        module, reason = self.modules.get(program, (None, None))
        if module and ask(self.binary, "-e", f"require('{module}') print('there')", env=self.env) != "there":
            raise LeftOut(reason)

    def command(self, program, args):
        return [self.binary, str(self.sources(program)[0]), *args]


class LuaJit(Lua):
    """The same programs. Its numbers are all floats of 64 bits, which are exact for every whole number here."""
    binaries = ["luajit"]

    def check(self):
        pass


# The first one gives the expected output, so Python comes first.
LANGUAGES = {
    "python": Python, "tanda": Tanda, "tanda_native": TandaNative, "node": Node, "rust": Rust,
    "c": C, "go": Go, "csharp": CSharp, "java": Java, "lua": Lua, "luajit": LuaJit,
}
