param(
    [string]$Executable = (Join-Path $PSScriptRoot 'RustCamStudio.exe'),
    [switch]$Launch
)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path -LiteralPath $Executable).Path
$installDirectory = Join-Path $env:LOCALAPPDATA 'Programs\RustCamStudio'
New-Item -ItemType Directory -Path $installDirectory -Force | Out-Null
$installedExe = Join-Path $installDirectory 'RustCamStudio.exe'
if ($source -ne $installedExe) {Copy-Item -LiteralPath $source -Destination $installedExe -Force}
$desktopDirectory = [Environment]::GetFolderPath('DesktopDirectory')
$programsDirectory = [Environment]::GetFolderPath('Programs')
$shell = New-Object -ComObject WScript.Shell
foreach ($directory in @($desktopDirectory, $programsDirectory)) {
    New-Item -ItemType Directory -Path $directory -Force | Out-Null
    $shortcut = $shell.CreateShortcut((Join-Path $directory 'Rust Cam Studio.lnk'))
    $shortcut.TargetPath = $installedExe
    $shortcut.Arguments = '--webcam'
    $shortcut.WorkingDirectory = $installDirectory
    $shortcut.IconLocation = "$installedExe,0"
    $shortcut.Description = 'Rust Cam Studio - camera and photo effects'
    $shortcut.Save()
}
Write-Output "Installed: $installedExe"
Write-Output "Desktop shortcut: $(Join-Path $desktopDirectory 'Rust Cam Studio.lnk')"
if ($Launch) {Start-Process -FilePath $installedExe -ArgumentList '--webcam' -WindowStyle Hidden}
