//! The Linux developer harness (spec #104): `powerup-linux-dev probe`
//! prints what the capability probe decides for this session.

use std::process::ExitCode;

use powerup_platform_linux::probe::{probe, Session};

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    match command.as_str() {
        "probe" => {
            // The portals and uinput are looked up by the adapters that use
            // them; here only the environment is read.
            let session = Session::from_env(|name| std::env::var(name).ok());
            let answer = probe(&session);
            println!(
                "session: {:?}, desktop: {:?}",
                answer.session_type, answer.desktop
            );
            println!("typing: {:?}, keys: {:?}", answer.typing, answer.keys);
            println!("{}", answer.message);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: powerup-linux-dev probe");
            ExitCode::from(2)
        }
    }
}
