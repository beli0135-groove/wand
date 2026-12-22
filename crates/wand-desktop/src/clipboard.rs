use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use crate::error::DesktopError;

static TEST_BIN_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static TEST_WAYLAND: Mutex<Option<bool>> = Mutex::new(None);

/// Test hook: look up clipboard tools in `dir` and force the Wayland/X11 choice.
#[doc(hidden)]
pub fn set_clipboard_test_env(dir: Option<PathBuf>, wayland: Option<bool>) {
    if let Ok(mut slot) = TEST_BIN_DIR.lock() {
        *slot = dir;
    }
    if let Ok(mut slot) = TEST_WAYLAND.lock() {
        *slot = wayland;
    }
}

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

fn clip_which(name: &str) -> Option<PathBuf> {
    if let Ok(slot) = TEST_BIN_DIR.lock()
        && let Some(dir) = slot.as_ref()
    {
        let candidate = dir.join(name);
        return candidate.is_file().then_some(candidate);
    }
    which(name)
}

fn clip_wayland() -> bool {
    if let Ok(slot) = TEST_WAYLAND.lock()
        && let Some(wayland) = *slot
    {
        return wayland;
    }
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Reads the clipboard as UTF-8 text. An empty clipboard is `""`.
pub fn clipboard_get() -> Result<String, DesktopError> {
    let tools = clip_tools()?;
    read_explicit(&tools)
}

/// Writes UTF-8 text to the clipboard.
pub fn clipboard_set(text: &str) -> Result<(), DesktopError> {
    let tools = clip_tools()?;
    write_explicit(&tools, text)
}

/// Clears the clipboard.
pub fn clipboard_clear() -> Result<(), DesktopError> {
    clipboard_set("")
}

/// Doctor fields: backend name, ready flag, and a short detail.
pub fn clipboard_status() -> (String, bool, String) {
    match clip_tools() {
        Ok(tools) => (
            tools.backend.to_owned(),
            true,
            format!("{} / {}", tools.reader, tools.writer),
        ),
        Err(err) => ("missing".to_owned(), false, err.message),
    }
}

struct ClipTools {
    backend: &'static str,
    reader: &'static str,
    writer: &'static str,
    wayland: bool,
    xsel: bool,
}

fn clip_tools() -> Result<ClipTools, DesktopError> {
    let wayland = clip_wayland();
    if wayland {
        if clip_which("wl-paste").is_some() && clip_which("wl-copy").is_some() {
            return Ok(ClipTools {
                backend: "wayland",
                reader: "wl-paste",
                writer: "wl-copy",
                wayland: true,
                xsel: false,
            });
        }
        return Err(DesktopError::new(
            "clipboard needs wl-paste and wl-copy on Wayland",
        ));
    }
    if clip_which("xclip").is_some() {
        return Ok(ClipTools {
            backend: "x11",
            reader: "xclip",
            writer: "xclip",
            wayland: false,
            xsel: false,
        });
    }
    if clip_which("xsel").is_some() {
        return Ok(ClipTools {
            backend: "x11",
            reader: "xsel",
            writer: "xsel",
            wayland: false,
            xsel: true,
        });
    }
    Err(DesktopError::new("clipboard needs xclip or xsel on X11"))
}

fn read_explicit(tools: &ClipTools) -> Result<String, DesktopError> {
    let reader = clip_which(tools.reader).unwrap_or_else(|| PathBuf::from(tools.reader));
    let mut cmd = Command::new(reader);
    if tools.wayland {
        cmd.arg("--no-newline");
    } else if tools.xsel {
        cmd.args(["--clipboard", "--output"]);
    } else {
        cmd.args(["-selection", "clipboard", "-o"]);
    }
    let output = cmd
        .output()
        .map_err(|err| DesktopError::new(format!("{} is not available: {err}", tools.reader)))?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn write_explicit(tools: &ClipTools, text: &str) -> Result<(), DesktopError> {
    let writer = clip_which(tools.writer).unwrap_or_else(|| PathBuf::from(tools.writer));
    let mut cmd = Command::new(writer);
    if tools.xsel {
        cmd.args(["--clipboard", "--input"]);
    } else if !tools.wayland {
        cmd.args(["-selection", "clipboard"]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| DesktopError::new(format!("{} is not available: {err}", tools.writer)))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|err| DesktopError::new(format!("{} write failed: {err}", tools.writer)))?;
    }
    let status = child
        .wait()
        .map_err(|err| DesktopError::new(format!("{} write failed: {err}", tools.writer)))?;
    if status.success() {
        Ok(())
    } else {
        Err(DesktopError::new(format!("{} write failed", tools.writer)))
    }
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
    fn explicit_clipboard_round_trip_uses_path_tools() {
        let _guard = CLIP_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("wand-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = dir.join("store");
        write_tool(
            &dir.join("wl-copy"),
            &format!("#!/bin/sh\ncat > '{}'\n", store.display()),
        );
        write_tool(
            &dir.join("wl-paste"),
            &format!(
                "#!/bin/sh\nif [ -f '{}' ]; then cat '{}'; else exit 1; fi\n",
                store.display(),
                store.display()
            ),
        );
        write_tool(
            &dir.join("xclip"),
            &format!(
                "#!/bin/sh\nif [ \"$3\" = \"-o\" ] || [ \"$2\" = \"-o\" ]; then\n  if [ -f '{0}' ]; then cat '{0}'; else exit 1; fi\nelse\n  cat > '{0}'\nfi\n",
                store.display()
            ),
        );
        set_clipboard_test_env(Some(dir.clone()), Some(true));
        let result = (|| {
            clipboard_set("hello clip")?;
            let text = clipboard_get()?;
            clipboard_clear()?;
            let empty = clipboard_get()?;
            Ok::<_, DesktopError>((text, empty))
        })();
        set_clipboard_test_env(None, None);
        let (text, empty) = result.unwrap();
        assert_eq!(text, "hello clip");
        assert_eq!(empty, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_explicit_clipboard_tools_fail_cleanly() {
        let _guard = CLIP_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("wand-clip-miss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        set_clipboard_test_env(Some(dir.clone()), Some(true));
        let err = clipboard_get().unwrap_err();
        set_clipboard_test_env(None, None);
        assert!(err.message.contains("wl-paste"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_tool(path: &std::path::Path, body: &str) {
        std::fs::write(path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(path, perms).unwrap();
        }
    }

    static CLIP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
