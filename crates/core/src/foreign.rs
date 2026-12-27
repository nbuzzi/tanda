//! Functions of the libraries of the system: the types of C that a declaration may use, and what each of them is in the language.
use crate::{Span, Type};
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
    pub span: Span,
}

/// The name of a library so that two ways to write one look the same: Windows reads neither the case nor a `.dll` at its end. The host
/// is stricter where the system is.
pub fn plain(lib: &str) -> String {
    let name = lib.replace('\\', "/").to_lowercase();
    name.strip_suffix(".dll").map(String::from).unwrap_or(name)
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
}
