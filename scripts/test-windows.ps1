# Запускает тесты Rust в Windows.
# Тестовой программе Tauri нужен манифест с Common Controls 6: без него она падает
# с STATUS_ENTRYPOINT_NOT_FOUND, а tauri-build вшивает его только в само приложение.
# Пример: powershell -ExecutionPolicy Bypass -File scripts\test-windows.ps1 --no-default-features
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$Root = Split-Path -Parent $PSScriptRoot
New-Item -ItemType Directory -Force (Join-Path $Root "dist") | Out-Null

Add-Type -Namespace Win -Name Res -MemberDefinition @'
[DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)]
public static extern IntPtr BeginUpdateResource(string file, bool deleteExisting);
[DllImport("kernel32", SetLastError=true)]
public static extern bool UpdateResource(IntPtr h, IntPtr type, IntPtr name, ushort lang, byte[] data, uint size);
[DllImport("kernel32", SetLastError=true)]
public static extern bool EndUpdateResource(IntPtr h, bool discard);
'@
$Manifest = [Text.Encoding]::UTF8.GetBytes(@'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
'@)

Push-Location (Join-Path $Root "src-tauri")
try {
    $split = [array]::IndexOf($args, "--")
    [string[]]$build = if ($split -ge 0) { @($args | Select-Object -First $split) } else { @($args) }
    $exe = cargo test --lib --no-run --message-format=json @build |
        Where-Object { $_.StartsWith("{") } | ConvertFrom-Json |
        Where-Object { $_.executable -and $_.profile.test } |
        Select-Object -Last 1 -ExpandProperty executable
    if (-not $exe) { Write-Host "Тесты не собрались."; exit 1 }
    $h = [Win.Res]::BeginUpdateResource($exe, $false)
    $ok = [Win.Res]::UpdateResource($h, [IntPtr]24, [IntPtr]1, 0, $Manifest, $Manifest.Length)
    if (-not ($ok -and [Win.Res]::EndUpdateResource($h, $false))) { Write-Host "Манифест не записан."; exit 1 }
    # Напрямую, а не через cargo: он мог бы собрать программу заново, уже без манифеста.
    [string[]]$rest = if ($split -ge 0) { @($args | Select-Object -Skip ($split + 1)) } else { @() }
    # WebView2Loader.dll лежит уровнем выше, рядом с самим приложением.
    $env:PATH = (Split-Path -Parent (Split-Path -Parent $exe)) + ";" + $env:PATH
    & $exe @rest
    if ($LASTEXITCODE -ne 0) { Write-Host ("Тесты завершились с кодом 0x{0:X}." -f $LASTEXITCODE) }
    exit $LASTEXITCODE
} finally { Pop-Location }
