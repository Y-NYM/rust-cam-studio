param([switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
$ndk = Join-Path $sdk 'ndk\29.0.14206865'
$java = $env:JAVA_HOME
if (!$java) {throw 'Set JAVA_HOME to your JDK directory'}
$tools = Join-Path $sdk 'build-tools\36.0.0'
$androidJar = Join-Path $sdk 'platforms\android-35\android.jar'
$work = Join-Path $root 'target\apk-build'
$deliverables = Split-Path $root -Parent
foreach ($required in @($ndk,$java,$tools,$androidJar)) { if (!(Test-Path -LiteralPath $required)) { throw "Missing Android tool: $required" } }
$env:JAVA_HOME=$java
$env:ANDROID_HOME=$sdk
$env:ANDROID_NDK_ROOT=$ndk
$env:PATH="$java\bin;$tools;$env:PATH"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\aarch64-linux-android26-clang.cmd'
$env:CC_aarch64_linux_android=$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
$env:AR_aarch64_linux_android=Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-ar.exe'
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS='-Clink-arg=-Wl,-z,max-page-size=16384'
function Run-Checked([string]$program,[string[]]$arguments) {
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program failed with code $LASTEXITCODE" }
}
Push-Location $root
try {
    if ($CheckOnly) { Run-Checked 'cargo' @('check','-p','dazzcam','--lib','--target','aarch64-linux-android'); return }
    Run-Checked 'cargo' @('rustc','-p','dazzcam','--lib','--crate-type','cdylib','--target','aarch64-linux-android','--release','--locked')
    foreach ($directory in @($work,(Join-Path $work 'classes'),(Join-Path $work 'dex'),(Join-Path $work 'res'))) { New-Item -ItemType Directory -Path $directory -Force | Out-Null }
    $sources=@(Get-ChildItem -LiteralPath (Join-Path $root 'android\java') -Recurse -Filter '*.java' | ForEach-Object FullName)
    Run-Checked 'javac' (@('-encoding','UTF-8','-source','8','-target','8','-Xlint:-options','-classpath',$androidJar,'-d',(Join-Path $work 'classes'))+$sources)
    Run-Checked 'jar' @('cf',(Join-Path $work 'bridge.jar'),'-C',(Join-Path $work 'classes'),'.')
    Run-Checked (Join-Path $tools 'd8.bat') @('--min-api','26','--lib',$androidJar,'--output',(Join-Path $work 'dex'),(Join-Path $work 'bridge.jar'))
    Run-Checked (Join-Path $tools 'aapt2.exe') @('compile','--dir',(Join-Path $root 'android\res'),'-o',(Join-Path $work 'res'))
    $resources=@(Get-ChildItem -LiteralPath (Join-Path $work 'res') -Filter '*.flat' | ForEach-Object FullName)
    Run-Checked (Join-Path $tools 'aapt2.exe') (@('link','--manifest',(Join-Path $root 'android\AndroidManifest.xml'),'-I',$androidJar,'-o',(Join-Path $work 'resources.apk'))+$resources)
    $library=Join-Path $work 'libdazzcam.so'
    Copy-Item -LiteralPath (Join-Path $root 'target\aarch64-linux-android\release\libdazzcam.so') -Destination $library -Force
    Run-Checked (Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-strip.exe') @('--strip-unneeded',$library)
    Run-Checked 'python' @((Join-Path $root 'android\package_apk.py'),(Join-Path $work 'resources.apk'),(Join-Path $work 'dex\classes.dex'),$library,(Join-Path $work 'unsigned.apk'))
    Run-Checked (Join-Path $tools 'zipalign.exe') @('-f','-P','16','4',(Join-Path $work 'unsigned.apk'),(Join-Path $work 'aligned.apk'))
    $key=if ($env:RUSTCAM_KEYSTORE) {$env:RUSTCAM_KEYSTORE} else {Join-Path $root 'signing\dazz-local.keystore'}
    if (!(Test-Path -LiteralPath $key)) { throw "Existing signing key required at $key. Restore the original key; a new key cannot update existing installations." }
    if (!$env:RUSTCAM_KEYSTORE_PASSWORD) {throw 'Set RUSTCAM_KEYSTORE_PASSWORD before signing'}
    if (!$env:RUSTCAM_KEY_PASSWORD) {$env:RUSTCAM_KEY_PASSWORD=$env:RUSTCAM_KEYSTORE_PASSWORD}
    $apk=Join-Path $deliverables 'Dazz-Rust-Android.apk' 
    $alias=if ($env:RUSTCAM_KEY_ALIAS) {$env:RUSTCAM_KEY_ALIAS} else {'dazz-local'}
    Run-Checked (Join-Path $tools 'apksigner.bat') @('sign','--ks',$key,'--ks-key-alias',$alias,'--ks-pass','env:RUSTCAM_KEYSTORE_PASSWORD','--key-pass','env:RUSTCAM_KEY_PASSWORD','--out',$apk,(Join-Path $work 'aligned.apk'))
    Run-Checked (Join-Path $tools 'apksigner.bat') @('verify','--verbose',$apk)
    Write-Output "APK: $apk"
} finally { Pop-Location }
