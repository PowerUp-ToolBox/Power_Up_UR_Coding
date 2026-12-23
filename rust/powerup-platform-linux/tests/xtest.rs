//! The XTEST injector against a real X server (#179): types a mixed string
//! into an xterm and reads it back. It needs an X display and xterm, so it
//! runs only with `POWERUP_XTEST=1`; the Linux CI job runs it under Xvfb:
//!
//! ```sh
//! xvfb-run -a env POWERUP_XTEST=1 cargo test -p powerup-platform-linux --test xtest
//! ```
#![cfg(target_os = "linux")]

use std::process::Command;
use std::time::{Duration, Instant};

use powerup_core::platform::drive::type_text;
use powerup_core::platform::InjectionTarget;
use powerup_platform_linux::X11Injector;

/// ASCII the layout has (Shift included), Latin-1 it doesn't, CJK, an
/// emoji (a surrogate pair in the plan) and shell characters that must
/// stay text.
const MIXED: &str =
    "PowerUp typed: café, ñandú — 你好，世界 👍 (a+b)*2 = \"ok\"; ~`$HOME` & 'x' | y";

#[test]
fn xtest_types_a_mixed_string_into_an_xterm() {
    if std::env::var_os("POWERUP_XTEST").is_none() {
        eprintln!("skipped: run with POWERUP_XTEST=1, an X display and xterm");
        return;
    }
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
