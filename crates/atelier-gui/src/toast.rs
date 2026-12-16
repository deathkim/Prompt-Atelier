//! 윈도우 알림. 설치 없이 쓰는 앱이라 처음 띄울 때 현재 사용자 레지스트리에 앱 이름과 아이콘을 적어
//! (`Software\Classes\AppUserModelId\PromptAtelier`) 알림에 이 앱으로 보이게 한다.
//! 소리는 알림 소리 옵션이 따로 내므로 알림은 늘 조용하다. 누르면 앱이 켜져 있는 동안 `on_click`을 부른다.

use atelier_core::config::NotifyPicture;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, IInspectable, PCWSTR};

const AUMID: &str = "PromptAtelier";
const GROUP: &str = "picture";
/// 알림에 넣는 그림의 가장 긴 변. 큰 원본을 그대로 넘기면 알림이 그림을 버린다
const PICTURE_SIDE: u32 = 1024;

/// 알림 하나: 제목 한 줄과 본문 두 줄까지, 결과 그림
#[derive(Debug, Clone, Default)]
pub struct Notice {
    pub title: String,
    pub lines: Vec<String>,
    pub picture: Option<PathBuf>,
    /// 누르면 열 (작품, 테이크)
    pub open: Option<(String, Option<String>)>,
}

/// 누를 때 받을 수 있게 떠 있는 알림을 잡아 둔다
static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
static SERIAL: AtomicUsize = AtomicUsize::new(0);
/// 누를 때를 위해 잡아 두는 알림의 수
const KEPT_TOASTS: usize = 6;
const PICTURE_PREFIX: &str = "picture-";
/// 지워진 알림의 그림을 거두는 간격
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(20);
/// 방금 만든 그림은 알림이 목록에 오르기 전일 수 있어 그대로 둔다
const PICTURE_GRACE: std::time::Duration = std::time::Duration::from_secs(15);

/// 알림을 띄운다(별도 스레드). 실패하면 `failed`로 까닭을 알린다.
pub fn show(
    notice: Notice,
    picture: NotifyPicture,
    root: &Path,
    on_click: impl Fn() + Send + Sync + 'static,
    failed: impl FnOnce(String) + Send + 'static,
) {
    let folder = root.join("data").join("notify");
    std::thread::spawn(move || {
        if let Err(error) = send(&notice, picture, &folder, on_click) {
            failed(error.message().to_string());
        }
    });
}

fn send(
    notice: &Notice,
    picture: NotifyPicture,
    folder: &Path,
    on_click: impl Fn() + Send + Sync + 'static,
) -> windows::core::Result<()> {
    // SAFETY: 이 스레드에서 WinRT를 쓰기 전에 한 번 부른다. 이미 초기화돼 있어도 괜찮다.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _ = std::fs::create_dir_all(folder);
    register(folder);
    let image = match (picture, &notice.picture) {
        (NotifyPicture::None, _) | (_, None) => None,
        (_, Some(path)) => prepare_picture(path, folder),
    };
    let xml = toast_xml(notice, picture, image.as_deref());
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    // 그림의 이름을 알림의 꼬리표로 붙여, 알림이 남아 있는 동안만 그림을 둔다
    if let Some(tag) = image.as_deref().and_then(Path::file_stem) {
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
    }
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            on_click();
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
    if let Ok(mut shown) = SHOWN.lock() {
        shown.push(toast);
        let extra = shown.len().saturating_sub(KEPT_TOASTS);
        shown.drain(..extra);
    }
    Ok(())
}

/// 윈도우 알림 센터에서 지워진 알림의 그림을 지운다. 켤 때 한 번(꺼져 있던 동안 지운 것), 켜 있는 동안 되풀이한다
pub fn watch(root: &Path) {
    let folder = root.join("data").join("notify");
    std::thread::spawn(move || {
        // SAFETY: 이 스레드에서 WinRT를 쓰기 전에 한 번 부른다.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        loop {
            sweep(&folder, PICTURE_GRACE);
            std::thread::sleep(SWEEP_EVERY);
        }
    });
}

/// `grace`보다 오래된 알림용 그림 가운데 알림이 남아 있지 않은 것을 지운다
fn sweep(folder: &Path, grace: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let old: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(PICTURE_PREFIX)
                && name.ends_with(".png")
                && entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|at| at.elapsed().ok())
                    .is_some_and(|age| age >= grace)
        })
        .map(|entry| entry.path())
        .collect();
    if old.is_empty() {
        return;
    }
    // 남은 알림을 알 수 없으면 지우지 않는다
    let Ok(alive) = alive() else {
        return;
    };
    for path in old {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        if !stem.is_some_and(|stem| alive.contains(&stem)) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 알림 센터에 남아 있는 이 앱 알림의 꼬리표
fn alive() -> windows::core::Result<Vec<String>> {
    let history = ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(AUMID))?;
    let mut tags = Vec::new();
    for index in 0..history.Size()? {
        tags.push(history.GetAt(index)?.Tag()?.to_string());
    }
    Ok(tags)
}

/// 알림에 이 앱의 이름과 아이콘이 보이게 현재 사용자 레지스트리에 적는다. 실패해도 알림은 뜬다.
fn register(folder: &Path) {
    let icon = folder.join("app.png");
    if !icon.exists() {
        let _ = std::fs::write(&icon, include_bytes!("../../../assets/app-256.png"));
    }
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let mut handle = HKEY::default();
    // SAFETY: 현재 사용자 아래 이 앱의 키만 만들고, 넘기는 글은 끝이 0인 UTF-16이다.
    unsafe {
        let created = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut handle,
            None,
        );
        if created.is_err() {
            return;
        }
        for (name, value) in [
            ("DisplayName", crate::TITLE.to_owned()),
            ("IconUri", icon.display().to_string()),
        ] {
            let name = HSTRING::from(name);
            let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
            let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
            let _ = RegSetValueExW(handle, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&bytes));
        }
        let _ = RegCloseKey(handle);
    }
}

/// 결과 그림을 알림이 받을 크기로 줄여 돌려 쓰는 칸에 적는다
fn prepare_picture(path: &Path, folder: &Path) -> Option<PathBuf> {
    let picture = crate::images::safely(|| image::open(path).ok())?;
    let small = picture.thumbnail(PICTURE_SIDE, PICTURE_SIDE);
    let number = SERIAL.fetch_add(1, Ordering::Relaxed);
    // 알림이 며칠 남을 수 있어, 다시 켠 뒤에도 겹치지 않게 시각을 넣는다
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let target = folder.join(format!("{PICTURE_PREFIX}{stamp}-{number}.png"));
    small.save(&target).ok()?;
    Some(target)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn toast_xml(notice: &Notice, picture: NotifyPicture, image: Option<&Path>) -> String {
    let mut texts = format!("<text>{}</text>", escape(&notice.title));
    // 알림은 글 세 줄(제목 포함)까지만 보인다
    for line in notice.lines.iter().take(2) {
        texts.push_str(&format!("<text>{}</text>", escape(line)));
    }
    let image = image.map_or_else(String::new, |path| {
        let source = escape(&format!(
            "file:///{}",
            path.display().to_string().replace('\\', "/")
        ));
        match picture {
            // 넓은 칸에 잘리지 않고 글 아래에 크게
            NotifyPicture::Large => format!("<image src=\"{source}\"/>"),
            NotifyPicture::Small => {
                format!("<image placement=\"appLogoOverride\" src=\"{source}\"/>")
            }
            NotifyPicture::None => String::new(),
        }
    });
    format!(
        "<toast><visual><binding template=\"ToastGeneric\">{texts}{image}</binding></visual>\
         <audio silent=\"true\"/></toast>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 알림을 하나 띄워, 알림이 있는 동안은 그림이 남고 지우면 사라지는지 본다
    #[test]
    #[ignore]
    fn picture_lives_as_long_as_its_toast() {
        let folder = std::env::temp_dir().join("atelier-toast-test");
        std::fs::create_dir_all(&folder).expect("folder");
        let source = folder.join("source.png");
        image::RgbImage::new(64, 64).save(&source).expect("png");
        let notice = Notice {
            title: "알림 그림 시험".into(),
            picture: Some(source),
            ..Notice::default()
        };
        send(&notice, NotifyPicture::Small, &folder, || {}).expect("send");
        std::thread::sleep(std::time::Duration::from_secs(8));
        let tags = alive().expect("history");
        let tag = tags
            .into_iter()
            .find(|t| t.starts_with(PICTURE_PREFIX) && folder.join(format!("{t}.png")).exists())
            .expect("tag");
        let picture = folder.join(format!("{tag}.png"));
        sweep(&folder, std::time::Duration::ZERO);
        assert!(picture.exists());
        ToastNotificationManager::History()
            .and_then(|h| {
                h.RemoveGroupedTagWithId(
                    &HSTRING::from(&tag),
                    &HSTRING::from(GROUP),
                    &HSTRING::from(AUMID),
                )
            })
            .expect("remove");
        sweep(&folder, std::time::Duration::ZERO);
        assert!(!picture.exists());
    }

    #[test]
    fn text_is_escaped_and_limited_to_three_lines() {
        let notice = Notice {
            title: "a & <b>".into(),
            lines: vec!["1".into(), "2".into(), "3".into()],
            ..Notice::default()
        };
        let xml = toast_xml(&notice, NotifyPicture::Large, None);
        assert!(xml.contains("<text>a &amp; &lt;b&gt;</text>"));
        assert_eq!(xml.matches("<text>").count(), 3);
        assert!(!xml.contains("<image"));
    }

    #[test]
    fn picture_placement_follows_the_option() {
        let notice = Notice::default();
        let path = Path::new("C:\\x\\p.png");
        assert!(
            toast_xml(&notice, NotifyPicture::Small, Some(path))
                .contains("placement=\"appLogoOverride\" src=\"file:///C:/x/p.png\"")
        );
        assert!(toast_xml(&notice, NotifyPicture::Large, Some(path)).contains("<image src="));
    }
}
