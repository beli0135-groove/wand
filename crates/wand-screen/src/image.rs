use wand_desktop::OutputLayout;

use crate::ScreenError;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub outputs: Vec<OutputMap>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputMap {
    pub logical_x: i32,
    pub logical_y: i32,
    pub logical_w: i32,
    pub logical_h: i32,
    pub physical_x: i32,
    pub physical_y: i32,
    pub scale: f64,
}

impl Frame {
    pub fn pixel(&self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = ((y * self.width + x) * 3) as usize;
        Some((self.rgb[index], self.rgb[index + 1], self.rgb[index + 2]))
    }

    pub fn logical_point(&self, x: i32, y: i32) -> (i32, i32) {
        self.map_logical(x, y, false)
    }

    fn map_logical(&self, x: i32, y: i32, inclusive_end: bool) -> (i32, i32) {
        for output in &self.outputs {
            let inside_x = if inclusive_end {
                x >= output.logical_x && x <= output.logical_x + output.logical_w
            } else {
                x >= output.logical_x && x < output.logical_x + output.logical_w
            };
            let inside_y = if inclusive_end {
                y >= output.logical_y && y <= output.logical_y + output.logical_h
            } else {
                y >= output.logical_y && y < output.logical_y + output.logical_h
            };
            if inside_x && inside_y {
                let scale = if output.scale > 0.0 {
                    output.scale
                } else {
                    1.0
                };
                let px =
                    output.physical_x + (((x - output.logical_x) as f64) * scale).round() as i32;
                let py =
                    output.physical_y + (((y - output.logical_y) as f64) * scale).round() as i32;
                return (px, py);
            }
        }
        (x, y)
    }

    pub fn crop_logical(&self, x: i32, y: i32, w: i32, h: i32) -> Result<Frame, ScreenError> {
        if w <= 0 || h <= 0 {
            return Err(ScreenError::new("region expects X,Y,W,H"));
        }
        let (px, py) = self.logical_point(x, y);
        let (px2, py2) = self.map_logical(x + w, y + h, true);
        let pw = (px2 - px).max(1);
        let ph = (py2 - py).max(1);
        let mut cropped = self.crop(px, py, pw, ph)?;
        let crop_x = px.max(0);
        let crop_y = py.max(0);
        for output in &mut cropped.outputs {
            output.physical_x -= crop_x;
            output.physical_y -= crop_y;
        }
        Ok(cropped)
    }

    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Result<Frame, ScreenError> {
        if w <= 0 || h <= 0 {
            return Err(ScreenError::new("region expects X,Y,W,H"));
        }
        let x = x.max(0) as u32;
        let y = y.max(0) as u32;
        let w = w as u32;
        let h = h as u32;
        if x >= self.width || y >= self.height {
            return Err(ScreenError::new("region is outside the screen"));
        }
        let w = w.min(self.width - x);
        let h = h.min(self.height - y);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for row in 0..h {
            let start = (((y + row) * self.width + x) * 3) as usize;
            let end = start + (w * 3) as usize;
            rgb.extend_from_slice(&self.rgb[start..end]);
        }
        Ok(Frame {
            width: w,
            height: h,
            rgb,
            outputs: self.outputs.clone(),
        })
    }

    pub fn to_logical(&self, physical_x: i32, physical_y: i32) -> (i32, i32) {
        for output in &self.outputs {
            let phys_w = ((output.logical_w as f64) * output.scale).round() as i32;
            let phys_h = ((output.logical_h as f64) * output.scale).round() as i32;
            if physical_x >= output.physical_x
                && physical_y >= output.physical_y
                && physical_x < output.physical_x + phys_w.max(1)
                && physical_y < output.physical_y + phys_h.max(1)
            {
                let scale = if output.scale > 0.0 {
                    output.scale
                } else {
                    1.0
                };
                let x = output.logical_x
                    + (((physical_x - output.physical_x) as f64) / scale).round() as i32;
                let y = output.logical_y
                    + (((physical_y - output.physical_y) as f64) / scale).round() as i32;
                return (x, y);
            }
        }
        (physical_x, physical_y)
    }
}

pub fn maps_from_outputs(outputs: &[OutputLayout], frame_w: u32, frame_h: u32) -> Vec<OutputMap> {
    if outputs.is_empty() {
        return vec![OutputMap {
            logical_x: 0,
            logical_y: 0,
            logical_w: frame_w as i32,
            logical_h: frame_h as i32,
            physical_x: 0,
            physical_y: 0,
            scale: 1.0,
        }];
    }
    let min_x = outputs.iter().map(|output| output.x).min().unwrap_or(0);
    let min_y = outputs.iter().map(|output| output.y).min().unwrap_or(0);
    outputs
        .iter()
        .map(|output| {
            let scale = if output.scale > 0.0 {
                output.scale
            } else {
                1.0
            };
            OutputMap {
                logical_x: output.x,
                logical_y: output.y,
                logical_w: output.width,
                logical_h: output.height,
                physical_x: (((output.x - min_x) as f64) * scale).round() as i32,
                physical_y: (((output.y - min_y) as f64) * scale).round() as i32,
                scale,
            }
        })
        .collect()
}

pub fn decode_png(bytes: &[u8]) -> Result<Frame, ScreenError> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|err| ScreenError::new(format!("could not decode PNG: {err}")))?;
    let Some(size) = reader.output_buffer_size() else {
        return Err(ScreenError::new("could not decode PNG: image is too large"));
    };
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|err| ScreenError::new(format!("could not decode PNG: {err}")))?;
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgba => buf[..info.buffer_size()]
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2]])
            .collect(),
        png::ColorType::Grayscale => buf[..info.buffer_size()]
            .iter()
            .flat_map(|value| [*value, *value, *value])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0]])
            .collect(),
        other => {
            return Err(ScreenError::new(format!(
                "unsupported PNG color type {other:?}"
            )));
        }
    };
    Ok(Frame {
        width: info.width,
        height: info.height,
        rgb,
        outputs: maps_from_outputs(&[], info.width, info.height),
    })
}

pub fn encode_png(frame: &Frame) -> Result<Vec<u8>, ScreenError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|err| ScreenError::new(format!("could not write PNG: {err}")))?;
        writer
            .write_image_data(&frame.rgb)
            .map_err(|err| ScreenError::new(format!("could not write PNG: {err}")))?;
    }
    Ok(out)
}

pub fn gray(frame: &Frame) -> Vec<u8> {
    frame
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|px| {
            ((u32::from(px[0]) * 299 + u32::from(px[1]) * 587 + u32::from(px[2]) * 114) / 1000)
                as u8
        })
        .collect()
}
