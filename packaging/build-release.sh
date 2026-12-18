#!/bin/sh
# Build one release package into dist/.
# Usage: packaging/build-release.sh deb|rpm-fedora|rpm-suse|arch
set -eu

usage() {
  echo "usage: packaging/build-release.sh deb|rpm-fedora|rpm-suse|arch" >&2
  exit 2
}

if [ "$#" -ne 1 ]; then
  usage
fi

kind=$1
root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$root"
mkdir -p dist

version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)
pkgver=$(sed -n 's/^pkgver=//p' packaging/arch/PKGBUILD)
if [ -z "$version" ] || [ "$pkgver" != "$version" ]; then
  echo "packaging/arch/PKGBUILD pkgver (${pkgver:-missing}) does not match Cargo.toml version (${version:-missing})" >&2
  exit 1
fi

cargo build --release --locked -p wand-cli

case "$kind" in
  deb)
    cargo install cargo-deb --version 3.8.0 --locked
    cargo deb -p wand-cli --no-build --output "dist/wand_${version}-1_amd64.deb"
    ;;
  rpm-fedora)
    cargo install cargo-generate-rpm --version 0.21.1 --locked
    cargo generate-rpm -p crates/wand-cli --variant fedora -o "dist/wand-${version}-1.fc.x86_64.rpm"
    ;;
  rpm-suse)
    cargo install cargo-generate-rpm --version 0.21.1 --locked
    cargo generate-rpm -p crates/wand-cli --variant suse -o "dist/wand-${version}-1.suse.x86_64.rpm"
    ;;
  arch)
    stage=$(mktemp -d "${root}/dist/.arch-stage.XXXXXX")
    cleanup() {
      rm -rf "$stage"
    }
    trap cleanup EXIT
    cp packaging/arch/PKGBUILD "$stage/PKGBUILD"
    cp target/release/wand "$stage/wand"
    cp LICENSE "$stage/LICENSE"
    # makepkg refuses to run as root, which is the user in the Arch CI image.
    if [ "$(id -u)" -eq 0 ]; then
      if ! id builder >/dev/null 2>&1; then
        useradd --create-home --shell /bin/sh builder
      fi
      chown -R builder "$stage"
      su builder -s /bin/sh -c "cd '$stage' && makepkg --noconfirm --nodeps --nosign"
    else
      (cd "$stage" && makepkg --noconfirm --nodeps --nosign)
    fi
    cp "$stage"/wand-*.pkg.tar.zst dist/
    ;;
  *)
    usage
    ;;
esac
