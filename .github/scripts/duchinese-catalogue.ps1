# Reads duchinese.net's public listings (signed out) into one JSON file, which
# .github/workflows/duchinese-catalogue.yml publishes for hanstat to read, so
# that its users' copies don't each walk the whole site.
#
# Facts for finding a story only: titles, levels, chapter counts, links. No
# synopses, no chapter lists, no text.
#
# The first run reads everything. After that each run reads a few pages, a
# random number of them, from where the last one stopped, so that the whole is
# gone through once a week; and, every run, what just came out (one request),
# so that new stories and chapters are in the list within hours. Where it stands is kept in state.json next to the
# list. Requests are 2-3 s apart. Anything but a 200 ends the run; a refusal
# leaves the site alone for a day.

param(
    # Where catalogue.json and state.json are read (if there) and written.
    [Parameter(Mandatory)] [string] $Dir,
    # Runs started in a week (the workflow's schedule): how the pages are shared out.
    [int] $RunsPerWeek = 84,
    # For trying it out.
    [int] $FirstRunPages = 0,
    [scriptblock] $Fetch
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = 'https://duchinese.net'
$listings = @(
    @{ first = '/lessons/courses.json?category=short_stories'; field = 'courses' }
    @{ first = '/lessons/courses.json?category=courses'; field = 'courses' }
    @{ first = '/lessons.json?only_articles=true&order=rank'; field = 'lessons' }
)
$week = 7 * 24 * 3600
# An entry not met in this many weeks running is gone: the listings' order
# shifts while they are gone through, so once may be bad luck.
$goneAfter = 2

$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$cataloguePath = Join-Path $Dir 'catalogue.json'
$statePath = Join-Path $Dir 'state.json'
$script:stopped = $null

function Read-Json([string] $path) {
    if (Test-Path $path) { Get-Content $path -Raw | ConvertFrom-Json -AsHashtable -DateKind String }
}

function Write-Json([string] $path, $value) {
    [System.IO.File]::WriteAllText([System.IO.Path]::GetFullPath($path, $PWD.Path), ($value | ConvertTo-Json -Depth 6 -Compress))
}

# A page, or $null if the run has to stop here ($script:stopped says why).
function Get-Page([string] $path) {
    if ($path -notmatch '^/lessons[/.?]') { throw "Unexpected page link: $path" }
    if ($Fetch) { return & $Fetch $path }
    Start-Sleep -Milliseconds (Get-Random -Minimum 2000 -Maximum 3000)
    $r = Invoke-WebRequest "$base$path" -TimeoutSec 60 -MaximumRedirection 0 -SkipHttpErrorCheck -ErrorAction SilentlyContinue -UserAgent 'catalogue-fetch/1.0' -Headers @{ Accept = 'application/json' }
    if ($null -eq $r) { $script:stopped = "$path got no answer"; return $null }
    if ($r.StatusCode -ne 200) {
        $script:stopped = "$path answered $($r.StatusCode)"
        if ($r.StatusCode -in 403, 429, 503) { $script:refused = $true }
        return $null
    }
    # Dates stay the text they are: they would be parsed otherwise.
    $r.Content | ConvertFrom-Json -AsHashtable -DateKind String
}

$courses = [ordered]@{}
$articles = [ordered]@{}
$old = Read-Json $cataloguePath
$state = Read-Json $statePath
$firstRun = -not $old -or -not $state
if (-not $firstRun) {
    foreach ($c in $old.courses) { $courses["$($c.id)"] = $c }
    foreach ($a in $old.articles) { $articles["$($a.id)"] = $a }
}

function Add-Course($c) {
    if (-not $c.id) { return }
    $courses["$($c.id)"] = [ordered]@{
        id                = $c.id
        title             = $c.title
        group             = $c.group
        levels            = @($c.levels)
        lesson_count      = $c.lesson_count
        placeholder_count = $c.placeholder_count
        lessons_url       = $c.lessons_url
        medium_image_url  = $c.medium_image_url
        release_at        = $c.release_at
    }
    "c$($c.id)"
}

# Members of series are listed too, and left to their series.
function Add-Article($a) {
    if (-not $a.id -or $a.has_course -or $a.course -or $null -ne $a.course_position) { return }
    $articles["$($a.id)"] = [ordered]@{
        id               = "$($a.id)"
        title            = $a.title
        free             = [bool] $a.free
        has_course       = $false
        level            = $a.level
        canonical_url    = $a.canonical_url
        medium_image_url = $a.medium_image_url
        release_at       = $a.release_at
    }
    "a$($a.id)"
}

function New-Cycle([int] $total, $missed) {
    @{ started = $now; listing = 0; next = $listings[0].first; done = 0; total = $total; seen = @(); missed = $missed; wait_until = 0 }
}

if ($firstRun) { $state = New-Cycle 0 @{} }
elseif ($state.wait_until -gt $now) {
    "Left alone until $([DateTimeOffset]::FromUnixTimeSeconds($state.wait_until).ToString('u'))" | Write-Host
    exit 0
}
# Gone through: wait for the week to end, then start over.
if (-not $state.next -and $now - $state.started -ge $week) { $state = New-Cycle $state.done $state.missed }

# How many pages this time.
if ($firstRun) { $pages = [int]::MaxValue }
elseif (-not $state.next) { $pages = 0 }
else {
    $left = [Math]::Max(1, $state.total - $state.done)
    # Aim to be through a day early: scheduled runs get dropped now and then.
    $runs = [Math]::Max(1, [Math]::Floor(($state.started + $week - 86400 - $now) / $week * $RunsPerWeek))
    $most = [Math]::Min(12, [Math]::Max(1, [Math]::Ceiling(2 * $left / $runs)))
    $pages = Get-Random -Minimum 0 -Maximum ($most + 1)
}

$seen = [System.Collections.Generic.HashSet[string]]::new([string[]] @($state.seen))
$links = [System.Collections.Generic.HashSet[string]]::new()
$read = 0

# What just came out, whatever page it would be on: in the list at once.
$fresh = $false
if (-not $firstRun) {
    $latest = Get-Page '/lessons/latest.json'
    $fresh = $null -ne $latest
    foreach ($l in @($latest.lessons)) {
        if ($null -eq $l) { continue }
        $key = if ($l.course) { Add-Course $l.course } else { Add-Article $l }
        if ($key) { [void] $seen.Add($key) }
    }
}

while ($state.next -and $read -lt $pages -and -not $script:stopped) {
    if (-not $links.Add($state.next)) { throw "The listing repeated $($state.next)" }
    if ($read -gt 1000) { throw "The listings don't end" }
    $listing = $listings[$state.listing]
    $page = Get-Page $state.next
    if ($null -eq $page) { break }
    if ($null -eq $page[$listing.field]) { throw "$($state.next) has no $($listing.field)" }
    foreach ($row in $page[$listing.field]) {
        $key = if ($listing.field -eq 'courses') { Add-Course $row } else { Add-Article $row }
        if ($key) { [void] $seen.Add($key) }
    }
    $read++
    $state.done++
    $state.next = $page.next_page_url
    if (-not $state.next) {
        $state.listing++
        $state.next = if ($state.listing -lt $listings.Count) { $listings[$state.listing].first } else { $null }
    }
    if ($FirstRunPages -and $read -ge $FirstRunPages) { break }
}

if ($firstRun -and $script:stopped) { throw "The first run couldn't finish: $script:stopped" }

# Through them all: what wasn't met.
if (-not $state.next -and $read -gt 0) {
    $missed = @{}
    $gone = @()
    foreach ($key in @($courses.Keys | ForEach-Object { "c$_" }) + @($articles.Keys | ForEach-Object { "a$_" })) {
        if ($seen.Contains($key)) { continue }
        $n = 1 + [int] $state.missed[$key]
        if ($n -ge $goneAfter) { $gone += $key } else { $missed[$key] = $n }
    }
    if ($gone.Count -gt 0.1 * ($courses.Count + $articles.Count)) {
        throw "$($gone.Count) entries would go: the listings have changed"
    }
    foreach ($key in $gone) {
        if ($key[0] -eq 'c') { $courses.Remove($key.Substring(1)) } else { $articles.Remove($key.Substring(1)) }
    }
    $state.missed = $missed
    $seen.Clear()
}

# The next round starts right after the first run.
if ($firstRun) { $state = New-Cycle $state.done $state.missed; $seen.Clear() }
if ($script:refused) { $state.wait_until = $now + 86400 }
$state.seen = @($seen)
"{0} pages read; {1} series, {2} articles; page {3} of about {4} this week" -f $read, $courses.Count, $articles.Count, $state.done, $state.total | Write-Host
if ($firstRun -and -not $FirstRunPages -and ($courses.Count -lt 100 -or $articles.Count -lt 1000)) {
    throw 'Too few entries: the listings have changed'
}

Write-Json $statePath $state
if ($read -gt 0 -or $fresh) {
    Write-Json $cataloguePath ([ordered]@{ format = 1; fetched = $now; courses = @($courses.Values); articles = @($articles.Values) })
}
if ($script:stopped) { "::warning::$script:stopped" | Write-Host }
