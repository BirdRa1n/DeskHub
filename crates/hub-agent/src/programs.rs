//! Finds programs that control the same lights or fans. They are only named, never stopped.

/// Control nearly every light. The service of SignalRGB stays behind when the app is closed,
/// so only the app counts.
const EVERYWHERE: &[(&str, &str)] = &[("OpenRGB", "OpenRGB"), ("SignalRgb", "SignalRGB")];

/// The first running program among the general ones and `rivals`.
pub fn rival(rivals: &[(&str, &str)]) -> Option<String> {
    let running = running();
    let found = |(file, _): &&(&str, &str)| running.iter().any(|r| r.eq_ignore_ascii_case(file));
    EVERYWHERE.iter().chain(rivals).find(found).map(|(_, name)| (*name).to_owned())
}

/// File names without extension.
#[cfg(windows)]
fn running() -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut names = Vec::new();
    // SAFETY: the entry has its size set, and the snapshot is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut entry =
            PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            names.push(name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem).to_owned());
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    names
}

/// Linux and macOS come with their phases.
#[cfg(not(windows))]
fn running() -> Vec<String> {
    Vec::new()
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn sees_running_programs() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_stem().unwrap().to_str().unwrap();
        assert!(super::running().iter().any(|name| name == me));
    }
}
