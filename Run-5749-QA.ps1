[CmdletBinding()]
param(
    [ValidateSet('Quick', 'GuidedAB', 'OfflineAB')][string]$Task,
    [ValidateSet('Agni', 'Offline')][string]$Mode = 'Agni',
    [ValidateSet('LandmarksJump', 'Full')][string]$Scenario = 'LandmarksJump',
    [ValidateSet('All','History','Landmarks','Favorites','Inventory')][string]$OfflineCase = 'All',
    [ValidateRange(1000, 600000)][int]$InventoryItems = 222678,
    [ValidateRange(0, 10000)][int]$InventoryChurnMs = 0,
    [string]$BaselineExe,
    [string]$PatchedExe,
    [string]$OutputRoot = (Join-Path $PSScriptRoot 'aurora-5749-results'),
    [string]$LogDirectory = (Join-Path $env:LOCALAPPDATA 'Aurora/AuroraViewer/data/logs'),
    [switch]$FullFixture,
    [switch]$Reverse
)
$ErrorActionPreference = 'Stop'

function Read-Exe([string]$Path, [string]$Label) {
    if (!$Path) { $Path = (Read-Host "Paste the full path to $Label aurora-viewer.exe").Trim().Trim('"') }
    if (!(Test-Path -LiteralPath $Path -PathType Leaf) -or [IO.Path]::GetFileName($Path) -ne 'aurora-viewer.exe') {
        throw "Expected the path to the regular $Label aurora-viewer.exe build."
    }
    (Resolve-Path -LiteralPath $Path).Path
}

if (!$Task) {
    Write-Host '1  Quick Agni QA using one patched Viewer'
    Write-Host '2  Guided Agni A/B using two Viewers'
    Write-Host '3  Automated offline A/B using two Viewers'
    Write-Host '4  Offline 300K Inventory stress A/B with one local update every 1500 ms'
    $Task = switch (Read-Host 'Choose 1, 2, 3 or 4') {
        '1' { 'Quick' }
        '2' { 'GuidedAB' }
        '3' { 'OfflineAB' }
        '4' { $OfflineCase = 'Inventory'; $InventoryItems = 300000; $InventoryChurnMs = 1500; 'OfflineAB' }
        default { throw 'Choose 1, 2, 3 or 4.' }
    }
}
function Get-RunningViewer {
    Get-CimInstance Win32_Process -Filter "Name='aurora-viewer.exe'" |
        Where-Object { $_.CommandLine -notmatch '(?:^|\s)--crash-(?:watch|show)(?:\s|$)' }
}
function Get-PinnedBuild([string]$Label, [string]$Commit) {
    if (!$env:AURORA_5749_QA_ROOT) { return }
    $path = Join-Path $env:AURORA_5749_QA_ROOT "qa-pr5749-$Label-build.json"
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { return }
    $build = Get-Content -Raw -LiteralPath $path | ConvertFrom-Json
    if ($build.Commit -ne $Commit -or !$build.Exe -or !(Test-Path -LiteralPath $build.Exe -PathType Leaf)) { return }
    if ((Get-FileHash -LiteralPath $build.Exe).Hash -ne $build.SHA256) {
        throw "The pinned $Label executable changed since it was built. Supply a verified executable explicitly."
    }
    $build.Exe
}

if (!$FullFixture) {
    if (!$BaselineExe -and $Task -ne 'Quick') { $BaselineExe = Get-PinnedBuild 'A' 'd1c626c5211da67ecaff8ba66b8e1f54a3558988' }
    if (!$PatchedExe) { $PatchedExe = Get-PinnedBuild 'B' '9233586c3eb580586fc06f44398dfc2b5f01ff3e' }
}
$b = Read-Exe $PatchedExe 'B (patched)'
if ($Task -ne 'Quick') {
    $a = Read-Exe $BaselineExe 'A (baseline)'
    if ((Get-FileHash -LiteralPath $a).Hash -eq (Get-FileHash -LiteralPath $b).Hash) { throw 'A and B are byte-identical.' }
}
if (Get-RunningViewer) { throw 'Close any open Aurora Viewer before starting QA.' }

$id = (Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 5)
$destination = Join-Path $OutputRoot "qa-$id"
if ($Task -eq 'OfflineAB') {
    $pairs = if ($Reverse) { 2 } else { 1 }
    & (Join-Path $PSScriptRoot 'Run-Offline-AB.ps1') -BaselineExe $a -PatchedExe $b -Case $OfflineCase -InventoryItems $InventoryItems -InventoryChurnMs $InventoryChurnMs -Pairs $pairs -OutputRoot $destination -LogDirectory $LogDirectory -StockDemo:(!$FullFixture)
    return
}

$legs = if ($Task -eq 'Quick') { @('B') } elseif ($Reverse) { @('A', 'B', 'B', 'A') } else { @('A', 'B') }
$all = @()
for ($i = 0; $i -lt $legs.Count; $i++) {
    $id = $legs[$i]
    $exe = if ($id -eq 'A') { $a } else { $b }
    $legPath = Join-Path $destination ('{0}-{1}' -f ($i+1),$id)
    $order = if ($i -ge 2) { 'Reverse' } else { 'Forward' }
    & (Join-Path $PSScriptRoot 'Guide-Manual-Run.ps1') -ViewerExe $exe -Build $id -Mode $Mode -Order $order -Scenario $Scenario -OutputRoot $legPath -LogDirectory $LogDirectory -StockDemo:(!$FullFixture)
    $run = Get-ChildItem -LiteralPath $legPath -Directory | Select-Object -First 1
    $rowsFile = Join-Path $run.FullName 'phase-samples.csv'
    if (Test-Path -LiteralPath $rowsFile) {
        $rows = Import-Csv -LiteralPath $rowsFile
        $required = if ($Scenario -eq 'LandmarksJump') { @('closed','landmarks-top','landmarks-jump','after-landmarks') } else { @('closed') }
        $missing = @($required | Where-Object { $_ -notin $rows.Phase })
        if ($missing.Count) { Write-Warning "Build $id has no samples for $($missing -join ', '). Treat this leg as incomplete." }
        foreach ($phase in ($rows | Group-Object Phase)) {
            $steady = @($phase.Group | Where-Object Window -eq 'steady')
            $late = @($steady | Select-Object -Last 8)
            foreach ($metric in 'fps','frame','p95','u_places','u_bars','u_inventory') {
                $entries = @($late | ForEach-Object { $_.$metric } | Where-Object { $_ -match '^\d+(?:\.\d+)?$' } |
                    ForEach-Object { [double]::Parse($_,[Globalization.CultureInfo]::InvariantCulture) } | Sort-Object)
                $median = if ($entries.Count) { ($entries[[int][Math]::Floor(($entries.Count-1)/2)] + $entries[[int][Math]::Floor($entries.Count/2)])/2 }
                $max = $null
                if($metric -eq 'p95') {
                    $max = ($phase.Group | Where-Object p95 -match '^\d+(?:\.\d+)?$' | ForEach-Object {
                        [double]::Parse($_.p95,[Globalization.CultureInfo]::InvariantCulture)
                    } | Measure-Object -Maximum).Maximum
                }
                $all += [pscustomobject]@{ Leg = $i+1; Build = $id; Order = $order; Phase = $phase.Name; Metric = $metric; Samples = $entries.Count; Median = $median; PeakWindowP95 = $max }
            }
        }
    } else {
        Write-Warning "Build $id did not produce phase samples."
    }
    if ($i+1 -lt $legs.Count) {
        while (Get-RunningViewer) {
            $answer = Read-Host 'Close the current Viewer yourself, then press Enter. Type stop to finish with the data already collected'
            if ($answer -eq 'stop') { break }
        }
        if ($answer -eq 'stop') { break }
    }
}
if ($all.Count) {
    $all | Export-Csv -LiteralPath (Join-Path $destination 'guided-summary.csv') -NoTypeInformation
}
if ($Task -eq 'GuidedAB') {
    $deltas = foreach ($group in ($all | Where-Object Samples -ge 3 | Group-Object Order,Phase,Metric)) {
        $rowA = $group.Group | Where-Object Build -eq 'A' | Select-Object -First 1
        $rowB = $group.Group | Where-Object Build -eq 'B' | Select-Object -First 1
        if (!$rowA -or !$rowB) { continue }
        $change = $rowB.Median - $rowA.Median
        [pscustomobject]@{
            Order = $rowA.Order; Phase = $rowA.Phase; Metric = $rowA.Metric
            A = $rowA.Median; B = $rowB.Median; BMinusA = $change
            Percent = if ($rowA.Median -gt 0) { [Math]::Round(100 * $change / $rowA.Median, 2) }
            AWindowP95Max = $rowA.PeakWindowP95; BWindowP95Max = $rowB.PeakWindowP95
        }
    }
    if ($deltas) { $deltas | Export-Csv -LiteralPath (Join-Path $destination 'guided-comparison.csv') -NoTypeInformation }
}
Write-Host "QA results: $destination"