param(
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $Abis,
    [Parameter(Mandatory)] [string] $JniOutput,
    [Parameter(Mandatory)] [string] $KotlinOutput,
    [string] $Profile = 'release'
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$toolchains = Join-Path (Resolve-Path -LiteralPath $Ndk).Path 'toolchains/llvm/prebuilt'
$hostTag = if ($IsWindows) { 'windows-x86_64' } elseif ($IsLinux) { 'linux-x86_64' } else { 'darwin-x86_64' }
$clangName = if ($IsWindows) { 'clang.exe' } else { 'clang' }
$arName = if ($IsWindows) { 'llvm-ar.exe' } else { 'llvm-ar' }
$clang = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$clangName")).Path
$llvmAr = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$arName")).Path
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
        Copy-Item -LiteralPath $artifact -Destination $runtimePath
        if (!$bindingInput) { $bindingInput = $artifact }
    }
    New-Item -ItemType Directory -Force $KotlinOutput | Out-Null
    & cargo run --locked -p hanstat-android-reader --features bindgen --bin hanstat-reader-bindgen -- generate --language kotlin --no-format --out-dir $KotlinOutput $bindingInput
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
