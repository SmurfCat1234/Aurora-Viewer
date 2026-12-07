# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
    [ValidateSet('list', 'menu', 'demo', 'auto')]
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
    'spotify-web'      = 'spotify-track'
    'apple-track'      = 'apple'
    'apple-album'      = 'apple'
    'apple-playlist'   = 'apple'
    'youtube'          = 'youtube'
    'suno'             = 'suno'
    'soundcloud-track' = 'soundcloud'
    'soundcloud-set'   = 'soundcloud'
    'switch-player'    = 'all'
    'preview-privacy'  = 'all'
    'provider-consent' = 'apple'
}

$autoCases = [ordered]@{
    'catalog'        = @('link_preview::music::tests::')
    'spotify-web'    = @('link_preview::music::tests::spotify_music_embed_clicks_open_only_canonical_catalog_pages')
    'apple-catalog'  = @('link_preview::music::tests::apple_music_metadata_uses_the_public_catalog_item')
    'privacy'        = @('link_preview::music::tests::music_cards_follow_the_normal_link_trust_policy')
    'scroll'         = @(
        'ui::chat::view::tests::expanding_a_music_player_reveals_it_while_following_live_chat'
        'ui::chat::view::tests::switching_music_players_collapses_an_offscreen_row_before_revealing_the_next_player'
    )
    'details'        = @('ui::chat::previews::tests::music_details_open_without_starting_the_player')
    'provider-consent' = @('link_preview::music::tests::remembered_music_details_are_limited_to_the_approved_provider')
    'collections'      = @('link_preview::music::tests::music_collections_follow_provider_consent_and_use_provider_players')
}

if ($Mode -eq 'list') {
    "Demo: $($demoCases.Keys -join ', ')"
    "Automated: all, $($autoCases.Keys -join ', ')"
    return
}

if ($Mode -eq 'menu') {
    $demoNames = @($demoCases.Keys)
    $autoNames = @('all') + @($autoCases.Keys)
    $choices = @(
        foreach ($name in $demoNames) { @{ Mode = 'demo'; Case = $name } }
        foreach ($name in $autoNames) { @{ Mode = 'auto'; Case = $name } }
    )
    while ($true) {
        Write-Host 'Aurora Music QA'
        for ($i = 0; $i -lt $choices.Count; $i++) {
            Write-Host ('{0,2}  {1,-4}  {2}' -f ($i + 1), $choices[$i].Mode, $choices[$i].Case)
        }
        $answer = (Read-Host 'Enter a test number, or Q to quit').Trim()
        if ($answer -eq 'q') { return }
        $number = 0
        if (![int]::TryParse($answer, [ref]$number) -or $number -lt 1 -or $number -gt $choices.Count) {
            Write-Host 'Choose a number from the menu.'
            continue
        }

        $selected = $choices[$number - 1]
        $hasCheckout = Test-Path -LiteralPath (Join-Path $Repo 'crates/aurora-viewer/Cargo.toml') -PathType Leaf
        if (!$hasCheckout -and (!$Viewer -or $selected.Mode -eq 'auto')) {
            $prompt = if ($selected.Mode -eq 'demo') {
                'Enter an Aurora executable or source checkout path, or press Enter to go back'
            } else {
                'Enter the Aurora source checkout path, or press Enter to go back'
            }
            $path = (Read-Host $prompt).Trim().Trim('"')
            if (!$path) { continue }
            if (Test-Path -LiteralPath $path -PathType Container) {
                $Repo = $path
            } elseif ($selected.Mode -eq 'demo' -and (Test-Path -LiteralPath $path -PathType Leaf)) {
                $Viewer = $path
            } else {
                Write-Host 'The path does not point to a usable checkout or executable for this case.'
                continue
            }
        }
        $selected.Repo = $Repo
        $selected.DryRun = $DryRun
        if ($Viewer -and $selected.Mode -eq 'demo') { $selected.Viewer = $Viewer }
        try {
            & $PSCommandPath @selected
            if ($LASTEXITCODE -gt 0) { Write-Host "Test exited with code $LASTEXITCODE." }
        } catch {
            Write-Host $_.Exception.Message
        }
    }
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
    $filters = @($autoCases['catalog']) + @($autoCases['scroll']) + @($autoCases['details'])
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
