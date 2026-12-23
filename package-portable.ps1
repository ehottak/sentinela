param(
  [string]$OutDir = "dist\Sentinela-Portable",
  [switch]$IncludeData
)

$ErrorActionPreference = "Stop"

Write-Host "==> Compilando Sentinela (--release)..."
cargo build --release --color=never
if ($LASTEXITCODE -ne 0) { throw "Falha ao compilar sentinela." }

$ffmpegCmd = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $ffmpegCmd) {
  throw "FFmpeg nao encontrado no PATH. Instale o FFmpeg ou coloque ffmpeg.exe no PATH antes de empacotar."
}

if (Test-Path $OutDir) { Remove-Item $OutDir -Recurse -Force }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

Copy-Item "target\release\sentinela.exe" -Destination (Join-Path $OutDir "sentinela.exe")
Copy-Item "target\release\sentinela-navegador.exe" -Destination (Join-Path $OutDir "sentinela-navegador.exe")
Get-ChildItem "target\release" -Filter "onnxruntime*.dll" -ErrorAction SilentlyContinue | ForEach-Object {
  Copy-Item $_.FullName -Destination (Join-Path $OutDir $_.Name)
}
Copy-Item $ffmpegCmd.Source -Destination (Join-Path $OutDir "ffmpeg.exe")
if (Test-Path "models\yolov8n.onnx") {
  New-Item -ItemType Directory -Path (Join-Path $OutDir "models") -Force | Out-Null
  Copy-Item "models\yolov8n.onnx" -Destination (Join-Path $OutDir "models\yolov8n.onnx")
}

$bat = @'
@echo off
title Sentinela (Servidor de Rede)
cd /d "%~dp0"
echo Iniciando Sentinela em modo servidor na rede local (porta 19554)...
echo Abra http://127.0.0.1:19554 no PC ou http://IP-DESTE-PC:19554 no celular.
"%~dp0sentinela.exe" --server --host 0.0.0.0 --port 19554 --data-dir "%~dp0data"
pause
'@
Set-Content -Path (Join-Path $OutDir "Iniciar como Servidor (Rede).bat") -Value $bat -Encoding ASCII

$readme = @'
Sentinela — Pacote Portátil Windows
===================================

1. Copie esta pasta inteira para o outro PC (ex.: C:\Sentinela).
2. Não precisa instalar Rust, Node, Python, OpenCV nem FFmpeg — tudo já vai junto!
3. Escolha como prefere abrir (não precisa abrir terminal nem saber comandos!):
   - "sentinela.exe"           → abre direto como App de desktop (janela própria).
   - "sentinela-navegador.exe" → inicia em segundo plano e abre direto no seu navegador (http://127.0.0.1:19554).
   - "Iniciar como Servidor (Rede).bat" → opcional, libera acesso também pelo celular no mesmo Wi-Fi.
4. Câmeras H.265 são convertidas automaticamente para H.264 no ao vivo (usando GPU NVIDIA/Intel/AMD se disponível, ou CPU), e a IA YOLOv8n (Pessoa/Veículo/Animal) roda 100% nativa dentro do sentinela.exe.
5. Para levar suas câmeras cadastradas para outro PC, copie também a pasta "data\vms.db".
'@
Set-Content -Path (Join-Path $OutDir "LEIA-ME.txt") -Value $readme -Encoding UTF8

if ($IncludeData -and (Test-Path "data\vms.db")) {
  New-Item -ItemType Directory -Path (Join-Path $OutDir "data") -Force | Out-Null
  Copy-Item "data\vms.db" -Destination (Join-Path $OutDir "data\vms.db")
  Write-Host "==> Banco de câmeras (data\vms.db) incluído no pacote."
}

$totalMb = [math]::Round(((Get-ChildItem $OutDir -Recurse -File | Measure-Object -Property Length -Sum).Sum / 1MB), 1)
Write-Host "==> Pronto! Pasta portátil criada em: $OutDir ($totalMb MB)"
