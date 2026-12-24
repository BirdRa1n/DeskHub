# Builds the Windows installer into target\installer. Needs Inno Setup 6.
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$out = Join-Path $root 'target\installer'
Push-Location $root
try {
    $iscc = @(
        (Get-Command iscc -ErrorAction SilentlyContinue).Source
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 was not found. See https://jrsoftware.org/isinfo.php' }

    if (-not $SkipBuild) {
        cargo build --release --workspace --locked
        if ($LASTEXITCODE) { throw 'the build failed' }
    }
    New-Item -ItemType Directory -Force $out | Out-Null

    # The licenses of the crates inside the executables ask for a copy of their text.
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    $used = cargo tree --workspace --edges normal --target x86_64-pc-windows-msvc --prefix none --format '{p}' --locked |
        ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
    $texts = @{}
    $without = @()
    foreach ($crate in $metadata.packages | Where-Object { $_.source -and $used -contains "$($_.name) v$($_.version)" }) {
        $title = "$($crate.name) $($crate.version) ($($crate.license))"
        $files = Get-ChildItem (Split-Path $crate.manifest_path) -File |
            Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)'
        if (-not $files) { $without += "$title $($crate.repository)" }
        foreach ($file in $files) {
            $text = [IO.File]::ReadAllText($file.FullName).Replace("`r`n", "`n").Trim()
            if (-not $texts.ContainsKey($text)) { $texts[$text] = @() }
            $texts[$text] += $title
        }
    }
    $line = '-' * 80
    $notices = @('This program contains the following libraries.', '')
    if ($without) { $notices += @('Published without a license file:') + ($without | Sort-Object) + '' }
    foreach ($entry in $texts.GetEnumerator() | Sort-Object { ($_.Value | Sort-Object)[0] }) {
        $notices += @($line) + ($entry.Value | Sort-Object -Unique) + @($line, $entry.Key, '')
    }
    $noticesFile = Join-Path $out 'THIRD-PARTY.txt'
    [IO.File]::WriteAllText($noticesFile, (($notices -join "`n").Replace("`n", "`r`n")))

    $art = Join-Path $out 'art'
    & "$PSScriptRoot\installer-art.ps1" -Out $art

    # The name lives only in branding.rs.
    $branding = Get-Content crates\hub-core\src\branding.rs -Raw
    $constant = { param($name) [regex]::Match($branding, "$name`: &str = `"([^`"]+)`"").Groups[1].Value }
    $version = ($metadata.packages | Where-Object name -eq 'hub-agent').version
    & $iscc /Qp "/O$out" "/DAppName=$(& $constant 'APP_NAME')" "/DDataName=$(& $constant 'APP_ID')" `
        "/DAppVersion=$version" "/DSource=$root\target\release" "/DNotices=$noticesFile" "/DArt=$art" installer\hub.iss
    if ($LASTEXITCODE) { throw 'Inno Setup failed' }
    Get-ChildItem $out -Filter '*-setup.exe' | ForEach-Object {
        '{0}  {1:N1} MB  SHA-256 {2}' -f $_.FullName, ($_.Length / 1MB), (Get-FileHash $_.FullName).Hash
    }
}
finally { Pop-Location }
