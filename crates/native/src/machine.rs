//! The program as code of x86-64, ready to run
use crate::memory::Code;
use tanda_core::Error;
use tanda_ir::Module;
use tanda_rt::Run;

pub struct Machine {
    code: Code,
    /// Where the function begins that enters `main`
    main: usize,
}

impl Machine {
    pub fn new(module: &Module, options: tanda_x64::Options) -> Result<Machine, Error> {
        let image = tanda_x64::compile_with(module, options);
        let code = Code::new(&image.code, &image.constants, image.constants_at as usize);
        let code = code.map_err(|e| Error::new("R009", format!("the system gives no memory for code: {e}")))?;
        Ok(Machine { code, main: image.exports[0] as usize })
    }

    /// Gives the status.
    pub fn run(&self, run: &mut Run) -> u64 {
        // SAFETY: it is the function that `x64` made for this, and the code is there until this comes back.
        unsafe { run.enter(self.code.at(self.main)) }
    }
}
