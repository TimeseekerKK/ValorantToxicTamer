#ifndef PreviewVersion
  #error PreviewVersion is required
#endif
#define Title "ValorantToxicTamer Rust Preview"
#define Program "vtt-preview.exe"

[Setup]
#ifdef IsolatedTest
AppId={{9F8E42B9-71FF-473F-B92B-F8851AEAA32D}
CreateUninstallRegKey=no
UsePreviousAppDir=no
#else
AppId={{2EDFDE8E-55CE-4822-8EB2-164188271CFB}
#endif
AppName={#Title}
AppVersion={#PreviewVersion}
AppPublisher=TimeseekerKK
DefaultDirName={localappdata}\Programs\{#Title}
DisableDirPage=no
AppendDefaultDirName=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
CloseApplications=no
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=ValorantToxicTamer-rust-preview-Setup
SetupIconFile=..\valorant_toxic_tamer\assets\app.ico
UninstallDisplayIcon={app}\{#Program}
WizardStyle=modern
Compression=lzma2/fast
SolidCompression=yes

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Files]
Source: "..\dist\rust-preview\{#Program}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\rust-preview.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "ChineseSimplified.LICENSE"; DestDir: "{app}"; DestName: "InnoSetupChineseSimplified.txt"; Flags: ignoreversion

#ifndef IsolatedTest
[Tasks]
Name: "desktopicon"; Description: "创建 Rust 预览版桌面快捷方式"; Flags: unchecked

[Icons]
Name: "{userprograms}\{#Title}"; Filename: "{app}\{#Program}"
Name: "{userdesktop}\{#Title}"; Filename: "{app}\{#Program}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Program}"; Parameters: "--show"; Description: "启动 Rust 预览版"; Flags: nowait postinstall skipifsilent
#endif

[Code]
function GetFileAttributesW(lpFileName: String): LongWord;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function HasLink(Value: String): Boolean;
var Attr: LongWord; Parent: String;
begin
  Result := True;
  Value := RemoveBackslashUnlessRoot(Value);
  while Length(Value) > 3 do begin
    Attr := GetFileAttributesW(Value);
    if (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0) then Exit;
    Parent := ExtractFileDir(Value);
    if Parent = Value then Exit;
    Value := Parent;
  end;
  Result := False;
end;

function CheckLocation: String;
var Dir: String;
begin
  Result := '';
  Dir := ExpandConstant('{app}\');
  if HasLink(Dir + 'rust-data') or HasLink(Dir + '{#Program}') then
    Result := '请选择不含目录链接的实际文件夹。'
  else if FileExists(Dir + 'ValorantToxicTamer.exe') then
    Result := '请选择独立目录，避免覆盖原版程序。'
  else if FileExists(Dir + 'rust-data\application.lock') then
    Result := '请先从托盘退出 Rust 预览版再继续。';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := CheckLocation;
end;

function InitializeUninstall: Boolean;
var Reason: String;
begin
  Reason := CheckLocation;
  Result := Reason = '';
  if not Result then SuppressibleMsgBox(Reason, mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var Command, Key, Name: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  { Keep the user's library, settings and backups. Revoke saved MCP access. }
  if not HasLink(ExpandConstant('{app}\rust-data\mcp.dpapi')) then
    DeleteFile(ExpandConstant('{app}\rust-data\mcp.dpapi'));
#ifndef IsolatedTest
  Key := 'Software\Microsoft\Windows\CurrentVersion\Run';
  Name := 'ValorantToxicTamer.RustPreview';
  if RegQueryStringValue(HKCU, Key, Name, Command) and
     (CompareText(Command, '"' + ExpandConstant('{app}\{#Program}') + '"') = 0) then
    RegDeleteValue(HKCU, Key, Name);
#endif
end;
