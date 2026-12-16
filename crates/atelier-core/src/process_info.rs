//! 다른 프로세스의 실행 파일, 작업 폴더, 명령줄을 읽는다 (읽기 전용, 64비트 Windows).
//!
//! ComfyUI는 보통 `python main.py`처럼 상대 경로로 켜서, 작업 폴더를 알아야 설치 위치를 알 수 있다.
//! Windows에는 작업 폴더를 알려 주는 공개 함수가 없어 프로세스 환경 블록(PEB)에서 읽는다.

use std::path::PathBuf;
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, STILL_ACTIVE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

pub struct ProcessInfo {
    pub parent: u32,
    pub image: PathBuf,
    pub directory: PathBuf,
    pub command_line: String,
}

#[repr(C)]
struct Basic {
    exit_status: usize,
    peb: usize,
    affinity: usize,
    priority: usize,
    id: usize,
    parent: usize,
}

// 64비트 Windows의 PEB와 RTL_USER_PROCESS_PARAMETERS 안의 위치
const PARAMETERS: usize = 0x20;
const CURRENT_DIRECTORY: usize = 0x38;
const IMAGE_PATH: usize = 0x60;
const COMMAND_LINE: usize = 0x70;

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: 이 구조체만 핸들을 소유한다.
        unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn bytes(&self, address: usize, length: usize) -> Option<Vec<u8>> {
        let mut buffer = vec![0u8; length];
        let mut read = 0;
        // SAFETY: 버퍼 크기만큼만 읽도록 알려 준다. 주소가 틀리면 함수가 실패를 돌려준다.
        let ok = unsafe {
            ReadProcessMemory(
                self.0,
                address as *const _,
                buffer.as_mut_ptr().cast(),
                length,
                &mut read,
            )
        };
        (ok != 0 && read == length).then_some(buffer)
    }

    fn pointer(&self, address: usize) -> Option<usize> {
        Some(usize::from_le_bytes(
            self.bytes(address, 8)?.try_into().ok()?,
        ))
    }

    /// UNICODE_STRING: 길이(2바이트), 최대 길이(2), 빈칸(4), 글의 주소(8)
    fn text(&self, address: usize) -> Option<String> {
        let length = usize::from(u16::from_le_bytes(self.bytes(address, 2)?.try_into().ok()?));
        if length == 0 || length % 2 != 0 {
            return None;
        }
        let raw = self.bytes(self.pointer(address + 8)?, length)?;
        let wide: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        Some(String::from_utf16_lossy(&wide))
    }
}

/// 살아 있는 프로세스를 시작한 시각(Windows FILETIME). 끝났거나 볼 수 없으면 `None`.
pub fn started(pid: u32) -> Option<u64> {
    // SAFETY: 조회 권한만 요청한다.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let process = Process(handle);
    let mut code = 0;
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: 넘긴 값들을 채우기만 한다.
    let ok = unsafe {
        GetExitCodeProcess(process.0, &mut code) != 0
            && GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) != 0
    };
    (ok && code == STILL_ACTIVE as u32)
        .then(|| u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

/// 권한이 없는 프로세스(다른 사용자, 관리자 권한)면 `None`.
#[cfg(target_pointer_width = "64")]
pub fn read(pid: u32) -> Option<ProcessInfo> {
    // SAFETY: 읽기 권한만 요청한다.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let process = Process(handle);
    let mut basic = Basic {
        exit_status: 0,
        peb: 0,
        affinity: 0,
        priority: 0,
        id: 0,
        parent: 0,
    };
    // SAFETY: 구조체 크기를 정확히 알려 준다.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessBasicInformation,
            std::ptr::from_mut(&mut basic).cast(),
            size_of::<Basic>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || basic.peb == 0 {
        return None;
    }
    let parameters = process.pointer(basic.peb + PARAMETERS)?;
    Some(ProcessInfo {
        parent: u32::try_from(basic.parent).ok()?,
        image: PathBuf::from(process.text(parameters + IMAGE_PATH)?),
        directory: PathBuf::from(process.text(parameters + CURRENT_DIRECTORY)?),
        command_line: process.text(parameters + COMMAND_LINE)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_process_correctly() {
        let me = read(std::process::id()).expect("자기 프로세스는 읽을 수 있다");
        assert!(
            crate::folders::same_folder(&me.directory, &std::env::current_dir().unwrap()),
            "{}",
            me.directory.display()
        );
        let exe = std::env::current_exe().unwrap();
        assert_eq!(me.image.file_name(), exe.file_name());
        assert!(
            me.command_line
                .contains(exe.file_stem().unwrap().to_str().unwrap())
        );
        assert!(me.parent != 0);
        assert!(read(0).is_none());
    }
}
