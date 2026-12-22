use crate::ScreenError;
use crate::image::{Frame, gray};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchHit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub score: i32,
}

pub fn pixel_color(frame: &Frame, x: i32, y: i32) -> Result<String, ScreenError> {
    let (px, py) = logical_to_physical(frame, x, y);
    let Some((r, g, b)) = frame.pixel(px, py) else {
        return Err(ScreenError::new(format!(
            "pixel {x},{y} is outside the screen"
        )));
    };
    Ok(format!("#{r:02x}{g:02x}{b:02x}"))
}

pub fn find_template(
    haystack: &Frame,
    needle: &Frame,
    threshold: i32,
    exact: bool,
) -> Result<Option<MatchHit>, ScreenError> {
    if needle.width == 0 || needle.height == 0 {
        return Err(ScreenError::new("template is empty"));
    }
    if needle.width > haystack.width || needle.height > haystack.height {
        return Ok(None);
    }
    let search = u64::from(haystack.width) * u64::from(haystack.height);
    let templ = u64::from(needle.width) * u64::from(needle.height);
    if search.saturating_mul(templ) > 20_000_000_000 {
        return Err(ScreenError::new("search area too large; set region="));
    }
    if exact {
        return Ok(find_exact(haystack, needle));
    }
    find_ncc(haystack, needle, threshold)
}

fn find_exact(haystack: &Frame, needle: &Frame) -> Option<MatchHit> {
    let max_x = haystack.width - needle.width;
    let max_y = haystack.height - needle.height;
    for y in 0..=max_y {
        for x in 0..=max_x {
            if same_at(haystack, needle, x, y) {
                return Some(hit(haystack, needle, x, y, 1000));
            }
        }
    }
    None
}

fn same_at(haystack: &Frame, needle: &Frame, x: u32, y: u32) -> bool {
    for row in 0..needle.height {
        let hay = (((y + row) * haystack.width + x) * 3) as usize;
        let ned = ((row * needle.width) * 3) as usize;
        let len = (needle.width * 3) as usize;
        if haystack.rgb[hay..hay + len] != needle.rgb[ned..ned + len] {
            return false;
        }
    }
    true
}

fn find_ncc(
    haystack: &Frame,
    needle: &Frame,
    threshold: i32,
) -> Result<Option<MatchHit>, ScreenError> {
    let hay = gray(haystack);
    let ned = gray(needle);
    let hw = haystack.width as usize;
    let hh = haystack.height as usize;
    let nw = needle.width as usize;
    let nh = needle.height as usize;
    let (sum, sumsq) = integrals(&hay, hw, hh);
    let needle_sum: i64 = ned.iter().map(|v| i64::from(*v)).sum();
    let needle_sumsq: i64 = ned.iter().map(|v| i64::from(*v) * i64::from(*v)).sum();
    let n = (nw * nh) as i64;
    let needle_var = n * needle_sumsq - needle_sum * needle_sum;
    if needle_var <= 0 {
        return Ok(find_exact(haystack, needle));
    }
    let mut best = None;
    let mut best_score = threshold - 1;
    let max_x = hw - nw;
    let max_y = hh - nh;
    let mut y = 0;
    while y <= max_y {
        let mut x = 0;
        while x <= max_x {
            let score = ncc_at(
                &hay, hw, &ned, nw, nh, &sum, &sumsq, x, y, needle_sum, needle_var, n,
            );
            if score > best_score {
                best_score = score;
                best = Some((x, y, score));
                if score >= 1000 {
                    return Ok(
                        best.map(|(x, y, score)| hit(haystack, needle, x as u32, y as u32, score))
                    );
                }
            }
            x += 2;
        }
        y += 2;
    }
    if let Some((bx, by, _)) = best {
        let x0 = bx.saturating_sub(1);
        let y0 = by.saturating_sub(1);
        let x1 = (bx + 1).min(max_x);
        let y1 = (by + 1).min(max_y);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let score = ncc_at(
                    &hay, hw, &ned, nw, nh, &sum, &sumsq, x, y, needle_sum, needle_var, n,
                );
                if score > best_score {
                    best_score = score;
                    best = Some((x, y, score));
                }
            }
        }
    }
    Ok(best.and_then(|(x, y, score)| {
        if score >= threshold {
            Some(hit(haystack, needle, x as u32, y as u32, score))
        } else {
            None
        }
    }))
}

#[allow(clippy::too_many_arguments)]
fn ncc_at(
    hay: &[u8],
    hw: usize,
    ned: &[u8],
    nw: usize,
    nh: usize,
    sum: &[i64],
    sumsq: &[i64],
    x: usize,
    y: usize,
    needle_sum: i64,
    needle_var: i64,
    n: i64,
) -> i32 {
    let window_sum = rect_sum(sum, hw, x, y, nw, nh);
    let window_sumsq = rect_sum(sumsq, hw, x, y, nw, nh);
    let window_var = n * window_sumsq - window_sum * window_sum;
    if window_var <= 0 {
        return 0;
    }
    let mut cross = 0i64;
    for row in 0..nh {
        for col in 0..nw {
            cross += i64::from(hay[(y + row) * hw + x + col]) * i64::from(ned[row * nw + col]);
        }
    }
    let numer = n * cross - window_sum * needle_sum;
    let denom = ((window_var as f64) * (needle_var as f64)).sqrt();
    if denom == 0.0 {
        0
    } else {
        ((numer as f64 / denom) * 1000.0).round().clamp(0.0, 1000.0) as i32
    }
}

fn integrals(gray: &[u8], width: usize, height: usize) -> (Vec<i64>, Vec<i64>) {
    let stride = width + 1;
    let mut sum = vec![0i64; stride * (height + 1)];
    let mut sumsq = vec![0i64; stride * (height + 1)];
    for y in 0..height {
        for x in 0..width {
            let value = i64::from(gray[y * width + x]);
            let idx = (y + 1) * stride + (x + 1);
            sum[idx] = value + sum[idx - 1] + sum[idx - stride] - sum[idx - stride - 1];
            sumsq[idx] =
                value * value + sumsq[idx - 1] + sumsq[idx - stride] - sumsq[idx - stride - 1];
        }
    }
    (sum, sumsq)
}

fn rect_sum(integral: &[i64], width: usize, x: usize, y: usize, w: usize, h: usize) -> i64 {
    let stride = width + 1;
    let x2 = x + w;
    let y2 = y + h;
    integral[y2 * stride + x2] - integral[y * stride + x2] - integral[y2 * stride + x]
        + integral[y * stride + x]
}

fn hit(haystack: &Frame, needle: &Frame, x: u32, y: u32, score: i32) -> MatchHit {
    let (lx, ly) = haystack.to_logical(x as i32, y as i32);
    let (lx2, ly2) = haystack.to_logical(
        (x + needle.width.saturating_sub(1)) as i32,
        (y + needle.height.saturating_sub(1)) as i32,
    );
    MatchHit {
        x: lx,
        y: ly,
        w: (lx2 - lx + 1).max(1),
        h: (ly2 - ly + 1).max(1),
        score,
    }
}

fn logical_to_physical(frame: &Frame, x: i32, y: i32) -> (u32, u32) {
    for output in &frame.outputs {
        if x >= output.logical_x
            && y >= output.logical_y
            && x < output.logical_x + output.logical_w
            && y < output.logical_y + output.logical_h
        {
            let scale = if output.scale > 0.0 {
                output.scale
            } else {
                1.0
            };
            let px = output.physical_x + (((x - output.logical_x) as f64) * scale).round() as i32;
            let py = output.physical_y + (((y - output.logical_y) as f64) * scale).round() as i32;
            return (px.max(0) as u32, py.max(0) as u32);
        }
    }
    (x.max(0) as u32, y.max(0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{OutputMap, encode_png};

    fn solid(width: u32, height: u32, color: [u8; 3]) -> Frame {
        let mut rgb = Vec::new();
        for _ in 0..width * height {
            rgb.extend_from_slice(&color);
        }
        Frame {
            width,
            height,
            rgb,
            outputs: vec![OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: width as i32,
                logical_h: height as i32,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        }
    }

    #[test]
    fn ncc_finds_a_pasted_template_and_misses_below_threshold() {
        let mut hay = solid(20, 16, [10, 10, 10]);
        let needle = solid(4, 3, [200, 40, 40]);
        for y in 0..3 {
            for x in 0..4 {
                let dst = (((5 + y) * 20 + (7 + x)) * 3) as usize;
                let src = ((y * 4 + x) * 3) as usize;
                hay.rgb[dst..dst + 3].copy_from_slice(&needle.rgb[src..src + 3]);
            }
        }
        let hit = find_template(&hay, &needle, 900, false)
            .unwrap()
            .expect("hit");
        assert_eq!((hit.x, hit.y, hit.w, hit.h), (7, 5, 4, 3));
        assert!(hit.score >= 900);
        assert!(
            find_template(&hay, &solid(4, 3, [0, 255, 0]), 990, false)
                .unwrap()
                .is_none()
        );
        let png = encode_png(&needle).unwrap();
        assert!(!png.is_empty());
    }

    #[test]
    fn fractional_scale_maps_hits_back_to_logical_coordinates() {
        let mut frame = solid(20, 10, [0, 0, 0]);
        frame.outputs = vec![OutputMap {
            logical_x: 0,
            logical_y: 0,
            logical_w: 10,
            logical_h: 5,
            physical_x: 0,
            physical_y: 0,
            scale: 2.0,
        }];
        assert_eq!(frame.to_logical(8, 4), (4, 2));
        assert_eq!(pixel_color(&frame, 1, 1).unwrap(), "#000000");
        let err = pixel_color(&frame, 40, 40).unwrap_err();
        assert!(err.message.contains("outside the screen"));
        let cropped = frame.crop_logical(1, 1, 2, 2).unwrap();
        assert_eq!((cropped.width, cropped.height), (4, 4));
        assert_eq!(cropped.to_logical(0, 0), (1, 1));
        let err = frame.crop_logical(0, 0, 0, 2).unwrap_err();
        assert!(err.message.contains("region"));
    }

    #[test]
    fn exact_match_finds_identical_pixels_and_misses_a_difference() {
        let mut hay = solid(8, 8, [1, 2, 3]);
        let needle = solid(2, 2, [9, 8, 7]);
        for y in 0..2 {
            for x in 0..2 {
                let dst = (((3 + y) * 8 + (2 + x)) * 3) as usize;
                hay.rgb[dst..dst + 3].copy_from_slice(&[9, 8, 7]);
            }
        }
        let hit = find_template(&hay, &needle, 900, true)
            .unwrap()
            .expect("hit");
        assert_eq!((hit.x, hit.y), (2, 3));
        assert_eq!(hit.score, 1000);
        assert!(
            find_template(&hay, &solid(2, 2, [0, 0, 0]), 900, true)
                .unwrap()
                .is_none()
        );
        let err = find_template(&hay, &solid(0, 1, [0, 0, 0]), 900, false).unwrap_err();
        assert!(err.message.contains("empty"));
        let huge = Frame {
            width: 200_000,
            height: 200_000,
            rgb: Vec::new(),
            outputs: vec![OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: 200_000,
                logical_h: 200_000,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        };
        let err = find_template(&huge, &solid(1, 1, [1, 2, 3]), 900, false).unwrap_err();
        assert!(err.message.contains("search area too large"));
    }

    #[test]
    #[ignore = "captures the live screen"]
    fn live_capture_when_requested() {
        if std::env::var_os("WAND_SCREEN").is_none() {
            return;
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut screen = crate::LiveScreen::open(crate::CaptureKind::Auto).unwrap();
            let frame = crate::ScreenCapture::capture(&mut screen).await.unwrap();
            assert!(frame.width > 0 && frame.height > 0);
        });
    }
}
