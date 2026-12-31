//! What a built program carries besides the runtime: its text, the files that it takes in with `use`, and what it may do. Readable JSON.
use crate::args::{Grant, Settings};
use serde_json::{json, Map, Value as Json};
use tanda_core::{Files, Found, Lost};

/// The section that holds it
pub const SECTION: &str = ".tanda";

#[derive(Debug, Clone, PartialEq)]
pub struct Pack {
    /// What messages and windows call it
    pub name: String,
    /// "" when none was given
    pub version: String,
    /// False for a program of Windows that has no place to write
    pub console: bool,
    /// The project folder is the one of the file, and not the current one.
    pub own_folder: bool,
    /// Its limits. Of these settings only what a program may do counts.
    pub set: Settings,
    pub text: String,
    /// Where the program itself lies, as `Files::main` gives it
    pub main: String,
    pub files: Vec<File>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// The path from the project that was asked for, and the name of what was there. They differ where there is a link.
    pub path: String,
    pub name: String,
    pub text: String,
}

fn grant(grant: &Grant) -> Json {
    match grant {
        None => false.into(),
        Some(names) if names.is_empty() => true.into(),
        Some(names) => names.clone().into(),
    }
}

fn read_grant(json: &Json) -> Option<Grant> {
    match json {
        Json::Bool(all) => Some(all.then(Vec::new)),
        // An empty list would mean everything.
        json => texts(json).filter(|names| !names.is_empty()).map(Some),
    }
}

fn texts(json: &Json) -> Option<Vec<String>> {
    json.as_array()?.iter().map(|v| v.as_str().map(String::from)).collect()
}

/// A limit, where null is none
fn limit(json: &Json) -> Option<Option<u64>> {
    if json.is_null() {
        Some(None)
    } else {
        json.as_u64().map(Some)
    }
}

impl Pack {
    /// Fails for a folder whose name is not text.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let folders = |list: &[std::path::PathBuf]| -> Result<Vec<String>, String> {
            list.iter().map(|p| p.to_str().map(String::from).ok_or(format!("the path {} is not valid text", p.display()))).collect()
        };
        let set = &self.set;
        let may = json!({
            "read": folders(&set.read)?, "write": folders(&set.write)?, "read_only": set.read_only,
            "exec": grant(&set.exec), "net": grant(&set.net), "listen": grant(&set.listen),
            "env": grant(&set.env), "lib": grant(&set.lib), "window": set.window, "sound": set.sound,
            "seconds": set.seconds, "steps": set.steps, "memory": set.memory,
        });
        let files = self.files.iter().map(|f| json!({"path": f.path, "name": f.name, "text": f.text}));
        let all = json!({
            "name": self.name, "version": self.version, "console": self.console, "own_folder": self.own_folder,
            "may": may, "main": self.main, "text": self.text, "files": files.collect::<Vec<_>>(),
        });
        // Only in a program of `tanda build --llvm`
        let mut all = all;
        if let Some(code) = &set.code {
            all["code"] = code.iter().map(|byte| format!("{byte:02x}")).collect::<String>().into();
            all["release"] = set.release.into();
            // Only when asked for, so that a program without it is byte for byte what it was.
            if set.wrap_overflow {
                all["wrap_overflow"] = true.into();
            }
        }
        Ok(format!("{all:#}\n").into_bytes())
    }

    /// None when something is missing or has another form.
    pub fn read(bytes: &[u8]) -> Option<Pack> {
        let all: Map<String, Json> = serde_json::from_slice(bytes).ok()?;
        let text = |map: &Map<String, Json>, key: &str| map.get(key)?.as_str().map(String::from);
        let flag = |map: &Map<String, Json>, key: &str| map.get(key)?.as_bool();
        let may = all.get("may")?.as_object()?;
        let folders = |key: &str| Some(texts(may.get(key)?)?.into_iter().map(Into::into).collect());
        let code = match all.get("code") {
            None => None,
            Some(code) => Some(bytes_of(code.as_str()?)?.into()),
        };
        let release = if code.is_some() { flag(&all, "release")? } else { false };
        let wrap_overflow = release && all.contains_key("wrap_overflow") && flag(&all, "wrap_overflow")?;
        let set = Settings {
            code,
            release,
            wrap_overflow,
            read: folders("read")?,
            write: folders("write")?,
            read_only: flag(may, "read_only")?,
            exec: read_grant(may.get("exec")?)?,
            net: read_grant(may.get("net")?)?,
            listen: read_grant(may.get("listen")?)?,
            env: read_grant(may.get("env")?)?,
            lib: read_grant(may.get("lib")?)?,
            window: flag(may, "window")?,
            sound: flag(may, "sound")?,
            seconds: limit(may.get("seconds")?)?,
            steps: limit(may.get("steps")?)?,
            memory: limit(may.get("memory")?)?,
            ..Settings::default()
        };
        let file = |file: &Json| {
            let file = file.as_object()?;
            Some(File { path: text(file, "path")?, name: text(file, "name")?, text: text(file, "text")? })
        };
        Some(Pack {
            name: text(&all, "name")?,
            version: text(&all, "version")?,
            console: flag(&all, "console")?,
            own_folder: flag(&all, "own_folder")?,
            set,
            text: text(&all, "text")?,
            main: text(&all, "main")?,
            files: all.get("files")?.as_array()?.iter().map(file).collect::<Option<_>>()?,
        })
    }
}

fn bytes_of(hex: &str) -> Option<Vec<u8>> {
    let digit = |d: u8| (d as char).to_digit(16);
    let pairs = hex.as_bytes().chunks(2);
    pairs.map(|pair| Some((digit(pair[0])? * 16 + digit(*pair.get(1)?)?) as u8)).collect()
}

/// The files of a built program, for the parser
pub struct Packed<'a>(pub &'a Pack);

impl Files for Packed<'_> {
    fn main(&mut self) -> Result<String, String> {
        Ok(self.0.main.clone())
    }
    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        let file = self.0.files.iter().find(|f| f.path == path).ok_or(Lost::Missing(None))?;
        Ok(Found { name: file.name.clone(), text: file.text.clone() })
    }
}

/// Notes what the parser asks for, to pack it.
pub struct Noted<F> {
    pub files: F,
    pub found: Vec<File>,
}

impl<F: Files> Files for Noted<F> {
    fn main(&mut self) -> Result<String, String> {
        self.files.main()
    }
    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        let found = self.files.find(path)?;
        if !self.found.iter().any(|f| f.path == path) {
            self.found.push(File { path: path.into(), name: found.name.clone(), text: found.text.clone() });
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> Pack {
        Pack {
            name: "Añ \"x\"".into(),
            version: "1.2".into(),
            console: true,
            own_folder: false,
            set: Settings {
                read: vec!["../data".into()],
                exec: Some(vec!["git".into()]),
                net: Some(vec![]),
                seconds: None,
                steps: Some(u64::MAX),
                ..Settings::default()
            },
            text: "use \"b.tanda\"; \"\u{0}\\n\n\"".into(),
            main: "a.tanda".into(),
            files: vec![File { path: "b.tanda".into(), name: "c.tanda".into(), text: "fn f() {}".into() }],
        }
    }

    #[test]
    fn comes_back_as_it_was() {
        let bytes = pack().bytes().unwrap();
        assert_eq!(Pack::read(&bytes), Some(pack()));
        assert_eq!(bytes, pack().bytes().unwrap());
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("fn f() {}") && text.contains("\"exec\": [\n") && text.contains("\"env\": false"), "{text}");
    }

    /// What is missing never becomes more than was allowed.
    #[test]
    fn a_damaged_one_is_none() {
        let good = String::from_utf8(pack().bytes().unwrap()).unwrap();
        let all: Json = serde_json::from_str(&good).unwrap();
        for part in ["name", "version", "console", "own_folder", "may", "main", "text", "files"] {
            let mut less = all.clone();
            less.as_object_mut().unwrap().remove(part);
            assert_eq!(Pack::read(less.to_string().as_bytes()), None, "{part}");
        }
        for part in ["read", "write", "read_only", "exec", "net", "listen", "env", "lib", "window", "sound", "seconds", "steps", "memory"] {
            let mut less = all.clone();
            less["may"].as_object_mut().unwrap().remove(part);
            assert_eq!(Pack::read(less.to_string().as_bytes()), None, "{part}");
        }
        let mut empty = all.clone();
        empty["may"]["exec"] = json!([]);
        assert_eq!(Pack::read(empty.to_string().as_bytes()), None);
        assert_eq!(Pack::read(&good.as_bytes()[..good.len() / 2]), None);
        assert_eq!(Pack::read(b""), None);
    }
}
