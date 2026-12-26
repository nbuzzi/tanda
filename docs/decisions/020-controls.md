# 020: Controls for forms
**Status: proposed. The owner has not approved it yet.**

**Question.** Decision 011 gives a window and a canvas. A desktop program also needs buttons, text fields and lists. How does a Tanda program make a form on Windows and Linux with nothing to install, and what does it write?

## The way: controls that are called each frame, in the crate `tanda-ui`

- The program keeps its loop, as in 011. In each frame it calls one builtin for each control. The call draws the control on the canvas and its result says what the user did. This is known as "immediate mode".
- **What the program cares about lives in the program:** the text of a field, whether a box is ticked, the value of a slider, the selected row. The call takes the value and gives back the new one: `name = w.field("name", name)`. Tanda copies
  values and has no references, so nothing else could hold them, and nothing has to be kept in step.
- **What the program does not care about lives beside the window,** under the id of the control: which control has the keyboard, the cursor and the selection of a field, how far a list is moved, what the mouse holds, the blinking.
- There are no callbacks, for the reasons of 011: nothing new to learn about lambdas, and an error has the place where it happened.
- The crate depends only on `tanda-window` and knows nothing of the language. In Rust the value is `Ui`: `ui.begin(input, seconds)`, then the controls with the canvas, then `ui.finish(canvas)`. A builtin is one such call.

| | Native controls: Win32, and a toolkit on Linux | A tree of widgets with callbacks | Called each frame (this) |
|---|---|---|---|
| To install or load | Nothing on Windows. On Linux a toolkit and its libraries, which a server and a static file do not have | Nothing, when we draw it ourselves | Nothing |
| Written | Twice, once for each system | Once | Once |
| Looks | Like the system | Ours | Ours, the same on both systems |
| Screen readers, input methods, the clipboard | Come with it | Ours to write | Ours to write: none of them is there |
| Who has the loop | The system, which calls the program | The tree, which calls the program | The program |
| Fits a language that copies values and has no callbacks | No: a control keeps the text, and tells of a change by a call | No, for the same reason | Yes |
| Tests without a screen | Not on Windows, and on Linux only with a server | Yes | Yes: events in, pixels out |
| Knows all sizes before it draws | Yes | Yes | No: a control is placed when it is called |
| When nothing happens | Nothing is drawn | Nothing is drawn | Everything is drawn again, 60 times a second |

Native controls are the better controls: people know them, and they come with what took others years. They lost because a Tanda program would have to be called by the system, because the text of a field would live outside of the program, and
because a second toolkit on Linux breaks "nothing to install". The tree lost because it needs callbacks or references to tell the program anything. Nothing in this table was measured: it has no numbers.

## The builtins

They are methods of the `Window` of 011. `w.show()` ends the frame of the controls before it shows the canvas, and begins the next one with the seconds that it gives back. So a program writes nothing for that.

| | |
|---|---|
| `w.label(text)` | Text, also of several lines |
| `w.button(label) -> Bool` | `true` in the frame in which it was pressed |
| `w.checkbox(label, on) -> Bool` | The new value |
| `w.choice(id, options, chosen) -> Int` | One of `[Str]`, with a round mark each. The number of the chosen one, from 0 |
| `w.field(id, text) -> Str` | One line of text, as it is after what was typed |
| `w.slider(id, value, low, high, step) -> Float` | With a step of 0 it moves freely |
| `w.list(id, rows, selected) -> Option<Int>` | Rows of `[Str]` with one that is selected. It scrolls |
| `w.progress(part)` | From 0.0 to 1.0 |
| `w.panel(title)`, `w.row()`, `w.column()`, `w.end()` | A group until `end`. A panel is a column with a line around it and a title |
| `w.width(pixels)`, `w.height(pixels)`, `w.place(x, y, width, height)`, `w.space(pixels)` | For the next control only |
| `w.enable(on)` | The controls that follow are disabled with `false`, until it is called again or the frame ends |
| `w.theme(name)` | `"light"` or `"dark"` |
| `w.has_focus() -> Bool` | A control has the keyboard, so a program leaves the keys alone |

**This program cannot run yet.** Neither windows nor controls are joined to the language. It shows what a program would write:

```tanda
needs window

let w = window("New person", 340, 400);
let sizes = ["Small", "Medium", "Large"];
let colors = ["Red", "Green", "Blue", "Yellow"];
let mut name = "";
let mut news = false;
let mut size = 1;
let mut volume = 5.0;
let mut color: Option<Int> = None;
let mut said = "";
while w.is_open() {
  w.clear("#f0f0f0");
  w.panel("Person");
  w.row();
  w.width(60.0);
  w.label("Name");
  name = w.field("name", name);
  w.end();
  news = w.checkbox("Send me the news", news);
  w.end();
  size = w.choice("size", sizes, size);
  volume = w.slider("volume", volume, 0.0, 10.0, 1.0);
  color = w.list("color", colors, color);
  w.enable(name != "");
  if w.button("Save") {
    let chosen = sizes.get(size).or("");
    said = f"Saved {name}: {chosen}, volume {volume:.0}";
  }
  w.enable(true);
  w.label(said);
  w.show();
}
said
```

## The rules

- **Ids.** The id of a control is made from its kind, its label or the `id` that the program gave, and the titles of the panels around it. Rows and columns do not count, so a control keeps its state when the layout around it changes.
  The second control with the same id in a frame gets its number added, and the third: two buttons "Delete" are two buttons, as long as their order stays. When one of them goes away, the ones behind it take over the state of the one before.
  The id is a hash of 64 bits (FNV-1a), the same in every run. Two labels made on purpose to have the same hash would share their state, and nothing worse.
- **Forgetting.** A control that is not called in a frame is forgotten at the end of that frame: its cursor, its scrolling, and the keyboard if it had it. So what is kept can never be more than what one frame draws.
- **Layout.** A frame is a column over the canvas. A column puts controls below each other, each as wide as the column. A row puts them beside each other, each as wide as it needs. `width` and `height` say a size for the next control,
  `place` an exact rectangle, which does not move the others. A control gets its place when it is called, and a group knows its size when it ends.
- **Mouse.** A control is pressed when the button goes down on it and comes up on it. What the mouse holds keeps it until the button comes up, also outside of the control: a slider and the bar of a list go on following.
- **Keyboard.** Tab and Shift+Tab move the keyboard to the next control and go round. Enter and Space press a button or a box. The arrows move a choice, a slider and the selection of a list, and Page Up, Page Down, Home and End move the last two
  further. In a field: typed text in any language that the window gives, Left, Right, Home, End, Backspace, Delete, Shift with the first four to select, and Ctrl+A for everything. A field that gets the keyboard by Tab has all its text selected.
  A click on no control takes the keyboard away.
- **Time** comes in with each frame, as the seconds that `w.show()` gives. It makes the cursor blink and a held key count again, after 0.4 s and then every 0.05 s. Nothing asks the clock, so a test gives its own time.
- **Disabled.** Every control can be disabled. It is drawn pale, the mouse and the keys do nothing to it, and Tab does not stop at it.
- **A theme** has every size and color in one struct, with a light and a dark one.
- **Limits,** each a named constant. What comes in is cut or refused and never a panic:

| | | What happens beyond |
|---|---|---|
| `MAX_CONTROLS` | 4096 controls and groups in a frame | The rest is not drawn and gives back what it got |
| `MAX_DEPTH` | 32 groups inside of each other | A deeper one is not opened, and its `end` closes nothing |
| `MAX_TEXT` | 4096 characters in a field | A longer text is cut, and nothing more can be typed |
| `MAX_LABEL` | 1024 characters of a label, a title, an option or a row | The rest is not drawn |
| `MAX_ROWS` | 1,000,000 rows of a list | Those behind are not there |
| `MAX_OPTIONS` | 64 options of a choice | Those behind are not shown |
| `MAX_STEP` | 1 second between two frames | A longer time counts as this |

  A frame remembers the first limit that it met, as one line such as `a frame has more than 4096 controls: the rest is not drawn`. The builtin asks after its call and makes it the error of that call.
  A field takes characters that cannot be seen in one line, such as line ends and tabs, out of the text that it gets. A slider gives a number between its ends, also for a value that is no number.

## What it does not do

- **No dropdown** in this crate yet. It was planned if time was left, and none was. It needs something that is drawn over the controls that come after it.
- No menus, dialogs, tables, tabs, tooltips, or text of many lines. No native look.
- No scrolling of a window or a panel: what does not fit on the canvas is cut. A row does not wrap and nothing is centered, because sizes are not known ahead.
- In a field: no copy, cut and paste, no undo, no jumping over words, no double click, no hidden text for passwords, no text from right to left. The font of 011 draws letters it does not have as boxes, and every character as wide as the others.
  A letter and a mark that follows it are drawn as one, but the cursor still stops between them.
- No screen reader can see a control. No input method, as in 011.
- Everything is drawn again in each frame, also when nothing changed.

**What `tanda-window` does not give.** None of it was added there:

- **The clipboard.** There is no call for it.
- **What happened inside of one frame, in order.** `Input` says which keys went down and what was typed, not in which order and not how often. So a key counts once in a frame, keys are applied before typed text, and Shift counts for a
  Tab when it was down at any moment of the frame.
- **The repeating of a held key.** `Input` counts only the first time. It is made here from the time of the frames, with our own delay and not the one that the user chose in the system. Typed text
  should repeat by itself, as the code of `tanda-window` reads: that was not tried with a real keyboard.
- **The letter that a key types with Ctrl.** Keys are places on the keyboard. Ctrl+A is the place of A on an English keyboard, which is another letter on a French one.
- **The clip of a canvas cannot be read,** only set. A control that cuts its text sets the clip to the whole canvas afterwards, so a clip that the program had set is gone after a control.
- **Canvas and input of a window at the same time.** `Window::canvas` borrows the whole window. `Ui::begin` copies the `Input`, which is small, so this costs a copy and no more.
- **The shape of the mouse pointer** over a field, and **whether the window has the focus** inside of `Input`: the cursor of a field goes on blinking in a window that lost it.

## What was tried, and what not

- 48 tests and the example of the documentation pass on Linux, x86-64, without a screen: a window that nobody sees gets events one by one, and its canvas is read pixel by pixel where it matters (the ring of the focus, the pressed look, the
  cursor, the selection, where a layout puts things). One test gives random events and random calls with broken numbers and texts for 3000 frames, with a fixed seed.
- The tests were written after the code and not before it. Of the first run, 25 of 46 failed: one mistake in the code made most of them fail, three more were found after it, and the rest were mistakes of the tests. Then the code was broken
  in eight places, one at a time, and each time the test that should fail did.
- `cargo run -p tanda-ui --example form -- --frames 40 --no-screen` draws a form into a window that nobody sees, types a name with the keyboard, presses Save, and checks the result. It passed. The canvas was also looked at once as a
  picture, in both themes.
- **Never on a real screen, and never on Windows.** The example without `--no-screen` ends here with `there is no screen for a window: DISPLAY is not set`. How the controls feel with a real mouse and keyboard is not known.
- Nothing was measured: not the time of a frame, and not what drawing everything again costs while nothing happens. For the list of 10,000 rows the test counts the rows that are looked at, which are those that are seen, and not time.
- Not joined to the language. The table of builtins is a proposal, and so are the names.

## What would change this

- A user who needs a screen reader, an input method, or a form that looks like the system: then native controls are the answer for that program, with all that the table says they cost.
- A measurement that shows that drawing each frame costs too much while nothing happens. Then `w.show()` has to be able to wait for the next event, which is a change of `tanda-window`.
- The language gets references, or closures that keep state. Then a tree of widgets can be thought about again.
- Forms that need sizes ahead of drawing, such as tables with columns that fit their text: then a frame has to be laid out before it is drawn.
