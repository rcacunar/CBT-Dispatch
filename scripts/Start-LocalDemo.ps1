[CmdletBinding()]
param(
    [switch]$Rebuild,
    [switch]$PrepareOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$executable = Join-Path $projectRoot 'target\release\cbt-dispatch.exe'
$portableRoot = Join-Path $projectRoot 'target\release\portable'
$configPath = Join-Path $portableRoot 'config\config.json'

$running = Get-Process -Name 'cbt-dispatch' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $executable }
if ($running) {
    throw 'Cierra la instancia local de CBT Dispatch antes de preparar o iniciar otra.'
}

if ($Rebuild -or !(Test-Path -LiteralPath $executable)) {
    Push-Location $projectRoot
    $previousCMake = $env:CMAKE
    try {
        # Visual Studio Build Tools can include CMake without adding it to PATH.
        if (!$env:CMAKE -and !(Get-Command cmake -ErrorAction SilentlyContinue)) {
            $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
            if (Test-Path -LiteralPath $vswhere) {
                $bundledCMake = & $vswhere -latest -products '*' -find 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe' | Select-Object -First 1
                if ($bundledCMake) {
                    $env:CMAKE = $bundledCMake
                }
            }
        }
        & cargo build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw 'No se pudo compilar CBT Dispatch.'
        }
    } finally {
        $env:CMAKE = $previousCMake
        Pop-Location
    }
}

New-Item -ItemType Directory -Path $portableRoot -Force | Out-Null
if (!(Test-Path -LiteralPath $configPath)) {
    & $executable --reset-roster
    if (!(Test-Path -LiteralPath $configPath)) {
        throw 'No se pudo crear la configuracion portable.'
    }
}

$config = Get-Content -LiteralPath $configPath -Raw -Encoding UTF8 | ConvertFrom-Json
$config.demo_mode = $true
$config.ptt_port = $null
$json = $config | ConvertTo-Json -Depth 20
[System.IO.File]::WriteAllText($configPath, $json, [System.Text.UTF8Encoding]::new($false))
Write-Host "Configuracion demo portable: $configPath"
Write-Host 'Modo demo activo: audio local habilitado, COM y Zello Work desactivados.'

if (!$PrepareOnly) {
    & $executable
    if ($LASTEXITCODE -ne 0) {
        throw "CBT Dispatch termino con codigo $LASTEXITCODE."
    }
}
