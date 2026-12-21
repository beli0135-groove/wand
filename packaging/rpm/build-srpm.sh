#!/bin/sh
# Build the vendored crate tarball and the source RPM for Wand.
#
# Usage:
#   packaging/rpm/build-srpm.sh [SPEC]
#
#   SPEC  wand.spec (default, source build) or wand-epel10.spec (binary
#         repackage of the released Fedora RPM, no vendoring).
#
# Output (never inside the repository):
#   /tmp/wand-rpm-build/rpmbuild/SOURCES/   source and vendor tarballs
#   /tmp/wand-rpm-build/rpmbuild/SRPMS/     the .src.rpm
# Override the output root with WAND_RPM_BUILD=/some/dir.
#
# For wand.spec the script:
#   1. exports the v<version> tag with git archive (same content as the
#      GitHub tag tarball) as wand-<version>.tar.gz,
#   2. runs "cargo vendor --locked" on that export and packs vendor/ plus
#      .cargo/config.toml as wand-<version>-vendor.tar.xz,
#   3. runs rpmbuild -bs.
# Steps 1 and 3 need git, tar, xz and rpmbuild. Step 2 needs cargo with the
# crates in its cache, or network access to crates.io.
set -eu

spec_name=${1:-wand.spec}
case "$spec_name" in
  */*) spec=$(CDPATH= cd -- "$(dirname -- "$spec_name")" && pwd)/$(basename -- "$spec_name") ;;
  *)   spec=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)/$spec_name ;;
esac
[ -f "$spec" ] || { echo "spec not found: $spec" >&2; exit 2; }

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
out=${WAND_RPM_BUILD:-/tmp/wand-rpm-build}
top="$out/rpmbuild"
version=$(sed -n 's/^Version:[[:space:]]*\([^[:space:]]*\)/\1/p' "$spec" | head -n 1)
[ -n "$version" ] || { echo "cannot read Version from $spec" >&2; exit 2; }

mkdir -p "$top/BUILD" "$top/BUILDROOT" "$top/RPMS" "$top/SOURCES" "$top/SRPMS" "$top/SPECS"
sources="$top/SOURCES"

need() {
  command -v "$1" >/dev/null 2>&1 || { echo "missing tool: $1" >&2; exit 2; }
}
need rpmbuild
need tar

case "$(basename -- "$spec")" in
  wand.spec)
    need git
    need cargo
    need xz
    tag="v$version"
    git -C "$root" rev-parse -q --verify "refs/tags/$tag^{commit}" >/dev/null \
      || { echo "tag $tag not found in $root" >&2; exit 2; }

    src="$sources/wand-$version.tar.gz"
    git -C "$root" archive --format=tar.gz --prefix="wand-$version/" "$tag" > "$src"

    work=$(mktemp -d "$out/vendor.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    tar -xzf "$src" -C "$work"
    cd "$work/wand-$version"
    mkdir -p .cargo
    cargo vendor --locked vendor > .cargo/config.toml
    # Fixed owner, time and order so the tarball is reproducible.
    tar --sort=name --owner=0 --group=0 --numeric-owner \
        --mtime="@$(git -C "$root" log -1 --format=%ct "$tag")" \
        -cJf "$sources/wand-$version-vendor.tar.xz" vendor .cargo
    cd "$root"
    ;;
  wand-epel10.spec)
    need curl
    need sha256sum
    asset="wand-$version-1.fc.x86_64.rpm"
    rpm_path="$sources/$asset"
    curl -fsSL -o "$rpm_path" \
      "https://github.com/beli0135-groove/wand/releases/download/v$version/$asset"
    expected=$(sed -n 's/^%global release_rpm_sha256[[:space:]]*\([0-9a-f]*\).*/\1/p' "$spec" | head -n 1)
    actual=$(sha256sum "$rpm_path" | cut -d ' ' -f 1)
    if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
      echo "sha256 mismatch for $asset: expected ${expected:-none}, got $actual" >&2
      exit 1
    fi
    ;;
  *)
    echo "unknown spec: $spec (expected wand.spec or wand-epel10.spec)" >&2
    exit 2
    ;;
esac

rpmbuild -bs \
  --define "_topdir $top" \
  --define "_sourcedir $sources" \
  --define "_srcrpmdir $top/SRPMS" \
  --define "_specdir $top/SPECS" \
  "$spec"

echo
echo "Sources:"
(cd "$sources" && sha256sum -- * | sed 's/^/  /')
echo "SRPM:"
ls -l "$top"/SRPMS/*.src.rpm | sed 's/^/  /'
