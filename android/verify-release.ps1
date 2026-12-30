#requires -Version 7
<#
.SYNOPSIS
Checks that Android accepts the code in release APKs, with the verifier of a connected phone or emulator.

R8 can produce code that Android rejects when the class is first used (VerifyError). The build, lint and
debug apps don't show it: 2026.12.30.00 crashed that way when a book was opened. Nothing is installed.

.EXAMPLE
android\verify-release.ps1 android\app\build\outputs\apk\standard\release\app-standard-arm64-v8a-release-unsigned.apk
#>
param([Parameter(Mandatory, ValueFromRemainingArguments)][string[]]$Apk)
$ErrorActionPreference = 'Stop'
$local = "$PSScriptRoot/.tooling/sdk/platform-tools/adb.exe"
$adb = (Test-Path $local) ? $local : 'adb'
$device = '/data/local/tmp/yedu-verify'
$failed = 0

Add-Type -AssemblyName System.IO.Compression.FileSystem
$temp = Join-Path ([IO.Path]::GetTempPath()) "yedu-verify-$([guid]::NewGuid())"
New-Item -ItemType Directory $temp | Out-Null
try {
    foreach ($path in $Apk) {
        $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $path).Path)
        try {
            $dexes = @($zip.Entries | Where-Object FullName -Match '^classes\d*\.dex$')
            if (-not $dexes) { throw "No code in $path" }
            foreach ($dex in $dexes) {
                $file = Join-Path $temp $dex.Name
                [IO.Compression.ZipFileExtensions]::ExtractToFile($dex, $file, $true)
                & $adb shell "rm -rf $device && mkdir -p $device"
                if ($LASTEXITCODE) { throw 'No phone or emulator answers.' }
                & $adb push $file "$device/classes.dex" | Out-Null
                if ($LASTEXITCODE) { throw "Could not copy $($dex.Name) to the device." }
                & $adb logcat -c
                & $adb shell "/apex/com.android.art/bin/dex2oat64 --dex-file=$device/classes.dex --oat-file=$device/classes.oat --compiler-filter=verify --abort-on-hard-verifier-error"
                $code = $LASTEXITCODE
                $name = "$(Split-Path $path -Leaf) $($dex.Name)"
                if ($code -eq 0) {
                    "OK        $name"
                } else {
                    $failed++
                    "REJECTED  $name (dex2oat exit code $code)"
                    # A rejected method's signature can take thousands of characters; the reason is at the end.
                    & $adb logcat -d -s dex2oat64:W | Select-String 'Verification error|: \[0x' | ForEach-Object {
                        $_.Line.Length -le 400 ? $_.Line : $_.Line.Substring(0, 200) + ' … ' + $_.Line.Substring($_.Line.Length - 200)
                    }
                }
            }
        } finally {
            $zip.Dispose()
        }
    }
} finally {
    & $adb shell "rm -rf $device"
    Remove-Item -Recurse -Force $temp
}
if ($failed) {
    'Find the class in app/build/outputs/mapping/<variant>/mapping.txt.'
    exit 1
}
exit 0
