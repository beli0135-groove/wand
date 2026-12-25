# What's new

## v1.2.1

Bug fixes.

- `win.list` and the other `win.*` commands work on KWin 6 when fractional scaling makes window coordinates fractional, such as `y = 193.73`. The coordinates are rounded to whole pixels.
- `wand emit` keeps interpolated values in strings such as `"hi {{$name}}"` and `$env.NAME`, and prints them the same way `wand run` does.

## v1.2

Wand can now talk to HTTP APIs, use the desktop clipboard on purpose, and match text with regular expressions.

### HTTP

A script can call `http.get`, `http.post`, `http.put`, `http.patch`, `http.delete`, and `http.head`. Each call stores a map with the status, whether the status is OK, the final URL, the response headers, and the body. Pass `json` to parse the body the same way `parse.json` does.

By default a 404 or 500 still returns that map. Set `fail=true` if a non-success status should stop the script. Timeouts, DNS failures, and connection errors are catchable with `try`. `--dry-run` prints the request and hides `Authorization`, `Cookie`, `X-API-Key`, and `$env` values.

### Clipboard

`clip.get`, `clip.set`, and `clip.clear` read and write clipboard text. Wayland uses `wl-paste` and `wl-copy`. X11 uses `xclip`, or `xsel` if `xclip` is missing. `wand doctor` now says whether a clipboard tool is ready. Typing with `kb.type` still pastes the same way it did before.

### Regular expressions

These calls work anywhere an expression is allowed:

- `regex_match` is true when the pattern matches anywhere in the text
- `regex_find` returns the first match, or `null`
- `regex_groups` returns the full match and each capture group, or `null`
- `regex_find_all` returns every non-overlapping match
- `regex_replace` replaces every match and can insert `$1`, `$2`, and later groups

A broken pattern is a normal runtime error. If the pattern is written as a string in the script, `wand check` catches it before the script runs.

### Also in this release

These features landed after 1.0 and ship with 1.2:

- Read files with `read.text`, `read.lines`, `read.json`, and `read.csv`, and parse JSON text with `parse.json`. A JSON float becomes a string unless you pass `floats=error`.
- Capture `@shell` output with `@endshell into $out` and `status=$code`.
- Use list and string functions, `append`, and `for`.
- Catch a failed command with `try` / `else` and read `$error`. Ask whether a window or page element is present with `win.exists` and `web.exists`.
- Work with browser tabs, frames, dialogs, upload, download, and `web.eval ... json`.
- Read window geometry and call `win.move`, `win.resize`, `win.maximize`, and `win.workspace`.
- Capture and match the screen with `screen.shot`, `screen.pixel`, and `screen.find`.
- Find and use native controls with `ui.find`, `ui.exists`, `ui.wait`, `ui.click`, `ui.type`, `ui.read`, and `ui.list`.
- `wand doctor` reports the capture backend, capture detail, screen scale, and accessibility bus.
- `wand emit` writes Python for these commands, and for `win.find`, `win.wait`, `web.wait_for`, `web.read`, and `assert`.

## v1.0

The first stable Wand. A script can branch, repeat, call functions, and drive the desktop and Chromium.

- `$param[0]` reads arguments after the script file, up to 255 of them. `input` reads one line from the terminal. A value that is only an optional minus and digits is an integer. `$name[INDEX]` reads one element of a list.
- Functions, `import`, `{{ }}` strings, both quote styles, `+` for numbers and text, `null`, reference and optional parameters, file `local`, case-insensitive names, `print`, `printf`, and file `log`.
- `install.sh` asks before each sudo dependency install and finishes with `cargo build --release --locked`.
- Browser commands include `web.type`, `web.press`, `web.screenshot`, `web.eval`, `web.move`, and `web.bring_to_front`.
- The pointer can drag, scroll, and follow a human curve. `mouse.down` and `mouse.up` hold a button.
- Non-ASCII `kb.type` pastes through the clipboard.
- Windows can be guarded, closed, and minimized. GNOME, Sway, and Hyprland are supported, with optional portal and wlroots input.
- `wand emit` writes a Python script.
