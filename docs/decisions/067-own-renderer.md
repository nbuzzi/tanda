# Decision 067: A renderer of our own, for DirectX 12, Vulkan and Metal

Status: **decided by the owner: that Tanda gets its own renderer, with these three, phones in view, and DirectX 12 first.** How it is built, below, is the plan. **Stage 1 is written, but for one point: nobody has seen yet whether the Windows machine of CI has WARP.** The rest is not built. It replaces part B of [028](028-games-and-godot.md), which recommended OpenGL 3.3, and the words "phones" in its list of what is not planned. It builds on [024](024-opengl-3d.md).

**What stays.** OpenGL 1.1 stays, and stays what a program gets, until the new way has passed the list in "When it becomes the default". It also stays after that, for computers without DirectX 12 or Vulkan. No program has to change, and the 2D window keeps drawing in Rust, the same pixels on every system ([011](011-windows-and-drawing.md)).

**What it is not.** Not Godot inside of Tanda, and not a copy of it. Its ideas are free to take: a thin part for each system, frames that know what they use, tests without a screen. Godot is under the MIT licence; if code of it is ever copied, its notice comes along. None is planned.

## Where it is cut

`GlWindow` in `crates/window/src/gl.rs` already checks what a program asks for, and makes one finished `Frame` of it: triangles with their places in the world, their light and their fog. What is missing is a cut below it. `win32_gl.rs` is a window, a keyboard, a thread and OpenGL in one file.

```text
gl_* builtins ─> host ─> GlWindow ── Frame ──> renderer ─> device ─> backend
                            │                                         │
                         surface                           DirectX 12, Vulkan, Metal, none
          window, input, thread: Win32, X11, later macOS, Android, iOS
```

| Part | Decides | `unsafe` |
|---|---|---|
| Surface | The window, its size, keys and mouse, and on which thread this happens. It gives a renderer the handle of the window | yes |
| Renderer | What a frame is on a card: which passes, shaders and buffers. Written once | no |
| Device | What may be asked: sizes, how long things live, uploads, what has to be waited for. Written once | no |
| Backend | One call for one thing of the system. It checks nothing and never calls back | yes |

OpenGL 1.1 is a renderer beside this and not a backend below it: it has no shaders and no buffers.

## The common layer

It gets a crate of its own, `crates/render`, which knows nothing of the language or of windows. **It is made in stage 3 and not in stage 1**: a layer that is written before anything draws is a guess. But what follows is fixed now, because a layer that only DirectX 12 has shaped would not fit phones.

- **Things are numbers with a generation**, not references: buffer, texture, shader, pipeline. One that was given back and is used again is an error and not a crash.
- **A pass says what happens to each target** at its start (clear, load, do not care) and at its end (store, discard, resolve). DirectX 12 hardly needs it. A card of a phone works in tiles, and without it copies everything twice.
- **A texture can be `transient`:** it lives only inside of a pass, and on a phone needs no memory. Depth is one.
- **Use is said, and waiting follows from it.** Each use has a stage, a kind of access and a layout, which is what Vulkan wants to know. DirectX 12 gets its older resource states from that. Nobody writes a barrier by hand. A switch for tests waits for everything always: when a mistake goes away with it, a barrier was missing.
- **Four groups of bindings by how often they change:** frame, pass, material, object. And at most 128 bytes with each draw, which is what every Vulkan promises.
- **A few fixed samplers** and no others: nearest and smooth, each repeating and not.
- **Backends say facts and are not asked for their name:** the filling of rows in an upload (256 bytes in DirectX 12), the direction of Y, which depth formats there are, whether tiles are used.
- **Two frames on their way at most**, each with its own memory for uploads and a list of what to free when the card is done with it.
- **All pipelines are made when a window opens.** One that is made while drawing is a mistake, because the game stands still for that long.
- **Everything has a name**, which tools such as PIX, RenderDoc and Xcode show.

**One way for places on the screen:** Y up, depth from 0 to 1, as DirectX 12 and Metal have it. Vulkan turns Y in its backend. `Mat4::perspective` stays as it is, with depth from -1 to 1, because OpenGL uses it: the renderer puts `z' = (z + w) / 2` behind it. Colors are plain 8 bits, not sRGB, or every program would look different. Depth has 32 bits as a float: Apple's own chips do not have the one with 24.

**A lost card** gives `Error::Lost`, which is R012, with the reason of the system, and no promise to go on. A lost *surface* (another size, minimized, a phone that shows another app) is normal and not an error.

## The three backends

| | DirectX 12 | Vulkan | Metal |
|---|---|---|---|
| Systems | Windows 10 and 11 | Linux, Android, and Windows as a second way | macOS, iOS |
| At least | feature level 11_0, shader model 5.1 | 1.1, to be settled in stage 4 | to be settled in stage 7 |
| How it is reached | `d3d12.dll` and `dxgi.dll` from System32, when the first window opens | `libvulkan.so.1` or `vulkan-1.dll`, the same way | the frameworks of the system, through the runtime of Objective-C |
| What is hard | the many tables of functions; descriptors | waiting, layouts, many different drivers | windows only on the main thread |

**Tables written by hand, no crate.** `windows-sys` 0.59 has no DirectX 12. The crate `windows` has it, and so does `ash` for Vulkan. `crates/sound/src/wasapi/api.rs` shows the other way: only the functions that are called, with the others keeping their place. That stays in the policy of 011 and 012 and adds nothing to a build. Its price is that a wrong place in a table is a crash that no compiler sees. So every function that is written down is called by a test, with the debug layer on. If the tables get more mistakes than they are worth, `windows` is the way out, only for Windows and with the consent of the owner.

One trap was tried for this document: functions of DirectX 12 that give back a small struct, such as `GetCPUDescriptorHandleForHeapStart`, get a hidden pointer to it. In Rust they are written with that pointer as an argument.

## Shaders, written once

| | For | Against |
|---|---|---|
| HLSL by hand, and again for Vulkan and Metal | Nothing to add; the quickest first picture | Three times the same, and they drift apart |
| GLSL, SPIR-V and from there to the others, as Godot does | Well known | Several large C++ libraries, and code that patches compiled shaders |
| **WGSL, translated by [naga](https://github.com/gfx-rs/wgpu/tree/trunk/naga)** | Rust, MIT or Apache-2.0, writes HLSL, MSL and SPIR-V | A crate of others, though not in Tanda itself |

**Decision: WGSL and naga, from stage 3 on, as a tool and never as a part of `tanda`.** The tool lies in a folder of its own outside of the workspace, with its own lock file. What it makes is committed beside the source, and a test compares both. Who builds Tanda needs no tool, and who plays needs none either. **Stage 1 has a few lines of HLSL instead**, for one backend. They become WGSL before a second backend exists, so no shader is written twice.

| Step | Tool | Has to be downloaded? |
|---|---|---|
| WGSL to HLSL, MSL and SPIR-V | naga | Yes, from crates.io, by who changes a shader. It brings about 30 crates with it, all in Rust |
| HLSL to DXBC | `d3dcompiler_47.dll` | No, a part of Windows. Only on Windows, so the bytes are committed |
| HLSL to DXIL (shader model 6) | `dxc` | Yes, or with the Windows SDK. **Not planned:** 5.1 is enough, and a player would need nothing new for it anyway |
| SPIR-V, looked at by a second tool | `spirv-val` of SPIRV-Tools | Yes. Optional; naga checks too |
| MSL to a program of the card | Metal compiles the text when a window opens | No. Compiling before that needs Xcode |

**Tried for this document:** the shaders of a scene, one for colors and one for pictures, in WGSL, through naga 30.0.2 to HLSL, and that through the compiler of the Windows SDK as 5.1: all four pass. MSL came out too, but nothing could compile it. SPIR-V was not tried. One thing was found: naga reaches samplers through a table of 2048 and a buffer with their numbers, and not directly. The fixed samplers of the DirectX 12 backend have to fit into that, or the tool has to replace these lines. Stage 3 settles it.

A language for shaders that programs of Tanda write is not a part of this. It would need its own decision, and a translator at run time.

## Phones

What phones ask of the *layer* is above, and costs nearly nothing now. The renderer has the form that Godot calls "Mobile", on every system: one pass that goes forward, a fixed number of lights for an object, nothing that reads the screen again, no compute shaders needed.

What phones ask of the *rest of Tanda* is more work than the backend, and is not decided here:

- The language has to run there: as a library that an app starts, without `--native` on iOS, which does not let an app make code.
- The system calls the program, and may take the window away at any time. Now a program has its own loop.
- Touch, turning, sound, the keyboard on the screen, files of the app.
- An app that can be installed: the SDK and NDK of Android; for iOS a Mac, Xcode and an account at Apple. All of them are downloads or accounts, for the owner to decide on when the time comes.

macOS has one of these already: a window has to be on the main thread, and there the program runs elsewhere (011). So the surface may never take for granted that it makes its own thread.

## Tests without a screen

Now nothing in CI looks at a pixel of 3D. The one test that does so, `a_picture_is_seen_on_a_shape` in `x11_gl.rs`, needs a screen and is left out there. Its scenes are the right ones, so they move into one list that every renderer has to pass: turned the right way, repeated, light, fog, fog only once, what is hidden, text in front.

1. **Pictures are drawn into a texture and read back**, with no window. They are compared at places inside of shapes with at most 3 of 255 between them. Edges are not compared: each card may decide about them by itself.
2. **DirectX 12: WARP**, the card in software that is a part of Windows. Tried for this document on one computer with Windows 11: it makes a device, also with the debug layer, with feature level 12_1. **Whether it does so on the Windows machine of CI is not known**, and is the first thing that stage 1 finds out.
3. **The debug layer is on in tests, and each message fails the test.** It is an optional part of Windows ("Graphics Tools"). Where it is missing, the test says so and does not pass as if it had looked.
4. **Vulkan: lavapipe**, the card in software of Mesa, with the validation layers. Both are packages of Linux and have to be downloaded, in CI too.
5. **Metal: nothing of the kind that we know of.** Whether the macOS machine of CI has a Metal that can be used has to be tried.
6. **A backend `none`** that writes down the calls: how long things live, what waits for what, and sizes, on every system.

Cards in software do not show how fast something is, and hide some forgotten barriers. They do not replace a real card.

## What cannot be verified now

| | At hand | Not at hand |
|---|---|---|
| DirectX 12 | Windows 11, WARP, the debug layer, one card | Cards of the other makers, those inside of processors, Windows 10, laptops with two cards |
| Vulkan | Its library and a driver on Windows; Linux as a guest. Lavapipe was not looked for | A Linux with a real card and screen |
| Metal | Nothing: **there is no Mac** | Everything. MSL can be made, not compiled and not seen |
| Phones | Nothing: **there is no phone** | Everything. An emulator of Android would show that it starts, not that it is right or fast on a phone |

So stages 7 to 9 may be written only when the thing they are for is there. Until then no page says that Tanda has them, and code for them that nobody could run is not merged.

## The road

Each stage is of use alone, and the next one may wait for as long as it likes.

| | What | What somebody has from it | How it is verified |
|---|---|---|---|
| **1** | DirectX 12 draws the `Frame` of today, when asked for | 3D without the old OpenGL driver; the first pixels of 3D that are tested | The list of scenes on WARP; the six 3D examples beside OpenGL; below |
| **2** | Meshes stay on the card. `Frame` has "this mesh, there" beside its triangles; light and fog go into the shader with the same formulas, for each corner. OpenGL works them out in Rust as before | Bigger scenes: Rust no longer turns every corner in every frame | The same scenes and pictures. The time for a frame of Island flight and of a scene with many meshes, before and after, in a release build. If it is not faster, that is written here |
| **3** | `crates/render`: device, backend and `none`, taken out of what stages 1 and 2 have. Shaders in WGSL. Two frames on their way | Nothing new to see. Mistakes with waiting and lifetimes are found on every system | The scenes stay the same. Tests with `none` on all three systems of CI. The tool gives what is committed |
| **4** | Vulkan, on Linux with X11 and on Windows | 3D on Linux with a present-day driver. The proof that the layer is not only DirectX 12 | The scenes on lavapipe with the validation layers, and on a real card on Windows |
| **5** | The new way becomes the default on Windows, then on Linux | Everybody has it, without asking | The list below |
| **6** | What OpenGL 1.1 cannot do: smooth edges first, then light for each pixel, and one shadow. New builtins, each with its reason, after a decision of their own | Games that look better | New scenes, on every backend. On OpenGL they are an error or are left out, and SPEC.md says which |
| **7** | Metal on macOS, after windows on the main thread are solved | 3D on macOS, and windows there at all | Needs a Mac. The same scenes |
| **8** | Android, with Vulkan | A game on a phone | Needs a phone. The same scenes on it, and a game played by a person |
| **9** | iOS, with Metal | The same | Needs a Mac, an iPhone and an account |

7 and 8 change places if a phone is there before a Mac. Later, and only for a game that needs it: many lights, compute shaders, models from glTF with bones, drawing 2D on the card. Not planned: ray tracing, light that bounces, an editor of scenes.

### When it becomes the default

All of these, for each system:

- The scenes pass on the card in software in CI, and on real cards of at least two makers.
- All 3D examples were looked at beside OpenGL on a real card, and no difference is left but at edges.
- Changing the size, minimizing, a second screen, sleep and a lost card were tried, and none ends in a crash.
- It is not slower than OpenGL in any example, measured in a release build.
- It was in a release for those who ask for it, and no report about it is open.

From then on, a program that did not choose gets OpenGL when the new way is not there. `TANDA_RENDERER=gl` keeps the old one.

## Stage 1, exactly

**DirectX 12 on Windows draws what programs draw today, when `TANDA_RENDERER=dx12` is set.**

**How it is chosen.** A variable of the environment and not an option or a builtin, because a program that `tanda build` made takes no options of ours, and which card draws is not a matter of the program.

| `TANDA_RENDERER` | 3D window |
|---|---|
| not set, empty or `gl` | OpenGL 1.1, as now |
| `dx12` | DirectX 12 on the card that Windows names first |
| `dx12-software` | DirectX 12 on WARP, for tests and to look for mistakes |
| anything else, or `dx12` where it does not exist | R012, which says what is possible |

**Never a silent way back to OpenGL:** who asked for DirectX 12 has to know what drew. The host reads the variable when it opens a real window and gives the choice to `crates/window`. `tanda test` opens none and is as before.

**In it:**

1. **The cut**, as a commit of its own that changes nothing to see: window, input and thread of `win32_gl.rs` go to `win32_surface.rs`, and what draws stays. The thread that owns the window has one renderer of the two.
2. **`dx12/api.rs`:** the tables, structs and numbers that are needed, by hand, loaded when the first such window opens. A program without one never loads them.
3. **`dx12.rs`:** the whole `Frame`. Colored triangles, triangles with pictures, fog on pictures, text. One root signature (the matrix as 16 constants, one picture, one fixed sampler: nearest, repeating), two pairs of shaders, three pipelines: color, picture, and text without depth. Nothing is culled, depth is "less or equal".
   Fog on a picture needs no second pass as in OpenGL: the shader has the picture and the fog at once, and adds them.
4. **Corners in the memory of the card.** Each frame is written into memory for uploads, copied into buffers of the card (`DEFAULT` heap), and drawn from there. The buffers grow when a frame is bigger and are kept. Pictures are uploaded once, by their number, and freed when no mesh has them.
5. **A swapchain of two pictures** that follows the size of the window. After each frame it waits until the card is done, so nothing is freed too early. `Pace` keeps the 60 frames a second, as now.
6. **Shaders** in one HLSL file with their compiled bytes beside it. A test on Windows compiles the file with `d3dcompiler_47.dll` and draws the scenes with the result too, and fails when the bytes were made from another text. `TANDA_BLESS=1` writes them again.
7. **Drawing without a window** into a texture that is read back, only for tests.
8. Text for people: a line in `CHANGELOG.md`, and `SPEC.md` with the variable. SPEC.md still says that `gl_open` is R012 everywhere but on Windows, which is no longer true; it is put right there.

**Not in it:** meshes that stay on the card (stage 2: until then the corners go over in each frame, **so nobody should expect it to be faster**), the common layer and WGSL, new builtins, smooth edges, 2D, two frames on their way, Linux. Nor what 3D windows on Windows lack already: they do not know the scale of the screen, and dragging one probably stops the program.

**Done when:**

- [x] The scenes of `a_picture_is_seen_on_a_shape`, and one with colored triangles in front of and behind each other, are drawn on WARP and read back, within 3 of 255, with the debug layer silent.
- [x] A test asks for a frame, a much bigger one, an empty one, a picture whose mesh is gone, and another size of the window, all with the debug layer.
- [x] A test takes the device away (`RemoveDevice`) and gets R012 with the reason, not a crash and not an endless wait.
- [x] `game_3d_cube`, `snow_road`, `island_flight`, `moon_garden`, `model_view` and `texture_view` run on a real card and were looked at beside OpenGL. One frame of each was compared on one card: at most 1 of 10,000 pixels differs by more than 3 of 255.
- [x] Without the variable, no test and no picture changes, and `d3d12.dll` is not loaded.
- [ ] The Windows machine of CI has run the scenes on WARP, or this document says that it cannot, and what is done instead.
- [x] `cargo clippy -- -D warnings` was run on Windows, because CI runs it only on Linux and would not see these files. It passes for `crates/window`. The only thing that a newer clippy says about `host` and `cli` is in `crates/std`, which this did not touch.

What came out of it:

- The debug layer alone did not hear that the barrier of a picture was forgotten, neither on WARP nor on a card, and the pictures were right all the same. So the tests also let it look at what the card itself does ("GPU-based validation"), which hears it. They take some seconds for that.
- GPU-based validation is not always right on WARP. About one new picture in some hundreds kept, for the validation, the state in which it was made, for good: "Incompatible texture barrier layout" in about half of the runs of the tests, with every barrier in its place. A program in C++ of its own, with the headers of Windows only, got the same: 31 of 8000 pictures made in `COPY_DEST`, also when the card was waited for between the barrier and the triangles, and none of 4000 on a real card. Pictures are now made in `COMMON` and get one more barrier before the copy. The validation still forgets, but `COMMON` is no mistake for it: none of 8000. The price is that it misses about one in 700 forgotten barriers, and a barrier that the code forgets is missing for every picture. One test takes a barrier back on purpose and has to hear of it.
- A place in a table that is wrong would be a crash, but a struct with a wrong size was the mistake that happened: a struct inside of another one that is filled up. The sizes are now compared with those of C++ when Tanda is compiled.
- Every device of a process for the same card is the same one. A card that is lost is lost for all windows, and the tests run one after the other.
- OpenGL on Windows passes the same scenes (`the_scenes_are_seen_with_opengl`, which is left out by default).
- Windows without a driver for its card lists a card in software first, and that one does not say so in its flags. `dx12` knows it by its numbers and is an error there too.
- When the user closed a window, Windows took it away before what draws in it was given back. Now the thread of the window takes it away last, with OpenGL too.
- The tests for a lost card, for one that does not answer, for windows and for sizes were also run once on a real card, by changing the card in them.
- 4,000 frames, each with a picture that is new, need no more memory and no more handles than 500, on WARP and on one real card. Opening and closing windows on that card leaves two handles behind each time. A device with nothing but a queue does the same, and WARP does not, so it is the driver or Windows. Making such a device took about two seconds there, which a player sees when the window opens. Nobody has compared that with other cards.

## What would change this

- WARP is not there in CI: then the pixels are tested only by who has Windows, and stage 4 with lavapipe comes sooner.
- Stage 2 brings nothing that can be measured, because the interpreter takes the time and not the drawing: then `--native` for games comes before stage 4.
- naga changes in a way that the tool cannot follow: what is committed goes on working, because Tanda itself does not have it.
