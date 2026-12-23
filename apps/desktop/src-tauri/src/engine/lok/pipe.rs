//! Windows에서 앱과 도우미를 잇는 줄: 이름 없는 파이프 둘. 이름도 포트도 없어 다른 프로세스가
//! 붙을 자리가 없다.
//!
//! 앱 → 도우미는 표준 입력으로 물려준다. 도우미 → 앱은 물려주지 않고, 띄운 뒤 그 프로세스 안에
//! 핸들을 복제해 넣고 그 값을 첫 여덟 바이트로 알린다 — 같은 때 띄운 다른 프로세스가 물려받아
//! 도우미가 죽어도 줄이 닫히지 않는 일이 없고, 도우미의 표준 출력에 찍힌 글이 틀을 깨지 않는다.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// 기본값(4KB)이면 타일 하나가 수십 번에 나뉘어 간다.
const PIPE_BUFFER: u32 = 2 << 20;

/// `UnixStream`에서 쓰는 만큼만 갖춘 양방향 줄. 복제본은 같은 두 끝을 나눠 갖는다.
pub struct Stream {
    read: Arc<File>,
    write: Arc<Mutex<Option<File>>>,
}

/// 물려주지 않는 파이프 하나(읽는 끝, 쓰는 끝).
fn pipe() -> io::Result<(File, File)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: 성공했을 때만 받은 두 핸들의 주인이 된다.
    unsafe {
        if CreatePipe(&mut read, &mut write, std::ptr::null(), PIPE_BUFFER) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
    }
}

impl Stream {
    fn new(read: File, write: File) -> Stream {
        Stream {
            read: Arc::new(read),
            write: Arc::new(Mutex::new(Some(write))),
        }
    }

    /// 시험: 프로세스 없이 양쪽 끝을 한 번에.
    #[cfg(test)]
    pub fn pair() -> io::Result<(Stream, Stream)> {
        let (a_read, b_write) = pipe()?;
        let (b_read, a_write) = pipe()?;
        Ok((Stream::new(a_read, a_write), Stream::new(b_read, b_write)))
    }

    /// `command`를 이 줄의 반대쪽 끝과 함께 띄운다. `track`은 도우미가 일을 시작하기 전
    /// (핸들을 알리기 전)에 불린다.
    pub fn spawn(command: &mut Command, track: impl FnOnce(i32)) -> io::Result<(Stream, Child)> {
        let (requests, mut write) = pipe()?;
        let (read, answers) = pipe()?;
        let mut child = command
            .stdin(Stdio::from(OwnedHandle::from(requests)))
            .spawn()?;
        // Command가 쥔 읽는 끝을 놓는다. 남으면 도우미가 죽어도 쓰기가 실패하지 않는다.
        command.stdin(Stdio::null());
        track(child.id() as i32);
        let mut theirs: HANDLE = std::ptr::null_mut();
        // SAFETY: 살아 있는 핸들들을 넘기고, 받은 값은 도우미 안의 번호라 여기서 쓰지 않는다.
        let given = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                answers.as_raw_handle(),
                child.as_raw_handle(),
                &mut theirs,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if given == 0 {
            // 이미 끝난 프로세스에는 넣지 못한다. 줄은 바로 닫혀 죽은 것으로 보인다.
            crate::log_dw(&format!(
                "office helper took no handle: {}",
                io::Error::last_os_error()
            ));
            let _ = child.kill();
        } else {
            // 실패는 곧 죽음이고, 읽는 쪽이 알아챈다.
            let _ = write.write_all(&(theirs as usize as u64).to_le_bytes());
        }
        Ok((Stream::new(read, write), child))
    }

    /// 도우미 쪽: 앱이 준 두 끝을 가져오고 표준 입력은 비운다.
    pub fn take() -> io::Result<Stream> {
        let mut own: HANDLE = std::ptr::null_mut();
        // SAFETY: 표준 입력은 앱이 넘긴 파이프이고, 물려주지 않는 복제본의 주인은 여기 하나다.
        let mut read = unsafe {
            let given = GetStdHandle(STD_INPUT_HANDLE);
            if given.is_null() || given == INVALID_HANDLE_VALUE {
                return Err(io::ErrorKind::NotFound.into());
            }
            let process = GetCurrentProcess();
            if DuplicateHandle(
                process,
                given,
                process,
                &mut own,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            File::from_raw_handle(own)
        };
        empty_stdin()?;
        let mut theirs = [0; 8];
        read.read_exact(&mut theirs)?;
        // SAFETY: 앱이 이 프로세스 안에 만들어 준 핸들이고 주인은 여기 하나다.
        let write = unsafe { File::from_raw_handle(u64::from_le_bytes(theirs) as usize as _) };
        Ok(Stream::new(read, write))
    }

    pub fn try_clone(&self) -> io::Result<Stream> {
        Ok(Stream {
            read: self.read.clone(),
            write: self.write.clone(),
        })
    }

    /// 쓰는 끝을 닫는다. 상대는 읽기가 끝나 물러나고, 그러면 이쪽 읽기도 끝난다. 막힌 쓰기가
    /// 있으면 그것이 끝나기를 기다리므로, 답하지 않는 도우미는 먼저 끝내고 부른다.
    pub fn shutdown(&self, _how: Shutdown) -> io::Result<()> {
        self.write.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok(())
    }
}

/// C 실행 환경의 0번을 NUL로 바꾼다. 물려받은 파이프 핸들도 이때 닫힌다.
fn empty_stdin() -> io::Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::System::Console::SetStdHandle;
    extern "C" {
        fn _open_osfhandle(handle: isize, flags: i32) -> i32;
        fn _dup2(from: i32, to: i32) -> i32;
        fn _close(fd: i32) -> i32;
        fn _get_osfhandle(fd: i32) -> isize;
    }
    let null = File::open("NUL")?.into_raw_handle();
    // SAFETY: null의 주인은 만든 번호로 넘어가고, 0번에는 그 복제본이 들어간다.
    unsafe {
        let fd = _open_osfhandle(null as isize, 0);
        if fd < 0 || _dup2(fd, 0) != 0 {
            return Err(io::Error::last_os_error());
        }
        _close(fd);
        SetStdHandle(STD_INPUT_HANDLE, _get_osfhandle(0) as HANDLE);
    }
    Ok(())
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self.read).read(buffer)
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match &mut *self.write.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(file) => file.write(buffer),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
