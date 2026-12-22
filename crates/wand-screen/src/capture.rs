use std::path::PathBuf;
use std::process::Command;

use futures::StreamExt;
use wand_desktop::desktop_outputs;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

use crate::image::{Frame, decode_png, maps_from_outputs};
use crate::{ScreenCapture, ScreenError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Auto,
    Portal,
    X11,
    Grim,
}

pub fn select_capture(kind: CaptureKind) -> Result<CaptureKind, ScreenError> {
    match kind {
        CaptureKind::Auto => {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                Ok(CaptureKind::Portal)
            } else if std::env::var_os("DISPLAY").is_some() {
                Ok(CaptureKind::X11)
            } else {
                Err(ScreenError::new("no screen capture backend is available"))
            }
        }
        other => Ok(other),
    }
}

pub struct LiveScreen {
    kind: CaptureKind,
}

impl LiveScreen {
    pub fn open(kind: CaptureKind) -> Result<Self, ScreenError> {
        Ok(Self {
            kind: select_capture(kind)?,
        })
    }
}

impl ScreenCapture for LiveScreen {
    async fn capture(&mut self) -> Result<Frame, ScreenError> {
        match self.kind {
            CaptureKind::Portal | CaptureKind::Auto => capture_portal().await,
            CaptureKind::X11 => capture_x11(),
            CaptureKind::Grim => capture_grim(),
        }
    }
}

fn attach_outputs(mut frame: Frame) -> Frame {
    let outputs = desktop_outputs();
    frame.outputs = maps_from_outputs(&outputs, frame.width, frame.height);
    frame
}

fn capture_x11() -> Result<Frame, ScreenError> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("WAND_XVFB").is_none() {
        return Err(ScreenError::new(
            "refusing to capture the screen through XWayland",
        ));
    }
    let (conn, screen_num) = x11rb::connect(None)
        .map_err(|err| ScreenError::new(format!("could not connect to the X server: {err}")))?;
    let screen = conn
        .setup()
        .roots
        .get(screen_num)
        .ok_or_else(|| ScreenError::new("the X server has no default screen"))?;
    let width = screen.width_in_pixels;
    let height = screen.height_in_pixels;
    let reply = conn
        .get_image(ImageFormat::Z_PIXMAP, screen.root, 0, 0, width, height, !0)
        .map_err(|err| ScreenError::new(err.to_string()))?
        .reply()
        .map_err(|err| ScreenError::new(err.to_string()))?;
    let mut rgb = Vec::with_capacity(usize::from(width) * usize::from(height) * 3);
    let pixels = usize::from(width) * usize::from(height);
    let bpp = if reply.data.len() >= pixels * 4 { 4 } else { 3 };
    for pixel in reply.data.chunks(bpp) {
        if pixel.len() < 3 {
            break;
        }
        rgb.push(pixel[2]);
        rgb.push(pixel[1]);
        rgb.push(pixel[0]);
    }
    Ok(attach_outputs(Frame {
        width: u32::from(width),
        height: u32::from(height),
        rgb,
        outputs: Vec::new(),
    }))
}

fn capture_grim() -> Result<Frame, ScreenError> {
    let output = Command::new("grim")
        .args(["-t", "png", "-"])
        .output()
        .map_err(|err| ScreenError::new(format!("grim is not available: {err}")))?;
    if !output.status.success() {
        return Err(ScreenError::new(format!(
            "grim failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(attach_outputs(decode_png(&output.stdout)?))
}

async fn capture_portal() -> Result<Frame, ScreenError> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|err| ScreenError::new(format!("could not reach the session bus: {err}")))?;
    let proxy = zbus::Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Screenshot",
    )
    .await
    .map_err(|err| ScreenError::new(format!("screenshot portal is not available: {err}")))?;
    let token = format!("wand{}", std::process::id());
    let mut options = std::collections::HashMap::new();
    options.insert("interactive", zbus::zvariant::Value::from(false));
    options.insert("handle_token", zbus::zvariant::Value::from(token.as_str()));
    let unique = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_else(|| "wand".to_owned());
    let request_path = format!("/org/freedesktop/portal/desktop/request/{unique}/{token}");
    let request_proxy = zbus::Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        request_path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|err| ScreenError::new(err.to_string()))?;
    let mut stream = request_proxy
        .receive_signal("Response")
        .await
        .map_err(|err| ScreenError::new(err.to_string()))?;
    let _: zbus::zvariant::OwnedObjectPath = proxy
        .call("Screenshot", &("", options))
        .await
        .map_err(|err| ScreenError::new(format!("screenshot portal failed: {err}")))?;
    let message = stream
        .next()
        .await
        .ok_or_else(|| ScreenError::new("screenshot portal closed without a response"))?;
    let (code, results): (
        u32,
        std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
    ) = message
        .body()
        .deserialize()
        .map_err(|err| ScreenError::new(err.to_string()))?;
    if code != 0 {
        return Err(ScreenError::new("screenshot was cancelled"));
    }
    let uri = results
        .get("uri")
        .and_then(|value| value.downcast_ref::<zbus::zvariant::Str>().ok())
        .map(|text| text.to_string())
        .ok_or_else(|| ScreenError::new("screenshot portal returned no uri"))?;
    let path = uri
        .strip_prefix("file://")
        .map(PathBuf::from)
        .ok_or_else(|| ScreenError::new(format!("screenshot uri is not a file: {uri}")))?;
    let bytes = std::fs::read(&path)
        .map_err(|err| ScreenError::new(format!("cannot read {}: {err}", path.display())))?;
    Ok(attach_outputs(decode_png(&bytes)?))
}

pub fn capture_status() -> (String, String) {
    match select_capture(CaptureKind::Auto) {
        Ok(CaptureKind::Portal) if portal_available() => (
            "portal".to_owned(),
            "XDG Desktop Portal Screenshot".to_owned(),
        ),
        Ok(CaptureKind::Portal) => (
            "none".to_owned(),
            "screenshot portal is not available".to_owned(),
        ),
        Ok(CaptureKind::X11) => ("x11".to_owned(), "X11 GetImage".to_owned()),
        Ok(CaptureKind::Grim) => ("grim".to_owned(), "grim".to_owned()),
        Ok(CaptureKind::Auto) => ("none".to_owned(), "auto".to_owned()),
        Err(err) => ("none".to_owned(), err.message),
    }
}

pub fn portal_available() -> bool {
    std::process::Command::new("busctl")
        .args(["--user", "status", "org.freedesktop.portal.Desktop"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}
