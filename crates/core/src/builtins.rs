//! Every builtin: its name, its signature, what it touches and one line about it. The checker, the machine, the libraries and the
//! short guide for agents all read this table, so a builtin exists in one place only.
//!
//! `list.map` is a method of lists and is called `xs.map(f)`. A name without a dot is a plain function, and its first argument may also
//! stand before the dot: `read(p)` and `p.read()` are the same. A range is accepted where a list of Int is.
use crate::Effect::{self, *};
use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// Library `std`: only its arguments
    Pure,
    /// The machine: it calls a function that it was given, or needs the state of the program
    Machine,
    /// The host
    Host,
}

#[derive(Debug, Clone, Copy)]
pub struct Builtin {
    pub name: &'static str,
    pub sig: &'static str,
    pub run: Run,
    pub effect: Effect,
    pub about: &'static str,
}

const fn pure(name: &'static str, sig: &'static str, about: &'static str) -> Builtin {
    Builtin { name, sig, run: Run::Pure, effect: None, about }
}
const fn machine(name: &'static str, sig: &'static str, about: &'static str) -> Builtin {
    Builtin { name, sig, run: Run::Machine, effect: None, about }
}
const fn host(name: &'static str, sig: &'static str, effect: Effect, about: &'static str) -> Builtin {
    Builtin { name, sig, run: Run::Host, effect, about }
}

pub const ALL: &[Builtin] = &[
    // Files. Paths are relative to the project and always use `/` in results.
    host("read", "(Str) -> Str", Read, "text of a file"),
    host("read_bytes", "(Str) -> Bytes", Read, "bytes of a file"),
    host("exists", "(Str) -> Bool", Read, "is there a file or folder"),
    host("stat", "(Str) -> File", Read, "one file"),
    host("files", "(Str) -> [File]", Read, "files that fit a glob such as \"src/**/*.rs\"; skips what git ignores"),
    host("search", "(Str, Str) -> [Hit]", Read, "lines that fit a regex, in the files of a glob: search(\"src/**\", \"TODO\")"),
    host("write", "(Str, Str)", Write, "creates or replaces a file; keeps its BOM and line ends"),
    host("write_bytes", "(Str, Bytes)", Write, "creates or replaces a file"),
    host("append", "(Str, Str)", Write, "adds at the end of a file"),
    host("edit", "(Str, Str, Str)", Write, "edit(path, old, new): old has to be there exactly once"),
    host("edit_all", "(Str, Str, Str) -> Int", Write, "replaces every one, at least one; says how many"),
    host("patch", "(Str) -> Int", Write, "applies a unified diff; says how many files"),
    host("remove", "(Str)", Write, "deletes a file or an empty folder"),
    host("remove_all", "(Str) -> Int", Write, "deletes a folder with everything in it; says how many files"),
    host("rename", "(Str, Str)", Write, "moves a file or folder"),
    host("copy", "(Str, Str)", Write, "copies a file"),
    host("save", "()", Read, "writes all changes now, for a program that goes on: a later error does not take them back"),
    // Programs, network, environment
    host("exec", "(Str, [Str]) -> Out", Exec, "runs a program without a shell; an exit code other than 0 is an error"),
    host("try_exec", "(Str, [Str]) -> Out", Exec, "the same, and any exit code is fine"),
    host("exec_in", "(Str, [Str], Str) -> Out", Exec, "exec with this text as its input"),
    host("get", "(Str) -> Resp", Net, "HTTP GET; a status of 400 or more is an error"),
    host("post", "(Str, Str, {Str: Str}) -> Resp", Net, "HTTP POST with body and headers"),
    host("request", "(Str, Str, Str, {Str: Str}) -> Resp", Net, "request(\"PUT\", url, body, headers); any method, and any status is fine"),
    host("connect", "(Str) -> Tcp", Net, "a TCP connection: connect(\"example.com:80\")"),
    host(
        "listen",
        "(Str) -> Listener",
        Listen,
        "waits for TCP connections: listen(\"8080\") for this computer, \"0.0.0.0:8080\" for all, \"0\" for any free port",
    ),
    host("udp", "() -> Udp", Read, "sends packets with send_to, and receives the answers"),
    host("listen_udp", "(Str) -> Udp", Listen, "receives packets from everybody, at an address as in listen"),
    host("env", "(Str) -> Option<Str>", Env, "a variable of the environment"),
    host(
        "window",
        "(Str, Int, Int) -> Window",
        Window,
        "opens a window: window(title, width, height). while w.is_open() { draw; w.show(); }",
    ),
    host(
        "gamepad",
        "(Int) -> Option<Gamepad>",
        Window,
        "the gamepad 0 to 3, once in each frame: Gamepad {left right triggers held pressed}; None when it is not there",
    ),
    host("image", "(Int, Int, Bytes) -> Image", Read, "image(width, height, rgba): 4 bytes for each pixel, from the top"),
    host("picture", "(Bytes) -> Image", Read, "a picture from a PNG file: picture(read_bytes(\"hero.png\"))"),
    host("sound", "(Bytes) -> Sound", Read, "a sound from a WAV file: sound(read_bytes(\"shot.wav\"))"),
    host("tone", "(Str, Float, Float) -> Sound", Read, "tone(wave, hz, seconds) without a file: \"sine\", \"square\", \"noise\""),
    // Given by who runs it. They count as reading inside the project, which needs no declaration.
    host("args", "() -> [Str]", Read, "what stands after -- in: tanda FILE -- a b"),
    host("stdin", "() -> Str", Read, "the text that was piped in"),
    host("clock", "() -> Float", Read, "seconds on a clock that never goes back: take two and subtract, to measure"),
    host("wait", "(Float)", Read, "does nothing for this many seconds"),
    // Things that stay open, of every kind in `open.rs`. Who has one was allowed to open it, so using it needs no declaration.
    host("open.close", "(T)", Read, "closes it, for every copy; the end of the program closes all"),
    host("tcp.read", "(Tcp, Int) -> Bytes", Read, "what has come, at most this many bytes; empty at the end"),
    host("tcp.read_line", "(Tcp) -> Option<Str>", Read, "a line without its end; None when no more come"),
    host("tcp.write", "(Tcp, T)", Read, "sends all of a Str or Bytes"),
    host("tcp.wait", "(Tcp, Float) -> Bool", Read, "is there something to read, or the end, within this many seconds?"),
    host("tcp.wait_line", "(Tcp, Float) -> Bool", Read, "is there a whole line, or the end, within this many seconds?"),
    host("listener.accept", "(Listener) -> Tcp", Read, "waits for the next connection"),
    host("listener.wait", "(Listener, Float) -> Bool", Read, "is there a connection within this many seconds?"),
    host("listener.port", "(Listener) -> Int", Read, "its port, also when the system chose it"),
    host("udp.send_to", "(Udp, Str, T)", Net, "sends a Str or Bytes as one packet: u.send_to(\"example.com:53\", data)"),
    host("udp.receive", "(Udp) -> (Str, Bytes)", Read, "waits for a packet: who sent it, and what is in it"),
    host("udp.reply", "(Udp, Str, T)", Read, "sends a packet back to an address that receive gave"),
    host("udp.wait", "(Udp, Float) -> Bool", Read, "is there a packet within this many seconds?"),
    host("udp.port", "(Udp) -> Int", Read, "its port"),
    // Windows. Places are pixels of the canvas, from its left upper corner.
    host(
        "window.show",
        "(Window) -> Float",
        Read,
        "shows the canvas, waits for the next of 60 frames a second, and gives the seconds since the last one",
    ),
    host("window.is_open", "(Window) -> Bool", Read, "until its user or the program closes it"),
    host("window.held", "(Window, Str) -> Bool", Read, "is this key down: \"left\", \"a\", \"space\""),
    host("window.pressed", "(Window, Str) -> Bool", Read, "did this key go down since the last frame"),
    host("window.typed", "(Window) -> Str", Read, "the text that was typed since the last frame"),
    host("window.mouse", "(Window) -> (Float, Float)", Read, "where the mouse is"),
    host("window.wheel", "(Window) -> Float", Read, "turns of the wheel since the last frame, up is positive"),
    host("window.clicked", "(Window, Str) -> Bool", Read, "did this button go down since the last frame: \"left\", \"right\", \"middle\""),
    host("window.dragging", "(Window, Str) -> Bool", Read, "is this button of the mouse down"),
    host("window.clear", "(Window, Str)", Read, "one color everywhere: \"#ff8800\", \"red\""),
    host("window.rect", "(Window, Float, Float, Float, Float, Str)", Read, "w.rect(x, y, width, height, color)"),
    host(
        "window.round_rect",
        "(Window, Float, Float, Float, Float, Float, Str)",
        Read,
        "w.round_rect(x, y, width, height, radius, color): with round corners",
    ),
    host("window.circle", "(Window, Float, Float, Float, Str)", Read, "w.circle(x, y, radius, color), around x and y"),
    host("window.line", "(Window, Float, Float, Float, Float, Float, Str)", Read, "w.line(x1, y1, x2, y2, width, color)"),
    host("window.polygon", "(Window, [(Float, Float)], Str)", Read, "w.polygon(corners, color), filled"),
    host("window.text", "(Window, Float, Float, Float, Str, Str)", Read, "w.text(x, y, size, text, color)"),
    host("window.text_width", "(Window, Float, Str) -> Float", Read, "w.text_width(size, text): to put it in the middle"),
    host("window.image", "(Window, Image, Float, Float)", Read, "w.image(image, x, y)"),
    host(
        "window.sprite",
        "(Window, Image, (Float, Float, Float, Float), (Float, Float, Float, Float), Bool, Float)",
        Read,
        "w.sprite(image, part, place, flip, angle): a part of a picture in any size; both are (x, y, width, height). angle may be left out: radians, clockwise around the middle",
    ),
    host("window.camera", "(Window, Float, Float, Float)", Read, "w.camera(x, y, zoom): what is drawn next is seen from there; (0.0, 0.0, 1.0) ends it"),
    host("image.size", "(Image) -> (Int, Int)", Read, "width and height in pixels"),
    host("window.view", "(Window) -> (Float, Float, Float)", Read, "left, top and scale of the canvas in the window"),
    host("window.handle", "(Window) -> Ptr", Lib, "its number in the system, for a library that draws into it"),
    // 3D OpenGL windows. Reuse `needs window` / `--allow-window`.
    host("gl_open", "(Str, Int, Int) -> GlWindow", Window, "gl_open(title, width, height): opens a 3D OpenGL window"),
    host("gl_is_open", "(GlWindow) -> Bool", Read, "until its user or the program closes it"),
    host("gl_clear", "(GlWindow, Float, Float, Float)", Read, "gl_clear(w, r, g, b): clears the 3D frame, 0.0 to 1.0"),
    host("gl_camera", "(GlWindow, Float, Float, Float, Float, Float, Float, Float)", Read, "gl_camera(w, px, py, pz, tx, ty, tz, fov)"),
    host(
        "gl_cube",
        "(GlWindow, Float, Float, Float, Float, Float, Float, Float, Float, Float, Float)",
        Read,
        "gl_cube(w, x, y, z, rx, ry, rz, size, r, g, b)",
    ),
    host("gl_triangles", "(GlWindow, [(Float, Float, Float)], [(Float, Float, Float)])", Read, "gl_triangles(w, verts, colors)"),
    host(
        "gl_mesh",
        "([(Float, Float, Float)], [(Float, Float, Float)]) -> Mesh",
        Read,
        "gl_mesh(points, colors): triangles made once and drawn often",
    ),
    host(
        "gl_textured_mesh",
        "([(Float, Float, Float)], [(Float, Float)], Image) -> Mesh",
        Read,
        "gl_textured_mesh(points, uvs, image): a mesh with a picture on it, sides 1, 2, 4... to 1024; (0.0, 0.0) is left below",
    ),
    host(
        "gl_draw",
        "(GlWindow, Mesh, Float, Float, Float, Float, Float, Float, Float)",
        Read,
        "gl_draw(w, mesh, x, y, z, rx, ry, rz, size)",
    ),
    host(
        "gl_light",
        "(GlWindow, Float, Float, Float, Float)",
        Read,
        "gl_light(w, x, y, z, rest): the sun for meshes, and what is seen without it",
    ),
    host("gl_fog", "(GlWindow, Float, Float)", Read, "gl_fog(w, from, to): far meshes take the color of gl_clear"),
    host("gl_text", "(GlWindow, Float, Float, Float, Str, Str)", Read, "gl_text(w, x, y, size, text, color), in front of the scene"),
    host("gl_show", "(GlWindow) -> Float", Read, "renders and swaps the 3D frame, and gives seconds since the last one"),
    host("gl_key_held", "(GlWindow, Str) -> Bool", Read, "is this key down: \"left\", \"a\", \"space\""),
    host("gl_key_pressed", "(GlWindow, Str) -> Bool", Read, "did this key go down since the last frame"),
    host("gl_mouse", "(GlWindow) -> (Float, Float)", Read, "where the mouse is, in the places of gl_text"),
    host(
        "gl_look",
        "(GlWindow, Bool) -> (Float, Float)",
        Read,
        "in each frame: true holds the mouse in the window, unseen, and gives how far it went since the last one, to look around",
    ),
    host("gl_clicked", "(GlWindow, Str) -> Bool", Read, "did this button go down since the last frame: \"left\", \"right\", \"middle\""),
    host("gl_dragging", "(GlWindow, Str) -> Bool", Read, "is this button of the mouse down"),
    host("gl_close", "(GlWindow)", Read, "closes the 3D window"),
    // Databases. A parameter is `@name` in the SQL, and its value the field with this name. The last argument may be left out.
    host(
        "sqlite",
        "(Str) -> Db",
        Write,
        "opens a database in a file, and makes it when it is not there; \":memory:\" is one without a file",
    ),
    host(
        "postgres",
        "(Str) -> Db",
        Net,
        "connects to PostgreSQL, encrypted unless it is on this computer: postgres(\"postgres://user:password@host/database\")",
    ),
    host("db.query", "(Db, Str, P) -> [T]", Read, "every row: db.query::<User>(\"select * from users where age > @min\", {min: 18})"),
    host("db.one", "(Db, Str, P) -> Option<T>", Read, "the only row, or None; more than one is an error"),
    host(
        "db.run",
        "(Db, Str, P) -> Int",
        Read,
        "changes data and says how many rows; a list of records runs it once for each, all or none",
    ),
    host(
        "db.many",
        "(Db, Str, P) -> T",
        Read,
        "several statements at once: db.many::<([User], Option<Order>)>(\"select ...; select ...\")",
    ),
    host(
        "db.call",
        "(Db, Str, P) -> [T]",
        Read,
        "the rows of a stored procedure or function: db.call::<Move>(\"transfer\", {source: 1, target: 2})",
    ),
    host("db.insert", "(Db, Str, P) -> Int", Read, "writes one struct or a list of them into a table: db.insert(\"users\", user)"),
    host(
        "db.update",
        "(Db, Str, P, Str) -> Int",
        Read,
        "writes all fields where the key is the same: db.update(\"users\", user, \"id\"); says how many rows",
    ),
    host("db.migrate", "(Db, Str) -> [Str]", Read, "runs the files of SQL in a folder that this database does not have yet"),
    host("db.cursor", "(Db, Str, P) -> Cursor", Read, "rows one by one with next(), for more than fit in memory"),
    machine(
        "db.transaction",
        "(Db, fn(Db) -> T) -> T",
        "all or nothing: db.transaction(|tx| { tx.run(...); }); an error or Err rolls back",
    ),
    host("db.limit", "(Db, Float)", Read, "the most seconds that one statement may take"),
    host("cursor.next", "(Cursor) -> Option<T>", Read, "the next row: while let Some(u) = rows.next::<User>() { }"),
    // Sound. Only starting one takes a declaration. After its end everything with a `Playing` does nothing.
    host("sound.play", "(Sound, Float) -> Playing", Sound, "starts it with this volume, 1.0 as it was recorded, and does not wait"),
    host("sound.play_loop", "(Sound, Float) -> Playing", Sound, "the same, again and again until stop()"),
    host("playing.volume", "(Playing, Float)", Read, "from 0.0 to 10.0, while it plays"),
    host("playing.side", "(Playing, Float)", Read, "from -1.0, left, to 1.0, right"),
    host("playing.stop", "(Playing)", Read, "ends it"),
    host("playing.is_playing", "(Playing) -> Bool", Read, "until its end or stop()"),
    host("playing.finish", "(Playing)", Read, "waits until its end"),
    // Program
    machine("print", "(T)", "shows a line before the result"),
    machine("fail", "(Str) -> !", "stops with this message"),
    pure("min", "(T, T) -> T", "the smaller one"),
    pure("max", "(T, T) -> T", "the larger one"),
    pure("str", "(T) -> Str", "any value as text"),
    pure("now", "() -> Int", "seconds since 1970"),
    pure("date", "(Int) -> Str", "2026-01-31T10:00:00Z from seconds"),
    pure("path_join", "(Str, Str) -> Str", "joins with one /"),
    // Numbers
    pure("int.abs", "(Int) -> Int", "without its sign"),
    pure("int.pow", "(Int, Int) -> Int", "to a power"),
    pure("int.float", "(Int) -> Float", "as Float"),
    pure("int.bit_and", "(Int, Int) -> Int", "the bits that both have"),
    pure("int.bit_or", "(Int, Int) -> Int", "the bits that one of them has"),
    pure("int.bit_xor", "(Int, Int) -> Int", "the bits that only one of them has"),
    pure("int.bit_not", "(Int) -> Int", "every bit the other way"),
    pure("int.shl", "(Int, Int) -> Int", "shifts bits left, 0 to 63: x * 2^n, and an error when it does not fit"),
    pure("int.shr", "(Int, Int) -> Int", "shifts bits right, 0 to 63, and keeps the sign"),
    pure("int.wrapping_add", "(Int, Int) -> Int", "the lower 64 bits of the sum, for hashes"),
    pure("int.wrapping_mul", "(Int, Int) -> Int", "the lower 64 bits of the product, for hashes"),
    pure("int.bytes_be", "(Int, Int) -> Bytes", "n.bytes_be(size): in 1 to 8 bytes, big-endian; join Bytes with +"),
    pure("int.bytes_le", "(Int, Int) -> Bytes", "the same, little-endian"),
    pure("float.abs", "(Float) -> Float", "without its sign"),
    pure("float.sqrt", "(Float) -> Float", "square root"),
    pure("float.pow", "(Float, Float) -> Float", "to a power"),
    pure("float.sin", "(Float) -> Float", "sine of an angle in radians"),
    pure("float.cos", "(Float) -> Float", "cosine of an angle in radians"),
    pure("float.tan", "(Float) -> Float", "tangent of an angle in radians"),
    pure("float.atan2", "(Float, Float) -> Float", "y.atan2(x): the angle of the point (x, y) in radians, from -pi to pi"),
    pure("float.ln", "(Float) -> Float", "natural logarithm"),
    pure("float.log2", "(Float) -> Float", "logarithm with base 2"),
    pure("float.log10", "(Float) -> Float", "logarithm with base 10"),
    pure("float.exp", "(Float) -> Float", "e to this power"),
    pure("float.bytes_be", "(Float, Int) -> Bytes", "x.bytes_be(size): in 4 or 8 bytes, big-endian"),
    pure("float.bytes_le", "(Float, Int) -> Bytes", "the same, little-endian"),
    pure("float.floor", "(Float) -> Int", "down"),
    pure("float.ceil", "(Float) -> Int", "up"),
    pure("float.round", "(Float) -> Int", "to the nearest, half away from 0"),
    pure("float.fixed", "(Float, Int) -> Str", "with this many decimals"),
    // Text. Positions count characters.
    pure("str.len", "(Str) -> Int", "characters"),
    pure("str.is_empty", "(Str) -> Bool", ""),
    pure("str.lines", "(Str) -> [Str]", "without line ends"),
    pure("str.words", "(Str) -> [Str]", "split at spaces"),
    pure("str.chars", "(Str) -> [Str]", ""),
    pure("str.split", "(Str, Str) -> [Str]", ""),
    pure("str.split_once", "(Str, Str) -> Option<(Str, Str)>", ""),
    pure("str.trim", "(Str) -> Str", ""),
    pure("str.trim_start", "(Str) -> Str", ""),
    pure("str.trim_end", "(Str) -> Str", ""),
    pure("str.strip_prefix", "(Str, Str) -> Option<Str>", ""),
    pure("str.strip_suffix", "(Str, Str) -> Option<Str>", ""),
    pure("str.upper", "(Str) -> Str", ""),
    pure("str.lower", "(Str) -> Str", ""),
    pure("str.contains", "(Str, Str) -> Bool", ""),
    pure("str.starts_with", "(Str, Str) -> Bool", ""),
    pure("str.ends_with", "(Str, Str) -> Bool", ""),
    pure("str.find", "(Str, Str) -> Option<Int>", "position of the first one"),
    pure("str.replace", "(Str, Str, Str) -> Str", "every one"),
    pure("str.repeat", "(Str, Int) -> Str", ""),
    pure("str.int", "(Str) -> Int", "error when it is not a whole number"),
    pure("str.float", "(Str) -> Float", "error when it is not a number"),
    pure("str.matches", "(Str, Str) -> Bool", "fits a regex somewhere"),
    pure("str.captures", "(Str, Str) -> Option<[Str]>", "first fit of a regex: all of it, then its groups"),
    pure("str.find_all", "(Str, Str) -> [Str]", "every fit of a regex"),
    pure("str.replace_re", "(Str, Str, Str) -> Str", "regex, and $1 in the new text"),
    pure("str.bytes", "(Str) -> Bytes", "as UTF-8"),
    pure("bytes.len", "(Bytes) -> Int", ""),
    pure("bytes.text", "(Bytes) -> Str", "error when it is not UTF-8"),
    pure("bytes.sha256", "(Bytes) -> Str", "in hex"),
    pure("bytes.base64", "(Bytes) -> Str", ""),
    pure("bytes.get", "(Bytes, Int) -> Option<Int>", "one byte, 0 to 255"),
    pure("bytes.list", "(Bytes) -> [Int]", "every byte, 0 to 255"),
    pure("bytes.hex", "(Bytes) -> Str", "2 characters for each byte"),
    pure("bytes.int_be", "(Bytes, Int, Int) -> Int", "b.int_be(at, size): the number without a sign in 1 to 8 bytes, big-endian"),
    pure("bytes.int_le", "(Bytes, Int, Int) -> Int", "the same, little-endian"),
    pure("bytes.float_be", "(Bytes, Int, Int) -> Float", "b.float_be(at, size): the Float in 4 or 8 bytes, big-endian"),
    pure("bytes.float_le", "(Bytes, Int, Int) -> Float", "the same, little-endian"),
    pure("str.sha256", "(Str) -> Str", "in hex"),
    pure("str.base64", "(Str) -> Str", ""),
    pure("str.unbase64", "(Str) -> Bytes", ""),
    pure("str.url_encode", "(Str) -> Str", "one part of an address: \"a b&c\" is \"a%20b%26c\""),
    pure("str.unhex", "(Str) -> Bytes", "from 2 hex digits for each byte"),
    // Data. T is what was asked for: text.json::<[Row]>(). Without it, Json.
    pure("str.json", "(Str) -> T", "reads JSON; a missing or extra kind of value is an error with its path"),
    pure("str.jsonl", "(Str) -> [T]", "reads JSON, one value per line"),
    pure("str.yaml", "(Str) -> T", "reads YAML"),
    pure("str.toml", "(Str) -> T", "reads TOML"),
    pure("str.obj", "(Str) -> Obj", "reads an OBJ model: Obj {points materials uvs}, 3 points and one material name for each triangle"),
    pure("str.csv", "(Str) -> [T]", "reads CSV with a header; without T every field is text"),
    pure("to_json", "(T) -> Str", "compact JSON"),
    pure("to_json_pretty", "(T) -> Str", "JSON with 2 spaces"),
    pure("to_yaml", "(T) -> Str", ""),
    pure("list.csv", "([T]) -> Str", "CSV with a header, from records or maps"),
    pure("json.get", "(Json, Str) -> Option<Json>", "a field, if it is there and not null"),
    pure("json.has", "(Json, Str) -> Bool", ""),
    pure("json.keys", "(Json) -> [Str]", ""),
    pure("json.list", "(Json) -> [Json]", "error when it is not a list"),
    pure("json.str", "(Json) -> Str", "error when it is not text"),
    pure("json.int", "(Json) -> Int", "error when it is not a whole number"),
    pure("json.float", "(Json) -> Float", "error when it is not a number"),
    pure("json.bool", "(Json) -> Bool", "error when it is not true or false"),
    pure("json.is_null", "(Json) -> Bool", ""),
    pure("json.to", "(Json) -> T", "as this type: j.to::<Row>()"),
    pure("json.set", "(mut Json, Str, Json)", "adds or replaces a field"),
    pure("json.remove", "(mut Json, Str) -> Bool", "says if it was there"),
    // Lists
    pure("list.len", "([T]) -> Int", ""),
    pure("list.is_empty", "([T]) -> Bool", ""),
    pure("list.first", "([T]) -> Option<T>", ""),
    pure("list.last", "([T]) -> Option<T>", ""),
    pure("list.get", "([T], Int) -> Option<T>", ""),
    pure("list.contains", "([T], T) -> Bool", ""),
    pure("list.index_of", "([T], T) -> Option<Int>", ""),
    pure("list.take", "([T], Int) -> [T]", ""),
    pure("list.skip", "([T], Int) -> [T]", ""),
    pure("list.rev", "([T]) -> [T]", ""),
    pure("list.sort", "([T]) -> [T]", "a sorted copy"),
    pure("list.unique", "([T]) -> [T]", "keeps the first of each"),
    pure("list.flatten", "([[T]]) -> [T]", ""),
    pure("list.bytes", "([Int]) -> Bytes", "each 0 to 255"),
    pure("list.join", "([Str], Str) -> Str", ""),
    pure("list.sum", "([T]) -> T", "of Int or Float"),
    pure("list.min", "([T]) -> Option<T>", ""),
    pure("list.max", "([T]) -> Option<T>", ""),
    pure("list.zip", "([T], [U]) -> [(T, U)]", ""),
    pure("list.enumerate", "([T]) -> [(Int, T)]", ""),
    pure("list.chunks", "([T], Int) -> [[T]]", ""),
    pure("list.to_map", "([(K, V)]) -> {K: V}", ""),
    pure("list.push", "(mut [T], T)", ""),
    pure("list.pop", "(mut [T]) -> Option<T>", ""),
    pure("list.insert", "(mut [T], Int, T)", ""),
    pure("list.remove", "(mut [T], Int) -> T", "at a position"),
    pure("list.extend", "(mut [T], [T])", ""),
    machine("list.map", "([T], fn(T) -> U) -> [U]", ""),
    machine("list.par_map", "([T], fn(T) -> U) -> [U]", "map with several at once, in the same order"),
    machine("list.filter", "([T], fn(T) -> Bool) -> [T]", ""),
    machine("list.filter_map", "([T], fn(T) -> Option<U>) -> [U]", ""),
    machine("list.flat_map", "([T], fn(T) -> [U]) -> [U]", ""),
    machine("list.each", "([T], fn(T) -> U)", ""),
    machine("list.fold", "([T], U, fn(U, T) -> U) -> U", ""),
    machine("list.any", "([T], fn(T) -> Bool) -> Bool", ""),
    machine("list.all", "([T], fn(T) -> Bool) -> Bool", ""),
    machine("list.find", "([T], fn(T) -> Bool) -> Option<T>", ""),
    machine("list.position", "([T], fn(T) -> Bool) -> Option<Int>", ""),
    machine("list.count", "([T], fn(T) -> Bool) -> Int", ""),
    machine("list.sort_by", "([T], fn(T) -> U) -> [T]", "sorted by a key; equal ones keep their order"),
    machine("list.min_by", "([T], fn(T) -> U) -> Option<T>", ""),
    machine("list.max_by", "([T], fn(T) -> U) -> Option<T>", ""),
    machine("list.group_by", "([T], fn(T) -> K) -> {K: [T]}", ""),
    machine("list.partition", "([T], fn(T) -> Bool) -> ([T], [T])", ""),
    // Maps
    pure("map.len", "({K: V}) -> Int", ""),
    pure("map.is_empty", "({K: V}) -> Bool", ""),
    pure("map.get", "({K: V}, K) -> Option<V>", ""),
    pure("map.has", "({K: V}, K) -> Bool", ""),
    pure("map.keys", "({K: V}) -> [K]", ""),
    pure("map.values", "({K: V}) -> [V]", ""),
    pure("map.pairs", "({K: V}) -> [(K, V)]", ""),
    pure("map.insert", "(mut {K: V}, K, V)", ""),
    pure("map.remove", "(mut {K: V}, K) -> Option<V>", ""),
    // Option and Result
    pure("option.is_some", "(Option<T>) -> Bool", ""),
    pure("option.is_none", "(Option<T>) -> Bool", ""),
    pure("option.or", "(Option<T>, T) -> T", "the value, or this one"),
    pure("option.expect", "(Option<T>, Str) -> T", "stops with this message when it is empty"),
    pure("option.ok_or", "(Option<T>, E) -> Result<T, E>", ""),
    machine("option.map", "(Option<T>, fn(T) -> U) -> Option<U>", ""),
    machine("option.and_then", "(Option<T>, fn(T) -> Option<U>) -> Option<U>", ""),
    pure("result.is_ok", "(Result<T, E>) -> Bool", ""),
    pure("result.is_err", "(Result<T, E>) -> Bool", ""),
    pure("result.or", "(Result<T, E>, T) -> T", "the value, or this one"),
    pure("result.ok", "(Result<T, E>) -> Option<T>", ""),
    pure("result.err", "(Result<T, E>) -> Option<E>", ""),
    machine("result.map", "(Result<T, E>, fn(T) -> U) -> Result<U, E>", ""),
    // One value for everybody
    machine("shared", "(T) -> Shared<T>", "a place that all who have it read and change together, such as the state of a server"),
    machine("shared.get", "(Shared<T>) -> T", "its value now"),
    machine("shared.set", "(Shared<T>, T)", "gives it another value"),
    machine("shared.update", "(Shared<T>, fn(T) -> T) -> T", "makes the new value from the old one; nobody comes between"),
    machine("shared.change", "(Shared<T>, fn(T) -> (T, U)) -> U", "the same, and gives back something else beside the new value"),
    machine("shared.push", "(Shared<[T]>, T)", "adds at the end of the list that is inside"),
    machine("shared.put", "(Shared<{K: V}>, K, V)", "one key of the map that is inside"),
    machine("shared.find", "(Shared<{K: V}>, K) -> Option<V>", "what is under this key"),
    machine("shared.remove", "(Shared<{K: V}>, K) -> Option<V>", "takes one key out"),
    machine(
        "shared.update_at",
        "(Shared<{K: V}>, K, V, fn(V) -> V) -> V",
        "update for one key: hits.update_at(ip, 0, |n| n + 1) begins with 0 when there is none",
    ),
    // Web and services
    machine("web_serve", "(Str)", "serves annotated HTTP and WebSocket routes on addr"),
    machine(
        "web_ask",
        "(Str, Str, T, {Str: Str}) -> HttpResponse",
        "web_ask(\"GET\", \"/path\", body, headers): what the routes of this program answer, without a port",
    ),
    machine("web_use", "(T)", "in a test: this value in the place of the service with its type, for every web_ask after it"),
    machine("web_tick", "(Int)", "in a test: runs the jobs of @every that are due in this many seconds, without waiting"),
    machine(
        "openapi",
        "(Str, Str) -> Json",
        "openapi(\"Shop\", \"1.0\"): the routes of this program, their types and rules, as OpenAPI 3.1",
    ),
    machine("mistakes", "(T) -> {Str: Str}", "what does not fit the rules of a struct, such as @min(1), by the name of the field"),
    machine("ws.recv", "(WebSocket) -> Option<Str>", "next WebSocket text message, or None on close"),
    machine("ws.send", "(WebSocket, Str)", "sends a WebSocket text message"),
    machine("ws.join", "(WebSocket, Str)", "joins a broadcast room"),
    machine("ws.leave", "(WebSocket, Str)", "leaves a broadcast room"),
    machine("ws.broadcast", "(WebSocket, Str, Str)", "sends a text message to every client in a room"),
    machine("ws.close", "(WebSocket)", "sends a close frame and closes the WebSocket"),
    pure("http_json", "(Int, T) -> HttpResponse", "JSON HTTP response"),
    pure("http_text", "(Int, Str) -> HttpResponse", "text HTTP response"),
    pure("http_html", "(Int, Str) -> HttpResponse", "HTML HTTP response"),
    pure("http_page", "(Str, HtmlNode) -> HttpResponse", "full HTML document with progressive enhancement"),
    pure("http_response", "(Int, Str, {Str: Str}) -> HttpResponse", "HTTP response with headers"),
    pure("el", "(Str, {Str: Str}, [HtmlNode]) -> HtmlNode", "HTML element node"),
    pure("text", "(Str) -> HtmlNode", "HTML-escaped text node"),
    pure("fragment", "([HtmlNode]) -> HtmlNode", "group of HTML nodes"),
    pure("render_html", "(HtmlNode) -> Str", "renders HTML node to string"),
    pure("form", "(T) -> Form", "the fields of a record as the texts of a form, without errors"),
    host("http_file", "(Str, Str) -> HttpResponse", Read, "a file of a folder: http_file(\"public\", path); 404 when it is not there"),
    pure("http_cors", "(HttpResponse, Str) -> HttpResponse", "adds CORS headers for origin"),
    pure("mime_type", "(Str) -> Str", "MIME content type for a file path"),
    pure("http_cookies", "(HttpRequest) -> {Str: Str}", "the cookies that the browser sent"),
    pure("http_bearer", "(HttpRequest) -> Option<Str>", "the token of the header Authorization: Bearer ..."),
    pure(
        "http_set_cookie",
        "(HttpResponse, Str, Str, Int) -> HttpResponse",
        "res.http_set_cookie(name, value, seconds): HttpOnly, Secure and SameSite=Lax; 0 seconds takes it away",
    ),
    machine(
        "later",
        "(fn() -> HtmlNode, HtmlNode) -> HtmlNode",
        "a part of a page that takes time: a visitor sees the second one until the first is ready, while the rest is there",
    ),
    machine(
        "html_cached",
        "(Str, Float, fn() -> HtmlNode) -> HtmlNode",
        "makes a part of a page and keeps it under this key for so many seconds",
    ),
    machine("html_forget", "(Str)", "takes the part with this key out of what html_cached keeps"),
    machine("web_allow_origin", "(Str)", "lets pages of this other site call the server: web_allow_origin(\"https://app.example.com\")"),
    // Protecting users. Nobody but the server knows these values, so they come from the host.
    host("random_token", "() -> Str", Read, "43 letters and digits that nobody can guess, for keys and links"),
    host("random_bytes", "(Int) -> Bytes", Read, "so many random bytes, for keys"),
    host("password_hash", "(Str) -> Str", Read, "what to keep in place of a password: Argon2id with a new salt"),
    host("password_check", "(Str, Str) -> Bool", Read, "password_check(password, kept); with \"\" as kept it says no after the same time"),
    host("hmac_sha256", "(Str, Str) -> Str", Read, "hmac_sha256(key, text): proves in hex that who wrote the text has the key"),
    host("same_secret", "(Str, Str) -> Bool", Read, "compares two secrets without telling by its time where they differ"),
    host(
        "session_start",
        "(HttpRequest, HttpResponse, {Str: Str}, Int) -> HttpResponse",
        Read,
        "signs in: session_start(req, res, {\"user\": id}, seconds) keeps the map until nobody uses it for so long",
    ),
    host("session", "(HttpRequest) -> Option<{Str: Str}>", Read, "the map that session_start kept for this visitor"),
    host("session_end", "(HttpRequest, HttpResponse) -> HttpResponse", Read, "signs out, on the server and in the browser"),
    host(
        "session_file",
        "(Str)",
        Write,
        "session_file(\".sessions\"): keeps the sessions of session_start in this file too, so a restart signs nobody out",
    ),
    host(
        "jwt_sign",
        "(T, Str, Int) -> Str",
        Read,
        "jwt_sign(claims, key, seconds): a signed token (JWT, HS256). The claims are a map or a struct with iss and aud",
    ),
    host(
        "jwt_check",
        "(Str, [Str], Str, Str) -> Result<Json, Str>",
        Read,
        "jwt_check(token, [key, old_key], iss, aud): the claims of a token of jwt_sign, or why it does not count",
    ),
    host(
        "jwt_from",
        "(Str, Str, Str, Str) -> Result<Json, Str>",
        Net,
        "jwt_from(token, jwks_url, iss, aud): the same for a token that another service signed, by its public keys",
    ),
    host("refresh_start", "({Str: Str}, Int) -> Str", Read, "a token that gets a new one: refresh_start({\"user\": id}, seconds)"),
    host(
        "refresh_next",
        "(Str) -> Option<(Str, {Str: Str})>",
        Read,
        "the next token and the map, once for each token; one that comes back a second time ends its sign-in",
    ),
    host("refresh_end", "(Str) -> Bool", Read, "ends the sign-in of this token; was there one?"),
    host(
        "oidc_start",
        "(Str, Str, Str, Str) -> HttpResponse",
        Net,
        "sends a visitor to sign in with another service: oidc_start(issuer, client_id, \"https://my.site/back\", \"email\")",
    ),
    host(
        "oidc_finish",
        "(HttpRequest, Str) -> Result<Json, Str>",
        Net,
        "oidc_finish(req, client_secret) where they come back: who they are (sub, email ...), or why not",
    ),
    host("rate_limit", "(Str, Int, Int) -> Bool", Read, "rate_limit(key, times, seconds): may this be done once more?"),
    // For who runs the program
    host("log_debug", "(Str)", Read, "a line with time and level on standard error, left out unless log_level(\"debug\")"),
    host("log_info", "(Str)", Read, "a line with time and level on standard error"),
    host("log_warn", "(Str)", Read, "the same, as a warning"),
    host("log_error", "(Str)", Read, "the same, as an error"),
    host("log_level", "(Str)", Read, "leaves out lines below debug, info, warn or error; off leaves out all"),
    // What a view does with its values, by the place where they stand. No program can write these names: see `is_inner`.
    pure("html.value", "(T) -> Str", "between tags"),
    pure("html.part", "(T) -> Str", "in the quotes of an attribute, beside other text"),
    pure("html.attr", "(Str, T) -> Str", "a whole attribute, or nothing for None and false"),
    pure("html.attr_url", "(Str, T) -> Str", "a whole attribute that leads somewhere"),
    pure("html.attr_css", "(Str, T) -> Str", "a whole style"),
    pure("html.url", "(T) -> Str", "the beginning of an address"),
    pure("html.url_part", "(T) -> Str", "one part of an address"),
    pure("html.css", "(T) -> Str", "one value of a style"),
    pure("html.data", "(T) -> Str", "JSON between script tags"),
    pure("html.node", "(Str) -> HtmlNode", "the text that a view has made"),
    machine("service_run", "(Str, fn() -> Bool)", "runs service loop until false or stop"),
];

/// Capability modules accepted by `import`.
pub const MODULES: &[&str] = &["web", "socket", "service", "window", "audio", "gl", "ffi", "fs", "http", "json", "csv", "time"];

/// What a call of a builtin costs in steps. SPEC.md, section 7, says what the weight of a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cost {
    /// Nothing: it looks at one place, or changes one place
    Free,
    /// The weight of its arguments and of its result, without the place that it changes
    Data,
    /// The same, and the weight that the place had, because everything behind it moves
    Place,
}

/// Every builtin of Option and Result is free too.
const FREE: &[&str] = &[
    "str.is_empty",
    "bytes.len",
    "bytes.get",
    "bytes.int_be",
    "bytes.int_le",
    "bytes.float_be",
    "bytes.float_le",
    "json.get",
    "json.has",
    "json.list",
    "json.str",
    "json.int",
    "json.float",
    "json.bool",
    "json.is_null",
    "json.set",
    "list.len",
    "list.is_empty",
    "list.first",
    "list.last",
    "list.get",
    "list.push",
    "list.pop",
    "map.len",
    "map.is_empty",
    "map.get",
    "map.has",
    "map.insert",
];
const MOVES: &[&str] = &["json.remove", "list.insert", "list.remove", "map.remove"];

/// The cost of the builtin with this name. The ones that are given a function (`Run::Machine`) have rules of their own.
pub fn cost(name: &str) -> Cost {
    if name.starts_with("option.") || name.starts_with("result.") || FREE.contains(&name) {
        Cost::Free
    } else if MOVES.contains(&name) {
        Cost::Place
    } else {
        Cost::Data
    }
}

/// These cut or read one text or one Bytes, so how many values come out is up to whoever made it, and that may be somebody else.
const CUTS: &[&str] = &[
    "str.lines",
    "str.words",
    "str.chars",
    "str.split",
    "str.find_all",
    "str.json",
    "str.jsonl",
    "str.yaml",
    "str.toml",
    "str.csv",
    "bytes.list",
];

/// Whether too many values in the result are a mistake of the text, which `try` catches, and not a limit of the run. The library and the
/// machine have a limit each, and both ask here.
pub fn cuts(name: &str) -> bool {
    CUTS.contains(&name)
}

/// The error for a list or map with more values than `limit` in the result of the builtin with this name.
pub fn too_many(name: &str, limit: usize) -> Error {
    Error::new(if cuts(name) { "R004" } else { "R009" }, format!("a list of more than {limit} values"))
}

/// Names that agents bring from Rust, Python and JavaScript, and what they mean here. The checker accepts them silently.
pub const SAME: &[(&str, &str)] = &[
    ("length", "len"),
    ("size", "len"),
    ("count", "len"),
    ("to_uppercase", "upper"),
    ("to_lowercase", "lower"),
    ("toUpperCase", "upper"),
    ("toLowerCase", "lower"),
    ("startsWith", "starts_with"),
    ("startswith", "starts_with"),
    ("endsWith", "ends_with"),
    ("endswith", "ends_with"),
    ("strip", "trim"),
    ("includes", "contains"),
    ("contains_key", "has"),
    ("unwrap_or", "or"),
    ("reverse", "rev"),
    ("reversed", "rev"),
    ("sorted", "sort"),
    ("dedup", "unique"),
    ("forEach", "each"),
    ("for_each", "each"),
    ("reduce", "fold"),
    ("flatMap", "flat_map"),
    ("indexOf", "index_of"),
    ("append", "push"),
    ("entries", "pairs"),
    ("items", "pairs"),
    ("split_whitespace", "words"),
    ("sort_by_key", "sort_by"),
    ("sleep", "wait"),
    ("bitand", "bit_and"),
    ("bitor", "bit_or"),
    ("bitxor", "bit_xor"),
];

/// Is the last argument of this builtin one that may be left out, as the parameters of SQL that has none?
pub fn may_lack_last(name: &str) -> bool {
    matches!(name, "db.query" | "db.one" | "db.run" | "db.many" | "db.cursor" | "db.call" | "window.sprite")
}

/// Methods of Rust that do nothing here, because values are copied when needed: `xs.iter().map(f).collect()` is `xs.map(f)`.
pub const NOTHING: &[&str] =
    &["iter", "into_iter", "iter_mut", "collect", "clone", "cloned", "copied", "to_vec", "to_owned", "as_str", "to_string_lossy"];

/// Builtins that only the compiler calls, for the files of views. They are in no list for people.
pub fn is_inner(name: &str) -> bool {
    name.starts_with("html.")
}

pub fn find(name: &str) -> Option<(u16, &'static Builtin)> {
    ALL.iter().position(|b| b.name == name).map(|i| (i as u16, &ALL[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::signature;
    use std::collections::HashSet;

    #[test]
    fn table_is_sound() {
        let mut seen = HashSet::new();
        for b in ALL {
            assert!(seen.insert(b.name), "{} is there twice", b.name);
            let s = signature(b.sig);
            assert_eq!(b.run == Run::Host, b.effect != None, "{}", b.name);
            let calls = s.params.iter().any(|p| matches!(p, crate::Type::Fn(..)));
            assert!(!calls || b.run == Run::Machine, "{} calls a function", b.name);
        }
        for name in FREE.iter().chain(MOVES) {
            assert!(seen.contains(name), "{name} has a cost and is not there");
        }
        for name in CUTS {
            let b = ALL.iter().find(|b| b.name == *name).unwrap_or_else(|| panic!("{name} is not there"));
            assert!(b.run == Run::Pure && signature(b.sig).params.len() <= 2, "{name}");
        }
        for (_, name) in SAME {
            assert!(ALL.iter().any(|b| b.name.rsplit('.').next() == Some(*name)), "{name}");
        }
    }
}
