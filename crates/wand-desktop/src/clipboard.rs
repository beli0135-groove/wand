use std::io::Write;
use std::process::{Command, Stdio};

use crate::error::DesktopError;

/// In-memory clipboard used by tests and by the typing planner.
#[derive(Debug, Clone)]
pub struct MemoryClipboard {
    pub tool: Option<&'static str>,
    pub text: String,
    pub fail_restore: bool,
    pub pastes: Vec<char>,
}

impl MemoryClipboard {
    pub fn paste(&mut self, ch: char) -> Result<(), DesktopError> {
        let Some(tool) = self.tool else {
            return Err(DesktopError::new("neither wl-copy nor xclip is available"));
        };
        let saved = self.text.clone();
        self.text = ch.to_string();
        self.pastes.push(ch);
        if self.fail_restore {
            return Err(DesktopError::new(format!(
                "restoring the clipboard with {tool} failed"
            )));
        }
        self.text = saved;
        Ok(())
    }
}

pub fn tool_for_session(wayland: bool) -> &'static str {
    if wayland { "wl-copy" } else { "xclip" }
}

/// Saves the clipboard, writes one character, and leaves restoration to the caller
/// after the paste keystroke.
pub struct StagedClipboard {
    tool: &'static str,
    wayland: bool,
    saved: String,
}

impl StagedClipboard {
    pub fn stage(ch: char) -> Result<Self, DesktopError> {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let tool = tool_for_session(wayland);
        if which(tool).is_none() {
            return Err(DesktopError::new(format!("{tool} is not available")));
        }
        let reader = if wayland { "wl-paste" } else { "xclip" };
        let saved = read_clip(reader, wayland).unwrap_or_default();
        write_clip(tool, wayland, &ch.to_string())?;
        Ok(Self {
            tool,
            wayland,
            saved,
        })
    }

    pub fn restore(self) -> Result<(), DesktopError> {
        write_clip(self.tool, self.wayland, &self.saved).map_err(|_| {
            DesktopError::new(format!("restoring the clipboard with {} failed", self.tool))
        })
    }
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn read_clip(tool: &str, wayland: bool) -> Result<String, DesktopError> {
    let mut cmd = Command::new(tool);
    if !wayland {
        cmd.args(["-selection", "clipboard", "-o"]);
    }
    let output = cmd
        .output()
        .map_err(|err| DesktopError::new(format!("{tool} is not available: {err}")))?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn write_clip(tool: &str, wayland: bool, text: &str) -> Result<(), DesktopError> {
    let mut cmd = Command::new(tool);
    if !wayland {
        cmd.args(["-selection", "clipboard"]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| DesktopError::new(format!("{tool} is not available: {err}")))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| DesktopError::new(format!("{tool} write failed: {err}")))?;
    }
    let status = child
        .wait()
        .map_err(|err| DesktopError::new(format!("{tool} write failed: {err}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(DesktopError::new(format!("{tool} write failed")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeyCode;
    use crate::layout::LayoutMap;

    fn layout() -> LayoutMap {
        LayoutMap::from_pairs([('a', KeyCode::KEY_A, false), ('B', KeyCode::KEY_B, true)])
    }

    #[test]
    fn ascii_uses_keys_and_other_characters_paste() {
        let map = layout();
        assert_eq!(map.key_for('a'), Some((KeyCode::KEY_A, false)));
        assert_eq!(map.key_for('B'), Some((KeyCode::KEY_B, true)));
        assert!(map.key_for('é').is_none());
        let mut clip = MemoryClipboard {
            tool: Some("wl-copy"),
            text: "saved".to_owned(),
            fail_restore: false,
            pastes: Vec::new(),
        };
        clip.paste('é').unwrap();
        assert_eq!(clip.pastes, vec!['é']);
        assert_eq!(clip.text, "saved");
    }

    #[test]
    fn missing_clipboard_tool_names_both_tools() {
        let mut clip = MemoryClipboard {
            tool: None,
            text: String::new(),
            fail_restore: false,
            pastes: Vec::new(),
        };
        let err = clip.paste('é').unwrap_err();
        assert!(err.message.contains("wl-copy"));
        assert!(err.message.contains("xclip"));
    }

    #[test]
    fn restoring_the_clipboard_names_the_failure() {
        let mut clip = MemoryClipboard {
            tool: Some("xclip"),
            text: "saved".to_owned(),
            fail_restore: true,
            pastes: Vec::new(),
        };
        let err = clip.paste('é').unwrap_err();
        assert!(err.message.contains("restoring the clipboard"));
        assert!(err.message.contains("xclip"));
    }
}
