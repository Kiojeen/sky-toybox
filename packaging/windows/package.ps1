# Makes the installer and the archive from a finished build. Needs Inno Setup 6.
#
#     packaging\windows\package.ps1 target\release\sky-toybox.exe LICENCES.txt dist
param([string]$Program, [string]$Licences, [string]$Dist)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path

$about = (Get-Item $Program).VersionInfo
$version = $about.ProductVersion
if ($about.ProductName -ne 'Sky Toybox' -or -not $version) { throw 'The program has no icon and version in it: see build.rs' }

New-Item -ItemType Directory -Force $Dist | Out-Null
$out = (Resolve-Path $Dist).Path
$name = "sky-toybox-$version-windows"
$files = "$root\target\package-$([guid]::NewGuid())\$name"
New-Item -ItemType Directory $files | Out-Null
Copy-Item $Program, "$root\THIRD-PARTY.md", $Licences $files
Copy-Item "$root\LICENSE" "$files\LICENSE.txt"
Compress-Archive $files "$out\$name.zip" -Force

$setup = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
& $setup /Q "/DVersion=$version" "/DFiles=$files" "/O$out" "$PSScriptRoot\sky-toybox.iss"
if ($LASTEXITCODE) { throw 'The installer was not made' }
