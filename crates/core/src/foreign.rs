//! Functions of the libraries of the system: the types of C that a declaration may use, and what each of them is in the language.
use crate::{Span, Type};
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;

/// A type inside of `extern`. Everywhere else its value has one of the types of the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    /// The one of C99 and Rust: one byte. The BOOL of Windows is an `i32`.
    Bool,
    Ptr,
    /// UTF-8 with a zero at its end
    Cstr,
    /// UTF-16 with a zero at its end
    Wstr,
    /// `in bytes`: lent for the time of the call, only to be read
    In,
    /// `out bytes`: lent for the time of the call, to be written. The argument is a variable that can change.
    Out,
}

impl CType {
    pub const ALL: [CType; 16] = {
        use CType::*;
        [I8, I16, I32, I64, U8, U16, U32, U64, F32, F64, Bool, Ptr, Cstr, Wstr, In, Out]
    };

    /// How it is written in a declaration.
    pub fn word(self) -> &'static str {
        match self {
            CType::I8 => "i8",
            CType::I16 => "i16",
            CType::I32 => "i32",
            CType::I64 => "i64",
            CType::U8 => "u8",
            CType::U16 => "u16",
            CType::U32 => "u32",
            CType::U64 => "u64",
            CType::F32 => "f32",
            CType::F64 => "f64",
            CType::Bool => "bool",
            CType::Ptr => "ptr",
            CType::Cstr => "cstr",
            CType::Wstr => "wstr",
            CType::In => "in bytes",
            CType::Out => "out bytes",
        }
    }

    pub fn from_word(word: &str) -> Option<CType> {
        CType::ALL.into_iter().find(|t| t.word() == word)
    }

    /// What an argument of it is in the language.
    pub fn argument(self) -> Type {
        match self {
            CType::F32 | CType::F64 => Type::Float,
            CType::Bool => Type::Bool,
            CType::Ptr => Type::Ptr,
            CType::Cstr | CType::Wstr => Type::Str,
            CType::In | CType::Out => Type::Bytes,
            _ => Type::Int,
        }
    }

    /// What a result of it is in the language. A text may be missing: C gives null for that. Memory is never a result.
    pub fn result(self) -> Type {
        match self {
            CType::Cstr | CType::Wstr => Type::Option(Box::new(Type::Str)),
            other => other.argument(),
        }
    }
}

/// `fn GetSystemMetrics(index: i32) -> i32;` inside of `extern "user32" { }`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extern {
    /// As it was written: the name of a library of the system, or a path
    pub lib: Arc<str>,
    pub name: Arc<str>,
    pub params: Vec<CType>,
    pub result: Option<CType>,
    /// How its library is closed, when the program says it. All functions of the library share it.
    pub closing: Option<Arc<Closing>>,
    pub span: Span,
}

impl Extern {
    /// Whoever makes the call says it here, right before the function is entered and whatever comes of it.
    pub fn enter(&self) {
        if let Some(closing) = &self.closing {
            match self.name == closing.name {
                true => closing.settle(),
                false => closing.owe(),
            }
        }
    }
}

/// A library that has a `closing fn`, and the mark that says whether that call is owed. Whoever calls its functions sets the mark, a host or
/// native code, and `Host::end` looks at it. The one of a checked program is never marked: each run has marks of its own.
#[derive(Debug)]
pub struct Closing {
    /// As it was written first
    pub lib: Arc<str>,
    pub name: Arc<str>,
    pub span: Span,
    /// 0 when nothing is owed. Otherwise the moment of the first call since the library was closed: a later moment is a larger number.
    owed: AtomicU64,
}

impl Closing {
    pub fn new(lib: impl Into<Arc<str>>, name: impl Into<Arc<str>>, span: Span) -> Closing {
        Closing { lib: lib.into(), name: name.into(), span, owed: AtomicU64::new(0) }
    }
    /// The same library for another run, where nothing is owed yet
    pub fn fresh(&self) -> Closing {
        Closing::new(self.lib.clone(), self.name.clone(), self.span)
    }
    /// A function of the library is about to be entered.
    pub fn owe(&self) {
        static MOMENT: AtomicU64 = AtomicU64::new(1);
        if !self.is_owed() {
            self.owed.store(MOMENT.fetch_add(1, SeqCst), SeqCst);
        }
    }
    /// The function that closes it is about to be entered, or nobody will call it any more.
    pub fn settle(&self) {
        self.owed.store(0, SeqCst);
    }
    pub fn is_owed(&self) -> bool {
        self.owed.load(SeqCst) != 0
    }
    /// The function that closes it. Its result is not declared here, because nobody looks at it.
    pub fn function(self: &Arc<Closing>) -> Extern {
        let (lib, name) = (self.lib.clone(), self.name.clone());
        Extern { lib, name, params: vec![], result: None, closing: Some(self.clone()), span: self.span }
    }
}

/// The mark is not part of what a library is.
impl PartialEq for Closing {
    fn eq(&self, other: &Closing) -> bool {
        (&self.lib, &self.name) == (&other.lib, &other.name)
    }
}
impl Eq for Closing {}

/// The libraries that still have to be closed, in this order: the one that was called first comes last.
pub fn owed(all: &[Arc<Closing>]) -> Vec<Arc<Closing>> {
    let mut owed: Vec<(u64, &Arc<Closing>)> = all.iter().map(|c| (c.owed.load(SeqCst), c)).filter(|(at, _)| *at != 0).collect();
    owed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    owed.into_iter().map(|(_, c)| c.clone()).collect()
}

/// What a library ends in: on Windows, Linux and macOS.
pub const ENDINGS: [&str; 3] = [".dll", ".so", ".dylib"];

/// Is it a path, and not the name of a library of the system?
pub fn is_path(lib: &str) -> bool {
    lib.contains('/') || (cfg!(windows) && lib.contains(['\\', ':']))
}

/// The last part of a path
fn last(path: &str) -> &str {
    path.rsplit(|c| c == '/' || (cfg!(windows) && (c == '\\' || c == ':'))).next().unwrap_or("")
}

/// The one file that a path means: without a dot in its last part it gets the ending of this system. Everything else, also the name of a
/// library of the system, stays as it is.
pub fn whole(lib: &str) -> Cow<'_, str> {
    match is_path(lib) && !last(lib).is_empty() && !last(lib).contains('.') {
        true => Cow::Owned(format!("{lib}{}", std::env::consts::DLL_SUFFIX)),
        false => Cow::Borrowed(lib),
    }
}

/// Two ways to write one library have the same key on this system. Names have no upper and lower case on Windows, and there `user32.dll` is
/// `user32`. A path is the file that it means, letter by letter: on Windows `./engine` is `./engine.dll`, and nothing else.
pub fn key(lib: &str) -> String {
    match cfg!(windows) && !is_path(lib) {
        true => plain(lib),
        false => whole(lib).into_owned(),
    }
}

/// The name of a library of Windows, which reads neither the case nor a `.dll` at its end
fn plain(lib: &str) -> String {
    let name = lib.to_lowercase();
    name.strip_suffix(ENDINGS[0]).map(String::from).unwrap_or(name)
}

/// What separates the parts of a path on any system
const PARTS: [char; 3] = ['/', '\\', ':'];

/// Are these one library on some system? The answer does not depend on this one. A path without an ending is itself with any of them, and two
/// endings are two files.
pub fn may_be_one(a: &str, b: &str) -> bool {
    if !a.contains(PARTS) && !b.contains(PARTS) {
        return plain(a) == plain(b);
    }
    let gets = |a: &str, b: &str| {
        let bare = a.contains(PARTS) && a.rsplit(PARTS).next().is_some_and(|last| !last.is_empty() && !last.contains('.'));
        bare && b.strip_prefix(a).is_some_and(|end| ENDINGS.contains(&end))
    };
    a == b || gets(a, b) || gets(b, a)
}

/// For a path that goes back with `..` after a folder: the same without that. Where it leads would depend on links, and on the system.
pub fn way_back(lib: &str) -> Option<String> {
    let path = lib.replace('\\', "/");
    let start = &path[..path.len() - path.trim_start_matches('/').len()];
    let (mut parts, mut back): (Vec<&str>, bool) = (vec![], false);
    for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        match parts.last() {
            Some(last) if part == ".." && *last != ".." && !last.ends_with(':') => {
                parts.pop();
                back = true;
            }
            _ => parts.push(part),
        }
    }
    let here = if start.is_empty() && parts.len() < 2 { "./" } else { start };
    back.then(|| format!("{here}{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_its_word() {
        for t in CType::ALL {
            assert_eq!(CType::from_word(t.word()), Some(t));
        }
        assert_eq!(CType::from_word("usize"), None);
        assert_eq!(CType::Cstr.result().to_string(), "Option<Str>");
        assert_eq!(CType::Cstr.argument(), Type::Str);
    }

    #[test]
    fn a_library_is_owed_from_its_first_call_to_the_closing_one() {
        let libraries = ["a", "b", "c"].map(|lib| Arc::new(Closing::new(lib, "close", Span::default())));
        let call = |at: usize, name: &str| Extern { name: name.into(), ..libraries[at].function() }.enter();
        let owed = || owed(&libraries).iter().map(|c| c.lib.to_string()).collect::<String>();
        assert_eq!(owed(), "");
        call(1, "x");
        call(0, "x");
        call(1, "y");
        assert_eq!(owed(), "ab");
        // Closed by the program itself, and called again: from there on it counts.
        call(1, "close");
        assert_eq!(owed(), "a");
        call(1, "x");
        assert_eq!(owed(), "ba");
        call(2, "close");
        assert_eq!(owed(), "ba");
        libraries[1].settle();
        libraries[0].settle();
        assert!(libraries.iter().all(|c| !c.is_owed()));
    }

    #[test]
    fn a_path_gets_the_ending_of_the_system() {
        let end = std::env::consts::DLL_SUFFIX;
        for path in ["./engine", "a.b/engine", "../x/libé", "/opt/engine", "./-"] {
            assert_eq!(whole(path), format!("{path}{end}"));
        }
        for as_it_is in ["user32", "libc.so.6", "./engine.dll", "./engine.so", "./engine.", "./engine-1.2", "./.engine", "./", "a/..", ""] {
            assert_eq!(whole(as_it_is), as_it_is);
        }
        assert_eq!(whole(".\\engine").ends_with(end), cfg!(windows));
        assert_eq!(plain("User32.DLL"), plain("user32"));
        assert_ne!(plain("libm.so"), plain("libm"));
    }
}
