# Decision 024: Native OpenGL 3D rendering

Tanda already has 2D windows (`crates/window`, decision 011) and sound (`crates/sound`, decision 012), both built directly on the system's libraries without external C toolkits. For simple 3D scenes and games, programs need a hardware-accelerated depth-buffered 3D viewport that opens under the same `needs window` / `--allow-window` grant as 2D windows.

## Why OpenGL via system libraries (no external C crates)

- On Windows, `opengl32.dll` ships with the OS and exposes WGL (`wglCreateContext`, `wglMakeCurrent`, `wglDeleteContext`) plus fixed-function OpenGL 1.1 (`glClearColor`, `glClear`, `glEnable`, `glDepthFunc`, `glViewport`, `glMatrixMode`, `glLoadMatrixf`, `glBegin`, `glEnd`, `glColor3f`, `glVertex3f`, `glGetError`, `glFlush`).
- Loading `opengl32.dll` dynamically from `System32` (`LOAD_LIBRARY_SEARCH_SYSTEM32`) matches `crates/window/src/win32/api.rs`: programs that do not open a 3D window never load it, and there are zero extra dependencies or C build steps.
- A pure-Rust math module (`crates/window/src/gl.rs`) provides `Vec3`, `Mat4` (column-major, matching OpenGL), unit-cube geometry with face shading, and validation for colors, matrices, sizes, and triangle limits (`MAX_TRIANGLES`), with zero `unsafe`.
- All Win32 / WGL `unsafe` code is isolated in `crates/window/src/win32_gl.rs` (since [067](067-own-renderer.md), the window and its thread are in `win32_surface.rs`) and runs on a dedicated thread that owns the `HWND`, `HDC`, and `HGLRC`. The program thread prepares each frame (`clear_color`, `projection`, `view`, triangles) and hands it off in `show()`, which swaps buffers and returns `glGetError()` and elapsed seconds.
- On non-Windows platforms, `GlWindow::open` returns `Error::NoScreen("OpenGL is not implemented on this platform yet")` so the workspace still compiles cleanly everywhere. A headless `GlWindow::without_screen` mode supports `tanda test` and automated tests.

## Language interface

3D windows reuse the existing `needs window` effect and `--allow-window` option — no new grant is introduced. They are represented as an open handle kind `GlWindow` (sharing `MAX_WINDOWS = 16` with 2D windows and refused inside `par_map` with `R011`):

- `gl_open(title, width, height) -> GlWindow` (`needs window`)
- `gl_is_open(w) -> Bool`
- `gl_clear(w, r, g, b)`
- `gl_camera(w, px, py, pz, tx, ty, tz, fov)`
- `gl_cube(w, x, y, z, rx, ry, rz, size, r, g, b)`
- `gl_triangles(w, verts, colors)`
- `gl_show(w) -> Float`
- `gl_key_held(w, name) -> Bool`
- `gl_close(w)`

In `crates/cli/src/tools.rs`, `gl_*` builtins are grouped under `is_of_windows`, so MCP callers without `--allow-window` pay zero extra tokens in the tool description.

## Validation and limits

- Sizes follow the 2D window limits (`1..=MAX_SIDE`, `MAX_PIXELS`).
- RGB colors must be finite numbers in `0.0..=1.0` (`R001` otherwise).
- `fov` is in degrees and must be strictly between `0` and `180` (`R001` otherwise); camera position and target must differ.
- `gl_triangles` requires `verts.len() % 3 == 0`, `verts.len() == colors.len()`, finite coordinates/colors, and at most `MAX_TRIANGLES` (`100_000`) triangles per frame.
- `gl_cube` requires finite position, rotation (radians), positive size, and valid RGB color.
- Key names use the same table (`tanda_core::window::KEYS`) as 2D windows, checked by the checker for constants and by the host otherwise.

## Meshes, light, fog and text

`gl_triangles` takes all of a scene in each frame, as lists of tuples. The program has to make them, and the host has to read them, 60 times a second. A game with hills and trees spends its time there and not in its rules. So:

- **`gl_mesh(points, colors) -> Mesh`** keeps a shape in the host, and **`gl_draw(w, mesh, x, y, z, rx, ry, rz, size)`** puts it somewhere. The order of the turns is that of `gl_cube`. A mesh is a thing that stays open, as an `Image` is.
- **`gl_light` and `gl_fog`** are worked out in `crates/window/src/mesh.rs`, in Rust and not by the card: one light for each flat triangle and the haze at each corner. That is less than a shader can do. But it is the same on every system, needs nothing beyond OpenGL 1.1, and is tested without a screen.
  They are only for meshes, because a program that gives its own triangles may have put light into their colors already.
- **`gl_text`** makes triangles from the strokes of the letters of decision 011. They are drawn after the scene, with their places on the screen and the nearest depth. So there is no second way to draw letters, and no texture.
- **`gl_key_pressed`** is counted where the events of the system come in. A key that goes down and up between two frames is not lost, which a program that compares `gl_key_held` with the frame before cannot see.

What was left out: smooth light over several triangles, transparency, shadows and shaders. Shaders need a newer OpenGL and are a decision of their own.

## Pictures on meshes

- **`gl_textured_mesh(points, uvs, image)`** and no second set of calls: `gl_draw`, light and fog are those of any mesh, and the old builtins do what they did.
- **OpenGL 1.1 has textures**, so nothing newer is needed. It takes only sides that are powers of two, and the driver of Windows that comes without one for the card takes at most 1024. Both are errors and nothing is resized, because a program would not see that its picture was changed.
- **Fog** of a mesh is mixed into the color of each corner, in Rust. A picture is multiplied with that color by the card, so the haze is drawn in a second pass and added to it, a little closer than the triangles, so that only what is in front gets it, and only once. What is seen is the same as for a color.
- **One source for both systems:** `crates/window/src/skin.rs` draws for WGL and GLX, which only find the functions in different ways. The pixels were read and compared with Xvfb and Mesa in software. Nothing of it has run on Windows or on a real card.
- **No smoothing and no smaller copies** (mipmaps): the nearest pixel. A fine picture far away flickers.

## Mouse and gamepad

- **`gl_look(w, true)`** is one builtin and not two, for holding the mouse and for asking how far it went, because neither is of use without the other. It is called in each frame, so a program that shows a menu says `false` and has the mouse back. The mouse is put into the middle of the window when it comes too far from it. That works with X11, Xwayland and Win32 without another
  library. Raw movements, without the acceleration of the system, would need XInput2 and `WM_INPUT`.
- **The window lets go by itself** when it loses the keyboard. A program that hangs would otherwise keep the mouse of its user.
- **`gamepad(n)` gives a record**, and not one builtin for each button. It costs one line in the description that an agent reads. The price: a wrong name in `held.contains("A")` is not found by the checker.
- **It needs `needs window`** and no permission of its own: who may open a window gets the keyboard already.
- **Linux: `/dev/input/js*`** and not `/dev/input/event*`, because the files are open to who sits at the computer, and reading them needs no `ioctl`. Which number is which button comes from `/sys/class/input`, counted as the kernel does it. Buttons go by their place; the driver of the Xbox pads names the left and the upper one the other way around, so the maker decides.
- **Windows: XInput**, loaded when a program asks. It knows four gamepads of the kind of the Xbox. Others need Steam or a driver that makes them look like one.
- **Tried:** the mouse with X11 in Xvfb, by a program that moves it. Gamepads only with files in place of the devices, in tests. No real gamepad was there, and nothing ran on Windows.

What was left out: vibration, the names on the buttons of each maker, and other keys for the same action, which a program does with a map.
