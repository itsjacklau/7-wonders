# Install 7-wonders-setup.exe and use the app like a player. For a computer that is thrown away afterwards.
param($picture) # a file for what is on the screen
$ErrorActionPreference = "Stop"
function Picture {
    if (-not $picture) { return }
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $size = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $shot = New-Object System.Drawing.Bitmap $size.Width, $size.Height
    [System.Drawing.Graphics]::FromImage($shot).CopyFromScreen(0, 0, 0, 0, $shot.Size)
    $shot.Save((Join-Path (Get-Location) $picture))
}
function Await($what, $test) {
    foreach ($k in 1..60) { if (& $test) { return Write-Host "ok: $what" }; Start-Sleep -Milliseconds 500 }
    Get-Process | Where-Object { $_.Name -match "wonders" } | Format-Table Name, Id, MainWindowTitle | Out-Host
    Picture
    throw "Not true: $what"
}
function Servers { @(Get-Process seven-wonders -ErrorAction SilentlyContinue).Count }
function Works { try { (Invoke-RestMethod http://127.0.0.1:47173/healthz -TimeoutSec 5).status -eq "ok" } catch { $false } }
function ShowsGame { $first.Refresh(); $first.MainWindowTitle -match "^7 Wonders" } # the name comes from the page

Start-Process -Wait .\7-wonders-setup.exe "/VERYSILENT /SUPPRESSMSGBOXES"
$app = "$env:LOCALAPPDATA\Programs\7 Wonders\7 Wonders.exe"
Await "it is in the Start menu" { Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\7 Wonders.lnk" }

$first = Start-Process -PassThru $app
Await "the server answers" { Works }
Await "the window shows the game" { ShowsGame }
Start-Sleep 5
Picture
$first.CloseMainWindow() | Out-Null
Await "closing the window stops the app" { $first.HasExited }
Await "and the server" { (Servers) -eq 0 }

$second = Start-Process -PassThru $app
Await "it starts again" { Works }
Stop-Process -Force $second
Await "the server stops when the app crashes" { (Servers) -eq 0 }

Start-Process -Wait "$env:LOCALAPPDATA\Programs\7 Wonders\unins000.exe" "/VERYSILENT"
Await "it can be removed" { -not (Test-Path $app) }
