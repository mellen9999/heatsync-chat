#!/bin/sh
# .deb and .rpm packages of one release: its own signed linux binaries inside nfpm packages (packaging/nfpm.yaml),
# so a package holds the exact bytes the release ships and nothing is rebuilt.
#   sh packaging/pkg.sh vX.Y.Z [OUT]          download the release's linux files into OUT (default ./pkg-vX.Y.Z), check
#                                             them against its SHA256SUMS and signatures, build the packages beside them
#   sh packaging/pkg.sh vX.Y.Z OUT --from     the same, from files already in OUT (release.sh's) with the SHA256SUMS
#                                             that sits there
# either way the package lines are added to OUT/SHA256SUMS (a line for a file it already lists is replaced), so the
# file can go straight back onto the release. nothing is published
#   heatsync-chat-x86_64.deb  heatsync-chat-aarch64.deb  heatsync-chat-x86_64.rpm  heatsync-chat-aarch64.rpm
# the names carry no version and name the machine as the release's other files do (uname -m), so github's
# /releases/latest/download/<name> is always the newest package. no alpine package: the build is glibc
set -eu
cd "$(git rev-parse --show-toplevel)"
repo=mellen9999/heatsync-chat
# nfpm is pinned: its version and the sha256 of the linux x86_64 tarball it comes in
nfpm_ver=2.49.2
nfpm_sum=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15

fail() {
  echo "$1" >&2
  exit 1
}

[ "$#" -ge 1 ] && [ "$#" -le 3 ] || fail "usage: sh packaging/pkg.sh vX.Y.Z [OUT [--from]]"
tag=$1
ver=${tag#v}
case "$tag" in v[0-9]*) ;; *) fail "that isn't a release tag: $tag" ;; esac
case "$ver" in *[!0-9.]* | *..* | *.) fail "that isn't a release tag: $tag" ;; esac
out=${2:-pkg-$tag}
from=
if [ "${3:-}" = --from ]; then
  from=1
elif [ -n "${3:-}" ]; then
  fail "usage: sh packaging/pkg.sh vX.Y.Z [OUT [--from]]"
fi
mkdir -p "$out"
out=$(cd "$out" && pwd)

# the pinned nfpm, from the cache or downloaded and checked. NFPM=/path overrides it (not for releases)
nfpm=${NFPM:-}
if [ -z "$nfpm" ]; then
  [ "$(uname -m)-$(uname -s)" = x86_64-Linux ] || fail "packages are built on x86_64 linux (or set NFPM)"
  cache=${XDG_CACHE_HOME:-$HOME/.cache}/heatsync-pkg/nfpm-$nfpm_ver
  nfpm=$cache/nfpm
  if [ ! -x "$nfpm" ]; then
    mkdir -p "$cache"
    tgz=$cache/nfpm.tar.gz
    curl -fsSL "https://github.com/goreleaser/nfpm/releases/download/v$nfpm_ver/nfpm_${nfpm_ver}_Linux_x86_64.tar.gz" -o "$tgz" \
      || fail "can't download nfpm $nfpm_ver"
    [ "$(sha256sum "$tgz" | cut -d' ' -f1)" = "$nfpm_sum" ] || { rm -f "$tgz"; fail "nfpm's download isn't the pinned one: not using it"; }
    tar -xzf "$tgz" -C "$cache" nfpm
    rm -f "$tgz"
  fi
fi

# the files that aren't the binary (desktop entry, icons, license) come from the tag when it is here, else from this
# checkout (release.sh runs before the tag exists: the tag will be this commit)
ref=HEAD
git rev-parse -q --verify "$tag^{commit}" >/dev/null && ref=$tag
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
src=$tmp/src
mkdir -p "$src"
git archive "$ref" LICENSE THIRD-PARTY-NOTICES.txt packaging/heatsync-chat.desktop assets/icon-48.png assets/icon-96.png assets/icon-128.png \
  assets/icon-256.png assets/icon-512.png | tar -x -C "$src"

base="https://github.com/$repo/releases/download/$tag"
if [ -z "$from" ]; then
  curl -fsSL "$base/SHA256SUMS" -o "$out/SHA256SUMS" || fail "can't fetch $tag's SHA256SUMS: is $tag out?"
fi
[ -s "$out/SHA256SUMS" ] || fail "no SHA256SUMS in $out"

# the public halves of the keys the app trusts (src/net/update.rs KEYS), as der files in $tmp: key$n.der
n=0
git show "$ref:src/net/update.rs" | sed -n '/^const KEYS/,/^];/p' | grep -o '0x[0-9a-f][0-9a-f]' | cut -c3- | tr -d '\n' | fold -w64 > "$tmp/keys"
[ -s "$tmp/keys" ] || fail "found no keys in src/net/update.rs"
while read -r hex; do
  n=$((n + 1))
  # an ed25519 public key is this fixed der prefix and the 32 key bytes
  : > "$tmp/key$n.der"
  for b in $(printf '302a300506032b6570032100%s' "$hex" | sed 's/../& /g'); do
    # shellcheck disable=SC2059 # the format is an octal escape, which is how a plain sh writes one byte
    printf "\\$(printf '%o' "0x$b")" >> "$tmp/key$n.der"
  done
done < "$tmp/keys"

# a release file, checked against SHA256SUMS and its .sig2 before anything is built from it. the .sig2 covers the
# header, version, file name and the file's sha256 (release.sh sign2), so this is the app's own check
need() {
  want=$(awk -v f="$1" '$2 == f { print $1 }' "$out/SHA256SUMS")
  [ -n "$want" ] || fail "$tag has no $1"
  if [ -z "$from" ]; then
    curl -fsSL "$base/$1" -o "$out/$1" || fail "can't download $1"
    curl -fsSL "$base/$1.sig2" -o "$out/$1.sig2" || fail "can't download $1.sig2"
  fi
  got=$(sha256sum "$out/$1" | cut -d' ' -f1)
  [ "$got" = "$want" ] || fail "$1 doesn't match $tag's SHA256SUMS: not building"
  printf 'heatsync-chat update v2\n%s\n%s\n%s\n' "$ver" "$1" "$got" > "$tmp/msg"
  k=1
  while [ "$k" -le "$n" ]; do
    openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$tmp/key$k.der" -in "$tmp/msg" -sigfile "$out/$1.sig2" >/dev/null 2>&1 && return 0
    k=$((k + 1))
  done
  fail "$1's signature isn't one the app trusts: not building"
}
# the file runs and says it is this release (the machine's own arch only: the arm build can't run here)
runs() {
  [ "$(uname -m)" = "$2" ] || return 0
  chmod +x "$out/$1"
  [ "$("$out/$1" --version)" = "heatsync-chat $ver" ] || fail "$1 doesn't say it is heatsync-chat $ver"
}

# $1 format, $2 nfpm arch (amd64, arm64), $3 release file, $4 package file name
build() {
  glibc=$(readelf --version-info "$out/$3" | grep -o 'GLIBC_[0-9][0-9.]*' | sort -uV | tail -n1 | cut -c7-)
  [ -n "$glibc" ] || fail "$3 names no glibc version"
  PKG_ARCH=$2 PKG_VERSION=$ver PKG_RELEASE=${PKG_RELEASE:-1} PKG_BIN=$out/$3 PKG_SRC=$src PKG_GLIBC=$glibc \
    "$nfpm" package -f packaging/nfpm.yaml -p "$1" -t "$out/$4" >/dev/null
  built="$built $4"
}

# the same packages from the same files are the same bytes: stamp them with the tag's commit time
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH=$(git log -1 --format=%ct "$ref")
  export SOURCE_DATE_EPOCH
fi

built=
for a in x86_64 aarch64; do
  need "heatsync-chat-$a-linux"
  runs "heatsync-chat-$a-linux" "$a"
done
build deb amd64 heatsync-chat-x86_64-linux heatsync-chat-x86_64.deb
build deb arm64 heatsync-chat-aarch64-linux heatsync-chat-aarch64.deb
build rpm amd64 heatsync-chat-x86_64-linux heatsync-chat-x86_64.rpm
build rpm arm64 heatsync-chat-aarch64-linux heatsync-chat-aarch64.rpm

# the package lines join SHA256SUMS: one per file, a rerun replaces its own
cp "$out/SHA256SUMS" "$tmp/sums"
for f in $built; do
  awk -v f="$f" '$2 != f' "$tmp/sums" > "$tmp/sums.n"
  mv "$tmp/sums.n" "$tmp/sums"
  (cd "$out" && sha256sum "$f") >> "$tmp/sums"
done
cp "$tmp/sums" "$out/SHA256SUMS"
echo "built in $out:"
for f in $built; do
  echo "  $f"
done
