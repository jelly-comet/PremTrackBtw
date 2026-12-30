# Packs the programs package.sh has built and staged; it passes app_version and
# stage. rpmbuild finds the libraries they need by itself.
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}
%define _binary_payload w19.zstdio

Name:           prem-track-btw
Version:        %{app_version}
Release:        1
Summary:        CS2 demo analyzer
License:        MIT
URL:            https://github.com/jelly-comet/PremTrackBtw
# Opened only as the app runs, so rpmbuild doesn't see them.
Requires:       libEGL.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libX11-xcb.so.1()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Recommends:     mesa-vulkan-drivers
Recommends:     mesa-dri-drivers
Recommends:     xdg-desktop-portal

%description
Match stats, aim, movement and utility metrics from your Counter-Strike 2
demos, with coaching notes on what to improve. Has a desktop app and the
prem-track-btw command.

%install
mkdir -p %{buildroot}/usr
cp -a %{stage}/. %{buildroot}/usr/

%files
%defattr(-,root,root,-)
/usr/bin/prem-track-btw
/usr/bin/prem-track-gui
/usr/bin/prem-track-trainer
/usr/share/applications/io.github.PremTrackBtw.desktop
/usr/share/icons/hicolor/scalable/apps/io.github.PremTrackBtw.svg
/usr/share/icons/hicolor/symbolic/apps/io.github.PremTrackBtw-symbolic.svg
%license /usr/share/licenses/prem-track-btw/LICENSE
%license /usr/share/licenses/prem-track-btw/THIRD-PARTY.txt
/usr/share/metainfo/io.github.PremTrackBtw.metainfo.xml
