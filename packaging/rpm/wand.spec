# RPM spec for Wand: source build for Fedora 43-45/Rawhide, CentOS Stream 10
# and (later) OBS openSUSE targets.
#
# Copr and OBS build without network access, so the crates come from a vendored
# tarball (Source1) produced by packaging/rpm/build-srpm.sh with
# "cargo vendor --locked". Build with that SRPM, or place both tarballs in
# the rpmbuild SOURCES directory.

Name:           wand
Version:        1.2.1
Release:        1%{?dist}
Summary:        Scripting language for Linux desktop and browser automation

License:        GPL-3.0-or-later
URL:            https://github.com/beli0135-groove/wand
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.xz

ExclusiveArch:  x86_64

# Fedora sets RUSTFLAGS with -Cstrip=none and moves symbols into a separate
# debuginfo package. Wand's own release builds are stripped and ship no
# debuginfo, so disable debuginfo and strip the binary in the install section instead.
%global debug_package %{nil}

BuildRequires:  cargo >= 1.99
BuildRequires:  rust >= 1.99
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  libxkbcommon-devel

# No explicit Requires for libxkbcommon: RPM adds the soname dependency
# libxkbcommon.so.0()(64bit) automatically from the ELF binary.
Recommends:     chromium

%description
Wand is a scripting language for Linux desktop and browser automation. A script
can branch, repeat, write files, drive Chromium, and move the pointer and the
keyboard. The wand binary checks, runs, and formats scripts, and reports the
session with "wand doctor".

Chromium is recommended, not required; it is only needed for web.* commands.
Desktop input on Wayland needs a writable /dev/uinput.

%prep
# -a1 extracts Source1 (vendor/ and .cargo/config.toml) into the source tree.
%autosetup -n %{name}-%{version} -a1

%build
cargo build --release --locked --offline -p wand-cli

%install
install -Dpm0755 target/release/wand %{buildroot}%{_bindir}/wand
strip --strip-all %{buildroot}%{_bindir}/wand
# v1.2.1 ships no man pages, shell completions, or desktop files.

%check
cargo test --locked --offline

%files
%license LICENSE
%doc README.md CHANGELOG.md
%{_bindir}/wand

%changelog
* Fri Dec 25 2026 Emil Beli <beli0135@gmail.com> - 1.2.1-1
- Wand 1.2.1

* Tue Dec 22 2026 Emil Beli <beli0135@gmail.com> - 1.2.0-1
- Wand 1.2.0

* Tue Dec 22 2026 Emil Beli <beli0135@gmail.com> - 1.1.0-1
- Wand 1.1.0
