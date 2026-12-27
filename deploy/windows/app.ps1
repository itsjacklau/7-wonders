# Make 7-wonders-setup.exe on Windows: deploy\windows\app.ps1 FOLDER VERSION. FOLDER is the extracted download.
param($folder, $version)
$ErrorActionPreference = "Stop"
$folder = (Resolve-Path $folder).Path
$icon = Join-Path (Get-Location) "app.ico"

# An icon with every size that Windows uses
Add-Type -AssemblyName System.Drawing
$from = [System.Drawing.Image]::FromFile("$folder\web\app-icon.png")
$images = foreach ($size in 16, 24, 32, 48, 64, 128, 256) {
    $to = New-Object System.Drawing.Bitmap $size, $size
    $draw = [System.Drawing.Graphics]::FromImage($to)
    $draw.InterpolationMode = "HighQualityBicubic"
    $draw.DrawImage($from, 0, 0, $size, $size)
    $memory = New-Object System.IO.MemoryStream
    $to.Save($memory, [System.Drawing.Imaging.ImageFormat]::Png)
    , @($size, $memory.ToArray())
}
$out = New-Object System.IO.BinaryWriter ([System.IO.File]::Create($icon))
0, 1, $images.Count | ForEach-Object { $out.Write([uint16]$_) }
$at = 6 + 16 * $images.Count
foreach ($one in $images) {
    $side = [byte]($one[0] % 256) # 0 means 256
    $out.Write($side); $out.Write($side); $out.Write([uint16]0)
    $out.Write([uint16]1); $out.Write([uint16]32)
    $out.Write([uint32]$one[1].Length); $out.Write([uint32]$at)
    $at += $one[1].Length
}
foreach ($one in $images) { $out.Write([byte[]]$one[1]) }
$out.Close()

# The parts that connect a program to the web view of Windows
$package = Join-Path (Get-Location) "webview.zip"
Invoke-WebRequest "https://www.nuget.org/api/v2/package/Microsoft.Web.WebView2/1.0.2903.40" -OutFile $package
if ((Get-FileHash $package).Hash -ne "ef128016dd1e51c59178c827ed5b8aa3322c57afa8675d930f8109505542ad74") { throw "This is another file than expected." }
Expand-Archive -Force $package webview
Copy-Item webview\lib\net462\Microsoft.Web.WebView2.Core.dll, webview\lib\net462\Microsoft.Web.WebView2.WinForms.dll, webview\runtimes\win-x64\native\WebView2Loader.dll $folder
Copy-Item webview\LICENSE.txt "$folder\LICENSE of WebView2.txt"

# The compiler that is part of Windows
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /optimize "/win32icon:$icon" /r:System.Windows.Forms.dll /r:System.Drawing.dll "/r:$folder\Microsoft.Web.WebView2.Core.dll" "/r:$folder\Microsoft.Web.WebView2.WinForms.dll" "/out:$folder\7 Wonders.exe" "$PSScriptRoot\app.cs"
if ($LASTEXITCODE) { exit 1 }

$inno = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $inno)) { choco install innosetup -y --no-progress | Out-Null }
& $inno /Qp "/DFrom=$folder" "/DVersion=$version" "/DIcon=$icon" "/O$(Get-Location)" "$PSScriptRoot\setup.iss"
exit $LASTEXITCODE
