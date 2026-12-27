# 012: Sound

**Question.** Decision 010 says that sound is a builtin of the host. How does Tanda play it on Windows and Linux with nothing to install, and what does a program write to use it?

## The way: our own calls, in the crate `tanda-sound`

- **Windows:** WASAPI, through `ole32`, which is looked for when the first player opens. `windows-sys`, which this repository uses already, gives the types.
- **Linux:** the protocol of PulseAudio, written directly to its socket. PipeWire understands it too, and desktops have one of the two. No library is loaded, there is no `unsafe` code, and nothing is needed but the standard library.
- The crate knows nothing of the language. It mixes in software, always 48,000 samples a second in two channels, and the system changes that to what the device wants.

The other ways were built as a small program that plays, in release, `lto = "thin"`, stripped, x86-64 Linux, on a busy machine with 3 jobs. So the seconds of the processor count more than those of the clock.
"Empty" prints a line. Ours also has the mixer, WAV and tones in it, and the others have none.

| | Empty | Ours | `cpal` 0.18 | `pulseaudio` 0.3 |
|---|---|---|---|---|
| Size on Linux | 320 KB | 493 KB | does not build | 645 KB |
| Built from nothing, processor | 6 s | 13 s | does not build | 47 s |
| The same, clock | 12 s | 20 s | | 82 s |
| Only checked for Windows, processor | | 2 s | 33 s | |
| Crates for Linux, with the program and those that only build | 1 | 2 | 9 | 29 |
| The same for Windows | 1 | 5 | 18 | |
| Covers | | Windows, PulseAudio, PipeWire | Windows, ALSA, macOS, web and more | PulseAudio, PipeWire |
| Development package on Linux | | none | `alsa` | none |
| Licence | | MIT | Apache-2.0 | MIT |

- **`cpal` lost on Linux:** it wants the development package of ALSA when it is built, which the machine did not have, and then the program loads `libasound` at every start, also when it is silent. A computer without that library could not run `tanda` at all.
  Its size on Windows was not measured, because nothing links for Windows there.
- **`libasound`, opened by us when the first sound plays,** would also work on a Linux with neither PulseAudio nor PipeWire. It needs `unsafe` code and a library that is there, and on a desktop it only leads to the same server. A static file without a C library, which is planned for
  [native code](../native.md), could not load it.
- **A computer without sound:** `Player::open` is an error that says what is missing, such as `there is no sound on this computer: neither PipeWire nor PulseAudio answers: ...`. Servers and labs have no device, and `tanda` does not get a single library more to load.
- **Threads:** two. One feeds the device, and the other looks at the clock. The program never talks to the system.

## How a busy program makes no gap

The thread shares a list of sounds that shall begin, and a few numbers for each sound. The program holds the lock of the list only to put something in. The thread only *tries* to take it: when it cannot, the new sound begins 10 ms later, and everything else goes on. It allocates nothing for
sounds, and their memory is given back by the program.

- At most 128 sounds at once. One more takes the place of the oldest that does not repeat. When all repeat, it is an error, because then the program has forgotten to stop them. 128 sounds in stereo with another rate took 0.09 s of a processor for each second.
- Every start, stop and change of volume takes 4 ms, so nothing clicks.
- When the sum is too loud, everything is turned down at once and gets louder again slowly. What is not too loud stays as it is, bit by bit.
- 40 ms lie ready in the device. That is the delay of a shot, and the time that a computer may let the thread wait.
- **Another device:** on Linux the server moves the sound. On Windows the thread sees that the device is gone, or, once a second, that the user has chosen another one, and opens that. Without any device time goes on, sounds end as if they were heard, and once a second it looks for a new one.
  The program sees none of this.
- **A system that does not answer:** any call of it may hang, on Linux even `connect`, when the queue of the server is full. So a thread that does nothing else talks to it. When the device has taken nothing for half a second, the thread with the clock lets the sounds go on.

## What it does not do

- No sound on macOS and in WebAssembly: an error when a player is opened.
- No sound on a Linux that has only ALSA.
- No MP3, Ogg or FLAC. The error says to save it as WAV.
- No recording, and no position in a sound.
- The rate is changed with a curve through four samples, which is cheap and not the best. For a file with 44,100 samples a second it is off by less than 1 % at 5 kHz and by 8 % at 10 kHz. In files with more than 48,000 samples a second, pitches above 24 kHz come back as wrong ones.

## What was tried, and what not

- The mixer, WAV, tones and the program's end are tested sample by sample without a device, and the thread with devices that are not there, which go away and come back.
- The part for Linux is tested against a small server in the test. What it sends was read once by the crate `pulseaudio`, which understood all of it.
- **No real sound has been played yet, on no system.** The part for Windows only passes the type checker and clippy. `cargo run -p tanda-sound --example beep -- --check` plays quietly for two seconds, ends by itself and checks what it can. That has to pass on Windows and on a Linux
  with a desktop before a release has sound.
- Whether 40 ms are enough is not known. Against that server on a lab that was far too busy the example counted gaps. A thread that did nothing but sleep was woken there up to 0.7 s too late, so it says nothing about a normal computer.

## The builtins

They are in `host/src/sound.rs`, and section 5 of SPEC.md says exactly what they do. What was decided while they were built is at the end of this part.

A `Sound` is only data, like Bytes, and is never closed. A `Playing` is a thing that stays open (decision 010, section 3).

| | |
|---|---|
| `sound(bytes) -> Sound` | From a WAV file: `sound(read_bytes("shot.wav"))`. 8, 16, 24 or 32 bits or float, one or two channels |
| `tone(wave, hz, seconds) -> Sound` | Without a file. `"sine"`, `"square"` or `"noise"`, which gets softer until its end. A name that does not exist is an error, for a constant already in the checker |
| `s.play(volume) -> Playing` | Does not wait. 1.0 is as it was recorded, and at most 10.0 |
| `s.play_loop(volume) -> Playing` | Again and again until it is stopped |
| `p.volume(v)`, `p.side(x)` | While it plays. -1.0 is left, 1.0 is right |
| `p.stop()`, `p.is_playing() -> Bool` | |
| `p.finish()` | Waits until it has ended. For one that repeats it is an error |

After its end, or after `stop`, everything with a `Playing` does nothing. It is no R010: a game cannot know in which moment a sound ends. NaN, infinite and negative volumes are an error at the call.

In the loop of decision 011 these lines are new:

```tanda
needs window, sound

let music = sound(read_bytes("music.wav")).play_loop(0.4);
let crash = tone("noise", 2000.0, 0.8);
let start = tone("square", 660.0, 0.15);

let w = window("Stones", 320, 240);
while w.is_open() {
  if !over {
    // ... the stones fall ...
    over = stones.any(|s| hits(s, x));
    if over {
      music.volume(0.1);
      crash.play(1.0).side(x / 140.0 - 1.0);
    }
  } else if w.pressed("space") {
    start.play(0.5);
    music.volume(0.4);
    over = false;
  }
  // ... draw ...
  dt = w.show();
}
music.stop();
```

- **Permission:** `needs sound`, and the option `--allow-sound`, also in the MCP server. A sound changes no file and reads nothing. But it disturbs people, at night or in a meeting, and an agent shall not do that without being asked. `sound(...)` and `tone(...)` need nothing: only playing does.
  With `--plan` nothing plays: it is R011, as for a window.
- **Without a device** `play` should not be an error of the program: a game is still a game without sound, and who writes it does not think of a computer without speakers. Time goes on as if it were heard, and the output says once at the end why nothing was. The text for that line
  is the error of the system, as `Player::open` gives it, and then the player goes on by the clock as `Player::unheard`.
- **At the end of a run,** also after an error, the host stops all sounds. They fade out, and closing the device waits at most a second, normally much less than a tenth. A script that only wants to say that it is done writes `tone("sine", 880.0, 0.3).play(0.5).finish();`.
- **With a stop,** by Ctrl+C or the limit of time, it is the same. `finish` looks for both while it waits, and its time counts. When the process is killed, what lies ready is still heard: 40 ms.
- **Steps:** `sound` and `tone` cost the weight of their data, everything else one step.
- **Tests:** a player of the crate can be without a device. It gives its samples when it is asked, so the host tests the builtins with it, and `tanda test` is silent.
- Not in `par_map`: R011.

Decided while building:

- **`play` does not wait for the device.** A server of sound that does not answer would hold up a game for up to 5 s with `Player::open`. `Player::start` looks for the device in its own thread, and sounds that are started meanwhile begin with it, or without it after half a second. `Player::close` gives the error for the line at the end.
- **A `Sound` is no thing that stays open,** or its memory would be lost until the end of the run. It is a new kind of value, `Value::Data`, whose memory goes with its last copy.
- **`finish` for one that repeats is R010,** as for a window whose user has closed it: the program would never end. Numbers that are not possible are R001, and a file that is no sound R004.
- **Limits:** 1000 sounds, 512 million bytes and an hour of them in memory, with those that play: R009. The size is known before the samples are made, and its part is taken then, so many in `par_map` keep the limit too. When 128 repeat, one more is R009 too.
- **The time in a test** goes on with `show`, `wait` and `finish`. So `is_playing` gives the same on every computer.
- `sound` and `tone` work in `par_map`, as `image` does.

## What would change this

macOS as a goal for programs with sound, many users of a Linux with only ALSA, or music programs, for which 40 ms are too long.
