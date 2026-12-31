use super::*;
use std::io;
use windows_sys::Win32::{
    System::SystemInformation::GetSystemDirectoryW,
    UI::{
        Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

fn executable(key: Key) -> io::Result<String> {
    let mut dir = [0u16; 32768];
    // Use the Windows system path even when the project contains a same-named executable.
    let len = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if len == 0 || len >= dir.len() {
        return Err(io::Error::last_os_error());
    }
    let mut path = String::from_utf16(&dir[..len]).map_err(io::Error::other)?;
    path.push_str(if key == Key::P {
        r"\WindowsPowerShell\v1.0\powershell.exe"
    } else {
        r"\cmd.exe"
    });
    Ok(path)
}

fn elevate(shell: &str, cwd: &str) -> io::Result<()> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let file = wide(shell);
    let dir = wide(cwd);
    // Pass the directory separately. No project text is interpreted as a command.
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: windows_sys::w!("runas"),
        lpFile: file.as_ptr(),
        lpDirectory: dir.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // Both UTF-16 buffers stay live through the synchronous call.
    if unsafe { ShellExecuteExW(&mut request) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn launch(app: &mut App, id: u64, key: Key, admin: bool) {
    let result = executable(key).and_then(|shell| {
        if !admin {
            app.start_session(id, Kind::Terminal, Some(shell));
            return Ok(());
        }
        let Some((index, _)) = app.state.locate(id) else {
            return Ok(());
        };
        let cwd = &app.state.spaces[index].path;
        if !std::path::Path::new(cwd).is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        elevate(&shell, cwd)
    });
    if let Err(error) = result
        && error.raw_os_error() != Some(1223)
    {
        app.notice(format!(
            "{} {error}",
            tr(app, "无法打开终端。", "Could not open terminal.")
        ));
    }
}
