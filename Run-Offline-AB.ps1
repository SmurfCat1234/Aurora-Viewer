# Run two prebuilt Windows Viewers through the same offline scenarios.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BaselineExe,
    [Parameter(Mandatory)][string]$PatchedExe,
    [string]$OutputRoot = (Join-Path $PWD 'aurora-5749-results'),
    [string]$LogDirectory = (Join-Path $env:LOCALAPPDATA 'Aurora/AuroraViewer/data/logs'),
    [ValidateSet('All','History','Landmarks','Favorites','Inventory')][string]$Case = 'All',
    [ValidateRange(1000, 600000)][int]$InventoryItems = 222678,
    [ValidateRange(0, 10000)][int]$InventoryChurnMs = 0,
    [ValidateRange(1, 5)][int]$Pairs = 2,
    [ValidateRange(800, 7200)][int]$CaptureFrame = 1800,
    [ValidateRange(30, 900)][int]$TimeoutSeconds = 150,
    [switch]$StockDemo
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Read-Samples([string]$Path) {
    $metrics = [ordered]@{
        FPS = 'fps'
        FrameMs = 'frame'
        FrameP95Ms = 'p95'
        FrameMaxMs = 'max'
        UiMs = 'ui'
        BarsMs = 'u_bars'
        PlacesMs = 'u_places'
        InventoryMs = 'u_inventory'
    }
    foreach ($line in Get-Content -LiteralPath $Path) {
        if ($line -notmatch 'perf summary: (.*)') { continue }
        $average = $Matches[1] -replace '\| (?:max|off_cpu):[^|]*', ''
        $sample = [ordered]@{}
        foreach ($entry in $metrics.GetEnumerator()) {
            $pattern = '(?:^|[ |])' + $entry.Value + '=([0-9.]+)(?= |$)'
            if ($average -match $pattern) {
                $sample[$entry.Key] = [double]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture)
            } else {
                $sample[$entry.Key] = $null
            }
        }
        if ($null -ne $sample.FPS -and $null -ne $sample.PlacesMs) { [pscustomobject]$sample }
    }
}

function Get-Median([double[]]$Values) {
    if (!$Values.Count) { return $null }
    $sorted = @($Values | Sort-Object)
    $middle = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2) { return $sorted[$middle] }
    ($sorted[$middle - 1] + $sorted[$middle]) / 2
}

$exe = @{
    A = (Resolve-Path -LiteralPath $BaselineExe).Path
    B = (Resolve-Path -LiteralPath $PatchedExe).Path
}
$hash = @{
    A = (Get-FileHash -LiteralPath $exe.A).Hash
    B = (Get-FileHash -LiteralPath $exe.B).Hash
}
if ($hash.A -eq $hash.B) { throw 'The two inputs are byte-identical. Supply separate baseline and patched builds.' }

$runId = (Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 5)
$out = New-Item -ItemType Directory -Force -Path (Join-Path $OutputRoot "offline-$runId")
$inventoryMode = "big:$InventoryItems"
if ($InventoryChurnMs -gt 0) { $inventoryMode += ",churn=$InventoryChurnMs" }
$cases = @(
    @{ Name = 'history'; Places = 'history:n=2385'; Inventory = '' },
    @{ Name = 'landmarks'; Places = 'landmarks:wide'; Inventory = '' },
    @{ Name = 'favorites'; Places = 'favorites:wide'; Inventory = '' },
    @{ Name = 'inventory'; Places = ''; Inventory = $inventoryMode }
)
@(
    "Case $Case"
    "Inventory mode $inventoryMode"
    "A SHA256 $($hash.A)"
    "B SHA256 $($hash.B)"
    "Fixture $(if ($StockDemo) { 'stock demos' } else { 'large Places A/B patch in both binaries' })"
    "Potato graphics, 1280x800, DLSS off, FPS limit 120. Capture at frame $CaptureFrame. Timeout $TimeoutSeconds seconds per run."
) | Set-Content -LiteralPath (Join-Path $out.FullName 'run-info.txt') -Encoding UTF8

$results = @()
for ($pair = 1; $pair -le $Pairs; $pair++) {
    $order = if ($pair % 2) { @('A', 'B') } else { @('B', 'A') }
    $scenarios = @($cases | Where-Object { $Case -eq 'All' -or $_.Name -eq $Case })
    if ($pair % 2 -eq 0) { [array]::Reverse($scenarios) }
    foreach ($scenario in $scenarios) {
        foreach ($side in $order) {
            $tag = "aurora-5749-$runId-$pair-$side-$($scenario.Name)"
            $log = Join-Path $LogDirectory "$tag.log"
            $capture = Join-Path $out.FullName "$pair-$side-$($scenario.Name).png"
            $needsFixture = !$StockDemo -and [bool]$scenario.Places
            $info = New-Object Diagnostics.ProcessStartInfo
            $info.FileName = $exe[$side]
            $info.WorkingDirectory = Split-Path -Parent $info.FileName
            $info.Arguments = '--title "Test Places A-B {0} {1}"' -f $side, $scenario.Name
            $info.UseShellExecute = $false
            foreach ($key in @($info.EnvironmentVariables.Keys)) {
                if ($key -like 'AURORA_*') { $info.EnvironmentVariables.Remove($key) }
            }
            $environment = @{
                AURORA_DEMO = '1'; AURORA_PROFILE = '1'; RUST_LOG = 'info'
                AURORA_DLSS = '0'; AURORA_FPS_LIMIT = '120'; AURORA_LOG_NAME = $tag
                AURORA_GRAPHICS_PRESET = 'potato'; AURORA_WINDOW_SIZE = '1280,800'; AURORA_RT_SHADOWS = '0'
                AURORA_CAPTURE = $capture; AURORA_CAPTURE_EXIT = '1'; AURORA_CAPTURE_FRAMES = "$CaptureFrame"
                AURORA_DEMO_PLACES = $scenario.Places; AURORA_DEMO_INVENTORY = $scenario.Inventory
            }
            if ($needsFixture) { $environment.AURORA_DEMO_PLACES_AB = '1' }
            foreach ($entry in $environment.GetEnumerator()) {
                if ($entry.Value) { $info.EnvironmentVariables[$entry.Key] = [string]$entry.Value }
            }

            Write-Host "Pair $pair  $side  $($scenario.Name)"
            $process = [Diagnostics.Process]::Start($info)
            $state = 'completed'
            try {
                if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
                    $state = 'timeout'
                    $null = $process.CloseMainWindow()
                    if (!$process.WaitForExit(5000)) {
                        $process.Kill()
                        $process.WaitForExit()
                    }
                } elseif ($process.ExitCode -ne 0) {
                    $state = "exit-$($process.ExitCode)"
                }
            } finally {
                $process.Dispose()
            }
            $samples = @()
            if (Test-Path -LiteralPath $log -PathType Leaf) {
                $samples = @(Read-Samples $log)
                if ($needsFixture -and !(Select-String -LiteralPath $log -SimpleMatch 'Places A/B fixture active:' -Quiet)) {
                    $state = 'fixture-marker-missing'
                }
            } else {
                $state = 'log-missing'
            }
            if ($state -eq 'completed' -and !(Test-Path -LiteralPath $capture -PathType Leaf)) { $state = 'capture-missing' }
            if ($state -eq 'completed' -and $samples.Count -lt 8) { $state = 'insufficient-samples' }
            if ($samples.Count) { $samples | Export-Csv -NoTypeInformation -Path (Join-Path $out.FullName "$pair-$side-$($scenario.Name)-samples.csv") }
            $tail = @($samples | Select-Object -Last 8)
            $row = [pscustomobject]@{
                Pair = $pair; Build = $side; Scenario = $scenario.Name; Status = $state; Samples = $samples.Count
                SteadyFpsMedian = Get-Median ($tail.FPS | Where-Object { $null -ne $_ })
                SteadyFrameMsMedian = Get-Median ($tail.FrameMs | Where-Object { $null -ne $_ })
                SteadyUiMsMedian = Get-Median ($tail.UiMs | Where-Object { $null -ne $_ })
                SteadyBarsMsMedian = Get-Median ($tail.BarsMs | Where-Object { $null -ne $_ })
                SteadyPlacesMsMedian = Get-Median ($tail.PlacesMs | Where-Object { $null -ne $_ })
                SteadyInventoryMsMedian = Get-Median ($tail.InventoryMs | Where-Object { $null -ne $_ })
                HighestPerWindowFrameP95Ms = ($samples.FrameP95Ms | Measure-Object -Maximum).Maximum
                HighestFrameMs = ($samples.FrameMaxMs | Measure-Object -Maximum).Maximum
                HighestSampledPlacesMs = ($samples.PlacesMs | Measure-Object -Maximum).Maximum
                LogName = "$tag.log"
            }
            $results += $row
            $results | Export-Csv -NoTypeInformation -Path (Join-Path $out.FullName 'summary.csv')
        }
    }
}

$results | Format-Table Pair, Build, Scenario, Status, SteadyFpsMedian, SteadyPlacesMsMedian, SteadyBarsMsMedian, SteadyInventoryMsMedian
$comparisons = foreach ($group in ($results | Group-Object Pair, Scenario)) {
    $a = $group.Group | Where-Object { $_.Build -eq 'A' -and $_.Status -eq 'completed' } | Select-Object -First 1
    $b = $group.Group | Where-Object { $_.Build -eq 'B' -and $_.Status -eq 'completed' } | Select-Object -First 1
    if (!$a -or !$b) { continue }
    foreach ($key in 'SteadyFpsMedian', 'SteadyFrameMsMedian', 'SteadyPlacesMsMedian', 'SteadyBarsMsMedian', 'SteadyInventoryMsMedian') {
        if ($null -eq $a.$key -or $null -eq $b.$key) { continue }
        [pscustomobject]@{
            Pair = $a.Pair; Scenario = $a.Scenario; Metric = $key
            Baseline = $a.$key; Patched = $b.$key; Delta = $b.$key - $a.$key
            PercentChange = if ($a.$key -gt 0) { [Math]::Round(100 * ($b.$key - $a.$key) / $a.$key, 2) }
        }
    }
}
if ($comparisons) { $comparisons | Export-Csv -NoTypeInformation -Path (Join-Path $out.FullName 'comparison.csv') }
Write-Host "Saved summaries and offline captures in $($out.FullName)"
Write-Host 'Compare completed A and B rows within each pair. Inspect the corresponding captures for the same view and counts.'
