//! Passes that make the IR faster and never change what it does. Each one is a file and can be switched off by its name.
//!
//! **Owner: the agent of the optimizer.** State: the list is empty, and running it works. docs/ir.md, "What a pass may do", has the rules,
//! docs/decisions/003-steps.md the ones for steps.
use tanda_ir::{verify, Module};

#[derive(Debug, Clone, Copy)]
pub struct Pass {
    pub name: &'static str,
    pub about: &'static str,
    pub run: fn(&mut Module),
}

/// In the order in which they run.
pub const PASSES: &[Pass] = &[];

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Names of passes that do not run
    pub off: Vec<String>,
    /// Looks at the module after each pass. For tests.
    pub verify: bool,
}

/// Runs the passes. An error names the pass that broke a rule, or a name in `off` that does not exist.
pub fn optimize(module: &mut Module, options: &Options) -> Result<(), String> {
    if let Some(name) = options.off.iter().find(|name| PASSES.iter().all(|p| p.name != **name)) {
        return Err(format!("there is no pass {name}"));
    }
    for pass in PASSES.iter().filter(|p| !options.off.iter().any(|name| name == p.name)) {
        (pass.run)(module);
        if options.verify {
            verify::verify(module).map_err(|msg| format!("after {}: {msg}", pass.name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_stay_right_and_names_are_known() {
        for (name, text) in tanda_ir::toy::PROGRAMS {
            let mut module = tanda_ir::text::parse(text).unwrap();
            optimize(&mut module, &Options { verify: true, ..Options::default() }).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let wrong = Options { off: vec!["nothing".into()], ..Options::default() };
        assert!(optimize(&mut Module::default(), &wrong).is_err());
    }
}
