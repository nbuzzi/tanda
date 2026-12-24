//! Prints the machine code of an example of the IR, or of a file with IR, as text for an assembler: `.byte` lines behind a name for each
//! function. A disassembler makes instructions of it.
use tanda_ir::text::parse;
use tanda_ir::toy;
use tanda_x64::{compile, System};

fn main() {
    let name = std::env::args().nth(1).expect("the name of an example or a file");
    let text = match toy::PROGRAMS.iter().find(|p| p.0 == name) {
        Some((_, text)) => text.to_string(),
        None => std::fs::read_to_string(&name).expect("a file"),
    };
    let module = parse(&text).expect("IR");
    let object = compile(&module, System::here()).expect("machine code");
    let end = if object.unwind.1 > 0 { object.unwind.0 as usize } else { object.code.len() };
    println!(".text");
    for (at, byte) in object.code[..end].iter().enumerate() {
        for (f, func) in module.funcs.iter().enumerate().filter(|f| object.funcs[f.0] as usize == at) {
            println!(".globl f{f}_{0}\nf{f}_{0}:", func.name.replace('.', "_"));
        }
        if let Some(d) = object.doors.iter().position(|d| *d as usize == at) {
            println!(".globl door{d}\ndoor{d}:");
        }
        println!(".byte {byte}");
    }
    eprintln!("frame {}, code {}, data {}", object.frame, object.code.len(), object.data.len());
}
