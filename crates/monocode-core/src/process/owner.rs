//! Identify the process that owns a durable turn, even across app restarts.
/// When the operating system cannot read an existing owner's birth time,
/// leave the turn to that owner. A known different stamp means PID reuse.
pub(crate) enum Owner {
    Gone,
    Alive(Option<String>),
}

impl Owner {
    pub(crate) fn matches(&self, stamp: Option<&str>) -> bool {
        match self {
            Self::Gone => false,
            Self::Alive(current) => current.as_deref().zip(stamp).is_none_or(|(a, b)| a == b),
        }
    }
}

#[cfg(unix)]
pub(crate) fn process_owner(pid: u32) -> Owner {
    let Ok(raw) = i32::try_from(pid) else {
        return Owner::Gone;
    };
    if raw == 0
        || (unsafe { libc::kill(raw, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
    {
        return Owner::Gone;
    }
    Owner::Alive(crate::process::guard::start_stamp(pid))
}

#[cfg(windows)]
pub(crate) fn process_owner(pid: u32) -> Owner {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return Owner::Gone;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return if std::io::Error::last_os_error().raw_os_error()
                == Some(ERROR_INVALID_PARAMETER as i32)
            {
                Owner::Gone
            } else {
                Owner::Alive(None)
            };
        }
        let mut exit_code = 0;
        let exited =
            GetExitCodeProcess(process, &mut exit_code) != 0 && exit_code != STILL_ACTIVE as u32;
        let mut created = FILETIME::default();
        let mut exited_at = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let have_stamp = GetProcessTimes(
            process,
            &mut created,
            &mut exited_at,
            &mut kernel,
            &mut user,
        ) != 0;
        CloseHandle(process);
        if exited {
            Owner::Gone
        } else {
            Owner::Alive(
                have_stamp.then(|| format!("{}:{}", created.dwHighDateTime, created.dwLowDateTime)),
            )
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn process_owner(pid: u32) -> Owner {
    if pid == std::process::id() {
        Owner::Alive(None)
    } else {
        Owner::Gone
    }
}
