use std::{fs, io, path::Path};

fn rename(folder: &Path) -> io::Result<usize> {
    let mut changed = 0;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            changed += rename(&path)?;
        } else if path.extension().is_some_and(|e| e == "js") {
            let text = fs::read_to_string(&path)?;
            if text.contains("fetchUser") {
                fs::write(&path, text.replace("fetchUser", "loadUser"))?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

fn main() -> io::Result<()> {
    println!("{}", rename(Path::new("tree"))?);
    Ok(())
}
