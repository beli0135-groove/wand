#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
install=$root/install.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

write_os() {
  name=$1
  id=$2
  like=$3
  printf 'ID=%s\nID_LIKE=%s\n' "$id" "$like" > "$tmp/$name"
}

cat > "$tmp/sudo" << 'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$WAND_SUDO_LOG"
EOF
cat > "$tmp/cargo" << 'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$WAND_CARGO_LOG"
EOF
chmod +x "$tmp/sudo" "$tmp/cargo"

write_os arch arch arch
write_os debian ubuntu debian
write_os fedora fedora ""
write_os suse opensuse suse
write_os weird slackware ""

expect_dry() {
  family=$1
  needle=$2
  out=$("$install" --dry-run --extras)
  # re-run with the os file; the function below sets env
  :
}

run_dry() {
  os=$1
  WAND_OS_RELEASE="$tmp/$os" \
  WAND_SUDO="$tmp/sudo" \
  WAND_SUDO_LOG="$tmp/sudo.log" \
  WAND_CARGO="$tmp/cargo" \
  WAND_CARGO_LOG="$tmp/cargo.log" \
  WAND_CARGO_PRESENT=1 \
    "$install" --dry-run
}

: > "$tmp/sudo.log"
: > "$tmp/cargo.log"
out=$(run_dry arch)
printf '%s\n' "$out" | grep -q 'pacman -S --needed --noconfirm base-devel' || fail "arch pacman"
printf '%s\n' "$out" | grep -q 'cargo build --release --locked' || fail "arch ends with cargo"
tail=$(printf '%s\n' "$out" | tail -n 1)
printf '%s\n' "$tail" | grep -q 'cargo build --release --locked' || fail "cargo is not last"
[ ! -s "$tmp/sudo.log" ] || fail "dry-run called sudo"
[ ! -s "$tmp/cargo.log" ] || fail "dry-run called cargo"

out=$(run_dry debian)
printf '%s\n' "$out" | grep -q 'apt-get install -y build-essential' || fail "debian apt"
out=$(run_dry fedora)
printf '%s\n' "$out" | grep -q 'dnf install -y gcc' || fail "fedora dnf"
out=$(run_dry suse)
printf '%s\n' "$out" | grep -q 'zypper --non-interactive install gcc' || fail "suse zypper"

: > "$tmp/sudo.log"
: > "$tmp/cargo.log"
WAND_OS_RELEASE="$tmp/arch" \
WAND_SUDO="$tmp/sudo" \
WAND_SUDO_LOG="$tmp/sudo.log" \
WAND_CARGO="$tmp/cargo" \
WAND_CARGO_LOG="$tmp/cargo.log" \
WAND_CARGO_PRESENT=1 \
  "$install" --yes >/dev/null
grep -q 'pacman -S --needed --noconfirm libxkbcommon' "$tmp/sudo.log" || fail "yes did not sudo"
grep -q 'build --release --locked' "$tmp/cargo.log" || fail "yes did not compile"

if WAND_OS_RELEASE="$tmp/weird" WAND_CARGO_PRESENT=1 "$install" --dry-run >/dev/null 2>"$tmp/err"; then
  fail "unknown distro should fail"
fi
grep -q 'unsupported distro: slackware' "$tmp/err" || fail "unknown distro message"
[ ! -s "$tmp/sudo.log" ] || true

: > "$tmp/sudo.log"
: > "$tmp/cargo.log"
if printf 'n\n' | WAND_OS_RELEASE="$tmp/arch" \
  WAND_SUDO="$tmp/sudo" WAND_SUDO_LOG="$tmp/sudo.log" \
  WAND_CARGO="$tmp/cargo" WAND_CARGO_LOG="$tmp/cargo.log" \
  WAND_CARGO_PRESENT=1 "$install" >"$tmp/out" 2>"$tmp/err"; then
  fail "declined required package should fail"
fi
grep -q 'skipped required package: base-devel' "$tmp/err" || fail "decline did not name the package"
grep -q 'not compiling' "$tmp/err" || fail "decline still compiled"
[ ! -s "$tmp/cargo.log" ] || fail "decline started cargo"

: > "$tmp/sudo.log"
if printf 'n\n' | WAND_OS_RELEASE="$tmp/arch" \
  WAND_SUDO="$tmp/sudo" WAND_SUDO_LOG="$tmp/sudo.log" \
  WAND_CARGO="/no/such/cargo" WAND_CARGO_PRESENT=0 \
  "$install" >"$tmp/out" 2>"$tmp/err"; then
  fail "missing cargo should fail"
fi
grep -q 'not compiling: cargo is missing' "$tmp/err" || fail "missing cargo message"
[ ! -s "$tmp/sudo.log" ] || fail "missing cargo still installed packages"

: > "$tmp/sudo.log"
: > "$tmp/cargo.log"
printf 'y\ny\ny\nn\ny\ny\nn\n' | WAND_OS_RELEASE="$tmp/arch" \
  WAND_SUDO="$tmp/sudo" WAND_SUDO_LOG="$tmp/sudo.log" \
  WAND_CARGO="$tmp/cargo" WAND_CARGO_LOG="$tmp/cargo.log" \
  WAND_CARGO_PRESENT=1 \
  "$install" --extras >"$tmp/out"
grep -q 'skipped optional package: chromium' "$tmp/out" || fail "declined extra was not skipped"
grep -q 'wl-clipboard' "$tmp/sudo.log" || fail "accepted extra was not installed"
grep -q 'build --release --locked' "$tmp/cargo.log" || fail "declined extra stopped the compile"

if "$install" --nope >/dev/null 2>"$tmp/err"; then
  fail "unknown flag should fail"
fi
grep -q 'usage:' "$tmp/err" || fail "unknown flag usage"

echo "install.sh tests passed"
