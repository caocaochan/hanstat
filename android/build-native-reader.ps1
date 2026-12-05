param(
    [Parameter(Mandatory)] [string] $Ndk,
    [Parameter(Mandatory)] [string] $JniOutput,
    [Parameter(Mandatory)] [string] $KotlinOutput
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$toolchains = Join-Path (Resolve-Path -LiteralPath $Ndk).Path 'toolchains/llvm/prebuilt'
$hostTag = if ($IsWindows) { 'windows-x86_64' } elseif ($IsLinux) { 'linux-x86_64' } else { 'darwin-x86_64' }
$clangName = if ($IsWindows) { 'clang.exe' } else { 'clang' }
$clang = (Resolve-Path -LiteralPath (Join-Path $toolchains "$hostTag/bin/$clangName")).Path
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = '-Clink-arg=--target=aarch64-linux-android29'
$library = 'libhanstat_android_reader.so'

Push-Location -LiteralPath $repo
try {
    & cargo build --locked --release --target aarch64-linux-android -p hanstat-android-reader --lib
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $target = (& cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json).target_directory
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $artifact = Join-Path $target "aarch64-linux-android/release/$library"
    New-Item -ItemType Directory -Force $KotlinOutput | Out-Null
    & cargo run --locked -p hanstat-android-reader --features bindgen --bin hanstat-reader-bindgen -- generate --language kotlin --no-format --out-dir $KotlinOutput $artifact
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $runtimePath = Join-Path $JniOutput 'arm64-v8a'
    New-Item -ItemType Directory -Force $runtimePath | Out-Null
    Copy-Item -LiteralPath $artifact -Destination $runtimePath
} finally {
    Pop-Location
}
