# Builds a release of the desktop app and lays it out as target\package\Otofu\,
# with the fonts and their licences beside the executable, so that the folder
# runs from anywhere. The executable is not signed.
# Run scripts/fetch-assets.sh first (from Git Bash or WSL).
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$fonts = Join-Path $root 'assets\fonts'
$out = Join-Path $root 'target\package\Otofu'

if (-not (Test-Path $fonts)) {
    throw "$fonts is missing; run scripts/fetch-assets.sh first"
}

cargo build --release -p otofu-app --manifest-path (Join-Path $root 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Path (Join-Path $out 'assets') | Out-Null
Copy-Item (Join-Path $root 'target\release\otofu-app.exe') $out
Copy-Item -Recurse $fonts (Join-Path $out 'assets\fonts')

Write-Output "package-windows: $out"
