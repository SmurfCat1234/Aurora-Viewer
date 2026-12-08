param(
    [string]$Viewer = $env:AURORA_VIEWER,
    [string]$Source = $env:AURORA_SOURCE,
    [string]$CaseId,
    [ValidateSet('media', 'preview-ui', 'maturity', 'trust', 'all')][string]$Test,
    [switch]$Offline,
    [switch]$List,
    [switch]$Quick
)

$ErrorActionPreference = 'Stop'
$catalog = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot 'cases.json') -Raw | ConvertFrom-Json)
foreach ($item in $catalog) {
    $uri = $null
    if ($item.Id -notmatch '^[a-z0-9-]+$' -or !$item.Title -or !$item.Expected -or
        ![Uri]::TryCreate($item.Url, [UriKind]::Absolute, [ref]$uri) -or $uri.Scheme -ne 'https' -or
        $uri.HostNameType -ne 'Dns' -or $uri.UserInfo -or !$uri.IsDefaultPort) {
        throw "Invalid public case: $($item.Id)"
    }
}
if ($catalog.Count -ne @($catalog.Id | Sort-Object -Unique).Count) { throw 'Duplicate media case ID.' }
if ($Quick) {
    $quickIds = @('streamable', 'imgur', 'reddit-text', 'giphy', 'tiktok')
    $catalog = @($quickIds | ForEach-Object {
        $id = $_
        $catalog | Where-Object Id -eq $id
    })
    if ($catalog.Count -ne $quickIds.Count) { throw 'The quick QA list is incomplete.' }
}
if ($List) { $catalog | Format-Table Id, Title, Group -AutoSize; return }

$suites = [ordered]@{
    'media' = 'link_preview::'
    'preview-ui' = 'ui::chat::previews::'
    'maturity' = 'world::maturity::'
    'trust' = 'link_trust::'
}

function Invoke-Regression([string]$Suite) {
    if (!$Source -or !(Test-Path -LiteralPath (Join-Path $Source 'crates/aurora-viewer/Cargo.toml') -PathType Leaf)) {
        throw 'Pass -Source with the Aurora source checkout for this test suite.'
    }
    Push-Location -LiteralPath $Source
    try {
        foreach ($name in $(if ($Suite -eq 'all') { $suites.Keys } else { $Suite })) {
            $arguments = @('test', '--locked')
            if ($Offline) { $arguments += '--offline' }
            $arguments += @('-p', 'aurora-viewer', $suites[$name])
            & cargo @arguments
            if ($LASTEXITCODE) { throw "The $name test suite failed ($LASTEXITCODE)." }
        }
    } finally { Pop-Location }
}

function Find-Viewer {
    $binary = if ($IsWindows) { 'aurora-viewer.exe' } else { 'aurora-viewer' }
    if ($Viewer) {
        $path = (Resolve-Path -LiteralPath $Viewer).Path
        if (Test-Path -LiteralPath $path -PathType Leaf) { return $path }
        if ($IsMacOS -and $path.EndsWith('.app')) {
            $name = & /usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' (Join-Path $path 'Contents/Info.plist')
            if ($LASTEXITCODE -eq 0 -and $name) {
                $exe = Join-Path $path "Contents/MacOS/$name"
                if (Test-Path -LiteralPath $exe -PathType Leaf) { return $exe }
            }
        }
        throw 'Pass -Viewer with an Aurora executable or macOS app bundle.'
    }
    if ($Source) {
        foreach ($profile in @('debug', 'release')) {
            $path = Join-Path $Source "target/$profile/$binary"
            if (Test-Path -LiteralPath $path -PathType Leaf) { return (Resolve-Path -LiteralPath $path).Path }
        }
    }
    $command = Get-Command $binary -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) { return $command.Source }
    throw 'Pass -Viewer with the PR build, put it on PATH, or pass its built source checkout using -Source.'
}

function Start-Demo($Case) {
    $exe = Find-Viewer
    Write-Host "`n$($Case.Title)"
    Write-Host $Case.Url
    Write-Host $Case.Expected
    Write-Host 'Use Show if the Viewer asks for a preview. Close this demo Viewer to return.'

    $launch = [Diagnostics.ProcessStartInfo]::new($exe)
    $launch.UseShellExecute = $false
    $launch.WorkingDirectory = if ($Source) { (Resolve-Path -LiteralPath $Source).Path } else { Split-Path -Parent $exe }
    foreach ($variable in @('AURORA_CAPTURE', 'AURORA_CAPTURE_EXIT', 'AURORA_CAPTURE_FRAMES', 'AURORA_DEMO_POINTER', 'AURORA_DEMO_PREVIEW_PLAY')) {
        $null = $launch.Environment.Remove($variable)
    }
    $launch.Environment['AURORA_DEMO'] = '1'
    $launch.Environment['AURORA_DEMO_SOUND'] = '1'
    $launch.Environment['AURORA_DEMO_CONV'] = 'aurora:im'
    $launch.Environment['AURORA_DEMO_CONV_PREVIEWS'] = "hosted:url:$($Case.Url)"
    $launch.ArgumentList.Add('--title')
    $launch.ArgumentList.Add("Chat media QA - $($Case.Id)")
    $process = [Diagnostics.Process]::Start($launch)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "The Viewer exited with code $($process.ExitCode)." }
    } finally { $process.Dispose() }
}

if ($Test -and $CaseId) { throw 'Choose either a suite (-Test) or a demo sample (-CaseId).' }
if ($Offline -and $CaseId) { throw 'Public demo samples require the provider. Use -Offline -Test media for fixture-based checks.' }
if ($Offline -or $Test) { Invoke-Regression $(if ($Test) { $Test } else { 'all' }); return }
if ($CaseId) {
    $case = $catalog | Where-Object Id -eq $CaseId | Select-Object -First 1
    if (!$case) { throw "Unknown case '$CaseId'. Use -List to see the case IDs." }
    Start-Demo $case
    return
}

while ($true) {
    Write-Host "`nAurora Conversations media QA"
    for ($i = 0; $i -lt $catalog.Count; $i++) { Write-Host ('{0,2}. {1}' -f ($i + 1), $catalog[$i].Title) }
    Write-Host 'Enter a sample number or ID, T for Rust tests, or Q to quit.'
    $selection = Read-Host 'Case'
    if ($selection -in @('', 'q')) { break }
    try {
        if ($selection -eq 't') {
            $suite = Read-Host 'Suite (media, preview-ui, maturity, trust, all)'
            if ($suite -ne 'all' -and $suite -notin $suites.Keys) { throw 'Unknown test suite.' }
            Invoke-Regression $suite
            continue
        }
        $number = 0
        $case = if ([int]::TryParse($selection, [ref]$number) -and $number -in 1..$catalog.Count) {
            $catalog[$number - 1]
        } else { $catalog | Where-Object Id -eq $selection | Select-Object -First 1 }
        if (!$case) { throw 'Choose a displayed number or case ID.' }
        Start-Demo $case
    } catch { Write-Host $_.Exception.Message -ForegroundColor Red }
}
