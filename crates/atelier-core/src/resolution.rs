//! 종횡비와 메가픽셀로 너비·높이를 정한다.
//!
//! 생성 프리셋에 계열의 공식 해상도 표가 있으면 1 MP에서는 그 값을 쓰고, 없으면 계산한다.
//! 1 MP = 1,048,576픽셀(1024×1024)이며 ComfyUI의 해상도 선택기와 같다.

pub const PIXELS_PER_MP: f64 = 1_048_576.0;
/// 생성 설정의 `extra`에 함께 저장하는 칸. 반올림한 너비·높이에서 거꾸로 알아내면 헷갈릴 수 있다.
pub const ASPECT_KEY: &str = "aspect";
pub const MP_KEY: &str = "megapixels";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio {
    /// `2:3`처럼 보이는 이름이자 저장하는 값
    pub id: &'static str,
    pub width: f64,
    pub height: f64,
    /// 설명의 번역 키
    pub label: &'static str,
}

const fn ratio(id: &'static str, width: f64, height: f64, label: &'static str) -> Ratio {
    Ratio {
        id,
        width,
        height,
        label,
    }
}

/// 애니마 통합 워크플로의 목록에서 사용자가 뺀 것을 제외한 14개
pub const RATIOS: [Ratio; 14] = [
    ratio("1:1", 1.0, 1.0, "ratio.square"),
    ratio("4:5", 4.0, 5.0, "ratio.feed"),
    ratio("5:4", 5.0, 4.0, "ratio.print"),
    ratio("2:3", 2.0, 3.0, "ratio.photo_tall"),
    ratio("3:2", 3.0, 2.0, "ratio.photo_wide"),
    ratio("3:4", 3.0, 4.0, "ratio.standard_tall"),
    ratio("4:3", 4.0, 3.0, "ratio.standard_wide"),
    ratio("9:16", 9.0, 16.0, "ratio.shorts"),
    ratio("16:9", 16.0, 9.0, "ratio.widescreen"),
    ratio("9:19.5", 9.0, 19.5, "ratio.phone"),
    ratio("1.85:1", 1.85, 1.0, "ratio.flat"),
    ratio("2:1", 2.0, 1.0, "ratio.drama"),
    ratio("1:2", 1.0, 2.0, "ratio.poster"),
    ratio("2.39:1", 2.39, 1.0, "ratio.scope"),
];

/// 메가픽셀 슬라이더의 범위
pub const MIN_MEGAPIXELS: f64 = 0.065536;
pub const MAX_MEGAPIXELS: f64 = 10.0;

/// 슬라이더로 정한 값을 저장할 값으로. 화면에 보이는 두 자리까지 두고, 최솟값 근처는 최솟값 그대로 둔다.
pub fn round_megapixels(value: f64) -> f64 {
    let value = value.clamp(MIN_MEGAPIXELS, MAX_MEGAPIXELS);
    if value - MIN_MEGAPIXELS < 0.0005 {
        MIN_MEGAPIXELS
    } else {
        (value * 100.0).round() / 100.0
    }
}

/// 너비·높이의 단위. 그림 모델의 잠재 공간이 8배로 줄어들어 8의 배수면 된다(1920×1080 같은 표준 크기)
pub const STEP: u32 = 8;

pub const MIN_SIDE: u32 = 256;
pub const MAX_SIDE: u32 = 4096;

/// `2.35:1` 같은 글을 (가로, 세로)로 읽는다.
pub fn parse_ratio(text: &str) -> Option<(f64, f64)> {
    let (a, b) = text.trim().split_once(':')?;
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 && a / b <= 16.0 && b / a <= 16.0)
        .then_some((a, b))
}

fn side(pixels: f64) -> u32 {
    (((pixels / 16.0).round() as u32) * 16).clamp(MIN_SIDE, MAX_SIDE)
}

/// 애니마 통합 워크플로와 같은 식. 16의 배수로 맞춘다.
pub fn compute(width: f64, height: f64, megapixels: f64) -> (u32, u32) {
    let total = megapixels * PIXELS_PER_MP;
    (
        side((total * width / height).sqrt()),
        side((total * height / width).sqrt()),
    )
}

/// 종횡비 글과 MP의 결과. `official`은 생성 프리셋의 1 MP 공식 표.
pub fn resolve(
    aspect: &str,
    megapixels: f64,
    official: &[(String, u32, u32)],
) -> Option<(u32, u32)> {
    if (megapixels - 1.0).abs() < 1e-9
        && let Some((_, w, h)) = official.iter().find(|(id, _, _)| id == aspect)
    {
        return Some((*w, *h));
    }
    let (a, b) = parse_ratio(aspect)?;
    Some(compute(a, b, megapixels))
}

pub fn megapixels(width: u32, height: u32) -> f64 {
    f64::from(width) * f64::from(height) / PIXELS_PER_MP
}

/// 직접 정했거나 예전에 정한 크기의 MP. 흔히 쓰는 값에 가까우면 그 값으로 보아,
/// 832×1216(0.96 MP)에서 종횡비를 골랐을 때 1 MP 공식 크기가 나오게 한다.
pub fn nominal(actual: f64) -> f64 {
    [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0]
        .into_iter()
        .find(|usual| (actual - usual).abs() <= 0.06)
        .unwrap_or_else(|| (actual * 100.0).round() / 100.0)
}

/// 저장한 종횡비가 지금 너비·높이와 맞으면 그것을, 아니면 1 MP 목록에서 같은 크기를 찾는다.
/// 맞는 것이 없으면 직접 정한 값이다.
pub fn current_aspect(
    saved: Option<(&str, f64)>,
    width: u32,
    height: u32,
    official: &[(String, u32, u32)],
) -> Option<(String, f64)> {
    if let Some((aspect, mp)) = saved
        && resolve(aspect, mp, official) == Some((width, height))
    {
        return Some((aspect.to_owned(), mp));
    }
    // 직접 적은 크기라도 저장한 종횡비(비율 고정으로 적은 것)나 목록의 비율과 맞으면 그 비율이다.
    // MP는 실제 크기의 값(두 자리)
    let actual = (megapixels(width, height) * 100.0).round() / 100.0;
    if let Some((aspect, _)) = saved
        && ratio_matches(aspect, width, height)
    {
        return Some((aspect.to_owned(), actual));
    }
    if let Some(found) = RATIOS
        .iter()
        .find(|r| resolve(r.id, 1.0, official) == Some((width, height)))
    {
        return Some((found.id.to_owned(), 1.0));
    }
    RATIOS
        .iter()
        .find(|r| ratio_matches(r.id, width, height))
        .map(|r| (r.id.to_owned(), actual))
}

/// 너비·높이가 종횡비 글과 맞는지. 단위(`STEP`)로 맞춘 반올림만큼은 봐준다(1920×1080은 16:9)
pub fn ratio_matches(aspect: &str, width: u32, height: u32) -> bool {
    // 허용 범위보다 작은 크기는 반올림 폭이 비율 차이보다 커서 무엇이든 맞아 보인다
    let Some((a, b)) = parse_ratio(aspect).filter(|_| width.min(height) >= MIN_SIDE) else {
        return false;
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let half = f64::from(STEP) / 2.0;
    (h - w * b / a).abs() <= half || (w - h * a / b).abs() <= half
}

/// 적은 너비·높이를 단위(`STEP`)의 가장 가까운 배수로, 허용 범위 안으로
pub fn snap_side(value: f64) -> u32 {
    let step = f64::from(STEP);
    (((value / step).round() * step) as u32).clamp(MIN_SIDE, MAX_SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_like_the_anima_workflow() {
        assert_eq!(compute(3.0, 4.0, 1.0), (880, 1184));
        assert_eq!(compute(1.0, 1.0, 1.0), (1024, 1024));
        assert_eq!(compute(16.0, 9.0, 2.0), (1936, 1088));
        assert_eq!(
            compute(1.0, 16.0, 0.1),
            (256, 1296),
            "너무 작은 변은 최소값"
        );
    }

    #[test]
    fn official_values_win_only_at_one_megapixel() {
        let table = vec![("16:9".to_owned(), 1376, 768)];
        assert_eq!(resolve("16:9", 1.0, &table), Some((1376, 768)));
        assert_eq!(resolve("16:9", 1.0, &[]), Some((1360, 768)));
        assert_ne!(resolve("16:9", 2.0, &table), Some((1376, 768)));
        assert_eq!(
            current_aspect(None, 1376, 768, &table),
            Some(("16:9".into(), 1.0))
        );
        assert_eq!(current_aspect(Some(("2:3", 2.0)), 1, 1, &table), None);
        let (w, h) = resolve("2.35:1", 1.5, &[]).unwrap();
        assert_eq!(
            current_aspect(Some(("2.35:1", 1.5)), w, h, &[]),
            Some(("2.35:1".into(), 1.5))
        );
    }

    #[test]
    fn nearly_usual_sizes_count_as_the_usual_megapixels() {
        assert_eq!(nominal(megapixels(832, 1216)), 1.0);
        assert_eq!(nominal(megapixels(1344, 768)), 1.0);
        assert_eq!(nominal(megapixels(1536, 1536)), 2.25);
        assert_eq!(nominal(megapixels(896, 896)), 0.75);
    }

    #[test]
    fn slider_values_keep_the_range_ends() {
        assert_eq!(round_megapixels(0.0), MIN_MEGAPIXELS);
        assert_eq!(round_megapixels(0.0657), MIN_MEGAPIXELS);
        assert_eq!(round_megapixels(1.23456), 1.23);
        assert_eq!(round_megapixels(99.0), MAX_MEGAPIXELS);
        // 최솟값에서도 너비·높이는 한계 안에 든다
        let (w, h) = compute(1.0, 1.0, MIN_MEGAPIXELS);
        assert!(w >= MIN_SIDE && h >= MIN_SIDE && w <= 272);
        assert!(compute(1.0, 1.0, MAX_MEGAPIXELS).0 <= MAX_SIDE);
    }

    #[test]
    fn rejects_unusable_ratios() {
        for bad in ["", "3", "0:1", "1:-2", "a:b", "100:1", "inf:1"] {
            assert!(parse_ratio(bad).is_none(), "{bad}");
        }
        assert_eq!(parse_ratio(" 2.35 : 1 "), Some((2.35, 1.0)));
    }

    #[test]
    fn typed_sizes_keep_their_ratio_and_standard_sizes_are_recognised() {
        assert_eq!(snap_side(1080.0), 1080);
        assert_eq!(snap_side(1083.0), 1080);
        assert_eq!(snap_side(100.0), MIN_SIDE);
        assert!(ratio_matches("16:9", 1920, 1080));
        assert!(!ratio_matches("4:3", 1920, 1080));
        // 목록의 비율과 맞으면 직접 입력이 아니라 그 비율이고, MP는 실제 값이다
        assert_eq!(
            current_aspect(None, 1920, 1080, &[]),
            Some(("16:9".into(), 1.98))
        );
        // 저장한 비율이 크기와 맞으면 그 비율을 지킨다
        assert_eq!(
            current_aspect(Some(("2.35:1", 1.0)), 2350, 1000, &[]),
            Some(("2.35:1".into(), 2.24))
        );
        assert_eq!(current_aspect(None, 1000, 700, &[]), None);
    }
}
