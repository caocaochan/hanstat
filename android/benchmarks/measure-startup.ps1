<#
.SYNOPSIS
Times cold starts of the measuring app (`:app:assembleEreaderBenchmark`): from the tap on the icon to the
first drawn page of the last book, or to Home with its books.

Fill the app once: push books (.epub, .txt) and Yomitan dictionaries (.zip) to
/data/local/tmp/yedu-bench (readable by all), then run with -Seed.

.EXAMPLE
android\benchmarks\measure-startup.ps1 -Seed -Last 长风渡
android\benchmarks\measure-startup.ps1 -Label before -Runs 12 -Slow -Compile verify
android\benchmarks\measure-startup.ps1 -Label before -Runs 12 -ToHome
#>
param(
    [string]$Label = 'run',
    [ValidateRange(1, 50)][int]$Runs = 10,
    # Part of the title of the book to open.
    [string]$Last,
    # Keep the app on the phone's small cores, which are about as fast as an e-reader's.
    [switch]$Slow,
    # Start on Home rather than in the last book.
    [switch]$ToHome,
    [switch]$Seed,
    # How the app is compiled: 'verify' is a fresh sideload, 'speed-profile' what Android makes of it overnight.
    [ValidateSet('', 'verify', 'speed-profile')][string]$Compile = '',
    [string]$Package = 'io.github.caocaochan.hanstat.ereader.benchmark',
    [string]$Out = "$PSScriptRoot/../.tooling/startup-results.jsonl",
    [string]$Adb = "$PSScriptRoot/../.tooling/sdk/platform-tools/adb.exe"
)
$ErrorActionPreference = 'Stop'
$class = 'io.github.caocaochan.hanstat'

function Wait-Log([string]$Tag, [string]$Pattern, [int]$Seconds) {
    $end = (Get-Date).AddSeconds($Seconds)
    do {
        Start-Sleep -Milliseconds 250
        $lines = & $Adb logcat -d -v epoch 'ActivityTaskManager:I' "${Tag}:V" 'AndroidRuntime:E' '*:S'
        if ($lines -match "$Tag.*: $Pattern") { return $lines }
    } while ((Get-Date) -lt $end)
    throw "No '$Pattern' within $Seconds s:`n$($lines | Select-Object -Last 15 | Out-String)"
}

function Invoke-Bench([string[]]$More, [int]$Seconds) {
    & $Adb logcat -c
    & $Adb shell am start -n "$Package/$class.StartupBench" @More | Out-Null
    $lines = Wait-Log 'YeduBench' '(done|failed)' $Seconds
    $lines | Where-Object { $_ -match 'YeduBench' } | ForEach-Object { ($_ -split 'YeduBench\s*: ', 2)[1] }
    if ($lines -match 'YeduBench.*failed') { throw 'The app was not set up.' }
}

function Get-Median([double[]]$Values) {
    $sorted = @($Values | Sort-Object)
    $middle = ($sorted.Count - 1) / 2
    [math]::Round(($sorted[[math]::Floor($middle)] + $sorted[[math]::Ceiling($middle)]) / 2)
}

if ($Seed) { Invoke-Bench @('--es', 'do', 'seed') 600 }
$set = @('--es', 'do', 'set', '--ez', 'open', "$(!$ToHome)".ToLower(), '--ez', 'slow', "$Slow".ToLower())
# The device's shell takes the title apart at spaces.
if ($Last) { $set += '--es', 'last', "'$Last'" }
Invoke-Bench $set 60
if ($Compile) {
    & $Adb shell cmd package compile -m $Compile -f $Package | Out-Null
}
if ($Seed) { return }

$goal = $ToHome ? 'home' : 'page'
$samples = foreach ($run in 0..$Runs) {
    & $Adb shell input keyevent KEYCODE_HOME
    & $Adb shell am force-stop $Package
    Start-Sleep -Milliseconds 1200
    & $Adb logcat -c
    & $Adb shell am start -W -n "$Package/$class.AppIconDefault" -a android.intent.action.MAIN -c android.intent.category.LAUNCHER | Out-Null
    $null = Wait-Log 'YeduStart' 'background \d+' 60
    # The page may change once more after it is first shown.
    Start-Sleep -Milliseconds 700
    $lines = Wait-Log 'YeduStart' "$goal.* \d+" 30
    if ($lines -match 'AndroidRuntime') { throw ($lines | Out-String) }
    $began = $null
    $steps = [ordered]@{}
    foreach ($line in $lines) {
        if ($line -match '^\s*([\d.]+).*ActivityTaskManager: START u0.*AppIconDefault') { $began = [double]$Matches[1] }
        elseif ($line -match '^\s*([\d.]+).*YeduStart\s*: (.+) \d+$' -and $null -ne $began) {
            $steps[$Matches[2]] = [math]::Round(([double]$Matches[1] - $began) * 1000)
        }
    }
    # The first start after a change is not counted.
    if ($run -eq 0) { continue }
    $shown = @($steps.Keys | Where-Object { $_ -like "$goal*" })
    Write-Host ("{0,2}/{1}  {2,5} ms  {3}" -f $run, $Runs, $steps[$shown[0]], (($steps.GetEnumerator() | ForEach-Object { "$($_.Key) $($_.Value)" }) -join ', '))
    [pscustomobject]@{ first = $steps[$shown[0]]; last = $steps[$shown[-1]]; layouts = $shown.Count; steps = $steps }
}
$names = $samples[0].steps.Keys | Where-Object { $_ -notlike 'slow*' }
$result = [ordered]@{
    label = $Label; goal = $goal; slow = [bool]$Slow; compile = $Compile; runs = $samples.Count
    firstMs = Get-Median $samples.first; lastMs = Get-Median $samples.last
    minMs = ($samples.first | Measure-Object -Minimum).Minimum; maxMs = ($samples.first | Measure-Object -Maximum).Maximum
    steps = [ordered]@{}
    samples = @($samples.first)
}
foreach ($name in $names) {
    $result.steps[$name] = Get-Median @($samples | ForEach-Object { $_.steps[$name] } | Where-Object { $null -ne $_ })
}
$result | ConvertTo-Json -Compress -Depth 4 | Add-Content $Out
$result | ConvertTo-Json -Depth 4
