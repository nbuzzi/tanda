# 026: One file to give away

**Question.** `tanda build app.tanda -o app` makes one file that runs where `tanda` is not installed. What is in that file, what may it do, and how does it get there without looking like something that hides?

## What the command promises

- One file: `app.exe` for Windows, `app` for Linux. It needs no `tanda`, no other file of the project, and nothing beside it, except the libraries and files that the program itself asks for.
- It does what `tanda app.tanda` does: the same results, errors and exit codes.
- The program is checked when it is built. What is wrong is said as `tanda check` says it, and no file is written.
- The same input gives the same file, byte by byte. The input is the program with its files, the options, the name, the icon and the runtime. No time, path or name of a computer goes in.

**It does not promise how the program runs.** Today the file has the interpreter in it. Later the same command makes native code (Phase 3 of [native.md](../native.md)), and nobody has to write anything else. So no text for users calls it
an interpreter or a compiler, and no option speaks of it.

## The file

- It begins as a copy of a runtime, which is the file of `tanda` itself. The program, the files that it takes in with `use` and what it may do are added as readable JSON in a section with the name `.tanda`.
- **A real section and not bytes behind the end.** Windows: an entry in the table of sections, with its place in memory, and the size of the image and the checksum of the header computed again. Linux: an entry in the table of sections, which is
  not loaded. `dumpbin`, `readelf` and `objcopy` show it. After the last byte of the format there is nothing, so the file can be signed afterwards.
- **Nothing is compressed, encrypted or hidden,** and nothing is unpacked to the disk when it starts. Who looks into the file can read the program, and the documentation says so. When an antivirus program complains, that is reported to its maker
  as a false alarm. Nothing is ever done to avoid being found.
- The runtime has a mark, a section of its own with its version, and one letter that says "runtime" or "program". Building changes that letter. So `tanda` never has to look into its own file, and a built program that cannot read its part says
  that it is damaged. It never acts as `tanda`.
- Strange input is refused and not repaired: a file without a table of sections, one that is cut or has bytes behind its last section, one that is already a built program, one with resources of its own.
- A signature of the runtime is taken off, because it does not fit the new file.

We write the few structures of PE and ELF ourselves. The crates for it bring much more than two tables, and the native compiler needs its own writer anyway.

## What it may do

- Fixed when it is built, with the options that `tanda` has: `--allow-*`, `--read-only`, `--seconds`, `--steps`. The program cannot get more than was written on that command line. When its `needs` name more, nothing is built, and the message
  names the option.
- `app --tanda-needs`, as the first argument, shows it and runs nothing. Every other argument goes to `args()`, also `--help`, `--json` and `--`.
- **It limits mistakes, it is no protection.** Who has the file can change it. It protects neither against its author nor against who gives it on, and the documentation says that in these words.

## The project folder

Two kinds of programs need two answers. The default is the folder in which it is started, as for `tanda` and every other tool. With `--own-folder` it is the folder of the file, for an app that comes with libraries and pictures and is started by a
click. Relative paths in `--allow-read`, `--allow-write` and `extern` begin there. A folder that is named does not have to exist when the app starts: the program finds that out when it uses it.

## What the user of an app sees

The user has no `tanda`, no source and no options. So:

- Nothing is cut, because there is no `--all`.
- No message names an option, and none speaks of undoing. A message that would name an option says that the program was built without that permission.
- What `tanda undo` needs is still written into `.tanda/undo` of the project folder, because it is also what keeps files whole when a run is cut. Who has `tanda` can use it there.
- `app: stopped` and not `tanda: stopped`.

## Windows

- `--no-console` makes an app without a console window, by the subsystem in the header. Such an app has nowhere to write. When it was started with a place for its errors, they go there, as always. Otherwise a window shows the error, with the
  name of the app as its title. The same goes for `--tanda-needs`.
- `--icon FILE.ico`, `--name` and `--app-version` go into the resources, in the form that the system documents. The version information also says that it was made with Tanda.

## For the other system

`--target windows-x64`, `linux-x64` or `linux-arm64`, with `--runtime FILE`: the `tanda` or `tanda.exe` of that system, of the same version. **Nothing is ever downloaded:** when the file is not given, the message says which one is needed. The
format, the processor, the mark and the version have to fit. That does not prove where the file comes from: compare it with `SHA256SUMS` of the release.

macOS is not a target yet. A changed file needs a new signature there, and nobody has tried it.

## What was not chosen

| | Why not |
|---|---|
| Bytes behind the end of the file | Simple, but tools for signing and antivirus programs look at it with good reason |
| A small starter that unpacks a runtime into a temporary folder | Two files, slower, and it is what harmful programs do |
| The checked tree instead of the text | A second format that has to stay stable. Reading and checking the text again costs little, and native code replaces both |
| Permissions that the user of the app chooses at the start | Possible later. It needs a way to ask that works without a console |

## What would change this

Native code, which replaces what is in the section and nothing else said here. Or a runtime with resources of its own, for example an icon for `tanda.exe`: then the two have to be joined.
