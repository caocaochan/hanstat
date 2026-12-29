param(
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $Abis,
    [Parameter(Mandatory)] [string] $JniOutput,
    [string] $KotlinOutput = '',
    [string] $Profile = 'release',
    [switch] $SkipBindgen
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$toolchains = Join-Path (Resolve-Path -LiteralPath $Ndk).Path 'toolchains/llvm/prebuilt'
$hostTag = if ($IsWindows) { 'windows-x86_64' } elseif ($IsLinux) { 'linux-x86_64' } else { 'darwin-x86_64' }
$clangName = if ($IsWindows) { 'clang.exe' } else { 'clang' }
$arName = if ($IsWindows) { 'llvm-ar.exe' } else { 'llvm-ar' }
$stripName = if ($IsWindows) { 'llvm-strip.exe' } else { 'llvm-strip' }
$clang = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$clangName")).Path
$llvmAr = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$arName")).Path
$llvmStrip = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$stripName")).Path
$library = 'libhanstat_android_reader.so'
$targets = @{
    'arm64-v8a' = @('aarch64-linux-android', 'aarch64-linux-android')
    'armeabi-v7a' = @('armv7-linux-androideabi', 'armv7a-linux-androideabi')
    'x86_64' = @('x86_64-linux-android', 'x86_64-linux-android')
    'x86' = @('i686-linux-android', 'i686-linux-android')
}
$requestedAbis = $Abis.Split(',')

Push-Location -LiteralPath $repo
try {
    # Isolate Android Cargo artifacts under target/android so desktop cargo builds never
    # block buildNativeReader on target/'s lock, while CI rust-cache still caches target/.
    if (-not $env:CARGO_TARGET_DIR) {
        $env:CARGO_TARGET_DIR = Join-Path $repo 'target/android'
    }
    $targetDir = (& cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json).target_directory
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    # rav1d (AVIF pictures in Comics) asks for 32-bit ARM CPU features with a
    # function that is not stable yet. Set uniformly for all ABIs (rustc scopes
    # RUSTC_BOOTSTRAP=<crate> strictly to rav1d) so toggling it between ABIs
    # does not invalidate Cargo's host proc-macro cache.
    $env:RUSTC_BOOTSTRAP = 'rav1d'
    $bindingInput = $null
    foreach ($abi in $requestedAbis) {
        if (!$targets.ContainsKey($abi)) { throw "Unknown Android ABI: $abi" }
        $rustTarget, $clangTarget = $targets[$abi]
        $cargoTarget = 'CARGO_TARGET_' + $rustTarget.Replace('-', '_').ToUpperInvariant()
        $ccTarget = $rustTarget.Replace('-', '_')
        [Environment]::SetEnvironmentVariable("${cargoTarget}_LINKER", $clang)
        [Environment]::SetEnvironmentVariable("${cargoTarget}_RUSTFLAGS", "-Clink-arg=--target=${clangTarget}29")
        [Environment]::SetEnvironmentVariable("CC_${ccTarget}", $clang)
        [Environment]::SetEnvironmentVariable("AR_${ccTarget}", $llvmAr)
        [Environment]::SetEnvironmentVariable("CFLAGS_${ccTarget}", "--target=${clangTarget}29")
        if ($Profile -eq 'release') {
            & cargo build --locked --release --target $rustTarget -p hanstat-android-reader --lib
        } else {
            & cargo build --locked --profile $Profile --target $rustTarget -p hanstat-android-reader --lib
        }
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $artifact = Join-Path $targetDir "$rustTarget/$Profile/$library"
        $runtimePath = Join-Path $JniOutput $abi
        New-Item -ItemType Directory -Force $runtimePath | Out-Null
        $destSo = Join-Path $runtimePath $library
        Copy-Item -LiteralPath $artifact -Destination $destSo
        if ($Profile -ne 'android-dev') {
            & $llvmStrip --strip-unneeded $destSo
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        }
        if (!$bindingInput) { $bindingInput = $artifact }
    }
    if (-not $SkipBindgen) {
        if (-not $KotlinOutput) { throw '-KotlinOutput is required unless -SkipBindgen is set.' }
        New-Item -ItemType Directory -Force $KotlinOutput | Out-Null
        & cargo run --locked -p hanstat-reader-bindgen -- generate --language kotlin --no-format --out-dir $KotlinOutput $bindingInput
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
} finally {
    Pop-Location
}
