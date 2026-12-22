use crate::image::{Frame, OutputMap};
use crate::{ScreenCapture, ScreenError};

#[derive(Debug, Default)]
pub struct MockScreen {
    pub captures: usize,
    pub frame: Option<Frame>,
}

impl MockScreen {
    pub fn with_frame(frame: Frame) -> Self {
        Self {
            captures: 0,
            frame: Some(frame),
        }
    }

    fn default_frame() -> Frame {
        Frame {
            width: 8,
            height: 8,
            rgb: vec![0; 8 * 8 * 3],
            outputs: vec![OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: 8,
                logical_h: 8,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        }
    }
}

impl ScreenCapture for MockScreen {
    async fn capture(&mut self) -> Result<Frame, ScreenError> {
        self.captures += 1;
        Ok(self.frame.clone().unwrap_or_else(Self::default_frame))
    }
}
