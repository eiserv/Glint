<#
.SYNOPSIS
Installs, updates and removes Glint for the current user and checks what is left behind.
#>
param([string]$Setup = "$PSScriptRoot\..\dist\glint-setup.exe")
$ErrorActionPreference = 'Stop'
$folder = "$env:LOCALAPPDATA\Programs\Glint"
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Glint.lnk"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Glint'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$env:GLINT_HOME = Join-Path ([IO.Path]::GetTempPath()) "glint-install-$PID"

function Assert([bool]$condition, [string]$message) { if (!$condition) { throw $message }; "ok  $message" }
function Invoke-Setup([string]$path, [string[]]$arguments) {
    $process = Start-Process $path $arguments -Wait -PassThru
    if ($process.ExitCode) { throw "$path $arguments returned $($process.ExitCode)" }
}
function Wait-For([scriptblock]$condition) {
    for ($i = 0; $i -lt 100 -and !(& $condition); $i++) { Start-Sleep -Milliseconds 100 }
}

if (Test-Path $folder) { throw 'Glint is already installed. This test would remove it.' }
Invoke-Setup $Setup '--silent', '--autostart', '--no-launch'
Assert (Test-Path "$folder\glint.exe") 'programs are installed'
Assert (Test-Path $link) 'the start menu entry exists'
Assert ((Get-ItemProperty $key).UninstallString -like '*--uninstall*') 'the app is registered'
Assert ((Get-ItemProperty $run).Glint -like '*glint.exe*') 'autostart is registered'

# An update has to replace files that are in use.
Start-Process "$folder\glint.exe" '--background'
Wait-For { @(Get-Process glint -ErrorAction SilentlyContinue).Count -ge 2 }
Invoke-Setup $Setup '--silent', '--no-launch'
Assert ((Get-ItemProperty $run).Glint -like '*glint.exe*') 'an update keeps autostart'

Start-Process "$folder\glint.exe" '--background'
Wait-For { Test-Path "$env:GLINT_HOME\config.json" }
Invoke-Setup "$folder\glint-setup.exe" '--uninstall', '--silent', '--remove-data'
Wait-For { !(Test-Path $key) }
Assert (!(Test-Path $folder)) 'the program folder is gone'
Assert (!(Test-Path $link)) 'the start menu entry is gone'
Assert (!(Test-Path $key)) 'the registration is gone'
Assert (!(Get-ItemProperty $run).Glint) 'autostart is gone'
Assert (!(Test-Path $env:GLINT_HOME)) 'settings are gone'
Wait-For { !(Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'glint-uninstall-*.exe') }
Assert (!(Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'glint-uninstall-*.exe')) 'the temporary copy is gone'
