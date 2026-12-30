# 011: Windows and drawing in 2D

**Question.** Decision 010 says that windows, input and drawing in 2D are builtins of the host. How does Tanda open a window on Windows and Linux with nothing to install, and what does a program write to use one?

## The way: our own calls, in the crate `tanda-window`

- **Windows:** `user32` and `gdi32`, looked for when the first window opens. `windows-sys`, which this repository uses already, gives the types.
- **Linux:** the protocol of X11, written directly to its socket. No library is loaded, there is no `unsafe` code, and nothing is needed but the standard library. A desktop with Wayland answers through Xwayland.
- The crate knows nothing of the language. All drawing is software: a canvas in memory, which is shown as a whole.

The other ways were built as a small program that opens a window and shows pixels, in release, `lto = "thin"`, stripped, x86-64 Linux, on a busy machine with 3 jobs. So the seconds of the processor count more than those of the clock.
"Empty" prints a line. Ours also has all of the drawing in it, and the others have none.

| | Empty | Ours | `x11rb` 0.13 | `winit` 0.30 and `softbuffer` 0.4 |
|---|---|---|---|---|
| Size | 320 KB | 518 KB | 473 KB | 3067 KB |
| Built from nothing, processor | 13 s | 19 s | 48 s | 390 s |
| The same, clock | 14 s | 19 s | 56 s | 383 s |
| Crates, with those that only build | 1 | 2 | 8 | 104 |
| Covers | | Windows, X11 | X11 | Windows, X11, Wayland, macOS, web |
| Loads on Linux | | nothing | nothing | libraries of X11 or Wayland, and `libxkbcommon` |
| Thread | | any | any | one event loop in a process, on the main thread unless told otherwise |

- **Licences:** `x11rb`, `winit`, `softbuffer` and `windows-sys` are MIT or Apache. None of them needed a development package here. `winit` builds the crates `cc` and `pkg-config` with it.
- **A server without a screen:** `tanda` does not get a single library more to load, and `Window::open` is an error that says what is missing: `there is no screen for a window: DISPLAY is not set`. On Windows it also sees that it runs as a service.
- **Static builds:** the releases of this repository are for glibc, MSVC and macOS, and none is musl. But [native code](../native.md) is planned as a static file without a C library. Such a file cannot load libraries, so `winit` cannot work in it, and a
  socket can. The crate type-checks for `aarch64-unknown-linux-musl`.
- **Threads:** Windows ties a window to the thread that made it, and keeps that thread while the user moves the window. So the window has a thread of its own, and the program goes on. X11 has no rule. macOS allows windows only on the main thread, and
  the program does not run there: that has to be solved first when macOS comes.

`winit` knows many more systems and special cases than we ever will. It lost because of its size, its time to build, and because the loop would belong to it and not to the program.

## What it does not do

- No Wayland without Xwayland. The error says so. On a screen with a density between two whole numbers, Xwayland may show the window a little blurred.
- No macOS: an error when a window is opened.
- On Linux no input methods, so Chinese and Japanese cannot be typed, and only the first two layouts of a keyboard. Dead keys work.
- Pictures go to the X server through its socket, without shared memory. How fast that is with a real server has not been measured.
- The font has Latin letters, numbers, signs and a few arrows. Anything else is a box.
- A sprite can be turned by an angle, with sharp pixels and no smooth edge. The sine and cosine for it are our own, so the picture is the same everywhere. An image that is not at whole numbers moves to the nearest pixel.
- A camera moves and zooms, and does not turn.

## The letters

Text has to look the same on every system, in several sizes, with accents and ñ.

| | The one of the system | A font file in the program | Our own strokes |
|---|---|---|---|
| Looks the same everywhere | no, and a small Linux has none | yes | yes |
| In the program | nothing | 50 to 400 KB, or a part cut out with another tool | 11 KB of text, `letters.txt` |
| Licence | that of the system | OFL or similar, with its text in each copy | that of Tanda |
| Code | GDI on Windows, and on Linux finding and reading a font | reading TrueType and filling outlines, or a crate | the strokes and one rule for the distance to them |
| Languages | those of the system | those of the font | Latin with its marks |

**Our own strokes.** A letter is a few lines and bends that a round pen follows. A pixel is as full as the pen covers it, which is one square root for each piece of a stroke. The first letters of this crate, points in a cell of 5 by 7, were
sharp only at 12, 24 and 36. The new ones have the same heights: capitals 7 of 12, small letters 5.

- The edges that lie along a row (the line, the top of small letters and of capitals) are moved to whole pixels, so text is sharp at every size. Below 12 the pen stays one pixel thick.
- Letters have different widths, and digits all the same one, so a number that counts does not move. `w.text_width(size, text)` gives the width.
- A letter that was drawn is kept for the next time, 4 MB of them at most.
- One weight and no italics. Other alphabets are a box. A program that needs them is the reason to look at a font file again, and nothing in the builtins would change.

## Smooth edges

A pixel on the edge of a shape gets a part of the color. For rectangles, lines and polygons it is the exact area, and for circles, round corners and letters it comes from the distance. So whole numbers give the same pixels as before, and a
thing that moves by half a pixel is seen to move. Two shapes that touch at a fraction of a pixel let a little of what is behind them shine through there: tiles belong to whole numbers.

**The same on every computer:** only `+ - * /`, the square root and rounding are used, whose results the standard for numbers fixes to the last bit. `sin`, `hypot` and the like differ between systems, and a test looks for them.

## What was tried, and what not

- **What an X server may do** is limited, because it can be slow, broken or on another computer: opening has 10 s for everything together, and so has all that one look at the events asks for; a picture may take a second more for each 256 KB, and no longer than 10 s without a byte that the server takes in; a look ends after 8 MB, movements of the mouse replace each other, and input beyond 100,000 events is
  forgotten with all keys up. The key to a server (`XAUTHORITY`) goes only to the computer that it is for. Finding the address of a server by its name has only the limit of the system.
- Drawing, input and the fitting of a picture are tested pixel by pixel and event by event without a screen. The part for X11 is tested against a small server in the test, and what it sends was read once by `x11rb-protocol`, which understood all of it.
- **On Windows 10** a real window opened with `cargo run -p tanda-window --example moving -- --frames 120`, which ends by itself and checks what it can: 120 frames in 1.99 s. **On a Linux with a screen it has not been tried yet.**
- The end of the session on Windows has not been tried with a real one.

## The builtins

`Window` and `Image` are things that stay open (decision 010, section 3). A color is a text: `"#ff8800"`, `"#ff880080"` with alpha, or a name such as `"red"`. Numbers for places are Float.

| | |
|---|---|
| `window(title, width, height) -> Window` | The canvas always has this size. The window shows it as big as possible, so a program needs to know nothing about screens |
| `w.show() -> Float` | Shows the canvas, waits for the next of 60 frames a second, takes in what the user did, and gives the seconds since the last time |
| `w.is_open() -> Bool` | Until the user closes it or the program calls `w.close()`. The only one that is no error R010 after `w.close()` |
| `w.held(key)`, `w.pressed(key)` | `"left"`, `"a"`, `"space"`, `"shift"`: the place on an English keyboard. A name that does not exist is an error, for a constant already in the checker |
| `w.typed() -> Str` | The text that was typed since the last frame |
| `w.mouse() -> (Float, Float)`, `w.wheel() -> Float` | In pixels of the canvas |
| `w.clicked(button)`, `w.dragging(button)` | `"left"`, `"right"`, `"middle"`: since the last frame, and now |
| `w.clear(color)`, `w.rect(x, y, width, height, color)`, `w.circle(x, y, radius, color)`, `w.line(x1, y1, x2, y2, width, color)`, `w.polygon([(x, y)], color)`, `w.text(x, y, size, text, color)` | |
| `w.round_rect(x, y, width, height, radius, color)` | A rectangle with round corners |
| `w.text_width(size, text) -> Float` | To put text in the middle or at the right. The widest line counts |
| `w.view() -> (Float, Float, Float)` | Left, top and scale of the canvas in the window, in pixels of the window, for a library that draws into `w.handle()`. It changes with the size of the window, so it is asked in each frame |
| `w.handle() -> Ptr` | For a library (`needs lib`) that puts a child window into this one and draws there, for example with Direct3D: the HWND, or the id on X11. `Ptr::NULL` for a window without a screen |
| `image(width, height, rgba) -> Image`, `w.image(img, x, y)` | From Bytes |
| `picture(bytes) -> Image`, `img.size() -> (Int, Int)` | From a PNG file ([decision 021](021-pictures.md)) |
| `w.sprite(img, part, place, flip)` | A part of a picture, `(x, y, width, height)`, in a place of the same form |

`w.show()` does not paint over a child. The window lives in a thread of its own, and the child in the thread that made it. So the program takes in the messages of the child in each frame, gives it a new size when the window has one, and
destroys it before `w.close()`. The mouse over a child belongs to the child. The documentation of `Window::handle` has the details.
On Windows, opening a window makes the thread of the program take sizes in real pixels, or a library would get a smaller size there on a dense screen.

The loop is written by the program. There are no callbacks, so there is nothing new to learn about lambdas, and an error has the place where it happened.

```tanda
needs window

struct Stone { x: Float, y: Float, speed: Float }

// Always different enough, and the same in each game
fn stone(n: Int) -> Stone {
  Stone { x: ((n * 7919) % 300).float(), y: -20.0, speed: 60.0 + ((n * 31) % 90).float() }
}

fn hits(s: Stone, x: Float) -> Bool {
  s.y > 200.0 && s.y < 230.0 && s.x + 20.0 > x && s.x < x + 40.0
}

let w = window("Stones", 320, 240);
let mut x = 140.0;
let mut stones: [Stone] = [];
let mut count = 0;
let mut time = 0.0;
let mut over = false;
let mut dt = 0.0;
while w.is_open() {
  if !over {
    if w.held("left") { x = max(x - 200.0 * dt, 0.0); }
    if w.held("right") { x = min(x + 200.0 * dt, 280.0); }
    time += dt;
    if time > count.float() * 0.7 {
      stones.push(stone(count));
      count += 1;
    }
    stones = stones.map(|s| Stone { y: s.y + s.speed * dt, ..s }).filter(|s| s.y < 240.0);
    over = stones.any(|s| hits(s, x));
  } else if w.pressed("space") {
    stones = [];
    count = 0;
    time = 0.0;
    over = false;
  }
  w.clear("#141828");
  for s in stones { w.rect(s.x, s.y, 20.0, 20.0, "#c0a080"); }
  w.rect(x, 220.0, 40.0, 10.0, if over { "red" } else { "white" });
  w.text(8.0, 8.0, 24.0, f"{time:.1} s", "white");
  if over { w.text(80.0, 100.0, 24.0, "Space: again", "white"); }
  dt = w.show();
}
f"{time:.1} s"
```

- **Permission:** `needs window`, and the option `--allow-window`, also in the MCP server. A window changes no file, but it takes the keyboard from what the user does, gets what is typed into it, and can look like the window of another program. An agent
  shall not open one without being asked. With `--plan` no window opens: it is R011, as for other things that cannot be planned.
- **Time:** the limit of 60 s holds for a game too, and what `show` waits counts. A game is started with `tanda --seconds 0 --allow-window game.tanda`, and the error at the end of the time says so. `show` never waits longer than one frame, so the limit and Ctrl+C are seen at once. Without a
  window that is open, nothing about time is new.
- **Steps:** drawing costs the weight of its arguments, as any builtin of the host: nothing for a rectangle, and 1 for each 1024 bytes of a text or 32 corners of a polygon. The pixels are not counted, but they are bounded by the canvas. A polygon has at most 4096 corners.
- **The user closes it:** a good end. `is_open` is false from the next `show` on, and what the program still draws is no error, so its files are written. But a program that never asks would go on for ever without a limit of time. So `show` is R010 after 600 more
  calls, 10 seconds, and says what the loop has to look like.
- **At the end of a run,** also after an error, the host closes the window. Files are written then, or by `save()`. The order is fixed, because a library may draw into the window: the last code of the program, the libraries (decision 015),
  connections and images, and windows last, from a table of their own (`LocalHost::windows`). On a stop, files are taken back before that. Nobody has to wake up a program that waits in `show`, so the window can wait too.
- **The end of the session on Windows:** a console says nothing about it to a program that has loaded `user32`. So the window does: `WM_ENDSESSION` starts the same clean stop as Ctrl+C and answers after at most 3 s, because Windows may end the process after the
  answer. `WM_QUERYENDSESSION` is answered with yes and does nothing, since another program can still say no. After `w.close()` nobody is told any more, and Windows ends a program that goes on as if it were killed: files are whole, and `tanda undo` helps.
- **A child that does not answer:** Windows waits for the thread of a child when the window is destroyed. After 3 s the host gives up, and the window goes with the process.
- **Limits:** 16 windows, and 128 million pixels in all canvases and images that are open, which is 512 MB.
- **Tests:** a window of the crate can be without a screen. It gets events and gives back its pixels, so the host tests the builtins with it, and in `tanda test` a program gets such a window. It needs the option too, although nothing comes to the screen: without it the program would not start, so its test would say nothing about it. `show` does not wait
  there, and gives always the same time. A test cannot press a key: what a program does with one belongs into a function that is given the key.
- Not in `par_map`: R011. The window would allow it, because it has a thread of its own, but what is drawn would come in another order each time. `image` works there.

## What would change this

A desktop that many use without Xwayland, macOS as a goal for programs with windows, or a game whose time goes into showing pixels and not into its own work: then the card has to draw, and this has to be looked at again.
