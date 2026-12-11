$ErrorActionPreference = 'Stop'
$project = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$out = Join-Path $project 'target\camera-tests'
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
$tools = Join-Path $sdk 'build-tools\36.0.0'
$androidJar = Join-Path $sdk 'platforms\android-35\android.jar'
if (!$env:JAVA_HOME) { throw 'Set JAVA_HOME to your JDK directory' }
$jdk = Join-Path $env:JAVA_HOME 'bin'
$key = if ($env:RUSTCAM_KEYSTORE) { $env:RUSTCAM_KEYSTORE } else { Join-Path $project 'signing\dazz-local.keystore' }
if (!(Test-Path -LiteralPath $key -PathType Leaf)) { throw "Missing signing keystore: $key" }
if (!$env:RUSTCAM_KEYSTORE_PASSWORD) { throw 'Set RUSTCAM_KEYSTORE_PASSWORD before signing' }
$keyAlias = if ($env:RUSTCAM_KEY_ALIAS) { $env:RUSTCAM_KEY_ALIAS } else { 'dazz-local' }
$keyPass = if ($env:RUSTCAM_KEY_PASSWORD) { 'env:RUSTCAM_KEY_PASSWORD' } else { 'env:RUSTCAM_KEYSTORE_PASSWORD' }

function Run-Checked([string]$program, [string[]]$arguments) {
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program failed with code $LASTEXITCODE" }
}

$tests = @(Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*Instrumentation.java' -File | Sort-Object Name)
if (!$tests.Count) { throw 'No camera instrumentation tests found' }
$sources = @($tests | ForEach-Object FullName)
$entries = $tests | ForEach-Object {
    "    <instrumentation android:name=`"cam.dazz.rust.tests.$($_.BaseName)`" android:targetPackage=`"cam.dazz.rust`" />"
}

# An isolated staging directory also keeps obsolete anonymous classes out of the dex.
$stage = Join-Path $out ([Guid]::NewGuid().ToString('N'))
$classes = Join-Path $stage 'classes'
$dex = Join-Path $stage 'dex'
New-Item -ItemType Directory -Force -Path $classes,$dex | Out-Null
try {
    $manifest = Join-Path $stage 'AndroidManifest.xml'
    @"
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="cam.dazz.rust.cameratests">
    <uses-sdk android:minSdkVersion="26" android:targetSdkVersion="35" />
    <application android:label="Rust Cam camera tests" />
$($entries -join [Environment]::NewLine)
</manifest>
"@ | Set-Content -LiteralPath $manifest -Encoding utf8
    $jar = Join-Path $stage 'tests.jar'
    $unsigned = Join-Path $stage 'unsigned.apk'
    $aligned = Join-Path $stage 'aligned.apk'
    $signed = Join-Path $stage 'tests.apk'
    Run-Checked (Join-Path $jdk 'javac.exe') (@('-encoding','UTF-8','-source','8','-target','8','-Xlint:-options','-classpath',$androidJar,'-d',$classes) + $sources)
    Run-Checked (Join-Path $jdk 'jar.exe') @('cf',$jar,'-C',$classes,'.')
    Run-Checked (Join-Path $tools 'd8.bat') @('--min-api','26','--lib',$androidJar,'--output',$dex,$jar)
    Run-Checked (Join-Path $tools 'aapt2.exe') @('link','--manifest',$manifest,'-I',$androidJar,'-o',$unsigned)
    Run-Checked (Join-Path $jdk 'jar.exe') @('uf',$unsigned,'-C',$dex,'classes.dex')
    Run-Checked (Join-Path $tools 'zipalign.exe') @('-f','4',$unsigned,$aligned)
    Run-Checked (Join-Path $tools 'apksigner.bat') @('sign','--ks',$key,'--ks-key-alias',$keyAlias,'--ks-pass','env:RUSTCAM_KEYSTORE_PASSWORD','--key-pass',$keyPass,'--out',$signed,$aligned)
    Run-Checked (Join-Path $tools 'apksigner.bat') @('verify',$signed)
    $apk = Join-Path $out 'tests.apk'
    Copy-Item -LiteralPath $signed -Destination $apk -Force
    Write-Output "APK: $apk"
} finally {
    $stagePath = (Resolve-Path -LiteralPath $stage).Path
    if ([IO.Path]::GetDirectoryName($stagePath) -eq (Resolve-Path -LiteralPath $out).Path) {
        Remove-Item -LiteralPath $stagePath -Recurse -Force
    }
}
