//! The two tools of the MCP server, and the texts that are made from the tables of the language.
use crate::args::{Grant, Settings};
use crate::mcp::{Reply, Tools};
use crate::output::{self, Cut};
use crate::run::{self, Job, Problem, Report, Script};
use serde_json::{json, Map, Value as Json};
use tanda_core::builtins::{is_inner, Builtin, ALL, SAME};
use tanda_core::open::{KINDS, SHARED};
use tanda_core::types::RECORDS;
use tanda_core::{closest, Effect};

/// What `ide` can say, with the names of the engine.
const SHOWN: [&str; 4] = ["open", "errors", "run", "tests"];

pub struct Tanda {
    pub settings: Settings,
}

impl Tools for Tanda {
    fn list(&self) -> Json {
        let code = json!({"type": "string", "description": "The program"});
        let plan = json!({"type": "boolean", "description": "Show the changes as diffs and write nothing"});
        let mut all = json!([
            {
                "name": "tanda",
                "description": about(&self.settings),
                "inputSchema": {
                    "type": "object",
                    "properties": {"code": code, "plan": plan, "trace": {"type": "boolean"}},
                    "required": ["code"],
                    "additionalProperties": false
                }
            },
            {
                "name": "tanda_undo",
                "description": "Takes back the files that the last tanda program changed, if nobody changed them since.",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
            }
        ]);
        if let (true, Some(all)) = (self.settings.ide, all.as_array_mut()) {
            all.push(json!({
                "name": "ide",
                "description": "Reads what the person has in the Tanda IDE: the open file with the selected text, the errors of the open programs, the last run or plan, or the last tests.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"what": {"type": "string", "enum": SHOWN}},
                    "required": ["what"],
                    "additionalProperties": false
                }
            }));
        }
        all
    }

    fn call(&self, name: &str, args: &Map<String, Json>, job: &Job) -> Option<Reply> {
        let known: &[&str] = match name {
            "tanda" => &["code", "plan", "trace"],
            "tanda_undo" => &[],
            "ide" if self.settings.ide => &["what"],
            _ => return None,
        };
        let bad = |text: String| Some(Reply { text, failed: true });
        if let Some(other) = args.keys().find(|key| !known.contains(&key.as_str())) {
            return bad(format!(
                "{name} has no argument {other}; it takes: {}",
                if known.is_empty() { "none".into() } else { known.join(", ") }
            ));
        }
        if name == "ide" {
            let Some(what) = args.get("what").and_then(Json::as_str).filter(|w| SHOWN.contains(w)) else {
                return bad(format!("what has to be one of: {}", SHOWN.join(", ")));
            };
            return Some(match tanda_ide::window_of(&self.settings.root, None) {
                Err(text) => Reply { text, failed: true },
                Ok(window) if window[what].is_null() => Reply { text: "nothing yet".into(), failed: false },
                Ok(window) => Reply { text: window[what].to_string(), failed: false },
            });
        }
        if name == "tanda_undo" {
            return Some(match run::guarded(|| run::undo(&self.settings, job)) {
                Ok(Ok(back)) => Reply { text: undone(&back), failed: false },
                Ok(Err(error)) => Reply { text: output::problem(&Problem::alone(error)), failed: true },
                Err(panic) => Reply { text: output::text(&Report::broken(panic), false, Cut::Tool).1, failed: true },
            });
        }
        let Some(code) = args.get("code").and_then(Json::as_str) else {
            return bad("code has to be the text of a program".into());
        };
        let plan = match args.get("plan") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(plan)) => *plan,
            Some(_) => return bad("plan has to be true or false".into()),
        };
        let plan = plan || self.settings.plan;
        let trace = match args.get("trace") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(trace)) => *trace,
            Some(_) => return bad("trace has to be true or false".into()),
        };
        let settings = Settings { trace: trace || self.settings.trace, ..self.settings.clone() };
        let script = Script { text: code.into(), file: None, pack: None };
        let report = run::run(&script, &settings, run::Mode { plan, log_collected: true, ..Default::default() }, job, |value| {
            Ok(output::Shown::new(value))
        });
        let (mut text, error) = output::text(&report, plan, Cut::Tool);
        text.push_str(&error);
        if let Some(trace) = &report.trace {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&output::trace(trace, Cut::Tool));
        }
        Some(Reply { text, failed: report.end.is_err() })
    }
}

pub fn undone(back: &tanda_host::TakenBack) -> String {
    let mut text = match back.changes.is_empty() {
        true => "nothing to undo".into(),
        false => output::changes(&back.changes, false, Cut::No),
    };
    if let Some(note) = &back.note {
        text = format!("{}\n{note}", text.trim_end());
    }
    text
}

/// The description of the tool: how to write a program, the names of all builtins, and what the user allowed.
fn about(set: &Settings) -> String {
    include_str!("tool.txt")
        .replace("{records}", &records(set))
        .replace("{names}", &names(set))
        .replace("{allowed}", &allowed(set))
        .trim_end()
        .to_string()
}

/// The records of the builtins, without the types: `Hit {path line text}`.
fn records(set: &Settings) -> String {
    let names = |fields: &str| fields.split(", ").filter_map(|f| f.split(": ").next()).collect::<Vec<_>>().join(" ");
    let fits = |name: &str| set.listen.is_some() || !(name.starts_with("H") || name == "Upload") || name == "Hit";
    let list = RECORDS.iter().filter(|(name, _)| fits(name)).map(|(name, fields)| format!("{name} {{{}}}", names(fields)));
    list.collect::<Vec<_>>().join(", ")
}

fn allowed(set: &Settings) -> String {
    let grant = |what: &str, grant: &Grant| match grant {
        None => format!("no {what}"),
        Some(names) if names.is_empty() => format!("any {what}"),
        Some(names) => format!("{what} {}", names.join(" ")),
    };
    let write = if set.read_only || set.plan { ", nothing is written" } else { "" };
    // Only for those who can use it: everybody else would pay for it in every conversation.
    let lib = match &set.lib {
        None => String::new(),
        lib => format!("; {}: extern \"m\" {{ fn f(n: i32); }}", grant("lib", lib)),
    };
    let listen = if set.listen.is_some() { format!("; {}", grant("listen", &set.listen)) } else { String::new() };
    let window = if set.window { "; window: while w.is_open() { w.clear(\"#123456\"); w.show(); }" } else { "" };
    let sound = if set.sound { "; sound: tone(\"sine\", 440, 0.2).play(1).finish();" } else { "" };
    let (exec, net, env) = (grant("exec", &set.exec), grant("net", &set.net), grant("env", &set.env));
    format!("Allowed: files of the project{write}; {exec}; {net}; {env}{listen}{lib}{window}{sound}.")
}

/// The type of the value before the dot, as programs write it. "" for functions.
fn receiver(builtin: &Builtin) -> (&'static str, &'static str) {
    let Some((kind, name)) = builtin.name.split_once('.') else { return ("", builtin.name) };
    let of = [
        ("int", "Int"),
        ("float", "Float"),
        ("str", "Str"),
        ("bytes", "Bytes"),
        ("json", "Json"),
        ("list", "List"),
        ("map", "Map"),
        ("option", "Option"),
        ("result", "Result"),
        (SHARED, "Open"),
    ];
    let of = of.into_iter().chain(KINDS.iter().map(|k| (k.word, k.name)));
    (of.into_iter().find(|(k, _)| *k == kind).map_or(kind, |(_, shown)| shown), name)
}

/// All names on one line per receiver. Neighbors that differ only after their last `_` are together: `int_be/_le`. Those of windows,
/// sound and web servers are only for who can use them: everybody else would pay for them in every conversation.
fn names(set: &Settings) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = vec![("", vec![])];
    let fits = |b: &&Builtin| {
        !is_inner(b.name)
            && (set.window || !is_of_windows(b))
            && (set.sound || !is_of_sound(b))
            && (set.listen.is_some() || !is_of_servers(b))
    };
    for builtin in ALL.iter().filter(fits) {
        let (of, name) = receiver(builtin);
        match groups.iter_mut().find(|(g, _)| *g == of) {
            Some((_, list)) => list.push(name),
            None => groups.push((of, vec![name])),
        }
    }
    let line = |(of, list): &(&str, Vec<&str>)| {
        let mut line = format!("{}:", if of.is_empty() { "Functions" } else { of });
        let mut before = None;
        for name in list {
            let parts = name.rsplit_once('_');
            match parts {
                Some((start, end)) if before == Some(start) => line.push_str(&format!("/_{end}")),
                _ => line.push_str(&format!(" {name}")),
            }
            before = parts.map(|(start, _)| start);
        }
        line
    };
    groups.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn is_of_windows(builtin: &Builtin) -> bool {
    matches!(builtin.name, "window" | "gamepad" | "image" | "picture" | "image.size")
        || builtin.name.starts_with("window.")
        || builtin.name.starts_with("gl_")
}

fn is_of_sound(builtin: &Builtin) -> bool {
    let kind = builtin.name.split('.').next().unwrap_or_default();
    matches!(kind, "sound" | "tone" | "playing")
}

/// What only a program that answers others needs: `web_serve`, its answers and pages, and what protects its visitors.
fn is_of_servers(builtin: &Builtin) -> bool {
    let starts = ["http_", "web_", "ws.", "password_", "session", "random_", "jwt_", "refresh_", "oidc_"];
    starts.iter().any(|start| builtin.name.starts_with(start))
        || matches!(
            builtin.name,
            "el" | "text"
                | "fragment"
                | "render_html"
                | "mime_type"
                | "hmac_sha256"
                | "same_secret"
                | "rate_limit"
                | "log_debug"
                | "log_info"
                | "log_warn"
                | "log_error"
                | "log_level"
                | "openapi"
                | "mistakes"
        )
}

/// `tanda builtins [word]`: one line each, with the signature. `Err` when nothing fits.
pub fn builtins(word: Option<&str>) -> Result<String, String> {
    let word = word.unwrap_or("").trim().to_lowercase();
    let word = word.as_str();
    let same = |name: &str| SAME.iter().any(|(other, here)| other.to_lowercase() == word && *here == name);
    let line = |b: &Builtin| {
        let needs = match b.effect {
            Effect::None | Effect::Read => String::new(),
            effect => format!("needs {}", effect.word()),
        };
        let notes: Vec<&str> = [b.about, &needs].into_iter().filter(|n| !n.is_empty()).collect();
        let notes = if notes.is_empty() { String::new() } else { format!("  // {}", notes.join("; ")) };
        format!("{}{}{notes}", b.name, b.sig)
    };
    let short = |b: &Builtin| b.name.rsplit('.').next().unwrap_or(b.name);
    let all = || ALL.iter().filter(|b| !is_inner(b.name));
    let fits = |b: &&Builtin| {
        b.name.contains(word)
            || b.about.to_lowercase().contains(word)
            || b.effect.word() == word
            || same(short(b))
            || receiver(b).0.to_lowercase() == word
    };
    let mut lines: Vec<String> = all().filter(fits).map(line).collect();
    let records = RECORDS.iter().filter(|(name, _)| name.to_lowercase().contains(word));
    lines.extend(records.map(|(name, fields)| format!("struct {name} {{ {fields} }}")));
    if lines.is_empty() {
        let near = closest(word, all().map(short)).map(|n| format!(", did you mean {n}?")).unwrap_or_default();
        return Err(format!("no builtin fits \"{word}\"{near}"));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_description_has_everything_and_stays_short() {
        let text = about(&Settings { exec: Some(vec!["git".into()]), net: Some(vec![]), ..Settings::default() });
        let with_windows = about(&Settings { window: true, ..Settings::default() });
        assert!(!text.contains("{names}") && !text.contains("{allowed}") && !text.contains("{records}"));
        for builtin in ALL.iter().filter(|b| !is_inner(b.name)) {
            let name = receiver(builtin).1;
            let both = name.rsplit_once('_').is_some_and(|(start, end)| {
                text.split_whitespace().any(|word| word.starts_with(&format!("{start}_")) && word.contains(&format!("/_{end}")))
            });
            let others = is_of_windows(builtin) || is_of_sound(builtin) || is_of_servers(builtin);
            assert!(others || text.contains(name) || both, "{}", builtin.name);
        }
        // Who cannot answer others does not pay for servers.
        assert!(
            !text.contains("Http") && !text.contains("web_serve") && !text.contains("WebSocket") && !text.contains("password"),
            "{text}"
        );
        // Who cannot open a window does not pay for it.
        assert!(!text.contains("Window") && !text.contains("window") && !text.contains(" image"), "{text}");
        assert!(with_windows.contains("Window: show is_open held") && with_windows.contains(" window gamepad image "), "{with_windows}");
        assert!(with_windows.contains("no env; window: while w.is_open()"), "{with_windows}");
        // The same for sound, each without the other.
        let with_sound = about(&Settings { sound: true, ..Settings::default() });
        assert!(!text.contains("Sound") && !text.contains("sound") && !text.contains("Playing") && !text.contains(" tone"), "{text}");
        assert!(!with_windows.contains("Sound") && !with_sound.contains("Window"), "{with_sound}");
        assert!(with_sound.contains(" sound tone ") && with_sound.contains("\nSound: play play_loop\n"), "{with_sound}");
        assert!(with_sound.contains("\nPlaying: volume side stop is_playing finish\n"), "{with_sound}");
        assert!(with_sound.ends_with("no env; sound: tone(\"sine\", 440, 0.2).play(1).finish();."), "{with_sound}");
        assert!(text.contains("Hit {path line text}, Out {code out err}, Resp {status body headers}"));
        assert!(text.ends_with("Allowed: files of the project; exec git; any net; no env."), "{text}");
        assert!(text.len() < 2900, "{} characters: every conversation pays for this", text.len());

        assert!(text.contains(" bit_and/_or/_xor/_not ") && text.contains("Tcp: read read_line write wait wait_line\n"), "{text}");
        let listens = about(&Settings { listen: Some(vec!["80".into()]), ..Settings::default() });
        assert!(listens.ends_with("no env; listen 80."), "{listens}");
        for name in [
            "HttpRequest {method",
            " web_serve/_ask/_use/_tick ",
            " session_start session",
            "HttpError {status code message}",
            " http_json/_text",
            "\nWebSocket: recv send",
            " password_hash/_check ",
        ] {
            assert!(listens.contains(name), "{name}: {listens}");
        }

        // The form of a declaration is only there for who allowed a library, and nobody else pays for it.
        assert!(!text.contains("extern"));
        let text = about(&Settings { lib: Some(vec!["user32".into()]), ..Settings::default() });
        assert!(text.contains("no env; lib user32: extern "), "{text}");
    }

    #[test]
    fn finds_builtins() {
        let all = builtins(None).unwrap();
        let inner = ALL.iter().filter(|b| is_inner(b.name)).count();
        assert!(inner > 0 && !all.contains("html."));
        assert_eq!(all.lines().count(), ALL.len() - inner + RECORDS.len());
        assert!(builtins(Some("reverse")).unwrap().contains("list.rev([T]) -> [T]"));
        assert!(builtins(Some("exec")).unwrap().contains("needs exec"));
        assert!(builtins(Some("Option")).unwrap().contains("option.expect"));
        assert!(builtins(Some("REGEX")).unwrap().contains("str.captures"));
        assert!(builtins(Some("xor")).unwrap().starts_with("int.bit_xor(Int, Int) -> Int"));
        assert!(builtins(Some("shift")).unwrap().contains("int.shl"));
        assert!(builtins(Some("hit")).unwrap().contains("struct Hit { path: Str"));
        assert_eq!(builtins(Some("fliter")).unwrap_err(), "no builtin fits \"fliter\", did you mean filter?");
    }
}
