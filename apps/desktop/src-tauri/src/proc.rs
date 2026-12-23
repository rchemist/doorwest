//! 띄운 프로세스를 자식까지 묶어 끝낸다. 유닉스는 프로세스 그룹, Windows는 Job Object를 쓴다.

#[cfg(unix)]
pub use libc::{SIGHUP, SIGKILL, SIGTERM};

#[cfg(windows)]
pub use windows::{alive, own_group, signal_group, track, SIGHUP, SIGKILL, SIGTERM};

/// 띄우기 전에 부른다: 앱과 다른 묶음의 우두머리가 되게 한다.
#[cfg(unix)]
pub fn own_group(command: &mut std::process::Command) -> &mut std::process::Command {
    std::os::unix::process::CommandExt::process_group(command, 0)
}

/// 띄운 바로 뒤에 부른다. 유닉스에서는 그룹이 이미 묶음이라 할 일이 없다.
#[cfg(unix)]
pub fn track(_pid: i32) {}

#[cfg(unix)]
pub fn signal_group(pgid: i32, signal: i32) {
    if pgid > 1 {
        // 안전: 인자는 정수뿐이고, 우리가 만든 프로세스 그룹에만 보낸다.
        unsafe {
            libc::kill(-pgid, signal);
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::sync::{LazyLock, Mutex};

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, WAIT_TIMEOUT};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_SET_QUOTA,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    /// Windows에는 부드러운 끝내기 신호가 없어 셋 모두 묶음을 바로 끝낸다.
    pub const SIGHUP: i32 = 1;
    pub const SIGKILL: i32 = 9;
    pub const SIGTERM: i32 = 15;

    /// 우두머리 pid → 묶음. 앱이 어떻게 끝나든 핸들이 닫히며 묶음도 끝난다.
    static JOBS: LazyLock<Mutex<HashMap<i32, OwnedHandle>>> = LazyLock::new(Mutex::default);

    /// 콘솔 창이 뜨지 않게 한다. 묶는 일은 띄운 뒤의 `track`이 한다.
    pub fn own_group(command: &mut Command) -> &mut Command {
        command.creation_flags(CREATE_NO_WINDOW)
    }

    fn job_of(pid: i32) -> Option<OwnedHandle> {
        // SAFETY: 성공한 호출이 준 핸들만 OwnedHandle에 넘기고, 구조체는 크기와 함께 준다.
        unsafe {
            let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid as u32);
            if process.is_null() {
                return None;
            }
            let process = OwnedHandle::from_raw_handle(process);
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let job = OwnedHandle::from_raw_handle(job);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            );
            let joined = AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle());
            (set != 0 && joined != 0).then_some(job)
        }
    }

    pub fn track(pid: i32) {
        match job_of(pid) {
            Some(job) => {
                JOBS.lock().unwrap().insert(pid, job);
            }
            None => crate::log_dw(&format!("process {pid} is not in a job")),
        }
    }

    /// 묶음을 끝내고 잊는다. 모르는 pid에는 아무것도 하지 않는다(번호가 재사용됐을 수 있다).
    pub fn signal_group(pid: i32, _signal: i32) {
        if let Some(job) = JOBS.lock().unwrap().remove(&pid) {
            // SAFETY: 우리가 만든 살아 있는 job 핸들이다.
            unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        }
    }

    pub fn alive(pid: u32) -> bool {
        // SAFETY: 성공한 호출이 준 핸들만 쓰고 닫는다.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if process.is_null() {
                // 다른 권한의 프로세스는 열리지 않지만 살아 있다.
                return GetLastError() == ERROR_ACCESS_DENIED;
            }
            let process = OwnedHandle::from_raw_handle(process);
            WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
        }
    }
}
