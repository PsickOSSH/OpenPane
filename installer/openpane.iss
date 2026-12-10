; Installateur d'OpenPane, fabriqué avec Inno Setup (https://jrsoftware.org/isinfo.php).
; Utiliser build.ps1, qui compile le programme puis cet installateur.

#ifndef Version
  #define Version "0.1.0"
#endif

[Setup]
AppId={{6C1F4B0E-8D0B-4E57-9B7A-2F5A3C9E41D7}
AppName=OpenPane
AppVersion={#Version}
AppPublisher=OpenPane contributors
; Installation pour le compte courant : aucune autorisation administrateur demandée.
PrivilegesRequired=lowest
DefaultDirName={autopf}\OpenPane
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\openpane.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=output
OutputBaseFilename=OpenPane-Setup-{#Version}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\openpane.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\OpenPane"; Filename: "{app}\openpane.exe"
Name: "{autodesktop}\OpenPane"; Filename: "{app}\openpane.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\openpane.exe"; Description: "{cm:LaunchProgram,OpenPane}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Rend à Windows le clic droit et l'ouverture des dossiers avant de retirer le programme.
Filename: "{app}\openpane.exe"; Parameters: "--unregister"; Flags: runhidden waituntilterminated; RunOnceId: "unregister"
