# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
    [ValidateSet('list', 'demo', 'auto')]
    [string] $Mode = 'list',
    [string] $Case,
    [string] $Repo = (Get-Location).Path,
    [string] $Viewer,
    [switch] $DryRun
)

$ErrorActionPreference = 'Stop'

$demoCases = [ordered]@{
    'spotify-track'    = 'spotify-track'
    'spotify-album'    = 'spotify-album'
    'spotify-playlist' = 'spotify-playlist'
    'spotify-handoff'  = 'spotify-track'
    'apple-track'      = 'apple'
    'apple-album'      = 'apple'
    'apple-playlist'   = 'apple'
    'youtube'          = 'youtube'
    'suno'             = 'suno'
    'soundcloud-track' = 'soundcloud'
    'soundcloud-set'   = 'soundcloud'
    'switch-player'    = 'all'
}

$autoCases = [ordered]@{
    'catalog'        = @('link_preview::music::tests::')
    'spotify-uri'    = @('link_preview::music::tests::only_validated_spotify_catalog_links_produce_app_uris')
    'apple-redirect' = @('link_preview::music::tests::apple_music_metadata_redirects_stay_on_the_same_catalog_item')
    'metadata'       = @('link_preview::music::tests::public_music_cards_load_metadata_without_a_click_when_allowed')
    'scroll'         = @(
        'ui::chat::view::tests::expanding_a_music_player_reveals_it_while_following_live_chat'
        'ui::chat::view::tests::switching_music_players_collapses_an_offscreen_row_before_revealing_the_next_player'
    )
}

if ($Mode -eq 'list') {
    "Demo: $($demoCases.Keys -join ', ')"
    "Automated: all, $($autoCases.Keys -join ', ')"
    return
}

$repoPath = (Resolve-Path -LiteralPath $Repo).ProviderPath
$manifest = Join-Path $repoPath 'crates/aurora-viewer/Cargo.toml'
if (!$Viewer -and !(Test-Path -LiteralPath $manifest -PathType Leaf)) {
    throw 'Set -Repo to the Aurora Viewer source checkout, or pass an existing -Viewer for demo mode.'
}

if ($Mode -eq 'demo') {
    if (!$Case -or !$demoCases.Contains($Case)) {
        throw 'Select a demo case with -Case. Use -Mode list to see the case names.'
    }
    $scenario = $demoCases[$Case]
    $scenario = if ($scenario -eq 'all') { 'music' } else { "music:$scenario" }
    $envOverrides = [ordered]@{
        AURORA_DEMO               = '1'
        AURORA_DEMO_SOUND         = '1'
        AURORA_DEMO_CONV          = 'aurora:im'
        AURORA_DEMO_CONV_PREVIEWS = $scenario
    }
    $command = if ($Viewer) { (Resolve-Path -LiteralPath $Viewer).ProviderPath } else { 'cargo' }
    $viewerArgs = @('--title', "Music QA $Case")
    $arguments = if ($Viewer) { $viewerArgs } else { @('run', '--locked', '-p', 'aurora-viewer', '--') + $viewerArgs }
    "Demo case: $Case ($scenario)"
    "Working directory: $repoPath"
    if ($DryRun) {
        $envOverrides.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }
        "$command $($arguments -join ' ')"
        return
    }

    $start = [System.Diagnostics.ProcessStartInfo]::new($command)
    $start.WorkingDirectory = $repoPath
    $start.UseShellExecute = $false
    foreach ($argument in $arguments) {
        $start.ArgumentList.Add($argument)
    }
    foreach ($entry in $envOverrides.GetEnumerator()) {
        $start.Environment[$entry.Key] = $entry.Value
    }
    foreach ($name in @('AURORA_CAPTURE', 'AURORA_CAPTURE_EXIT', 'AURORA_DEMO_PREVIEW_PLAY')) {
        [void]$start.Environment.Remove($name)
    }
    $child = [System.Diagnostics.Process]::Start($start)
    try {
        $child.WaitForExit()
        exit $child.ExitCode
    } finally {
        $child.Dispose()
    }
}

if ($Viewer) {
    throw 'Automated tests run from the source checkout. Use -Repo without -Viewer.'
}
if (!$Case -or $Case -eq 'all') {
    $filters = @($autoCases['catalog']) + @($autoCases['scroll'])
} elseif ($autoCases.Contains($Case)) {
    $filters = $autoCases[$Case]
} else {
    throw 'Unknown automated case. Use -Mode list to see the case names.'
}

Push-Location -LiteralPath $repoPath
try {
    foreach ($filter in $filters) {
        $arguments = @('test', '--locked', '--profile', 'ci', '-p', 'aurora-viewer', $filter)
        if (!$filter.EndsWith('::')) {
            $arguments += @('--', '--exact')
        }
        "cargo $($arguments -join ' ')"
        if ($DryRun) {
            continue
        }
        $ranTests = $false
        & cargo @arguments | ForEach-Object {
            if ($_ -match '^running [1-9][0-9]* tests?$') {
                $ranTests = $true
            }
            $_
        }
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
        if (!$ranTests) {
            throw "No tests matched $filter. Check that the music-preview changes are in this checkout."
        }
    }
} finally {
    Pop-Location
}
