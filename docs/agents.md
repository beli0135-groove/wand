# Wand agent brief

Audience: coding agents. Humans should use `docs/manual.md`. This file is the dense contract for writing `.wand` scripts and for changing the Wand compiler/runtime.

Version in this tree: `1.2.1`. License: GPL-3.0-or-later. Edition 2024. Workspace `rust-version` 1.99.

## What Wand is

Wand is a Linux desktop and browser automation language plus a CLI named `wand`. A script is a line-oriented text file, usually `.wand`. The binary checks, runs, formats, or emits Python.

It can:

- branch, loop, call functions, catch runtime errors
- read/write text, lines, JSON, CSV
- run the login shell
- drive Chromium over CDP (`web.*`)
- move/click/type through uinput, XTEST, portal, or wlroots (`mouse.*`, `kb.*`)
- find/place windows (`win.*`)
- capture and match the screen (`screen.*`)
- walk AT-SPI (`ui.*`)
- send HTTP (`http.*`), read and write the clipboard (`clip.*`), and match regular expressions

It cannot: run on non-Linux, drive Firefox, use floats as a value type, or treat `$` inside quotes as interpolation.

## Read these files

| Need | File |
| --- | --- |
| Human command reference | `docs/manual.md` |
| CLI surface | `crates/wand-cli/src/lib.rs` |
| Parse / shape / fmt / include | `crates/wand-syntax/src/` |
| Type check and IR | `crates/wand-ir/src/check.rs`, `op.rs` |
| Interpreter | `crates/wand-runtime/src/exec.rs` |
| Values, builtins, `+` rules | `crates/wand-runtime/src/value.rs` |
| File IO | `crates/wand-runtime/src/read.rs`, `save.rs` |
| Emit Python | `crates/wand-cli/src/emit.rs` |
| Doctor JSON | `crates/wand-cli/src/doctor.rs` |

Pipeline, always in this order:

1. `wand_syntax::parse`
2. `expand_includes` then `expand_imports`
3. `wand_ir::lower` (type check)
4. `wand_runtime::execute`, or `wand emit`, or `wand fmt`

`check` stops after step 3. `fmt` rewrites source and does not run it. A script that does not parse is left untouched by `fmt`.

## CLI

```
wand check FILE
wand run FILE [ARG ...]
wand run --dry-run [--backend auto|uinput|xtest|portal|wlroots] [--capture auto|portal|x11|grim] FILE [ARG ...]
wand emit FILE [-o PATH]
wand fmt FILE [--check]
wand doctor [--json]
wand --help
wand --version
```

Flags go before the file. Args after the file become `$param[0]` .. `$param[254]`. 256 args fail with `too many parameters` before the script runs.

Exit code: script `exit N`, else `0`. A failed command exits non-zero and prints file, line, message.

`log` writes to stderr. `print` / `printf` write to stdout. `--dry-run` prints the action trace on stdout.

Doctor JSON fields: `distro_id`, `family`, `session`, `desktop`, `backend`, `backend_ok`, `backend_detail`, `uinput`, `xtest`, `browser`, `portal`, `wlroots`, `capture`, `capture_detail`, `screen_scale`, `a11y_bus`, `clipboard`, `clipboard_detail`, `hints`. `a11y_bus` is `enabled`, `disabled`, or `unavailable`. `clipboard` is `wayland`, `x11`, or `missing`.

## Language invariants

One command per line. `#` comments to end of line. Blocks close with `end`. Formatter indent is two spaces.

Names are case-insensitive: commands, keywords, functions, variables. Case stays significant in string text, file paths, and `$env.NAME`.

Values: `int` (i64), string, bool, `null`, list, map. No float type.

Assignment: `$name = EXPR`.

Strings: `"` or `'`. Interpolate with `{{$name}}`, `{{$env.NAME}}`, `{{expr}}`. A bare `$` in quotes is literal. `\{{` is a literal `{{`. Escapes: `\\`, active quote, `\n`, `\t`.

`$env.NAME` is required. Bare `$env` is an error. Missing env var names the variable and the source line.

`$param[N]`: `N` is a literal 0..254. `$param[$i]` is an error. `$param` without brackets is an ordinary variable. Missing arg: `parameter N is not set`. Text that is optional `-` plus digits and nothing else is an int. `" 10"` and `10a` stay text.

Wholly numeric text used with `+` adds. Otherwise `+` concatenates. `"15" + 1` is `16`. `"a15" + 1` is `"a151"`. `null`/`true`/`false` cannot use `+`.

`*` `/` `%` `-` and ordered comparisons need ints. `==`/`!=` need the same type. Overflow or `/ 0`: `integer arithmetic failed`. `and`/`or` need bools and short-circuit. `if` needs a bool.

List index: `$items[0]`, `$grid[1][0]`. Result type is Any. Negative or past-the-end: `list index is out of range`. Non-list: `index needs a list`.

Map field: `$w.title`. Non-map field access fails.

JSON mapping (`read.json`, `parse.json`, `web.eval ... json`):

- `null`/bool/string stay
- i64-fitting integer -> int
- bigger integer -> digit string
- non-integer number -> JSON text string, unless `floats=error`
- array -> list, object -> map
- depth > 128: `JSON is nested too deeply`

Builtins (reserved; cannot be `fn` names): `len`, `keys`, `has`, `trim`, `trim_start`, `trim_end`, `split`, `join`, `contains`, `starts_with`, `ends_with`, `replace`, `lower`, `upper`, `substr`, `int`, `str`, `now`, `regex_match`, `regex_find`, `regex_groups`, `regex_find_all`, `regex_replace`.

Regex uses a linear-time engine. `regex_match` is true when the pattern matches anywhere. `regex_find` returns the first full match or `null`. `regex_groups` returns `[full, g1, ...]` or `null`; an unmatched optional group is `null`. `regex_find_all` returns every non-overlapping full match. `regex_replace` replaces every match; `$1` and `$2` insert captures. An invalid pattern is catchable. A literal pattern is checked by `wand check`.

`now()` is UTC `YYYY-MM-DDTHH:MM:SSZ`.

Durations: `500ms`, `2s`, `1m`. No space.

Control:

```
if COND
else
end

repeat COUNT as $i
end

repeat while COND
end

for $item in $list
end

for $i, $item in $list
end

for $key, $value in $map
end

try
else
end

break
assert COND "message"
include "other.wand"
import "lib.wand"
exit
exit CODE
```

`try` requires `else`. Caught failures set `$error` to `{message, line, file}`. `break`, `return`, and `exit` are not caught. Vars first assigned in `try` are Any after `end`.

`for` snapshots the iterable. `append` inside the loop does not add turns. Loop vars stay visible after `end`. One var on a list binds the item. Two vars on a list bind index and item. Two vars on a map bind key and value in sorted key order. `for` on a string fails: `for needs a list` or `for needs a list or a map`.

`include` splices the whole file. Path is a plain string, relative to the including file, no interpolation. Cycle: `include cycle`.

`import` loads only `fn` definitions. Top-level commands in the imported file are an error. Cycle: `import cycle`. Duplicate function names, including case variants, are an error.

Functions:

```
fn greet($name, $title = "Dr", ?$nick, &$out)
  return $name
end
```

- Call may appear above `fn`. Mutual recursion is allowed. Depth cap 64: `recursion depth exceeded`.
- `&$name` is by reference. A literal cannot be passed to it.
- `?$name` omitted -> `null`. `?&$name` omitted binds nothing.
- Defaults are literals only. Args fill left to right. No named args. No skipping a required param.
- Missing `return` yields `""`, not `null`.
- Locals: names assigned in the function. Outer vars are readable. Writes need `&` or file `local`.
- `local` must appear before the first `fn`. `local $count` with no value is `null`. `import` does not copy locals.

A file of only `fn` definitions defines them and exits. Bodies run only when called.

## Dry-run contract

`--dry-run` does not touch desktop, browser, windows, screen, or AT-SPI. Files are not written. `read.*` still reads. Missing files still fail. `input` still reads a line. `@shell` interpolation is still checked; the shell is not started; `into` gets `""`; `status=` gets `0`.

| Command | Dry-run result |
| --- | --- |
| `web.fill ... secret` | prints `***` |
| `web.tabs` | `[{index: 0, title: "<dry-run>", url: "", active: true}]` |
| `web.download` | `"<dry-run>"` |
| `web.eval ... json` | `null` |
| `win.*` maps | placeholder title `<dry-run>`, geometry 0, flags null |
| `win.exists` | `true` |
| `web.exists` | `true` |
| `screen.shot` | traced only |
| `screen.pixel` | `"#000000"` |
| `screen.find` | `null`, template not read |
| `ui.find` / `ui.wait` | placeholder, `name` = selector |
| `ui.exists` | `true` |
| `ui.read` | the selector |
| `ui.list` | empty list |
| `http.*` | placeholder map, secrets masked in the trace |
| `clip.get` | `""` |
| `clip.set` / `clip.clear` | traced only |

Use `--dry-run` before any script that would click, type, or open Chromium on a live session.

## Command catalog

Unknown command, option, or flag is an error. Flags are bare words. Options are `name=value`. `into $var` is required wherever listed.

### Core

| Syntax | Notes |
| --- | --- |
| `sleep DURATION` | |
| `print TEXT` | stdout |
| `printf FORMAT ARG ...` | `%s` and `%%` only. Not a function. |
| `input PROMPT into $name` | one line; same int-or-text rule as `$param` |
| `log TEXT` / `log TEXT file=PATH` | default `wand.log`; UTC timestamp prefix |
| `exit` / `exit CODE` | CODE is int literal or int var |
| `assert COND` / `assert COND "message"` | failure is catchable by `try` |

### Files and data

| Syntax | Notes |
| --- | --- |
| `read.text PATH into $text` | UTF-8; keeps one trailing newline; invalid UTF-8: `PATH is not valid UTF-8` |
| `read.lines PATH into $lines` | split on `\n`; strip trailing `\r`; drop one empty line caused by a final newline |
| `read.json PATH into $data` / `... floats=error` | |
| `read.csv PATH into $rows` / `header=false` / `delimiter=";"` | default header maps; extra fields fail; RFC 4180; BOM stripped; cells are strings; `delimiter="\\t"` is tab |
| `parse.json TEXT into $data` / `... floats=error` | |
| `append &$list VALUE` | `&` required; target must be a list |
| `save.text PATH TEXT` / `append` | creates parents |
| `save.csv PATH ROW` / `header=HEADER append` | ROW is a list |
| `save.json PATH VALUE` / `append` | one JSON value per line, not an array |

Missing file: `cannot read PATH: ...`. `floats=` is valid only on `read.json`, `parse.json`, and `http.*` with the `json` flag.

### HTTP and clipboard

| Syntax | Notes |
| --- | --- |
| `http.get URL into $resp` | Also `post`, `put`, `patch`, `delete`, `head`. Options: `header="K: V"` (repeatable), `headers=$map`, `query=$map`, `timeout=30s`, `follow=true`, `json`, `floats=string\|error`, `fail=false`. `body=` / `json_body=` on post/put/patch/delete. |
| `$resp` | map: `status` int, `ok` bool, `url` final URL, `headers` lowercase map, `body` string, `json` when requested |
| `clip.get into $text` | UTF-8 clipboard text, `""` when empty |
| `clip.set TEXT` / `clip.clear` | Wayland `wl-paste`/`wl-copy`; X11 `xclip` then `xsel` |

Default `fail=false`: non-2xx still returns the map. Transport errors fail and `try` can catch them. `fail=true` makes non-2xx catchable. `json_body=` sets `Content-Type: application/json` unless overridden. Mask `Authorization`, `Cookie`, `X-API-Key`, and `$env` values in `--dry-run` and HTTP errors.

### Shell

```
@shell
echo {{$name}}
@endshell
@endshell into $out
@endshell status=$code
@endshell into $out status=$code
```

Runs `$SHELL`. Body keeps case, blanks, and `#`. `{{ }}` inserts one quoted shell word. Fish quoting if `$SHELL` ends with `fish`, else POSIX single quotes. Non-zero without `status=`: `shell exited with status N`. Signal death stores `128+signal`. Capture strips one trailing stdout newline. stderr stays on the terminal. Nested, unclosed, or stray `@endshell` is an error. `@endshell` takes no extra words.

### Browser

Requires Chromium on PATH: `chromium`, `chromium-browser`, `google-chrome-stable`, `google-chrome`. Selectors are CSS. Most commands fail with `no page is open` until `web.goto` or equivalent has a page. `web.*` ignores `win.guard`.

| Syntax | Notes |
| --- | --- |
| `web.open` / `headless=true` / `profile=DIR` / `attach=URL` / `browser=chromium` | second open fails; `attach` cannot mix with `profile` or `headless` |
| `web.close` | |
| `web.goto URL` / `wait=load` / `wait=idle` | idle cap 1.5s |
| `web.click SELECTOR` / `button=left\|right\|middle` `count=1..255` `timeout=10s` | |
| `web.fill SELECTOR TEXT` / `secret` `timeout=10s` | sets value, fires input/change |
| `web.wait_for SELECTOR` / `state=visible\|hidden\|attached` `timeout=10s` | poll 50ms |
| `web.exists SELECTOR into $ok` / `state=` `timeout=0s` | miss/timeout stores `false` |
| `web.read SELECTOR into $name` / `attr=NAME` `timeout=10s` | |
| `web.select SELECTOR VALUE` / `by=value\|label` | |
| `web.type SELECTOR TEXT` / `delay=50ms` | |
| `web.press KEY` / `web.press KEY SELECTOR` | |
| `web.screenshot PATH` / `web.screenshot PATH SELECTOR` | |
| `web.eval JS` / `into $name` / `json into $name` | `json` requires `into` |
| `web.move SELECTOR` / `human` `offset=X,Y` | |
| `web.bring_to_front` | |
| `web.tabs into $tabs` | maps: `index`, `title`, `url`, `active` |
| `web.tab N` / `title="..."` / `url="..."` / `new URL` / `close` | substring match; switch clears frame; miss: `no tab matching …` |
| `web.frame SELECTOR` / `web.frame main` | same-process only; cross-origin: `cross-origin frame is not supported`; missing: `could not find frame SELECTOR` |
| `web.dialog accept\|dismiss` / `prompt="text"` | set before the action; default accepts alert and dismisses others; policy is consumed once |
| `web.upload SELECTOR PATH...` | missing file fails before the browser |
| `web.download into $path` / `dir=DIR` `timeout=60s` | start the download, then wait; default dir `$XDG_DOWNLOAD_DIR` or cwd |

Popup: current page stays the opener until `web.tab`.

### Mouse and keyboard

`--backend` applies only when the script uses `mouse.*`, `kb.*`, `ui.click`, or `ui.type`. Absolute coords are logical desktop coords, including rotation.

| Syntax | Notes |
| --- | --- |
| `mouse.move X Y` / `rel` `dur=300ms` `human` | |
| `mouse.drag X1 Y1 X2 Y2` / `dur=500ms` `human` | both corners required |
| `mouse.scroll DY` / `DX` | positive DY is down |
| `mouse.click` / `X Y` / `button=` | one coord without the other is an error |
| `mouse.double_click` / `X Y` | |
| `mouse.right_click` / `X Y` | |
| `mouse.down` / `button=` | no coords; already down is an error |
| `mouse.up` / `button=` | not down is an error; leftover buttons released on exit/fail |
| `kb.type TEXT` / `delay=12ms` | layout-unproducible chars paste via clipboard |
| `kb.key NAME` | `enter`/`return`, `escape`/`esc`, `super`/`meta`/`win`, `f1`..`f12`, letters, digits |
| `kb.hotkey COMBO` | `ctrl+shift+t`; at least two keys |

Hold pattern: `mouse.down`, `sleep`, `mouse.move`, `mouse.up`. Left and right holds may overlap.

### Windows

`TARGET` is a title substring or a window map. Title match is contains. `class` is exact. `pid` is exact.

Window map fields: `title`, `class`, `pid`, `handle`, `x`, `y`, `w`, `h`, `focused`, `minimized`, `maximized`, `workspace`. Unknown backend fields are `null`.

| Syntax | Notes |
| --- | --- |
| `win.find TITLE into $w` / `class=` `pid=` | miss fails |
| `win.exists TITLE into $ok` / `class=` | miss stores `false` |
| `win.activate TARGET` / `timeout=2s` | |
| `win.wait TITLE` / `class=` `timeout=10s` `into $w` | `into` optional |
| `win.active into $w` | |
| `win.list` / `into $wins` | |
| `win.close TARGET` | |
| `win.minimize TARGET` | Sway scratchpad; Hyprland workspace `minimized` |
| `win.move TARGET X Y` | |
| `win.resize TARGET W H` | |
| `win.maximize TARGET` / `off` | |
| `win.workspace TARGET N` | index or name |
| `win.guard TARGET` / `mode=refocus\|pause\|fail` `timeout=30s` | checked before `mouse.*`/`kb.*` only |
| `win.guard off` | |

Placement support:

| Command | KDE Wayland | GNOME Wayland | Sway | Hyprland | X11 |
| --- | --- | --- | --- | --- | --- |
| move/resize | yes | no | floating only | floating only | yes |
| maximize | yes | if extension exposes it | no | no | yes |
| workspace | yes | if extension exposes it | yes | yes | yes |

Tiled Sway/Hyprland: `window is tiled; float it first`. GNOME move/resize: `win.move is not supported on GNOME Wayland` / `win.resize ...`.

Backends: KDE Wayland KWin script; GNOME Window Calls extension (`org.gnome.Shell.Eval` is not used); Sway `swaymsg`; Hyprland `hyprctl`; other X11 EWMH.

### Screen

Logical coords in, logical coords out. Capture is physical pixels. Templates must come from the same machine and scale.

| Syntax | Notes |
| --- | --- |
| `screen.shot PATH` / `region=X,Y,W,H` | creates parents; write fail: `cannot write PATH` |
| `screen.pixel X Y into $color` | `"#rrggbb"`; outside: `pixel X,Y is outside the screen` |
| `screen.find PATH into $hit` / `region=` `threshold=` `timeout=0s` `exact` | miss stores `null`; hit `{x,y,w,h,cx,cy,score}`; score is permille; default threshold 900; `0.95` -> 950; timeout polls every 250ms; too large: `search area too large; set region=` |

`--capture auto`: Wayland portal Screenshot, X11 `GetImage`. `x11` on Wayland is refused unless `WAND_XVFB` is set. `grim` only when requested.

### Native UI

Selector is accessible name. Default match is case-insensitive substring. `exact` requires equality. `role=` and `app=` filter. `index=N` default 0. Negative index: `index must not be negative`.

Element map: `{name, role, app, x, y, w, h, cx, cy, enabled, focused, actions}`.

| Syntax | Notes |
| --- | --- |
| `ui.find NAME into $el` / `role=` `app=` `index=` `exact` | miss: `no element matching NAME` |
| `ui.exists NAME into $ok` / same filters | miss stores `false` |
| `ui.wait NAME into $el` / `timeout=10s` | poll 100ms; timeout: `timed out waiting for NAME` |
| `ui.click NAME` / `$el` / `via=action\|mouse` | prefers AT-SPI `click`/`press`/`activate`, else mouse at centre; `via=action` miss: `element has no click action` |
| `ui.type NAME TEXT` | EditableText, else click + `ctrl+a` + `kb.type` |
| `ui.read NAME into $text` | Text interface, else accessible name |
| `ui.list into $els` / `app=` | |

Walk caps: depth 64, 20_000 nodes, 2s D-Bus timeout. Prefer `ui.*` for named controls. Use `screen.find` for canvases/games. Electron/Chromium may need `--force-renderer-accessibility`. Qt may need `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`.

## Backend selection

Input `--backend auto`:

- Wayland + writable `/dev/uinput` -> uinput
- X11 + XTEST -> XTEST
- X11 without XTEST -> uinput if writable

`auto` does not pick wlroots. `xtest` is refused on Wayland. Portal/wlroots are opt-in.

Window backend follows the session, not `--backend`.

## Script best practices

1. `wand check` then `wand run --dry-run` before a live run.
2. Prefer `web.*` selectors over screen coords for pages. Prefer `ui.*` over `screen.find` for named native controls. Use `screen.find` when there is no tree.
3. After `screen.find`, click `$hit.cx` `$hit.cy`. After `ui.find`, `ui.click $el` or click `$el.cx` `$el.cy`.
4. Use `win.exists` / `web.exists` / `ui.exists` when absence is normal. Use `find`/`wait` when absence is failure.
5. Set `web.dialog` before the click that opens the dialog.
6. `web.click "#export"` then `web.download into $file`.
7. Put secrets in the environment and read `$env.NAME`. Mark `web.fill ... secret`.
8. Quote interpolated shell values only through `{{ }}`. Do not splice raw `$vars` into shell text and expect Wand quoting.
9. `try`/`else` for recoverable command failure. Do not expect it to catch `exit`, `return`, or `break`.
10. `floats=error` when a JSON float must not become a string.
11. `screen.find ... region=` on large desktops.
12. Float tiled Sway/Hyprland windows before `win.move`/`win.resize`.
13. `win.guard` around desktop input when focus can be stolen. It does not protect `web.*`.
14. Release `mouse.down` with `mouse.up`. The runtime also releases leftovers.
15. Keep `include` for whole-file splice and `import` for libraries of functions.
16. Run `wand fmt` after edits.

Minimal script:

```
$name = "Ada"
if $name != ""
  print "hi {{$name}}"
end
save.text "hello.txt" "hi {{$name}}"
```

Wait-and-click pattern:

```
win.wait "Editor" into $w
win.activate $w
win.guard $w
ui.wait "Save" role=button into $el
ui.click $el
```

Browser pattern:

```
web.open headless=true
web.goto "https://example.test"
web.wait_for "#ready"
web.fill "#email" $env.APP_USER
web.fill "#password" $env.APP_PASS secret
web.click "button[type=submit]"
web.read ".invoice" into $inv
web.close
```

## Code map

| Crate | Role |
| --- | --- |
| `wand-syntax` | parse, shape commands, fmt, include/import |
| `wand-ir` | type check, lower to `Op`, `needs_*` flags |
| `wand-runtime` | interpreter, values, read/save |
| `wand-desktop` | pointer/keyboard backends, clipboard paste |
| `wand-browser` | Chromium CDP + mock |
| `wand-window` | KWin, GNOME, Sway, Hyprland, EWMH + mock |
| `wand-screen` | capture, PNG, NCC match + mock |
| `wand-a11y` | AT-SPI live + recorded-tree mock |
| `wand-cli` | clap, doctor, emit, error render |

`needs_desktop`: mouse, keyboard, `ui.click`, `ui.type`.
`needs_browser`: any `web.*`.
`needs_windows`: any `win.*`.
`needs_screen`: any `screen.*`.
`needs_a11y`: any `ui.*`.

Runtime errors are `Err(RuntimeError { span, message })`. `try` catches those. `Halt::{Break, Exit, Return}` is not a runtime error.

Interpreter tests inject mocks: `MockDesktop`, `MockBrowser`, `MockWindow`, `MockScreen`, `MockA11y`. Live backends stay behind ignore flags.

## Changing Wand

Required before a PR:

```
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Lints: `unsafe_code = forbid`. Clippy denies `unwrap_used`, `expect_used`, `todo`, `dbg_macro`. `-D warnings` also fails `dead_code` and related warnings.

When adding a command, update all of: parser/shape, IR check/op, runtime exec, emit Python, `docs/manual.md`, tests for the happy path and the sad paths, and this file if the contract changed.

Tests to keep ignored unless the matching env is set:

| Flag | What it unlocks |
| --- | --- |
| `WAND_XVFB` | X11/EWMH/XTEST against a dedicated X server, never a Wayland `DISPLAY` |
| `WAND_PORTAL=1` | portal input session |
| `WAND_WLROOTS=1` | wlroots virtual pointer/keyboard |
| `WAND_ATSPI=1` | live AT-SPI |
| `WAND_SCREEN` | live screen capture |
| Chromium on PATH | ignored headless browser tests |

Do not point XTEST or EWMH tests at `DISPLAY=:0`. Do not open a portal session from ordinary `cargo test`. `install.sh` asks before each `sudo`; tests stub sudo through `WAND_SUDO`.

Emit must write real Python for every command, including v1.1 commands, `http.*`, `clip.*`, regex builtins, `win.find`, `win.wait`, `web.wait_for`, `web.read`, and `assert`, so `try`/`else` can be reproduced. No `pass` stubs. Helpers import only the modules the script uses. `http.*` uses `urllib.request`. Regex uses `re`. Clipboard helpers call `wl-paste`/`wl-copy` on Wayland and `xclip`/`xsel` on X11. Wayland `screen.*` helpers call the Screenshot portal through `gdbus`, then fall back to `grim` or `spectacle`. KDE window helpers use `kdotool`. `read.json` / `parse.json` honour `floats=error` and keep the original JSON number text. `$error.line` is the failing statement.

Human docs stay in `docs/manual.md`. Keep this file aligned with the implementation, not with planned work.
