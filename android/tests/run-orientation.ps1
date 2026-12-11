param([string]$OutputName='orientation-measured')
$ErrorActionPreference='Stop'
if (!$env:RUSTCAM_KEYSTORE_PASSWORD) {throw 'Set RUSTCAM_KEYSTORE_PASSWORD'}
if (!$env:RUSTCAM_KEY_PASSWORD) {$env:RUSTCAM_KEY_PASSWORD=$env:RUSTCAM_KEYSTORE_PASSWORD}
$project=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$sdk=Join-Path $env:LOCALAPPDATA 'Android\Sdk'
$tools=Join-Path $sdk 'build-tools\36.0.0'
$androidJar=Join-Path $sdk 'platforms\android-35\android.jar'
$testWork=Join-Path $project 'target\orientation-test'
$resultDirectory=Join-Path $project ('target\'+$OutputName)
New-Item -ItemType Directory -Force -Path $testWork,(Join-Path $testWork 'classes'),(Join-Path $testWork 'dex'),$resultDirectory | Out-Null
adb shell am force-stop cam.dazz.rust
adb pull /data/data/cam.dazz.rust/files/settings.txt (Join-Path $testWork 'settings-before.txt')
@'
selected=instsqc
film=0
frame_on=0
frame_mode=0
focal=26
lens=
ev=0
wb_temp=5500
wb_tint=0
saturation=1
ratio=1
'@ | Set-Content -LiteralPath (Join-Path $testWork 'settings.txt') -Encoding utf8
adb push (Join-Path $testWork 'settings.txt') /data/data/cam.dazz.rust/files/settings.txt
javac -encoding UTF-8 -source 8 -target 8 -Xlint:-options -classpath $androidJar -d (Join-Path $testWork 'classes') (Join-Path $PSScriptRoot 'OrientationInstrumentation.java')
if($LASTEXITCODE){throw 'Compilation failed'}
jar cf (Join-Path $testWork 'tests.jar') -C (Join-Path $testWork 'classes') .
& (Join-Path $tools 'd8.bat') --min-api 26 --lib $androidJar --output (Join-Path $testWork 'dex') (Join-Path $testWork 'tests.jar')
@'
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="cam.dazz.rust.orientationtests"><uses-sdk android:minSdkVersion="26" android:targetSdkVersion="35"/><application android:label="Internal orientation checks"/><instrumentation android:name="cam.dazz.rust.tests.OrientationInstrumentation" android:targetPackage="cam.dazz.rust"/></manifest>
'@ | Set-Content -LiteralPath (Join-Path $testWork 'AndroidManifest.xml') -Encoding utf8
& (Join-Path $tools 'aapt2.exe') link --manifest (Join-Path $testWork 'AndroidManifest.xml') -I $androidJar -o (Join-Path $testWork 'unsigned.apk')
$env:PYTHONUTF8='1'
@'
from pathlib import Path
import zipfile,sys
p=Path(sys.argv[1])
with zipfile.ZipFile(p/'unsigned.apk','a') as z:z.write(p/'dex/classes.dex','classes.dex')
'@ | python - $testWork
& (Join-Path $tools 'zipalign.exe') -f 4 (Join-Path $testWork 'unsigned.apk') (Join-Path $testWork 'aligned.apk')
& (Join-Path $tools 'apksigner.bat') sign --ks (Join-Path $project 'signing\dazz-local.keystore') --ks-key-alias dazz-local --ks-pass env:RUSTCAM_KEYSTORE_PASSWORD --key-pass env:RUSTCAM_KEY_PASSWORD --out (Join-Path $testWork 'tests.apk') (Join-Path $testWork 'aligned.apk')
adb install -r (Join-Path $testWork 'tests.apk')
try{
    $testResult=adb shell am instrument -w cam.dazz.rust.orientationtests/cam.dazz.rust.tests.OrientationInstrumentation
    $testResult | Write-Output
    if (($testResult -join "`n") -notmatch "INSTRUMENTATION_CODE: -1") {throw "Orientation capture failed"}
    adb pull /data/data/cam.dazz.rust/files/orientation-check/. $resultDirectory
}finally{
    adb shell am force-stop cam.dazz.rust
    adb push (Join-Path $testWork 'settings-before.txt') /data/data/cam.dazz.rust/files/settings.txt
}
