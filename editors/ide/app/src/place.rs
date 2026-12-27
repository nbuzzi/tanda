//! What the window is asked to show: `tanda-ide FOLDER`, `tanda-ide FILE`, or the same from the file manager.
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Clone)]
pub enum Wanted {
    Folder(PathBuf),
    File(PathBuf),
    /// It is not there, or it is neither.
    Missing(PathBuf),
}

/// The first argument that is not an option. Desktops on Linux may write a file as an address.
pub fn wanted(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Option<Wanted> {
    let arg = args.into_iter().find(|a| !a.is_empty() && !a.to_string_lossy().starts_with("--"))?;
    let address = arg.to_str().filter(|a| a.starts_with("file://")).and_then(|a| tauri::Url::parse(a).ok()?.to_file_path().ok());
    let path = cwd.join(address.unwrap_or_else(|| PathBuf::from(&arg)));
    // The real name, because the engine compares with that one.
    Some(match dunce::canonicalize(&path) {
        Ok(real) if real.is_dir() => Wanted::Folder(real),
        Ok(real) if real.is_file() => Wanted::File(real),
        _ => Wanted::Missing(path),
    })
}

/// The path of a file inside of the folder as the screen writes it. None: it is not inside, or its name is not valid text.
pub fn inside(folder: &Path, file: &Path) -> Option<String> {
    let rest = file.strip_prefix(folder).ok()?;
    let parts: Option<Vec<&str>> = rest
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    parts.filter(|all| !all.is_empty()).map(|all| all.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        std::fs::create_dir_all(root.join("año nuevo/src")).unwrap();
        let file = root.join("año nuevo/src/a b.tanda");
        std::fs::write(&file, "1").unwrap();
        let of = |args: &[&str]| wanted(args.iter().map(OsString::from), &root);

        assert_eq!(of(&[]), None);
        assert_eq!(of(&["", "--flag"]), None);
        assert_eq!(of(&["."]), Some(Wanted::Folder(root.clone())));
        assert_eq!(of(&["--flag", "año nuevo/src/a b.tanda", "other"]), Some(Wanted::File(file.clone())));
        assert_eq!(of(&["nothing"]), Some(Wanted::Missing(root.join("nothing"))));
        let address = tauri::Url::from_file_path(&file).unwrap().to_string();
        assert!(address.contains("%20"), "{address}");
        assert_eq!(of(&[&address]), Some(Wanted::File(file.clone())));

        assert_eq!(inside(&root.join("año nuevo"), &file).as_deref(), Some("src/a b.tanda"));
        assert_eq!(inside(&file, &file), None);
        assert_eq!(inside(&root.join("año"), &file), None);
    }
}
