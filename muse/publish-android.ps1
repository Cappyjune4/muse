# Publishes muSE (new) for Android to https://apps.cappy-june.com/muse-next/ for Obtainium,
# like muse-android's publish.sh. GitHub builds and signs the APK (Actions > Android build,
# "signed"); this PC fetches it and copies it to jelly, which GitHub cannot reach.
#
#   .\muse\publish-android.ps1                     # signed build of this branch, then publish
#   .\muse\publish-android.ps1 -Run 46236079124    # publish the APK of a finished signed run
#   .\muse\publish-android.ps1 -Install            # also install it on the phone plugged in
#
# Keeps the ten newest APKs (Obtainium can hold an old link for hours); the index links only the
# newest, since Obtainium sorts links by name.
#
# muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

param(
    [string]$Run,
    [switch]$Install
)
$ErrorActionPreference = 'Stop'
$repo = 'Cappyjune4/muse'
$server = 'cappy@192.168.0.8'
$folder = '/opt/stacks/caddy/apps/muse-next'

if (-not $Run) {
    $branch = git rev-parse --abbrev-ref HEAD
    git push -q origin $branch
    gh workflow run android-build.yml --repo $repo --ref $branch -f ref=$branch -f signed=true
    Start-Sleep -Seconds 8
    $Run = gh run list --repo $repo --workflow android-build.yml --branch $branch --limit 1 --json databaseId --jq '.[0].databaseId'
    Write-Host "Building $branch on GitHub: https://github.com/$repo/actions/runs/$Run (about an hour without caches)"
    gh run watch $Run --repo $repo --exit-status --interval 60
}

$download = Join-Path $env:TEMP "muse-next-apk-$Run"
Remove-Item $download -Recurse -Force -ErrorAction SilentlyContinue
gh run download $Run --repo $repo --name muSE-android-apks --dir $download
$apk = Get-ChildItem $download -Filter '*arm64-v8a.apk' | Select-Object -First 1
if (-not $apk) { throw "The run has no arm64 APK" }

# The version the APK carries, from the workspace version the build used.
$version = (Select-String -Path (Join-Path $PSScriptRoot '..\Cargo.toml') -Pattern '^version = "([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$name = "muse-next-$version.apk"

scp -q $apk.FullName "${server}:/tmp/$name"
$publish = @"
set -euo pipefail
mkdir -p $folder
mv /tmp/$name $folder/
cd $folder
chmod 755 . && chmod 644 *.apk
ls -t muse-next-*.apk | tail -n +11 | xargs -r rm -f
f=`$(ls -t muse-next-*.apk | head -1)
{
  echo '<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width"><title>muSE (new)</title>'
  echo '<h1>muSE (new) for Android</h1><p>The muSE built on Rufin. Add this page to Obtainium to get updates.</p><ul>'
  echo "<li><a href=\"`$f\">`$f</a></li>"
  echo '</ul>'
} > index.html
chmod 644 index.html
"@
$publish -replace "`r", '' | ssh $server 'bash -s'
Write-Host "Published https://apps.cappy-june.com/muse-next/$name"

if ($Install) {
    $adb = Get-Command adb -ErrorAction SilentlyContinue
    $adb = if ($adb) { $adb.Source } else {
        Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Filter adb.exe -Recurse | Select-Object -First 1 -ExpandProperty FullName
    }
    & $adb install -r $apk.FullName
}
