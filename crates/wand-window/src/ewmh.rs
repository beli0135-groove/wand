use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window,
};
use x11rb::rust_connection::RustConnection;

use crate::{Rect, WindowControl, WindowError, WindowInfo, WindowTarget};

pub struct EwmhWindow {
    conn: RustConnection,
    root: Window,
    net_client_list: Atom,
    net_active: Atom,
    net_wm_name: Atom,
    net_wm_pid: Atom,
    utf8: Atom,
    wm_class: Atom,
    net_close: Atom,
    net_wm_state: Atom,
    net_wm_state_hidden: Atom,
    net_wm_state_max_vert: Atom,
    net_wm_state_max_horz: Atom,
    net_wm_desktop: Atom,
    net_moveresize: Atom,
}

impl EwmhWindow {
    pub fn connect() -> Result<Self, WindowError> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("WAND_XVFB").is_none()
        {
            return Err(WindowError::new(
                "refusing to control windows through XWayland",
            ));
        }
        let (conn, screen_num) = x11rb::connect(None)
            .map_err(|err| WindowError::new(format!("could not connect to the X server: {err}")))?;
        let root = conn
            .setup()
            .roots
            .get(screen_num)
            .map(|screen| screen.root)
            .ok_or_else(|| WindowError::new("the X server has no default screen"))?;
        let net_client_list = intern(&conn, b"_NET_CLIENT_LIST")?;
        let net_active = intern(&conn, b"_NET_ACTIVE_WINDOW")?;
        let net_wm_name = intern(&conn, b"_NET_WM_NAME")?;
        let net_wm_pid = intern(&conn, b"_NET_WM_PID")?;
        let utf8 = intern(&conn, b"UTF8_STRING")?;
        let wm_class = intern(&conn, b"WM_CLASS")?;
        let net_close = intern(&conn, b"_NET_CLOSE_WINDOW")?;
        let net_wm_state = intern(&conn, b"_NET_WM_STATE")?;
        let net_wm_state_hidden = intern(&conn, b"_NET_WM_STATE_HIDDEN")?;
        let net_wm_state_max_vert = intern(&conn, b"_NET_WM_STATE_MAXIMIZED_VERT")?;
        let net_wm_state_max_horz = intern(&conn, b"_NET_WM_STATE_MAXIMIZED_HORZ")?;
        let net_wm_desktop = intern(&conn, b"_NET_WM_DESKTOP")?;
        let net_moveresize = intern(&conn, b"_NET_MOVERESIZE_WINDOW")?;
        Ok(Self {
            conn,
            root,
            net_client_list,
            net_active,
            net_wm_name,
            net_wm_pid,
            utf8,
            wm_class,
            net_close,
            net_wm_state,
            net_wm_state_hidden,
            net_wm_state_max_vert,
            net_wm_state_max_horz,
            net_wm_desktop,
            net_moveresize,
        })
    }

    fn windows(&self) -> Result<Vec<WindowInfo>, WindowError> {
        let ids = self.property_u32(self.root, self.net_client_list)?;
        let mut windows = Vec::new();
        for id in ids {
            windows.push(self.describe(id)?);
        }
        Ok(windows)
    }

    fn describe(&self, id: u32) -> Result<WindowInfo, WindowError> {
        let title = self
            .property_text(id, self.net_wm_name, self.utf8)
            .unwrap_or_default();
        let class = self.class_name(id).unwrap_or_default();
        let pid = self
            .property_u32(id, self.net_wm_pid)
            .ok()
            .and_then(|values| values.first().copied())
            .and_then(|pid| i32::try_from(pid).ok())
            .unwrap_or(0);
        let geometry = self.geometry(id).ok();
        let states = self.property_u32(id, self.net_wm_state).unwrap_or_default();
        let focused = self.active_id().ok().flatten() == Some(id);
        let workspace = self
            .property_u32(id, self.net_wm_desktop)
            .ok()
            .and_then(|values| values.first().copied())
            .map(|desk| desk.to_string());
        Ok(WindowInfo {
            title,
            class,
            pid,
            handle: id.to_string(),
            geometry,
            focused: Some(focused),
            minimized: Some(states.contains(&self.net_wm_state_hidden)),
            maximized: Some(
                states.contains(&self.net_wm_state_max_vert)
                    && states.contains(&self.net_wm_state_max_horz),
            ),
            workspace,
            tiled: None,
        })
    }

    fn class_name(&self, window: Window) -> Result<String, WindowError> {
        let reply = self
            .conn
            .get_property(false, window, self.wm_class, AtomEnum::STRING, 0, 1024)
            .map_err(|err| WindowError::new(err.to_string()))?
            .reply()
            .map_err(|err| WindowError::new(err.to_string()))?;
        let bytes = reply.value;
        let mut parts = bytes
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty());
        let instance = parts.next().unwrap_or_default();
        let class = parts.next().unwrap_or(instance);
        Ok(String::from_utf8_lossy(class).into_owned())
    }

    fn property_text(
        &self,
        window: Window,
        property: Atom,
        kind: Atom,
    ) -> Result<String, WindowError> {
        let reply = self
            .conn
            .get_property(false, window, property, kind, 0, 1024)
            .map_err(|err| WindowError::new(err.to_string()))?
            .reply()
            .map_err(|err| WindowError::new(err.to_string()))?;
        Ok(String::from_utf8_lossy(&reply.value).into_owned())
    }

    fn property_u32(&self, window: Window, property: Atom) -> Result<Vec<u32>, WindowError> {
        let reply = self
            .conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 4096)
            .map_err(|err| WindowError::new(err.to_string()))?
            .reply()
            .map_err(|err| WindowError::new(err.to_string()))?;
        Ok(reply.value32().into_iter().flatten().collect())
    }

    fn geometry(&self, window: u32) -> Result<Rect, WindowError> {
        let geo = self
            .conn
            .get_geometry(window)
            .map_err(|err| WindowError::new(err.to_string()))?
            .reply()
            .map_err(|err| WindowError::new(err.to_string()))?;
        let translated = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .map_err(|err| WindowError::new(err.to_string()))?
            .reply()
            .map_err(|err| WindowError::new(err.to_string()))?;
        Ok(Rect {
            x: i32::from(translated.dst_x),
            y: i32::from(translated.dst_y),
            w: i32::from(geo.width),
            h: i32::from(geo.height),
        })
    }

    fn active_id(&self) -> Result<Option<u32>, WindowError> {
        Ok(self
            .property_u32(self.root, self.net_active)?
            .first()
            .copied())
    }
}

impl WindowControl for EwmhWindow {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        self.windows()?
            .into_iter()
            .find(|window| {
                window.title.contains(title)
                    && class.is_none_or(|class| window.class == class)
                    && pid.is_none_or(|pid| window.pid == pid)
            })
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        timeout: Duration,
    ) -> Result<(), WindowError> {
        let info = match target {
            WindowTarget::Handle(handle) => self
                .windows()?
                .into_iter()
                .find(|window| window.handle == *handle),
            WindowTarget::Title(title) => self.find(title, None, None).await.ok(),
        };
        let Some(info) = info else {
            return Err(WindowError::new("no window to activate"));
        };
        let window: u32 = info
            .handle
            .parse()
            .map_err(|_| WindowError::new("window handle is not an X id"))?;
        let event = ClientMessageEvent::new(
            32,
            window,
            self.net_active,
            [1, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        self.conn
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .map_err(|err| WindowError::new(err.to_string()))?;
        self.conn
            .flush()
            .map_err(|err| WindowError::new(err.to_string()))?;
        let deadline = Instant::now() + timeout;
        loop {
            if self.active_id()? == Some(window) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(WindowError::new(
                    "timed out waiting for the window to focus",
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(info) = self.find(title, class, None).await {
                return Ok(info);
            }
            if Instant::now() >= deadline {
                return Err(WindowError::new(format!("timed out waiting for {title}")));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        let id = self
            .active_id()?
            .ok_or_else(|| WindowError::new("no active window"))?;
        self.describe(id)
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        self.windows()
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        self.client_message(window, self.net_close, [0, 0, 0, 0, 0])
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        self.client_message(
            window,
            self.net_wm_state,
            [1, self.net_wm_state_hidden, 0, 0, 0],
        )
    }

    async fn move_to(&mut self, target: &WindowTarget, x: i32, y: i32) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        let geo = self.geometry(window)?;
        self.moveresize(window, x, y, geo.w, geo.h)
    }

    async fn resize(&mut self, target: &WindowTarget, w: i32, h: i32) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        let geo = self.geometry(window)?;
        self.moveresize(window, geo.x, geo.y, w, h)
    }

    async fn maximize(&mut self, target: &WindowTarget, on: bool) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        let action = if on { 1 } else { 0 };
        self.client_message(
            window,
            self.net_wm_state,
            [
                action,
                self.net_wm_state_max_vert,
                self.net_wm_state_max_horz,
                1,
                0,
            ],
        )
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        let window = self.x_id(target).await?;
        let desk: u32 = workspace
            .parse()
            .map_err(|_| WindowError::new("workspace expects a desktop index"))?;
        self.client_message(window, self.net_wm_desktop, [desk, 1, 0, 0, 0])
    }
}

impl EwmhWindow {
    async fn x_id(&mut self, target: &WindowTarget) -> Result<u32, WindowError> {
        let info = match target {
            WindowTarget::Handle(handle) => self
                .windows()?
                .into_iter()
                .find(|window| window.handle == *handle)
                .ok_or_else(|| WindowError::new("no window to control"))?,
            WindowTarget::Title(title) => self.find(title, None, None).await?,
        };
        info.handle
            .parse()
            .map_err(|_| WindowError::new("window handle is not an X id"))
    }

    fn moveresize(&self, window: u32, x: i32, y: i32, w: i32, h: i32) -> Result<(), WindowError> {
        let flags = 1 | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12);
        self.client_message(
            window,
            self.net_moveresize,
            [flags, x as u32, y as u32, w as u32, h as u32],
        )
    }

    fn client_message(&self, window: u32, atom: Atom, data: [u32; 5]) -> Result<(), WindowError> {
        let event = ClientMessageEvent::new(32, window, atom, data);
        self.conn
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .map_err(|err| WindowError::new(err.to_string()))?;
        self.conn
            .flush()
            .map_err(|err| WindowError::new(err.to_string()))?;
        Ok(())
    }
}

fn intern(conn: &RustConnection, name: &[u8]) -> Result<Atom, WindowError> {
    conn.intern_atom(false, name)
        .map_err(|err| WindowError::new(err.to_string()))?
        .reply()
        .map(|reply| reply.atom)
        .map_err(|err| WindowError::new(err.to_string()))
}

#[cfg(test)]
mod tests {
    use crate::WindowControl;

    #[test]
    #[ignore = "runs only under a dedicated X server, never against a Wayland DISPLAY"]
    fn lists_windows_on_a_dedicated_x_server() {
        if std::env::var_os("WAND_XVFB").is_none() {
            return;
        }
        let mut windows = super::EwmhWindow::connect().expect("ewmh");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(windows.list()).expect("list");
    }
}
