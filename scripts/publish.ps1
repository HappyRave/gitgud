param(
    [Parameter(Mandatory = $true)][string]$Version,
    # Build and write the release notes, but create no GitHub release.
    [switch]$NoPublish,
    # Publish files an earlier -NoPublish run built (CI builds and publishes in separate jobs).
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent $PSScriptRoot
$repo = "HappyRave/gitgud"
$tag = "v$Version"
$utf8 = [Text.UTF8Encoding]::new($false)

function Invoke-Native([string]$what, [scriptblock]$run) {
    Write-Host "== $what"
    & $run
    if ($LASTEXITCODE -ne 0) {
        throw "$what failed (exit $LASTEXITCODE)"
    }
}

Push-Location $repoRoot
try {
    $current = [string](Get-Content -Raw "src-tauri/tauri.conf.json" | ConvertFrom-Json).version
    if ($current -ne $Version) {
        throw "tauri.conf.json holds $current, not $Version"
    }

    # -- Notes from the annotated tag: first paragraph is the summary, the rest "What's new"
    $summary = ""
    $tagChanges = ""
    $hasTag = [bool](git tag --list $tag)
    if ($hasTag -and (git cat-file -t "refs/tags/$tag") -eq "tag") {
        $message = ((git tag -l --format='%(contents)' $tag) -join "`n").Trim()
        $parts = $message -split "\r?\n\s*\r?\n", 2
        $summary = $parts[0].Trim()
        if ($parts.Count -gt 1) {
            $tagChanges = $parts[1].Trim()
        }
    }
    if (-not $NoPublish -and -not $summary) {
        throw "Tag $tag has no message; release.ps1 writes the summary there"
    }
    $base = if ($hasTag) { "$tag^" } else { "HEAD" }
    $previousTag = git describe --tags --abbrev=0 --match "v*" $base 2>$null
    $global:LASTEXITCODE = 0

    # -- Build
    if (-not $SkipBuild) {
        Invoke-Native "installer + latest.json" {
            powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "package.ps1") -Notes $summary
        }
        Invoke-Native "portable" {
            powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "package-portable.ps1") -SkipBuild
        }
    }
    $nsis = Join-Path $repoRoot "target\release\bundle\nsis"
    $portable = Join-Path $repoRoot "target\release\bundle\portable"
    $setup = Join-Path $nsis "gitgud_${Version}_x64-setup.exe"
    $assets = @(
        @{ Path = $setup; About = "Per-user installer (``gitgud`` + ``gitgud-cli`` on user ``PATH`` + bundled MinGit & git-lfs fallback). **Updates itself.**" },
        @{ Path = (Join-Path $portable "gitgud_${Version}_x64-portable.zip"); About = "Portable folder with bundled MinGit & git-lfs; extract and run. Tells you about updates and links here." },
        @{ Path = (Join-Path $portable "gitgud_${Version}_x64.exe"); About = "Standalone executable (needs system Git ``>= 2.45.2`` on ``PATH``)" }
    )
    $extra = @("$setup.sig", (Join-Path $nsis "latest.json"))
    foreach ($a in @($assets.Path) + $extra) {
        if (-not (Test-Path $a)) {
            throw "Missing release file $a"
        }
    }

    # -- Release notes
    $rows = foreach ($a in $assets) {
        $item = Get-Item $a.Path
        $hash = (Get-FileHash $a.Path -Algorithm SHA256).Hash.ToLowerInvariant()
        "| ``$($item.Name)`` | $($item.Length.ToString('N0', [Globalization.CultureInfo]::InvariantCulture)) B | $($a.About) | ``$hash`` |"
    }
    if ($tagChanges) {
        $changes = $tagChanges
    } elseif ($previousTag) {
        $changes = (git log --reverse --format="- %s" "$previousTag..$base" | Where-Object { $_ -notmatch '^- Release v' }) -join "`n"
    } else {
        $changes = "- First release."
    }
    $body = @"
# gitgud v$Version

$summary

## Downloads (Windows x64)

| Package | Size | Contents & Notes | SHA-256 |
| --- | ---: | --- | --- |
$($rows -join "`n")

``latest.json`` and ``gitgud_${Version}_x64-setup.exe.sig`` are the in-app updater's manifest and signature.

## What's New Since $(if ($previousTag) { $previousTag } else { "the start" })

$changes

## Verification

Built by GitHub Actions after ``cargo fmt`` / ``clippy -D warnings`` / ``cargo nextest run --workspace``, ``svelte-check`` and ``vitest run`` passed.

The executables are not Authenticode-signed (Windows SmartScreen prompt expected on first launch).
"@
    $bodyPath = Join-Path $nsis "release-notes.md"
    [IO.File]::WriteAllText($bodyPath, $body, $utf8)
    Write-Host "Wrote $bodyPath"
    if ($NoPublish) {
        return
    }

    # -- Publish
    Invoke-Native "gh release create" {
        gh release create $tag -R $repo --verify-tag --title "gitgud v$Version" --latest `
            --notes-file $bodyPath @(@($assets.Path) + $extra)
    }

    # -- Verify what installed copies will see
    $served = ""
    for ($i = 0; $i -lt 6 -and $served -ne $Version; $i++) {
        if ($i -gt 0) {
            Start-Sleep -Seconds 10
        }
        try {
            $served = [string](Invoke-RestMethod "https://github.com/$repo/releases/latest/download/latest.json").version
        } catch {
            Write-Host "Update endpoint not ready: $($_.Exception.Message)"
        }
    }
    if ($served -ne $Version) {
        throw "The update endpoint serves '$served', not $Version"
    }
    Write-Host "Released ${tag}: https://github.com/$repo/releases/tag/$tag"
} finally {
    Pop-Location
}
