//! 시각, 난수, 해시, 안전한 저장.

use crate::msg;
use crate::{Context, Result, fail};
use std::io::Write;
use std::path::Path;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptGenRandom, BCryptHash,
    BCryptHashData,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// 해시를 낼 파일의 최대 크기. 결과 그림은 이보다 훨씬 작다.
const MAX_HASH_BYTES: u64 = 512 * 1024 * 1024;

fn local_time() -> SYSTEMTIME {
    // SAFETY: GetLocalTime은 넘긴 구조체를 채우기만 한다.
    unsafe {
        let mut time: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut time);
        time
    }
}

fn utc_offset_minutes() -> i32 {
    // SAFETY: 넘긴 구조체를 채우고 지금 적용 중인 구간(표준/서머타임)을 돌려준다.
    unsafe {
        let mut zone: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let kind = GetTimeZoneInformation(&mut zone);
        let extra = match kind {
            1 => zone.StandardBias,
            2 => zone.DaylightBias,
            _ => 0,
        };
        -(zone.Bias + extra)
    }
}

/// 1970년부터의 초를 이 PC 시간대의 날짜로. 예: 2026-11-30
pub fn local_date(seconds: u64) -> String {
    let days = (seconds as i64 + i64::from(utc_offset_minutes()) * 60).div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days - era * 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * march + 2) / 5 + 1;
    let month = if march < 10 { march + 3 } else { march - 9 };
    format!(
        "{:04}-{month:02}-{day:02}",
        year + era * 400 + i64::from(month <= 2)
    )
}

/// 예: 2026-11-30T09:00:00+09:00
pub fn now_iso() -> String {
    let t = local_time();
    let offset = utc_offset_minutes();
    let sign = if offset < 0 { '-' } else { '+' };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        offset.abs() / 60,
        offset.abs() % 60
    )
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    // SAFETY: 길이가 N인 버퍼를 N바이트만 채운다.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            N as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return fail(msg!("error.util.random", code = format!("0x{status:08x}")));
    }
    Ok(bytes)
}

/// JSON을 읽는 다른 도구에서도 정확한 정수로 남도록 2^53보다 작게 만든다.
pub fn random_seed() -> Result<u64> {
    Ok(u64::from_le_bytes(random_bytes::<8>()?) >> 11)
}

/// 예: 20261130-090000-18ca70
pub fn new_id() -> Result<String> {
    let t = local_time();
    let tail = random_bytes::<3>()?;
    Ok(format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:02x}{:02x}{:02x}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, tail[0], tail[1], tail[2]
    ))
}

/// 작품 id는 폴더 이름이 되므로 정해진 모양만 받는다.
pub fn is_work_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 22
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 15 => *b == b'-',
            0..=14 => b.is_ascii_digit(),
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
        })
}

pub fn sha256_bytes(data: &[u8]) -> Result<String> {
    let mut digest = [0u8; 32];
    let length = u32::try_from(data.len()).context("error.util.hash_size")?;
    // SAFETY: 입력 길이와 출력 길이를 실제 버퍼 크기로 넘긴다.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            length,
            digest.as_mut_ptr(),
            32,
        )
    };
    if status != 0 {
        return fail(msg!("error.util.hash", code = format!("0x{status:08x}")));
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// 큰 파일을 나눠 읽으며 내는 SHA256
pub struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    pub fn new() -> Result<Sha256> {
        let mut handle: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
        // SAFETY: 해시 객체의 메모리는 Windows가 마련하게 한다.
        let status = unsafe {
            BCryptCreateHash(
                BCRYPT_SHA256_ALG_HANDLE,
                &mut handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                0,
                0,
            )
        };
        if status != 0 {
            return fail(msg!("error.util.hash", code = format!("0x{status:08x}")));
        }
        Ok(Sha256(handle))
    }

    pub fn update(&mut self, data: &[u8]) -> Result<()> {
        let length = u32::try_from(data.len()).context("error.util.hash_size")?;
        // SAFETY: 살아 있는 해시 객체에 버퍼의 실제 길이만큼 넣는다.
        let status = unsafe { BCryptHashData(self.0, data.as_ptr(), length, 0) };
        if status != 0 {
            return fail(msg!("error.util.hash", code = format!("0x{status:08x}")));
        }
        Ok(())
    }

    pub fn finish(self) -> Result<String> {
        let mut digest = [0u8; 32];
        // SAFETY: SHA256의 길이인 32바이트 버퍼를 넘긴다.
        let status = unsafe { BCryptFinishHash(self.0, digest.as_mut_ptr(), 32, 0) };
        if status != 0 {
            return fail(msg!("error.util.hash", code = format!("0x{status:08x}")));
        }
        Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: 이 구조체만 객체를 소유한다.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)
        .context(msg!("error.file.check", path = path.display()))?
        .len();
    if size > MAX_HASH_BYTES {
        return fail(msg!("error.file.too_big", path = path.display()));
    }
    sha256_bytes(&std::fs::read(path).context(msg!("error.file.read", path = path.display()))?)
}

/// 고친 시각과 크기가 그대로면 앞서 계산한 값을 쓴다. 방금 고친 파일은 시각으로 구별할 수 없어 기억하지 않는다.
pub fn sha256_known(path: &Path) -> Result<String> {
    type Known =
        std::collections::BTreeMap<std::path::PathBuf, (std::time::SystemTime, u64, String)>;
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new(Known::new());
    let path = &path
        .canonicalize()
        .context(msg!("error.file.check", path = path.display()))?;
    let data = std::fs::metadata(path).context(msg!("error.file.check", path = path.display()))?;
    let modified = data
        .modified()
        .context(msg!("error.file.check", path = path.display()))?;
    if let Some((at, size, hash)) = lock(&KNOWN).get(path)
        && (*at, *size) == (modified, data.len())
    {
        return Ok(hash.clone());
    }
    let hash = sha256_file(path)?;
    if modified.elapsed().is_ok_and(|age| age.as_secs() >= 2) {
        lock(&KNOWN).insert(path.to_path_buf(), (modified, data.len(), hash.clone()));
    }
    Ok(hash)
}

/// 여러 파일의 해시를 나눠 계산해 둔다. 뒤의 `sha256_known`이 바로 답한다.
pub fn learn_hashes(files: &[std::path::PathBuf]) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..files.len().min(4) {
            scope.spawn(|| {
                while let Some(file) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let _ = sha256_known(file);
                }
            });
        }
    });
}

/// 다른 스레드가 잡은 채 오류로 끝났어도 계속 쓴다.
pub fn lock<T>(value: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 크기를 속인 그림이 메모리를 다 쓰지 않게 정한 한도
pub fn picture_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits
}

/// 저장하다 강제로 꺼져 남은 임시 파일이면 지운다. 지금 쓰는 중일 수 있는 새 파일은 두고, 이름이 `atomic_write`의 것일 때만 지운다.
pub fn clear_leftover(path: &Path) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let ours = name.starts_with('.')
        && name
            .strip_suffix(".tmp")
            .and_then(|n| n.rsplit_once('.'))
            .is_some_and(|(_, tag)| tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_hexdigit()));
    let old = || {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age.as_secs() >= 3600)
    };
    if ours && old() {
        let _ = std::fs::remove_file(path);
    }
}

/// 폴더와 그 아래에 남은 임시 파일을 지운다. 연결 폴더는 따라가지 않는다.
pub fn clear_leftovers(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            clear_leftovers(&entry.path());
        } else {
            clear_leftover(&entry.path());
        }
    }
}

/// 같은 폴더의 임시 파일에 다 쓴 뒤 이름을 바꾼다. 중간에 꺼져도 원래 파일은 남는다.
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let Some(parent) = path.parent() else {
        return fail("error.file.no_folder");
    };
    std::fs::create_dir_all(parent).context("error.file.mkdir")?;
    let tail = random_bytes::<4>()?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let temporary = parent.join(format!(".{name}.{:08x}.tmp", u32::from_le_bytes(tail)));
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create_new(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        // 백신이나 색인 프로그램이 원래 파일을 잠깐 잡고 있을 수 있다
        let mut tries = 0;
        loop {
            match std::fs::rename(&temporary, path) {
                Err(_) if tries < 5 => tries += 1,
                done => return done,
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    })();
    if written.is_err() {
        // 임시 파일은 방금 이 함수가 만든 것뿐이다
        let _ = std::fs::remove_file(&temporary);
    }
    written.context(msg!("error.file.save", path = path.display()))
}
