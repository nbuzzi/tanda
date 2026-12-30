# Limits on the programs that a run starts

**Not decided.** A draft of what two systems offer and what it would cost. Nothing of it is built, and nothing here is said to work: the facts about the systems come from their documentation and have not been tried with Tanda.

## The question

`--allow-exec=git` says which program a run may start. What that program then does is not limited: it reads and writes wherever the user may, and reaches any host ([SPEC.md](../../SPEC.md), section 5). Should the system hold a started program to the grants of the run?

A limit like that is only worth its words when it holds on every system where Tanda says it does, and when it fails loudly where it cannot.

## Linux: Landlock

A process takes rights away from itself and from all that it starts, without privileges. Tanda would do that between `fork` and `exec`, where it already calls `setsid` and `prctl`.

| It can | It cannot |
|---|---|
| allow reading, writing, creating, deleting and running by folder (kernel 5.13; renaming across folders from 5.19, truncating from 6.2) | name hosts: from kernel 6.7 it limits TCP by port only, and UDP not at all |
| allow TCP connect and bind by port | hide the environment (but Tanda can start the program with a smaller one) |
| hold for all children, and nobody can lift it | work where the kernel is older or the distribution has it turned off |

Costs:

- A few system calls of our own, in `unsafe` code, or a crate that does them. A few microseconds for each start, to be measured.
- It needs `no_new_privs`, so `sudo` and other setuid programs stop working inside.
- The list of allowed folders is the real work. Almost every program reads `/usr`, `/lib`, `/etc` and `/proc`, writes to `/tmp` and keeps caches in the home folder: `cargo`, `npm`, `git` each have their own. A list that is too short breaks programs in ways that are hard to read, and one that is long enough allows much.
- Older kernels: refuse to start, or start without the limit and say so. The first is the only one that keeps the word.

## Windows: job objects

Tanda already uses a job to end a program with all that it started. The same object can also limit the memory of the job or of each process, the number of processes, the share of the processor, and the use of the desktop and clipboard.

It limits neither files nor the network. Cost: small, a few fields of a structure. It answers "may not take all of the computer" and not "may not leave the project".

## Windows: AppContainer

A process in a container of its own has no access to files or the network unless that is granted.

- Files: each folder needs an entry for the container in its access list. That changes the disk, has to be taken back, also after a crash, and on a large tree is slow.
- Network: capabilities for the internet and the private network, all or nothing, not by host. Connections to this computer are blocked by default.
- Starting: the standard library cannot set what is needed, so Tanda would call `CreateProcessW` itself, with the pipes, quoting and handles that `std::process` does now.
- Many development tools expect the registry, `AppData` and temporary folders of the user, and fail inside.

A token with low integrity is a smaller step: it stops most writes and nothing else.

## What could be done

1. Say what is so, as now. No code.
2. On both systems, only limits of resources: a job on Windows, `setrlimit` or control groups on Linux. Small, and no promise about files or network.
3. Linux only, opt-in: an option that holds started programs to the folders of the run with Landlock, plus a list of system folders, and refuses to run where the kernel cannot. Windows says that it does not have it.
4. Containers from outside: document how to run `tanda` inside one. It covers files and network on any system that has containers, at no cost in this code.

Before 3 is chosen: try it with `git`, `cargo`, `npm` and `python` on real projects, and count what had to be allowed for each. If the list is as wide as the home folder, it is not worth a name.

macOS is not looked at here.
