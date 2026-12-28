//! Spoken summaries' one-shot process (DESIGN v2.65, HK-280 to HK-285):
//! `claude -p` with a fast model, the prompt on stdin, the answer on
//! stdout, in the temp folder, bounded by a deadline and a cancel flag.
//! The rules (which replies, the prompt, which answers are spoken) are the
//! core's `powerup_core::speech`; the generation that drops a late answer
//! is the runtime's. This runs on the app's summary worker thread, never
//! under the runtime's lock. On Windows the child runs in a Job Object, so
//! the deadline and the cancel end `cmd.exe` and the `node` under an npm
//! `claude.cmd` together (#287, DESIGN v2.69 C).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use powerup_platform_windows::ProcessTree;

use crate::remote::drain;

/// Summarizing never holds a reply hostage: past this the child is killed
/// and the full reply is spoken (macOS `SummaryService.timeout`).
pub const SUMMARY_TIMEOUT: Duration = Duration::from_secs(30);

/// After the child exits, how long its output may still take (a grandchild
/// holding the pipe) before it is given up on (HK-283).
pub const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// How often the running child is checked for its exit, the deadline and
/// the cancel flag.
const POLL: Duration = Duration::from_millis(5);

/// One summary to make: the runtime's generation it answers, the prompt
/// (the core's `summary_prompt`), the model and the claude path override
/// as the config held them, and the flag the runtime sets to cancel it.
#[derive(Debug, Clone)]
pub struct SummaryJob {
    pub generation: u64,
    pub prompt: String,
    pub model: String,
    pub claude_path: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

impl SummaryJob {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// One-shot, tool-less, text out (HK-280): no `--input-format`, never
/// `bypassPermissions`. The same list as macOS `SummaryService.arguments`.
pub fn summary_arguments(model: &str) -> Vec<String> {
    [
        "-p",
        "--model",
        model,
        "--output-format",
        "text",
        "--permission-mode",
        "default",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// The binary a summary runs: the override, trimmed, when it is a file;
/// otherwise what `resolve` finds (the app passes the core's lookup, as
/// `ClaudeDriver`'s `ResolveBinary` does). `None` is no summary.
pub fn chosen_binary(
    claude_path: Option<&str>,
    resolve: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    claude_path
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(resolve)
}

/// Runs `job` to its answer: the child's stdout as text, or `None` for
/// every failure (no binary, a spawn error, a non-zero exit, the deadline,
/// a cancel). The caller checks the answer with the core's
/// `usable_summary`.
pub fn run(
    job: &SummaryJob,
    resolve: impl FnOnce() -> Option<PathBuf>,
    timeout: Duration,
) -> Option<String> {
    if job.is_cancelled() {
        return None;
    }
    let binary = chosen_binary(job.claude_path.as_deref(), resolve)?;
    run_binary(&binary, job, timeout)
}

fn run_binary(binary: &Path, job: &SummaryJob, timeout: Duration) -> Option<String> {
    let mut command = Command::new(binary);
    command
        .args(summary_arguments(&job.model))
        // A neutral folder: the call never touches a project.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // A batch shim with an argument std can't escape is a spawn error:
    // no summary, so the full reply is spoken.
    let mut child = command.spawn().ok()?;
    // Dropped on every return, which also ends anything a finished
    // summarizer left running (DESIGN v2.69 C).
    let tree = ProcessTree::contain(&child);
    // The prompt is written from its own thread, so a child that neither
    // reads nor exits can't hold the deadline or the cancel. One that stops
    // reading makes the write fail quietly: Rust ignores SIGPIPE, so it is
    // an error, never a signal (HK-282, #213). Dropping the pipe closes it.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = job.prompt.clone().into_bytes();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&prompt);
        });
    }
    let stdout = drain(child.stdout.take());
    let _stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let succeeded = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() >= deadline || job.is_cancelled() => {
                tree.kill(&mut child);
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => {
                tree.kill(&mut child);
                let _ = child.wait();
                return None;
            }
        }
    };
    if !succeeded {
        return None;
    }
    let bytes = stdout.recv_timeout(DRAIN_GRACE).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invocation_is_one_shot_toolless_text_out() {
        assert_eq!(
            summary_arguments("haiku"),
            [
                "-p",
                "--model",
                "haiku",
                "--output-format",
                "text",
                "--permission-mode",
                "default"
            ]
        );
        let arguments = summary_arguments("haiku");
        assert!(!arguments
            .iter()
            .any(|argument| argument == "--input-format"));
        assert!(!arguments
            .iter()
            .any(|argument| argument == "bypassPermissions"));
    }

    #[test]
    fn the_override_wins_when_it_is_a_file() {
        let folder =
            std::env::temp_dir().join(format!("powerup-summary-unit-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        let file = folder.join("claude");
        std::fs::write(&file, "").unwrap_or_else(|error| panic!("{error}"));
        let resolved = PathBuf::from("resolved");
        let padded = format!("  {}\n", file.display());

        assert_eq!(
            chosen_binary(Some(&padded), || Some(resolved.clone())),
            Some(file.clone())
        );
        // A blank, a folder or a missing file falls back to the lookup.
        for fallback in ["", "   ", "/no/such/claude"] {
            assert_eq!(
                chosen_binary(Some(fallback), || Some(resolved.clone())),
                Some(resolved.clone()),
                "{fallback:?}"
            );
        }
        let folder_text = folder.display().to_string();
        assert_eq!(
            chosen_binary(Some(&folder_text), || Some(resolved.clone())),
            Some(resolved.clone())
        );
        assert_eq!(
            chosen_binary(None, || Some(resolved.clone())),
            Some(resolved)
        );
        assert_eq!(chosen_binary(None, || None), None);
        assert_eq!(chosen_binary(Some("/no/such/claude"), || None), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_cancelled_job_runs_nothing() {
        let job = SummaryJob {
            generation: 1,
            prompt: String::new(),
            model: "haiku".into(),
            claude_path: None,
            cancel: Arc::new(AtomicBool::new(true)),
        };
        let mut resolved = false;
        assert_eq!(
            run(
                &job,
                || {
                    resolved = true;
                    None
                },
                SUMMARY_TIMEOUT
            ),
            None
        );
        assert!(!resolved, "a cancelled job doesn't even look for claude");
    }
}
