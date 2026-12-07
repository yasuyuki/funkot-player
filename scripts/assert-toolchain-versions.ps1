[CmdletBinding()]
param(
    [string]$ToolchainFile = 'toolchain.versions'
)
$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $ToolchainFile -PathType Leaf)) {
    throw "Missing toolchain declarations: $ToolchainFile"
}

$expected = @{}
foreach ($line in Get-Content -LiteralPath $ToolchainFile) {
    if ($line -match '^(rust|node|npm)=([0-9.]+)$') {
        $expected[$Matches[1]] = $Matches[2]
    }
}
foreach ($key in @('rust', 'node', 'npm')) {
    if (-not $expected.ContainsKey($key)) {
        throw "Missing '$key=<version>' in $ToolchainFile"
    }
}

$rustcOut = (& rustc --version 2>&1)
if ($LASTEXITCODE -ne 0) { throw "rustc --version failed: $rustcOut" }
$rustcVer = (($rustcOut | Select-Object -First 1) -split '\s+')[1]

$nodeOut = (& node -p 'process.versions.node' 2>&1)
if ($LASTEXITCODE -ne 0) { throw "node --version failed: $nodeOut" }
$nodeVer = ($nodeOut | Select-Object -First 1).Trim()

$npmOut = (& npm --version 2>&1)
if ($LASTEXITCODE -ne 0) { throw "npm --version failed: $npmOut" }
$npmVer = ($npmOut | Select-Object -First 1).Trim()

$actual = [ordered]@{
    rust = $rustcVer
    node = $nodeVer
    npm  = $npmVer
}

$summaryLines = foreach ($key in @('rust', 'node', 'npm')) {
    "$key=$($actual[$key])"
}
$summaryLines | ForEach-Object { Write-Host $_ }
if ($env:GITHUB_STEP_SUMMARY) {
    $summaryLines | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
}

$mismatches = @()
foreach ($key in @('rust', 'node', 'npm')) {
    if ($actual[$key] -ne $expected[$key]) {
        $mismatches += "$key is '$($actual[$key])', expected '$($expected[$key])' from $ToolchainFile"
    }
}
if ($mismatches.Count -gt 0) {
    throw ($mismatches -join '; ')
}
