param([string]$Destination=(Join-Path $PSScriptRoot 'dist\windows'))
$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
try {
    if (!$env:WINDRES) {
        $compiler=Get-Command windres.exe -ErrorAction SilentlyContinue
        if ($compiler) {$env:WINDRES=$compiler.Source}
        else {
            $packages=Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
            if (Test-Path -LiteralPath $packages) {
                $candidate=Get-ChildItem -LiteralPath $packages -Directory -Filter '*WinLibs*' | ForEach-Object {Join-Path $_.FullName 'mingw64\bin\windres.exe'} | Where-Object {Test-Path -LiteralPath $_} | Select-Object -First 1
                if ($candidate) {$env:WINDRES=$candidate}
            }
        }
    }
    cargo build --release --bin dazzcam --locked
    if ($LASTEXITCODE -ne 0) {throw 'Windows build failed'}
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target\release\dazzcam.exe') -Destination (Join-Path $Destination 'RustCamStudio.exe') -Force
    Write-Output "Built: $(Join-Path $Destination 'RustCamStudio.exe')"
} finally {Pop-Location}
