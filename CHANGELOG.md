## v. 1.1.0

File reading: `read.text`, `read.lines`, `read.json`, `read.csv`, and `parse.json`. JSON floats become strings unless `floats=error`.
`@shell` capture with `@endshell into $out` and `status=$code`.
Built-in list and string functions, `append`, and `for`.
`try` / `else` / `$error`, plus `win.exists` and `web.exists`.
Browser tabs, frames, dialogs, upload, download, and `web.eval ... json`.
Window geometry fields and `win.move`, `win.resize`, `win.maximize`, `win.workspace`.
Desktop capture and matching: `screen.shot`, `screen.pixel`, `screen.find`.
AT-SPI selectors: `ui.find`, `ui.exists`, `ui.wait`, `ui.click`, `ui.type`, `ui.read`, `ui.list`.
`wand doctor` reports `capture`, `capture_detail`, `screen_scale`, and `a11y_bus`.
`wand emit` writes Python for the new commands, and for `win.find`, `win.wait`, `web.wait_for`, `web.read`, and `assert`.

## v. 1.0.0

## v. 0.2.3

104

## v. 0.2.2

103 - mouse down, up

## v. 0.2.1

`$param[0]` reads arguments after the script file, up to 255 of them. `input` reads one line from the terminal. A value that is only an optional minus and digits is an integer. `$name[INDEX]` reads one element of a list.

## v. 0.2.0

Functions, `import`, `{{ }}` strings, both quote styles, `+` for numbers and text, `null`, reference and optional parameters, file `local`, case-insensitive names, `print`, `printf`, and file `log`.

## v. 0.1.0

100

`install.sh` asks before each sudo dependency install and finishes with `cargo build --release --locked`. New `web.type`, `web.press`, `web.screenshot`, `web.eval`, `web.move`, and `web.bring_to_front` commands. `mouse.drag`, `mouse.scroll`, and human curves. Non-ASCII `kb.type` pastes through the clipboard. `win.guard`, `win.close`, and `win.minimize`, plus GNOME, Sway, and Hyprland window control. Optional portal and wlroots input. `wand emit` writes a Python script. A source PKGBUILD is included for a later submission. The script parser is built once per file. Debian, Fedora, openSUSE, and the AUR were not uploaded.
