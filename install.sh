#!/bin/sh
# Ask before each sudo dependency install, then compile wand.
# Usage: sh install.sh [--yes] [--dry-run] [--extras]
set -eu

YES=0
DRY=0
EXTRAS=0
ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)

for arg in "$@"; do
  case "$arg" in
    --yes) YES=1 ;;
    --dry-run) DRY=1 ;;
    --extras) EXTRAS=1 ;;
    *)
      echo "usage: sh install.sh [--yes] [--dry-run] [--extras]" >&2
      exit 2
      ;;
  esac
done

OS_RELEASE=${WAND_OS_RELEASE:-/etc/os-release}
SUDO=${WAND_SUDO:-sudo}
CARGO=${WAND_CARGO:-cargo}
UDEVADM=${WAND_UDEVADM:-udevadm}

if [ ! -f "$OS_RELEASE" ]; then
  echo "cannot read $OS_RELEASE" >&2
  exit 1
fi

# shellcheck disable=SC1090
. "$OS_RELEASE"

blob=$(printf ' %s %s ' "${ID:-}" "${ID_LIKE:-}" | tr '[:upper:]' '[:lower:]')
FAMILY=""
case "$blob" in
  *arch*|*cachyos*|*manjaro*) FAMILY=arch ;;
esac
case "$blob" in
  *debian*|*ubuntu*|*linuxmint*) FAMILY=debian ;;
esac
case "$blob" in
  *fedora*|*rhel*|*centos*|*rocky*|*almalinux*) FAMILY=fedora ;;
esac
case "$blob" in
  *suse*|*opensuse*) FAMILY=suse ;;
esac

if [ -z "$FAMILY" ]; then
  echo "unsupported distro: ${ID:-unknown}" >&2
  exit 1
fi

required_for() {
  case "$1" in
    arch) printf '%s\n' base-devel pkgconf libxkbcommon ;;
    debian) printf '%s\n' build-essential pkg-config libxkbcommon-dev ;;
    fedora) printf '%s\n' gcc pkgconf-pkg-config libxkbcommon-devel ;;
    suse) printf '%s\n' gcc pkgconf-pkg-config libxkbcommon-devel ;;
  esac
}

install_cmd() {
  pkg=$1
  case "$FAMILY" in
    arch) printf '%s\n' "$SUDO pacman -S --needed --noconfirm $pkg" ;;
    debian) printf '%s\n' "$SUDO apt-get install -y $pkg" ;;
    fedora) printf '%s\n' "$SUDO dnf install -y $pkg" ;;
    suse) printf '%s\n' "$SUDO zypper --non-interactive install $pkg" ;;
  esac
}

confirm() {
  prompt=$1
  if [ "$DRY" = 1 ]; then
    return 0
  fi
  if [ "$YES" = 1 ]; then
    return 0
  fi
  printf '%s [y/N] ' "$prompt"
  read -r ans || return 1
  [ "$ans" = y ] || [ "$ans" = Y ]
}

echo "distro: ${ID:-unknown} ($FAMILY)"

if [ "${WAND_CARGO_PRESENT:-1}" = 0 ] || ! command -v "$CARGO" >/dev/null 2>&1; then
  echo "cargo is missing"
  if confirm "Install Rust 1.99 with rustup?"; then
    if [ "$DRY" = 1 ]; then
      echo "+ rustup default 1.99.0"
    else
      echo "+ rustup default 1.99.0"
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --default-toolchain 1.99.0 --profile minimal
    fi
  else
    echo "not compiling: cargo is missing" >&2
    exit 1
  fi
fi

required=$(required_for "$FAMILY")
for pkg in $required; do
  cmd=$(install_cmd "$pkg")
  if confirm "Install required package $pkg?"; then
    if [ "$DRY" = 1 ]; then
      echo "+ $cmd"
    else
      echo "+ $cmd"
      # shellcheck disable=SC2086
      $cmd
    fi
  else
    echo "skipped required package: $pkg" >&2
    echo "not compiling" >&2
    exit 1
  fi
done

if [ "$EXTRAS" = 1 ]; then
  for pkg in chromium wl-clipboard xclip; do
    cmd=$(install_cmd "$pkg")
    if confirm "Install optional package $pkg?"; then
      if [ "$DRY" = 1 ]; then
        echo "+ $cmd"
      else
        echo "+ $cmd"
        # shellcheck disable=SC2086
        $cmd
      fi
    else
      echo "skipped optional package: $pkg"
    fi
  done
  if confirm "Grant this user access to /dev/uinput?"; then
    rule='KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess"'
    if [ "$DRY" = 1 ]; then
      echo "+ $SUDO tee /etc/udev/rules.d/70-wand-uinput.rules"
      echo "+ $SUDO $UDEVADM control --reload"
      echo "+ $SUDO $UDEVADM trigger /dev/uinput"
    else
      printf '%s\n' "$rule" | $SUDO tee /etc/udev/rules.d/70-wand-uinput.rules >/dev/null
      $SUDO $UDEVADM control --reload
      $SUDO $UDEVADM trigger /dev/uinput
    fi
  else
    echo "skipped uinput rule"
  fi
fi

echo "wand: $CARGO build --release --locked"
if [ "$DRY" = 1 ]; then
  exit 0
fi
cd "$ROOT"
"$CARGO" build --release --locked
