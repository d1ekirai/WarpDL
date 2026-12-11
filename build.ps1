$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

Write-Host "[1/4] Running workspace tests..."
cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/4] Building WarpDL.exe (release)..."
cargo build --release -p warpdl-app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/4] Building WarpDL-Setup.exe (release with embedded WarpDL.exe)..."
cargo build --release -p warpdl-setup --features embed-exe
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$outDir = Split-Path -Parent $PSScriptRoot
$extDest = Join-Path $outDir "WarpDL-Extension"
Remove-Item -Recurse -Force $extDest -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $extDest | Out-Null
Copy-Item -Recurse -Force "extension\*" $extDest

Copy-Item -Force "target\release\WarpDL.exe" (Join-Path $outDir "WarpDL.exe")
Copy-Item -Force "target\release\WarpDL-Setup.exe" (Join-Path $outDir "WarpDL-Setup.exe")

Write-Host "[4/4] Assembling release package..."
$relDir = Join-Path $outDir "WarpDL-Release"
Remove-Item -Recurse -Force $relDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $relDir | Out-Null
Copy-Item -Force (Join-Path $outDir "WarpDL.exe") (Join-Path $relDir "WarpDL.exe")
Copy-Item -Force (Join-Path $outDir "WarpDL-Setup.exe") (Join-Path $relDir "WarpDL-Setup.exe")
Copy-Item -Recurse -Force $extDest (Join-Path $relDir "WarpDL-Extension")

$instrText = @"
============================================================
WarpDL - Setup Guide (Українська / English / Русский)
============================================================

[UK] Встановлення WarpDL (додаток + розширення для браузера)
1. Розпакуйте архів і запустіть WarpDL-Setup.exe.
   Якщо Windows покаже SmartScreen («Windows захистила ваш ПК»),
   натисніть «Додатково» -> «Виконати в будь-якому разі».
2. Натисніть «Встановити WarpDL», а потім «Скопіювати шлях розширення».
3. Підключіть розширення в браузері (Chrome, Edge, Brave, Opera, Vivaldi тощо):
   - Відкрийте сторінку розширень (chrome://extensions або edge://extensions)
   - Увімкніть «Режим розробника»
   - Натисніть «Завантажити розпаковане» і вставте скопійований шлях
     (за замовчуванням: %LOCALAPPDATA%\Programs\WarpDL\WarpDL-Extension)
4. Натисніть «Запустити в трей» і закріпіть іконку розширення на панелі.

------------------------------------------------------------

[EN] Installing WarpDL (desktop app + browser extension)
1. Extract this archive and run WarpDL-Setup.exe.
   If Windows SmartScreen appears, click "More info" -> "Run anyway".
2. Click "Install WarpDL", then click "Copy extension path".
3. Install the unpacked extension in your browser (Chrome, Edge, Brave, Opera, Vivaldi):
   - Open your browser extensions page (chrome://extensions or edge://extensions)
   - Enable "Developer mode"
   - Click "Load unpacked" and paste the copied folder path
     (default: %LOCALAPPDATA%\Programs\WarpDL\WarpDL-Extension)
4. Click "Start in tray" and pin the WarpDL extension icon to the toolbar.

------------------------------------------------------------

[RU] Установка WarpDL (приложение + расширение для браузера)
1. Распакуйте этот архив и запустите WarpDL-Setup.exe.
   Если Windows покажет окно SmartScreen («Система защитила ваш компьютер»),
   нажмите «Подробнее» -> «Выполнить в любом случае».
2. Нажмите «Установить WarpDL», затем «Скопировать путь расширения».
3. Подключите расширение в браузере (Chrome, Edge, Brave, Opera, Vivaldi и др.):
   - Откройте страницу расширений (chrome://extensions или edge://extensions)
   - Включите «Режим разработчика»
   - Нажмите «Загрузить распакованное» и вставьте скопированный путь
     (по умолчанию: %LOCALAPPDATA%\Programs\WarpDL\WarpDL-Extension)
4. Нажмите «Запустить в трей» и закрепите иконку расширения на панели браузера.
"@
[System.IO.File]::WriteAllText((Join-Path $relDir "README.txt"), $instrText, [System.Text.UTF8Encoding]::new($false))
Copy-Item -Force "PRIVACY.md" (Join-Path $relDir "PRIVACY.md")
Copy-Item -Force "LICENSE" (Join-Path $relDir "LICENSE")

$stage = Join-Path $env:TEMP "warpdl_zip_stage"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item -Force (Join-Path $relDir "WarpDL-Setup.exe") (Join-Path $stage "WarpDL-Setup.exe")
[System.IO.File]::WriteAllText((Join-Path $stage "README.txt"), $instrText, [System.Text.UTF8Encoding]::new($false))
Compress-Archive -Path (Join-Path $stage "WarpDL-Setup.exe"),(Join-Path $stage "README.txt") -DestinationPath (Join-Path $outDir "WarpDL-Installer.zip") -Force
Copy-Item -Force (Join-Path $outDir "WarpDL-Installer.zip") (Join-Path $relDir "WarpDL-Installer.zip")
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue

# Extension ZIP packages (root-level manifest.json for Edge Add-ons & Chrome Web Store)
Compress-Archive -Path "$extDest\*" -DestinationPath (Join-Path $relDir "WarpDL-Extension-Full.zip") -Force

$cwsStage = Join-Path $env:TEMP "warpdl_cws_stage"
Remove-Item -Recurse -Force $cwsStage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $cwsStage | Out-Null
Copy-Item -Recurse -Force "$extDest\*" $cwsStage
Remove-Item -Force (Join-Path $cwsStage "yt_hook.js"),(Join-Path $cwsStage "yt_ui.js") -ErrorAction SilentlyContinue
$manifestPath = Join-Path $cwsStage "manifest.json"
$manifestObj = Get-Content -Raw -Encoding UTF8 $manifestPath | ConvertFrom-Json
$manifestObj.content_scripts = @(
    $manifestObj.content_scripts | Where-Object {
        -not ($_.js -contains "yt_hook.js" -or $_.js -contains "yt_ui.js")
    }
)
$cwsJson = $manifestObj | ConvertTo-Json -Depth 10
[System.IO.File]::WriteAllText($manifestPath, $cwsJson, [System.Text.UTF8Encoding]::new($false))
Compress-Archive -Path "$cwsStage\*" -DestinationPath (Join-Path $relDir "WarpDL-Extension-CWS.zip") -Force
Remove-Item -Recurse -Force $cwsStage -ErrorAction SilentlyContinue

# SHA-256 checksums for release binaries and archives
$sumTargets = @(
    "WarpDL.exe",
    "WarpDL-Setup.exe",
    "WarpDL-Installer.zip",
    "WarpDL-Extension-Full.zip",
    "WarpDL-Extension-CWS.zip"
)
$sumLines = foreach ($name in $sumTargets) {
    $fp = Join-Path $relDir $name
    $h = (Get-FileHash -Path $fp -Algorithm SHA256).Hash.ToLowerInvariant()
    "$h  $name"
}
[System.IO.File]::WriteAllText((Join-Path $relDir "SHA256SUMS.txt"), ($sumLines -join "`r`n") + "`r`n", [System.Text.UTF8Encoding]::new($false))

Write-Host "Done! Release folder: $relDir"
Get-ChildItem $relDir | Select-Object Name, Length, LastWriteTime
