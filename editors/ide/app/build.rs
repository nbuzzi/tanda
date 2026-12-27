/// The commands of the page. What is not named here cannot be called, and `capabilities/main.json` gives them to the one window.
const COMMANDS: &[&str] = &["connect", "send", "choose", "place", "ready", "dress", "asking", "leave"];

fn main() {
    let commands = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands)).expect("the window cannot be built");
}
