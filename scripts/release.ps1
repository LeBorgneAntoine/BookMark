<#
.SYNOPSIS
    The parts of a release that are neither building nor uploading. See docs/RELEASING.md.
.DESCRIPTION
    Check     verifies that the tag, Cargo.toml and both changelogs agree.
    Manifest  writes dist/notes.md and dist/latest.json, which the application reads to
              find updates. Needs the signed installer in dist/.
#>
param(
    [Parameter(Mandatory)][ValidateSet("Check", "Manifest")][string]$Step,
    [Parameter(Mandatory)][string]$Tag
)
$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$root = Split-Path $PSScriptRoot -Parent
$utf8 = [System.Text.UTF8Encoding]::new($false)
$version = $Tag -replace "^v", ""

$cargo = [IO.File]::ReadAllText("$root/Cargo.toml", $utf8)
$declared = [regex]::Match($cargo, '(?m)^version = "([^"]+)"').Groups[1].Value
if ($declared -ne $version) { throw "The tag says $version, Cargo.toml says $declared." }

function Get-Notes([string]$File) {
    $changelog = [IO.File]::ReadAllText("$root/$File", $utf8)
    $section = [regex]::Match($changelog, "(?ms)^## $([regex]::Escape($version))\b[^\n]*\n(.*?)(?=^## |\z)")
    $found = $section.Groups[1].Value.Trim()
    if (-not $found) { throw "$File has no notes for $version." }
    $found
}
$notes = Get-Notes "CHANGELOG.md"
# Shown inside the application to those who use it in French.
$null = Get-Notes "CHANGELOG.fr.md"

if ($Step -eq "Check") {
    Write-Output "Version $version is ready to build."
    return
}

$installer = @(Get-ChildItem "$root/dist" -Filter "*_${version}_*-setup.exe")
if ($installer.Count -ne 1) { throw "Expected one installer for $version in dist/, found $($installer.Count)." }
$installer = $installer[0]
$signature = [IO.File]::ReadAllText("$($installer.FullName).sig", $utf8).Trim()

$repository = [regex]::Match($cargo, '(?m)^repository = "([^"]+)"').Groups[1].Value
$manifest = [ordered]@{
    version   = $version
    notes     = $notes
    url       = "$repository/releases/download/v$version/$($installer.Name)"
    signature = $signature
}
[IO.File]::WriteAllText("$root/dist/notes.md", "$notes`n", $utf8)
[IO.File]::WriteAllText("$root/dist/latest.json", ($manifest | ConvertTo-Json), $utf8)
Write-Output "Wrote the manifest for $($installer.Name)."
