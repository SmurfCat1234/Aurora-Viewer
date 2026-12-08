# Launch one Viewer, prompt for manual steps, and label matching profile samples.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ViewerExe,
    [Parameter(Mandatory)][ValidateSet('A', 'B')][string]$Build,
    [ValidateSet('Agni', 'Offline')][string]$Mode = 'Agni',
    [ValidateSet('Full', 'LandmarksJump')][string]$Scenario = 'Full',
    [ValidateSet('Forward', 'Reverse')][string]$Order = 'Forward',
    [ValidateRange(10, 60)][int]$WindowSeconds = 15,
    [ValidateRange(20, 90)][int]$RecoverySeconds = 30,
    [ValidateRange(4, 15)][int]$FocusSeconds = 7,
    [string]$OutputRoot = (Join-Path $PWD 'aurora-5749-results'),
    [string]$LogDirectory = (Join-Path $env:LOCALAPPDATA 'Aurora/AuroraViewer/data/logs'),
    [switch]$StockDemo
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $ViewerExe).Path
$runId = (Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 5)
$tag = "aurora-5749-manual-$runId-$Build"
$log = Join-Path $LogDirectory "$tag.log"
$out = New-Item -ItemType Directory -Force -Path (Join-Path $OutputRoot "manual-$runId-$Build")
$info = New-Object Diagnostics.ProcessStartInfo
$info.FileName = $exe
$info.WorkingDirectory = Split-Path -Parent $exe
$info.Arguments = '--title "Test Places {0} {1}"' -f $Build, $Mode
$info.UseShellExecute = $false
foreach ($key in @($info.EnvironmentVariables.Keys)) {
    if ($key -like 'AURORA_*') { $info.EnvironmentVariables.Remove($key) }
}
$info.EnvironmentVariables['AURORA_PROFILE'] = '1'
$info.EnvironmentVariables['AURORA_LOG_NAME'] = $tag
$info.EnvironmentVariables['RUST_LOG'] = 'info'
if ($Mode -eq 'Agni') {
    $info.Arguments += ' --grid agni'
} else {
    $info.EnvironmentVariables['AURORA_DEMO'] = '1'
    if (!$StockDemo) { $info.EnvironmentVariables['AURORA_DEMO_PLACES_AB'] = '1' }
}

$places = @('History', 'Landmarks', 'Favorites')
if ($Order -eq 'Reverse') { [array]::Reverse($places) }
$stages = @(
    @{ Name = 'closed'; Seconds = $WindowSeconds; Action = 'Close Places and Inventory. Keep the camera and the monitor state fixed.' }
)
if ($Scenario -eq 'LandmarksJump') {
    $stages += @(
        @{ Name = 'landmarks-top'; Seconds = $WindowSeconds; Action = 'Press Alt+H (or World > Teleport history), click Landmarks, and leave the list at the top. If needed, move the scrollbar thumb to the top before the countdown ends. Keep Inventory closed.' }
        @{ Name = 'landmarks-jump'; Seconds = 10; Action = 'Return to the Viewer immediately. Drag the Landmarks list scrollbar thumb to the very bottom in one motion and release. Keep the list and camera still. If the first previously blank thumbnail appears, note the seconds after release.' }
        @{ Name = 'after-landmarks'; Seconds = $RecoverySeconds; Action = 'Click the Places window X. Keep Inventory closed and leave the camera still for the whole recovery recording.' }
    )
} else {
    foreach ($tab in $places) {
        $stages += @{ Name = "places-$tab-idle"; Seconds = $WindowSeconds; Action = "With Places closed, use Alt+H or World > Teleport history, then select $tab. Keep Inventory closed." }
        $stages += @{ Name = "places-$tab-scroll"; Seconds = $WindowSeconds; Action = "Stay on $tab. During the recording, scroll once toward the far end and then stop." }
        $stages += @{ Name = "after-$tab"; Seconds = $RecoverySeconds; Action = "Close Places completely. Leave Inventory closed. Stay in the same scene." }
    }
    $inventoryTabs = @('All', 'Recent', 'Worn', 'Favorites', 'Received')
    if ($Order -eq 'Reverse') { [array]::Reverse($inventoryTabs) }
    foreach ($tab in $inventoryTabs) {
        $stages += @{ Name = "inventory-$tab"; Seconds = $WindowSeconds; Action = "Open Inventory > $tab with Places closed. Hold the window still." }
        $stages += @{ Name = "after-inventory-$tab"; Seconds = $WindowSeconds; Action = 'Close Inventory. Keep Places closed.' }
    }
}

@(
    "Build $Build SHA256 $((Get-FileHash -LiteralPath $exe).Hash)"
    "Viewer version $((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion)"
    "Mode $Mode, order $Order, scenario $Scenario"
    "Log $tag.log"
) | Set-Content -LiteralPath (Join-Path $out.FullName 'run-info.txt') -Encoding UTF8

Write-Host 'Use one Viewer at a time and keep the same camera, settings, and Resource Monitor visibility in both runs.'
Write-Host 'For Agni, log in yourself and wait until your scene and Inventory have settled.'
Write-Host 'During this pass, leave object contents and inventory transfers alone.'
$process = [Diagnostics.Process]::Start($info)
$phases = @()
try {
    $null = Read-Host 'Press Enter after the Viewer is ready'
    foreach ($stage in $stages) {
        if ($process.HasExited) { Write-Warning 'Viewer exited. Summarizing the stages already recorded.'; break }
        Write-Host ''
        Write-Host "$($stage.Name)  ($($stage.Seconds) seconds)"
        Write-Host $stage.Action
        $answer = Read-Host "Press Enter, then switch to the Viewer and do the step within $FocusSeconds seconds. Type skip or stop if needed"
        if ($answer -eq 'stop') { break }
        if ($answer -eq 'skip') { continue }
        $start = [DateTimeOffset]::UtcNow
        Start-Sleep -Seconds $FocusSeconds
        $steadyStart = [DateTimeOffset]::UtcNow
        Write-Host 'Recording now'
        Start-Sleep -Seconds $stage.Seconds
        $end = [DateTimeOffset]::UtcNow
        if ($process.HasExited) { Write-Warning 'Viewer exited during this phase. The last phase was discarded.'; break }
        $phase = [pscustomobject]@{
            Name = $stage.Name; TransitionStartUtc = $start.ToString('o')
            SteadyStartUtc = $steadyStart.ToString('o'); EndUtc = $end.ToString('o')
        }
        $phases += $phase
        $phase | Export-Csv -LiteralPath (Join-Path $out.FullName 'phases.csv') -Append -NoTypeInformation
        Write-Host 'Recorded. Return to this terminal for the next prompt.'
        if ($stage.Name -eq 'landmarks-jump') {
            $observation = Read-Host 'Return here and enter seconds to first previously blank thumbnail, or enter cached, absent, or unknown'
            if ($observation -match '^(?:\d+(?:\.\d+)?|cached|absent|unknown)$') {
                [pscustomobject]@{ Phase = $stage.Name; FirstThumbnail = $observation } |
                    Export-Csv -LiteralPath (Join-Path $out.FullName 'thumbnail-observation.csv') -NoTypeInformation
            }
        }
    }
} finally {
    $process.Dispose()
}

if (!(Test-Path -LiteralPath $log -PathType Leaf)) {
    Write-Warning "Viewer profile was not found at $log. The phase timestamps are saved."
    return
}
if ($Mode -eq 'Offline' -and !$StockDemo -and !(Select-String -LiteralPath $log -SimpleMatch 'Places A/B fixture active:' -Quiet)) {
    Write-Warning 'The executable did not report the large offline fixture. Treat this as a stock demo unless you can verify the counts.'
}
$rows = foreach ($line in Get-Content -LiteralPath $log) {
    if ($line -notmatch '^\[([^ ]+) .*?perf summary: (.*)') { continue }
    $utc = [DateTimeOffset]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture)
    $average = $Matches[2] -replace '\| (?:max|off_cpu):[^|]*', ''
    foreach ($phase in $phases) {
        $transition = [DateTimeOffset]::Parse($phase.TransitionStartUtc)
        $steady = [DateTimeOffset]::Parse($phase.SteadyStartUtc)
        $end = [DateTimeOffset]::Parse($phase.EndUtc)
        if ($utc -lt $transition -or $utc -gt $end) { continue }
        $sample = [ordered]@{
            Phase = $phase.Name
            UTC = $utc.ToString('o')
            Window = if ($utc -ge $steady.AddSeconds(2)) { 'steady' } else { 'transition' }
        }
        foreach ($key in 'fps', 'frame', 'p95', 'max', 'ui', 'u_bars', 'u_places', 'u_inventory') {
            $sample[$key] = if ($average -match ('(?:^|[ |])' + $key + '=([0-9.]+)(?= |$)')) { $Matches[1] }
        }
        [pscustomobject]$sample
        break
    }
}
if ($rows) {
    $rows | Export-Csv -LiteralPath (Join-Path $out.FullName 'phase-samples.csv') -NoTypeInformation
} else {
    Write-Warning 'No profile samples matched the recorded phases.'
}
Write-Host "Timing markers and extracted counters are in $($out.FullName)"
Write-Host 'Close the Viewer yourself before switching builds. Keep the original Agni log private.'
