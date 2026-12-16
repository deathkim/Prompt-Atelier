//! 비밀 값은 설정 파일이 아니라 Windows 자격 증명 관리자에 둔다.

use crate::{Context, Result, fail};
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

/// 자격 증명은 `--root`와 무관하게 계정에 하나다. 시험 빌드는 다른 이름을 써서 실제 키를 건드리지 않는다.
pub const AZURE_KEY: &str = if cfg!(any(test, feature = "tour")) {
    "PromptAtelier-test/azure-openai-key"
} else {
    "PromptAtelier/azure-openai-key"
};

pub const CIVITAI_KEY: &str = if cfg!(any(test, feature = "tour")) {
    "PromptAtelier-test/civitai-key"
} else {
    "PromptAtelier/civitai-key"
};

pub const HF_TOKEN: &str = if cfg!(any(test, feature = "tour")) {
    "PromptAtelier-test/huggingface-token"
} else {
    "PromptAtelier/huggingface-token"
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn write(target: &str, secret: &str) -> Result<()> {
    let mut name = wide(target);
    let mut blob = secret.trim().as_bytes().to_vec();
    if blob.is_empty() {
        return fail("error.credential.save");
    }
    let credential = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        Comment: std::ptr::null_mut(),
        LastWritten: FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        },
        CredentialBlobSize: u32::try_from(blob.len()).context("error.credential.save")?,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: std::ptr::null_mut(),
        UserName: std::ptr::null_mut(),
    };
    // SAFETY: 구조체가 가리키는 버퍼는 호출이 끝날 때까지 살아 있다
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(std::io::Error::last_os_error()).context("error.credential.save");
    }
    Ok(())
}

pub fn read(target: &str) -> Option<String> {
    let name = wide(target);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: 성공하면 `found`는 CredFree로 돌려줄 때까지 유효하다
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return None;
        }
        let credential = &*found;
        let secret = (!credential.CredentialBlob.is_null()).then(|| {
            std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
            .to_vec()
        });
        CredFree(found.cast());
        String::from_utf8(secret?).ok().filter(|s| !s.is_empty())
    }
}

pub fn delete(target: &str) -> Result<()> {
    let name = wide(target);
    // SAFETY: 이름은 0으로 끝나는 UTF-16이다
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && unsafe { GetLastError() } != ERROR_NOT_FOUND
    {
        return Err(std::io::Error::last_os_error()).context("error.credential.delete");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn secret_is_saved_read_and_removed() {
        let target = "PromptAtelier-test/roundtrip";
        super::write(target, "  abc123\n").unwrap();
        assert_eq!(super::read(target).as_deref(), Some("abc123"));
        super::delete(target).unwrap();
        assert_eq!(super::read(target), None);
        super::delete(target).unwrap();
        assert!(super::write(target, "   ").is_err());
    }
}
