//! The speech model store (#169, DESIGN v2.35): whisper.cpp models,
//! downloaded only when the person asks, with the size shown first and
//! progress while it runs. Portable: it drives `curl` (in Windows 10 and
//! later as `curl.exe`), so no TLS code is linked, and the test serves a
//! file from 127.0.0.1 on every OS. On Windows curl runs in a Job Object
//! (#287, DESIGN v2.69 C), so quitting PowerUp mid-download ends it.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use powerup_core::platform::{ModelInfo, ModelStore, PlatformError, PlatformResult};

use crate::processes::ProcessTree;

/// The models offered: id, file name, and the approximate size shown
/// before the real one is asked for.
pub const CATALOG: [(&str, &str, u64); 2] = [
    ("base", "ggml-base.bin", 148_000_000),
    ("small", "ggml-small.bin", 488_000_000),
];

/// Where whisper.cpp's models are published.
pub const MODELS_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";

/// Models in a folder, fetched with curl.
#[derive(Debug, Clone)]
pub struct CurlModelStore {
    pub folder: PathBuf,
    pub base_url: String,
    pub curl: PathBuf,
}

impl Default for CurlModelStore {
    fn default() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| PathBuf::from(home).join(".local").join("share"))
            })
            .unwrap_or_default();
        CurlModelStore {
            folder: base.join("PowerUp").join("models"),
            base_url: String::from(MODELS_URL),
            curl: PathBuf::from("curl"),
        }
    }
}

fn entry(id: &str) -> PlatformResult<(&'static str, &'static str, u64)> {
    CATALOG
        .iter()
        .copied()
        .find(|(known, _, _)| *known == id)
        .ok_or_else(|| PlatformError::Failed(format!("There's no speech model called {id}.")))
}

/// The last `Content-Length` of a header dump that may hold several
/// responses (redirects).
pub fn content_length(headers: &str) -> Option<u64> {
    headers.lines().rev().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse().ok())?
    })
}

impl CurlModelStore {
    fn url(&self, file: &str) -> String {
        format!("{}{file}", self.base_url)
    }

    /// The model's real size, asked of the server (a HEAD request), for
    /// the confirmation before downloading.
    pub fn remote_size(&self, id: &str) -> PlatformResult<u64> {
        let (_, file, _) = entry(id)?;
        let output = Command::new(&self.curl)
            .args(["-sIL", "--max-time", "20"])
            .arg(self.url(file))
            .stdin(Stdio::null())
            .output()
            .map_err(|error| PlatformError::Failed(format!("Couldn't run curl: {error}")))?;
        content_length(&String::from_utf8_lossy(&output.stdout))
            .filter(|size| *size > 0)
            .ok_or_else(|| {
                PlatformError::Failed(String::from(
                    "Couldn't reach the model server. Check the connection and try again.",
                ))
            })
    }
}

impl ModelStore for CurlModelStore {
    fn models(&self) -> Vec<ModelInfo> {
        CATALOG
            .iter()
            .map(|(id, file, approximate)| {
                let installed = self
                    .folder
                    .join(file)
                    .metadata()
                    .ok()
                    .filter(|metadata| metadata.is_file());
                ModelInfo {
                    id: (*id).to_owned(),
                    bytes: installed
                        .as_ref()
                        .map_or(*approximate, std::fs::Metadata::len),
                    installed: installed.is_some(),
                }
            })
            .collect()
    }

    fn download(
        &mut self,
        id: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> PlatformResult<PathBuf> {
        let (_, file, _) = entry(id)?;
        let total = self.remote_size(id)?;
        std::fs::create_dir_all(&self.folder).map_err(|error| {
            PlatformError::Failed(format!(
                "Couldn't create {}: {error}",
                self.folder.display()
            ))
        })?;
        let target = self.folder.join(file);
        let part = target.with_extension("bin.part");
        let _ = std::fs::remove_file(&part);
        let mut child = Command::new(&self.curl)
            .args(["-fsSL", "--retry", "2", "-o"])
            .arg(&part)
            .arg(self.url(file))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| PlatformError::Failed(format!("Couldn't run curl: {error}")))?;
        // No kill path: the tree only matters when PowerUp quits while curl
        // runs, and the OS closes the job's handle then.
        let _tree = ProcessTree::contain(&child);
        progress(0, total);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    let done = part.metadata().map_or(0, |metadata| metadata.len());
                    progress(done.min(total), total);
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(error) => {
                    return Err(PlatformError::Failed(format!(
                        "Couldn't wait for curl: {error}"
                    )))
                }
            }
        };
        let got = part.metadata().map_or(0, |metadata| metadata.len());
        if !status.success() || got != total {
            let _ = std::fs::remove_file(&part);
            return Err(PlatformError::Failed(format!(
                "The download stopped at {got} of {total} bytes. Try again."
            )));
        }
        std::fs::rename(&part, &target)
            .map_err(|error| PlatformError::Failed(format!("Couldn't keep the model: {error}")))?;
        progress(total, total);
        Ok(target)
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        let (_, file, _) = entry(id).ok()?;
        let path = self.folder.join(file);
        path.is_file().then_some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_content_length_wins_across_redirects() {
        let headers = "HTTP/1.1 302 Found\r\ncontent-length: 1219\r\nlocation: x\r\n\r\nHTTP/2 200\r\nContent-Length: 487601967\r\n";
        assert_eq!(content_length(headers), Some(487_601_967));
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n"), None);
    }

    #[test]
    fn nothing_is_installed_in_an_empty_folder() {
        let store = CurlModelStore {
            folder: std::env::temp_dir().join("powerup-no-models-here"),
            ..Default::default()
        };
        let models = store.models();
        assert_eq!(models.len(), 2);
        assert!(models
            .iter()
            .all(|model| !model.installed && model.bytes > 100_000_000));
        assert_eq!(store.path("small"), None);
        assert!(entry("huge").is_err());
    }
}
