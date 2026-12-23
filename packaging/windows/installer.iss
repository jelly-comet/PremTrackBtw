; The Windows setup, made with Inno Setup from what bundle.sh collected:
;   iscc /DAppVersion=0.1.0 packaging\windows\installer.iss
; It installs for the current user, so it needs no administrator.

#ifndef AppVersion
  #error Pass the version: /DAppVersion=0.1.0
#endif

[Setup]
; Never change it: updates and the uninstaller find the app by it.
AppId={{35C7685C-FE85-4C4A-AF24-B884106472D8}
AppName=PremTrackBtw
AppVersion={#AppVersion}
AppPublisher=jelly-comet
AppPublisherURL=https://github.com/jelly-comet/PremTrackBtw
DefaultDirName={autopf}\PremTrackBtw
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\..\crates\gnome\data\icons\app.ico
UninstallDisplayIcon={app}\bin\prem-track-gui.exe
OutputDir=..\..\dist
OutputBaseFilename=PremTrackBtw-{#AppVersion}-windows-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[InstallDelete]
; What an older version bundled and this one may not.
Type: filesandordirs; Name: "{app}\bin"
Type: filesandordirs; Name: "{app}\lib"
Type: filesandordirs; Name: "{app}\share"

[Files]
Source: "..\..\dist\windows\PremTrackBtw\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\PremTrackBtw"; Filename: "{app}\bin\prem-track-gui.exe"
Name: "{autodesktop}\PremTrackBtw"; Filename: "{app}\bin\prem-track-gui.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\bin\prem-track-gui.exe"; Description: "{cm:LaunchProgram,PremTrackBtw}"; Flags: nowait postinstall skipifsilent
