//! Cross-platform desktop window launcher:
//! - Linux: native GTK4 + WebKitGTK 6.0 window (compiled via `src/desktop.c`).
//! - Windows: launches Edge/Chrome in frameless standalone `--app=` window mode
//!   (falling back to the default system browser).

#[cfg(has_desktop)]
mod ffi {
    use std::ffi::{c_char, c_int, CString};

    extern "C" {
        fn cd_open_desktop_window(
            url: *const c_char,
            title: *const c_char,
            width: c_int,
            height: c_int,
        ) -> c_int;
    }

    pub fn open_window(url: &str, title: &str, width: i32, height: i32) -> i32 {
        let c_url = CString::new(url).expect("url contains null byte");
        let c_title = CString::new(title).expect("title contains null byte");
        unsafe { cd_open_desktop_window(c_url.as_ptr(), c_title.as_ptr(), width, height) }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use std::path::PathBuf;
    use std::process::Command;

    fn find_chromium_app_browser() -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(env_key) {
                let p = PathBuf::from(&base);
                candidates.push(p.join("Microsoft\\Edge\\Application\\msedge.exe"));
                candidates.push(p.join("Google\\Chrome\\Application\\chrome.exe"));
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    /// Launches a standalone frameless browser app window (or falls back to default browser).
    /// Returns `true` if a child app-window process was waited on until exit, or `false` if detached.
    pub fn open_window(url: &str, width: i32, height: i32) -> bool {
        if let Some(browser) = find_chromium_app_browser() {
            let app_arg = format!("--app={url}");
            let size_arg = format!("--window-size={width},{height}");
            let started = std::time::Instant::now();
            if let Ok(mut child) = Command::new(browser)
                .args([
                    app_arg.as_str(),
                    size_arg.as_str(),
                    "--new-window",
                    "--no-first-run",
                ])
                .spawn()
            {
                let _ = child.wait();
                // If Edge/Chrome handed off to an existing browser instance, child exits
                // immediately; keep the local server alive in that case.
                return started.elapsed() >= std::time::Duration::from_secs(2);
            }
        }
        // Fallback: open in default Windows browser (detached; server stays alive until Ctrl+C)
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
        false
    }
}

/// Returns true if a desktop UI launch path is available on this platform/session.
pub fn desktop_available() -> bool {
    #[cfg(has_desktop)]
    {
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(all(not(has_desktop), target_os = "windows"))]
    {
        true
    }
    #[cfg(all(not(has_desktop), not(target_os = "windows")))]
    {
        false
    }
}

/// Opens the native desktop window pointing to `url`.
/// Returns `Some(true)` if the window blocked until closed (caller should shut down server),
/// `Some(false)` if opened detached in the system browser (caller should keep server alive),
/// or `None` if no desktop window is available.
pub fn launch_desktop_window(url: &str, title: &str, width: i32, height: i32) -> Option<bool> {
    if !desktop_available() {
        return None;
    }
    #[cfg(has_desktop)]
    {
        let _ = ffi::open_window(url, title, width, height);
        Some(true)
    }
    #[cfg(all(not(has_desktop), target_os = "windows"))]
    {
        let _ = title;
        Some(win::open_window(url, width, height))
    }
    #[cfg(all(not(has_desktop), not(target_os = "windows")))]
    {
        let _ = (url, title, width, height);
        None
    }
}
