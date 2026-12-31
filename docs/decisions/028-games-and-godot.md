# Decision 028: Games, and what to take from Godot

Status: **proposed**. Of the order at the end, the first step is built. Four choices are open, and each has a recommendation. What Godot has was read in its documentation for version 4.8 in December 2026: the list of features, the key concepts, and the page about idle and physics processing. The page `site/src/content/docs/godot.mdx` compares the two part by part.

## Where Tanda stands

A program opens a window, draws in 2D or 3D, takes the keyboard and plays sound, on Windows and on Linux. The four games in `examples/games` have 250 to 400 lines each. Written side by side, they show what is written again in every game:

| Written again in each game | In which |
|---|---|
| Numbers that look like chance | all four |
| `limit`, `mix`, and an angle or a color between two others | all four |
| A camera that follows softly | Lanterns, Snow road, Island flight |
| Particles | Meteors, Lanterns, Island flight |
| A box against tiles, first to the side and then down | Lanterns |
| Circles that touch | Meteors, Island flight |
| Shapes in 3D: box, cone, joined | Snow road, Island flight |

## A. Where do the parts for games live?

1. **A library written in Tanda**, one file that a game takes in with `use`. Everybody can read and change it, it has tests in the same file, and it is the same on each system. It is as slow as the interpreter, and nothing brings it to a project yet: it is copied.
2. **Builtins in Rust.** Fast, always there. But each one is in the description that an agent reads, has to be kept until 1.0 and after, and nobody can change it for their game.
3. **An engine of its own**, with scenes and a loop that calls the program. The most like Godot, and the most work.

**Recommendation: 1**, and a builtin only for what is measured to be too slow. Particles by the thousand may be the first.

## B. OpenGL 1.1, or a newer one?

Now each triangle goes from Rust to the card in each frame, with a color for each corner (decision 024).

1. **Stay.** It runs everywhere, also without a driver on Windows. No shaders, no shadows. Textures would be possible, slowly.
2. **OpenGL 3.3** beside it, with the shapes in the memory of the card. Textures, smooth edges, shadows and shaders become possible, and scenes of a hundred times the size. Windows without a driver of its maker has only 1.1, so the old way stays as a second one, and both have to be tested.
3. **Vulkan, Direct3D and Metal**, as Godot does. Three times the work, and the only good way to macOS.

**The owner chose 3**, with phones in view: [decision 067](067-own-renderer.md) has the plan. What follows was the recommendation before that.

**Recommendation: 2**, after the library of A, because the games so far are not held back by the card. It needs a computer with a real one to be tested, which no session has had yet.

## C. A tree of scenes with signals?

In Godot a game is a tree of nodes that call each other with signals. Here it is a loop with lists.

1. **Keep the loop.** Rules stay functions that a test can call without a window.
2. **A small tree in the library of A**, once the language has interfaces and classes (decisions 030 to 034): a thing with `update` and `draw`, things inside of things, and removal at the end of a frame. No signals: a function gives back what happened.
3. **Nodes and signals in the language.**

**Recommendation: 1 now, and 2 when classes are in the main branch**, as a trial with one of the four games written again. If it is not shorter or easier to test, it is not kept.

## D. An editor for scenes?

1. **None.** A level is a text that everybody can draw, and Tiled and Blender exist.
2. **Levels in the IDE**: a view of a level that is a text, with a palette of its signs.
3. **An editor of scenes** as Godot has.

**Recommendation: 1.** Later 2, if somebody makes a game with more than a few levels. 3 is years of work, and Godot is free.

## The order, whatever is chosen

1. Gamepad, and the mouse in 3D: done, decision 024.
2. The library of A: chance, `mix`, camera, fixed steps, boxes and circles, soft movements, animation of a sheet, tiles, particles.
3. Ogg Vorbis, read by our own code as PNG is.
4. B, with textures first.
5. glTF, models that stand still, with their colors and one texture.

**Not planned:** bodies that push each other, light that bounces, phones, consoles.

## What would change this

- A game of somebody else that is stopped by something that stands low in the order.
- Measurements: Snow road needs 9.6 ms for each frame in the interpreter on the machine where it was written, and Island flight, which shows more, about 2 ms with meshes. If the rules and not the drawing become the slow part, `--native` comes before B.
