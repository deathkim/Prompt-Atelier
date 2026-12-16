//! 예시 영상(mp4)을 Windows에 들어 있는 Media Foundation으로 장면마다 푼다.
//! 따로 설치할 것이 없고, 풀지 못하면(코덱이 없는 N 에디션 등) `None`이 되어 부르는 쪽이 조용히 넘어간다.

use image::RgbaImage;
use std::path::Path;
use std::sync::OnceLock;
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFMediaBuffer, IMFSample, IMFSourceReader, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_LITE, MFStartup, MFVideoArea,
    MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING, Interface};

/// 영상으로 다루는 파일 확장자
const VIDEO_EXTENSIONS: [&str; 3] = ["mp4", "m4v", "mov"];
/// Media Foundation의 시각 단위(100ns)를 초로
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// 이름(확장자)으로 보아 영상인가
pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// 받은 내용이 mp4인가(주소가 아니라 내용의 머리로 본다)
pub fn is_mp4(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
}

/// 프로세스에 한 번
pub(crate) fn started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() })
}

/// 이 스레드의 COM. 이미 다른 방식으로 켜져 있으면 그대로 쓰고 끄지 않는다
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn new() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// 해독기가 내보내는 장면의 모양. 폭이 16의 배수가 아닌 영상(450×670 등)은 버퍼가 더 크고(464×672)
/// 보이는 영역이 그 안쪽에 따로 적혀 있다
#[derive(Clone, Copy)]
struct Format {
    /// 버퍼의 장면 크기
    height: u32,
    /// 한 줄의 바이트 수. 음수면 아래 줄부터 저장된 것. 모르면 `None`(버퍼 길이로 짐작한다)
    stride: Option<i32>,
    /// 보이는 영역 (x, y, 폭, 높이)
    area: (u32, u32, u32, u32),
}

fn format_of(reader: &IMFSourceReader) -> Option<Format> {
    unsafe {
        let current = reader.GetCurrentMediaType(STREAM).ok()?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        if width == 0 || height == 0 {
            return None;
        }
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .ok()
            .map(|s| s as i32);
        let mut area = MFVideoArea::default();
        let bytes = std::slice::from_raw_parts_mut(
            (&raw mut area).cast::<u8>(),
            std::mem::size_of::<MFVideoArea>(),
        );
        let area = match current.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None) {
            Ok(()) if area.Area.cx > 0 && area.Area.cy > 0 => {
                let x = area.OffsetX.value.max(0) as u32;
                let y = area.OffsetY.value.max(0) as u32;
                (
                    x.min(width - 1),
                    y.min(height - 1),
                    (area.Area.cx as u32).min(width - x.min(width - 1)),
                    (area.Area.cy as u32).min(height - y.min(height - 1)),
                )
            }
            _ => (0, 0, width, height),
        };
        Some(Format {
            height,
            stride,
            area,
        })
    }
}

/// 영상 하나를 처음부터 장면마다 읽는다. 만든 스레드에서만 쓴다
pub struct Reader {
    reader: IMFSourceReader,
    format: Format,
    /// 이 길이를 넘는 장면은 비율을 지켜 줄인다
    side: u32,
    // COM은 읽기 객체보다 나중에 끈다(필드는 선언 순서로 사라진다)
    _com: Com,
}

impl Reader {
    pub fn open(path: &Path, side: u32) -> Option<Reader> {
        let com = Com::new();
        if !started() {
            return None;
        }
        let plain = crate::results::plain_path(path);
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1).ok()?;
            let attributes = attributes?;
            // 해독한 장면을 RGB32로 바꿔 받는다(바꾸는 일은 Media Foundation이 한다)
            attributes
                .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                .ok()?;
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(plain.as_os_str()), &attributes).ok()?;
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .ok()?;
            reader.SetStreamSelection(STREAM, true).ok()?;
            let wanted = MFCreateMediaType().ok()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
            reader.SetCurrentMediaType(STREAM, None, &wanted).ok()?;
            let format = format_of(&reader)?;
            Some(Reader {
                reader,
                format,
                side,
                _com: com,
            })
        }
    }

    /// 다음 장면과 그 시각(초). 끝났거나 읽지 못하면 `None`
    pub fn next_frame(&mut self) -> Option<(RgbaImage, f64)> {
        loop {
            let (mut flags, mut stamp) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            unsafe {
                self.reader
                    .ReadSample(
                        STREAM,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut stamp),
                        Some(&mut sample),
                    )
                    .ok()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return None;
            }
            // 첫 장면을 풀고 나서야 실제 버퍼 모양(정렬된 크기)을 알려 주는 해독기가 많다
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                self.format = format_of(&self.reader)?;
            }
            // 장면 없이 흐름 정보만 온 경우는 다음 것을 읽는다
            let Some(sample) = sample else { continue };
            // 버퍼가 하나면 그대로 쓴다. 이어 붙인 사본은 2D 정보(줄 길이)를 잃는다
            let buffer = unsafe {
                match sample.GetBufferCount() {
                    Ok(1) => sample.GetBufferByIndex(0),
                    _ => sample.ConvertToContiguousBuffer(),
                }
            }
            .ok()?;
            let picture = self.copy(&buffer)?;
            return Some((self.fit(picture), stamp as f64 / TICKS_PER_SECOND));
        }
    }

    /// 처음으로 되감는다
    pub fn rewind(&mut self) -> bool {
        let mut at = PROPVARIANT::default();
        unsafe {
            let value = &mut at.Anonymous.Anonymous;
            value.vt = VT_I8;
            value.Anonymous.hVal = 0;
            self.reader.SetCurrentPosition(&GUID::zeroed(), &at).is_ok()
        }
    }

    /// BGRX 장면의 보이는 영역을 RGBA로 옮긴다. 줄 길이에 여백이 있거나 아래 줄부터 저장된 경우도 맞춘다
    fn copy(&self, buffer: &IMFMediaBuffer) -> Option<RgbaImage> {
        let Format {
            height,
            stride,
            area: (left, top, width, rows),
        } = self.format;
        let (left, top, width, rows) = (left as usize, top as usize, width as usize, rows as usize);
        let mut rgba = vec![0u8; width * rows * 4];
        let fill = |first: *const u8, pitch: isize, rgba: &mut [u8]| {
            for y in 0..rows {
                let row = unsafe {
                    std::slice::from_raw_parts(
                        first.offset(pitch * (top + y) as isize).add(left * 4),
                        width * 4,
                    )
                };
                let out = &mut rgba[y * width * 4..(y + 1) * width * 4];
                for (pixel, source) in out
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row.as_chunks::<4>().0)
                {
                    *pixel = [source[2], source[1], source[0], 255];
                }
            }
        };
        if let Ok(two) = buffer.cast::<IMF2DBuffer>() {
            let (mut first, mut pitch) = (std::ptr::null_mut(), 0i32);
            unsafe { two.Lock2D(&mut first, &mut pitch) }.ok()?;
            let enough = (pitch.unsigned_abs() as usize) >= (left + width) * 4;
            if enough {
                fill(first, pitch as isize, &mut rgba);
            }
            let _ = unsafe { two.Unlock2D() };
            if !enough {
                return None;
            }
        } else {
            let (mut start, mut length) = (std::ptr::null_mut(), 0u32);
            unsafe { buffer.Lock(&mut start, None, Some(&mut length)) }.ok()?;
            let height = height as usize;
            // 줄 길이를 모르면 버퍼 길이를 버퍼 높이로 나눈다
            let pitch = stride.map_or(length as usize / height.max(1), |s| {
                s.unsigned_abs() as usize
            });
            let fits = pitch >= (left + width) * 4 && (length as usize) >= pitch * height;
            if fits {
                // 음수 줄 길이: 맨 윗줄이 버퍼의 끝쪽에 있다
                let (first, signed) = if stride.is_some_and(|s| s < 0) {
                    (
                        unsafe { start.add(pitch * (height - 1)) },
                        -(pitch as isize),
                    )
                } else {
                    (start, pitch as isize)
                };
                fill(first, signed, &mut rgba);
            }
            let _ = unsafe { buffer.Unlock() };
            if !fits {
                return None;
            }
        }
        RgbaImage::from_raw(width as u32, rows as u32, rgba)
    }

    fn fit(&self, picture: RgbaImage) -> RgbaImage {
        let (width, height) = (picture.width(), picture.height());
        let long = width.max(height);
        if long <= self.side {
            return picture;
        }
        let scale = self.side as f32 / long as f32;
        let (w, h) = (
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        );
        image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle)
    }
}

/// 영상의 첫 장면. 풀지 못하면 `None`
pub fn first_frame(path: &Path, side: u32) -> Option<RgbaImage> {
    Reader::open(path, side)?
        .next_frame()
        .map(|(picture, _)| picture)
}

/// 받은 영상 내용(mp4)의 첫 장면을 PNG로. 임시 파일을 거친다
pub fn first_frame_of(bytes: &[u8], side: u32) -> Option<Vec<u8>> {
    let folder = std::env::temp_dir().join(format!(
        "prompt-atelier-video-{:016x}",
        crate::util::random_seed().ok()?
    ));
    std::fs::create_dir_all(&folder).ok()?;
    let input = folder.join("in.mp4");
    let frame = (|| {
        std::fs::write(&input, bytes).ok()?;
        let picture = first_frame(&input, side)?;
        let mut png = Vec::new();
        picture
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .ok()?;
        Some(png)
    })();
    let _ = std::fs::remove_dir_all(&folder);
    frame
}
