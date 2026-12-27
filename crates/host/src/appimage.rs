//! An AppImage brings its own libraries, and says so to its program in variables: `LD_LIBRARY_PATH`, `PYTHONHOME`, `PATH` and more. Git,
//! Python or a shell that we start would inherit them and load the wrong files. They get the variables without these places.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::Command;

/// They say something about the AppImage, and no place inside of it.
const OWN: [&str; 5] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME"];

/// Takes the variables of our AppImage away from a program that will be started. Does nothing when this process is not from one.
pub fn outside(command: &mut Command) {
    let Some(place) = std::env::var_os("APPDIR").filter(|p| p.as_bytes().starts_with(b"/")) else { return };
    for (name, value) in std::env::vars_os() {
        if OWN.iter().any(|own| name == *own) {
            command.env_remove(name);
        } else if let Some(rest) = without(&value, &place) {
            match rest.is_empty() {
                true => command.env_remove(name),
                false => command.env(name, rest),
            };
        }
    }
}

/// A list of places without those inside of `place`. None: it has none of them.
fn without(value: &OsStr, place: &OsStr) -> Option<OsString> {
    let place = place.as_bytes();
    let inside = |part: &&[u8]| part.strip_prefix(place).is_some_and(|rest| rest.is_empty() || rest[0] == b'/');
    let parts: Vec<&[u8]> = value.as_bytes().split(|b| *b == b':').collect();
    if !parts.iter().any(inside) {
        return None;
    }
    // An empty part stands where the variable was not there before.
    let rest: Vec<&[u8]> = parts.into_iter().filter(|part| !part.is_empty() && !inside(part)).collect();
    Some(OsString::from_vec(rest.join(&b':')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_places_of_the_appimage_go_away() {
        let rest = |value: &str| without(value.as_ref(), "/tmp/.mount_x".as_ref()).map(|v| v.into_string().unwrap());
        assert_eq!(rest("/tmp/.mount_x/usr/bin/:/tmp/.mount_x/bin/:/usr/bin:/home/ana/bin").as_deref(), Some("/usr/bin:/home/ana/bin"));
        assert_eq!(rest("/tmp/.mount_x/usr/lib/:").as_deref(), Some(""));
        assert_eq!(rest("/tmp/.mount_x/usr/").as_deref(), Some(""));
        assert_eq!(rest("/usr/bin::/bin"), None);
        assert_eq!(rest("/tmp/.mount_xy/bin"), None);
        assert_eq!(rest(""), None);
    }
}
