//! What the code generator makes of a module: `cargo run -p tanda-x64 --example show -- FILE.ir`. With `objdump` the bytes are shown as
//! instructions, beside the blocks of the IR.
use std::process::Command;

fn main() {
    let path = std::env::args().nth(1).expect("a file with a module in its text form");
    let module = tanda_ir::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    tanda_ir::verify(&module).unwrap();
    let image = tanda_x64::compile(&module);
    println!("{}", tanda_ir::print(&module));
    let folder = std::env::temp_dir().join(format!("tanda-show-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("code.bin");
    std::fs::write(&file, &image.code).unwrap();
    let shown =
        Command::new("objdump").args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn"]).arg(&file).output();
    std::fs::remove_dir_all(&folder).unwrap();
    match shown {
        Ok(done) if done.status.success() => {
            let text = String::from_utf8_lossy(&done.stdout);
            for line in text.lines() {
                let Some((at, words)) = line.split_once(":\t") else { continue };
                let Ok(at) = u32::from_str_radix(at.trim(), 16) else { continue };
                print!("{}", image.marks_at(&module, at));
                println!("  {at:6x}  {words}");
            }
        }
        _ => print!("{}", image.listing(&module)),
    }
}
