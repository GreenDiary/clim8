# PowerShell script to push the migrated Rust Clim8 project to GitHub
# and trigger the GitHub Actions Windows build + release pipeline.
#
# Usage:
#   1. Extract clim8-rust-migrated.zip to a clean folder (e.g. C:\dev\clim8-rust).
#   2. Open PowerShell in that folder and run:
#        .\push-to-github.ps1
#      Or with a release tag to publish a GitHub Release automatically:
#        .\push-to-github.ps1 -ReleaseTag "v2.0.0"

param(
    [string]$RepoUrl = "https://github.com/GreenDiary/clim8.git",
    [string]$Branch = "main",
    [string]$ReleaseTag = ""
)

$ErrorActionPreference = "Stop"

if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    throw "Git is not installed or not in PATH. Install Git for Windows first."
}

if (-not (Test-Path ".git")) {
    git init -b $Branch
    git remote add origin $RepoUrl
} else {
    $currentRemote = git remote get-url origin 2>$null
    if (-not $currentRemote) {
        git remote add origin $RepoUrl
    }
}

Write-Host "Staging all migrated Rust files..." -ForegroundColor Cyan
git add -A

$status = git status --porcelain
if ($status) {
    git commit -m "Migrate Clim8 to native Rust (Win32 + Direct2D, Google Weather icons, <20 MB RAM)"
} else {
    Write-Host "Nothing new to commit." -ForegroundColor Yellow
}

Write-Host "Pushing to $RepoUrl ($Branch)..." -ForegroundColor Cyan
git push -u origin $Branch --force-with-lease

if ($ReleaseTag -ne "") {
    Write-Host "Creating and pushing release tag $ReleaseTag..." -ForegroundColor Cyan
    git tag -f $ReleaseTag
    git push origin $ReleaseTag --force
    Write-Host "GitHub Actions will now build Clim8.exe + installer and publish release $ReleaseTag." -ForegroundColor Green
} else {
    Write-Host "Pushed! Open https://github.com/GreenDiary/clim8/actions to watch the Windows build." -ForegroundColor Green
}
