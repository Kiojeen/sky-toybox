; The installer for Windows. For one user and without administrator rights; package.ps1 gives it
; the version and the folder with the files.
[Setup]
AppId={{7B0C8F0E-6B0B-4B53-9E0F-5C1C4D1E7A52}
AppName=Sky Toybox
AppVersion={#Version}
AppPublisher=Kiojeen
AppPublisherURL=https://github.com/Kiojeen/sky-toybox
DefaultDirName={autopf}\Sky Toybox
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile={#Files}\LICENSE.txt
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\sky-toybox.exe
OutputBaseFilename=sky-toybox-{#Version}-windows-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"; Flags: unchecked

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Sky Toybox"; Filename: "{app}\sky-toybox.exe"
Name: "{autodesktop}\Sky Toybox"; Filename: "{app}\sky-toybox.exe"; Tasks: desktop

[Registry]
Root: HKA; Subkey: "Software\Classes\.skytoy"; ValueType: string; ValueData: "SkyToybox.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\SkyToybox.Project"; ValueType: string; ValueData: "Sky Toybox project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\SkyToybox.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\sky-toybox.exe,0"
Root: HKA; Subkey: "Software\Classes\SkyToybox.Project\shell\open\command"; ValueType: string; ValueData: """{app}\sky-toybox.exe"" ""%1"""

[Run]
Filename: "{app}\sky-toybox.exe"; Description: "Start Sky Toybox"; Flags: nowait postinstall skipifsilent
