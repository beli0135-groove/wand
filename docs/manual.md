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
  - [install.sh](#installsh)
- [Removing wand](#removing-wand)
- [Dependencies](#dependencies)
  - [To run a package](#to-run-a-package)
  - [To compile](#to-compile)
- [Compiling](#compiling)
- [Packages and release infrastructure](#packages-and-release-infrastructure)
- [Submitting packages](#submitting-packages)
- [General usage](#general-usage)
- [The language](#the-language)
  - [Values](#values)
  - [Operators](#operators)
  - [Durations](#durations)
  - [Control](#control)
- [Commands](#commands)
  - [sleep](#sleep)
  - [print](#print)
  - [printf](#printf)
  - [input](#input)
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
  - [web.type](#web-type)
  - [web.press](#web-press)
  - [web.screenshot](#web-screenshot)
  - [web.eval](#web-eval)
  - [web.move](#web-move)
  - [web.bring_to_front](#web-bring-to-front)
  - [mouse.move](#mouse-move)
  - [mouse.drag](#mouse-drag)
  - [mouse.scroll](#mouse-scroll)
  - [mouse.click](#mouse-click)
  - [mouse.double_click](#mouse-double-click)
  - [mouse.right_click](#mouse-right-click)
  - [mouse.down](#mouse-down)
  - [mouse.up](#mouse-up)
  - [@shell](#shell)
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
  - [win.close](#win-close)
  - [win.minimize](#win-minimize)
  - [win.guard](#win-guard)
- [A short script](#a-short-script)
- [License](#license)

## Installation

The deb, rpm, and Arch packages for the latest stable release are at <https://github.com/beli0135-groove/wand/releases/latest>. The rolling prerelease is at <https://github.com/beli0135-groove/wand/releases/tag/continuous>. Download the file for the distribution, then install it. The package name is `wand`. It puts the binary at `/usr/bin/wand` and ships the GPL-3.0-or-later text.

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

<a id="installsh"></a>
### install.sh

From a clone, `sh install.sh` asks before every `sudo` dependency install and finishes with `cargo build --release --locked`.

```sh
sh install.sh
sh install.sh --dry-run
sh install.sh --yes
sh install.sh --extras
```

`--dry-run` prints the plan and changes nothing. `--yes` accepts every prompt. `--extras` asks separately for Chromium, `wl-clipboard`, `xclip`, and a uinput udev rule. Declining one extra does not cancel the others. Declining a required package stops before the compile and names that package. The uinput rule, only after a yes, writes `KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess"` to `/etc/udev/rules.d/70-wand-uinput.rules` and reloads udev. It does not add the user to the `input` group. An unknown distro or an unknown flag exits without installing anything. When `cargo` is missing, rustup is its own question. Declining it skips the compile.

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

The git repository does not contain the `.deb`, `.rpm`, or Arch package. A pull request into `main` runs `.github/workflows/ci.yml`. The job is named `check`. It runs `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`. Draft pull requests are skipped. The `main` ruleset requires a pull request and blocks force-pushes. It does not require reviews.

A push to `main` runs `.github/workflows/release.yml`. The workflow builds the four artifacts below and replaces them, plus `SHA256SUMS`, on the `continuous` prerelease. The release notes record the commit. `continuous` is not the latest release. Package file names still use the version in `Cargo.toml`. If `v` plus that version is not already a GitHub Release, the same push creates that version release, tags the commit, attaches the packages, and marks the release latest. A later push that still has the same version leaves that version release unchanged. A pushed tag that matches `v*` runs the same build and attaches those files to that version's GitHub Release.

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

`packaging/aur/PKGBUILD` is a separate source package. Its `build()` runs `cargo build --release --locked`. `libxkbcommon` is required and Chromium is optional. GitHub Releases keep uploading the binary package from `packaging/arch/PKGBUILD`, which archives the binary `build-release.sh` staged beside that file.

The workspace crates are:

| Crate | Role |
| --- | --- |
| `wand-syntax` | Parser, includes, formatter |
| `wand-ir` | Type check and owned operations |
| `wand-runtime` | Interpreter |
| `wand-desktop` | Session probe, uinput, XTEST, optional portal and wlroots input, key names |
| `wand-browser` | Chromium over the DevTools protocol |
| `wand-window` | KWin on KDE Wayland, GNOME Window Calls, Sway, Hyprland, EWMH on X11 |
| `wand-cli` | The `wand` binary |

## Submitting packages

This repository does not upload packages and does not create maintainer accounts.

- AUR: the maintainer builds `packaging/aur/PKGBUILD` with `makepkg` and pushes the PKGBUILD to the AUR.
- Debian: upload the source package to mentors.debian.net.
- Fedora: open a package review in Bugzilla.
- openSUSE: build and publish through the Open Build Service.

Those uploads are not done by this repository.

## General usage

```sh
wand check FILE
wand run FILE [ARG ...]
wand emit FILE [-o PATH]
wand fmt FILE [--check]
wand doctor [--json]
```

`check` reads the file, splices `include`s, parses, and type-checks. It exits `0` when the script is valid and prints a source span when it is not. It does not move the pointer or open a browser.

`run` does the same checks, then executes. Arguments after the file are `$param[0]`, `$param[1]`, and so on, up to 255. One more argument fails with `too many parameters` before the script runs. Flags are written before the file, as in `wand run --dry-run --backend uinput file.wand 10 20`. `log` lines go to standard error. The exit code is the script's `exit` value. A failed command exits non-zero and prints the file, the line, and the message.

`--dry-run` prints each action on standard output and does not touch the desktop, the browser, or window state. `web.fill` with `secret` prints `***` instead of the text. Files are not written.

`--backend` chooses the input device for `mouse.*` and `kb.*`. It is ignored when the script does not use those commands, and during `--dry-run`.

| `--backend` | Choice |
| --- | --- |
| `auto` | Wayland with a writable `/dev/uinput` uses uinput. X11 with XTEST uses XTEST. X11 without XTEST uses uinput when that device is writable. |
| `uinput` | Require a writable `/dev/uinput`. |
| `xtest` | Require an X11 session with XTEST. Refused on Wayland, because XTEST there only reaches XWayland clients. |
| `portal` | Use an xdg-desktop-portal RemoteDesktop session. EIS is preferred when the session offers it. A session with neither a pointer nor a keyboard is an error. `cargo test` does not open a session, so it does not raise the consent dialog. A live check runs only with `WAND_PORTAL=1`. |
| `wlroots` | Bind `zwlr_virtual_pointer_v1` and `zwp_virtual_keyboard_v1` when the registry has them. A registry without those globals is an error. A live check runs only with `WAND_WLROOTS=1`. |

`auto` stays on uinput for a KDE Wayland session with a writable `/dev/uinput`. It does not switch to wlroots, including when those globals are absent. `wand doctor` reports whether the portal and the wlroots globals are present. A missing portal or missing wlroots globals is not an install failure.

`wand emit FILE` type-checks the script and writes one Python file. `-o PATH` sets the output. The default path replaces the script extension with `.py`. Playwright covers `web.*`. Desktop and window helpers are emitted only when the script uses them. A `secret` fill reads the environment. `human` moves become a short stepped path. Window helpers follow the same desktop choice as `win.*`: `kdotool`, `gdbus`, `swaymsg`, `hyprctl`, or `wmctrl`. `cargo test` does not install or run Playwright.

`fmt` rewrites the file in place: two-space indents, spaces around `=` and operators, and default options omitted. `wand fmt FILE --check` exits `1` and writes nothing when the file would change. A script that does not parse is left untouched.

`win.*` picks a backend from the session. KDE on Wayland uses a KWin script. Any other X11 session uses EWMH. Wayland sessions that are not KDE have no window backend in this version, and those commands fail.

## The language

One command per line. `#` starts a comment that runs to the end of the line. Blank lines are allowed. Blocks are closed with `end`. The formatter indents the body by two spaces.

```
# comment
$name = "Ada"
if $name != ""
  print "hi {{$name}}"
end
```

### Values

There are no written types. A value is a number, text, a bool, `null`, a list, or a map.

| Form | Type | Example |
| --- | --- | --- |
| `"text"` or `'text'` | string | `"hi {{$name}}"`, `'emil'` |
| integer | int | `3`, `-1` |
| `true` / `false` | bool | `$ok = true` |
| `null` | null | `return null` |
| `[...]` | list | `[1, "a"]` |
| `{...}` | map | `{title: "Ada", n: 1}` |
| `$name` | the variable's type | `$name` |
| `$env.NAME` | string, read when the line runs | `$env.USER` |
| `$param[N]` | text, or an integer when the text is numeric | `$param[0]` |
| `now()` | string, UTC `YYYY-MM-DDTHH:MM:SSZ` | `now()` |

`$param[N]` reads an argument passed after the script file. `N` is a literal integer from 0 through 254. `$param[255]`, a negative index, and `$param[$i]` are errors. `$PARAM[0]` is the same as `$param[0]`. `$param` without brackets is an ordinary variable and does not hold the arguments. A missing argument fails at runtime with `parameter N is not set`. Text that is an optional `-` and then digits, and nothing else, is an integer, so `10` can be a `repeat` count. `" 10"` and `10a` stay text. Anything else used as a number fails with `non-integer value used where a number is required`.

Assignment is `$name =` expression. Names are ASCII identifiers. Keywords, commands, function names, and variable names are case-insensitive. `Greet` and `greet` are the same function. `$Name` and `$name` are the same variable. Text inside strings, file paths, and the name after `$env.` stay case-sensitive, because the environment on this machine is case-sensitive. `$env` alone is an error. Use `$env.NAME`. A missing variable is `unknown variable $name`. A missing environment variable names that variable and the source line.

A string may open with `"` or `'`. The same character closes it. The other quote is ordinary text, so `'emil'`, `"emil"`, `"'emil'"`, and `'"emil"'` are all strings. `"'emil"` is not valid, because the opening `"` is never closed. Both quote styles interpolate `{{ }}` the same way. A `$` inside quotes is ordinary text, so `"cost is $5"` stays `cost is $5`.

`{{$name}}` inserts that variable. `{{$env.NAME}}` inserts that environment variable. `{{expr}}` inserts an expression. `\{{` writes a literal `{{`. Escapes are `\\`, `\'` or `\"` for the active quote, `\n`, and `\t`. A missing closer or a missing `}}` is a parse error.

Map keys are identifiers or quoted strings. A window value is a map with `title`, `class`, and `handle` as strings and `pid` as an int. `$w.title` reads a field. Field access on anything that is not a map fails. Other field names are accepted and checked as an unknown type.

Lists and maps may have a trailing comma.

`$name[INDEX]` reads one element of a list. `INDEX` is an integer expression, so `$items[0]`, `$items[$i]`, `$items[1 + 2]`, and `$grid[1][0]` all work. The element has no fixed type. `$wins[0].title` reads a field of that element. A negative index or an index past the last element is `list index is out of range`. Indexing anything other than a list is `index needs a list`. A non-integer index is `list index needs an integer`, or `non-integer value used where a number is required` when the value is only known at runtime. `$param[N]` is still a script argument. A variable named `$param` cannot be indexed.

### Operators

Precedence, tightest first:

1. `*` `/` `%`
2. `+` `-`
3. `==` `!=` `<` `>` `<=` `>=`
4. `not`
5. `and`
6. `or`

`*` `/` `%` `+` `-` associate to the left. A comparison is not chained. Parentheses group. `and` and `or` only accept bools and skip the side they do not need. `*` `/` `%` `-` and `<` `>` `<=` `>=` only accept integers. `==` and `!=` accept two values of the same type. Overflow and division by zero fail with `integer arithmetic failed`.

`+` adds when every side is numeric, and concatenates otherwise. `1 + 2` is `3`. `"15" + 1` and `1 + "15"` are `16`. `"15" + "2"` is `17`. A numeric string is an optional `-` and then digits, with nothing else. `"a15" + 1` is `"a151"`. `"emil" + "beli"` is `"emilbeli"`. A number joined to a non-numeric string is text: `1 + "a15"` is `"1a15"`. `" 15"` is not numeric, because of the space, so it concatenates. `null`, `true`, and `false` cannot be used with `+`.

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

`if` requires a bool. `else` is optional. `end` closes `if`, `repeat`, and `fn`. `else` inside `repeat` is an error. An unclosed block is an error. A function is a top-level block.

`repeat COUNT` requires an integer. `as $i` is optional. The index is an integer. `repeat while` requires a bool. `break` is valid only inside a repeat. `assert` stops the script when the condition is false. The message is optional.

`include "path"` is a plain string with no interpolation. The path is relative to the file that contains the `include`. The included text is spliced in before the check and the run. A missing file reports `cannot read`. A cycle reports `include cycle`. `include` still pastes the whole file.

`import "path"` uses the same path rules and loads only functions. A top-level command, assignment, `if`, or `repeat` in the imported file is an error, so importing a file cannot click, type, or exit on its own. A missing file reports `cannot read`. A cycle reports `import cycle`. The same function name defined twice is an error, including names that differ only by case. Nested imports are followed.

```
greet("Ada", "Dr")

import "lib.wand"

fn greet($name, $title)
  print "hi {{$title}} {{$name}}"
  return $name
end
```

Order does not matter for functions. The whole file, including every `import`, is collected before any call is checked or run. A call may appear above its `fn`, two functions may call each other, and `import` does not have to sit above the call.

```
fn greet($name, $title)
  print "hi {{$title}} {{$name}}"
  return $name
end

greet("Ada", "Dr")
$out = greet("Ada", "Dr")
```

Parameters sit in parentheses. Zero parameters is `fn name()`. More than one is a comma-separated list. A missing `)` or a trailing comma is a parse error. Arguments are expressions. Too few required arguments, or too many arguments, is an error. A call is a statement or the right-hand side of `$x =`.

`&$name` is passed by reference. The function writes the caller's variable. A literal cannot be passed to `&$name`. `?$name` may be omitted. The value is then `null`. `?&$name` is an optional reference; omitting it binds nothing. A parameter may have a default literal: `fn foo($a = 1, $b, $c = true)`. The default is a number, string, bool, or `null`. Arguments fill from the left. There are no named arguments and no way to skip a parameter. A default is used only when the caller stops before that parameter, so `foo(5, "x")` sets `$a` to `5`, `$b` to `"x"`, and `$c` to `true`. `foo(5)` fails because `$b` is required. `?$name` is the form whose default is `null`.

`null` is a value. `return null` is allowed. A missing `return` is an empty string, not `null`. `return` outside a function is an error. `break` still applies to `repeat`, not to the function.

Names assigned inside the function are local. A normal parameter is local. An `&$name` parameter is the caller's variable. Outer variables can be read. They are written only through a reference parameter or a file `local`. A function name cannot be a built-in command or `now`. `true`, `false`, and `null` are not function names. Recursion is allowed. A call nested more than 64 deep reports `recursion depth exceeded`.

```
local $prefix = "hi"
local $count

fn greet($name)
  print "{{$prefix}} {{$name}}"
end
```

`local` declares a variable for this file only. Every `local` must appear before the first `fn`. It may follow `import` or a command. A `local` after a function is an error. `local $count` with no value is `null`. Functions in the file can read and write these variables. `import` does not copy them into the caller. A function that uses one still sees its own file's variable when the caller runs it.

Running a file that contains only `fn` definitions defines those functions and then exits. The bodies do not run, because nothing calls them. A command written outside `fn` still runs if that file is the one you start. `import` rejects that command.

`exit` stops the script immediately. Later lines do not run. The code defaults to `0`. It is an integer literal or an integer variable.

A name assigned in both branches with the same type is available after `end`. The same name with two different types in the two branches is an error. A negative `repeat` count fails at runtime.

## Commands

Defaults are omitted by `wand fmt`. A flag is a bare word. An option is `name=value`. An unknown command, option, or flag is an error.

### sleep

```
sleep DURATION
```

Pause. Example: `sleep 500ms`.

### print

```
print TEXT
```

Write the text to standard output. Numbers, bools, and `null` are printed as text.

### printf

```
printf FORMAT ARG ...
```

Write to standard output. `%s` inserts the next argument as text. `%%` is a literal percent. Too few arguments, too many arguments, or a `%` that is not `%s` or `%%` is an error. `printf` is a command, not a function: no parentheses.

```
printf "hi %s" $name
```

### input

```
input PROMPT into $name
```

Print `PROMPT` with no extra newline, then read one line. `into` is required. The line uses the same integer-or-text rule as `$param[N]`. An empty line is an empty string. End of input is `end of input`. `--dry-run` still reads the line, because a later `repeat` can depend on it.

```
input "How many times to loop:" into $loops
repeat $loops
  print $loops
end
```

### log

```
log TEXT
log TEXT file=PATH
```

Append one line to a file. The default file is `wand.log` in the current directory. `file=PATH` chooses another file. The line is `YYYY-MM-DDTHH:MM:SSZ`, a space, then the text. It does not also print to the terminal. A directory that cannot be created, or a file that cannot be opened, names the path.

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

<a id="web-type"></a>
### web.type

```
web.type SELECTOR TEXT
web.type SELECTOR TEXT delay=50ms
```

Focus the element and send the text one character at a time. The default delay is 50 milliseconds. `web.*` does not consult `win.guard`. The command fails when no page is open.

<a id="web-press"></a>
### web.press

```
web.press KEY
web.press KEY SELECTOR
```

Press one key or a chord, on the selector or on the focused element. An unknown key is an error. The command fails when no page is open.

<a id="web-screenshot"></a>
### web.screenshot

```
web.screenshot PATH
web.screenshot PATH SELECTOR
```

Write a PNG of the page, or of one element. The parent directory is created when it can be. A parent that cannot be created fails the command and names that directory. The command fails when no page is open.

<a id="web-eval"></a>
### web.eval

```
web.eval JAVASCRIPT
web.eval JAVASCRIPT into $name
```

Run JavaScript. With `into`, `$name` stores the string result. The command fails when no page is open.

<a id="web-move"></a>
### web.move

```
web.move SELECTOR
web.move SELECTOR human offset=0,0
```

Scroll the element into view and move the in-page pointer. `human` samples a short curve from the current point to the target. `offset` is `x,y` added to that point. A bad offset is an error. The command fails when no page is open.

<a id="web-bring-to-front"></a>
### web.bring_to_front

```
web.bring_to_front
```

Bring the automated page to the front through the DevTools protocol. The command fails when no page is open.

<a id="mouse-move"></a>
### mouse.move

```
mouse.move X Y
mouse.move X Y rel dur=300ms
```

Move the pointer. `X` and `Y` are integers, or integer variables. Without `rel`, they are screen coordinates. With `rel`, they are a delta from the current position. The default duration is 300 milliseconds. `human` emits intermediate positions along a short curve. Absolute moves can do this. A relative `human` move on Wayland stays a single relative event plus the duration pause, because the compositor does not report the pointer position. With uinput, absolute coordinates are clamped to the screen.

<a id="mouse-drag"></a>
### mouse.drag

```
mouse.drag X1 Y1 X2 Y2
mouse.drag X1 Y1 X2 Y2 dur=500ms human
```

Press the left button, move in steps from the first corner to the second, and release. The default duration is 500 milliseconds. `human` uses the same curve as `mouse.move`. One corner is an error.

<a id="mouse-scroll"></a>
### mouse.scroll

```
mouse.scroll DY
mouse.scroll DY DX
```

Scroll. Positive `DY` is down. `DX` is optional. A scroll with no amount is an error.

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

<a id="mouse-down"></a>
### mouse.down

```
mouse.down
mouse.down button=right
```

Press a button and leave it down. `button` is `left`, `right`, or `middle`. The default is `left`. The press is at the current pointer position. A later `mouse.move` keeps the button down. Pressing a button that is already down is `left button is already down`, with that button's name. `mouse.click` and `mouse.drag` fail while the button they use is down.

```
mouse.down
sleep 2s
mouse.down button=right
mouse.move 400 300
sleep 4s
mouse.up
sleep 1s
mouse.up button=right
```

From second 2 both buttons are down. At second 6 the left button is released. `sleep` is the hold time.

<a id="mouse-up"></a>
### mouse.up

```
mouse.up
mouse.up button=right
```

Release a button. `button` is `left`, `right`, or `middle`. The default is `left`. Releasing a button that is not down is `left button is not down`, with that button's name. When the script ends, exits, or fails, any button still down is released.

<a id="shell"></a>
### @shell

```
$name = "Mixed Case"
@shell
echo Hello
printf '%s\n' MixedCase
printf '%s\n' {{$name}}
@endshell
```

Run the lines between `@shell` and `@endshell` as one script in the login shell from `$SHELL`. `@SHELL` is the same keyword. The lines keep their case, blank lines, and `#` lines. `$name` is shell syntax. `{{$name}}`, `{{$env.NAME}}`, and `{{expr}}` insert a Wand value as one quoted shell word. A space, a quote, or a `;` in the value stays inside that word. Fish quoting is used when `$SHELL` ends with `fish`. Any other shell gets POSIX single quotes. `\{{` writes a literal `{{`. A missing variable or a missing `}}` fails before the shell runs. `--dry-run` still checks those markers. `cd`, variables, and pipes carry to the next line. A non-zero exit stops the script with `shell exited with status N`. A missing `$SHELL` is `cannot run shell`. `--dry-run` does not start the shell. An unclosed `@shell`, an `@endshell` with no open block, and a nested `@shell` are errors.

`wand fmt` indents the body one level deeper than `@shell`, the same way it indents `if` and `repeat`.

<a id="kb-type"></a>
### kb.type

```
kb.type TEXT
kb.type TEXT delay=12ms
```

Type text through the keyboard, using the current layout. Shift is held for characters that need it. The default delay between characters is 12 milliseconds. ASCII characters stay on the key path. A character the layout cannot produce is pasted: `wl-copy` then `ctrl+v` on Wayland, `xclip` then `ctrl+v` on X11. The previous clipboard text is saved and restored. A missing clipboard tool fails that character and names the tool. A failed restore names that failure.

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

<a id="win-close"></a>
### win.close

```
win.close TARGET
```

Close a window. `TARGET` is a title or a window map from `win.find`.

<a id="win-minimize"></a>
### win.minimize

```
win.minimize TARGET
```

Minimize a window. Sway moves it to the scratchpad. Hyprland moves it to the special workspace `minimized`.

<a id="win-guard"></a>
### win.guard

```
win.guard TARGET
win.guard TARGET mode=refocus timeout=30s
win.guard off
```

Remember a window and check it before `mouse.*` and `kb.*`. `web.*` is not checked. `mode=refocus` activates the target again. `mode=fail` stops the script. `mode=pause` polls until the target is focused or the timeout fires. The default mode is `refocus` and the default timeout is 30 seconds. `win.guard off` clears the check. An unknown mode is an error.

KDE Wayland uses KWin. GNOME Wayland uses the Window Calls extension over the session bus (`List`, `Activate`, `Close`, `Minimize`). `org.gnome.Shell.Eval` is not used. A missing extension is an error that names the extension. Sway reads `swaymsg -t get_tree` and focuses by `con_id`. Hyprland reads `hyprctl clients -j` and `hyprctl activewindow -j`, and focuses by address. Other X11 sessions use EWMH.

On `--dry-run`, window commands do not query the desktop. They use a placeholder titled `<dry-run>`.

## A short script

Save this as `hello.wand`. It does not open a browser or a window.

```
$name = "Ada"
if $name != ""
  print "hi {{$name}}"
end
save.text "hello.txt" "hi {{$name}}"
```

```sh
wand check hello.wand
wand run hello.wand
```

`hello.txt` is created in the current directory.

## License

Wand is free software under [GPL-3.0-or-later](../LICENSE).
