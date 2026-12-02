//! Opening a link from the preview in the system's own program.

use std::process::{Command, Stdio};

/// Whether a link may be opened: web and mail addresses only, so that a
/// document cannot start a program or open a file through its links.
pub fn allowed(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let scheme_ok = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    scheme_ok && !url.chars().any(|c| c.is_control() || c.is_whitespace()) && url.len() <= 4096
}

/// Open `url` in the default browser or mail program.
pub fn open(url: &str) -> Result<(), String> {
    if !allowed(url) {
        return Err("only web and mail links can be opened".to_string());
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        // Not `cmd /c start`, which would read `&` in a web address as a command.
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(url);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open the link: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_are_allowed() {
        for url in [
            "https://typst.app/docs?a=1&b=2",
            "HTTP://example.com",
            "mailto:someone@example.com",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ftp://example.com",
            "/Applications/Calculator.app",
            "x-apple.systempreferences:",
            "https://example.com/a b",
            "https://example.com/\n--flag",
            "-a https://example.com",
        ] {
            assert!(!allowed(url), "{url:?}");
        }
    }
}
