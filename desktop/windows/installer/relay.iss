; Relay Desktop Windows Installer (Inno Setup 6)
; Build from desktop/windows/installer/:
;   iscc /DMyAppVersion=1.9.5 relay.iss

#ifndef MyAppVersion
  #define MyAppVersion "1.9.5"
#endif

#define MyAppName "Relay"
#define MyAppPublisher "Relay"
#define MyAppURL "https://github.com/lurgapp/Relay"
#define MyAppExeName "relay.exe"
#define MyAppId "{{E7B4C921-5F38-4A1D-9C6E-8B204A7D1953}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
; Per-user by default (%LOCALAPPDATA%\Programs\Relay, no UAC); dialog lets users pick All Users
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Relay-Setup-{#MyAppVersion}-x64
SetupIconFile=..\assets\relay.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
LicenseFile=..\..\..\LICENSE
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=auto
LanguageDetectionMethod=uilanguage

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
russian.CreateDesktopIcon=Создать ярлык на рабочем столе
russian.StartWithWindows=Запускать Relay вместе с Windows (свёрнутым в трей)
russian.AddFirewallRules=Добавить правила Брандмауэра Windows (TCP 47471, UDP 47472 — требуются права администратора)
russian.LaunchRelay=Запустить Relay после установки
russian.RemoveUserData=Удалить локальную базу сообщений, ключи E2EE и настройки?%n%nПапка данных: %1%n%nНажмите «Да» только если хотите полностью стереть переписку и ключи.
russian.FirewallGroup=Сеть и автозапуск:
russian.FirewallNoAdmin=Правила Брандмауэра не были добавлены, так как установка выполнена без прав администратора. При необходимости запустите установщик от имени администратора или добавьте правила вручную (см. README).

english.CreateDesktopIcon=Create a desktop shortcut
english.StartWithWindows=Start Relay with Windows (minimized to tray)
english.AddFirewallRules=Add Windows Defender Firewall rules (TCP 47471, UDP 47472 — requires administrator rights)
english.LaunchRelay=Launch Relay after installation
english.RemoveUserData=Remove local message database, E2EE keys, and settings?%n%nData folder: %1%n%nClick Yes only if you want to permanently wipe your chats and keys.
english.FirewallGroup=Network and startup:
english.FirewallNoAdmin=Firewall rules were not added because the installer ran without administrator privileges. Re-run as administrator or add the rules manually (see README).

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "{cm:StartWithWindows}"; GroupDescription: "{cm:FirewallGroup}"; Flags: unchecked
Name: "firewall"; Description: "{cm:AddFirewallRules}"; GroupDescription: "{cm:FirewallGroup}"; Check: IsAdmin

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\relay.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\relay.ico"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\relay.ico"; Tasks: desktopicon

[Registry]
; Autostart in tray (HKA matches per-user HKCU or all-users HKLM)
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Relay"; ValueData: """{app}\{#MyAppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Relay Mesh (TCP-In)"" dir=in action=allow protocol=TCP localport=47471 program=""{app}\{#MyAppExeName}"" enable=yes"; Flags: runhidden waituntilterminated; Tasks: firewall; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Relay Mesh (TCP-Out)"" dir=out action=allow protocol=TCP program=""{app}\{#MyAppExeName}"" enable=yes"; Flags: runhidden waituntilterminated; Tasks: firewall; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Relay Mesh (UDP-In)"" dir=in action=allow protocol=UDP localport=47472 program=""{app}\{#MyAppExeName}"" enable=yes"; Flags: runhidden waituntilterminated; Tasks: firewall; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Relay Mesh (UDP-Out)"" dir=out action=allow protocol=UDP program=""{app}\{#MyAppExeName}"" enable=yes"; Flags: runhidden waituntilterminated; Tasks: firewall; Check: IsAdmin
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchRelay}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Relay Mesh (TCP-In)"""; Flags: runhidden waituntilterminated; RunOnceId: "DelRelayFwTcpIn"; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Relay Mesh (TCP-Out)"""; Flags: runhidden waituntilterminated; RunOnceId: "DelRelayFwTcpOut"; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Relay Mesh (UDP-In)"""; Flags: runhidden waituntilterminated; RunOnceId: "DelRelayFwUdpIn"; Check: IsAdmin
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Relay Mesh (UDP-Out)"""; Flags: runhidden waituntilterminated; RunOnceId: "DelRelayFwUdpOut"; Check: IsAdmin

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
  ConfigDir: string;
begin
  if (CurUninstallStep = usUninstall) and (not UninstallSilent) then
  begin
    DataDir := ExpandConstant('{localappdata}\Relay');
    ConfigDir := ExpandConstant('{userappdata}\Relay');
    if DirExists(DataDir) or DirExists(ConfigDir) then
    begin
      if MsgBox(FmtMessage(CustomMessage('RemoveUserData'), [DataDir]), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        if DirExists(DataDir) then
          DelTree(DataDir, True, True, True);
        if DirExists(ConfigDir) then
          DelTree(ConfigDir, True, True, True);
      end;
    end;
  end;
end;
