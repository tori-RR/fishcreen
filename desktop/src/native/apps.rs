use super::win_error;
use std::collections::HashSet;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::{
    ProcessStatus::K32EnumProcesses,
    Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
};

pub(super) fn image_path(pid: u32, buffer: &mut [u16]) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut size = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(process) };
    if ok == 0 || size == 0 {
        return None;
    }
    String::from_utf16(&buffer[..size as usize]).ok()
}

// PID is only for distinguishing identically named apps in the picker.
pub fn running_apps() -> Result<Vec<(String, u32)>, String> {
    let mut ids = vec![0u32; 1024];
    loop {
        let capacity = std::mem::size_of_val(ids.as_slice()) as u32;
        let mut used = 0;
        if unsafe { K32EnumProcesses(ids.as_mut_ptr(), capacity, &mut used) } == 0 {
            return Err(win_error("读取进程列表失败"));
        }
        if used < capacity {
            ids.truncate(used as usize / size_of::<u32>());
            break;
        }
        ids.resize(ids.len() * 2, 0);
    }
    let mut buffer = vec![0; 32768];
    let mut seen = HashSet::new();
    Ok(ids
        .into_iter()
        .filter(|&pid| pid != 0 && pid != std::process::id())
        .filter_map(|pid| Some((image_path(pid, &mut buffer)?, pid)))
        .filter(|(path, _)| seen.insert(path.to_lowercase()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_lookup_resolves_current_image_and_picker_deduplicates() {
        let path = image_path(std::process::id(), &mut vec![0; 32768]).unwrap();
        assert_eq!(
            std::path::Path::new(&path),
            std::env::current_exe().unwrap()
        );
        let mut paths = HashSet::new();
        for (path, pid) in running_apps().unwrap() {
            assert_ne!(pid, std::process::id());
            assert!(paths.insert(path.to_lowercase()));
        }
    }
}
