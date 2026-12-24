//! Opening a link with the program the system has for it.

use std::io;

/// Opens `address` in the browser or mail program. Only what
/// [`nxg_core::terminal::is_openable`] accepts: the address comes from
/// whatever printed it, and on Windows the shell would also run files.
/// It is never passed through a command shell.
pub fn open(address: &str) -> io::Result<()> {
    if !nxg_core::terminal::is_openable(address) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a web or mail address",
        ));
    }
    platform::open(address)
}

#[cfg(not(windows))]
mod platform {
    use std::io;
    use std::process::{Command, Stdio};

    const OPENER: &str = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    pub fn open(address: &str) -> io::Result<()> {
        let mut child = Command::new(OPENER)
            .arg(address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| io::Error::new(error.kind(), format!("{OPENER}: {error}")))?;
        // It may run as long as the browser does; waiting for it leaves no
        // zombie behind.
        std::thread::Builder::new()
            .name("open-url".into())
            .spawn(move || match child.wait() {
                Ok(status) if !status.success() => {
                    eprintln!("nxgterm: {OPENER} failed: {status}");
                }
                Ok(_) => {}
                Err(error) => eprintln!("nxgterm: {OPENER}: {error}"),
            })?;
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::ptr::null;

    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// Call it on the window's thread, where winit initialized COM.
    pub fn open(address: &str) -> io::Result<()> {
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
        let (verb, address) = (wide("open"), wide(address));
        // SAFETY: both strings are NUL-terminated UTF-16 that outlives the
        // call; a null window, parameters and directory are allowed.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                address.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        // Values above 32 mean success; the rest are error codes.
        if result > 32 {
            return Ok(());
        }
        Err(io::Error::other(format!("ShellExecute error {result}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anything_but_web_and_mail_addresses_is_refused() {
        for bad in ["file:///bin/sh", "/bin/sh", "-h", "", "C:\\x.exe"] {
            let error = open(bad).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
    }
}
