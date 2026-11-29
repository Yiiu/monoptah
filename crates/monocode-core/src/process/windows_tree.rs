//! A reclaude launcher may bootstrap its shared proxy (`reclaude.exe _daemon`)
//! next to the session's claude.exe. Recursing from the launcher would take
//! other sessions offline. Recurse only from its directly launched Claude CLI.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use windows_sys::Win32::{
    Foundation::{FILETIME, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
            WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            PROCESS_TERMINATE,
        },
    },
};

#[derive(Clone)]
pub(super) struct Target {
    pid: u32,
    handle: Arc<OwnedHandle>,
    // Resolve before the process exits; after exit its image may no longer be available.
    image: Option<OsString>,
}

impl Target {
    pub(super) fn open(pid: u32) -> Option<Self> {
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return None;
        }
        let handle = Arc::new(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut buf = vec![0; 32768];
        let mut len = buf.len() as u32;
        let image = (unsafe { QueryFullProcessImageNameW(raw, 0, buf.as_mut_ptr(), &mut len) }
            != 0)
            .then(|| OsString::from_wide(&buf[..len as usize]))
            .and_then(|path| Path::new(&path).file_name().map(ToOwned::to_owned));
        Some(Self { pid, handle, image })
    }

    pub(super) fn terminate(&self) {
        let raw = self.handle.as_raw_handle();
        if self
            .image
            .as_deref()
            .is_some_and(|image| image.eq_ignore_ascii_case("reclaude.exe"))
        {
            // Stop it spawning first. Keep the handle while enumerating: its PID
            // still identifies this launcher even if it had already exited.
            unsafe {
                TerminateProcess(raw, 1);
                WaitForSingleObject(raw, super::TASKKILL_LIMIT.as_millis() as u32);
            }
            self.terminate_claude_children();
        } else {
            if self.image.is_some() {
                super::kill_tree(self.pid);
            }
            // An inaccessible image could be a shared launcher. Killing only the
            // pinned process is safe then; also reap the leader if taskkill failed.
            unsafe {
                TerminateProcess(raw, 1);
            }
        }
    }

    fn terminate_claude_children(&self) {
        let Some((born, exited)) = times(&self.handle) else {
            return;
        };
        for pid in claude_children(self.pid) {
            // Open the candidate BEFORE acting on the snapshot's PID. A stale
            // parent PID can belong to an older process, and a departed snapshot
            // entry can be reused. Only children born during our launcher's
            // lifetime qualify; holding their handles pins those PIDs for /T.
            let Some(child) = Self::open(pid) else {
                continue;
            };
            if child
                .image
                .as_deref()
                .is_some_and(|image| image.eq_ignore_ascii_case("claude.exe"))
                && times(&child.handle).is_some_and(|(child_born, _)| {
                    exited != 0 && born <= child_born && child_born <= exited
                })
            {
                child.terminate();
            }
        }
    }
}

fn times(handle: &OwnedHandle) -> Option<(u64, u64)> {
    let (mut birth, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let ok = unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &mut birth,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    (ok != 0).then(|| (ticks(birth), ticks(exit)))
}

fn claude_children(launcher: u32) -> Vec<u32> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut children = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        if entry.th32ParentProcessID == launcher {
            let len = entry
                .szExeFile
                .iter()
                .position(|ch| *ch == 0)
                .unwrap_or(entry.szExeFile.len());
            if OsString::from_wide(&entry.szExeFile[..len]).eq_ignore_ascii_case("claude.exe") {
                children.push(entry.th32ProcessID);
            }
        }
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    children
}

#[cfg(test)]
mod tests;
