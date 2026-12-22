# Spine. Copyright (c) 2026 Red CodeK, part of Spine. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
# Looks at the published releases and, when there is a newer one, downloads its installer and runs it quietly.
# The download must match the SHA-256 GitHub publishes for it.  Nothing about this PC is sent.
#   update.ps1 -Current 0.4.0              check and update (unless "auto_update": false in config.json)
#   update.ps1 -Current 0.4.0 -CheckOnly   only say what it would do
#   update.ps1 -Current 0.4.0 -DownloadOnly  download and check the installer, but do not run it
param([Parameter(Mandatory)][string]$Current, [switch]$CheckOnly, [switch]$Manual, [switch]$DownloadOnly)
$ErrorActionPreference = 'Stop'
$repo = 'na7mur/spine'
$data = if ($env:SPINE_DATA) { $env:SPINE_DATA } else { Join-Path $env:LOCALAPPDATA 'Spine' }
function Say($text) {
    $text
    New-Item -ItemType Directory -Force $data | Out-Null
    Set-Content (Join-Path $data 'update.log') "$(Get-Date -Format 's') $text" -Encoding utf8
}
# "v0.9.1", "0.9.1-rc1", "v1.0": the numbers in front.  A tag that is not a version at all gives $null.
function Read-Version($tag) {
    if ("$tag" -match '^\s*v?(\d+(?:\.\d+){1,3})') { return [version]$Matches[1] }
    return $null
}
# Installers already used (this version or older) are not kept: one is left behind per update otherwise.
function Remove-UsedInstallers($folder, $current) {
    Get-ChildItem $folder -Filter 'Spine-Setup-*.exe' -ErrorAction SilentlyContinue | ForEach-Object {
        $v = Read-Version ($_.BaseName -replace '^Spine-Setup-', '')
        if ($v -and $v -le $current) { Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue }
    }
}
# Plain words for the usual reasons a check cannot be made.
function Explain($err) {
    $code = 0
    try { $code = [int]$err.Exception.Response.StatusCode } catch { }
    if ($code -eq 403 -or $code -eq 429) { return 'GitHub is limiting how often Spine may look (shared network?). It will try again later.' }
    if ($code -ge 500) { return 'GitHub did not answer. It will try again later.' }
    if ($err.Exception -is [System.Net.WebException] -or $err.Exception.Message -match 'remote name|connect|resolve|timed out|No such host') {
        return 'Could not reach GitHub. Check the internet connection; Spine will try again later.'
    }
    return $err.Exception.Message
}
if ($MyInvocation.InvocationName -eq '.') { return }
try {
    $config = Join-Path $data 'config.json'
    if (-not $Manual -and (Test-Path $config) -and (Get-Content $config -Raw | ConvertFrom-Json).auto_update -eq $false) { return }
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $release = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'Spine' } -TimeoutSec 30
    $latest = Read-Version $release.tag_name
    if (-not $latest) { Say "The newest release is called '$($release.tag_name)', which is not a version number; not updating."; return }
    Remove-UsedInstallers (Join-Path $data 'update') ([version]$Current)
    if ($latest -le [version]$Current) { Say "Up to date. You have $Current, the latest published is $latest."; return }
    $asset = $release.assets | Where-Object name -eq 'Spine-Setup.exe' | Select-Object -First 1
    if (-not $asset -or $asset.digest -notmatch '^sha256:[0-9a-f]{64}$' -or
        -not $asset.browser_download_url.StartsWith('https://github.com/na7mur/')) {
        Say "Version $latest has no verifiable installer; not updating."; return
    }
    # Only saying so: nothing is downloaded until the user agrees.
    if ($CheckOnly) { Say "Version $latest is available."; return }
    $file = Join-Path $data "update\Spine-Setup-$latest.exe"
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    $ProgressPreference = 'SilentlyContinue'
    # Not Get-FileHash: started from a PowerShell 7 window, Windows PowerShell cannot find that command.
    function Hash-Of($path) {
        $stream = [IO.File]::OpenRead($path)
        try { return [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($stream)).Replace('-', '') }
        finally { $stream.Dispose() }
    }
    # Already downloaded by an earlier -DownloadOnly and still the right file: no second download.
    if (-not ((Test-Path $file) -and (Hash-Of $file) -eq $asset.digest.Substring(7))) {
        Invoke-WebRequest $asset.browser_download_url -OutFile $file -UseBasicParsing -TimeoutSec 300
    }
    $hash = Hash-Of $file
    if ($hash -ne $asset.digest.Substring(7)) {
        Remove-Item $file
        Say "The download of $latest did not match its published hash; not installed."; return
    }
    # Only ever run Spine's installer: never an uninstaller or anything else, whatever the download is called.
    $info = (Get-Item $file).VersionInfo
    if ($info.ProductName.Trim() -ne 'Spine' -or $info.FileDescription.Trim() -notin 'Spine Setup', 'Spine') {
        Remove-Item $file
        Say "The download of $latest is not Spine's installer; not run."; return
    }
    if ($DownloadOnly) { Say "Version $latest is downloaded and checked."; return }
    Say "Updating $Current to $latest."
    Start-Process $file -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-'
} catch {
    Say "Could not check for updates: $(Explain $_)"
}
