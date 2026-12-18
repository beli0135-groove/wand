# Wand

## Description

Wand is a scripting language for Linux desktop and browser automation. A script can branch, repeat, write files, drive Chromium, and move the pointer and the keyboard.

## Installation

Each merge to `main` replaces the packages on the [continuous](https://github.com/beli0135-groove/wand/releases/tag/continuous) prerelease. A `v*` tag publishes the same file names on that version's release. The names below follow version 0.2.0.

- [wand_0.2.0-1_amd64.deb](https://github.com/beli0135-groove/wand/releases/download/continuous/wand_0.2.0-1_amd64.deb) for Debian, Ubuntu, and Mint
- [wand-0.2.0-1.fc.x86_64.rpm](https://github.com/beli0135-groove/wand/releases/download/continuous/wand-0.2.0-1.fc.x86_64.rpm) for Fedora and RHEL
- [wand-0.2.0-1.suse.x86_64.rpm](https://github.com/beli0135-groove/wand/releases/download/continuous/wand-0.2.0-1.suse.x86_64.rpm) for openSUSE
- [wand-0.2.0-1-x86_64.pkg.tar.zst](https://github.com/beli0135-groove/wand/releases/download/continuous/wand-0.2.0-1-x86_64.pkg.tar.zst) for Arch, CachyOS, and Manjaro

Download the file for your distribution, then install it:

```sh
# Debian, Ubuntu, Mint
sudo apt install ./wand_0.2.0-1_amd64.deb

# Fedora, RHEL
sudo dnf install ./wand-0.2.0-1.fc.x86_64.rpm

# openSUSE
sudo zypper install ./wand-0.2.0-1.suse.x86_64.rpm

# Arch, CachyOS, Manjaro
sudo pacman -U ./wand-0.2.0-1-x86_64.pkg.tar.zst
```

Desktop input still needs a writable `/dev/uinput`. `web.*` still needs Chromium.

### Build and install from source

From a clone, `sh install.sh` asks before each `sudo` dependency install and ends with `cargo build --release --locked`.

```bash
git clone https://github.com/beli0135-groove/wand.git
cd wand
sh install.sh
```

The same compile without the installer:

```bash
cargo build --release --locked
```

Copy `target/release/wand` onto `PATH`.

## Additional resources

The manual is [docs/manual.md](docs/manual.md). It covers install and removal, compiling, dependencies, the release packages, `install.sh`, `wand emit`, and every command.

## A demo script

Save this as `hello.wand`. It does not open a browser or a window. `save.text` writes `hello.txt` in the current directory.

```
$name = "Ada"
if $name != ""
  print "hi {{$name}}"
end
save.text "hello.txt" "hi {{$name}}"
printf "saved %s" "hello.txt"
log "started"
```

`print` and `printf` write to the terminal. `log` appends a UTC timestamp and the text to `wand.log`. `file=PATH` chooses another file.

```bash
wand check hello.wand
wand run hello.wand
wand emit hello.wand
wand fmt hello.wand
```

## Licensing

wand is free software under [GPL-3.0-or-later](LICENSE). A later version of the GPL can be used as well. The program stays under the GPL terms and cannot be closed off.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).
