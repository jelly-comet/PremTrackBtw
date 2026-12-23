#!/usr/bin/env bash
# Pack the built programs for Linux, into dist/.
#
#   package.sh [zip] [deb] [rpm] [appimage] [flatpak]     all of them by default
#
# Build them first: cargo build --release --locked -p prem-track-btw -p prem-track-gui
# The packages run on systems with the build machine's glibc, GTK and
# libadwaita or newer, so releases are built on Debian 13 (see
# .github/workflows/release.yml), the oldest system with GTK 4.18.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
here="$repo/packaging/linux"
app_id="io.github.PremTrackBtw"
name="prem-track-btw"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -1)"
bin_dir="${BIN_DIR:-$repo/target/release}"
dist="$repo/dist"
work="$repo/target/packaging"
stage="$work/stage" # what every package holds, below its prefix
# GNOME's Flatpak runtime; its glibc has to be as new as the build machine's.
gnome_runtime="${GNOME_RUNTIME:-50}"
# The program an AppImage starts with: https://github.com/AppImage/type2-runtime
appimage_runtime="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
appimage_runtime_sha256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

[ "$(uname -m)" = x86_64 ] || { echo "only x86_64 is packed" >&2; exit 1; }

make_stage() {
  local data="$repo/crates/gnome/data" icons="share/icons/hicolor"
  rm -rf "${work:?}/stage"
  for program in prem-track-btw prem-track-gui; do
    install -Dm755 "$bin_dir/$program" "$stage/bin/$program"
    strip "$stage/bin/$program"
  done
  install -Dm644 "$data/$app_id.desktop" "$stage/share/applications/$app_id.desktop"
  install -Dm644 "$data/icons/scalable/apps/$app_id.svg" "$stage/$icons/scalable/apps/$app_id.svg"
  install -Dm644 "$data/icons/symbolic/apps/$app_id-symbolic.svg" "$stage/$icons/symbolic/apps/$app_id-symbolic.svg"
  install -Dm644 "$repo/LICENSE" "$stage/share/licenses/$name/LICENSE"
  mkdir -p "$stage/share/metainfo"
  sed "s/@VERSION@/$version/; s/@DATE@/$(date -u +%F)/" "$here/$app_id.metainfo.xml" \
    > "$stage/share/metainfo/$app_id.metainfo.xml"
}

pack_zip() {
  local top="PremTrackBtw-$version-linux-x86_64"
  rm -rf "${work:?}/zip"
  rm -f "${dist:?}/${top:?}.zip"
  mkdir -p "$work/zip/$top"
  cp -a "$stage/." "$work/zip/$top/"
  install -m755 "$here/install.sh" "$work/zip/$top/install.sh"
  (cd "$work/zip" && zip -qr "$dist/$top.zip" "$top")
}

pack_deb() {
  local root="$work/deb/root" depends
  rm -rf "${work:?}/deb"
  mkdir -p "$root/usr" "$root/DEBIAN" "$work/deb/debian"
  cp -a "$stage/." "$root/usr/"
  # Where Debian keeps licences.
  mkdir -p "$root/usr/share/doc/$name"
  mv "$root/usr/share/licenses/$name/LICENSE" "$root/usr/share/doc/$name/copyright"
  rm -r "${root:?}/usr/share/licenses"
  # dpkg-shlibdeps finds the libraries' packages and the versions needed; it
  # wants to run beside a debian/control.
  printf 'Source: %s\n\nPackage: %s\nArchitecture: amd64\n' "$name" "$name" > "$work/deb/debian/control"
  depends="$(cd "$work/deb" && dpkg-shlibdeps -O -e root/usr/bin/prem-track-btw -e root/usr/bin/prem-track-gui)"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: $name
Version: $version
Architecture: amd64
Maintainer: jelly-comet <jelly-comet@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${depends#shlibs:Depends=}
Recommends: mesa-vulkan-drivers
Section: games
Priority: optional
Homepage: https://github.com/jelly-comet/PremTrackBtw
Description: CS2 demo analyzer
 Match stats, aim, movement and utility metrics from your Counter-Strike 2
 demos, with coaching notes on what to improve. Has a desktop app and the
 prem-track-btw command.
CONTROL
  dpkg-deb --build --root-owner-group -Zxz "$root" "$dist/${name}_${version}_amd64.deb"
}

pack_rpm() {
  rm -rf "${work:?}/rpm"
  rpmbuild -bb --define "_topdir $work/rpm" --define "app_version $version" --define "stage $stage" \
    "$here/$name.spec"
  cp "$work/rpm/RPMS/x86_64/"*.rpm "$dist/"
}

# Libraries an AppImage takes from the system it runs on: glibc and the C++
# runtime, and what has to fit its graphics drivers, display server and fonts.
from_host='^(ld-linux-x86-64|lib(c|m|dl|rt|pthread|resolv|gcc_s|stdc\+\+|GL|EGL|GLX|GLdispatch|OpenGL|drm|gbm|X11|X11-xcb|xcb|wayland-client|fontconfig|freetype|expat|z))\.so'

pack_appimage() {
  local app="$work/PremTrackBtw.AppDir" loaders lib runtime="$work/appimage-runtime"
  local out="$dist/PremTrackBtw-$version-x86_64.AppImage"
  rm -rf "${work:?}/PremTrackBtw.AppDir"
  rm -f "${work:?}/app.squashfs"
  mkdir -p "$app/usr/lib"
  cp -a "$stage/." "$app/usr/"
  install -m755 "$here/AppRun" "$app/AppRun"
  cp "$stage/share/applications/$app_id.desktop" "$app/"
  cp "$stage/share/icons/hicolor/scalable/apps/$app_id.svg" "$app/"
  ln -s "$app_id.svg" "$app/.DirIcon"

  # GTK draws SVG icons through this gdk-pixbuf plugin, which nothing links to.
  loaders="$(pkg-config --variable=gdk_pixbuf_moduledir gdk-pixbuf-2.0)"
  cp "$loaders"/libpixbufloader*svg.so "$app/usr/lib/"
  # By name only, so they are found next to the other libraries.
  "$(pkg-config --variable=gdk_pixbuf_query_loaders gdk-pixbuf-2.0)" "$app"/usr/lib/libpixbufloader*svg.so \
    | sed "s|\"$app/usr/lib/|\"|" > "$app/usr/lib/loaders.cache"

  ldd "$app"/usr/bin/* "$app"/usr/lib/*.so | awk '$2 == "=>" && $3 ~ /^\// { print $3 }' | sort -u |
    while read -r lib; do
      if [[ "$(basename "$lib")" =~ $from_host ]]; then continue; fi
      cp -L "$lib" "$app/usr/lib/"
      # Their licences ask to be passed on with them.
      copy_licence "$lib" "$app"
    done
  chmod 755 "$app"/usr/lib/*.so*
  for lib in "$app"/usr/lib/*.so*; do patchelf --set-rpath "\$ORIGIN" "$lib"; done
  for program in "$app"/usr/bin/*; do patchelf --set-rpath "\$ORIGIN/../lib" "$program"; done

  mkdir -p "$app/usr/share/glib-2.0/schemas" "$app/usr/share/icons"
  cp /usr/share/glib-2.0/schemas/org.gtk.gtk4.*.xml "$app/usr/share/glib-2.0/schemas/"
  glib-compile-schemas "$app/usr/share/glib-2.0/schemas"
  cp -a /usr/share/icons/Adwaita "$app/usr/share/icons/"
  copy_licence /usr/share/icons/Adwaita/index.theme "$app"

  if ! echo "$appimage_runtime_sha256  $runtime" | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 3 -o "$runtime" "$appimage_runtime"
    echo "$appimage_runtime_sha256  $runtime" | sha256sum --check
  fi
  mksquashfs "$app" "$work/app.squashfs" -root-owned -noappend -comp zstd -Xcompression-level 19 -quiet -no-progress
  cat "$runtime" "$work/app.squashfs" > "$out"
  chmod 755 "$out"
  echo "The AppImage needs at least:"
  objdump -T "$app"/usr/bin/* "$app"/usr/lib/*.so* | grep -oE '(GLIBC|GLIBCXX)_[0-9.]+' | sort -Vu |
    awk -F_ '{ last[$1] = $0 } END { for (k in last) print "  " last[k] }'
}

copy_licence() { # copy_licence <library> <AppDir>
  local package
  package="$(dpkg-query -S "$(realpath "$1")" 2>/dev/null | head -1 | cut -d: -f1)" || return 0
  if [ -f "/usr/share/doc/$package/copyright" ]; then
    install -Dm644 "/usr/share/doc/$package/copyright" "$2/usr/share/doc/$package/copyright"
  fi
}

pack_flatpak() {
  local app="$work/flatpak/app" repo_dir="$work/flatpak/repo"
  rm -rf "${work:?}/flatpak"
  # The programs are the ones built above, not built again in Flatpak's SDK. So
  # this writes what `flatpak build-init` would, which asks for the whole SDK.
  mkdir -p "$app/files" "$app/var/tmp"
  cat > "$app/metadata" <<METADATA
[Application]
name=$app_id
runtime=org.gnome.Platform/x86_64/$gnome_runtime
sdk=org.gnome.Sdk/x86_64/$gnome_runtime
METADATA
  cp -a "$stage/." "$app/files/"
  # The name, icon and description that software centres show.
  appstreamcli compose --prefix=/ --origin="$app_id" --components="$app_id" --result-root="$app/files" \
    --data-dir="$app/files/share/app-info/xmls" --icons-dir="$app/files/share/app-info/icons/flatpak" "$app/files"
  # Steam's folder and the drives other Steam libraries are on, to read demos
  # and the logged-in account. org.freedesktop.Flatpak runs commands outside the
  # sandbox: the only way to see that CS2 is running (syncing then could drop
  # you from a match) and which NVIDIA card there is.
  flatpak build-finish "$app" --command=prem-track-gui \
    --share=network --share=ipc --socket=wayland --socket=fallback-x11 --device=dri \
    --filesystem=~/.local/share/Steam:ro --filesystem=~/.steam:ro \
    --filesystem=/mnt:ro --filesystem=/media:ro --filesystem=/run/media:ro \
    --talk-name=org.freedesktop.Flatpak
  # Icon validation runs in a sandbox of its own, which containers don't allow.
  flatpak build-export --disable-sandbox "$repo_dir" "$app" stable
  flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
    "$repo_dir" "$dist/PremTrackBtw-$version-x86_64.flatpak" "$app_id" stable
}

formats=("$@")
[ $# -gt 0 ] || formats=(zip deb rpm appimage flatpak)
for format in "${formats[@]}"; do
  case "$format" in zip | deb | rpm | appimage | flatpak) ;; *) echo "unknown package: $format" >&2; exit 2 ;; esac
done
mkdir -p "$dist" "$work"
make_stage
for format in "${formats[@]}"; do
  echo "== $format"
  "pack_$format"
done
ls -lh "$dist"
