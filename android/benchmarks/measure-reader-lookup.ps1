# Open a reader page in the minified benchmark app before running. Supply distinct x,y screen coordinates on words.
param(
    [Parameter(Mandatory)] [ValidateSet('ko', 'zh')] [string] $Language,
    [Parameter(Mandatory)] [ValidatePattern('^\d+,\d+$')] [string[]] $Points,
    [ValidateRange(1, 10)] [int] $Rounds = 2,
    [string] $Adb = "$PSScriptRoot/../.tooling/sdk/platform-tools/adb.exe"
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$package = 'io.github.caocaochan.hanstat.benchmark'
$appProcess = (& $Adb shell pidof -s $package).Trim()
if (!$appProcess) { throw 'Open a book in the benchmark app first.' }

function Read-LookupMarks {
    & $Adb logcat -d -v brief "--pid=$appProcess" 'YeduPerf:I' '*:S' |
        Select-String "Yedu\.reader\.lookup\.$Language(?:\.(hit|ready|layout))? (\d+)$"
}

function Get-LatencySummary([double[]] $Values) {
    $sorted = @($Values | Sort-Object)
    $middle = ($sorted.Count - 1) / 2
    [ordered]@{
        medianMs = [Math]::Round(($sorted[[Math]::Floor($middle)] + $sorted[[Math]::Ceiling($middle)]) / 2, 2)
        p95Ms = [Math]::Round($sorted[[Math]::Ceiling($sorted.Count * 0.95) - 1], 2)
    }
}

$previousMarks = @(Read-LookupMarks).Count
$samples = foreach ($round in 1..$Rounds) {
    foreach ($point in $Points) {
        $x, $y = $point.Split(',')
        & $Adb shell input tap $x $y
        $marks = @{}
        for ($poll = 0; $poll -lt 20; $poll++) {
            Start-Sleep -Milliseconds 100
            $newMarks = @(Read-LookupMarks)
            foreach ($match in ($newMarks | Select-Object -Skip $previousMarks)) {
                $stage, $nanos = $match.Matches[0].Groups[1, 2].Value
                $marks[$stage] = [long]$nanos / 1e6
            }
            if ($marks.ContainsKey('')) { break }
        }
        $previousMarks = $newMarks.Count
        if ($marks.Count -ne 4) {
            throw "Expected hit, ready, layout and visible timings for $point in round $round. Got $($marks.Keys -join ', ')."
        }
        & $Adb shell input keyevent KEYCODE_BACK
        Start-Sleep -Milliseconds 375
        [pscustomobject]@{
            round = $round
            point = $point
            hitMs = $marks['hit']
            lookupMs = $marks['ready'] - $marks['hit']
            sheetLayoutMs = $marks['layout'] - $marks['ready']
            layoutToFrameMs = $marks[''] - $marks['layout']
            tapToVisibleMs = $marks['']
        }
    }
}

[ordered]@{
    language = $Language
    rounds = @($samples | Group-Object round | ForEach-Object {
        [ordered]@{
            round = [int]$_.Name
            n = $_.Count
            hit = Get-LatencySummary $_.Group.hitMs
            lookup = Get-LatencySummary $_.Group.lookupMs
            sheetLayout = Get-LatencySummary $_.Group.sheetLayoutMs
            layoutToFrame = Get-LatencySummary $_.Group.layoutToFrameMs
            tapToVisible = Get-LatencySummary $_.Group.tapToVisibleMs
        }
    })
    samples = @($samples)
} | ConvertTo-Json -Depth 6
