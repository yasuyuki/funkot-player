[CmdletBinding()]
param(
    [string]$CoreDir = 'funkot-autodj-for-ui'
)
$ErrorActionPreference = 'Stop'

$tsRaw = (& git -C $CoreDir show -s --format=%ct HEAD 2>&1)
if ($LASTEXITCODE -ne 0) { throw "git show failed for $CoreDir : $tsRaw" }
$ts = [DateTimeOffset]::FromUnixTimeSeconds([long]($tsRaw | Select-Object -First 1)).UtcDateTime

# funkot-core's build script reruns when anything under .git or funkot-core
# changes, and Cargo compares every file and directory there. Stamp them all,
# so a cached build of the same core commit stays fresh after a new checkout.
foreach ($item in @(Get-Item -LiteralPath $CoreDir -Force) + @(Get-ChildItem -LiteralPath $CoreDir -Recurse -Force)) {
    $item.LastWriteTimeUtc = $ts
}
