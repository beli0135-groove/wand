# Wand manual

Wand is a scripting language for Linux desktop and browser automation. A script is a text file of commands. `wand` checks it, runs it, or rewrites it into a canonical layout.

A script can branch, repeat, do integer arithmetic, read the environment, write files, drive Chromium, move the pointer, type on the keyboard, and find or activate windows. Logs go to standard error. The process exit code is the script's `exit` code, or `0` when the script finishes without one.

```sh
wand check hello.wand
wand run hello.wand
wand fmt hello.wand
wand doctor
```

`wand --help` and `wand --version` print the command summary and the crate version. The usual file extension is `.wand`. The tool accepts any path.

## Contents

- [Installation](#installation)
  - [Install from source](#install-from-source)
- [Removing wand](#removing-wand)
- [Dependencies](#dependencies)
  - [To run a package](#to-run-a-package)
  - [To compile](#to-compile)
- [Compiling](#compiling)
- [Packages and release infrastructure](#packages-and-release-infrastructure)
- [General usage](#general-usage)
- [The language](#the-language)
  - [Values](#values)
  - [Operators](#operators)
  - [Durations](#durations)
  - [Control](#control)
- [Commands](#commands)
  - [sleep](#sleep)
  - [log](#log)
  - [exit](#exit)
  - [web.open](#web-open)
  - [web.close](#web-close)
  - [web.goto](#web-goto)
  - [web.click](#web-click)
  - [web.fill](#web-fill)
  - [web.wait_for](#web-wait-for)
  - [web.read](#web-read)
  - [web.select](#web-select)
  - [mouse.move](#mouse-move)
  - [mouse.click](#mouse-click)
  - [mouse.double_click](#mouse-double-click)
  - [mouse.right_click](#mouse-right-click)
  - [kb.type](#kb-type)
  - [kb.key](#kb-key)
  - [kb.hotkey](#kb-hotkey)
  - [save.text](#save-text)
  - [save.csv](#save-csv)
  - [save.json](#save-json)
  - [win.find](#win-find)
  - [win.activate](#win-activate)
  - [win.wait](#win-wait)
  - [win.active](#win-active)
  - [win.list](#win-list)
- [A short script](#a-short-script)
- [License](#license)

## Installation

Prebuilt packages are attached to [GitHub Releases](https://github.com/beli0135-groove/wand/releases) after the first `v*` tag. Download the asset that matches the distribution, then install that file. The package name is `wand`. It puts the binary at `/usr/bin/wand` and ships the GPL-3.0-or-later text.

```sh
# Debian, Ubuntu, Mint
sudo apt install ./wand_*.deb

# Fedora, RHEL
sudo dnf install ./wand-*.fc.x86_64.rpm

# openSUSE
sudo zypper install ./wand-*.suse.x86_64.rpm

# Arch, CachyOS, Manjaro
sudo pacman -U ./wand-*.pkg.tar.zst
```

The package depends on the shared library `libxkbcommon`. Chromium is recommended, not required, so the package installs when Chromium is absent. `web.*` fails at runtime until a Chromium binary is on `PATH`. Desktop input needs a writable `/dev/uinput` on Wayland. The package does not change device permissions.

Confirm the install:

```sh
wand --version
wand doctor
```

### Install from source

This needs Rust 1.99, a C compiler, `pkg-config`, and the `libxkbcommon` headers. See [Dependencies](#dependencies).

```sh
git clone https://github.com/beli0135-groove/wand.git
cd wand
cargo build --release --locked
```

Copy `target/release/wand` onto `PATH`, for example `~/.local/bin`:

```sh
install -Dm755 target/release/wand ~/.local/bin/wand
```

## Removing wand

Remove the package with the same package manager. That deletes `/usr/bin/wand` and the license file the package installed. It leaves Chromium, and it does not revoke access to `/dev/uinput`.

```sh
# Debian, Ubuntu, Mint
sudo apt remove wand

# Fedora, RHEL
sudo dnf remove wand

# openSUSE
sudo zypper remove wand

# Arch, CachyOS, Manjaro
sudo pacman -R wand
```

A source install is the file you copied. Delete that copy:

```sh
rm ~/.local/bin/wand
```

Use the path you actually used. `cargo clean` in the clone removes build output. It does not uninstall a copy that is already on `PATH`.

## Dependencies

### To run a package

| Need | When | Package name |
| --- | --- | --- |
| `libxkbcommon.so.0` | Always. The binary is dynamically linked. | Arch and Fedora: `libxkbcommon`. Debian and openSUSE: `libxkbcommon0`. |
| Writable `/dev/uinput` | `mouse.*` and `kb.*` on Wayland, and on X11 when XTEST is missing. | Not a package. `wand doctor` reports it. |
| X11 with the XTEST extension | `mouse.*` and `kb.*` when the backend is `xtest`. | Comes with the X server. |
| Chromium | Any `web.*` command. | `chromium` on Arch, Debian, Fedora, and openSUSE. |
| A desktop session | `win.*`. KDE on Wayland uses KWin. Other X11 desktops use EWMH. | The session you are logged into. |

`wand doctor` prints the distro family, the session, the input backend, `/dev/uinput`, XTEST, and the browser path. `wand doctor --json` prints the same report as JSON. Fields are `distro_id`, `family`, `session`, `desktop`, `backend`, `backend_ok`, `backend_detail`, `uinput`, `xtest`, `browser`, and `hints`.

Chromium is found on `PATH` under one of these names, in this order: `chromium`, `chromium-browser`, `google-chrome-stable`, `google-chrome`.

On Wayland, `/dev/uinput` must be writable by the user. Grant access with a uaccess udev rule, or add the user to the `input` group and log in again. `wand doctor` says so when the device is missing. Joining `input` is broader than wand needs. A udev rule that tags `/dev/uinput` for the current seat is the narrower choice.

### To compile

| Distribution | Build packages |
| --- | --- |
| Arch, CachyOS, Manjaro | `base-devel`, `libxkbcommon` |
| Debian, Ubuntu, Mint | `build-essential`, `pkg-config`, `libxkbcommon-dev` |
| Fedora, RHEL | `gcc`, `pkgconf-pkg-config`, `libxkbcommon-devel` |
| openSUSE | `gcc`, `pkgconf-pkg-config`, `libxkbcommon-devel` |

Rust 1.99 or newer. The workspace `rust-version` is `1.99`. Install it with rustup if the distro package is older:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --default-toolchain 1.99.0 --profile minimal
```

The release profile uses thin LTO, one codegen unit, and strips symbols. The binary still links `libxkbcommon`, `libgcc_s`, `libm`, and `libc`.

## Compiling

From the repository root:

```sh
cargo build --release --locked
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

`cargo build --release --locked` builds only what `Cargo.lock` records. The binary is `target/release/wand`. `cargo run -p wand-cli -- doctor` builds a debug binary and runs it.

`cargo test` skips the live desktop and browser tests. Those are ignored because they talk to a session or need Chromium:

```sh
cargo test -p wand-window -- --ignored lists_windows_on_kde
cargo test -p wand-window -- --ignored lists_windows_on_a_dedicated_x_server
cargo test -p wand-browser -- --ignored headless_form_round_trip
```

The KWin test uses the current session bus and does not move the pointer. The X11 and XTEST tests run only when `WAND_XVFB` is set, so they never attach to a Wayland `DISPLAY`. The browser test no-ops until `chromium` is on `PATH`.

Before a pull request, run format, clippy, and the test suite. See [CONTRIBUTING.md](../CONTRIBUTING.md).

## Packages and release infrastructure

The git repository does not contain the `.deb`, `.rpm`, or Arch package. A pushed tag that matches `v*` runs `.github/workflows/release.yml`. Ordinary pushes do not. The workflow builds four artifacts and attaches them, plus `SHA256SUMS`, to that GitHub Release.

| Job | Container | Script argument | Artifact |
| --- | --- | --- | --- |
| deb | `debian:stable` | `deb` | `wand_<version>-1_amd64.deb` |
| rpm-fedora | `fedora:latest` | `rpm-fedora` | `wand-<version>-1.fc.x86_64.rpm` |
| rpm-suse | `opensuse/tumbleweed` | `rpm-suse` | `wand-<version>-1.suse.x86_64.rpm` |
| arch | `archlinux:latest` | `arch` | `wand-<version>-1-x86_64.pkg.tar.zst` |

Each job installs the build packages from the table above, then Rust 1.99.0, then `packaging/build-release.sh`. The script runs `cargo build --release --locked -p wand-cli` and writes the package under `dist/`.

- Debian metadata is `[package.metadata.deb]` on `crates/wand-cli`. The package name is `wand`. `depends = "$auto"` records the shared libraries of the binary built in the Debian container. Chromium is `Recommends`. The license text is `/usr/share/doc/wand/copyright`. Built with cargo-deb 3.8.0.
- Fedora and openSUSE share `[package.metadata.generate-rpm]`. `--variant fedora` requires `libxkbcommon` and uses release `1.fc`. `--variant suse` requires `libxkbcommon0` and uses release `1.suse`. Chromium is a recommendation. There are no scriptlets. The license text is `/usr/share/licenses/wand/LICENSE`. Built with cargo-generate-rpm 0.21.1.
- Arch metadata is `packaging/arch/PKGBUILD`. It packages the release binary. It does not compile on the machine that installs the `.pkg.tar.zst`. `libxkbcommon` is required. Chromium is optional (`chromium: web commands`). The license text is `/usr/share/licenses/wand/LICENSE`.

Build one package locally:

```sh
./packaging/build-release.sh deb
./packaging/build-release.sh rpm-fedora
./packaging/build-release.sh rpm-suse
./packaging/build-release.sh arch
```

Run the Debian and RPM commands in those distributions. On Arch, `cargo deb` and `cargo generate-rpm` would record Arch library names, which are the wrong package names for Debian and Fedora. The Arch command runs `makepkg` and does not install the package. `makepkg` refuses to run as root, so the script drops to a `builder` user when it is root. That is the case in the Arch CI image.

`dist/` is gitignored.

The workspace crates are:

| Crate | Role |
| --- | --- |
| `wand-syntax` | Parser, includes, formatter |
| `wand-ir` | Type check and owned operations |
| `wand-runtime` | Interpreter |
| `wand-desktop` | Session probe, uinput, XTEST, key names |
| `wand-browser` | Chromium over the DevTools protocol |
| `wand-window` | KWin on KDE Wayland, EWMH on X11 |
| `wand-cli` | The `wand` binary |

## General usage

```sh
wand check FILE
wand run FILE [--backend auto|uinput|xtest] [--dry-run]
wand fmt FILE [--check]
wand doctor [--json]
```

`check` reads the file, splices `include`s, parses, and type-checks. It exits `0` when the script is valid and prints a source span when it is not. It does not move the pointer or open a browser.

`run` does the same checks, then executes. `log` lines go to standard error. The exit code is the script's `exit` value. A failed command exits non-zero and prints the file, the line, and the message.

`--dry-run` prints each action on standard output and does not touch the desktop, the browser, or window state. `web.fill` with `secret` prints `***` instead of the text. Files are not written.

`--backend` chooses the input device for `mouse.*` and `kb.*`. It is ignored when the script does not use those commands, and during `--dry-run`.

| `--backend` | Choice |
| --- | --- |
| `auto` | Wayland with a writable `/dev/uinput` uses uinput. X11 with XTEST uses XTEST. X11 without XTEST uses uinput when that device is writable. |
| `uinput` | Require a writable `/dev/uinput`. |
| `xtest` | Require an X11 session with XTEST. Refused on Wayland, because XTEST there only reaches XWayland clients. |

`fmt` rewrites the file in place: two-space indents, spaces around `=` and operators, and default options omitted. `wand fmt FILE --check` exits `1` and writes nothing when the file would change. A script that does not parse is left untouched.

`win.*` picks a backend from the session. KDE on Wayland uses a KWin script. Any other X11 session uses EWMH. Wayland sessions that are not KDE have no window backend in this version, and those commands fail.

## The language

One command per line. `#` starts a comment that runs to the end of the line. Blank lines are allowed. Blocks are closed with `end`. The formatter indents the body by two spaces.

```
# comment
$name = "Ada"
if $name != ""
  log "hi $name"
end
```

### Values

| Form | Type | Example |
| --- | --- | --- |
| `"text"` | string | `"hi $name"` |
| integer | int | `3`, `-1` |
| `true` / `false` | bool | `$ok = true` |
| `[...]` | list | `[1, "a"]` |
| `{...}` | map | `{title: "Ada", n: 1}` |
| `$name` | the variable's type | `$name` |
| `$env.NAME` | string, read when the line runs | `$env.USER` |
| `now()` | string, UTC `YYYY-MM-DDTHH:MM:SSZ` | `now()` |

Assignment is `$name =` expression. Names are ASCII identifiers. `$env` alone is an error. Use `$env.NAME`. A missing variable is `unknown variable $name`. A missing environment variable names that variable and the source line.

Inside a string, `$name` and `$env.NAME` are interpolated. `$(expr)` interpolates an expression. Escapes are `\\`, `\"`, `\$`, `\n`, and `\t`. Any other `\x` is an unknown escape.

Map keys are identifiers or quoted strings. A window value is a map with `title`, `class`, and `handle` as strings and `pid` as an int. `$w.title` reads a field. Field access on anything that is not a map fails. Other field names are accepted and checked as an unknown type.

Lists and maps may have a trailing comma.

### Operators

Precedence, tightest first:

1. `*` `/` `%`
2. `+` `-`
3. `==` `!=` `<` `>` `<=` `>=`
4. `not`
5. `and`
6. `or`

`*` `/` `%` `+` `-` associate to the left. A comparison is not chained. Parentheses group. `and` and `or` only accept bools and skip the side they do not need. Arithmetic and `<` `>` `<=` `>=` only accept integers. `==` and `!=` accept two values of the same type. Overflow and division by zero fail with `integer arithmetic failed`.

### Durations

A duration is an integer plus `ms`, `s`, or `m`. Examples: `500ms`, `2s`, `1m`. There is no space between the number and the unit.

### Control

```
if CONDITION
  # then
else
  # optional
end

repeat COUNT as $i
  # $i is 0, 1, ... COUNT-1
end

repeat while CONDITION
end

break
assert CONDITION "message"
include "other.wand"
exit 1
```

`if` requires a bool. `else` is optional. `end` closes `if` and `repeat`. `else` inside `repeat` is an error. An unclosed block is an error.

`repeat COUNT` requires an integer. `as $i` is optional. The index is an integer. `repeat while` requires a bool. `break` is valid only inside a repeat. `assert` stops the script when the condition is false. The message is optional.

`include "path"` is a plain string with no interpolation. The path is relative to the file that contains the `include`. The included text is spliced in before the check and the run. A missing file reports `cannot read`. A cycle reports `include cycle`.

`exit` stops the script immediately. Later lines do not run. The code defaults to `0`. It is an integer literal or an integer variable.

A name assigned in both branches with the same type is available after `end`. The same name with two different types in the two branches is an error. A negative `repeat` count fails at runtime.

## Commands

Defaults are omitted by `wand fmt`. A flag is a bare word. An option is `name=value`. An unknown command, option, or flag is an error.

These names parse and then fail, because they are not implemented: `web.move`, `web.type`, `web.press`, `web.screenshot`, `web.eval`, `mouse.drag`, `mouse.scroll`. The `human` flag is rejected on every command.

### sleep

```
sleep DURATION
```

Pause. Example: `sleep 500ms`.

### log

```
log TEXT
```

Print the text to standard error. Numbers and bools are printed as text.

### exit

```
exit
exit CODE
```

Stop the script. `exit` and `exit 0` are the same success. `exit 1` fails the process with status 1.

<a id="web-open"></a>
### web.open

```
web.open
web.open headless=true
web.open profile=DIR
web.open attach=URL
web.open browser=chromium
```

Launch Chromium, or connect to one that is already listening. The default is a headed browser. `headless=true` shows no window. `profile` is a user-data directory. `attach` is a DevTools URL such as `ws://127.0.0.1:9222/devtools/browser/...`. `attach` cannot be combined with `profile` or `headless`. `browser` accepts only `chromium`. Firefox is not supported. A second `web.open` in the same run fails because a browser is already open.

The browser is chosen from `PATH` as listed under [Dependencies](#dependencies).

<a id="web-close"></a>
### web.close

```
web.close
```

Close the browser opened by `web.open`.

<a id="web-goto"></a>
### web.goto

```
web.goto URL
web.goto URL wait=load
web.goto URL wait=idle
```

Open a URL in the current page. `wait=load` is the default and returns after navigation. `wait=idle` also waits for an idle callback, with a 1.5 second cap.

<a id="web-click"></a>
### web.click

```
web.click SELECTOR
web.click SELECTOR button=left count=1 timeout=10s
```

Click an element. `SELECTOR` is a CSS selector. `button` is `left`, `right`, or `middle`. `count` is 1 to 255. The command waits until the element is visible, scrolls it into view, then clicks. The default timeout is 10 seconds.

<a id="web-fill"></a>
### web.fill

```
web.fill SELECTOR TEXT
web.fill SELECTOR TEXT secret timeout=10s
```

Set an input's value and dispatch `input` and `change`. `secret` hides the text in `--dry-run` output. The value is still sent to the page on a real run.

<a id="web-wait-for"></a>
### web.wait_for

```
web.wait_for SELECTOR
web.wait_for SELECTOR state=visible timeout=10s
```

Wait until the element matches `state`. `visible` means it has a box and is not `display: none` or `visibility: hidden`. `hidden` means missing or not shown. `attached` means it is in the document. The default timeout is 10 seconds. The check repeats every 50 milliseconds.

<a id="web-read"></a>
### web.read

```
web.read SELECTOR into $name
web.read SELECTOR attr=NAME into $name timeout=10s
```

Read the element into a string variable. Without `attr`, the value is the element's text. With `attr`, the value is that HTML attribute. `into $name` is required.

<a id="web-select"></a>
### web.select

```
web.select SELECTOR VALUE
web.select SELECTOR VALUE by=value timeout=10s
```

Choose an `<option>` in a `<select>`. `by=value` matches the option value. `by=label` matches the option label. The default is `value`.

<a id="mouse-move"></a>
### mouse.move

```
mouse.move X Y
mouse.move X Y rel dur=300ms
```

Move the pointer. `X` and `Y` are integers, or integer variables. Without `rel`, they are screen coordinates. With `rel`, they are a delta from the current position. The default duration is 300 milliseconds. The pointer moves immediately, then the command waits for that duration. It does not travel through the points in between. With uinput, absolute coordinates are clamped to the screen.

<a id="mouse-click"></a>
### mouse.click

```
mouse.click
mouse.click X Y
mouse.click button=left
```

Click. With no coordinates, the click is at the current pointer position. With coordinates, the pointer moves there first. One coordinate without the other is an error. `button` is `left`, `right`, or `middle`. The default is one left click.

<a id="mouse-double-click"></a>
### mouse.double_click

```
mouse.double_click
mouse.double_click X Y
```

Two left clicks. Same coordinate rules as `mouse.click`.

<a id="mouse-right-click"></a>
### mouse.right_click

```
mouse.right_click
mouse.right_click X Y
```

One right click. Same coordinate rules as `mouse.click`.

<a id="kb-type"></a>
### kb.type

```
kb.type TEXT
kb.type TEXT delay=12ms
```

Type text through the keyboard, using the current layout. Shift is held for characters that need it. The default delay between characters is 12 milliseconds. A character the layout cannot produce fails the script.

<a id="kb-key"></a>
### kb.key

```
kb.key NAME
```

Press one key. Names are case-insensitive.

`enter` (`return`), `tab`, `escape` (`esc`), `backspace`, `space`, `up`, `down`, `left`, `right`, `ctrl` (`control`), `shift`, `alt`, `super` (`meta`, `win`), `f1` through `f12`, `a` through `z`, and `0` through `9`.

<a id="kb-hotkey"></a>
### kb.hotkey

```
kb.hotkey COMBO
```

Press a chord. Keys are separated by `+`, and at least two are required. Example: `kb.hotkey ctrl+shift+t`. The modifiers are released after the chord.

<a id="save-text"></a>
### save.text

```
save.text PATH TEXT
save.text PATH TEXT append
```

Write text to a file. Parent directories are created. Without `append`, the file is replaced. With `append`, the text is added to the end. The path and the text are expressions.

<a id="save-csv"></a>
### save.csv

```
save.csv PATH ROW
save.csv PATH ROW header=HEADER append
```

Write one CSV row. `ROW` is a list. `header` is a list and is written once: always, when `append` is absent; only when the file is missing or empty, when `append` is present. Fields that contain a comma, a quote, or a newline are quoted. Quotes inside a field are doubled.

<a id="save-json"></a>
### save.json

```
save.json PATH VALUE
save.json PATH VALUE append
```

Write one JSON value and a newline. `VALUE` may be any wand value. Without `append`, the file is replaced. With `append`, another JSON line is added. This is a sequence of JSON values, not one JSON array.

<a id="win-find"></a>
### win.find

```
win.find TITLE into $name
win.find TITLE class=CLASS pid=PID into $name
```

Find the first window whose title contains `TITLE`. `class`, when set, must match exactly. `pid`, when set, must match that process. The result is stored in `$name` as a window map. No match fails the script.

<a id="win-activate"></a>
### win.activate

```
win.activate TARGET
win.activate TARGET timeout=2s
```

Raise a window and wait until it is active. `TARGET` is a title string or a window map from `win.find`, `win.wait`, `win.active`, or `win.list`. A string matches a title that contains it. A window map uses its `handle`. The default timeout is 2 seconds.

<a id="win-wait"></a>
### win.wait

```
win.wait TITLE
win.wait TITLE class=CLASS timeout=10s into $name
```

Wait until a window matches. `into` is optional. When it is present, the window map is stored. The default timeout is 10 seconds.

<a id="win-active"></a>
### win.active

```
win.active into $name
```

Store the currently active window.

<a id="win-list"></a>
### win.list

```
win.list
win.list into $name
```

List windows. With `into`, `$name` is a list of window maps. Without `into`, the list is only visible in `--dry-run` output.

On `--dry-run`, window commands do not query the desktop. They use a placeholder titled `<dry-run>`.

## A short script

Save this as `hello.wand`. It does not open a browser or a window.

```
$name = "Ada"
if $name != ""
  log "hi $name"
end
save.text "hello.txt" "hi $name"
```

```sh
wand check hello.wand
wand run hello.wand
```

`hello.txt` is created in the current directory.

## License

Wand is free software under [GPL-3.0-or-later](../LICENSE).
