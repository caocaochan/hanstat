#requires -Version 7
<#
.SYNOPSIS
Builds the scratch Android app and its tests with the right Java, SDK and linker,
and installs and runs them on request. It never touches the preview or real app.

.EXAMPLE
android\build-scratch.ps1                                  # build only
android\build-scratch.ps1 -Install                         # and install both on the phone
android\build-scratch.ps1 -Test HistorySyncTest            # and run a test class
android\build-scratch.ps1 -Test 'LanPhoneTest#pairsAndSyncs' -NoBuild
android\build-scratch.ps1 -EReader -Test EInkPagesTest     # the same with the e-reader edition
#>
param(
    [switch]$Install,
    [string]$Test,
    [switch]$NoBuild,
    [switch]$EReader,
    # Another version than the usual 1, to test updates (yedu-packs serve).
    [string]$Version
)
$ErrorActionPreference = 'Stop'
$edition = $EReader ? 'Ereader' : 'Standard'
$scratch = $EReader ? 'io.github.caocaochan.hanstat.ereader.scratch' : 'io.github.caocaochan.hanstat.scratch'

$env:JAVA_HOME = @(
    'C:\Program Files\Android\Android Studio\jbr'
    $env:JAVA_HOME
) | Where-Object { $_ -and (Test-Path "$_\bin\java.exe") } | Select-Object -First 1
if (-not $env:JAVA_HOME) { throw 'No Java found. Install Android Studio or set JAVA_HOME.' }
$env:ANDROID_HOME = "$PSScriptRoot\.tooling\sdk"
# Its keystore signs the apps that are on the phone.
$env:ANDROID_USER_HOME = "$PSScriptRoot\.tooling\android-user"
$env:CMAKE_GENERATOR = 'Ninja'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER =
    "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe"
$adb = "$env:ANDROID_HOME\platform-tools\adb.exe"
foreach ($needed in $adb, "$env:ANDROID_USER_HOME\debug.keystore", $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER) {
    if (-not (Test-Path $needed)) { throw "Missing: $needed" }
}

if (-not $NoBuild) {
    Push-Location $PSScriptRoot
    try {
        $as = $Version ? @("-Pyedu.scratchVersion=$Version") : @()
        & .\gradlew.bat '-Pyedu.scratch' @as ":app:assemble${edition}Debug" ":app:assemble${edition}DebugAndroidTest" '--console=plain'
        if ($LASTEXITCODE) { throw "The build failed ($LASTEXITCODE)." }
    } finally {
        Pop-Location
    }
}

# Packages of an earlier build can be of the preview app, whose data must stay.
$packages = foreach ($part in @{ dir = "$edition\debug"; id = $scratch }, @{ dir = "androidTest\$edition\debug"; id = "$scratch.test" }) {
    $dir = "$PSScriptRoot\app\build\outputs\apk\$($part.dir)"
    $about = Get-Content "$dir\output-metadata.json" -Raw | ConvertFrom-Json
    if ($about.applicationId -cne $part.id) {
        throw "$dir holds $($about.applicationId), not $($part.id). Nothing was installed."
    }
    Join-Path $dir $about.elements[0].outputFile
}
$packages

if ($Install -or $Test) {
    foreach ($apk in $packages) {
        # -d: also over a newer version from a test of the updates.
        & $adb install -r -d $apk
        if ($LASTEXITCODE) { throw "Not installed: $apk" }
    }
}
if ($Test) {
    $class = "io.github.caocaochan.hanstat.$Test"
    & $adb shell am instrument -w -e class $class "$scratch.test/androidx.test.runner.AndroidJUnitRunner" |
        Tee-Object -Variable output
    # `am` says that all is well even if a test failed.
    if (-not ($output -match '^OK \(')) { throw "Failed: $Test" }
}
