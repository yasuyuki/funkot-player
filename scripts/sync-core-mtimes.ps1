[CmdletBinding()]
param(
    [string]$CoreDir = 'funkot-autodj-for-ui'
)
$ErrorActionPreference = 'Stop'

$tsRaw = (& git -C $CoreDir show -s --format=%ct HEAD 2>&1)
if ($LASTEXITCODE -ne 0) { throw "git show failed for $CoreDir : $tsRaw" }
$ts = [DateTimeOffset]::FromUnixTimeSeconds([long]($tsRaw | Select-Object -First 1)).UtcDateTime

$files = & git -C $CoreDir -c core.quotePath=false ls-files
if ($LASTEXITCODE -ne 0) { throw "git ls-files failed for $CoreDir" }

foreach ($rel in $files) {
    if (-not $rel) { continue }
    $path = Join-Path $CoreDir $rel
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        [IO.File]::SetLastWriteTimeUtc($path, $ts)
    }
}
