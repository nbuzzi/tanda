//! Names that come from other languages: the message says what to write here, and a fix gives a program that is accepted.
mod common;
use common::{error, errors, fixed, ok};

/// What a program that calls a name of another language is told.
#[track_caller]
fn told(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

/// A repair that is offered has to give a program that is accepted: whoever applies it must not get a second message.
#[test]
fn every_fix_of_a_wrong_name_is_accepted() {
    let receivers = ["\"abc\"", "[3, 1, 2]", "[0.5]", "{\"a\": 1}", "5", "2.5", "true", "Some(1)", "(0..3)", "\"[1]\".json()"];
    let calls =
        "length() size() count() count(1) charAt(0) char_at(0) substring(0, 1) substr(0, 1) slice(0, 1) at(0) parse_int() parseInt() \
        to_int() to_i() parse_float() to_float() to_f64() as_float() int() float() str() to_str() toString() trim_left() lstrip() rstrip() \
        splitlines() isEmpty() empty() replaceAll(\"a\", \"b\") replace_all(\"a\", \"b\") rfind(\"a\") lastIndexOf(\"a\") index(\"a\") \
        indexOf(\"a\") find(\"a\") reverse() sorted() first() last() head() tail() get(0) get(\"a\") set(0, 1) set(\"a\", 1) put(\"a\", 1) \
        delete(\"a\") has_key(\"a\") containsKey(\"a\") hasOwnProperty(\"a\") contains(\"a\") includes(\"a\") has(1) keys() values() \
        sum() product() avg() average() mean() max(0) min(0) max() min() window(2) windows(2) copy() concat([1]) add(1) push_back(1) \
        distinct() flat() every(|x| true) some(|x| true) select(|x| true) where(|x| true) find_index(|x| true) findIndex(|x| true) \
        max_by_key(|x| 1) min_by_key(|x| 1) starts_with_any(\"a\") rsplit(\",\") splitn(2, \",\") powi(2) powf(2.0) float_() toFixed(2) \
        read() write() edit() exists() sleep() wait() log() print() env() format() round(2) isSome() value() ok()";
    // Split at the spaces between calls, not at those inside of the brackets.
    let mut list = vec![String::new()];
    let mut open = 0;
    for c in calls.chars() {
        match c {
            '(' | '[' => open += 1,
            ')' | ']' => open -= 1,
            ' ' if open == 0 => {
                list.push(String::new());
                continue;
            }
            _ => {}
        }
        list.last_mut().unwrap().push(c);
    }
    let mut broken = vec![];
    for receiver in receivers {
        for call in list.iter().filter(|c| !c.is_empty()) {
            let source = format!("let mut v = {receiver};\nv.{call}");
            let program = common::parse(&source);
            let Err(found) = tanda_check::check(&program, &source) else { continue };
            if found[0].code != "C021" && found[0].code != "C020" && found[0].code != "C010" {
                continue;
            }
            let Some(fix) = &found[0].fix else { continue };
            let mut text = source.clone();
            text.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
            let after = tanda_syntax::parse(&text).map(|p| tanda_check::check(&p, &text).map(drop));
            // What the program may touch is asked for by a message of its own.
            let accepted = matches!(&after, Ok(Ok(()))) || matches!(&after, Ok(Err(d)) if d.iter().all(|d| d.code == "C060"));
            if !accepted {
                broken.push(format!("{receiver}.{call}: {} -> {}", found[0].msg, text.lines().last().unwrap()));
            }
        }
    }
    assert!(broken.is_empty(), "{} repairs that are refused:\n{}", broken.len(), broken.join("\n"));
}

#[test]
fn methods_of_text() {
    for name in ["parse_int", "parseInt", "to_int", "to_i"] {
        told(&format!("\"5\".{name}()"), &["C021", "fix: int"]);
        ok(&fixed(&format!("\"5\".{name}()")));
    }
    told("\"5\".parse_float()", &["fix: float"]);
    told("\"a\".replaceAll(\"a\", \"b\")", &["fix: replace"]);
    told("\"a\".replace_all(\"a\", \"b\")", &["fix: replace"]);
    told("\"a\".splitlines()", &["fix: lines"]);
    told("\"a\".lstrip()", &["fix: trim_start"]);
    for name in ["substring", "substr", "slice"] {
        told(&format!("\"abc\".{name}(0, 1)"), &["C021", "x[a..b]"]);
    }
    for name in ["charAt", "char_at", "at"] {
        told(&format!("\"abc\".{name}(0)"), &["C021", "s[i..i+1]"]);
    }
    told("\"abc\".get(0)", &["C021", "s[i..i+1]"]);
    told("\"a,a\".count(\"a\")", &["C021", ".split(x).len() - 1"]);
    told("\"ab\".reverse()", &["C021", ".chars().rev().join(\"\")"]);
    told("\"ab\".padStart(5)", &["C021", "f\"{s:>8}\""]);
    told("\"1\".isdigit()", &["C021", "matches(r\""]);
    told("\"a\".capitalize()", &["C021", "upper()"]);
    told("\"a\".ord()", &["C021", ".bytes()"]);
    // What the messages say is accepted.
    ok("\"abc\"[0..1] + \"a,a\".split(\"a\").len().str() + \"ab\".chars().rev().join(\"\")");
    ok("let s = \"abc\"; f\"{s:>8}\" + str(s.matches(r\"^[0-9]+$\")) + s[0..1].upper() + s[1..] + str(s.bytes().get(0))");
}

#[test]
fn methods_of_lists_and_maps() {
    told("[1].push_back(2)", &["C021", "fix: push"]);
    told("[1].distinct()", &["fix: unique"]);
    told("[[1]].flat()", &["fix: flatten"]);
    told("[1].flat()", &["C021", "has no method"]);
    told("[1].every(|x| x > 0)", &["fix: all"]);
    told("[1].some(|x| x > 0)", &["fix: any"]);
    told("[1].select(|x| x > 0)", &["fix: filter"]);
    told("[1].find_index(|x| x > 0)", &["fix: position"]);
    told("[1].max_by_key(|x| x)", &["fix: max_by"]);
    told("[1].avg()", &["C021", "xs.sum()", "xs.len().float()"]);
    told("[1].product()", &["C021", "xs.fold(1, |a, x| a * x)"]);
    told("[1, 2].window(2)", &["C021", "xs[i..i+2]"]);
    told("[1].copy()", &["C021", "a copy"]);
    told("[1, 2].max(0)", &["C022", ".max takes 0 arguments"]);
    for name in ["contains", "includes", "containsKey", "has_key", "hasOwnProperty"] {
        told(&format!("{{\"a\": 1}}.{name}(\"a\")"), &["C021", "fix: has"]);
    }
    told("let mut m = {\"a\": 1}; m.set(\"a\", 2)", &["C021", "m[k] = v"]);
    told("let mut xs = [1]; xs.set(0, 2)", &["C021", "x[i] = value"]);
    told("let mut m = {\"a\": 1}; m.delete(\"a\")", &["fix: remove"]);
    told("{\"a\": 1}.sum()", &["C021", ".values()"]);
    told("{\"a\": 1}.getOrDefault(\"a\", 0)", &["C021", "m.get(k).or("]);
    told("{\"a\": 1}.keys", &["C020", "fix: keys()"]);
    told("{\"a\": 1}.values", &["C020", "fix: values()"]);
    // What the messages say is accepted.
    ok("let xs = [1, 2]; let a = xs.sum().float() / xs.len().float(); let p = xs.fold(1, |a, x| a * x); (a, p)");
    ok("let xs = [1, 2]; (0..xs.len() - 1).map(|i| xs[i..i+2])");
}

#[test]
fn methods_of_numbers_and_options() {
    for name in ["to_float", "to_f64", "as_float"] {
        told(&format!("5.{name}()"), &["C021", "fix: float"]);
    }
    for name in ["int", "to_int", "as_int", "trunc"] {
        told(&format!("2.5.{name}()"), &["C021", "x.floor()", "x.round()"]);
    }
    told("5.clamp(0, 1)", &["C021", "x.max(low).min(high)"]);
    told("2.5.clamp(0.0, 1.0)", &["x.max(low).min(high)"]);
    told("2.5.round(2)", &["C022", "x.fixed(2)"]);
    told("5.is_even()", &["C021", "x % 2 == 0"]);
    told("2.5.is_nan()", &["C021", "x != x"]);
    told("2.5.to_radians()", &["C021", "3.141592653589793"]);
    told("5.powf(2.0)", &["C021", "x.float().pow(y)"]);
    told("5.hex()", &["C021", "f\"{n:x}\""]);
    told("Some(1).map_or(0, |x| x)", &["C021", ".map(f).or(value)"]);
}

#[test]
fn functions_of_other_languages() {
    told("for i in range(3) { print(i); }", &["C010", "write 0..3"]);
    assert_eq!(fixed("for i in range(3) { print(i); }"), "for i in 0..3 { print(i); }");
    assert_eq!(fixed("for i in range(1, 3) { print(i); }"), "for i in 1..3 { print(i); }");
    assert_eq!(fixed("console.log(1)"), "print(1)");
    assert_eq!(fixed("String(5)"), "str(5)");
    assert_eq!(fixed("sleep(1)"), "wait(1)");
    for (source, part) in [
        ("exit(1)", "fail("),
        ("input()", "stdin()"),
        ("read_line()", "stdin()"),
        ("open(\"a\")", "read(path)"),
        ("readFile(\"a\")", "read(path)"),
        ("write_file(\"a\", \"b\")", "write(path, text)"),
        ("listdir(\".\")", "files(\"folder/*\")"),
        ("fetch(\"a\")", "get(url)"),
        ("http_get(\"a\")", "get(url)"),
        ("getenv(\"X\")", "env(\"X\")"),
        ("random()", "there is no source of random numbers"),
        ("Math.floor(1.5)", "x.floor()"),
        ("math.sqrt(1.5)", "x.sqrt()"),
        ("Math.PI", "there is no Math"),
        ("PI", "const PI"),
        ("JSON.parse(\"1\")", "s.json()"),
        ("JSON.stringify(1)", "to_json(x)"),
        ("json.loads(\"1\")", "s.json()"),
        ("sys.argv", "args()"),
        ("process.argv", "args()"),
        ("os.getenv(\"X\")", "env(\"X\")"),
        ("chr(65)", "[65].bytes().text()"),
        ("ord(\"a\")", "s.bytes().get(0)"),
        ("list(\"ab\")", "s.chars()"),
    ] {
        let found = errors(source);
        assert!(found[0].msg.contains(part), "{source}: {found:?}");
        // A name that is close by is no repair here.
        assert!(found[0].fix.is_none(), "{source}: {found:?}");
    }
    // A function of the program with such a name is the one that is meant.
    ok("fn range(n: Int) -> Int { n }\nfn exit(n: Int) -> Int { n }\nrange(1) + exit(2)");
    ok("[65].bytes().text() + str(\"a\".bytes().get(0))");
}

#[test]
fn a_lambda_cannot_call_itself() {
    told("let f = |n| f(n - 1); f(1)", &["C010", "cannot call itself", "fn f"]);
}

#[test]
fn a_key_of_a_map_stands_there_once() {
    told("let m = {\"a\": 1, \"a\": 2}; m", &["C011", "\"a\""]);
    told("let m = {1: 1, 2: 2, 1: 3}; m", &["C011", "1"]);
    // A key that cannot be one is one mistake, not two.
    told("let m = {1.5: 1, 1.5: 2}; m", &["C023", "Float cannot be a key"]);
    ok("let k = \"a\"; let m = {\"b\": 2, k + \"\": 1}; m");
}

/// The type of the parameter of a lambda is often known only at its call. A function of the value is still found then.
#[test]
fn a_value_of_a_type_not_yet_known_finds_its_function() {
    ok("let f = |p| p.date(); f(1)");
    ok("let f = |p| p.path_join(\"a\"); f(\"x\")");
    ok("let f = |p| p.mime_type(); f(\"a.js\")");
    ok("let f = |p| p.render_html(); f(text(\"a\"))");
}

#[test]
fn the_repair_of_a_range_stands_in_brackets_where_something_follows() {
    for after in [" .rev()", "\n    .rev()", " // all of them\n    .rev()", "?"] {
        let source = format!("let a = range(3){after};\na");
        assert_eq!(fixed(&source), format!("let a = (0..3){after};\na"), "{source}");
    }
    ok(&fixed("let a = range(3)\n    .map(|i| i);\na"));
}

/// A name of another language is renamed only when the arguments are what the new name takes.
#[test]
fn no_rename_for_arguments_of_another_shape() {
    for source in ["[1].every(2)", "[1].select(1)", "[1].max_by_key(1)"] {
        let found = errors(source);
        assert!(found[0].code == "C021" && found[0].fix.is_none(), "{source}: {found:?}");
    }
}

#[test]
fn a_lambda_with_a_let_inside_cannot_call_itself_either() {
    told("let f = |n| { let m = n - 1; f(m) }; f(1)", &["C010", "cannot call itself"]);
}
