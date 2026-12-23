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
Recommends:     mesa-vulkan-drivers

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
/usr/share/applications/io.github.PremTrackBtw.desktop
/usr/share/icons/hicolor/scalable/apps/io.github.PremTrackBtw.svg
/usr/share/icons/hicolor/symbolic/apps/io.github.PremTrackBtw-symbolic.svg
%license /usr/share/licenses/prem-track-btw/LICENSE
/usr/share/metainfo/io.github.PremTrackBtw.metainfo.xml
