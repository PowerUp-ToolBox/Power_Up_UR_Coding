//! PowerUp's developer harness for the Windows adapters (spec #102): drives
//! them from the command line until the app exists. Not shipped.
//!
//!     powerup-dev devices          microphones, speakers and game controllers
//!     powerup-dev controller [s]   every control of every pad, for s seconds
//!                                  (default 60), with the app's slot, hold
//!                                  and light rules
//!     powerup-dev type [--app NAME] [--no-enter] [TEXT]
//!                                  types TEXT (a mixed-language default)
//!                                  into the window in front after 3 s, or
//!                                  into NAME's window, then Enter
//!     powerup-dev hooks install|uninstall|status [--settings PATH] [--port N]
//!                                  PowerUp's Claude Code hooks, pointing at
//!                                  this program (the real settings file
//!                                  unless --settings names another)
//!     powerup-dev listen [seconds] the listener on the relay's port, printing
//!                                  every hook event (default 300 s)
//!     powerup-dev hook-relay       what a hook runs (reads the event on stdin)
//!     powerup-dev claude [--model M] [--claude PATH] [--cwd DIR]
//!                                  a Claude session through the core: each
//!                                  line typed is a prompt, `/model NAME`
//!                                  changes the model live, `/interrupt`
//!                                  stops the turn, `/quit` ends it
//!     powerup-dev acp [--agent A] [--command CMD] [--cwd DIR]
//!                                  an ACP agent through the core (opencode
//!                                  by default; claudeBridge, codexBridge,
//!                                  or custom with --command): each line is
//!                                  a prompt, `/allow` and `/deny` answer a
//!                                  permission request, `/model NAME`,
//!                                  `/interrupt` and `/quit` as for claude
//!     powerup-dev models [download ID]
//!                                  the speech models; a download shows the
//!                                  size and asks first
//!     powerup-dev dictate [--device UID] [--model ID] [--whisper PATH] [--language L]
//!                                  Enter starts recording, Enter stops it,
//!                                  then the transcript (or "nothing heard")
//!     powerup-dev say [--voice NAME] [--rate R] [--output ID] TEXT | --demo
//!                                  speak TEXT (or an English and a Chinese
//!                                  sentence) in the voice the core picks,
//!                                  on SAPI output ID if given; Enter stops
//!                                  mid-sentence
//!     powerup-dev voices           the installed voices
//!     powerup-dev outputs          SAPI's speakers, the ids `say --output`
//!                                  and the app's Output picker use
//!     powerup-dev help             this list

use std::process::ExitCode;
use std::time::{Duration, Instant};

use powerup_core::hold::{HoldEffect, HoldState};
use powerup_core::intent::ControlPhase;
use powerup_core::mapping::{default_mapping, resolve_action_or_default, DeviceMappings};
use std::path::PathBuf;

use powerup_core::config::DEFAULT_LISTENER_PORT;
use powerup_core::harness::acp::agents::agent_launch;
use powerup_core::harness::{HarnessConfiguration, HarnessEvent};
use powerup_core::hooks::{parse_relay_config, InstallState};
use powerup_core::platform::acp_driver::{agent_command, AcpDriver};
use powerup_core::platform::claude_driver::ClaudeDriver;
use powerup_core::platform::drive::{
    carry_out_listener_effects, listener_step, rumble_active, show_status, type_text,
};
use powerup_core::platform::speaking::pick_voice;
use powerup_core::platform::voice::{capture_outcome, CaptureOutcome, CAPTURE_RATE, ERROR_HAPTIC};
use powerup_core::platform::{
    AudioInput, ModelStore, ProcessHost, SpeechRecognizer, SpeechSynthesizer,
};
use powerup_core::platform::{
    ControllerEvent, ControllerHost, HookInstallerHost, InjectionTarget, SocketHost,
};
use powerup_core::profile::DUALSENSE_PROFILE_ID;
use powerup_core::protocol::listener::{Listener, ListenerEffect};
use powerup_core::slots::{select_active_controller, ConnectedController};
use powerup_core::status::AppStatus;
use powerup_platform_windows::hook_relay::{
    default_config_path, new_token, post_from_stdin, relay,
};
use powerup_platform_windows::{
    CurlModelStore, LoopbackSockets, ProcessSynthesizer, StdProcesses, WhisperRecognizer,
    WindowsAudioInput, WindowsControllers, WindowsHookHost, WindowsInjector,
};

use powerup_platform_windows::devices::{
    audio_inputs, audio_outputs, game_controllers, likely_profile,
};

fn print_audio(
    title: &str,
    list: powerup_core::platform::PlatformResult<Vec<powerup_core::platform::AudioDevice>>,
) -> bool {
    println!("{title}:");
    match list {
        Ok(devices) if devices.is_empty() => println!("  (none)"),
        Ok(devices) => {
            for device in devices {
                let default = if device.is_default { "  [default]" } else { "" };
                println!("  {}  {}{default}", device.uid, device.name);
            }
        }
        Err(error) => {
            println!("  {error}");
            return false;
        }
    }
    true
}

fn devices() -> ExitCode {
    let mut ok = print_audio("Microphones", audio_inputs());
    ok &= print_audio("Speakers", audio_outputs());
    println!("Game controllers:");
    match game_controllers() {
        Ok(pads) if pads.is_empty() => println!("  (none)"),
        Ok(pads) => {
            for pad in pads {
                println!(
                    "  {:04x}:{:04x}  {}  (profile {})\n    {}",
                    pad.vendor_id,
                    pad.product_id,
                    if pad.name.is_empty() {
                        "(no name)"
                    } else {
                        &pad.name
                    },
                    likely_profile(pad.vendor_id, pad.product_id),
                    pad.path
                );
            }
        }
        Err(error) => {
            println!("  {error}");
            ok = false;
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The controller in the slot (Automatic: the most recent connection).
fn active(host: &dyn ControllerHost) -> Option<String> {
    let connected: Vec<ConnectedController> = host
        .connected()
        .into_iter()
        .map(|device| ConnectedController {
            id: device.id,
            profile_id: device.profile_id,
            display_name: device.display_name,
        })
        .collect();
    select_active_controller(&connected, None).map(|controller| controller.id.clone())
}

/// Every control of every pad, as the app would treat it: the pad in the
/// slot drives the hold rule with the default layout, its light follows the
/// status and it rumbles when push-to-talk starts; any other pad is
/// printed as inert. A real capture is #169's; here the status just
/// changes.
fn controller(seconds: u64) -> ExitCode {
    let mut host = WindowsControllers::new();
    let mut mappings = DeviceMappings::new();
    mappings.insert(DUALSENSE_PROFILE_ID.to_owned(), default_mapping());
    let mut hold = HoldState::default();
    let mut status = AppStatus::NoController;
    let mut slot: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    println!("Press buttons on any pad; {seconds}s. Ctrl-C ends it early.");
    while Instant::now() < deadline {
        for event in host.poll() {
            match event {
                ControllerEvent::Connected(device) => {
                    println!(
                        "connected     {}  ({}, profile {})",
                        device.id, device.display_name, device.profile_id
                    )
                }
                ControllerEvent::Disconnected { id } => println!("disconnected  {id}"),
                ControllerEvent::Wired { device } => println!("wired         {device}"),
                ControllerEvent::Battery {
                    device,
                    level,
                    charging,
                } => {
                    println!(
                        "battery       {device}  {:.0}%{}",
                        level * 100.0,
                        if charging { " charging" } else { "" }
                    )
                }
                ControllerEvent::Control {
                    device,
                    control,
                    pressed,
                } => {
                    let verb = if pressed { "pressed " } else { "released" };
                    if slot.as_deref() != Some(device.as_str()) {
                        println!("{verb}      {device}  {control}   (not in the slot: inert)");
                        continue;
                    }
                    let profile = host
                        .connected()
                        .into_iter()
                        .find(|pad| pad.id == device)
                        .map(|pad| pad.profile_id)
                        .unwrap_or_default();
                    let action = resolve_action_or_default(&mappings, &profile, &control);
                    let phase = if pressed {
                        ControlPhase::Began
                    } else {
                        ControlPhase::Ended
                    };
                    let step = hold.step(&action, &control, phase, false);
                    hold = step.state;
                    println!("{verb}      {device}  {control}   → {}", step.effect.name());
                    match step.effect {
                        HoldEffect::BeginCapture(_) => {
                            status = AppStatus::Listening;
                            rumble_active(&mut host, slot.as_deref(), 0.5, 0.05, true);
                        }
                        HoldEffect::EndCapture | HoldEffect::CancelCapture => {
                            status = AppStatus::Idle
                        }
                        HoldEffect::Deliver(intent) => {
                            println!("              intent {}", intent.name())
                        }
                        HoldEffect::Ignore => {}
                    }
                }
            }
        }
        let now_active = active(&host);
        if now_active != slot {
            if slot.is_some() {
                // The slot's pad left or changed: a held capture ends.
                hold = hold.release_all().state;
            }
            slot = now_active;
            println!("slot          {}", slot.as_deref().unwrap_or("(empty)"));
        }
        status = match (&slot, status) {
            (None, _) => AppStatus::NoController,
            (Some(_), AppStatus::NoController) => AppStatus::Idle,
            (Some(_), other) => other,
        };
        show_status(&mut host, slot.as_deref(), status, true);
        std::thread::sleep(Duration::from_millis(8));
    }
    ExitCode::SUCCESS
}

/// Remote mode's typing, for the manual checks: the core's plan through the
/// Windows injector. Hold Ctrl while it types to see that the text stays
/// text.
fn type_into(arguments: &[String]) -> ExitCode {
    let mut target = InjectionTarget::Foreground;
    let mut submit = true;
    let mut words = Vec::new();
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "--app" => match rest.next() {
                Some(name) => target = InjectionTarget::App(name.clone()),
                None => {
                    eprintln!("--app needs a name, e.g. --app WindowsTerminal");
                    return ExitCode::FAILURE;
                }
            },
            "--no-enter" => submit = false,
            word => words.push(word.to_owned()),
        }
    }
    let text = if words.is_empty() {
        String::from("PowerUp test: héllo, 你好, こんにちは, 😀👍🏽 𝄞")
    } else {
        words.join(" ")
    };
    if target == InjectionTarget::Foreground {
        println!("Click into the window to type into; typing in 3 s…");
        std::thread::sleep(Duration::from_secs(3));
    }
    match type_text(&mut WindowsInjector, &text, submit, &target) {
        Ok(()) => {
            println!(
                "typed {} UTF-16 units{}",
                text.encode_utf16().count(),
                if submit { " and Enter" } else { "" }
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn option(arguments: &[String], name: &str) -> Option<String> {
    arguments
        .iter()
        .position(|argument| argument == name)
        .and_then(|index| arguments.get(index + 1).cloned())
}

/// The arguments that are neither a `takes_value` option nor its value.
fn positional(arguments: &[String], takes_value: &[&str]) -> Vec<String> {
    let mut words = Vec::new();
    let mut skip = false;
    for argument in arguments {
        if skip {
            skip = false;
        } else if takes_value.contains(&argument.as_str()) {
            skip = true;
        } else {
            words.push(argument.clone());
        }
    }
    words
}

/// `hooks install|uninstall|status`.
fn hooks(arguments: &[String]) -> ExitCode {
    let mut host = WindowsHookHost::default();
    // Its own record: the app's (`hook-command.txt`) names the app's
    // command, which this harness must never take for a moved copy of
    // itself (DESIGN v2.58 A).
    host.command_record = host.relay_config.with_file_name("hook-command-dev.txt");
    if let Some(settings) = option(arguments, "--settings") {
        host.settings = PathBuf::from(settings);
    }
    let port = option(arguments, "--port")
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(DEFAULT_LISTENER_PORT as u16);
    let result = match arguments.first().map(String::as_str) {
        Some("install") => {
            // Keep the token of an earlier install, so a running listener
            // still matches.
            let Some(token) = std::fs::read(&host.relay_config)
                .ok()
                .and_then(|bytes| parse_relay_config(&bytes))
                .map(|(_, token)| token)
                .or_else(new_token)
            else {
                eprintln!("The system's random source failed; no token was made.");
                return ExitCode::FAILURE;
            };
            host.install(port, &token).map(|()| {
                format!(
                    "installed for port {port} in {}",
                    host.settings_path().display()
                )
            })
        }
        Some("uninstall") => host
            .uninstall()
            .map(|()| format!("removed from {}", host.settings_path().display())),
        Some("status") => {
            let configured = std::fs::read(&host.relay_config)
                .ok()
                .and_then(|bytes| parse_relay_config(&bytes));
            let (port, token) = configured.unwrap_or((port, String::new()));
            host.state(port, &token).map(|state| {
                let state = match state {
                    InstallState::Installed => "installed",
                    InstallState::OutOfDate => "out of date (run hooks install)",
                    InstallState::NotInstalled => "not installed",
                };
                format!(
                    "{state}: {} (relay config {})",
                    host.settings_path().display(),
                    host.relay_config.display()
                )
            })
        }
        _ => {
            eprintln!("powerup-dev hooks install|uninstall|status [--settings PATH] [--port N]");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(message) => {
            println!("{message}");
            println!("hook command: {}", host.relay_command());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The listener on the relay's port and token, printing every hook event.
fn listen(seconds: u64) -> ExitCode {
    let config = default_config_path();
    let Some((port, token)) = std::fs::read(&config)
        .ok()
        .and_then(|bytes| parse_relay_config(&bytes))
    else {
        eprintln!(
            "No relay configuration at {}; run `powerup-dev hooks install` first.",
            config.display()
        );
        return ExitCode::FAILURE;
    };
    let mut listener = Listener::new();
    let mut sockets = LoopbackSockets::new();
    let mut app = carry_out_listener_effects(&mut sockets, listener.start(port, &token));
    println!("Listening on 127.0.0.1:{port} for {seconds}s; run a Claude turn now.");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        for event in sockets.poll() {
            let effects = listener_step(&mut listener, event);
            app.extend(carry_out_listener_effects(&mut sockets, effects));
        }
        for effect in app.drain(..) {
            match effect {
                ListenerEffect::DeliverHook { hook, .. } => println!(
                    "{:<17} session {}  {}",
                    format!("{:?}", hook.kind),
                    hook.session_id.as_deref().unwrap_or("-"),
                    hook.text
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .take(80)
                        .collect::<String>()
                ),
                ListenerEffect::Publish(status) => {
                    if let Some(problem) = status.problem {
                        println!("listener: {}", problem.message());
                    }
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ExitCode::SUCCESS
}

fn show(event: HarnessEvent) {
    use std::io::Write;
    match event {
        HarnessEvent::SessionReady { session_id, model } => {
            println!("[session {session_id}, model {model}]")
        }
        HarnessEvent::ReplyDelta(text) => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        HarnessEvent::Reply(text) => println!("\n{text}"),
        HarnessEvent::ToolUse { name, detail } => println!("[tool {name}: {detail}]"),
        HarnessEvent::TurnCompleted {
            cost_usd, is_error, ..
        } => println!(
            "[turn done{}{}]",
            if is_error { ", with an error" } else { "" },
            cost_usd.map_or_else(String::new, |cost| format!(", ${cost:.4}"))
        ),
        HarnessEvent::ControlResult {
            action, ok, detail, ..
        } => {
            println!(
                "[{action}: {}{}]",
                if ok { "ok" } else { "failed" },
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(" — {detail}")
                }
            )
        }
        HarnessEvent::RuntimeError(message) => println!("[error] {message}"),
        HarnessEvent::Ended { exit_code } => println!("[ended, code {exit_code}]"),
        other => println!("[{other:?}]"),
    }
}

/// A Claude session through the core's adapter and the process host.
fn claude(arguments: &[String]) -> ExitCode {
    let mut host = StdProcesses::new();
    let configuration = HarnessConfiguration {
        project_dir: option(arguments, "--cwd").unwrap_or_else(|| {
            std::env::current_dir()
                .map(|folder| folder.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        model: option(arguments, "--model").unwrap_or_else(|| String::from("default")),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: option(arguments, "--claude"),
        agent_command: None,
    };
    let (lines, typed) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let mut driver = ClaudeDriver::new(format!("powerup-dev-{}", std::process::id()));
    let started = driver.start(&mut host, &configuration);
    let not_found = started
        .iter()
        .any(|event| matches!(event, HarnessEvent::RuntimeError(_)));
    started.into_iter().for_each(show);
    if not_found && !driver.is_running() {
        return ExitCode::FAILURE;
    }
    println!(
        "Type a prompt and press Enter. /model NAME changes the model, /interrupt stops the turn, /quit ends."
    );
    let mut quitting = false;
    loop {
        let mut events = driver.poll(&mut host);
        while let Ok(line) = typed.try_recv() {
            let line = line.trim().to_owned();
            if line == "/quit" {
                quitting = true;
                events.extend(driver.stop(&mut host));
            } else if line == "/interrupt" {
                events.extend(driver.interrupt(&mut host));
            } else if let Some(model) = line.strip_prefix("/model ") {
                events.extend(driver.set_model(&mut host, model.trim()));
            } else if !line.is_empty() {
                events.extend(driver.send(&mut host, &line));
            }
        }
        let ended = events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Ended { .. }));
        events.into_iter().for_each(show);
        if ended {
            return if quitting {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An ACP agent session through the core's adapter and the process host,
/// with the app's agent lookup and environment (DESIGN v2.67).
fn acp(arguments: &[String]) -> ExitCode {
    let mut host = StdProcesses::new();
    let agent = option(arguments, "--agent").unwrap_or_else(|| String::from("opencode"));
    let custom = option(arguments, "--command").unwrap_or_default();
    let environment = powerup_platform_windows::processes::current_agent_environment();
    let command = agent_launch(&agent, &custom).and_then(|launch| {
        agent_command(
            &launch,
            &|program| host.resolve(program),
            &powerup_platform_windows::processes::runnable,
            environment.home.as_deref(),
            environment.windows,
        )
    });
    let Some(command) = command else {
        eprintln!("Couldn't find the {agent} command.");
        return ExitCode::FAILURE;
    };
    println!("[running {}]", command.join(" "));
    let configuration = HarnessConfiguration {
        project_dir: option(arguments, "--cwd").unwrap_or_else(|| {
            std::env::current_dir()
                .map(|folder| folder.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        model: String::from("default"),
        permission_mode: String::from("default"),
        effort: String::from("default"),
        resume_session_id: None,
        binary_path_override: None,
        agent_command: Some(command),
    };
    let (lines, typed) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let mut driver = AcpDriver::new();
    let started = driver.start(&mut host, &configuration, &environment);
    started.into_iter().for_each(show);
    if !driver.is_running() {
        return ExitCode::FAILURE;
    }
    println!(
        "Type a prompt and press Enter. /allow or /deny answers a request, /model NAME, /interrupt, /quit."
    );
    let mut asking: Vec<String> = Vec::new();
    let mut quitting = false;
    loop {
        let mut events = driver.poll(&mut host);
        while let Ok(line) = typed.try_recv() {
            let line = line.trim().to_owned();
            if line == "/quit" {
                quitting = true;
                events.extend(driver.stop(&mut host));
            } else if line == "/allow" || line == "/deny" {
                if let Some(id) = asking.pop() {
                    events.extend(driver.respond_to_permission(&mut host, &id, line == "/allow"));
                }
            } else if line == "/interrupt" {
                events.extend(driver.interrupt(&mut host));
            } else if let Some(model) = line.strip_prefix("/model ") {
                events.extend(driver.set_model(&mut host, model.trim()));
            } else if !line.is_empty() {
                events.extend(driver.send(&mut host, &line));
            }
        }
        let ended = events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Ended { .. }));
        if quitting && !ended {
            // A stop's exit is silent: give the agent the kill grace to
            // leave on its own, then the grace kill, before quitting.
            events.into_iter().for_each(show);
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                driver.poll(&mut host).into_iter().for_each(show);
                std::thread::sleep(Duration::from_millis(10));
            }
            return ExitCode::SUCCESS;
        }
        for event in events {
            if let HarnessEvent::PermissionRequest {
                id, name, detail, ..
            } = &event
            {
                println!("[asks {name}: {detail}] /allow or /deny");
                asking.push(id.clone());
            } else {
                show(event);
            }
        }
        if ended {
            return if quitting {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// The speech models, and a download only on request, size first.
fn models(arguments: &[String]) -> ExitCode {
    let mut store = CurlModelStore::default();
    match arguments.first().map(String::as_str) {
        None => {
            println!("Speech models in {}:", store.folder.display());
            for model in store.models() {
                let state = if model.installed {
                    "installed"
                } else {
                    "not downloaded"
                };
                let size = if model.installed {
                    megabytes(model.bytes)
                } else {
                    format!("about {}", megabytes(model.bytes))
                };
                println!("  {:<6} {size:<16} {state}", model.id);
            }
            ExitCode::SUCCESS
        }
        Some("download") => {
            let Some(id) = arguments.get(1) else {
                eprintln!("powerup-dev models download base|small");
                return ExitCode::FAILURE;
            };
            let size = match store.remote_size(id) {
                Ok(size) => size,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::FAILURE;
                }
            };
            println!(
                "The {id} model is {}. Download it now? [y/N]",
                megabytes(size)
            );
            let mut answer = String::new();
            let _ = std::io::stdin().read_line(&mut answer);
            if !answer.trim().eq_ignore_ascii_case("y") {
                println!("Not downloaded.");
                return ExitCode::SUCCESS;
            }
            let mut last = 0u64;
            let result = store.download(id, &mut |done, total| {
                if done == total || done >= last + total / 50 {
                    last = done;
                    println!(
                        "  {} of {} ({:.0}%)",
                        megabytes(done),
                        megabytes(total),
                        done as f64 * 100.0 / total.max(1) as f64
                    );
                }
            });
            match result {
                Ok(path) => {
                    println!("Saved {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(other) => {
            eprintln!("Unknown models command {other:?}.");
            ExitCode::FAILURE
        }
    }
}

/// Push-to-talk at the keyboard: Enter starts, Enter stops, then the
/// transcript the core would send, or the error haptic it would play.
fn dictate(arguments: &[String]) -> ExitCode {
    let store = CurlModelStore::default();
    let model_id = option(arguments, "--model").unwrap_or_else(|| String::from("small"));
    let Some(model) = store.path(&model_id) else {
        eprintln!("The {model_id} model isn't downloaded. Run `powerup-dev models download {model_id}` first.");
        return ExitCode::FAILURE;
    };
    let cli = option(arguments, "--whisper")
        .map(PathBuf::from)
        .or_else(|| StdProcesses::new().resolve("whisper-cli"));
    let Some(cli) = cli else {
        eprintln!(
            "whisper-cli wasn't found on PATH; pass --whisper C:\\tools\\whisper\\whisper-cli.exe"
        );
        return ExitCode::FAILURE;
    };
    let language = option(arguments, "--language").unwrap_or_else(|| String::from("auto"));
    let device = option(arguments, "--device");
    let mut recognizer = WhisperRecognizer::new(cli, model);
    let mut input = WindowsAudioInput::default();
    let mut line = String::new();
    loop {
        println!("Press Enter to start recording (Ctrl-C ends).");
        line.clear();
        if std::io::stdin()
            .read_line(&mut line)
            .map_or(true, |read| read == 0)
        {
            return ExitCode::SUCCESS;
        }
        if let Err(error) = input.start(device.as_deref(), CAPTURE_RATE) {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
        println!("Recording… press Enter to stop.");
        line.clear();
        let _ = std::io::stdin().read_line(&mut line);
        let samples = input.stop();
        let started = Instant::now();
        let transcript = recognizer.transcribe(&samples, CAPTURE_RATE, &language);
        let took = started.elapsed();
        match transcript {
            Err(error) => println!("[error] {error}"),
            Ok(text) => match capture_outcome(Some(&text)) {
                CaptureOutcome::Send(prompt) => println!(
                    "{prompt}\n  ({:.1} s of audio, transcribed in {:.2} s)",
                    samples.len() as f64 / f64::from(CAPTURE_RATE),
                    took.as_secs_f64()
                ),
                CaptureOutcome::NothingHeard => println!(
                    "[nothing heard: the app buzzes {} times and sends nothing]",
                    ERROR_HAPTIC.len()
                ),
            },
        }
    }
}

/// The installed voices.
fn voices() -> ExitCode {
    let voices = ProcessSynthesizer::windows().voices();
    if voices.is_empty() {
        println!("No voices found.");
    }
    for voice in voices {
        println!("  {:<10} {}", voice.language, voice.name);
    }
    ExitCode::SUCCESS
}

/// SAPI's speakers: the Output picker's list and uids (DESIGN v2.66 B).
fn outputs() -> ExitCode {
    match ProcessSynthesizer::windows().outputs() {
        Ok(outputs) if outputs.is_empty() => println!("No speakers found."),
        Ok(outputs) => {
            for output in outputs {
                let mark = if output.is_default { "*" } else { " " };
                println!("{mark} {}\n    {}", output.name, output.uid);
            }
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// The two-language sentence pair `say --demo` speaks.
const DEMO: [&str; 2] = [
    "PowerUp is speaking through the Windows voice. Press Enter to stop me in the middle of this sentence.",
    "这是第二句话，用中文说的。按回车键可以在中途停下来。",
];

/// Speaks each text in the voice the core picks for its language; Enter
/// stops mid-sentence.
fn say(arguments: &[String]) -> ExitCode {
    let mut speaker = ProcessSynthesizer::windows();
    let chosen = option(arguments, "--voice");
    let rate = option(arguments, "--rate")
        .and_then(|rate| rate.parse().ok())
        .unwrap_or(0.5);
    speaker.set_output(option(arguments, "--output").as_deref());
    let words = positional(arguments, &["--voice", "--rate", "--output"]);
    let texts: Vec<String> = if words.iter().any(|word| word == "--demo") {
        DEMO.iter().map(|text| (*text).to_owned()).collect()
    } else {
        vec![words.join(" ")]
    };
    if texts.iter().all(|text| text.trim().is_empty()) {
        eprintln!("powerup-dev say [--voice NAME] [--rate R] [--output ID] TEXT | --demo");
        return ExitCode::FAILURE;
    }
    let voices = speaker.voices();
    let (enter_tx, enter_rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut line = String::new();
        while std::io::stdin()
            .read_line(&mut line)
            .is_ok_and(|read| read > 0)
        {
            line.clear();
            if enter_tx.send(()).is_err() {
                break;
            }
        }
    });
    for text in texts {
        let voice = pick_voice(&voices, &text, None, chosen.as_deref());
        println!(
            "Voice: {}  ({text})",
            voice.as_deref().unwrap_or("the system default")
        );
        if let Err(error) = speaker.speak(&text, voice.as_deref(), rate) {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
        while enter_rx.try_recv().is_ok() {}
        let started = Instant::now();
        while speaker.is_speaking() {
            if enter_rx.recv_timeout(Duration::from_millis(100)).is_ok() {
                speaker.stop();
                println!("  stopped after {:.1} s", started.elapsed().as_secs_f64());
            }
        }
    }
    ExitCode::SUCCESS
}

/// What a hook runs. `--post` is the detached copy's half.
fn hook_relay(arguments: &[String]) -> ExitCode {
    let config = option(arguments, "--config").map_or_else(default_config_path, PathBuf::from);
    if arguments.iter().any(|argument| argument == "--post") {
        post_from_stdin(&config);
    } else if let Ok(program) = std::env::current_exe() {
        relay(&program, &config);
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("devices") => devices(),
        Some("type") => type_into(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("hooks") => hooks(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("hook-relay") => hook_relay(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("voices") => voices(),
        Some("outputs") => outputs(),
        Some("say") => say(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("models") => models(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("dictate") => dictate(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("claude") => claude(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("acp") => acp(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("listen") => listen(
            std::env::args()
                .nth(2)
                .and_then(|text| text.parse().ok())
                .unwrap_or(300),
        ),
        Some("controller") => {
            let seconds = std::env::args()
                .nth(2)
                .and_then(|text| text.parse().ok())
                .unwrap_or(60);
            controller(seconds)
        }
        None | Some("help" | "--help" | "-h") => {
            println!(
                "powerup-dev devices          list microphones, speakers and game controllers"
            );
            println!(
                "powerup-dev controller [s]   show every control of every pad for s seconds (60)"
            );
            println!("powerup-dev type [--app NAME] [--no-enter] [TEXT]   type into the front window or NAME's");
            println!("powerup-dev hooks install|uninstall|status [--settings PATH] [--port N]");
            println!("powerup-dev listen [s]       print every hook event for s seconds (300)");
            println!("powerup-dev claude [--model M] [--claude PATH] [--cwd DIR]   a session through the core");
            println!("powerup-dev acp [--agent A] [--command CMD] [--cwd DIR]   an ACP agent through the core");
            println!("powerup-dev models [download ID]   the speech models");
            println!(
                "powerup-dev say [--voice NAME] [--rate R] [--output ID] TEXT | --demo   speak; Enter stops"
            );
            println!("powerup-dev voices   the installed voices");
            println!("powerup-dev outputs  SAPI's speakers (* the default) and their ids");
            println!(
                "powerup-dev dictate [--device UID] [--model ID] [--whisper PATH] [--language L]"
            );
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("Unknown command {other:?}; try `powerup-dev help`.");
            ExitCode::FAILURE
        }
    }
}
