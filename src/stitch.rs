//! 아래로 스크롤한 두 화면을 세로로 잇는다. 화면 좌표나 캡처 장치에는 접근하지 않는다.

use crate::i18n::tr;
use image::RgbaImage;

const MAX_PIXELS: u64 = 60_000_000;
const MIN_ROWS: usize = 3;
fn too_large() -> &'static str { tr("이미지가 6천만 화소를 초과합니다.", "Image exceeds 60 megapixels.") }
fn no_memory() -> &'static str { tr("이미지를 이어 붙일 메모리가 부족합니다.", "Not enough memory to join the captures.") }

fn byte_len(width: u32, height: u32) -> Result<usize, &'static str> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return Err(tr("빈 화면은 이어 붙일 수 없습니다.", "Cannot join empty captures."));
    }
    if pixels > MAX_PIXELS {
        return Err(too_large());
    }
    Ok(pixels as usize * 4)
}

// 한 행 전체를 한 글자처럼 비교하는 KMP 검색이다. 같은 행이 반복돼도
// 가능한 높이마다 겹친 영역 전체를 다시 읽지 않는다.
fn overlap_rows(base: &[u8], next: &[u8], stride: usize) -> Result<usize, &'static str> {
    let rows = base.len().min(next.len()) / stride;
    let row = |i: usize| &next[i * stride..(i + 1) * stride];
    let advance = |mut matched: usize, line: &[u8], prefix: &[u32]| loop {
        if row(matched) == line {
            break matched + 1;
        }
        if matched == 0 {
            break 0;
        }
        matched = prefix[matched - 1] as usize;
    };

    // prefix[i]는 next의 0..=i행에서 앞뒤가 같은, 전체보다 짧은 최장 길이.
    let mut prefix = Vec::new();
    prefix.try_reserve_exact(rows).map_err(|_| no_memory())?;
    prefix.push(0u32);
    for i in 1..rows {
        let len = advance(prefix[i - 1] as usize, row(i), &prefix);
        prefix.push(len as u32);
    }

    let tail = &base[base.len() - rows * stride..];
    let mut matched = 0;
    for line in tail.chunks_exact(stride) {
        matched = advance(matched, line, &prefix);
    }
    if matched == 0 {
        return Err(tr("두 화면이 겹치는 부분을 찾지 못했습니다.", "No overlap found between captures."));
    }

    // 차선 후보도 세 행 이상 맞거나, 짧은 표본 안에서 같은 무늬가
    // 두 번 이상 반복되면 스크롤 거리를 하나로 결정할 수 없다.
    let other = prefix[matched - 1] as usize;
    if matched < MIN_ROWS || other >= MIN_ROWS || other * 2 >= matched {
        return Err(tr("겹치는 부분이 너무 짧거나 반복되어 위치가 모호합니다.", "Overlap is too short or repetitive to match."));
    }
    Ok(matched)
}

/// 이전 결과의 끝과 새 화면의 시작에서 RGBA 값이 정확히 일치하는
/// 구간을 찾아, 그 아래에 새로 보이는 행만 덧붙인다.
pub fn append(base: &RgbaImage, next: &RgbaImage) -> Result<RgbaImage, String> {
    let width = base.width();
    if width != next.width() {
        return Err(tr("두 화면의 폭이 다릅니다.", "Capture widths do not match.").into());
    }
    let base_len = byte_len(width, base.height())?;
    let next_len = byte_len(width, next.height())?;
    let previous = &base.as_raw()[..base_len];
    let incoming = &next.as_raw()[..next_len];
    if previous.ends_with(incoming) {
        return Err(tr("이전과 동일한 화면입니다. 더 아래로 스크롤해 주세요.", "Same image. Scroll down farther.").into());
    }

    let stride = width as usize * 4;
    let overlap = overlap_rows(previous, incoming, stride)?;
    let height = base.height() + (next.height() - overlap as u32);
    let size = byte_len(width, height)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(size).map_err(|_| no_memory())?;
    pixels.extend_from_slice(previous);
    pixels.extend_from_slice(&incoming[overlap * stride..]);
    RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| tr("이어 붙인 이미지의 크기가 올바르지 않습니다.", "Invalid combined image size.").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    // 같은 문서에서 서로 다른 높이로 잘라 낸 화면을 메모리 안에서 만든다.
    fn screen(top: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(67, height, |x, y| {
            let y = top + y;
            Rgba([x as u8, y as u8, (x ^ y) as u8, (255 - x) as u8])
        })
    }

    fn bands(rows: &[u8]) -> RgbaImage {
        RgbaImage::from_fn(8, rows.len() as u32, |_, y| {
            Rgba([rows[y as usize], 0, 0, 255])
        })
    }

    #[test]
    fn stitches_two_screens_pixel_for_pixel() {
        let base = screen(0, 90);
        let next = screen(43, 90);
        let joined = append(&base, &next).unwrap();
        assert_eq!(joined.dimensions(), (67, 133));
        assert_eq!(joined, screen(0, 133));
    }

    #[test]
    fn appends_one_new_row_to_a_long_result() {
        let base = screen(0, 170);
        assert_eq!(append(&base, &screen(111, 60)).unwrap(), screen(0, 171));
    }

    #[test]
    fn finds_unique_overlap_after_a_partial_match() {
        let base = bands(&[0, 1, 2, 1, 2, 1, 3]);
        let next = bands(&[1, 2, 1, 3, 4, 5]);
        assert_eq!(append(&base, &next).unwrap(), bands(&[0, 1, 2, 1, 2, 1, 3, 4, 5]));
    }

    #[test]
    fn rejects_unchanged_screen_even_after_stitching() {
        let base = screen(0, 90);
        assert!(append(&base, &base).unwrap_err().contains("동일"));
        assert!(append(&base, &screen(30, 60)).unwrap_err().contains("동일"));
    }

    #[test]
    fn rejects_disjoint_screens_and_a_single_changed_pixel() {
        let base = screen(0, 64);
        assert!(append(&base, &screen(64, 64)).is_err());
        let mut next = screen(30, 64);
        next.get_pixel_mut(5, 14).0[0] ^= 1;
        assert!(append(&base, &next).is_err());
    }

    #[test]
    fn rejects_short_flat_or_repeated_overlap() {
        for (base, next) in [
            (screen(0, 20), screen(18, 20)),
            (bands(&[0, 1, 1, 1]), bands(&[1, 1, 1, 2])),
            (bands(&[0, 1, 2, 3, 4, 1, 2, 3]), bands(&[1, 2, 3, 4, 1, 2, 3, 5])),
        ] {
            assert!(append(&base, &next).unwrap_err().contains("모호"));
        }
    }

    #[test]
    fn rejects_mismatched_widths_and_empty_images() {
        let base = screen(0, 64);
        assert!(append(&base, &RgbaImage::new(66, 64)).unwrap_err().contains("폭"));
        assert!(append(&base, &screen(0, 0)).is_err());
        assert!(append(&screen(0, 0), &base).is_err());
        let empty = RgbaImage::new(0, 64);
        assert!(append(&empty, &empty).is_err());
    }

    #[test]
    fn checks_pixel_limit_before_allocating() {
        assert_eq!(byte_len(6000, 10_000), Ok(240_000_000));
        assert_eq!(byte_len(1, 60_000_001), Err(too_large()));
        assert_eq!(byte_len(u32::MAX, u32::MAX), Err(too_large()));
    }
}
