# Скачивает llama.cpp для сборки без встроенного движка и кладёт в src-tauri\bin\llama.
# Пример: powershell -ExecutionPolicy Bypass -File scripts\download-llama-win.ps1 [-Variant vulkan]
param([ValidateSet("cpu", "vulkan")][string]$Variant = "cpu")

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$Dest = Join-Path (Split-Path -Parent $PSScriptRoot) "src-tauri\bin\llama"
$Work = Join-Path $env:TEMP "silenium-llama-$PID"

# В самом новом выпуске нужного архива может не быть, поэтому смотрим несколько последних.
$Releases = Invoke-RestMethod "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=15" -Headers @{ "User-Agent" = "Silenium" }
$Asset = $Releases | ForEach-Object { $_.assets } |
    Where-Object { $_.name -match "^llama-.*-bin-win-$Variant-x64\.zip$" } | Select-Object -First 1
if (-not $Asset) { throw "No llama.cpp $Variant build for Windows found." }

try {
    New-Item -ItemType Directory -Force -Path $Work | Out-Null
    $Zip = Join-Path $Work $Asset.name
    Write-Host "[INFO] Downloading $($Asset.name)..."
    Invoke-WebRequest $Asset.browser_download_url -OutFile $Zip -UseBasicParsing
    $Hash = "sha256:" + (Get-FileHash $Zip -Algorithm SHA256).Hash.ToLower()
    if ($Asset.digest -ne $Hash) { throw "Checksum mismatch for $($Asset.name)." }

    Expand-Archive $Zip (Join-Path $Work "files")
    $Cli = Get-ChildItem (Join-Path $Work "files") -Recurse -Filter "llama-c*.exe" |
        Where-Object { $_.Name -in "llama-completion.exe", "llama-cli.exe" } | Select-Object -First 1
    if (-not $Cli) { throw "llama-cli.exe not found inside the archive." }
    # Программе нужны соседние DLL; остальные утилиты в установщик не берём.
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Get-ChildItem $Cli.DirectoryName -File |
        Where-Object { $_.Extension -eq ".dll" -or $_.Name -in "llama-completion.exe", "llama-cli.exe" } |
        Copy-Item -Destination $Dest -Force
    Write-Host "[ OK ] $Dest"
} finally {
    if (Test-Path $Work) { Remove-Item -Recurse -Force $Work }
}
