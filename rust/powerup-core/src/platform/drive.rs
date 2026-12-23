//! Core rules that run on top of the platform adapters (DESIGN v2.30). The
//! macOS app carries the same rules in Swift today; these are what the
//! Windows and Linux apps call, and the mocks test them on every OS.

use super::{
    ControllerHost, InjectedKey, InjectionTarget, Injector, KeyStep, PlatformResult, SocketEvent,
    SocketHost,
};
use crate::protocol::listener::{Listener, ListenerEffect};
use crate::status::AppStatus;
use crate::text_safety::flatten_line_breaks;

/// The light a controller in the slot shows for a status, dark when the
/// light is off (macOS: `AppState.lightColor`). Each channel 0 to 1.
pub fn light_color(status: AppStatus, light_enabled: bool) -> [f64; 3] {
    if !light_enabled {
        return [0.0, 0.0, 0.0];
    }
    match status {
        AppStatus::NoController => [0.0, 0.0, 0.0],
        AppStatus::Idle => [0.0, 1.0, 0.2],
        AppStatus::Listening => [1.0, 0.0, 0.0],
        AppStatus::Thinking => [1.0, 0.45, 0.0],
        AppStatus::Speaking => [0.55, 0.0, 1.0],
    }
}

/// Shows a status: the controller in the slot gets its color, every other
/// connected controller goes dark, so a second pad on the desk never shows
/// a misleading color (ADR 0013; macOS: `setLight` and `darken`).
pub fn show_status(
    host: &mut dyn ControllerHost,
    active: Option<&str>,
    status: AppStatus,
    light_enabled: bool,
) {
    let color = light_color(status, light_enabled);
    for device in host.connected() {
        if Some(device.id.as_str()) == active {
            host.set_light(&device.id, color);
        } else {
            host.set_light(&device.id, [0.0, 0.0, 0.0]);
        }
    }
}

/// One haptic cue on the controller in the slot only, and only when
/// haptics are on (macOS: `AppState.haptic`).
pub fn rumble_active(
    host: &mut dyn ControllerHost,
    active: Option<&str>,
    intensity: f64,
    seconds: f64,
    haptics_enabled: bool,
) {
    if let (true, Some(device)) = (haptics_enabled, active) {
        host.rumble(device, intensity.clamp(0.0, 1.0), seconds.max(0.0));
    }
}

/// The steps that type `text` into a terminal (remote mode, HK-198): line
/// breaks flattened first, then the modifiers cleared, one Unicode event
/// per UTF-16 unit (a surrogate pair stays two units, in order), Enter when
/// `submit`, and the modifiers restored. Text that is empty once flattened
/// types nothing, so silence never becomes a prompt.
pub fn typing_plan(text: &str, submit: bool) -> Vec<KeyStep> {
    let flattened = flatten_line_breaks(text);
    if flattened.trim().is_empty() {
        return Vec::new();
    }
    let mut steps = vec![KeyStep::ClearModifiers { keep_shift: false }];
    steps.extend(flattened.encode_utf16().map(KeyStep::Unit));
    if submit {
        steps.push(KeyStep::Key(InjectedKey::Enter));
    }
    steps.push(KeyStep::RestoreModifiers);
    steps
}

/// The steps for one key, Shift+Tab included: Shift is pressed around Tab
/// only when it is not already physically down, and a held Shift is kept
/// through the clear, so the person's own Shift is never released under
/// them and the Tab still has it.
pub fn key_plan(key: InjectedKey, with_shift: bool, shift_held: bool) -> Vec<KeyStep> {
    let keep_shift = with_shift && shift_held;
    let mut steps = vec![KeyStep::ClearModifiers { keep_shift }];
    let press_shift = with_shift && !shift_held;
    if press_shift {
        steps.push(KeyStep::ShiftDown);
    }
    steps.push(KeyStep::Key(key));
    if press_shift {
        steps.push(KeyStep::ShiftUp);
    }
    steps.push(KeyStep::RestoreModifiers);
    steps
}

/// Types `text` through an injector; nothing for empty text.
pub fn type_text(
    injector: &mut dyn Injector,
    text: &str,
    submit: bool,
    target: &InjectionTarget,
) -> PlatformResult<()> {
    let steps = typing_plan(text, submit);
    if steps.is_empty() {
        return Ok(());
    }
    injector.perform(&steps, target)
}

/// Feeds one socket event to the listener's policy, for the effects that
/// follow ([`carry_out_listener_effects`] runs them).
pub fn listener_step(listener: &mut Listener, event: SocketEvent) -> Vec<ListenerEffect> {
    match event {
        SocketEvent::Ready { generation } => listener.bind_ready(generation),
        SocketEvent::Failed { generation, error } => listener.bind_failed(generation, &error),
        SocketEvent::RetryFired { generation } => listener.retry_fired(generation),
        SocketEvent::Accepted { generation } => listener.accepted(generation),
        SocketEvent::Received { connection, bytes } => listener.received(connection, &bytes),
        SocketEvent::EndOfStream { connection } => listener.end_of_stream(connection),
        SocketEvent::Closed { connection } => listener.closed(connection),
        SocketEvent::DeadlineFired { connection } => listener.deadline_fired(connection),
    }
}

/// Carries out the listener's socket effects on a socket host and hands
/// back the rest, in order, for the app: `Publish`, the deliveries,
/// `DeviceGone` and `Welcome`.
pub fn carry_out_listener_effects(
    host: &mut dyn SocketHost,
    effects: Vec<ListenerEffect>,
) -> Vec<ListenerEffect> {
    let mut app = Vec::new();
    for effect in effects {
        match effect {
            ListenerEffect::Listen { generation, port } => host.listen(generation, port),
            ListenerEffect::StopListening => host.stop_listening(),
            ListenerEffect::ScheduleBindRetry {
                generation,
                seconds,
            } => host.schedule_retry(generation, seconds),
            ListenerEffect::Admit { connection } => host.admit(connection),
            ListenerEffect::Refuse => host.refuse(),
            ListenerEffect::ArmIdleDeadline {
                connection,
                seconds,
            } => host.arm_deadline(connection, seconds),
            ListenerEffect::Send { connection, bytes } => host.send(connection, &bytes),
            ListenerEffect::Broadcast { connections, bytes } => {
                for connection in connections {
                    host.send(connection, &bytes);
                }
            }
            ListenerEffect::Close { connection } => host.close(connection),
            ListenerEffect::Cancel { connection } => host.cancel(connection),
            other => app.push(other),
        }
    }
    app
}
