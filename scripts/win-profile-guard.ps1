# Guard the Windows Funkot profile across a local Store-like test run.
#
# Default -Run:
#   1) backup the whole %APPDATA%\jp.hatsuboshi.funkotplayer profile directory
#   2) move the live profile aside (.guard-stash) and create an empty
#      first-launch directory (do not delete live in place)
#   3) launch the deployed exe (demos seed into empty Music)
#   4) on exit, rename the stash back over the test profile
#
# Regenerable caches are excluded from backup/restore copies:
#   EBWebView (WebView2). funkot-cache is kept: it can hold manual corrections.
#   Pass -SkipCache to omit funkot-cache from the backup round-trip.
#
# If PowerShell is killed before step 4, the original files remain in
# .guard-stash. The next -Backup / -Restore / -Run puts that stash back
# before touching backup or live.
#
# Usage (PowerShell in the managed Windows player checkout):
#   .\scripts\win-profile-guard.ps1 -Backup
#   .\scripts\win-profile-guard.ps1 -Restore
#   .\scripts\win-profile-guard.ps1 -Verify
#   .\scripts\win-profile-guard.ps1 -Run -ReplaceBackup
#   .\scripts\win-profile-guard.ps1 -Run -InPlace -ReplaceBackup   # mutate live, no stash
#   .\scripts\win-profile-guard.ps1 -SelfTest
#
# Profile:  %APPDATA%\jp.hatsuboshi.funkotplayer
# Backup:   %APPDATA%\jp.hatsuboshi.funkotplayer.guard-bak
# Stash:    %APPDATA%\jp.hatsuboshi.funkotplayer.guard-stash
# Exe:      C:\funkot-player-test\funkot-player.exe  (-Exe to override)

param(
    [switch]$Backup,
    [switch]$Restore,
    [switch]$Verify,
    [switch]$Run,
    [switch]$SelfTest,
    [switch]$ReplaceBackup,
    [switch]$InPlace,
    [switch]$SkipCache,
    [string]$Exe = 'C:\funkot-player-test\funkot-player.exe'
)

$ErrorActionPreference = 'Stop'

$ProfileName = 'jp.hatsuboshi.funkotplayer'
$Live = Join-Path $env:APPDATA $ProfileName
$Bak = Join-Path $env:APPDATA ($ProfileName + '.guard-bak')
$Stash = Join-Path $env:APPDATA ($ProfileName + '.guard-stash')
$ManifestName = 'guard-manifest.txt'
$RegenerableCaches = @('EBWebView')

function Assert-LiveProfile {
    if (-not (Test-Path -LiteralPath $Live)) {
        throw "live profile missing: $Live"
    }
}

function Get-FunkotTestProcesses {
    Get-Process -Name 'funkot-player' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ($_.Path -ieq $Exe) }
}

function Get-ExcludedNames {
    $names = New-Object System.Collections.Generic.List[string]
    foreach ($name in $RegenerableCaches) {
        $names.Add($name) | Out-Null
    }
    if ($SkipCache) {
        $names.Add('funkot-cache') | Out-Null
    }
    return $names
}

function Test-ExcludedName([string]$Name) {
    foreach ($excluded in Get-ExcludedNames) {
        if ($Name -ieq $excluded) { return $true }
    }
    return $false
}

function Get-ProfileEntries([string]$Dir) {
    if (-not (Test-Path -LiteralPath $Dir)) { return @() }
    Get-ChildItem -LiteralPath $Dir -Force | Where-Object {
        $_.Name -ne $ManifestName -and -not (Test-ExcludedName $_.Name)
    }
}

function Copy-ProfileTree([string]$Source, [string]$Destination) {
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    $copied = New-Object System.Collections.Generic.List[string]
    foreach ($entry in Get-ProfileEntries $Source) {
        $target = Join-Path $Destination $entry.Name
        Copy-Item -LiteralPath $entry.FullName -Destination $target -Recurse -Force
        if ($entry.PSIsContainer) {
            $copied.Add($entry.Name + '/') | Out-Null
        }
        else {
            $copied.Add($entry.Name) | Out-Null
        }
    }
    return $copied
}

function Clear-PreservedProfileContents([string]$Dir) {
    if (-not (Test-Path -LiteralPath $Dir)) { return }
    Get-ChildItem -LiteralPath $Dir -Force | ForEach-Object {
        if ($_.Name -eq $ManifestName) { return }
        if (Test-ExcludedName $_.Name) { return }
        Remove-Item -LiteralPath $_.FullName -Recurse -Force
    }
}

function Restore-LiveFromStash {
    if (-not (Test-Path -LiteralPath $Stash)) {
        return $false
    }
    if ((Get-FunkotTestProcesses)) {
        throw "stop funkot-player ($Exe) before restoring stash"
    }
    Write-Host "WARN: leftover profile stash at $Stash; restoring live before continuing"
    if (Test-Path -LiteralPath $Live) {
        Remove-Item -LiteralPath $Live -Recurse -Force
    }
    Move-Item -LiteralPath $Stash -Destination $Live
    Write-Host "OK: live profile restored from stash"
    return $true
}

function Invoke-Backup {
    Restore-LiveFromStash | Out-Null
    Assert-LiveProfile

    if ((Get-FunkotTestProcesses)) {
        throw "stop funkot-player ($Exe) before backup"
    }

    if (Test-Path -LiteralPath $Bak) {
        if (-not $ReplaceBackup) {
            throw "backup already exists: $Bak (pass -ReplaceBackup to overwrite)"
        }
        Remove-Item -LiteralPath $Bak -Recurse -Force
    }

    $copied = Copy-ProfileTree $Live $Bak

    $manifest = @(
        "created=$(Get-Date -Format o)"
        "live=$Live"
        "skip_cache=$SkipCache"
        "in_place=$InPlace"
        "excluded=$((Get-ExcludedNames) -join ',')"
        'entries:'
    ) + ($copied | ForEach-Object { "  $_" })
    Set-Content -LiteralPath (Join-Path $Bak $ManifestName) -Value $manifest -Encoding UTF8

    Write-Host "OK: backup -> $Bak"
    $copied | ForEach-Object { Write-Host "  $_" }
}

function Invoke-ResetToFreshInstall {
    Assert-LiveProfile

    if ((Get-FunkotTestProcesses)) {
        throw "stop funkot-player ($Exe) before reset"
    }

    if (Test-Path -LiteralPath $Stash) {
        throw "stash already exists: $Stash; restore it before creating another empty live profile"
    }

    Move-Item -LiteralPath $Live -Destination $Stash
    New-Item -ItemType Directory -Force -Path $Live | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $Live 'Music') | Out-Null

    Write-Host "OK: live profile moved to stash; empty first-launch profile at $Live"
}

function Invoke-RestoreFromBak {
    Assert-LiveProfile

    if (-not (Test-Path -LiteralPath $Bak)) {
        throw "backup missing: $Bak (run -Backup or -Run first)"
    }
    if ((Get-FunkotTestProcesses)) {
        throw "stop funkot-player ($Exe) before restore"
    }

    Clear-PreservedProfileContents $Live
    foreach ($entry in Get-ProfileEntries $Bak) {
        Copy-Item -LiteralPath $entry.FullName -Destination (Join-Path $Live $entry.Name) -Recurse -Force
    }

    Write-Host "OK: restored from $Bak"
}

function Invoke-Restore {
    if (Restore-LiveFromStash) {
        return
    }
    Invoke-RestoreFromBak
}

function Get-RelativeFingerprint([string]$Root, [string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    $relative = $Path.Substring($Root.Length).TrimStart('\', '/')
    if ($item.PSIsContainer) {
        return "dir $relative"
    }
    $hash = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    return "file $relative $($item.Length) $hash"
}

function Get-PreservedFingerprints([string]$Root) {
    $rows = New-Object System.Collections.Generic.List[string]
    if (-not (Test-Path -LiteralPath $Root)) {
        return $rows
    }
    foreach ($entry in Get-ProfileEntries $Root) {
        if ($entry.PSIsContainer) {
            $rows.Add((Get-RelativeFingerprint $Root $entry.FullName)) | Out-Null
            Get-ChildItem -LiteralPath $entry.FullName -Recurse -Force | ForEach-Object {
                $rows.Add((Get-RelativeFingerprint $Root $_.FullName)) | Out-Null
            }
        }
        else {
            $rows.Add((Get-RelativeFingerprint $Root $entry.FullName)) | Out-Null
        }
    }
    return $rows | Sort-Object
}

function Invoke-Verify {
    Restore-LiveFromStash | Out-Null
    Assert-LiveProfile
    if (-not (Test-Path -LiteralPath $Bak)) {
        throw "backup missing: $Bak (run -Backup first)"
    }
    $livePrints = @(Get-PreservedFingerprints $Live)
    $bakPrints = @(Get-PreservedFingerprints $Bak)
    $diff = Compare-Object -ReferenceObject $bakPrints -DifferenceObject $livePrints
    if ($diff) {
        $diff | ForEach-Object { Write-Host "$($_.SideIndicator) $($_.InputObject)" }
        throw "live profile does not match backup $Bak"
    }
    Write-Host "OK: live profile matches $Bak"
}

function Invoke-Run {
    if (-not (Test-Path -LiteralPath $Exe)) {
        throw "exe missing: $Exe (deploy with .\scripts\win-build.ps1 first)"
    }
    if ((Get-FunkotTestProcesses)) {
        throw "funkot-player already running: $Exe"
    }

    Invoke-Backup
    if (-not $InPlace) {
        Invoke-ResetToFreshInstall
    }
    else {
        Write-Host 'OK: -InPlace; launching against the live profile'
    }

    $proc = $null
    try {
        Write-Host "OK: launching $Exe (close the window to restore)"
        $proc = Start-Process -FilePath $Exe -PassThru
        Wait-Process -Id $proc.Id
        Write-Host "OK: process exited (code $($proc.ExitCode))"
    }
    finally {
        Start-Sleep -Milliseconds 400
        if (Get-FunkotTestProcesses) {
            Write-Host 'WARN: process still listed; forcing stop before restore'
            Get-FunkotTestProcesses | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 400
        }
        try {
            Invoke-Restore
        }
        catch {
            Write-Host "ERROR: restore failed: $($_.Exception.Message)"
            if (Test-Path -LiteralPath $Stash) {
                Write-Host "Original profile left at: $Stash"
            }
            Write-Host "Backup left at: $Bak"
            throw
        }
    }
}

function Assert-SelfTest([bool]$Condition, [string]$Message) {
    if (-not $Condition) {
        throw "selftest failed: $Message"
    }
}

function Invoke-SelfTest {
    $root = Join-Path ([IO.Path]::GetTempPath()) ('funkot-guard-selftest-' + [guid]::NewGuid().ToString('N'))
    $script:Live = Join-Path $root $ProfileName
    $script:Bak = Join-Path $root ($ProfileName + '.guard-bak')
    $script:Stash = Join-Path $root ($ProfileName + '.guard-stash')
    $script:Exe = Join-Path $root 'no-such-funkot-player.exe'
    $script:ReplaceBackup = $true
    $script:SkipCache = $false
    $script:InPlace = $false

    $sentinel = 'guard-selftest-sentinel'
    $settings = Join-Path $Live 'settings.json'
    $labels = Join-Path $Live 'labels.json'
    $playback = Join-Path $Live 'playback-state.json'
    $tags = Join-Path $Live 'track-tags.json'
    $musicFile = Join-Path (Join-Path $Live 'Music') 'keep-me.txt'
    $cacheFile = Join-Path (Join-Path $Live 'funkot-cache') 'manual.json'
    $webview = Join-Path (Join-Path $Live 'EBWebView') 'cache.bin'

    try {
        New-Item -ItemType Directory -Force -Path (Join-Path $Live 'Music') | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $Live 'funkot-cache') | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $Live 'EBWebView') | Out-Null
        Set-Content -LiteralPath $settings -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $labels -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $playback -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $tags -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $musicFile -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $cacheFile -Value $sentinel -Encoding UTF8
        Set-Content -LiteralPath $webview -Value 'regenerable' -Encoding UTF8

        Invoke-Backup
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Bak 'settings.json')) 'backup copied settings.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Bak 'labels.json')) 'backup copied labels.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Bak 'playback-state.json')) 'backup copied playback-state.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Bak 'track-tags.json')) 'backup copied track-tags.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Bak 'funkot-cache\manual.json')) 'backup copied funkot-cache'
        Assert-SelfTest (-not (Test-Path -LiteralPath (Join-Path $Bak 'EBWebView'))) 'backup excluded WebView2 cache'

        Invoke-Verify

        Invoke-ResetToFreshInstall
        Assert-SelfTest (-not (Test-Path -LiteralPath $settings)) 'live settings.json must leave with the stash'
        Assert-SelfTest (-not (Test-Path -LiteralPath $labels)) 'live labels.json must leave with the stash'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Live 'Music')) 'empty live keeps Music/'
        Assert-SelfTest ((Get-ChildItem -LiteralPath (Join-Path $Live 'Music') -Force | Measure-Object).Count -eq 0) 'empty live Music/ must have no tracks'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Stash 'settings.json')) 'stash holds settings.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Stash 'labels.json')) 'stash holds labels.json'
        Assert-SelfTest (Test-Path -LiteralPath (Join-Path $Stash 'EBWebView\cache.bin')) 'stash holds the live WebView2 cache'
        Assert-SelfTest ((Get-Content -LiteralPath (Join-Path $Stash 'settings.json') -Raw) -match $sentinel) 'stash settings.json keeps sentinel'

        Invoke-Backup
        Assert-SelfTest (-not (Test-Path -LiteralPath $Stash)) 'backup recovers leftover stash'
        Assert-SelfTest ((Get-Content -LiteralPath $settings -Raw) -match $sentinel) 'live settings.json returns from stash'
        Assert-SelfTest ((Get-Content -LiteralPath $labels -Raw) -match $sentinel) 'live labels.json returns from stash'
        Assert-SelfTest ((Get-Content -LiteralPath (Join-Path $Bak 'settings.json') -Raw) -match $sentinel) 'bak still has sentinel after recovered -ReplaceBackup'

        Invoke-ResetToFreshInstall
        Invoke-Restore
        Assert-SelfTest (-not (Test-Path -LiteralPath $Stash)) 'restore consumes stash'
        Assert-SelfTest ((Get-Content -LiteralPath $settings -Raw) -match $sentinel) 'restore from stash returns settings.json'
        Assert-SelfTest ((Get-Content -LiteralPath $labels -Raw) -match $sentinel) 'restore from stash returns labels.json'
        Assert-SelfTest ((Get-Content -LiteralPath $playback -Raw) -match $sentinel) 'restore from stash returns playback-state.json'
        Assert-SelfTest ((Get-Content -LiteralPath $musicFile -Raw) -match $sentinel) 'restore from stash returns Music files'
        Assert-SelfTest ((Get-Content -LiteralPath $cacheFile -Raw) -match $sentinel) 'restore from stash returns funkot-cache'

        Set-Content -LiteralPath $labels -Value 'mutated' -Encoding UTF8
        Remove-Item -LiteralPath $playback -Force
        Set-Content -LiteralPath (Join-Path $Live 'extra.json') -Value 'new' -Encoding UTF8
        Invoke-RestoreFromBak
        Assert-SelfTest ((Get-Content -LiteralPath $labels -Raw) -match $sentinel) 'restore from backup returns labels.json'
        Assert-SelfTest ((Get-Content -LiteralPath $playback -Raw) -match $sentinel) 'restore from backup returns playback-state.json'
        Assert-SelfTest (-not (Test-Path -LiteralPath (Join-Path $Live 'extra.json'))) 'restore from backup drops files that were not in the backup'
        Assert-SelfTest (Test-Path -LiteralPath $webview) 'restore from backup leaves the live WebView2 cache in place'
        Invoke-Verify

        Write-Host "OK: selftest passed ($root)"
    }
    finally {
        if (Test-Path -LiteralPath $root) {
            Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$modeCount = @($Backup, $Restore, $Verify, $Run, $SelfTest).Where({ $_ }).Count
if ($modeCount -eq 0) {
    throw 'Specify one of -Backup / -Restore / -Verify / -Run / -SelfTest'
}
if ($modeCount -gt 1) {
    throw 'Specify only one of -Backup / -Restore / -Verify / -Run / -SelfTest'
}

if ($Backup) { Invoke-Backup }
elseif ($Restore) { Invoke-Restore }
elseif ($Verify) { Invoke-Verify }
elseif ($SelfTest) { Invoke-SelfTest }
else { Invoke-Run }
