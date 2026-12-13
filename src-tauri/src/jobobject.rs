//! Keeps helper processes (llama-server, whisper-server) from outliving the app.
//!
//! Windows does not kill child processes when their parent dies. If Transcriptor
//! crashes or is ended from Task Manager, an AI or Whisper server would keep running
//! with gigabytes of RAM/VRAM and lock files. Assigning every helper to a job object
//! flagged `KILL_ON_JOB_CLOSE` makes the system end them when the app's last handle to
//! the job closes, which happens automatically when the app process ends.

use std::process::Child;

#[cfg(windows)]
mod imp {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// Raw job handle, created once and intentionally never closed by us.
    static JOB: OnceLock<Option<isize>> = OnceLock::new();

    fn job() -> Option<HANDLE> {
        let raw = JOB.get_or_init(|| {
            // SAFETY: plain Win32 calls with valid, locally owned arguments. The handle
            // is leaked on purpose: it must stay open for the life of the process.
            unsafe {
                let handle = CreateJobObjectW(None, None).ok()?;
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .ok()?;
                Some(handle.0 as isize)
            }
        });
        (*raw).map(|h| HANDLE(h as *mut core::ffi::c_void))
    }

    /// Returns whether the child is now covered by the job.
    pub fn bind(child: &super::Child) -> bool {
        let Some(job) = job() else { return false };
        // SAFETY: `child` owns a valid process handle for as long as it is alive.
        unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_ok() }
    }
}

/// Makes `child` die with this process. Best effort: logs and carries on if Windows
/// refuses (for example, when the app itself already runs inside a restrictive job).
pub fn bind_to_app_lifetime(child: &Child) {
    #[cfg(windows)]
    {
        if !imp::bind(child) {
            tracing::warn!("No se pudo asociar el proceso auxiliar a la aplicación; quedará vivo si ésta se cierra de golpe");
        }
    }
    #[cfg(not(windows))]
    let _ = child;
}

#[cfg(all(test, windows))]
mod tests {
    /// Child process for the test below: when started with this variable it just waits.
    #[test]
    fn helper_child_sleeps_when_asked() {
        if std::env::var("JOBOBJ_SLEEP").is_ok() {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    /// The real scenario: the parent dies abruptly (Task Manager), the helper must die.
    /// A parent test process binds a sleeping child, then is killed; the child must go.
    #[test]
    #[ignore = "spawns processes; run with --ignored"]
    fn helpers_die_when_the_app_is_killed() {
        let exe = std::env::current_exe().expect("test exe");
        if std::env::var("JOBOBJ_PARENT").is_ok() {
            // Never waited on purpose: this process is killed and the job must end it.
            #[allow(clippy::zombie_processes)]
            let child = std::process::Command::new(&exe)
                .args(["--exact", "jobobject::tests::helper_child_sleeps_when_asked", "--nocapture"])
                .env("JOBOBJ_SLEEP", "1")
                // Own output: the parent's stdout pipe closes once the PID is read, and
                // writing to it would kill the child for the wrong reason.
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("child");
            super::bind_to_app_lifetime(&child);
            println!("CHILD_PID={}", child.id());
            std::thread::sleep(std::time::Duration::from_secs(60));
            return;
        }
        let mut parent = std::process::Command::new(&exe)
            .args(["--exact", "jobobject::tests::helpers_die_when_the_app_is_killed", "--ignored", "--nocapture"])
            .env("JOBOBJ_PARENT", "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("parent");
        use std::io::BufRead;
        let out = parent.stdout.take().expect("stdout");
        let pid: u32 = std::io::BufReader::new(out)
            .lines()
            .map_while(Result::ok)
            .find_map(|l| l.strip_prefix("CHILD_PID=").and_then(|p| p.trim().parse().ok()))
            .expect("child pid");
        // Ask Windows directly (no shell involved): a dead process has an exit code.
        let alive = |pid: u32| {
            use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
            use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
            // SAFETY: the handle is checked, used once and closed.
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
                let mut code = 0_u32;
                let running = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
                let _ = CloseHandle(h);
                running
            }
        };
        assert!(alive(pid), "child should be running before the parent dies");
        parent.kill().expect("kill parent"); // TerminateProcess, like Task Manager
        let _ = parent.wait();
        let gone = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            !alive(pid)
        });
        assert!(gone, "helper {pid} survived the app being killed");
    }
}
