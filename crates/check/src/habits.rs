//! Names of other languages that are not another name of a builtin: what to write here instead. `builtins::SAME` holds those that are.
use tanda_core::Type;

/// What is said about a method that is not there, and the method that does the same with the same arguments, when there is one.
pub type Hint = (&'static str, Option<&'static str>);

fn say(text: &'static str) -> Option<Hint> {
    Some((text, None))
}

fn rename(to: &'static str) -> Option<Hint> {
    Some(("", Some(to)))
}

/// `value.word(...)` with `args` arguments, where the value is of this type.
pub fn method(ty: &Type, word: &str, args: usize) -> Option<Hint> {
    match ty {
        Type::Str => text(word, args),
        Type::List(item) if matches!(**item, Type::List(_)) && word == "flat" => rename("flatten"),
        Type::List(item) => list(word, **item == Type::Float),
        // A Range does not change.
        Type::Range => list(word, false).filter(|(_, same)| !matches!(same, Some("push" | "pop"))),
        Type::Map(..) => map(word),
        Type::Int => int(word),
        Type::Float => float(word),
        Type::Option(_) | Type::Result(..) => match word {
            "map_or" | "map_or_else" => say("write .map(f).or(value)"),
            "value" | "get" => say("write .or(value), ? or match"),
            _ => None,
        },
        _ => None,
    }
}

fn text(word: &str, args: usize) -> Option<Hint> {
    match word {
        "parse_int" | "parseInt" | "to_int" | "toInt" | "to_i" => rename("int"),
        "parse_float" | "parseFloat" | "to_float" | "to_f64" => rename("float"),
        "replaceAll" | "replace_all" => rename("replace"),
        "splitlines" => rename("lines"),
        "lstrip" | "trim_left" | "trimLeft" => rename("trim_start"),
        "rstrip" | "trim_right" | "trimRight" => rename("trim_end"),
        "as_bytes" | "to_bytes" | "encode" => rename("bytes"),
        "substring" | "substr" | "slice" => say("write x[a..b], which counts characters"),
        "charAt" | "char_at" | "at" | "nth" => say("write s[i..i+1], or s.chars().get(i) for an Option"),
        "get" if args == 1 => say("write s[i..i+1], or s.chars().get(i) for an Option"),
        "count" if args == 1 => say("write s.split(x).len() - 1 to count how often x is in it"),
        "rfind" | "lastIndexOf" | "rindex" => say("there is no search from the end: use s.split(x) or s.find_all(regex)"),
        "reverse" | "reversed" | "rev" => say("write s.chars().rev().join(\"\")"),
        "sort" | "sorted" => say("write s.chars().sort().join(\"\")"),
        "first" => say("write s.chars().first()"),
        "last" => say("write s.chars().last()"),
        "padStart" | "pad_start" | "pad_left" | "rjust" => say("write f\"{s:>8}\" for a width of 8"),
        "padEnd" | "pad_end" | "pad_right" | "ljust" => say("write f\"{s:<8}\" for a width of 8"),
        "zfill" => say("write f\"{n:08}\" with the number itself"),
        "isdigit" | "is_digit" | "is_numeric" | "isnumeric" => say("write s.matches(r\"^[0-9]+$\")"),
        "isalpha" | "is_alphabetic" => say("write s.matches(r\"^\\p{L}+$\")"),
        "isspace" | "is_whitespace" => say("write s.matches(r\"^\\s+$\")"),
        "capitalize" => say("write s[0..1].upper() + s[1..] for a text that is not empty"),
        "ord" | "charCodeAt" | "codePointAt" | "code_at" => say("s.bytes().get(i) is a byte of it, and no number stands for a character"),
        "concat" => say("write a + b"),
        "format" => say("write f\"{a} and {b}\""),
        "match" => say("write s.matches(regex) or s.captures(regex)"),
        "join" => say("the list comes first: list.join(separator)"),
        _ => None,
    }
}

fn list(word: &str, floats: bool) -> Option<Hint> {
    match word {
        "push_back" | "add" => rename("push"),
        "pop_back" => rename("pop"),
        "max_by_key" => rename("max_by"),
        "min_by_key" => rename("min_by"),
        "find_index" | "findIndex" => rename("position"),
        "every" => rename("all"),
        "some" => rename("any"),
        "select" | "where" => rename("filter"),
        "distinct" | "uniq" => rename("unique"),
        "drop" => rename("skip"),
        "limit" => rename("take"),
        "nth" => rename("get"),
        "head" => rename("first"),
        "include" => rename("contains"),
        "containsKey" | "has_key" | "has" => say("a value is looked for with .contains(x)"),
        "push_front" | "unshift" => say("write x.insert(0, value)"),
        "shift" => say("write x.remove(0)"),
        "splice" | "slice" | "subList" | "sublist" => say("write x[a..b]"),
        "concat" | "chain" => say("write a + b"),
        "sort_desc" => say("write xs.sort().rev()"),
        "avg" | "average" | "mean" if floats => say("write xs.sum() / xs.len().float()"),
        "avg" | "average" | "mean" => say("write xs.sum().float() / xs.len().float()"),
        "product" => say("write xs.fold(1, |a, x| a * x)"),
        "sum_by" => say("write xs.map(f).sum()"),
        "tail" => say("write xs.skip(1)"),
        "window" | "windows" => say("write (0..xs.len() - 1).map(|i| xs[i..i+2]) for the neighbours"),
        "step_by" => say("write xs.enumerate().filter(|(i, x)| i % step == 0)"),
        "clear" => say("write x = [] for a `let mut x`"),
        "truncate" => say("write x = x.take(n) for a `let mut x`"),
        "swap" => say("write let t = x[i]; x[i] = x[j]; x[j] = t;"),
        "copy" => say("a copy is made when one is needed: write the value itself"),
        "set" | "put" => say("write x[i] = value"),
        "to_set" => say("write .unique()"),
        "is_sorted" => say("write xs == xs.sort()"),
        "rfind" | "last_index_of" | "lastIndexOf" => say("xs.rev() is searched from the end"),
        _ => None,
    }
}

fn map(word: &str) -> Option<Hint> {
    match word {
        "contains" | "includes" | "containsKey" | "has_key" | "hasOwnProperty" => rename("has"),
        "delete" => rename("remove"),
        "set" | "put" => say("write m[k] = v for a `let mut m`"),
        "contains_value" | "containsValue" => say("write m.values().contains(v)"),
        "clear" => say("write m = {:} for a `let mut m`"),
        "update" | "merge" | "extend" => say("write for (k, v) in other { m[k] = v; }"),
        "getOrDefault" | "get_or" | "get_or_default" | "get_or_insert" => say("write m.get(k).or(value)"),
        "sum" | "min" | "max" | "sorted" | "first" | "last" => say("write .keys() or .values() before it"),
        _ => None,
    }
}

fn int(word: &str) -> Option<Hint> {
    match word {
        "to_float" | "toFloat" | "to_f64" | "as_float" | "to_double" => rename("float"),
        "toString" | "to_str" => rename("str"),
        "int" | "to_int" => say("it is an Int already"),
        "clamp" => say("write x.max(low).min(high)"),
        "is_even" => say("write x % 2 == 0"),
        "is_odd" => say("write x % 2 != 0"),
        "is_positive" => say("write x > 0"),
        "is_negative" => say("write x < 0"),
        "sign" | "signum" => say("write if x > 0 { 1 } else if x < 0 { -1 } else { 0 }"),
        "mod" | "rem_euclid" => say("write (x % n + n) % n for a remainder that is not negative"),
        "powf" => say("write x.float().pow(y)"),
        "hex" | "to_hex" => say("write f\"{n:x}\""),
        "times" => say("write for i in 0..n { }"),
        _ => None,
    }
}

fn float(word: &str) -> Option<Hint> {
    match word {
        "toString" | "to_str" => rename("str"),
        "int" | "to_int" | "as_int" | "trunc" => say("write x.floor(), x.ceil() or x.round(), which give an Int"),
        "clamp" => say("write x.max(low).min(high)"),
        "is_nan" | "isnan" | "isNaN" => say("write x != x"),
        "to_radians" => say("write x * 3.141592653589793 / 180.0"),
        "to_degrees" => say("write x * 180.0 / 3.141592653589793"),
        "format" | "to_fixed" => say("write x.fixed(2) or f\"{x:.2}\""),
        "sign" | "signum" => say("write if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }"),
        _ => None,
    }
}

/// A function that is not there, by its name.
pub fn function(name: &str) -> Option<&'static str> {
    Some(match name {
        "exit" | "quit" => "the program ends after its last line, and fail(\"why\") stops it with an error",
        "input" | "read_line" | "readline" => "stdin() is the text that was piped in, and args() are the arguments",
        "open" | "read_file" | "readFile" => "read(path) gives the text of a file",
        "write_file" | "writeFile" => "write(path, text) writes a file",
        "listdir" | "list_dir" | "readdir" | "glob" => "files(\"folder/*\") gives the files",
        "fetch" | "http_get" => "get(url) asks for an address",
        "getenv" => "env(\"X\") gives a variable of the environment",
        "random" | "rand" | "randint" | "random_int" | "randrange" => "there is no source of random numbers yet",
        "chr" => "[65].bytes().text() is the text of a byte",
        "ord" => "s.bytes().get(0) is the first byte of a text",
        "list" => "s.chars() gives the characters of a text",
        "range" => "a range is written 0..n",
        _ => return None,
    })
}

/// A name that is not there, when it is one that another language brings along.
pub fn name(name: &str) -> Option<&'static str> {
    Some(match name {
        "PI" | "pi" => "there is no constant for it: write const PI: Float = 3.141592653589793",
        "Math" | "math" => "there is no Math: its functions are methods, as in x.sqrt(), x.floor() and x.pow(n)",
        "JSON" | "json" => "s.json() reads it, and to_json(x) writes it",
        "sys" | "process" => "args() gives the arguments, and env(\"X\") the environment",
        "os" => "env(\"X\") gives a variable of the environment",
        _ => return None,
    })
}

/// `Math.floor(x)`: what stands before the dot belongs to another language.
pub fn of(module: &str, word: &str) -> Option<&'static str> {
    Some(match (module, word) {
        ("Math" | "math", "floor") => "write x.floor()",
        ("Math" | "math", "ceil") => "write x.ceil()",
        ("Math" | "math", "round") => "write x.round()",
        ("Math" | "math", "sqrt") => "write x.sqrt()",
        ("Math" | "math", "abs" | "fabs") => "write x.abs()",
        ("Math" | "math", "pow") => "write x.pow(n)",
        ("Math" | "math", "min") => "write a.min(b)",
        ("Math" | "math", "max") => "write a.max(b)",
        ("Math" | "math", "sin") => "write x.sin()",
        ("Math" | "math", "cos") => "write x.cos()",
        ("Math" | "math", "random") => "there is no source of random numbers yet",
        ("JSON", "parse") | ("json", "loads") => "write s.json()",
        ("JSON", "stringify") | ("json", "dumps") => "write to_json(x)",
        ("console", "log" | "info" | "error" | "warn") => "write print(x)",
        ("sys" | "process", "argv") => "write args()",
        ("os", "getenv") => "write env(\"X\")",
        _ => return None,
    })
}
