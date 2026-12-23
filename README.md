# Sentinela (Rust)

VMS/NVR leve feito em Rust com painel web embutido, **janela nativa de desktop** (WebView2) e **IA YOLOv8n nativa em Rust** — sem Electron, sem Node e sem Python.

---

## Recursos

- **Dois modos de abertura sem comandos:**
  - **`sentinela.exe`** (`~33 MB`): abre direto como **aplicativo desktop** (janela escura própria via `tao` + `wry`/WebView2, sem terminal preto e com processos `ffmpeg` ocultos via `CREATE_NO_WINDOW`).
  - **`sentinela-navegador.exe`** (`~0,23 MB`): inicia o servidor oculto em segundo plano (ou reaproveita se já estiver aberto) e abre direto no navegador em **http://127.0.0.1:19554**.
- **Múltiplas câmeras** em grade (`1×1`, `2×2`, `3×3`, `Auto`), **duplo clique** para tela inteira (`Esc` volta), menu lateral minimizável (tecla **`[`**) e reconexão automática.
- **Câmeras de lente dupla (Dual-Lens vertical, ex. `2304×2592`)**: detecção automática com seletor **`L1|L2` (lado a lado)**, **`Inteira`**, **`L1`** e **`L2`**, mantendo gravação original completa.
- **Baixa latência + compatibilidade automática:**
  - Modo **`Auto`** (padrão): MSE direto (`0%` re-encode para H.264) ou conversão automática **H.265 → H.264** no ao vivo usando o melhor encoder disponível (`h264_nvenc` → `h264_qsv` → `h264_amf` → `h264_mf` → `libx264`), com micro-fragmentos de `100 ms`.
  - Fallback para **MJPEG** sob demanda e snapshots JPEG em memória.
- **Gravação inteligente + compactação:**
  - Contínua, por movimento (com pré-buffer em memória) ou manual.
  - Compactador automático ao finalizar cada clipe: **`max_av1`** (`~83%` menor, toca em qualquer navegador), **`max_hevc`** (`~92%` menor), **`balanced`** (`~65%` menor) ou **`off`** (sem re-encode).
  - **Exclusão múltipla** com checkboxes em **Gravações** e limpeza automática por limite de espaço (GB) e dias.
- **Detecção de movimento + IA local (100% Rust):**
  - Compensação global de brilho/luz, **Área mín. (%)**, **Área máx. (%)** (ignora clarão/IR), **Frames seguidos**, **Zona permitida (verde)** + **Máscaras de bloqueio (vermelhas)** desenhadas sobre o snapshot e **agendamento por horário**.
  - **IA YOLOv8n ONNX nativa** (`ort` linkado estaticamente + `image`): filtra **Pessoa, Carro, Moto, Ônibus, Caminhão, Bicicleta, Cachorro, Gato** e desenha caixas com rótulo direto no snapshot do evento — **zero Python / OpenCV / numpy**.
- **Áudio e PTZ**: áudio convertido para AAC + endpoint base `/api/cameras/{id}/talk` para *backchannel*; PTZ via **ONVIF**, **DVRIP/XMeye (`34567`)** e modo **virtual/digital**.
- **Descoberta automática na rede**: ONVIF WS-Discovery (`239.255.255.250:3702`) + varredura TCP (`554`, `8554`, `80`, `8000`, `8080`, `8899`, `34567`, `37777`).
- **Observação sobre P2P/Nuvem (Serial/Cloud ID)**: protocolos de nuvem proprietários dependem de SDK do fabricante; o modo `p2p_bridge` aceita um bridge RTSP local.

---

## Pré-requisitos para **compilar** (apenas no PC de desenvolvimento)

- **Rust** (`rustup` / `cargo`, toolchain `x86_64-pc-windows-msvc`).
- **Visual Studio Build Tools** com componente *Desktop development with C++*.
- **FFmpeg** no `PATH` (para rodar em desenvolvimento e para o script de empacotamento copiar o `ffmpeg.exe`).
- **Windows 10/11 com WebView2 Runtime** (para o modo janela nativa; se ausente num Windows antigo, o app cai automaticamente para o navegador padrão).

> Quem só vai **usar** o pacote portátil **não precisa instalar** Rust, Visual Studio, Node, Python, OpenCV nem FFmpeg.

---

## Como buildar

Todos os comandos abaixo são executados na raiz do projeto (`camera-seguranca`).

### 1. Build dos dois executáveis juntos (App + Navegador)
```powershell
cargo build --release
```
Gera em `target\release\`:
- `sentinela.exe` — aplicativo desktop nativo (`~33 MB`, já inclui servidor, UI web e ONNX Runtime).
- `sentinela-navegador.exe` — lançador leve para abrir no navegador (`~0,23 MB`).

### 2. Build apenas do aplicativo desktop (`sentinela.exe`)
```powershell
cargo build --release --bin sentinela
```

### 3. Build apenas do lançador para navegador (`sentinela-navegador.exe`)
```powershell
cargo build --release --bin sentinela-navegador
```
*(Lembrando: em execução, `sentinela-navegador.exe` precisa estar na mesma pasta que `sentinela.exe`, porque é ele quem inicia o servidor em segundo plano.)*

### 4. Gerar pasta portátil pronta para enviar ou usar em outro PC
```powershell
# Pacote limpo (recomendado para enviar para outra pessoa — sem suas câmeras/senhas)
.\package-portable.ps1

# Pacote levando junto seu banco de câmeras e configurações (data\vms.db)
.\package-portable.ps1 -IncludeData
```
Isso cria `dist\Sentinela-Portable\` contendo:
- `sentinela.exe`
- `sentinela-navegador.exe`
- `ffmpeg.exe`
- `models\yolov8n.onnx`
- `Iniciar como Servidor (Rede).bat`
- `LEIA-ME.txt`

Depois é só **compactar `dist\Sentinela-Portable` em `.zip` e enviar**.

---

## Quero levar "só o executável" — o que é obrigatório?

| Arquivo / Pasta | Obrigatório? | O que acontece se faltar |
|---|---|---|
| **`sentinela.exe`** | **Sim** | É o app principal (janela, servidor, painel web, SQLite e engine ONNX Runtime). |
| **`ffmpeg.exe`** *(ao lado do exe ou no `PATH`)* | **Sim** (para vídeo) | O app abre normalmente, mas não consegue conectar câmeras nem compactar gravações — a menos que o PC já tenha `ffmpeg` instalado no `PATH`. |
| **`models\yolov8n.onnx`** | Opcional | Tudo funciona normal, apenas o filtro de **IA (Pessoa / Veículo / Animal)** fica desativado (`IA off`). |
| **`sentinela-navegador.exe`** | Opcional | Só necessário para quem quer dar 2 cliques e abrir direto no navegador (você também pode abrir `http://127.0.0.1:19554` manualmente enquanto o `sentinela.exe` estiver rodando). |
| **`data\`** | Criada sozinha | Armazena `vms.db`, `recordings\`, `snapshots\` e `vms.log`. Se colocar `ffmpeg.exe` ao lado do exe, o app usa `data\` na própria pasta automaticamente. |

---

## Como rodar em cada cenário

### App desktop (janela nativa, sem navegador)
Dê dois cliques em `target\release\sentinela.exe` (ou no pacote portátil).
- Se a porta padrão **`19554`** estiver ocupada, o modo janela escolhe automaticamente outra porta livre (registrada em `data\vms.log`).

### Navegador neste PC (sem janela desktop)
Dê dois cliques em `sentinela-navegador.exe` **ou** execute:
```powershell
.\target\release\sentinela.exe --server --host 127.0.0.1 --port 19554
```
E abra **http://127.0.0.1:19554**.

### Servidor na rede local (para acessar pelo celular / outro PC no Wi-Fi)
Use **`Iniciar como Servidor (Rede).bat`** (no pacote portátil) **ou** execute:
```powershell
.\target\release\sentinela.exe --server --host 0.0.0.0 --port 19554 --data-dir data
```
Depois acesse `http://<IP-DESTE-PC>:19554` no celular ou outro navegador.

### Proteger com token e opções de ambiente
```powershell
$env:VMS_TOKEN   = "meu-token-forte"   # exige Bearer token ou ?token=... na API
$env:VMS_PORT    = "19554"             # troca a porta padrão
$env:VMS_HOST    = "127.0.0.1"         # endereço de bind
$env:VMS_DATA_DIR = "data"             # pasta do banco, gravações e logs
$env:VMS_FFMPEG  = "C:\ffmpeg\bin\ffmpeg.exe"
```

---

## Diferença entre **Eventos** e **Gravações**

- **Eventos:** registro leve do alerta — 1 foto `.jpg` miniatura (`~50–90 KB`) com data/hora, score, área `%` e rótulos da IA (ex. `Pessoa 91%`).
- **Gravações:** arquivo de vídeo `.mp4` completo (compactado automaticamente pelo modo escolhido em **Configurações**).
- Os dois são limpos automaticamente pela retenção configurada (`max_storage_gb` / `retention_days`).

---

## Desenvolvimento, testes e logs

```powershell
# Rodar em modo debug (com logs no terminal)
cargo run -- --server

# Rodar todos os testes unitários (demuxer fMP4, movimento, ROI, agendamento, DVRIP e IA YOLOv8n)
cargo test
```

No modo app desktop (sem terminal), os logs ficam em **`data\vms.log`**.

---

## Exemplos de URL RTSP comuns

- **Intelbras / Dahua:** `rtsp://admin:SENHA@IP:554/cam/realmonitor?channel=1&subtype=0`
- **Hikvision:** `rtsp://admin:SENHA@IP:554/Streaming/Channels/101`
- **XMeye / XiongMai (porta 34567):** `rtsp://IP:554/user=admin&password=SENHA&channel=1&stream=0.sdp`
- **TP-Link Tapo / Genérica:** `rtsp://admin:SENHA@IP:554/stream1`
