//! Gamepads. On Linux the files `/dev/input/js0` and so on tell what happens, and `/sys` says which button has which number, so nothing
//! has to be loaded. On Windows it is XInput, in `win32_pad.rs`. All of them look like one with the buttons of an Xbox here.

/// More are not looked for. XInput knows as many.
pub const PADS: usize = 4;

/// Every button, in the order of the bits of `State`. "a" is the lower one of the four on the right, whatever is written on it.
#[rustfmt::skip]
pub const PAD_BUTTONS: [&str; 16] = [
    "a", "b", "x", "y", "up", "down", "left", "right", "left_bumper", "right_bumper", "left_trigger", "right_trigger",
    "left_stick", "right_stick", "back", "start",
];
#[cfg(any(target_os = "linux", test))]
const UP: u32 = 4;
const LEFT_TRIGGER: u32 = 10;

/// A stick in rest is never quite in the middle.
const DEAD: f32 = 0.15;

/// What a gamepad says now. Sticks are from -1 to 1, to the right and down, as on a canvas. Triggers are from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gamepad {
    pub left: (f32, f32),
    pub right: (f32, f32),
    pub triggers: (f32, f32),
    held: u32,
    pressed: u32,
}

fn named(bits: u32) -> impl Iterator<Item = &'static str> {
    PAD_BUTTONS.iter().enumerate().filter(move |(i, _)| bits & (1 << i) != 0).map(|(_, name)| *name)
}

impl Gamepad {
    pub fn held(&self) -> impl Iterator<Item = &'static str> {
        named(self.held)
    }

    /// The buttons that went down since the gamepad was asked the last time
    pub fn pressed(&self) -> impl Iterator<Item = &'static str> {
        named(self.pressed)
    }
}

/// A stick, without the place around the middle where it rests, and never longer than 1
fn stick(x: f32, y: f32) -> (f32, f32) {
    let long = x.hypot(y);
    if long <= DEAD {
        return (0.0, 0.0);
    }
    let wanted = ((long - DEAD) / (1.0 - DEAD)).min(1.0);
    (x / long * wanted, y / long * wanted)
}

/// A trigger counts as a button too, from the half on.
fn trigger_bits(triggers: (f32, f32)) -> u32 {
    (u32::from(triggers.0 > 0.5) | u32::from(triggers.1 > 0.5) << 1) << LEFT_TRIGGER
}

#[cfg(target_os = "linux")]
pub use linux::Pads;
#[cfg(windows)]
pub use windows_pads::Pads;

#[cfg(windows)]
mod windows_pads {
    use super::*;
    use std::time::{Duration, Instant};

    /// Asking for one that is not there takes long, so it is done once a second.
    const AGAIN: Duration = Duration::from_secs(1);

    #[derive(Default)]
    pub struct Pads {
        held: [Option<u32>; PADS],
        missing: [Option<Instant>; PADS],
    }

    impl Pads {
        pub fn read(&mut self, index: usize) -> Option<Gamepad> {
            if self.missing.get(index)?.is_some_and(|at| at.elapsed() < AGAIN) {
                return None;
            }
            let Some(raw) = crate::win32_pad::state(index as u32) else {
                self.missing[index] = Some(Instant::now());
                self.held[index] = None;
                return None;
            };
            self.missing[index] = None;
            let (pad, held) = of_xinput(raw.buttons, raw.triggers, raw.sticks);
            // What was down when it was seen first was not pressed now.
            let before = self.held[index].replace(held).unwrap_or(held);
            Some(Gamepad { pressed: held & !before, ..pad })
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
#[derive(Default)]
pub struct Pads;

#[cfg(not(any(windows, target_os = "linux")))]
impl Pads {
    pub fn read(&mut self, _index: usize) -> Option<Gamepad> {
        None
    }
}

/// From the numbers of XInput, where up is positive
#[cfg(any(windows, test))]
fn of_xinput(buttons: u16, triggers: [u8; 2], sticks: [i16; 4]) -> (Gamepad, u32) {
    // The bit of XInput for each of PAD_BUTTONS; the triggers have none.
    #[rustfmt::skip]
    const BITS: [u16; 16] = [0x1000, 0x2000, 0x4000, 0x8000, 1, 2, 4, 8, 0x100, 0x200, 0, 0, 0x40, 0x80, 0x20, 0x10];
    let part = |n: i16| (f32::from(n) / 32767.0).max(-1.0);
    let triggers = (f32::from(triggers[0]) / 255.0, f32::from(triggers[1]) / 255.0);
    let held = BITS.iter().enumerate().filter(|(_, bit)| buttons & **bit != 0).fold(0, |all, (i, _)| all | 1 << i) | trigger_bits(triggers);
    let pad = Gamepad {
        left: stick(part(sticks[0]), -part(sticks[1])),
        right: stick(part(sticks[2]), -part(sticks[3])),
        triggers,
        held,
        pressed: 0,
    };
    (pad, held)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs::{read_to_string, File, OpenOptions};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const NONBLOCK: i32 = if cfg!(any(target_arch = "mips", target_arch = "mips64")) { 0x80 } else { 0o4000 };
    /// How often a new one is looked for
    const AGAIN: Duration = Duration::from_secs(1);
    /// The kernel gives no more numbers than this.
    const FILES: usize = 16;
    /// Bytes of one message: a time, a value, what it is, and its number
    const MESSAGE: usize = 8;

    // The numbers of the kernel, <linux/input-event-codes.h>
    const BTN_MISC: usize = 0x100;
    const BTN_JOYSTICK: usize = 0x120;
    const BTN_SOUTH: usize = 0x130;
    const BTN_NORTH: usize = 0x133;
    const BTN_WEST: usize = 0x134;
    const BTN_TL2: usize = 0x138;
    const BTN_TR2: usize = 0x139;
    const ABS_RX: usize = 3;
    const HAT_X: usize = 0x10;
    const HAT_Y: usize = 0x11;

    /// The bits of a file in `capabilities`: words of the size of the machine in hex, the highest first
    fn bits(text: &str) -> Vec<usize> {
        let words: Vec<usize> = text.split_whitespace().rev().filter_map(|word| usize::from_str_radix(word, 16).ok()).collect();
        let size = usize::BITS as usize;
        (0..words.len() * size).filter(|i| words[i / size] >> (i % size) & 1 == 1).collect()
    }

    struct Pad {
        number: usize,
        file: File,
        /// Which button and axis each number means
        buttons: Vec<usize>,
        axes: Vec<usize>,
        /// The driver of the Xbox pads calls the left one of the four "north".
        swapped: bool,
        down: Vec<bool>,
        at: Vec<f32>,
        held: u32,
        pressed: u32,
    }

    impl Pad {
        fn axis(&self, code: usize) -> Option<f32> {
            self.axes.iter().position(|c| *c == code).map(|i| self.at[i])
        }

        fn is_down(&self, code: usize) -> bool {
            self.buttons.iter().position(|c| *c == code).is_some_and(|i| self.down[i])
        }

        /// Most have the right stick on RX and RY and the triggers on Z and RZ. Those that speak the plain protocol of Bluetooth have the
        /// stick there, and the triggers on the pedals of a car.
        fn plain(&self) -> bool {
            !self.axes.contains(&ABS_RX)
        }

        fn triggers(&self) -> (f32, f32) {
            let codes = if self.plain() { (10, 9) } else { (2, 5) };
            let one = |axis, button| match self.axis(axis) {
                Some(at) => (at + 1.0) / 2.0,
                None => f32::from(u8::from(self.is_down(button))),
            };
            (one(codes.0, BTN_TL2), one(codes.1, BTN_TR2))
        }

        fn bits(&self) -> u32 {
            let (x, y) = if self.swapped { (BTN_NORTH, BTN_WEST) } else { (BTN_WEST, BTN_NORTH) };
            // In the order of PAD_BUTTONS. The triggers are added below.
            let codes = [BTN_SOUTH, 0x131, x, y, 0x220, 0x221, 0x222, 0x223, 0x136, 0x137, 0, 0, 0x13d, 0x13e, 0x13a, 0x13b];
            let own = codes.iter().enumerate().filter(|(_, code)| **code != 0 && self.is_down(**code)).fold(0, |all, (i, _)| all | 1 << i);
            let (hat_x, hat_y) = (self.axis(HAT_X).unwrap_or(0.0), self.axis(HAT_Y).unwrap_or(0.0));
            let hat = u32::from(hat_y < -0.5) | u32::from(hat_y > 0.5) << 1 | u32::from(hat_x < -0.5) << 2 | u32::from(hat_x > 0.5) << 3;
            own | hat << UP | trigger_bits(self.triggers())
        }

        fn hear(&mut self, message: &[u8; MESSAGE]) {
            let [_, _, _, _, low, high, kind, number] = *message;
            let (value, number) = (i16::from_le_bytes([low, high]), usize::from(number));
            // How it is when it is opened comes with this bit, and is no news.
            let first = kind & 0x80 != 0;
            match kind & 0x7f {
                1 if number < self.down.len() => self.down[number] = value != 0,
                2 if number < self.at.len() => self.at[number] = (f32::from(value) / 32767.0).max(-1.0),
                _ => return,
            }
            let now = self.bits();
            if !first {
                self.pressed |= now & !self.held;
            }
            self.held = now;
        }

        /// False when it is gone
        fn listen(&mut self) -> bool {
            let mut buffer = [0; MESSAGE * 64];
            loop {
                match self.file.read(&mut buffer) {
                    Ok(0) => return true,
                    Ok(n) => buffer[..n].as_chunks::<MESSAGE>().0.iter().for_each(|message| self.hear(message)),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return e.kind() == std::io::ErrorKind::WouldBlock,
                }
            }
        }

        fn say(&mut self) -> Gamepad {
            let at = |code| self.axis(code).unwrap_or(0.0);
            let right = if self.plain() { (at(2), at(5)) } else { (at(ABS_RX), at(4)) };
            Gamepad {
                left: stick(at(0), at(1)),
                right: stick(right.0, right.1),
                triggers: self.triggers(),
                held: self.held,
                pressed: std::mem::take(&mut self.pressed),
            }
        }
    }

    /// Each one keeps its place while it is there. A new one takes the first that is free.
    pub struct Pads {
        devices: PathBuf,
        classes: PathBuf,
        pads: [Option<Pad>; PADS],
        looked: Option<Instant>,
    }

    impl Default for Pads {
        fn default() -> Pads {
            Pads::in_folders("/dev/input".into(), "/sys/class/input".into())
        }
    }

    impl Pads {
        pub(super) fn in_folders(devices: PathBuf, classes: PathBuf) -> Pads {
            Pads { devices, classes, pads: [None, None, None, None], looked: None }
        }

        fn open(&self, number: usize) -> Option<Pad> {
            let name = format!("js{number}");
            let about = self.classes.join(&name).join("device");
            let keys = bits(&read_to_string(about.join("capabilities/key")).ok()?);
            // Wheels, and the sensors of some pads, are joysticks for the kernel too.
            if !keys.contains(&BTN_SOUTH) {
                return None;
            }
            // In the order in which the kernel counts them
            let main = keys.iter().filter(|key| **key >= BTN_JOYSTICK);
            let buttons: Vec<usize> = main.chain(keys.iter().filter(|key| (BTN_MISC..BTN_JOYSTICK).contains(*key))).copied().collect();
            let axes = bits(&read_to_string(about.join("capabilities/abs")).ok()?);
            let vendor = read_to_string(about.join("id/vendor")).unwrap_or_default();
            let file = OpenOptions::new().read(true).custom_flags(NONBLOCK).open(self.devices.join(&name)).ok()?;
            // A trigger that has not said anything yet is not half down.
            let at =
                axes.iter().map(|code| if matches!(code, 2 | 5 | 9 | 10) && (*code > 5 || axes.contains(&ABS_RX)) { -1.0 } else { 0.0 });
            Some(Pad {
                number,
                file,
                at: at.collect(),
                down: vec![false; buttons.len()],
                buttons,
                axes,
                swapped: !matches!(vendor.trim(), "054c" | "057e"),
                held: 0,
                pressed: 0,
            })
        }

        fn look(&mut self) {
            if self.looked.is_some_and(|at| at.elapsed() < AGAIN) {
                return;
            }
            self.looked = Some(Instant::now());
            for number in 0..FILES {
                if self.pads.iter().flatten().any(|pad| pad.number == number) {
                    continue;
                }
                let Some(free) = self.pads.iter().position(Option::is_none) else { return };
                self.pads[free] = self.open(number);
            }
        }

        pub fn read(&mut self, index: usize) -> Option<Gamepad> {
            if self.pads.get(index)?.is_none() {
                self.look();
            }
            let pad = self.pads[index].as_mut()?;
            if !pad.listen() {
                self.pads[index] = None;
                return None;
            }
            Some(pad.say())
        }

        #[cfg(test)]
        pub(super) fn look_now(&mut self) {
            self.looked = None;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn capabilities_are_read_from_the_highest_word() {
            assert_eq!(bits("3 5\n"), [0, 2, usize::BITS as usize, usize::BITS as usize + 1]);
            assert_eq!(bits("7cdb000000000000 0 0 0 0\n").len(), 11, "what the driver of the Xbox pads says");
            assert!(bits("").is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(pad: &Gamepad) -> Vec<&str> {
        pad.held().collect()
    }

    #[test]
    fn a_stick_rests_in_the_middle_and_ends_at_one() {
        assert_eq!(stick(0.1, -0.1), (0.0, 0.0));
        assert_eq!(stick(1.0, 0.0), (1.0, 0.0));
        let (x, y) = stick(1.0, 1.0);
        assert!((x.hypot(y) - 1.0).abs() < 1e-6 && x == y);
        assert!(stick(0.16, 0.0).0 < 0.02, "it begins softly");
    }

    #[test]
    fn xinput_has_the_same_names() {
        let (pad, _) = of_xinput(0x1000 | 0x0001 | 0x0010 | 0x0200, [255, 100], [0, 32767, -32768, 0]);
        assert_eq!(held(&pad), ["a", "up", "right_bumper", "left_trigger", "start"]);
        assert_eq!((pad.left, pad.right), ((0.0, -1.0), (-1.0, 0.0)), "up is negative, as on a canvas");
        assert!(pad.triggers.0 == 1.0 && (pad.triggers.1 - 0.392).abs() < 0.001);
        for (bit, name) in [(0x2000, "b"), (0x4000, "x"), (0x8000, "y"), (0x20, "back"), (0x40, "left_stick"), (8, "right")] {
            assert_eq!(held(&of_xinput(bit, [0, 0], [0; 4]).0), [name]);
        }
    }

    /// Folders as the kernel has them, with plain files in place of the devices
    #[cfg(target_os = "linux")]
    struct Fake(std::path::PathBuf);

    #[cfg(target_os = "linux")]
    impl Fake {
        fn new(name: &str) -> Fake {
            let folder = std::env::temp_dir().join(format!("tanda-pads-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder.join("dev")).unwrap();
            Fake(folder)
        }

        fn plug(&self, number: usize, keys: &str, abs: &str, vendor: &str) {
            let about = self.0.join(format!("sys/js{number}/device"));
            std::fs::create_dir_all(about.join("capabilities")).unwrap();
            std::fs::create_dir_all(about.join("id")).unwrap();
            std::fs::write(about.join("capabilities/key"), keys).unwrap();
            std::fs::write(about.join("capabilities/abs"), abs).unwrap();
            std::fs::write(about.join("id/vendor"), vendor).unwrap();
            std::fs::write(self.0.join(format!("dev/js{number}")), []).unwrap();
        }

        fn say(&self, number: usize, messages: &[(u8, u8, i16)]) {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().append(true).open(self.0.join(format!("dev/js{number}"))).unwrap();
            for (kind, of, value) in messages {
                let [low, high] = value.to_le_bytes();
                file.write_all(&[1, 2, 3, 4, low, high, *kind, *of]).unwrap();
            }
        }

        fn pads(&self) -> Pads {
            Pads::in_folders(self.0.join("dev"), self.0.join("sys"))
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The bits of these numbers, as the kernel writes them
    #[cfg(target_os = "linux")]
    fn caps(codes: &[usize]) -> String {
        let size = usize::BITS as usize;
        let mut words = vec![0usize; codes.iter().max().unwrap() / size + 1];
        codes.iter().for_each(|code| words[code / size] |= 1 << (code % size));
        words.iter().rev().map(|word| format!("{word:x}")).collect::<Vec<_>>().join(" ")
    }

    #[cfg(target_os = "linux")]
    const XBOX: [usize; 11] = [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e];

    #[test]
    #[cfg(target_os = "linux")]
    fn an_xbox_pad_on_linux() {
        let fake = Fake::new("xbox");
        let mut pads = fake.pads();
        assert_eq!(pads.read(0), None);
        fake.plug(0, &caps(&XBOX), &caps(&[0, 1, 2, 3, 4, 5, 0x10, 0x11]), "045e\n");
        assert_eq!(pads.read(0), None, "it looks again after a second");
        pads.look_now();
        assert_eq!(pads.read(0), Some(Gamepad::default()), "nothing is down before it says something");
        // How it is at the beginning: button 0 is down, and the triggers are up.
        fake.say(0, &[(0x81, 0, 1), (0x82, 2, -32767), (0x82, 5, -32767)]);
        let pad = pads.read(0).unwrap();
        assert_eq!((held(&pad), pad.pressed().count(), pad.triggers), (vec!["a"], 0, (0.0, 0.0)));
        // Buttons 2 and 3 are x and y; the second is up again before anybody asks.
        fake.say(0, &[(1, 0, 0), (1, 2, 1), (1, 3, 1), (1, 3, 0), (2, 1, -32767), (2, 3, 32767), (2, 5, 32767), (2, 6, -32767)]);
        let pad = pads.read(0).unwrap();
        assert_eq!(held(&pad), ["x", "left", "right_trigger"]);
        assert_eq!(pad.pressed().collect::<Vec<_>>(), ["x", "y", "left", "right_trigger"]);
        assert_eq!((pad.left, pad.right, pad.triggers), ((0.0, -1.0), (1.0, 0.0), (0.0, 1.0)));
        assert_eq!(pads.read(0).unwrap().pressed().count(), 0, "only once");
        assert_eq!((pads.read(1), pads.read(PADS)), (None, None));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn other_pads_on_linux() {
        let fake = Fake::new("others");
        // A wheel is none. A PlayStation pad says where its buttons are, and a plain one has the right stick on Z and RZ.
        fake.plug(0, &caps(&[0x120, 0x121]), &caps(&[0, 1]), "046d\n");
        fake.plug(1, &caps(&XBOX), &caps(&[0, 1, 2, 3, 4, 5, 0x10, 0x11]), "054c\n");
        fake.plug(2, &caps(&[&XBOX[..], &[0x138, 0x139]].concat()), &caps(&[0, 1, 2, 5]), "2dc8\n");
        let mut pads = fake.pads();
        fake.say(1, &[(1, 2, 1)]);
        fake.say(2, &[(2, 2, 32767), (2, 3, -32767), (1, 6, 1)]);
        assert_eq!(held(&pads.read(0).unwrap()), ["y"], "north is the upper one");
        let plain = pads.read(1).unwrap();
        assert!((plain.right.0 - 0.707).abs() < 0.001 && (plain.right.1 + 0.707).abs() < 0.001);
        assert_eq!((held(&plain), plain.triggers), (vec!["left_trigger"], (1.0, 0.0)));
    }
}
