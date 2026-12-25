//! The XTEST injector against a real X server (#179): types a mixed string
//! into an xterm and reads it back. Also the Shortcuts device's X11 reads
//! (#301): the layout check and the wait for the modifiers to come up. It
//! needs an X display and xterm, so it runs only with `POWERUP_XTEST=1`;
//! the Linux CI job runs it under Xvfb:
//!
//! ```sh
//! xvfb-run -a env POWERUP_XTEST=1 cargo test -p powerup-platform-linux --test xtest
//! ```
#![cfg(target_os = "linux")]

use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use powerup_core::platform::drive::type_text;
use powerup_core::platform::InjectionTarget;
use powerup_platform_linux::X11Injector;

/// ASCII the layout has (Shift included), Latin-1 it doesn't, CJK, an
/// emoji (a surrogate pair in the plan) and shell characters that must
/// stay text.
const MIXED: &str =
    "PowerUp typed: café, ñandú — 你好，世界 👍 (a+b)*2 = \"ok\"; ~`$HOME` & 'x' | y";

/// One test at a time drives the X server: a Ctrl held by one would type
/// into the other's xterm.
static X_SERVER: Mutex<()> = Mutex::new(());

#[test]
fn xtest_types_a_mixed_string_into_an_xterm() {
    if std::env::var_os("POWERUP_XTEST").is_none() {
        eprintln!("skipped: run with POWERUP_XTEST=1, an X display and xterm");
        return;
    }
    let _server = X_SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("powerup-xtest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let out = dir.join("typed.txt");
    let script = format!(
        "IFS= read -r line; printf %s \"$line\" > '{}'",
        out.display()
    );
    let mut xterm = Command::new("xterm")
        .args(["-class", "PowerUpXtest", "-u8", "-e", "sh", "-c", &script])
        .env("LC_ALL", "C.UTF-8")
        .spawn()
        .unwrap_or_else(|e| panic!("xterm: {e}"));
    let mut injector = X11Injector::new();
    let target = InjectionTarget::App(String::from("PowerUpXtest"));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match type_text(&mut injector, MIXED, true, &target) {
            Ok(()) => break,
            Err(error) if Instant::now() < deadline => {
                eprintln!("not yet: {error}");
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(error) => {
                let _ = xterm.kill();
                panic!("typing failed: {error}");
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while xterm.try_wait().ok().flatten().is_none() {
        if Instant::now() > deadline {
            let _ = xterm.kill();
            panic!("xterm never read the line: Enter didn't arrive");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let typed = std::fs::read_to_string(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(typed, MIXED);
}

/// Xvfb's US layout has every key but Quote, which the grab looks up by
/// `leftsinglequotemark`; a held Ctrl holds a send back until it's up.
#[test]
fn the_shortcut_reads_see_the_layout_and_the_held_modifiers() {
    use powerup_platform_linux::xkeys::{
        keycode_for_keysym, missing_shortcut_keys, wait_modifiers_up, MODIFIERS_UP_TIMEOUT_MS,
    };
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::wrapper::ConnectionExt as _;

    if std::env::var_os("POWERUP_XTEST").is_none() {
        eprintln!("skipped: run with POWERUP_XTEST=1 and an X display");
        return;
    }
    let _server = X_SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    let missing = missing_shortcut_keys(&["KeyP", "Space", "F5", "Digit1", "Backquote", "Quote"])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(missing, ["Quote"]);
    assert!(wait_modifiers_up(), "nothing is held");

    let (connection, screen) = x11rb::connect(None).unwrap_or_else(|e| panic!("{e}"));
    let root = connection.setup().roots[screen].root;
    let (min, max) = (
        connection.setup().min_keycode,
        connection.setup().max_keycode,
    );
    let mapping = connection
        .get_keyboard_mapping(min, max - min + 1)
        .unwrap_or_else(|e| panic!("{e}"))
        .reply()
        .unwrap_or_else(|e| panic!("{e}"));
    let control = keycode_for_keysym(min, mapping.keysyms_per_keycode, &mapping.keysyms, 0xffe3)
        .unwrap_or_else(|| panic!("no Control_L key"));
    let key = |kind: u8| {
        connection
            .xtest_fake_input(kind, control, x11rb::CURRENT_TIME, root, 0, 0, 0)
            .unwrap_or_else(|e| panic!("{e}"));
        connection.sync().unwrap_or_else(|e| panic!("{e}"));
    };
    key(KEY_PRESS_EVENT);
    let started = Instant::now();
    let came_up = wait_modifiers_up();
    let waited = started.elapsed();
    key(KEY_RELEASE_EVENT);
    assert!(!came_up, "Ctrl was held the whole time");
    assert!(
        waited >= Duration::from_millis(MODIFIERS_UP_TIMEOUT_MS - 50),
        "{waited:?}"
    );
    assert!(wait_modifiers_up(), "Ctrl is up again");
}
