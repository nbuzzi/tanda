//! Math on numbers that the compiled code does not do itself. It is the code of the library, on the words as they stand: no values of the
//! interpreter and nothing on the heap. What would fail goes the usual way, which has the words for it.
use crate::text::{Quick, QuickFn};
use tanda_std::floats;

pub fn quick(name: &str) -> Option<QuickFn> {
    Some(match name {
        "float.sin" => |_, _, w| of_one(w, floats::sin),
        "float.cos" => |_, _, w| of_one(w, floats::cos),
        "float.tan" => |_, _, w| of_one(w, floats::tan),
        "float.ln" => |_, _, w| of_one(w, floats::ln),
        "float.log2" => |_, _, w| of_one(w, floats::log2),
        "float.log10" => |_, _, w| of_one(w, floats::log10),
        "float.exp" => |_, _, w| of_one(w, floats::exp),
        "float.atan2" => |_, _, w| of_two(w, floats::atan2),
        "float.pow" => |_, _, w| of_two(w, floats::pow),
        // None for a negative exponent and for what does not fit, and also for the few huge exponents that have a result.
        "int.pow" => |_, _, w| Ok(u32::try_from(w[1] as i64).ok().and_then(|e| (w[0] as i64).checked_pow(e)).map(|n| [n as u64, 0])),
        _ => return None,
    })
}

fn of_one(words: &[u64], run: fn(f64) -> f64) -> Quick {
    Ok(Some([run(f64::from_bits(words[0])).to_bits(), 0]))
}

fn of_two(words: &[u64], run: fn(f64, f64) -> f64) -> Quick {
    Ok(Some([run(f64::from_bits(words[0]), f64::from_bits(words[1])).to_bits(), 0]))
}

#[cfg(test)]
mod tests {
    use tanda_core::builtins;
    use tanda_layout::{Call, What};

    #[test]
    fn math_needs_no_values_of_the_interpreter() {
        for name in [
            "float.sin",
            "float.cos",
            "float.tan",
            "float.ln",
            "float.log2",
            "float.log10",
            "float.exp",
            "float.atan2",
            "float.pow",
            "int.pow",
        ] {
            let id = builtins::find(name).unwrap().0;
            let call = Call { what: What::Builtin(id, vec![]), args: vec![], place: None, result: 0 };
            assert!(crate::text::quick(&call).is_some(), "{name}");
        }
    }
}
