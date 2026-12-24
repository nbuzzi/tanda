# A desktop app, written as a first user would

A control program for streaming: scenes, sources, a mixer and settings in Tanda, and an engine in C that only makes events and counters. It exists to find what Tanda lacks for such an app. `app/` reads commands while it runs, and that works only on Linux. The engine, the guide and the measurements also run on Windows.

| | |
|---|---|
| `engine/` | The library. `engine.h` describes the messages. `sh build.sh` builds it into `app/`, and `build.bat FOLDER` on Windows |
| `app/` | The app, `main.tanda`, and one file for each concern. Every file but `main.tanda` has its tests |
| `check.py` | Builds the engine, runs the tests, and uses the app: commands, a trouble of the engine, wrong settings, a stop |
| `measure/` | `measure.py` measures the cost of calls, 60 turns a second and the memory after 100,000 turns, and says how busy the computer is |
| `guide.py` | Does what the page "An app with a native engine" of the website says, in both languages |

On Windows these need the "x64 Native Tools Command Prompt" of Visual Studio 2022.

```sh
python3 trial/check.py target/release/tanda
python3 trial/guide.py target/release/tanda
python3 trial/measure/measure.py target/release/tanda
```

Commands of the app: `start`, `stop`, `scene NAME`, `gain ID X`, `mute ID`, `unmute ID`, `address URL`, `status`, `wait SECONDS`, `quit`.
