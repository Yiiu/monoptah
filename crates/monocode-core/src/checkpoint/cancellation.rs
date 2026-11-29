//! A synchronous turn's checkpoint runs many nested Git commands, including
//! captures of the previous turn. They all observe the same Stop request.
use std::cell::RefCell;
use std::io::{self, Read, Seek, Write};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

pub(super) const POLL: Duration = Duration::from_millis(10);

pub(super) const EXPIRED: &str =
    "The workspace checkpoint timed out. Undo is unavailable for this turn.";

struct Stop {
    requested: Box<dyn Fn() -> bool>,
    deadline: Option<Instant>,
}
thread_local! {
    static STOP: RefCell<Option<Stop>> = const { RefCell::new(None) };
}

/// Restore the previous scope even if an operation panics on an executor thread.
struct Scope(Option<Stop>);
impl Drop for Scope {
    fn drop(&mut self) {
        STOP.with(|slot| slot.replace(self.0.take()));
    }
}

pub(super) fn during<T>(
    stopped: impl Fn() -> bool + 'static,
    deadline: Option<Instant>,
    operation: impl FnOnce() -> T,
) -> T {
    let _scope = Scope(STOP.with(|slot| {
        slot.replace(Some(Stop {
            requested: Box::new(stopped),
            deadline,
        }))
    }));
    operation()
}

pub(super) fn active() -> bool {
    STOP.with_borrow(Option::is_some)
}

pub(super) fn check() -> Result<(), String> {
    STOP.with_borrow(|scope| match scope {
        Some(stop) if (stop.requested)() => Err("Stopped".into()),
        Some(stop) if stop.deadline.is_some_and(|d| Instant::now() >= d) => Err(EXPIRED.into()),
        _ => Ok(()),
    })
}

/// A handle wait wakes immediately at process exit. On Unix, start with a short
/// poll for the many quick Git queries and back off for an expensive capture.
fn wait(child: &mut Child) -> io::Result<std::process::ExitStatus> {
    #[cfg(not(windows))]
    let mut delay = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        check().map_err(io::Error::other)?;
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::WAIT_FAILED;
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            // The Child owns this handle through the entire wait.
            if unsafe { WaitForSingleObject(child.as_raw_handle(), POLL.as_millis() as u32) }
                == WAIT_FAILED
            {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(windows))]
        {
            std::thread::sleep(delay);
            delay = (delay * 2).min(POLL);
        }
    }
}

fn read(mut file: std::fs::File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// As for cancellable cloud Git fetches, use anonymous file-backed stdio.
/// Polling pipes could deadlock on large output, and reader threads would live
/// forever if a grandchild inherited a pipe after the Git process exited.
pub(super) fn output(command: &mut Command, input: Option<Vec<u8>>) -> Result<Output, String> {
    check()?;
    let run = || -> io::Result<Output> {
        let stdout = tempfile::tempfile()?;
        let stderr = tempfile::tempfile()?;
        let stdin = match input {
            Some(bytes) => {
                let mut file = tempfile::tempfile()?;
                file.write_all(&bytes)?;
                file.rewind()?;
                Stdio::from(file)
            }
            None => Stdio::null(),
        };
        command
            .stdin(stdin)
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?);
        crate::process::isolate(command);
        let mut child = command.spawn()?;
        let status = wait(&mut child).inspect_err(|_| crate::process::terminate(&mut child))?;
        Ok(Output {
            status,
            stdout: read(stdout)?,
            stderr: read(stderr)?,
        })
    };
    run().map_err(|e| e.to_string())
}
