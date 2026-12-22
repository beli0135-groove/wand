use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq)]
pub struct OutputLayout {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct OutputRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f64,
}

pub fn desktop_outputs() -> Vec<OutputLayout> {
    compositor_outputs()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, output)| OutputLayout {
            name: format!("output-{index}"),
            x: output.x,
            y: output.y,
            width: output.width,
            height: output.height,
            scale: if output.scale > 0.0 {
                output.scale
            } else {
                1.0
            },
        })
        .collect()
}

/// Absolute uinput axes need one pixel range that matches the compositor layout.
///
/// The returned pair is the last valid pixel on each axis, so a 3000 by 1920
/// desktop becomes `(2999, 1919)`.
pub fn screen_span() -> (i32, i32) {
    let (width, height) = desktop_size().unwrap_or((1920, 1080));
    (
        width.saturating_sub(1).max(1),
        height.saturating_sub(1).max(1),
    )
}

fn desktop_size() -> Option<(i32, i32)> {
    compositor_outputs()
        .and_then(|outputs| bounding_size(&outputs))
        .or_else(drm_size)
}

fn compositor_outputs() -> Option<Vec<OutputRect>> {
    command_stdout("kscreen-doctor", &["-j"])
        .and_then(|text| parse_kscreen(&text))
        .or_else(|| {
            command_stdout("swaymsg", &["-t", "get_outputs"]).and_then(|text| parse_sway(&text))
        })
        .or_else(|| {
            command_stdout("hyprctl", &["monitors", "-j"]).and_then(|text| parse_hyprland(&text))
        })
        .or_else(|| command_stdout("xrandr", &["--query"]).and_then(|text| parse_xrandr(&text)))
}

fn bounding_size(outputs: &[OutputRect]) -> Option<(i32, i32)> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for output in outputs {
        if output.width <= 0 || output.height <= 0 {
            continue;
        }
        min_x = min_x.min(output.x);
        min_y = min_y.min(output.y);
        max_x = max_x.max(output.x.saturating_add(output.width));
        max_y = max_y.max(output.y.saturating_add(output.height));
    }
    let width = max_x.saturating_sub(min_x);
    let height = max_y.saturating_sub(min_y);
    if width > 0 && height > 0 {
        Some((width, height))
    } else {
        None
    }
}

fn parse_kscreen(text: &str) -> Option<Vec<OutputRect>> {
    let parsed: Kscreen = serde_json::from_str(text).ok()?;
    let outputs = parsed
        .outputs
        .into_iter()
        .filter(|output| output.enabled && output.connected)
        .map(|output| OutputRect {
            x: output.pos.x,
            y: output.pos.y,
            width: output.size.width,
            height: output.size.height,
            scale: output.scale.unwrap_or(1.0),
        })
        .collect::<Vec<_>>();
    if outputs.is_empty() {
        None
    } else {
        Some(outputs)
    }
}

fn parse_sway(text: &str) -> Option<Vec<OutputRect>> {
    let parsed: Vec<SwayOutput> = serde_json::from_str(text).ok()?;
    let outputs = parsed
        .into_iter()
        .filter(|output| output.active)
        .map(|output| OutputRect {
            x: output.rect.x,
            y: output.rect.y,
            width: output.rect.width,
            height: output.rect.height,
            scale: output.scale.unwrap_or(1.0),
        })
        .collect::<Vec<_>>();
    if outputs.is_empty() {
        None
    } else {
        Some(outputs)
    }
}

fn parse_hyprland(text: &str) -> Option<Vec<OutputRect>> {
    let parsed: Vec<HyprOutput> = serde_json::from_str(text).ok()?;
    let outputs = parsed
        .into_iter()
        .filter(|output| !output.disabled)
        .map(|output| {
            let swapped = output.transform % 2 != 0;
            OutputRect {
                x: output.x,
                y: output.y,
                width: if swapped { output.height } else { output.width },
                height: if swapped { output.width } else { output.height },
                scale: output.scale.unwrap_or(1.0),
            }
        })
        .collect::<Vec<_>>();
    if outputs.is_empty() {
        None
    } else {
        Some(outputs)
    }
}

fn parse_xrandr(text: &str) -> Option<Vec<OutputRect>> {
    let mut outputs = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.split_once(" connected") else {
            continue;
        };
        let geom = rest
            .1
            .split_whitespace()
            .find(|part| part.contains('x') && part.contains('+'));
        let Some(geom) = geom else {
            continue;
        };
        if let Some(output) = parse_xrandr_geom(geom) {
            outputs.push(output);
        }
    }
    if outputs.is_empty() {
        None
    } else {
        Some(outputs)
    }
}

fn parse_xrandr_geom(geom: &str) -> Option<OutputRect> {
    let (size, rest) = geom.split_once('+')?;
    let (width, height) = size.split_once('x')?;
    let (x, y) = rest.split_once('+')?;
    Some(OutputRect {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        width: width.parse().ok()?,
        height: height.parse().ok()?,
        scale: 1.0,
    })
}

fn drm_size() -> Option<(i32, i32)> {
    let mut width = 0i32;
    let mut height = 0i32;
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let status = fs::read_to_string(path.join("status")).unwrap_or_default();
        if !status.to_ascii_lowercase().starts_with("connected") {
            continue;
        }
        let Some((mode_w, mode_h)) = first_mode(&path.join("modes")) else {
            continue;
        };
        width = width.saturating_add(mode_w);
        height = height.max(mode_h);
    }
    if width > 0 && height > 0 {
        Some((width, height))
    } else {
        None
    }
}

fn first_mode(path: &Path) -> Option<(i32, i32)> {
    let text = fs::read_to_string(path).ok()?;
    let line = text.lines().next()?;
    let (w, h) = line.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

#[derive(Deserialize)]
struct Kscreen {
    outputs: Vec<KscreenOutput>,
}

#[derive(Deserialize)]
struct KscreenOutput {
    connected: bool,
    enabled: bool,
    pos: Point,
    size: Size,
    #[serde(default)]
    scale: Option<f64>,
}

#[derive(Deserialize)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Deserialize)]
struct Size {
    width: i32,
    height: i32,
}

#[derive(Deserialize)]
struct SwayOutput {
    active: bool,
    rect: SwayRect,
    #[serde(default)]
    scale: Option<f64>,
}

#[derive(Deserialize)]
struct SwayRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Deserialize)]
struct HyprOutput {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    transform: i32,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    scale: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kscreen_layout_includes_a_rotated_monitor() {
        let text = r#"{
            "outputs": [
                {"connected": true, "enabled": true, "pos": {"x": 0, "y": 0}, "size": {"width": 1920, "height": 1080}},
                {"connected": true, "enabled": true, "pos": {"x": 1920, "y": 0}, "size": {"width": 1080, "height": 1920}},
                {"connected": true, "enabled": false, "pos": {"x": 0, "y": 0}, "size": {"width": 800, "height": 600}}
            ]
        }"#;
        let outputs = parse_kscreen(text).expect("kscreen");
        assert_eq!(bounding_size(&outputs), Some((3000, 1920)));
    }

    #[test]
    fn kscreen_rejects_empty_and_invalid_json() {
        assert!(parse_kscreen("{\"outputs\":[]}").is_none());
        assert!(parse_kscreen("not json").is_none());
        assert!(parse_kscreen(
            "{\"outputs\":[{\"connected\":false,\"enabled\":true,\"pos\":{\"x\":0,\"y\":0},\"size\":{\"width\":1920,\"height\":1080}}]}"
        )
        .is_none());
    }

    #[test]
    fn sway_uses_the_logical_rect() {
        let text = r#"[
            {"active": true, "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}},
            {"active": false, "rect": {"x": 1920, "y": 0, "width": 1080, "height": 1920}}
        ]"#;
        let outputs = parse_sway(text).expect("sway");
        assert_eq!(bounding_size(&outputs), Some((1920, 1080)));
        assert!(parse_sway("[]").is_none());
        assert!(parse_sway("{").is_none());
    }

    #[test]
    fn hyprland_swaps_a_quarter_turn() {
        let text = r#"[
            {"x": 0, "y": 0, "width": 1920, "height": 1080, "transform": 0},
            {"x": 1920, "y": 0, "width": 1920, "height": 1080, "transform": 1, "disabled": false},
            {"x": 0, "y": 0, "width": 1280, "height": 720, "transform": 0, "disabled": true}
        ]"#;
        let outputs = parse_hyprland(text).expect("hyprland");
        assert_eq!(bounding_size(&outputs), Some((3000, 1920)));
        assert!(parse_hyprland("[]").is_none());
        assert!(parse_hyprland("null").is_none());
    }

    #[test]
    fn xrandr_reads_rotated_geometry() {
        let text = "\
Screen 0: minimum 320 x 200, current 3000 x 1920, maximum 16384 x 16384
DP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 480mm x 270mm
HDMI-A-1 connected 1080x1920+1920+0 left (normal left inverted right x axis y axis) 530mm x 300mm
DP-2 disconnected (normal left inverted right x axis y axis)
";
        let outputs = parse_xrandr(text).expect("xrandr");
        assert_eq!(bounding_size(&outputs), Some((3000, 1920)));
        assert!(parse_xrandr("DP-1 disconnected\n").is_none());
        assert!(parse_xrandr("HDMI-A-1 connected\n").is_none());
    }

    #[test]
    fn bounding_size_covers_a_negative_origin() {
        let outputs = [
            OutputRect {
                x: -1080,
                y: 0,
                width: 1080,
                height: 1920,
                scale: 1.0,
            },
            OutputRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
            },
        ];
        assert_eq!(bounding_size(&outputs), Some((3000, 1920)));
        assert!(bounding_size(&[]).is_none());
        assert!(
            bounding_size(&[OutputRect {
                x: 0,
                y: 0,
                width: 0,
                height: 1080,
                scale: 1.0,
            }])
            .is_none()
        );
    }
}
