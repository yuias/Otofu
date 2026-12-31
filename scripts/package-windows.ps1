# Builds a release of the desktop app and lays it out as target\package\Otofu\,
# with the command line, the fonts, the documentation and all licence texts
# beside the executable, so that the folder runs from anywhere with the Visual C++
# runtime. Beside it goes a zip of the folder, named after the version. The
# executables are not signed.
# Run scripts/fetch-assets.sh first (from Git Bash or WSL).
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$fonts = Join-Path $root 'assets\fonts'
$package = Join-Path $root 'target\package'
$out = Join-Path $package 'Otofu'

if (-not (Test-Path $fonts)) {
    throw "$fonts is missing; run scripts/fetch-assets.sh first"
}

cargo build --release --locked -p otofu-app -p otofu-cli --features 'otofu-app/musx,otofu-cli/musx' --manifest-path (Join-Path $root 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.*)"$' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$archive = Join-Path $package "Otofu-$version-windows-x64.zip"

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Path (Join-Path $out 'assets') | Out-Null
Copy-Item (Join-Path $root 'target\release\otofu-app.exe') $out
Copy-Item (Join-Path $root 'target\release\otofu.exe') $out
Copy-Item (Join-Path $root 'LICENSE') $out
Copy-Item (Join-Path $root 'README.md') $out
Copy-Item -Recurse (Join-Path $root 'docs') $out
python (Join-Path $root 'packaging/third_party_notices.py') x86_64-pc-windows-msvc (Join-Path $out 'THIRD-PARTY-NOTICES.txt')
if ($LASTEXITCODE -ne 0) { throw 'third_party_notices.py failed' }
Copy-Item -Recurse $fonts (Join-Path $out 'assets\fonts')

Compress-Archive -Path $out -DestinationPath $archive -Force

Write-Output "package-windows: $out"
Write-Output "package-windows: $archive"
