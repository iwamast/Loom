; The installer. installer.py gives Version and Source.
; The user's data is in %APPDATA%\Loom and %LOCALAPPDATA%\Loom. Nothing here may touch it, also not when Loom is uninstalled.

[Setup]
; Never change this: an update finds the installed Loom by it.
AppId={{5E1C2E0B-7B0C-4F0E-9C39-6B1D1E6A4C57}
AppName=Loom
AppVersion={#Version}
AppVerName=Loom {#Version}
AppPublisher=iwamast
VersionInfoVersion={#Version}
OutputBaseFilename=Loom-{#Version}-setup
; For this user only, so nobody is asked for the password of an administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Loom
DisableProgramGroupPage=yes
DisableDirPage=auto
SetupIconFile=..\..\crates\app\assets\loom.ico
UninstallDisplayIcon={app}\loom.exe
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; A Loom that runs, also one that waits beside the clock, is ended the way Windows does when it shuts down: it saves first.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[Messages]
ja.ApplicationsFound=Loom が動いています。更新するには、Loom を閉じる必要があります。コピーや移動などの処理中なら、終わるのを待ってから続けてください。「自動的に閉じる」を選ぶと、設定とタブを保存してから閉じます。

[Tasks]
Name: "desktop"; Description: "デスクトップにショートカットを作る"; Flags: unchecked

[Files]
; The programs belong together, whatever their versions say.
Source: "{#Source}\loom.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\loom-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\loom-thumbnailer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\loom-viewer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\THIRD_PARTY_LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\RUST_LIBRARY_LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Loom"; Filename: "{app}\loom.exe"
Name: "{autodesktop}\Loom"; Filename: "{app}\loom.exe"; Tasks: desktop

[Run]
Filename: "{app}\loom.exe"; Description: "Loom を起動する"; Flags: nowait postinstall skipifsilent

[Code]
{ A program that runs cannot be opened for writing. }
function Runs(Name: String): Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if FileExists(Name) then
    try
      F := TFileStream.Create(Name, fmOpenReadWrite or fmShareDenyNone);
      F.Free;
    except
      Result := True;
    end;
end;

{ Uninstalling does not close programs by itself. }
function InitializeUninstall(): Boolean;
begin
  Result := True;
  while Result and (Runs(ExpandConstant('{app}\loom.exe')) or Runs(ExpandConstant('{app}\loom-helper.exe')) or Runs(ExpandConstant('{app}\loom-viewer.exe'))) do
    Result := SuppressibleMsgBox('Loom が動いています。時計の横のアイコンを右クリックして「Loom を終了」を選んでから、「再試行」を押してください。', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;
