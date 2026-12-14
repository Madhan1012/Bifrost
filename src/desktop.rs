//! Native Linux desktop window integration via lightweight GTK4 + WebKitGTK 6.0 FFI.

use std::env;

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

/// Returns true if a graphical desktop session is available and GTK4/WebKitGTK support was compiled.
pub fn desktop_available() -> bool {
    #[cfg(has_desktop)]
    {
        env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(not(has_desktop))]
    {
        false
    }
}

/// Opens a native GTK4 + WebKitGTK window pointing to `url`. Blocks until the window closes.
pub fn launch_desktop_window(url: &str, title: &str, width: i32, height: i32) -> Option<i32> {
    if !desktop_available() {
        return None;
    }
    #[cfg(has_desktop)]
    {
        Some(ffi::open_window(url, title, width, height))
    }
    #[cfg(not(has_desktop))]
    {
        let _ = (url, title, width, height);
        None
    }
}
