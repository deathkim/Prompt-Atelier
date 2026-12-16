//! 확인받은 모델 파일을 내려받는다.
//!
//! `이름.part`에 받고, 크기와 SHA256이 목록과 같을 때만 제 이름으로 바꾼다. 이미 있는 파일은
//! 덮어쓰지 않는다. 끊기거나 취소하면 `.part`를 남겨 다음에 이어 받는다.
//! 접속은 HTTPS로 Hugging Face·CivitAI와 그 전송 서버에만 한다. 로그인 정보는 사용자가 저장한
//! CivitAI 키와 Hugging Face 토큰뿐이며 각각 `civitai.com`·`huggingface.co`에만 보내고,
//! 넘겨받은 전송 서버에는 보내지 않는다.

use crate::catalog::Entry;
use crate::util::Sha256;
use crate::{Context, Result, fail, msg};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 받은 뒤에도 디스크에 남겨 둘 여유
pub const SPARE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_REDIRECTS: usize = 6;
const CHUNK: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    /// 받은 파일의 SHA256을 확인하는 중
    Verifying,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Cancelled,
}

/// 접속해도 되는 곳. 시험에서만 이 PC의 가짜 서버를 허용한다.
#[derive(Clone, Copy)]
enum Policy {
    Internet,
    Civitai,
    /// 이 앱의 Release 파일. 로그인 값을 붙이지 않는다
    Release,
    #[cfg(test)]
    Loopback,
}

impl Policy {
    fn allows(self, url: &str) -> bool {
        match self {
            Policy::Internet => {
                let Some(rest) = url.strip_prefix("https://") else {
                    return false;
                };
                let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
                // 사용자 정보나 다른 포트가 섞인 주소는 받지 않는다
                !host.contains(['@', ':'])
                    && (host == "huggingface.co"
                        || host.ends_with(".huggingface.co")
                        || host.ends_with(".hf.co"))
            }
            Policy::Civitai => {
                let Some((host, path)) = url
                    .strip_prefix("https://")
                    .and_then(|rest| rest.split_once('/'))
                else {
                    return false;
                };
                let plain = host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
                (host == "civitai.com" && path.starts_with("api/download/"))
                    || (plain
                        && (host.ends_with(".civitai.com")
                            || host.ends_with(".r2.cloudflarestorage.com")))
            }
            Policy::Release => {
                let Some((host, path)) = url
                    .strip_prefix("https://")
                    .and_then(|rest| rest.split_once('/'))
                else {
                    return false;
                };
                let plain = host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
                (host == "github.com" && path.starts_with(crate::app_update::DOWNLOADS))
                    || (plain && host.ends_with(".githubusercontent.com"))
            }
            #[cfg(test)]
            Policy::Loopback => url.starts_with("http://127.0.0.1:"),
        }
    }
}

/// 그 주소에 붙일 로그인 값. 키와 토큰은 발급한 곳 자신에게만 간다
fn authorization(policy: Policy, url: &str, key: Option<&str>) -> Option<String> {
    let home = match policy {
        Policy::Internet => "https://huggingface.co/",
        Policy::Civitai => "https://civitai.com/",
        Policy::Release => return None,
        #[cfg(test)]
        Policy::Loopback => return None,
    };
    key.filter(|_| url.starts_with(home))
        .map(|key| format!("Bearer {key}"))
}

pub fn part_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// 받다 만 크기
pub fn partial_bytes(destination: &Path) -> u64 {
    std::fs::metadata(part_path(destination))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// 받다 만 파일을 지운다. 이 프로그램이 만든 `.part`만 지운다.
pub fn remove_partial(destination: &Path) -> Result<()> {
    let part = part_path(destination);
    if !part.is_file() {
        return Ok(());
    }
    std::fs::remove_file(&part).context(msg!("error.download.write", path = part.display()))
}

/// 그 위치가 속한 디스크의 남은 공간. 아직 없는 폴더면 있는 상위 폴더로 묻는다.
pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let existing = path.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<u16> = existing
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: 널로 끝나는 경로와 값을 받을 변수를 넘긴다.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // 받는 동안 이 시간 동안 아무것도 오지 않으면 끊는다. 전체 시간에는 제한이 없다
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent("PromptAtelier")
        .build();
    config.into()
}

/// 넘겨주는 주소를 따라가며 `offset`부터의 응답을 연다.
fn open(
    url: &str,
    offset: u64,
    policy: Policy,
    key: Option<&str>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let agent = agent();
    let mut url = url.to_owned();
    for _ in 0..MAX_REDIRECTS {
        if !policy.allows(&url) {
            return fail(msg!(
                "error.download.address",
                url = url.split('?').next().unwrap_or_default()
            ));
        }
        let mut request = agent.get(&url).header("Accept-Encoding", "identity");
        if offset > 0 {
            request = request.header("Range", format!("bytes={offset}-"));
        }
        if let Some(value) = authorization(policy, &url, key) {
            request = request.header("Authorization", value);
        }
        let response = request.call().context("error.download.connect")?;
        let status = response.status().as_u16();
        if matches!(policy, Policy::Civitai) && matches!(status, 401 | 403) {
            return fail("error.civitai.login");
        }
        if matches!(policy, Policy::Internet) && matches!(status, 401 | 403) {
            return fail("error.hf.login");
        }
        if !(300..400).contains(&status) {
            return Ok(response);
        }
        let Some(next) = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
        else {
            return fail(msg!("error.download.status", status = status));
        };
        // 로그인이 필요한 모델은 로그인 화면으로 넘겨 준다
        if matches!(policy, Policy::Civitai) && next.contains("/login") {
            return fail("error.civitai.login");
        }
        url = if next.starts_with('/') {
            let scheme_end = url.find("://").map_or(0, |i| i + 3);
            let host_end = url[scheme_end..]
                .find('/')
                .map_or(url.len(), |i| scheme_end + i);
            format!("{}{next}", &url[..host_end])
        } else {
            next.to_owned()
        };
    }
    fail("error.download.redirects")
}

fn hash_file(
    path: &Path,
    size: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Option<String>> {
    let broken = || msg!("error.file.read", path = path.display());
    let mut file = File::open(path).context(broken())?;
    let mut hasher = Sha256::new()?;
    let mut buffer = vec![0u8; CHUNK * 4];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let read = file.read(&mut buffer).context(broken())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read])?;
        done += read as u64;
        progress(Phase::Verifying, done.min(size));
    }
    Ok(Some(hasher.finish()?))
}

/// 받아서 확인한 뒤 `destination`에 둔다. `progress`에는 지금까지의 바이트 수가 온다.
pub fn fetch(
    entry: &Entry,
    destination: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Outcome> {
    // 태그 모델은 태그 이름 파일이 함께 있어야 한다. 작으므로 먼저 받고, 진행은 모델만 알린다.
    // 둘 가운데 하나만 남아 있으면 없는 것만 받는다
    if let Some(labels) = &entry.labels {
        let to = destination.with_extension("csv");
        if !to.exists() {
            let url = format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                entry.repo, entry.revision, labels.path
            );
            let outcome = fetch_from(
                &url,
                labels.size,
                &labels.sha256,
                &to,
                (Policy::Internet, None),
                cancel,
                &mut |_, _| {},
            )?;
            if matches!(outcome, Outcome::Cancelled) {
                return Ok(outcome);
            }
        }
        if std::fs::metadata(destination).is_ok_and(|m| m.len() == entry.size) {
            return Ok(Outcome::Done);
        }
    }
    fetch_from(
        &entry.url(),
        entry.size,
        &entry.sha256,
        destination,
        (Policy::Internet, None),
        cancel,
        progress,
    )
}

/// 사용자가 고른 Hugging Face 저장소의 파일을 같은 방식으로 받는다
pub fn fetch_hf(
    url: &str,
    file: &crate::huggingface::File,
    destination: &Path,
    token: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Outcome> {
    fetch_from(
        url,
        file.size,
        &file.sha256,
        destination,
        (Policy::Internet, token),
        cancel,
        progress,
    )
}

/// 이 앱의 새 설치 파일을 같은 방식으로 받는다
pub fn fetch_release(
    release: &crate::app_update::Release,
    destination: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Outcome> {
    // 첫 주소는 이 저장소의 Release여야 한다. 다른 호스트는 넘겨주기에서만 따라간다
    let first = release.url.strip_prefix("https://github.com/");
    if !first.is_some_and(|path| path.starts_with(crate::app_update::DOWNLOADS)) {
        return fail(msg!("error.download.mismatch"));
    }
    fetch_from(
        &release.url,
        release.size,
        &release.sha256,
        destination,
        (Policy::Release, None),
        cancel,
        progress,
    )
}

/// CivitAI의 파일을 같은 방식으로 받는다
pub fn fetch_civitai(
    file: &crate::civitai::Download,
    destination: &Path,
    key: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Outcome> {
    fetch_from(
        &file.url(),
        file.size,
        &file.sha256,
        destination,
        (Policy::Civitai, key),
        cancel,
        progress,
    )
}

fn fetch_from(
    url: &str,
    size: u64,
    sha256: &str,
    destination: &Path,
    (policy, key): (Policy, Option<&str>),
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> Result<Outcome> {
    // 모델 폴더를 아직 정하지 않았으면(상대 경로) 프로그램 폴더에 받지 않는다
    if !destination.is_absolute() {
        return fail(msg!("error.download.write", path = destination.display()));
    }
    if destination.exists() {
        return fail(msg!("error.download.exists", path = destination.display()));
    }
    let part = part_path(destination);
    let write = || msg!("error.download.write", path = part.display());
    if let Some(folder) = destination.parent() {
        std::fs::create_dir_all(folder).context(write())?;
    }
    let mut have = partial_bytes(destination);
    if have > size {
        // 목록의 파일보다 크면 다른 것이다
        remove_partial(destination)?;
        have = 0;
    }
    if have < size {
        let needed = size - have + SPARE_BYTES;
        if let Some(free) = free_space(destination).filter(|free| *free < needed) {
            return fail(msg!(
                "error.download.space",
                needed = gigabytes(needed),
                free = gigabytes(free)
            ));
        }
        let mut response = open(url, have, policy, key)?;
        let status = response.status().as_u16();
        let resumed = have > 0 && status == 206;
        if !(status == 200 || resumed) {
            return fail(msg!("error.download.status", status = status));
        }
        if resumed {
            let expected = format!("bytes {have}-{}/{size}", size - 1);
            if response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                != Some(expected.as_str())
            {
                return fail("error.download.range");
            }
        } else {
            // 서버가 이어받기를 지원하지 않으면 처음부터 받는다
            have = 0;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .context(write())?;
        let mut body = response
            .body_mut()
            .with_config()
            .limit(size - have + 1)
            .reader();
        let mut buffer = vec![0u8; CHUNK];
        progress(Phase::Downloading, have);
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Ok(Outcome::Cancelled);
            }
            let read = body
                .read(&mut buffer)
                .context("error.download.interrupted")?;
            if read == 0 {
                break;
            }
            have += read as u64;
            if have > size {
                drop(file);
                remove_partial(destination)?;
                return fail("error.download.mismatch");
            }
            file.write_all(&buffer[..read]).context(write())?;
            progress(Phase::Downloading, have);
        }
        file.sync_all().context(write())?;
        if have < size {
            return fail("error.download.interrupted");
        }
    }
    let Some(actual) = hash_file(&part, size, cancel, progress)? else {
        return Ok(Outcome::Cancelled);
    };
    if !actual.eq_ignore_ascii_case(sha256) {
        // 내용이 다른 파일은 이어받을 수 없어 지운다
        remove_partial(destination)?;
        return fail("error.download.mismatch");
    }
    // 받는 동안 같은 이름의 파일이 생겼으면 덮어쓰지 않는다
    if destination.exists() {
        return fail(msg!("error.download.exists", path = destination.display()));
    }
    std::fs::rename(&part, destination).context(write())?;
    Ok(Outcome::Done)
}

pub fn gigabytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1}GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0}MB", bytes as f64 / 1e6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::sha256_bytes;
    use std::io::{BufRead, BufReader};
    use std::sync::{Arc, Mutex};

    /// `/file`은 `/real`로 넘기고, `/real`은 Range를 지원하며 `limit`만큼만 보내고 끊는다.
    struct Fake {
        url: String,
        ranges: Arc<Mutex<Vec<String>>>,
    }

    fn fake(data: Vec<u8>, ranged: bool, limit: Option<usize>) -> Fake {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let seen = ranges.clone();
        std::thread::spawn(move || {
            let mut sent_once = false;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let (mut line, mut range) = (String::new(), None);
                while reader.read_line(&mut line).unwrap() > 2 {
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = Some(value.trim().trim_end_matches('-').parse::<usize>().unwrap());
                    }
                    line.clear();
                }
                if first.contains("/file") {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: /real\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    continue;
                }
                seen.lock()
                    .unwrap()
                    .push(range.map(|r| r.to_string()).unwrap_or_default());
                let start = range.filter(|_| ranged).unwrap_or(0);
                let body = &data[start..];
                let head = if range.is_some() && ranged {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\n",
                        data.len() - 1,
                        data.len()
                    )
                } else {
                    "HTTP/1.1 200 OK\r\n".to_owned()
                };
                write!(
                    stream,
                    "{head}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                // 처음 한 번만 중간에 끊는다
                let cut = limit
                    .filter(|_| !sent_once)
                    .map_or(body.len(), |l| l.min(body.len()));
                sent_once = true;
                let _ = stream.write_all(&body[..cut]);
            }
        });
        Fake {
            url: format!("{base}/file"),
            ranges,
        }
    }

    fn folder() -> PathBuf {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        std::env::temp_dir().join(format!("prompt-atelier-test-download-{tail:08x}"))
    }

    fn sample() -> (Vec<u8>, String) {
        let data: Vec<u8> = (0..3_500_000u32)
            .map(|i| (i.wrapping_mul(31) >> 3) as u8)
            .collect();
        let hash = sha256_bytes(&data).unwrap();
        (data, hash)
    }

    fn run(
        url: &str,
        data: &[u8],
        hash: &str,
        destination: &Path,
        cancel: &AtomicBool,
    ) -> Result<Outcome> {
        fetch_from(
            url,
            data.len() as u64,
            hash,
            destination,
            (Policy::Loopback, None),
            cancel,
            &mut |_, _| {},
        )
    }

    #[test]
    fn downloads_resumes_after_a_break_and_verifies() {
        let (data, hash) = sample();
        let root = folder();
        let destination = root.join("Anima").join("model.safetensors");
        let server = fake(data.clone(), true, Some(1_200_000));
        let go = AtomicBool::new(false);
        let broken = run(&server.url, &data, &hash, &destination, &go).unwrap_err();
        assert!(broken.is("error.download.interrupted"), "{broken}");
        let saved = partial_bytes(&destination);
        assert!(saved > 0 && saved <= 1_200_000, "{saved}");
        assert!(!destination.exists(), "확인 전에는 제 이름이 없다");
        assert_eq!(
            run(&server.url, &data, &hash, &destination, &go).unwrap(),
            Outcome::Done
        );
        assert_eq!(std::fs::read(&destination).unwrap(), data);
        assert!(!part_path(&destination).exists());
        assert_eq!(
            *server.ranges.lock().unwrap(),
            vec![String::new(), saved.to_string()],
            "이어서 받는다"
        );
        // 이미 있는 파일은 덮어쓰지 않는다
        assert!(
            run(&server.url, &data, &hash, &destination, &go)
                .unwrap_err()
                .is("error.download.exists")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_server_without_resume_starts_over_and_wrong_content_is_discarded() {
        let (data, hash) = sample();
        let root = folder();
        let destination = root.join("m.safetensors");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(part_path(&destination), b"stale bytes").unwrap();
        let server = fake(data.clone(), false, None);
        assert_eq!(
            run(
                &server.url,
                &data,
                &hash,
                &destination,
                &AtomicBool::new(false)
            )
            .unwrap(),
            Outcome::Done
        );
        assert_eq!(std::fs::read(&destination).unwrap(), data);
        let other = root.join("n.safetensors");
        let wrong = "0".repeat(64);
        let server = fake(data.clone(), true, None);
        assert!(
            run(&server.url, &data, &wrong, &other, &AtomicBool::new(false))
                .unwrap_err()
                .is("error.download.mismatch")
        );
        assert!(!other.exists() && !part_path(&other).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancelling_keeps_the_part_file() {
        let (data, hash) = sample();
        let root = folder();
        let destination = root.join("m.safetensors");
        let server = fake(data.clone(), true, None);
        let cancel = AtomicBool::new(false);
        let outcome = fetch_from(
            &server.url,
            data.len() as u64,
            &hash,
            &destination,
            (Policy::Loopback, None),
            &cancel,
            &mut |_, done| {
                if done > 0 {
                    cancel.store(true, Ordering::SeqCst)
                }
            },
        )
        .unwrap();
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(partial_bytes(&destination) > 0 && !destination.exists());
        remove_partial(&destination).unwrap();
        assert_eq!(partial_bytes(&destination), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn civitai_keys_never_reach_the_storage_server() {
        let storage = "https://civitai-delivery.abc.r2.cloudflarestorage.com/m?sig=1";
        let first = "https://civitai.com/api/download/models/1?fileId=2";
        assert!(Policy::Civitai.allows(first));
        assert!(Policy::Civitai.allows(storage));
        assert!(Policy::Civitai.allows("https://blobs-b2.civitai.com/file/x"));
        let send = |url| authorization(Policy::Civitai, url, Some("k"));
        assert_eq!(send(first).as_deref(), Some("Bearer k"));
        assert_eq!(send(storage), None);
        assert_eq!(send("https://blobs-b2.civitai.com/x"), None);
        assert_eq!(authorization(Policy::Civitai, first, None), None);
        // Hugging Face 토큰도 그 서버 자신에게만 간다
        let token = |url| authorization(Policy::Internet, url, Some("t"));
        assert!(token("https://huggingface.co/a/b").is_some());
        assert_eq!(token("https://us.aws.cdn.hf.co/x"), None);
        assert_eq!(token("https://cdn-lfs.huggingface.co/x"), None);
        assert_eq!(token(first), None);
        for url in [
            "http://civitai.com/api/download/models/1",
            "https://civitai.com/login",
            "https://civitai.com.evil.test/api/download/x",
            "https://evil.test/a.r2.cloudflarestorage.com",
            "https://a@b.r2.cloudflarestorage.com/x",
        ] {
            assert!(!Policy::Civitai.allows(url), "{url}");
        }
    }

    #[test]
    fn only_hugging_face_over_https_is_allowed() {
        for good in [
            "https://huggingface.co/a/b",
            "https://cdn-lfs.huggingface.co/x?y=1",
            "https://us.aws.cdn.hf.co/x",
        ] {
            assert!(Policy::Internet.allows(good), "{good}");
        }
        for bad in [
            "http://huggingface.co/a",
            "https://huggingface.co.evil.test/a",
            "https://evilhf.co/a",
            "https://huggingface.co@evil.test/a",
            "https://huggingface.co:8443/a",
            "https://evil.test/?https://huggingface.co",
            "ftp://hf.co/a",
        ] {
            assert!(!Policy::Internet.allows(bad), "{bad}");
        }
        assert!(
            free_space(&std::env::temp_dir().join("none").join("deeper")).is_some_and(|f| f > 0)
        );
    }

    /// 실제 인터넷 주소가 열리는지만 본다(HEAD). 아무 파일도 받지 않는다.
    /// 확인: cargo test -- --ignored --nocapture reaches_hugging_face
    #[test]
    #[ignore]
    fn reaches_hugging_face_without_downloading() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let (catalog, _) = crate::catalog::Catalog::load(&root);
        let agent = agent();
        for entry in catalog.files() {
            let mut url = entry.url();
            let mut length = None;
            for _ in 0..MAX_REDIRECTS {
                assert!(
                    Policy::Internet.allows(&url),
                    "허용하지 않는 주소로 넘김: {}",
                    url.split('?').next().unwrap()
                );
                let response = agent
                    .head(&url)
                    .header("Accept-Encoding", "identity")
                    .call()
                    .unwrap();
                let status = response.status().as_u16();
                let header = |name: &str| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                };
                if !(300..400).contains(&status) {
                    assert_eq!(status, 200, "{}", entry.id);
                    length = header("content-length").and_then(|v| v.parse::<u64>().ok());
                    break;
                }
                let next = header("location").unwrap();
                url = if next.starts_with('/') {
                    format!("https://huggingface.co{next}")
                } else {
                    next
                };
            }
            println!("{} {:?} (목록 {})", entry.id, length, entry.size);
            assert_eq!(length, Some(entry.size), "{}", entry.id);
        }
    }
}
