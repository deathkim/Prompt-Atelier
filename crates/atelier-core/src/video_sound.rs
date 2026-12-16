//! 영상의 소리. Media Foundation이 소리 흐름을 풀고 Windows 오디오(WASAPI 공유 모드)가 기본 출력 장치로 낸다.
//! 따로 설치할 것이 없다. 소리 흐름이 없거나 장치를 열지 못하면 조용히 아무것도 하지 않는다.

use crate::video::{Com, started};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSourceReader, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_Float,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFCreateWaveFormatExFromMFMediaType,
    MFMediaType_Audio,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
/// 장치 버퍼의 길이(100ns). 짧으면 끊기고 길면 끄기가 늦는다
const BUFFER_TICKS: i64 = 2_000_000;
/// 버퍼가 차 있을 때 쉬는 시간
const IDLE: Duration = Duration::from_millis(10);

fn open(path: &Path) -> Option<IMFSourceReader> {
    if !started() {
        return None;
    }
    let plain = crate::results::plain_path(path);
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(plain.as_os_str()), None).ok()?;
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .ok()?;
        reader.SetStreamSelection(AUDIO, true).ok()?;
        // 채널 수와 표본 빈도는 원래대로 두고 실수 표본으로만 풀게 한다(장치 형식으로는 WASAPI가 바꾼다)
        let wanted = MFCreateMediaType().ok()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
        reader.SetCurrentMediaType(AUDIO, None, &wanted).ok()?;
        Some(reader)
    }
}

/// 소리 흐름이 있는 영상인가
pub fn has_audio(path: &Path) -> bool {
    let _com = Com::new();
    open(path).is_some()
}

fn seek(reader: &IMFSourceReader, seconds: f64) -> bool {
    let mut at = PROPVARIANT::default();
    unsafe {
        let value = &mut at.Anonymous.Anonymous;
        value.vt = VT_I8;
        value.Anonymous.hVal = (seconds.max(0.0) * 10_000_000.0) as i64;
        reader.SetCurrentPosition(&GUID::zeroed(), &at).is_ok()
    }
}

/// `from`초부터 소리를 내고, 끝에 닿으면 처음부터 되풀이한다. `stop`이 서면 돌아온다. 부르는 스레드를 붙잡는다
pub fn play(path: &Path, from: f64, stop: &AtomicBool) {
    let _com = Com::new();
    let Some(reader) = open(path) else { return };
    let _ = play_with(&reader, from, stop);
}

fn play_with(reader: &IMFSourceReader, from: f64, stop: &AtomicBool) -> Option<()> {
    unsafe {
        let current = reader.GetCurrentMediaType(AUDIO).ok()?;
        let mut format: *mut WAVEFORMATEX = std::ptr::null_mut();
        MFCreateWaveFormatExFromMFMediaType(&current, &mut format, None, 0).ok()?;
        let block = usize::from((*format).nBlockAlign);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
        let opened = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER_TICKS,
            0,
            format,
            None,
        );
        CoTaskMemFree(Some(format.cast()));
        opened.ok()?;
        let room = client.GetBufferSize().ok()? as usize;
        let render: IAudioRenderClient = client.GetService().ok()?;
        seek(reader, from);
        // 풀었지만 아직 장치에 넣지 못한 표본
        let mut pending: Vec<u8> = Vec::new();
        let mut started = false;
        while !stop.load(Ordering::Relaxed) {
            if pending.is_empty() {
                let (mut flags, mut sample): (u32, Option<IMFSample>) = (0, None);
                reader
                    .ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .ok()?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    if !seek(reader, 0.0) {
                        break;
                    }
                    continue;
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer().ok()?;
                let (mut start, mut length) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut start, None, Some(&mut length)).ok()?;
                pending.extend_from_slice(std::slice::from_raw_parts(start, length as usize));
                let _ = buffer.Unlock();
            }
            let free = room.saturating_sub(client.GetCurrentPadding().ok()? as usize);
            let frames = free.min(pending.len() / block.max(1));
            if frames == 0 {
                if !started {
                    client.Start().ok()?;
                    started = true;
                }
                std::thread::sleep(IDLE);
                continue;
            }
            let target = render.GetBuffer(frames as u32).ok()?;
            std::ptr::copy_nonoverlapping(pending.as_ptr(), target, frames * block);
            render.ReleaseBuffer(frames as u32, 0).ok()?;
            pending.drain(..frames * block);
        }
        if started {
            let _ = client.Stop();
        }
        Some(())
    }
}
