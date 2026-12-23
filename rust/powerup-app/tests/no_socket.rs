//! The web view opens no socket (#171, spec #103 "Security"): all core
//! access is Tauri IPC, so the local listener's Origin rejection stays
//! meaningful. Checked two ways: the page's CSP allows no connection but
//! IPC and loads nothing remote, and no front-end file uses a network API.

use std::path::Path;

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn directive<'a>(csp: &'a str, name: &str) -> Vec<&'a str> {
    csp.split(';')
        .map(str::trim)
        .find_map(|part| {
            part.strip_prefix(name)
                .map(|rest| rest.split_whitespace().collect())
        })
        .unwrap_or_default()
}

#[test]
fn the_csp_allows_ipc_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config: serde_json::Value = serde_json::from_str(&read(&root.join("tauri.conf.json")))
        .unwrap_or_else(|e| panic!("{e}"));
    let csp = config["app"]["security"]["csp"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(
        directive(csp, "connect-src"),
        ["ipc:", "http://ipc.localhost"],
        "{csp}"
    );
    assert_eq!(directive(csp, "default-src"), ["'self'"]);
    assert_eq!(
        directive(csp, "script-src"),
        ["'self'"],
        "no inline or remote script"
    );
    for name in ["object-src", "frame-src"] {
        assert_eq!(directive(csp, name), ["'none'"], "{name}");
    }
    assert!(
        !csp.contains("ws:") && !csp.contains("wss:") && !csp.contains("https:"),
        "{csp}"
    );
    assert!(
        config["app"]["windows"][0].get("url").is_none(),
        "the window loads the bundled page, never a URL"
    );
}

#[test]
fn no_front_end_file_uses_the_network() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let forbidden = [
        "WebSocket",
        "fetch(",
        "XMLHttpRequest",
        "EventSource",
        "sendBeacon",
        "RTCPeerConnection",
        "ws://",
        "wss://",
        "http://",
        "https://",
        "innerHTML",
        "eval(",
    ];
    let mut checked = 0;
    for entry in std::fs::read_dir(&ui)
        .unwrap_or_else(|e| panic!("{e}"))
        .flatten()
    {
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("js" | "html" | "css")
        ) {
            continue;
        }
        let text = read(&path);
        for word in forbidden {
            assert!(!text.contains(word), "{} uses {word}", path.display());
        }
        checked += 1;
    }
    assert!(
        checked >= 4,
        "index.html, app.js, view.js and style.css are checked"
    );
}
