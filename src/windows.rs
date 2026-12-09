use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
};
use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::UI::Shell::{
    IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_SHOWNORMAL};

/// Lets the overlay window's per-pixel alpha reach the desktop.
///
/// It is a mouse-passthrough window, so Windows marks it layered; a layered
/// window discards plain GL alpha and paints black unless DWM is told to
/// composite it with a full-window blur region.
pub fn enable_overlay_transparency() {
    let title: Vec<u16> = "Pers Afterburner Overlay\0".encode_utf16().collect();
    unsafe {
        let window: HWND = FindWindowW(std::ptr::null(), title.as_ptr());
        if window.is_null() {
            return;
        }
        let region = CreateRectRgn(0, 0, -1, -1);
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: 1,
            hRgnBlur: region,
            fTransitionOnMaximized: 0,
        };
        DwmEnableBlurBehindWindow(window, &blur);
        DeleteObject(region as _);
    }
}

pub fn elevated() -> bool {
    // This checks the effective token of the current process.
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn system_directory() -> Option<PathBuf> {
    let mut buffer = vec![0_u16; 32768];
    // The buffer is writable and its length includes space for the terminating NUL.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    (len > 0 && len < buffer.len()).then(|| PathBuf::from(OsString::from_wide(&buffer[..len])))
}

pub fn resumed_target() -> Option<(u32, u64)> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref()?.to_str()? != "--resume-capture" {
        return None;
    }
    let pid = args.next()?.to_str()?.parse().ok()?;
    let started = args.next()?.to_str()?.parse().ok()?;
    Some((pid, started))
}

pub fn restart_elevated(selection: Option<(u32, u64)>) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    if !executable
        .parent()
        .is_some_and(|path| path.join("PresentMon.exe").is_file())
    {
        return Err("Extract the Windows ZIP so PresentMon.exe is beside the app.".into());
    }
    let path: Vec<u16> = executable.as_os_str().encode_wide().chain([0]).collect();
    let directory = system_directory().ok_or("Could not locate the Windows system directory.")?;
    let directory: Vec<u16> = directory.as_os_str().encode_wide().chain([0]).collect();
    let parameters: Vec<u16> = selection
        .map_or_else(String::new, |(pid, start)| {
            format!("--resume-capture {pid} {start}")
        })
        .encode_utf16()
        .chain([0])
        .collect();

    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: windows_sys::w!("runas"),
        lpFile: path.as_ptr(),
        lpParameters: parameters.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // Windows presents its own UAC prompt. These strings are NUL-terminated and live through the call.
    if unsafe { ShellExecuteExW(&mut request) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
        Err("Administrator approval was canceled. Use the button to try again.".into())
    } else {
        Err(format!("Could not restart as administrator: {error}"))
    }
}
