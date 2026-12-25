# RPM spec for Wand on EPEL 10: binary repackage of the released Fedora RPM.
#
# EPEL 10 ships Rust 1.97.1, older than the 1.99 Wand needs, so this package
# does not compile. It unpacks the Fedora RPM published on GitHub Releases and
# installs its files unchanged. That binary requires GLIBC_2.39, which EPEL 10
# provides (glibc 2.39). EPEL 9 (glibc 2.34) is not supported.
#
# packaging/rpm/build-srpm.sh wand-epel10.spec downloads Source0 and checks
# its sha256 against the value below.

%global debug_package %{nil}
%global release_rpm_sha256 293d83991e126bd12d0d716c30a4765bb2ffe80b345318a2c5a4365288f04d76

Name:           wand
Version:        1.2.1
Release:        1%{?dist}
Summary:        Scripting language for Linux desktop and browser automation

License:        GPL-3.0-or-later
URL:            https://github.com/beli0135-groove/wand
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}-1.fc.x86_64.rpm

ExclusiveArch:  x86_64

BuildRequires:  cpio
BuildRequires:  coreutils

# No explicit Requires for libxkbcommon: RPM adds the soname dependency
# libxkbcommon.so.0()(64bit) automatically from the ELF binary.
Recommends:     chromium

# The payload is already built and stripped; do not rewrite it.
%global __os_install_post %{nil}

%description
Wand is a scripting language for Linux desktop and browser automation. A script
can branch, repeat, write files, drive Chromium, and move the pointer and the
keyboard. The wand binary checks, runs, and formats scripts, and reports the
session with "wand doctor".

This EPEL 10 package repackages the Fedora RPM from the Wand %{version} GitHub
release.

Chromium is recommended, not required; it is only needed for web.* commands.
Desktop input on Wayland needs a writable /dev/uinput.

%prep
echo "%{release_rpm_sha256}  %{SOURCE0}" | sha256sum -c -

%build
# Nothing to build: the released binary is reused.

%install
mkdir -p %{buildroot}
cd %{buildroot}
rpm2cpio %{SOURCE0} | cpio -idmu --quiet

%files
%license %{_datadir}/licenses/%{name}/LICENSE
%{_bindir}/wand

%changelog
* Fri Dec 25 2026 Emil Beli <beli0135@gmail.com> - 1.2.1-1
- Wand 1.2.1, repackaged from the released Fedora RPM for EPEL 10

* Tue Dec 22 2026 Emil Beli <beli0135@gmail.com> - 1.2.0-1
- Wand 1.2.0, repackaged from the released Fedora RPM for EPEL 10

* Tue Dec 22 2026 Emil Beli <beli0135@gmail.com> - 1.1.0-1
- Wand 1.1.0, repackaged from the released Fedora RPM for EPEL 10
