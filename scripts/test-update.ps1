<#
.SYNOPSIS
Lets an installed copy of Glint update itself from a local server to the package in dist.
.DESCRIPTION
Run ./build.ps1 -Package first. The installer under test differs from the released one only in the
address it asks. The test refuses to run while Glint is installed.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$new = Join-Path $root 'dist\glint-setup.exe'
$folder = "$env:LOCALAPPDATA\Programs\Glint"
$work = Join-Path ([IO.Path]::GetTempPath()) "glint-update-$PID"
$server = 'http://localhost:47615'
$env:GLINT_HOME = "$work\home"

function Assert([bool]$condition, [string]$message) { if (!$condition) { throw $message }; "ok  $message" }
function Wait-For([scriptblock]$condition) {
    for ($i = 0; $i -lt 200 -and !(& $condition); $i++) { Start-Sleep -Milliseconds 100 }
}
# Start-Process -Wait also waits for child processes, and the engine started by the setup never ends.
function Invoke-Setup([string]$path, [string[]]$arguments) {
    $process = Start-Process $path $arguments -PassThru
    $null = $process.Handle # Without the handle the exit code is not available.
    if (!$process.WaitForExit(60000)) { throw "$path $arguments did not finish" }
    $process.ExitCode
}
function Get-Engine { @(Get-CimInstance Win32_Process -Filter "Name='glint.exe'" | Where-Object CommandLine -NotLike '*--guard*') }
function Get-Installed { (Get-FileHash "$folder\glint-setup.exe" -ErrorAction SilentlyContinue).Hash }
function Set-Release([string]$tag, [string]$digest) {
    @{
        tag_name = $tag
        assets   = @(@{ name = 'glint-setup.exe'; browser_download_url = "$server/download/glint-setup.exe"; digest = "sha256:$digest" })
    } | ConvertTo-Json -Depth 4 | Set-Content "$work\latest"
}

if (Test-Path $folder) { throw 'Glint is already installed. This test would replace it.' }
New-Item -ItemType Directory -Force $work, "$work\download" | Out-Null
Copy-Item $new "$work\download\glint-setup.exe"
$hash = (Get-FileHash $new).Hash

$env:GLINT_UPDATE_SERVER = $server
$env:GLINT_PAYLOAD = Join-Path $root 'target\x86_64-pc-windows-msvc\release'
cargo build --profile quick --locked -p glint-setup --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE) { throw 'The installer under test could not be built' }
Remove-Item Env:GLINT_UPDATE_SERVER, Env:GLINT_PAYLOAD

$job = Start-Job -ArgumentList $server, $work {
    param($server, $work)
    $listener = [Net.HttpListener]::new()
    $listener.Prefixes.Add("$server/")
    $listener.Start()
    while ($true) {
        $context = $listener.GetContext()
        $file = Join-Path $work $context.Request.Url.AbsolutePath.TrimStart('/')
        if (Test-Path $file -PathType Leaf) {
            $bytes = [IO.File]::ReadAllBytes($file)
            $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        } else { $context.Response.StatusCode = 404 }
        $context.Response.Close()
    }
}
try {
    Assert ((Invoke-Setup "$root\target\quick\glint-setup.exe" '--silent') -eq 0) 'the setup succeeds'
    Wait-For { (Get-Engine).Count -eq 1 }
    $old = Get-Installed
    $engine = (Get-Engine).ProcessId
    Assert ($old -and $old -ne $hash) 'the old version is installed and runs'
    # The first start opens the settings, and an open window postpones updates.
    Wait-For { Get-Process glint-settings -ErrorAction SilentlyContinue }
    $update = { Invoke-Setup "$folder\glint-setup.exe" '--update' }

    Assert ((& $update) -eq 0) 'a missing release is not an error'
    Set-Release 'v99.0.0' $hash
    Assert ((& $update) -eq 0 -and (Get-Installed) -eq $old) 'an open settings window postpones the update'
    Get-Process glint-settings | Stop-Process
    Wait-For { !(Get-Process glint-settings -ErrorAction SilentlyContinue) }
    Set-Release 'v0.0.0' $hash
    Assert ((& $update) -eq 0 -and (Get-Installed) -eq $old) 'an older release is ignored'
    Set-Release 'v99.0.0' ('0' * 64)
    Assert ((& $update) -eq 1 -and (Get-Installed) -eq $old) 'a wrong checksum is rejected'
    Assert ((Get-Engine).ProcessId -eq $engine) 'the engine was not interrupted'

    Set-Release 'v99.0.0' $hash
    Assert ((& $update) -eq 0) 'the update starts'
    Wait-For { (Get-Installed) -eq $hash -and (Get-Engine).Count -eq 1 -and (Get-Engine).ProcessId -ne $engine }
    Assert ((Get-Installed) -eq $hash) 'the new version is installed'
    Assert ((Get-Engine).Count -eq 1 -and (Get-Engine).ProcessId -ne $engine) 'the new engine runs'
    Assert (!(Get-Process glint-settings -ErrorAction SilentlyContinue)) 'no window opens after an update'
} finally {
    Stop-Job $job
    Remove-Job $job -Force
    if (Test-Path "$folder\glint-setup.exe") {
        $null = Invoke-Setup "$folder\glint-setup.exe" '--uninstall', '--silent', '--remove-data'
        Wait-For { !(Test-Path $folder) }
    }
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
Assert (!(Test-Path $folder)) 'uninstalling removes everything'
