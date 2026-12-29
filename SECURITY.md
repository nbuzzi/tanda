# Security

## Report a problem

Use [a private report](https://github.com/nbuzzi/tanda/security/advisories/new) on GitHub, and not a public issue. Say what a program can do that it should not, with the smallest program, the options, the version and the
system. There is no promised time for an answer. Repairs go into `main` and the next version, and not into older ones.

These are security problems:

- A program reads, writes, starts, connects to or reads a variable that `needs` did not declare, or the options did not allow: through links, odd paths, redirects, races or anything else.
- A program that ends with an error leaves files changed that Tanda itself wrote, and does not say so, or `tanda undo` changes something outside of what the last run changed.
- Data that a program reads, a file of the project or a message to the MCP server makes `tanda` do something that the program does not say, or crashes the server.

## What the limits are, and what they are not

- **Nobody from outside has reviewed them.** They keep a program with a mistake inside of its folder. Do not use them as the only wall between hostile code and your computer: take a container or a virtual machine.
- **A program that you allow is not limited.** With `--allow-exec=git` the program can call Git with any arguments, and `python3`, `node`, `bash` or a build tool can do all that your user can.
- **Allowing a host is allowing all that listens there.** `--allow-net=localhost` reaches every port of this computer with HTTP, raw TCP and UDP, also databases and other services that ask for no password. Name the port: `--allow-net=localhost:8080`.
  A name stands for every address that the system gives for it at that moment.
- **Allowing a library is allowing everything.** With `--allow-lib=user32` the program calls code that can do all that your user can, and a wrong declaration can crash `tanda`. No library is loaded without that option.
- **Who may listen can be reached.** With `--allow-listen=8080` only programs of this computer can connect, of any user of it, and with `--allow-listen=0.0.0.0:8080` all who reach the computer. What they send is not encrypted, and Tanda does not ask who they are.
- **A web server protects some things by itself and not others.** Requests are read strictly, HTML is escaped, and pages of other sites are kept out. It has no TLS, so a proxy has to stand in front of it, and whether a visitor may see something is for the program to
  say. [Decision 055](docs/decisions/055-protecting-a-web-app.md) has the whole list.
- **A window can look like any other.** With `--allow-window` a program can ask for a password in a window that looks like one of the system, and it gets the keyboard when it opens. Nothing that is typed elsewhere reaches it.
- **A sound can only disturb.** With `--allow-sound` a program can be loud, at any hour. It cannot record.
- **Everything in the project folder can be read**, also files with keys, and what a program shows goes to the agent and to the provider of its model.
- **A proxy of the environment sees every host that a program asks for**, and can read what is sent over http. It is used only when `--allow-net` allows its host and port too, and
  otherwise nothing is sent.
- **The time limit is checked while a program runs.** Limits on size are for one value each. The limit on all memory together (`--memory`) is looked at as often as the clock, so one operation can pass it, and the code of `--native` does not look at it.
- **`undo` is no backup.** It keeps the last 20 runs, 200 MB at most, and only files that are still as the run left them. Use Git as well.

`tanda` sends nothing anywhere by itself: no telemetry, no search for updates.
