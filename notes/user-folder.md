# Next after the review of tanda build: a folder for the settings of the user

Agreed with the Ailang session on 2026-12-24; the builder is this session. Branch: on top of build-program, which must first be reviewed, renamed from decision 012 to 013.
Need: an app in Program Files cannot write beside itself, and the folder of the user is not known when it is built. Asked by Caudal Studio (its answer on where it keeps settings is still to come).

- One folder for each app and user: %APPDATA%\NAME on Windows, $XDG_CONFIG_HOME/NAME when set, otherwise ~/.config/NAME.
- Allowed with one option of tanda build. A builtin gives the path.
- NAME is fixed at build time and never by the program. Checked: no separators, no "..", no reserved names of Windows, no dot or space at the end.
- A normal `tanda file.tanda` can use the same builtin before a build: an option with the name, or a folder inside of .tanda.
- One rule for all files: a failed run takes changes back, save() keeps them, undo as in the project.
- Also: where do .tanda/undo and temporary files of an app with --own-folder go when its own folder cannot be written?

## Answer of Caudal Studio, 2026-12-24
It keeps no settings yet and would use %APPDATA%\NAME. It wants, in order: "./x.dll" beside the .exe wherever it is started from; permissions fixed; no console but an error that is seen; no limit of time; the folder of the .exe and the one of the user. The first four are in b9a026e (--own-folder, --allow-*, --no-console, --seconds 0).
Found through it: it gets the path of a JSON as an argument. With --own-folder a relative argument means another folder than the one the user was in, and a file that is dropped on the .exe or opened by a double click lies outside of the project, so reading is refused. Wanted: an option at build time that lets the program READ the files that the user names as arguments, and nothing beside them; relative ones begin where the user was.
Try the real case when tanda build is reviewed: ask Caudal Studio to build itself.

## From decision 015 (library-end b6af992), to do in tanda build
- Libraries ALWAYS begin at the folder of the app, also without --own-folder (today: at the project folder). A test: an engine.dll in the current folder is not loaded.
- tanda build refuses absolute library paths and "..". It adds the ending of the target (.dll, .so) when section 2 of 015 is in main, keeps whole names and shows them.
- The error window of --no-console opens only after libraries are closed and files are taken back.
