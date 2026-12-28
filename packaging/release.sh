#!/bin/sh
# cut a release from a clean, landed tree: test, build, sign, pack, publish to github.
#   bump `version` in Cargo.toml first, land it, then:  sh packaging/release.sh
# the signing key (ed25519) lives at ~/.config/heatsync-chat-release/sign.pem and never in the repo;
# the app only installs updates signed by it or by the spare key kept offline (src/net/update.rs KEYS).
# every build ships two signatures:
#   <asset>.sig2  what the app checks: covers the version, the asset name and the binary's sha256
#   <asset>.sig   the binary bytes alone: only copies installed before 0.3.0 read it (x86_64 linux only; drop it
#                 once nobody runs those)
# the same binaries also ship as .deb and .rpm (packaging/pkg.sh: x86_64 + aarch64, no repository), listed in SHA256SUMS
# windows ships as one bare exe, heatsync-chat-x86_64-windows.exe, plus its .sig2: no zip, no installer
# (the landing page links the exe; the in-app updater takes the same file)
# when it's out and looks right, the arch, scoop and winget packages follow:  sh packaging/aur.sh, sh packaging/scoop.sh, sh packaging/winget.sh   (see those files)
set -eu
cd "$(git rev-parse --show-toplevel)"
key="$HOME/.config/heatsync-chat-release/sign.pem"
[ -f "$key" ] || { echo "no signing key at $key"; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "tree is dirty: commit or land first"; exit 1; }
[ "$(uname -m)" = x86_64 ] || { echo "release from an x86_64 machine (it cross-builds the rest)"; exit 1; }
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="v$v"
git ls-remote --exit-code --tags origin "$tag" >/dev/null 2>&1 && { echo "$tag is already out: bump the version"; exit 1; }
# the changelog says what this version changes: one "## <version> · <date>" section per release
grep -q "^## $v " CHANGELOG.md || { echo "CHANGELOG.md has no \"## $v · <date>\" section: write what changed, land it, then release"; exit 1; }

# main ci green and a green nightly (windows + advisories) on this very commit, or no release
sh packaging/check-gates.sh

# a key the app doesn't trust would publish a release nobody can install: check before building anything.
# the app's keys are the 32-byte arrays in src/net/update.rs, the signing key's public half is the last 32 bytes of its DER
pub=$(openssl pkey -in "$key" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
trusted=$(sed -n '/^const KEYS/,/^];/p' src/net/update.rs | grep -o '0x[0-9a-f][0-9a-f]' | cut -c3- | tr -d '\n' | fold -w64)
printf '%s\n' "$trusted" | grep -qx "$pub" || { echo "the signing key isn't one src/net/update.rs trusts: not releasing"; exit 1; }

# linked against glibc 2.31 (zig as the linker) so it runs on distros years older than the build box
# (debian 11, ubuntu 20.04 and up). needs: paru -S cargo-zigbuild zig rust-aarch64-gnu
command -v cargo-zigbuild >/dev/null || { echo "needs cargo-zigbuild: paru -S cargo-zigbuild zig"; exit 1; }
arches="x86_64 aarch64"
for arch in $arches; do
  [ -d "$(rustc --print target-libdir --target "$arch-unknown-linux-gnu")" ] || { echo "needs the $arch rust target: rustup target add $arch-unknown-linux-gnu"; exit 1; }
done

# the windows exe: x86_64-pc-windows-gnu, zig as the linker (packaging/windows.sh: cargo-zigbuild if present, else
# its own wrappers). needs: zig, and rustup target add x86_64-pc-windows-gnu
win=x86_64-pc-windows-gnu
command -v zig >/dev/null || { echo "needs zig: paru -S zig"; exit 1; }
[ -d "$(rustc --print target-libdir --target "$win")" ] || { echo "needs the windows rust target: rustup target add $win"; exit 1; }

# no release is cut from a lock that holds a crate with a known vulnerability
sh scripts/audit.sh
cargo test --release
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

# ed25519 over what src/net/update.rs signed_message builds: header, version, asset name, sha256 of the binary
sign2() { # bin asset sig
  msg="$out/msg"
  printf 'heatsync-chat update v2\n%s\n%s\n%s\n' "$v" "$2" "$(sha256sum "$1" | cut -d' ' -f1)" > "$msg"
  openssl pkeyutl -sign -rawin -inkey "$key" -in "$msg" -out "$3"
  openssl pkeyutl -verify -rawin -pubin -inkey "$out/pub.pem" -in "$msg" -sigfile "$3" >/dev/null
}
openssl pkey -in "$key" -pubout -out "$out/pub.pem"

files=""
sums=""
for arch in $arches; do
  name="heatsync-chat-$arch-linux"
  target="$arch-unknown-linux-gnu"
  # (the aarch64 one finds libfontconfig when it starts, not at link time: see Cargo.toml)
  cargo zigbuild --release --target "$target.2.31"
  built="target/$target/release/heatsync-chat"
  need=$(readelf --version-info "$built" | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1)
  echo "$arch needs $need"
  [ "$(printf '%s\nGLIBC_2.31\n' "$need" | sort -V | tail -1)" = GLIBC_2.31 ] || { echo "$arch build needs more than glibc 2.31"; exit 1; }
  cp "$built" "$out/$name"
  sign2 "$out/$name" "$name" "$out/$name.sig2"
  if [ "$arch" = x86_64 ]; then
    openssl pkeyutl -sign -rawin -inkey "$key" -in "$out/$name" -out "$out/$name.sig"
    files="$files $name.sig"
  fi
  pack="$out/pack-$arch/heatsync-chat"
  mkdir -p "$pack"
  cp "$built" packaging/install.sh packaging/heatsync-chat.desktop LICENSE THIRD-PARTY-NOTICES.txt "$pack/"
  cp assets/icon-48.png assets/icon-96.png assets/icon-128.png assets/icon-256.png assets/icon-512.png "$pack/"
  tar -C "$out/pack-$arch" -czf "$out/$name.tar.gz" heatsync-chat
  files="$files $name $name.sig2 $name.tar.gz"
  sums="$sums $name $name.tar.gz"
done
# the windows exe, after the linux ones. checked before it ships: a real PE file, with the icon and version block
# build.rs puts in (a build without a resource compiler would have neither)
name="heatsync-chat-x86_64-windows.exe"
sh packaging/windows.sh build --release
built="${CARGO_TARGET_DIR:-target}/$win/release/heatsync-chat.exe"
[ "$(head -c2 "$built")" = MZ ] || { echo "the windows build isn't an exe"; exit 1; }
LC_ALL=C grep -aqP 'F\x00i\x00l\x00e\x00D\x00e\x00s\x00c\x00r\x00i\x00p\x00t\x00i\x00o\x00n' "$built" ||
  { echo "the windows exe has no version block: build.rs found no resource compiler (zig rc or windres)"; exit 1; }
cp "$built" "$out/$name"
sign2 "$out/$name" "$name" "$out/$name.sig2"
files="$files $name $name.sig2"
sums="$sums $name"
# shellcheck disable=SC2086 # file names this script made, no spaces
(cd "$out" && sha256sum $sums > SHA256SUMS)
# the .deb and .rpm of the linux binaries just signed, their sums added to SHA256SUMS. the tag will be this commit
SOURCE_DATE_EPOCH=$(git log -1 --format=%ct HEAD) sh packaging/pkg.sh "$tag" "$out" --from
for f in "$out"/*.deb "$out"/*.rpm; do files="$files ${f##*/}"; done

upload=""
for f in $files SHA256SUMS; do upload="$upload $out/$f"; done
# shellcheck disable=SC2086
gh release create "$tag" --target "$(git rev-parse HEAD)" --title "$tag" \
  --notes "install (linux): download the .tar.gz for your machine, then
\`\`\`
tar xf heatsync-chat-x86_64-linux.tar.gz && ./heatsync-chat/install.sh
tar xf heatsync-chat-aarch64-linux.tar.gz && ./heatsync-chat/install.sh
\`\`\`
(the first line for x86_64 machines, the second for aarch64)

install (debian, ubuntu, fedora, opensuse): download the .deb or .rpm for your machine, then
\`\`\`
sudo apt install ./heatsync-chat-x86_64.deb
sudo dnf install ./heatsync-chat-x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./heatsync-chat-x86_64.rpm
\`\`\`
(aarch64 on arm. there is no repository: update by installing the newest file)

install (windows): download heatsync-chat-x86_64-windows.exe and run it. windows may say \"protected your pc\": click more info, then run anyway. the file's sha256 is in SHA256SUMS.
already installed? the ↑ button on the tab bar updates in one click (a .deb or .rpm copy: it opens this page, install the newest file)." \
  $upload
echo "released $tag"
echo "next: sh packaging/aur.sh, sh packaging/scoop.sh and sh packaging/winget.sh   (refresh the arch, scoop and winget packages for it; publishing each is a separate step)"
