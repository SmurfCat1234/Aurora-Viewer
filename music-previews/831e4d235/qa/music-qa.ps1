# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
    [ValidateSet('list', 'menu', 'demo', 'auto')]
    [string] $Mode = 'menu',
    [string] $Case,
    [string] $Repo = (Get-Location).Path,
    [string] $Viewer,
    [switch] $DryRun
)

$ErrorActionPreference = 'Stop'
$cases = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot 'music-qa-cases.txt') |
    Where-Object { $_ -and !$_.StartsWith('#') } |
    ConvertFrom-Csv -Delimiter '|' -Header Mode, Name, Target, Hint)

$aliases = @{ youtube = 'youtube-playlist'; suno = 'suno-track'; 'soundcloud-set' = 'soundcloud-album' }

function Find-Repo([string] $Path) {
    if (!(Test-Path -LiteralPath $Path -PathType Container)) { return }
    $directory = (Get-Item -LiteralPath $Path).FullName
    while ($directory) {
        if (Test-Path -LiteralPath (Join-Path $directory 'crates/aurora-viewer/Cargo.toml') -PathType Leaf) { return $directory }
        $directory = Split-Path -Path $directory -Parent
    }
}

function Find-Viewer([string] $Root) {
    $candidates = @(Join-Path $PSScriptRoot 'aurora-viewer.exe')
    if ($Root) {
        $candidates += 'target/debug/aurora-viewer.exe', 'target/ci/aurora-viewer.exe', 'target/release/aurora-viewer.exe' |
            ForEach-Object { Join-Path $Root $_ }
    }
    foreach ($directory in @($env:ProgramFiles, $env:LOCALAPPDATA)) {
        if ($directory) {
            $candidates += Join-Path $directory 'Aurora Viewer/aurora-viewer.exe'
            $candidates += Join-Path $directory 'Aurora Viewer/App/aurora-viewer.exe'
        }
    }
    $command = Get-Command aurora-viewer.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) { $candidates += $command.Path }
    foreach ($path in $candidates) {
        if (Test-Path -LiteralPath $path -PathType Leaf) { return $path }
    }
}

function Invoke-Demo($Selection, [string] $Root, [string] $Executable) {
    $scenario = if ($Selection.Target -eq 'all') { 'music' } else { "music:$($Selection.Target)" }
    $changes = [ordered]@{
        AURORA_DEMO = '1'
        AURORA_DEMO_SOUND = '1'
        AURORA_DEMO_CONV = 'aurora:im'
        AURORA_DEMO_CONV_PREVIEWS = $scenario
        AURORA_CAPTURE = $null
        AURORA_CAPTURE_EXIT = $null
        AURORA_DEMO_PREVIEW_PLAY = $null
    }
    $arguments = @('--title', "Music QA $($Selection.Name)")
    $command = $Executable
    if (!$command) {
        $command = 'cargo'
        $arguments = @('run', '--locked', '-p', 'aurora-viewer', '--') + $arguments
    }
    Write-Host "Demo: $($Selection.Name)  [$scenario]"
    Write-Host $Selection.Hint
    if ($DryRun) {
        Write-Host "AURORA_DEMO_CONV_PREVIEWS=$scenario"
        Write-Host "$command $($arguments -join ' ')"
        return
    }

    $directory = if ($Root) { $Root } else { Split-Path -Path $Executable -Parent }
    $original = @{}
    Push-Location -LiteralPath $directory
    try {
        foreach ($key in $changes.Keys) {
            $original[$key] = [Environment]::GetEnvironmentVariable($key)
            [Environment]::SetEnvironmentVariable($key, $changes[$key])
        }
        # Piping to the host makes Windows PowerShell wait for a GUI executable.
        & $command @arguments | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Demo exited with code $LASTEXITCODE." }
    } finally {
        foreach ($key in $original.Keys) { [Environment]::SetEnvironmentVariable($key, $original[$key]) }
        Pop-Location
    }
}

function Invoke-Automated($Selection, [string] $Root) {
    Push-Location -LiteralPath $Root
    try {
        if ($Selection.Target -eq 'workspace') {
            Write-Host 'cargo test --locked --profile ci --workspace --no-fail-fast'
            if (!$DryRun) {
                & cargo test --locked --profile ci --workspace --no-fail-fast | Out-Host
                if ($LASTEXITCODE -ne 0) { throw "Workspace tests exited with code $LASTEXITCODE." }
            }
            return
        }

        foreach ($filter in ($Selection.Target -split ',')) {
            $arguments = @('test', '--locked', '--profile', 'ci', '-p', 'aurora-viewer', $filter)
            if (!$filter.EndsWith('::')) { $arguments += @('--', '--exact') }
            Write-Host "cargo $($arguments -join ' ')"
            if ($DryRun) { continue }
            $ranTests = $false
            & cargo @arguments | ForEach-Object {
                if ($_ -match '^running [1-9][0-9]* tests?$') { $ranTests = $true }
                Write-Host $_
            }
            if ($LASTEXITCODE -ne 0) { throw "Tests exited with code $LASTEXITCODE." }
            if (!$ranTests) { throw "No tests matched $filter. Use a checkout containing the music preview changes." }
        }
    } finally {
        Pop-Location
    }
}

function Invoke-Selection($Selection, [string] $Root, [string] $Executable) {
    if ($Selection.Mode -eq 'demo' -and $Executable) {
        if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) { throw 'The Viewer executable was not found.' }
        Invoke-Demo $Selection $Root (Resolve-Path -LiteralPath $Executable).ProviderPath
        return
    }
    if (!$Root) { throw 'Choose an Aurora Viewer source checkout, or pass -Viewer for a Demo.' }
    if (!$DryRun -and !(Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue)) {
        throw 'Cargo is needed for source builds and automated tests. An existing Viewer can run the Demo with -Viewer.'
    }
    if ($Selection.Mode -eq 'demo') { Invoke-Demo $Selection $Root '' }
    else { Invoke-Automated $Selection $Root }
}

if ($Mode -eq 'list') {
    $cases | ForEach-Object { '{0,-4} {1,-20} {2}' -f $_.Mode, $_.Name, $_.Hint }
    return
}

$repoPath = Find-Repo $Repo
if (!$Viewer -and $Mode -ne 'auto') {
    $Viewer = $env:AURORA_QA_VIEWER
    if (!$Viewer) { $Viewer = Find-Viewer $repoPath }
}

if ($Mode -ne 'menu') {
    if (!$Case -and $Mode -eq 'auto') { $Case = 'all' }
    if ($Mode -eq 'demo' -and $Case -and $aliases.ContainsKey($Case)) { $Case = $aliases[$Case] }
    $selected = $cases | Where-Object { $_.Mode -eq $Mode -and $_.Name -eq $Case } | Select-Object -First 1
    if (!$selected) { throw 'Unknown case. Run -Mode list to list the available cases.' }
    if ($Mode -eq 'auto' -and $Viewer) { throw 'Automated tests use -Repo without -Viewer.' }
    Invoke-Selection $selected $repoPath $Viewer
    return
}

while ($true) {
    Write-Host ""
    Write-Host 'Aurora Music QA'
    Write-Host ('{0,-28}{1}' -f 'Demo in the Viewer', 'Automated Rust tests')
    $demos = @($cases | Where-Object Mode -eq 'demo')
    $automated = @($cases | Where-Object Mode -eq 'auto')
    for ($i = 0; $i -lt [Math]::Max($demos.Count, $automated.Count); $i++) {
        $left = if ($i -lt $demos.Count) { '{0,2}  {1}' -f ($i + 1), $demos[$i].Name } else { '' }
        $right = if ($i -lt $automated.Count) { '{0,2}  {1}' -f ($demos.Count + $i + 1), $automated[$i].Name } else { '' }
        Write-Host ('{0,-28}{1}' -f $left, $right)
    }
    $answer = Read-Host 'Choose a number, or Q to quit'
    if (!$answer -or $answer.Trim() -eq 'q') { return }
    $number = 0
    if (![int]::TryParse($answer.Trim(), [ref]$number) -or $number -lt 1 -or $number -gt $cases.Count) {
        Write-Host 'Choose a number from the menu.'
        continue
    }
    $selected = $cases[$number - 1]
    if (!$repoPath -and (!$Viewer -or $selected.Mode -eq 'auto')) {
        $prompt = if ($selected.Mode -eq 'demo') { 'Viewer executable or source checkout (Enter to go back)' }
        else { 'Aurora source checkout (Enter to go back)' }
        $path = (Read-Host $prompt).Trim().Trim('"')
        if (!$path) { continue }
        $chosenRepo = Find-Repo $path
        if ($chosenRepo) { $repoPath = $chosenRepo; if (!$Viewer) { $Viewer = Find-Viewer $repoPath } }
        elseif ($selected.Mode -eq 'demo' -and (Test-Path -LiteralPath $path -PathType Leaf)) { $Viewer = $path }
        else { Write-Host 'The path does not point to a Viewer or source checkout.'; continue }
    }

    try {
        $executable = if ($selected.Mode -eq 'demo') { $Viewer }
        Invoke-Selection $selected $repoPath $executable
    } catch {
        Write-Host $_.Exception.Message
    }
}
