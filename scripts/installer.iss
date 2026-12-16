; 설치 파일. scripts\package.ps1이 AppVersion, Stage, Dist를 넘겨 부른다
#define AUTHOR_NAME "deathkim"
#define AUTHOR_PAGE "https://github.com/deathkim"

[Setup]
AppId={{8F3C1B7E-5D2A-4E96-9B41-6A7D0C2F5E18}
AppName=Prompt Atelier
AppVersion={#AppVersion}
AppPublisher={#AUTHOR_NAME}
AppPublisherURL={#AUTHOR_PAGE}
; 작품과 설정(data\)을 실행 파일 옆에 저장하므로 사용자 폴더에 관리자 권한 없이 설치한다
PrivilegesRequired=lowest
; 끄지 않으면 설치 끝에 실행한 앱(과 앱이 켠 ComfyUI)이 이 보호를 물려받아 사용자가 만든 junction을 따라가지 못한다.
; 모델 폴더를 junction으로 연결해 쓰면 「모델 폴더가 없다」가 된다. 관리자 권한으로 설치하지 않으므로 꺼도 된다
RedirectionGuard=no
DefaultDirName={localappdata}\Programs\Prompt Atelier
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Dist}
OutputBaseFilename=Prompt-Atelier-{#AppVersion}-setup-x64
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\Prompt Atelier.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
en.DeleteData=Delete your works and settings (the data folder) too?%n%nThis cannot be undone. Result images in the ComfyUI output folder are kept.
ko.DeleteData=작품과 설정(data 폴더)도 지울까요?%n%n지우면 되돌릴 수 없습니다. ComfyUI 출력 폴더의 결과 이미지는 남습니다.
ja.DeleteData=作品と設定（dataフォルダー）も削除しますか？%n%n元に戻せません。ComfyUIの出力フォルダーの結果画像は残ります。

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; 새 판에서 없어진 읽기 전용 자료가 남지 않게 한다. 이 앱이 이미 있는 폴더에서만 지운다
Type: filesandordirs; Name: "{app}\resources"; Check: HasApp

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Prompt Atelier"; Filename: "{app}\Prompt Atelier.exe"
Name: "{autodesktop}\Prompt Atelier"; Filename: "{app}\Prompt Atelier.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Prompt Atelier.exe"; Description: "{cm:LaunchProgram,Prompt Atelier}"; Flags: nowait postinstall skipifsilent

[Code]
function HasApp: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\Prompt Atelier.exe'));
end;

// 조용한 제거에서는 묻지 않고 남긴다. 기본 선택도 「아니요」다
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if (CurUninstallStep <> usPostUninstall) or UninstallSilent then
    exit;
  Data := ExpandConstant('{app}\data');
  if not DirExists(Data) then
    exit;
  if MsgBox(CustomMessage('DeleteData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
  begin
    DelTree(Data, True, True, True);
    RemoveDir(ExpandConstant('{app}'));
  end;
end;
