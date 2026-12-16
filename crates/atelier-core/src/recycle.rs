//! 큰 파일을 지우기 전에 휴지통에 정말 담기는지 본다.
//!
//! 휴지통 최대 크기를 넘는 파일, 휴지통을 쓰지 않게 둔 드라이브, 휴지통이 없는 드라이브에서는
//! Windows가 곧바로 영구 삭제할 수 있다. 영구 삭제는 하지 않으므로 그런 때는 지우지 않는다.

use crate::{Result, fail, msg};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

/// `GetDriveTypeW`의 고정 디스크
const FIXED_DRIVE: u32 = 3;
const BIT_BUCKET: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";
const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const PATH_CHARS: usize = 1024;
const MIB: u64 = 1024 * 1024;

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().chain(Some(0)).collect()
}

fn text_of(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn dword(key: &str, value: &str) -> Option<u32> {
    let key = wide(key.as_ref());
    let value = wide(value.as_ref());
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: 널로 끝나는 이름과, 크기를 알려 준 4바이트 버퍼를 넘긴다.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut data).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(data)
}

/// 이 파일이 놓인 드라이브(`C:\`)와 그 휴지통이 받는 최대 바이트. 휴지통을 못 쓰면 0
fn capacity(file: &Path) -> Option<(PathBuf, u64)> {
    let path = wide(crate::results::plain_path(file).as_os_str());
    let mut mount = [0u16; PATH_CHARS];
    // SAFETY: 널로 끝나는 경로와, 길이를 알려 준 버퍼를 넘긴다.
    if unsafe { GetVolumePathNameW(path.as_ptr(), mount.as_mut_ptr(), PATH_CHARS as u32) } == 0 {
        return None;
    }
    let root = PathBuf::from(text_of(&mount));
    // SAFETY: 위에서 받은 널로 끝나는 경로다.
    if unsafe { GetDriveTypeW(mount.as_ptr()) } != FIXED_DRIVE
        || dword(POLICY, "NoRecycleFiles") == Some(1)
    {
        return Some((root, 0));
    }
    let mut volume = [0u16; PATH_CHARS];
    // SAFETY: 위에서 받은 마운트 경로와, 길이를 알려 준 버퍼를 넘긴다.
    let named = unsafe {
        GetVolumeNameForVolumeMountPointW(mount.as_ptr(), volume.as_mut_ptr(), PATH_CHARS as u32)
    } != 0;
    let name = text_of(&volume);
    // `\\?\Volume{…}\`에서 중괄호 부분이 레지스트리 키 이름이다
    let key = named
        .then(|| Some(&name[name.find('{')?..=name.find('}')?]))
        .flatten()
        .map(|guid| format!("{BIT_BUCKET}\\{guid}"));
    if let Some(key) = &key {
        if dword(key, "NukeOnDelete") == Some(1) {
            return Some((root, 0));
        }
        if let Some(megabytes) = dword(key, "MaxCapacity") {
            return Some((root, u64::from(megabytes) * MIB));
        }
    }
    // 설정한 적 없는 드라이브는 Windows 기본값이 전체의 5% 이상이다
    let mut total = 0u64;
    // SAFETY: 널로 끝나는 마운트 경로와 값을 받을 변수를 넘긴다.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            mount.as_ptr(),
            std::ptr::null_mut(),
            &mut total,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some((root, total / 20))
}

/// 모두 휴지통에 담기는지 본다. 한꺼번에 넘기면 먼저 담은 것이 밀려 나가므로 드라이브마다 합쳐서 잰다.
/// `files`는 실제 위치(정션을 푼 경로)여야 한다
pub fn check(files: &[PathBuf]) -> Result<()> {
    let mut sums: BTreeMap<PathBuf, (u64, u64)> = BTreeMap::new();
    for file in files {
        let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
        let shown = || {
            file.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let Some((drive, room)) = capacity(file) else {
            return fail(msg!("error.model.recycle", name = shown()));
        };
        let sum = sums.entry(drive).or_insert((0, room));
        sum.0 += size;
        if room == 0 || sum.0 > sum.1 {
            return fail(msg!("error.model.recycle", name = shown()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_file_fits() {
        let folder = std::env::temp_dir().join(format!("pa-recycle-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.bin");
        std::fs::write(&file, b"x").unwrap();
        let file = file.canonicalize().unwrap();
        check(std::slice::from_ref(&file)).unwrap();
        assert!(capacity(&file).unwrap().1 > 0);
        let _ = std::fs::remove_dir_all(folder);
    }
}
