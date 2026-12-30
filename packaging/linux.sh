#!/usr/bin/env bash
# A .deb, an .rpm and a plain archive: packaging/linux.sh 0.6.0
set -euo pipefail
version=$1
cd "$(dirname "$0")/.."
root=$PWD/target/pack/root
rm -rf target/pack && mkdir -p "$root" dist
install -Dm755 target/release/casak "$root/usr/bin/casak"
install -Dm644 packaging/casak.desktop "$root/usr/share/applications/casak.desktop"
install -Dm644 packaging/casak.png "$root/usr/share/icons/hicolor/512x512/apps/casak.png"
install -Dm644 -t "$root/usr/share/licenses/casak" LICENSE-MIT LICENSE-APACHE

about="Craft Anything news on Telegram or Discord, answered from the chat"

# The window libraries are opened while running, so the packages have to name them.
mkdir -p target/pack/deb/DEBIAN
cp -R "$root/usr" target/pack/deb/
cat > target/pack/deb/DEBIAN/control <<CONTROL
Package: casak
Version: $version
Architecture: amd64
Maintainer: gnolnos <gnolnos@users.noreply.github.com>
Homepage: https://github.com/gnolnos/casak
Section: utils
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1, libssl3t64 | libssl3, libegl1, libgl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, fonts-noto-core | fonts-dejavu-core, xdg-utils
Description: $about
CONTROL
dpkg-deb --root-owner-group --build target/pack/deb "dist/casak-$version-linux-x86_64.deb"

cat > target/pack/casak.spec <<SPEC
Name: casak
Version: $version
Release: 1
Summary: $about
License: MIT OR Apache-2.0
URL: https://github.com/gnolnos/casak
Requires: libglvnd-egl, libglvnd-glx, libxkbcommon, libxkbcommon-x11, libwayland-client, libwayland-egl, libX11, libX11-xcb, libXcursor, libXi, dejavu-sans-fonts, xdg-utils
%global debug_package %{nil}
%description
$about.
%install
mkdir -p %{buildroot}
cp -R $root/. %{buildroot}
%files
/usr/bin/casak
/usr/share/applications/casak.desktop
/usr/share/icons/hicolor/512x512/apps/casak.png
/usr/share/licenses/casak
SPEC
rpmbuild -bb --target x86_64 --define "_topdir $PWD/target/pack/rpm" target/pack/casak.spec
cp target/pack/rpm/RPMS/x86_64/*.rpm "dist/casak-$version-linux-x86_64.rpm"

name=casak-$version-linux-x86_64
mkdir "target/pack/$name"
cp target/release/casak packaging/casak.desktop packaging/casak.png LICENSE-MIT LICENSE-APACHE README.md "target/pack/$name/"
tar -C target/pack -czf "dist/$name.tar.gz" "$name"
