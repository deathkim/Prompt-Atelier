//! 프레임 간격을 재서 파일에 적는 점검 도구. 환경 변수 `PA_PACE`에 파일 경로를 주면 켜지고, 없으면 아무것도 하지 않는다.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static UPLOADED: AtomicUsize = AtomicUsize::new(0);

/// 이번 프레임에 그래픽 장치로 올린 그림의 바이트 수를 더한다
pub fn uploaded(bytes: usize) {
    UPLOADED.fetch_add(bytes, Ordering::Relaxed);
}

struct Meter {
    last: Instant,
    since_report: Instant,
    gaps: Vec<f32>,
    cpu: Vec<f32>,
}

static METER: Mutex<Option<Meter>> = Mutex::new(None);

/// 프레임이 시작될 때마다 부른다. `cpu`는 직전 프레임에서 앱이 쓴 시간(초)
pub fn tick(cpu: Option<f32>) {
    let Some(path) = std::env::var_os("PA_PACE") else {
        return;
    };
    let mut guard = METER.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let meter = guard.get_or_insert_with(|| Meter {
        last: now,
        since_report: now,
        gaps: Vec::new(),
        cpu: Vec::new(),
    });
    let gap = now.duration_since(meter.last);
    meter.last = now;
    // 직전 프레임에서 올린 그림의 양. 긴 프레임이면 어떤 일이 있었는지 한 줄을 남긴다
    let sent = UPLOADED.swap(0, Ordering::Relaxed);
    if gap > Duration::from_millis(30) && gap < Duration::from_secs(1) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(
                file,
                "SPIKE {:.0}ms upload {:.1}MB cpu {:?}",
                gap.as_secs_f32() * 1000.0,
                sent as f32 / 1_048_576.0,
                cpu.map(|c| (c * 1000.0).round())
            );
        }
    }
    // 쉬었다 다시 그리는 틈은 끊김이 아니다. 이어서 그리는 프레임만 센다
    if gap < Duration::from_millis(100) {
        meter.gaps.push(gap.as_secs_f32() * 1000.0);
        if let Some(cpu) = cpu {
            meter.cpu.push(cpu * 1000.0);
        }
    }
    if now.duration_since(meter.since_report) < Duration::from_secs(2) {
        return;
    }
    meter.since_report = now;
    if meter.gaps.len() >= 5 {
        let mut gaps = std::mem::take(&mut meter.gaps);
        gaps.sort_by(f32::total_cmp);
        let cpu = std::mem::take(&mut meter.cpu);
        let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
        let slow = gaps.iter().filter(|g| **g > 20.0).count();
        let cpu_mean = cpu.iter().sum::<f32>() / cpu.len().max(1) as f32;
        let cpu_max = cpu.iter().copied().fold(0.0, f32::max);
        let line = format!(
            "frames {} mean {:.1}ms p50 {:.1} p95 {:.1} max {:.1} over20ms {} cpu mean {:.1} max {:.1}\n",
            gaps.len(),
            mean,
            gaps[gaps.len() / 2],
            gaps[gaps.len() * 95 / 100],
            gaps[gaps.len() - 1],
            slow,
            cpu_mean,
            cpu_max
        );
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    } else {
        meter.gaps.clear();
        meter.cpu.clear();
    }
}
