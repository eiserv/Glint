<#
.SYNOPSIS
Checks, tests and packages Glint. Requires Rust and the Visual Studio C++ Build Tools with a Windows SDK.
.PARAMETER Package
Also builds the optimized programs and the installer into dist.
.PARAMETER SkipChecks
Packages without running formatting, lints and tests.
#>
param([switch]$Package, [switch]$SkipChecks)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# PowerShell drops an unquoted -- from the arguments of a function.
function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE) { throw "cargo $($args -join ' ') failed" }
}

if (!$SkipChecks) {
    Invoke-Cargo fmt --all --check
    Invoke-Cargo clippy --workspace --all-targets --locked '--' -D warnings
    Invoke-Cargo test --workspace --locked
}

if ($Package) {
    # No dependency on the Visual C++ redistributable.
    $env:RUSTFLAGS = '-C target-feature=+crt-static -C control-flow-guard'
    $target = 'x86_64-pc-windows-msvc'
    $out = Join-Path $PSScriptRoot "target\$target\release"
    Invoke-Cargo build --release --locked --target $target -p glint -p glint-settings
    $env:GLINT_PAYLOAD = $out
    try { Invoke-Cargo build --release --locked --target $target -p glint-setup }
    finally { Remove-Item Env:GLINT_PAYLOAD, Env:RUSTFLAGS }

    $dist = New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot 'dist')
    Copy-Item "$out\glint-setup.exe" "$dist\glint-setup.exe" -Force
    Compress-Archive -Force -DestinationPath "$dist\glint-portable.zip" -Path "$out\glint.exe", "$out\glint-settings.exe", LICENSE, THIRD-PARTY-LICENSES.md
    Get-ChildItem $dist -File | Where-Object Name -ne 'SHA256SUMS.txt' | ForEach-Object {
        "$((Get-FileHash $_.FullName).Hash.ToLower())  $($_.Name)"
    } | Set-Content "$dist\SHA256SUMS.txt"
    Get-ChildItem $dist | Select-Object Name, @{ n = 'KB'; e = { [math]::Round($_.Length / 1KB) } } | Format-Table -AutoSize
}
