param(
  [Parameter(Mandatory=$true)][string]$StageDir,
  [Parameter(Mandatory=$true)][string]$Version,
  [Parameter(Mandatory=$true)][string]$OutDir,
  [string]$BundleName = "GCode"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $StageDir)) {
  throw "Stage directory not found: $StageDir"
}
foreach ($File in @("resources\bundle.nshc", "resources\icon.ico")) {
  if (-not (Test-Path -LiteralPath (Join-Path $StageDir $File) -PathType Leaf)) {
    throw "Missing Windows application resource: $File"
  }
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ResolvedStage = (Resolve-Path $StageDir).Path
$ResolvedOut = (Resolve-Path $OutDir).Path
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$IconPath = Join-Path $PSScriptRoot "windows-installer.ico"
$ExePath = Join-Path $ResolvedOut "GCode-$Version-win-x64.exe"
$ArchivePath = Join-Path $ResolvedOut "GCode-$Version-win-x64.zip"
if (Test-Path $ExePath) { Remove-Item -Force $ExePath }

$MakensisCmd = Get-Command makensis -ErrorAction SilentlyContinue
if ($MakensisCmd) {
  $MakensisExe = $MakensisCmd.Source
} elseif (Test-Path "C:\Program Files (x86)\NSIS\makensis.exe") {
  $MakensisExe = "C:\Program Files (x86)\NSIS\makensis.exe"
} else {
  throw "makensis.exe not found; install NSIS or add it to PATH."
}

$NsiPath = Join-Path $env:RUNNER_TEMP "gcode-nsh-installer.nsi"
if (-not $env:RUNNER_TEMP) {
  $NsiPath = Join-Path ([System.IO.Path]::GetTempPath()) "gcode-nsh-installer.nsi"
}

$IconDirective = ""
if (Test-Path $IconPath) {
  $IconDirective = "Icon `"$IconPath`"`r`nUninstallIcon `"$IconPath`""
}

$UninstallerDir = Join-Path ([System.IO.Path]::GetTempPath()) ("gcode-uninstaller-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $UninstallerDir | Out-Null
$UninstallerPath = Join-Path $UninstallerDir "Uninstall.exe"

$NsiContent = @"
Unicode true
!uninstfinalize 'cmd.exe /D /C copy /Y "%1" "$UninstallerPath"' = 0
Name "GCode $Version"
OutFile "$ExePath"
InstallDir "`$LOCALAPPDATA\Programs\GCode"
RequestExecutionLevel user
SetCompressor /SOLID lzma
$IconDirective

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  SetOutPath "`$INSTDIR"
  File /r "$ResolvedStage\*"
  WriteUninstaller "`$INSTDIR\Uninstall.exe"

  CreateDirectory "`$SMPROGRAMS\GCode"
  CreateShortcut "`$SMPROGRAMS\GCode\GCode.lnk" "`$INSTDIR\$BundleName.exe"
  CreateShortcut "`$SMPROGRAMS\GCode\Uninstall GCode.lnk" "`$INSTDIR\Uninstall.exe"
  CreateShortcut "`$DESKTOP\GCode.lnk" "`$INSTDIR\$BundleName.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode" "DisplayName" "GCode"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode" "DisplayVersion" "$Version"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode" "Publisher" "GCode"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode" "UninstallString" '"`$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode" "InstallLocation" "`$INSTDIR"
SectionEnd

Section "Uninstall"
  Delete "`$DESKTOP\GCode.lnk"
  RMDir /r "`$SMPROGRAMS\GCode"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GCode"
  RMDir /r "`$INSTDIR"
SectionEnd
"@

try {
  Set-Content -Path $NsiPath -Value $NsiContent -Encoding UTF8
  & $MakensisExe "/V2" $NsiPath
  if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $UninstallerPath)) {
    throw "makensis failed to generate the installer and standalone uninstaller (exit $LASTEXITCODE)"
  }
  $ArchiveStage = Join-Path $UninstallerDir "GCode"
  Copy-Item -LiteralPath $ResolvedStage -Destination $ArchiveStage -Recurse
  Copy-Item -LiteralPath $UninstallerPath -Destination $ArchiveStage
  Compress-Archive -LiteralPath $ArchiveStage -DestinationPath $ArchivePath -Force
} finally {
  Remove-Item -LiteralPath $UninstallerDir -Recurse -Force
}

if (-not (Test-Path $ExePath)) {
  throw "Expected installer not produced: $ExePath"
}

& node (Join-Path $PSScriptRoot "write-installer-feed.mjs") $ResolvedOut $Version win32 x64
if ($LASTEXITCODE -ne 0) {
  throw "write-installer-feed.mjs failed with exit code $LASTEXITCODE"
}

Get-ChildItem $ResolvedOut | Format-Table Name, Length
