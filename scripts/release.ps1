param(
    [Parameter(Mandatory = $true)][string]$Version,
    # Short summary shown in the in-app update popup and at the top of the release.
    [Parameter(Mandatory = $true)][string]$Notes,
    # Markdown for the release's "What's new" section; defaults to the commit subjects since the last release.
    [string]$ChangesFile = "",
    [switch]$SkipChecks,
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent $PSScriptRoot
$repo = "HappyRave/gitgud"
$utf8 = [Text.UTF8Encoding]::new($false)
$versionFiles = @(
    "package.json",
    "src-tauri/tauri.conf.json",
    "src-tauri/Cargo.toml",
    "crates/gitgud-core/Cargo.toml",
    "crates/gitgud-cli/Cargo.toml"
)

function Invoke-Native([string]$what, [scriptblock]$run) {
    Write-Host "== $what"
    & $run
    if ($LASTEXITCODE -ne 0) {
        throw "$what failed (exit $LASTEXITCODE)"
    }
}

function Read-Text([string]$path) {
    return [IO.File]::ReadAllText((Join-Path $repoRoot $path))
}

Push-Location $repoRoot
$bumped = $false
try {
    # -- Preflight
    if ($Version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Version must look like 1.2.3, got '$Version'"
    }
    $current = [string](Read-Text "src-tauri/tauri.conf.json" | ConvertFrom-Json).version
    if ([version]$Version -le [version]$current) {
        throw "Version $Version is not newer than the current $current"
    }
    if ($Notes -match "\r?\n\s*\r?\n") {
        throw "Notes must be one paragraph; put the rest in -ChangesFile"
    }
    if ($ChangesFile -and -not (Test-Path $ChangesFile)) {
        throw "No changes file at $ChangesFile"
    }
    $branch = git rev-parse --abbrev-ref HEAD
    if ($branch -ne "main") {
        throw "Release from main, not '$branch'"
    }
    if (git status --porcelain) {
        throw "The working tree isn't clean; commit or stash first"
    }
    Invoke-Native "git fetch" { git fetch --quiet --tags origin }
    if ((git rev-parse HEAD) -ne (git rev-parse origin/main)) {
        throw "main isn't in sync with origin/main; pull or push first"
    }
    if (git tag --list "v$Version") {
        throw "Tag v$Version already exists"
    }
    foreach ($file in $versionFiles) {
        if ((Read-Text $file) -notmatch "(?m)^\s*`"?version`"?\s*[:=]\s*`"$([regex]::Escape($current))`"") {
            throw "$file doesn't hold version $current"
        }
    }
    Write-Host "Preparing release $current -> $Version (tag v$Version)"
    if ($DryRun) {
        Write-Host "Dry run: preflight passed, nothing changed."
        return
    }

    # -- Checks (the Release workflow runs them again before building)
    if (-not $SkipChecks) {
        Invoke-Native "cargo fmt" { cargo fmt --all --check }
        Invoke-Native "cargo clippy" { cargo clippy --workspace --all-targets -- -D warnings }
        Invoke-Native "cargo test" { cargo test --workspace }
        Invoke-Native "svelte-check" { pnpm check }
        Invoke-Native "vitest" { pnpm vitest run }
    }

    # -- Bump (only the first version line of each file: the package's own)
    foreach ($file in $versionFiles) {
        $text = Read-Text $file
        $pattern = "(?m)^(\s*`"?version`"?\s*[:=]\s*`")$([regex]::Escape($current))`""
        $text = ([regex]$pattern).Replace($text, "`${1}$Version`"", 1)
        [IO.File]::WriteAllText((Join-Path $repoRoot $file), $text, $utf8)
    }
    $bumped = $true
    Invoke-Native "cargo update (workspace versions)" { cargo update --workspace --quiet }

    # -- Commit, tag, push (.github/workflows/release.yml builds and publishes on v* tags)
    Invoke-Native "git commit" { git add -- $versionFiles Cargo.lock; git commit --quiet -m "Release v$Version" }
    $bumped = $false
    $message = $Notes.Trim()
    if ($ChangesFile) {
        $message += "`n`n" + [IO.File]::ReadAllText((Resolve-Path $ChangesFile)).Trim()
    }
    $messagePath = Join-Path ([IO.Path]::GetTempPath()) "gitgud-tag-v$Version.txt"
    [IO.File]::WriteAllText($messagePath, $message, $utf8)
    try {
        Invoke-Native "git tag" { git tag -a "v$Version" --cleanup=verbatim -F $messagePath }
    } finally {
        Remove-Item $messagePath
    }
    Invoke-Native "git push" { git push --quiet --atomic origin main "v$Version" }
    Write-Host "Pushed v$Version. Watch the Release workflow at https://github.com/$repo/actions/workflows/release.yml"
} catch {
    if ($bumped) {
        Write-Host "Restoring the version files after the failure."
        git checkout -- $versionFiles Cargo.lock
    }
    throw
} finally {
    Pop-Location
}
