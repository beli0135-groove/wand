use serde::Serialize;
use wand_desktop::{BackendKind, SessionKind, SessionSnapshot, select_backend};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    pub distro_id: String,
    pub family: String,
    pub session: String,
    pub desktop: String,
    pub backend: String,
    pub backend_ok: bool,
    pub backend_detail: String,
    pub uinput: String,
    pub xtest: String,
    pub browser: String,
    pub portal: String,
    pub wlroots: String,
    pub hints: Vec<String>,
}

impl DoctorReport {
    pub fn text(&self) -> String {
        let mut out = format!(
            "distro    {id:<16} family: {family}\nsession   {session}\ndesktop   {desktop}\nbackend   {backend:<10} {state}\n          {detail}\nuinput    {uinput}\nxtest     {xtest}\nbrowser   {browser}\nportal    {portal}\nwlroots   {wlroots}\n",
            id = self.distro_id,
            family = self.family,
            session = self.session,
            desktop = self.desktop,
            backend = self.backend,
            state = if self.backend_ok { "ok" } else { "unavailable" },
            detail = self.backend_detail,
            uinput = self.uinput,
            xtest = self.xtest,
            browser = self.browser,
            portal = self.portal,
            wlroots = self.wlroots,
        );
        if !self.hints.is_empty() {
            out.push_str("\nInstall what is missing:\n");
            for hint in &self.hints {
                out.push_str("  ");
                out.push_str(hint);
                out.push('\n');
            }
        }
        out
    }
}

pub fn diagnose(
    os_release: &str,
    snapshot: &SessionSnapshot,
    browser: Option<String>,
) -> DoctorReport {
    let fields = os_fields(os_release);
    let distro_id = fields
        .get("ID")
        .cloned()
        .unwrap_or_else(|| "unknown".to_owned());
    let like = fields.get("ID_LIKE").cloned().unwrap_or_default();
    let family = family_of(&distro_id, &like);
    let session = match snapshot.session_kind() {
        SessionKind::Wayland => "wayland",
        SessionKind::X11 => "x11",
        SessionKind::Unknown => "unknown",
    };
    let (backend, backend_ok, backend_detail) = match select_backend(snapshot, None) {
        Ok(choice) => {
            let name = match choice.kind {
                BackendKind::Uinput => "uinput",
                BackendKind::XTest => "xtest",
                BackendKind::Portal => "portal",
                BackendKind::Wlroots => "wlroots",
            };
            (name.to_owned(), true, choice.reason)
        }
        Err(err) => ("unavailable".to_owned(), false, err.message),
    };
    let uinput = if snapshot.uinput_writable {
        "ok"
    } else {
        "missing"
    };
    let xtest = if snapshot.session_kind() == SessionKind::Wayland {
        "n/a"
    } else if snapshot.xtest_available {
        "ok"
    } else {
        "missing"
    };
    let mut hints = Vec::new();
    if snapshot.session_kind() == SessionKind::Wayland && !snapshot.uinput_writable {
        hints.push(wand_desktop::uinput_hint().to_owned());
    }
    let browser_text = match &browser {
        Some(path) => path.clone(),
        None => {
            hints.push(browser_hint(family));
            "missing".to_owned()
        }
    };
    DoctorReport {
        distro_id,
        family: family.to_owned(),
        session: session.to_owned(),
        desktop: snapshot.desktop_name().to_owned(),
        backend,
        backend_ok,
        backend_detail,
        uinput: uinput.to_owned(),
        xtest: xtest.to_owned(),
        browser: browser_text,
        portal: if snapshot.portal_pointer || snapshot.portal_keyboard {
            "present"
        } else {
            "missing"
        }
        .to_owned(),
        wlroots: if snapshot.wlroots_pointer && snapshot.wlroots_keyboard {
            "present"
        } else {
            "missing"
        }
        .to_owned(),
        hints,
    }
}

fn browser_hint(family: &str) -> String {
    match family {
        "arch" => "sudo pacman -S --needed chromium".to_owned(),
        "debian" => "sudo apt install chromium".to_owned(),
        "fedora" => "sudo dnf install chromium".to_owned(),
        "suse" => "sudo zypper install chromium".to_owned(),
        _ => "install chromium and put it on PATH".to_owned(),
    }
}

fn family_of(id: &str, like: &str) -> &'static str {
    let blob = format!(" {id} {like} ").to_ascii_lowercase();
    if contains_any(&blob, &["arch", "cachyos", "manjaro"]) {
        "arch"
    } else if contains_any(&blob, &["debian", "ubuntu", "linuxmint"]) {
        "debian"
    } else if contains_any(&blob, &["fedora", "rhel", "centos", "rocky", "almalinux"]) {
        "fedora"
    } else if contains_any(&blob, &["suse", "opensuse"]) {
        "suse"
    } else {
        "unknown"
    }
}

fn contains_any(blob: &str, names: &[&str]) -> bool {
    names.iter().any(|name| blob.contains(name))
}

fn os_fields(text: &str) -> std::collections::HashMap<String, String> {
    let mut fields = std::collections::HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_owned();
        fields.insert(key.trim().to_owned(), value);
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kde_wayland(uinput: bool) -> SessionSnapshot {
        SessionSnapshot {
            wayland_display: Some("wayland-1".to_owned()),
            display: Some(":0".to_owned()),
            session_type: Some("wayland".to_owned()),
            current_desktop: Some("KDE".to_owned()),
            uinput_writable: uinput,
            xtest_available: true,
            portal_pointer: false,
            portal_keyboard: false,
            portal_eis: false,
            wlroots_pointer: false,
            wlroots_keyboard: false,
        }
    }

    #[test]
    fn arch_wayland_kde_reports_uinput_and_pacman() {
        let report = diagnose("ID=cachyos\nID_LIKE=arch\n", &kde_wayland(true), None);
        assert_eq!(report.family, "arch");
        assert_eq!(report.session, "wayland");
        assert_eq!(report.desktop, "KDE");
        assert_eq!(report.backend, "uinput");
        assert!(report.backend_ok);
        assert_eq!(report.xtest, "n/a");
        assert_eq!(report.browser, "missing");
        assert!(report.hints.iter().any(|hint| hint.contains("pacman")));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["family"], "arch");
    }

    #[test]
    fn debian_family_switches_the_package_hint() {
        let report = diagnose(
            "ID=ubuntu\nID_LIKE=debian\n",
            &SessionSnapshot {
                wayland_display: Some("wayland-0".to_owned()),
                display: None,
                session_type: Some("wayland".to_owned()),
                current_desktop: Some("ubuntu:GNOME".to_owned()),
                uinput_writable: false,
                xtest_available: false,
                portal_pointer: false,
                portal_keyboard: false,
                portal_eis: false,
                wlroots_pointer: false,
                wlroots_keyboard: false,
            },
            None,
        );
        assert_eq!(report.family, "debian");
        assert!(report.hints.iter().any(|hint| hint.contains("apt")));
        assert!(!report.backend_ok);
    }
}
