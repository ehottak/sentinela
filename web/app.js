const state = {
  cameras: [],
  grid: '2',
  streamMode: 'auto',
  recTriggerFilter: '',
  activeTab: 'live',
  focusedCamId: null,
  maximizedCamId: null,
  lensModes: {}, // camId -> 'split' | 'full' | 'top' | 'bottom'
  players: new Map(),
  activePtzCamId: null,
  activeRecId: null,
  selectedRecIds: new Set(),
  lastRecList: [],
  selectedEvtIds: new Set(),
  lastEvtList: [],
  roiDraft: null,
  excludeDraft: [],
  roiDrawMode: 'include',
  stats: null,
};

const TAB_TITLES = {
  live: 'Ao Vivo',
  recordings: 'Gravações',
  events: 'Eventos de Movimento',
  discover: 'Descoberta na Rede',
  settings: 'Configurações',
};

const ICONS = {
  volOff: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>`,
  volOn: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M19 5a9.5 9.5 0 0 1 0 14"/></svg>`,
  rec: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="7.5"/><circle cx="12" cy="12" r="3" fill="currentColor" stroke="none"/></svg>`,
  snap: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/></svg>`,
  ptz: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="8"/><path d="M12 4v3M12 17v3M4 12h3M17 12h3"/><circle cx="12" cy="12" r="1.5" fill="currentColor"/></svg>`,
  full: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3M16 21h3a2 2 0 0 0 2-2v-3"/></svg>`,
  edit: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1.02 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>`,
  download: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>`,
  trash: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6M14 11v6"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>`,
  play: `<svg viewBox="0 0 24 24" fill="currentColor"><polygon points="7,5 19,12 7,19"/></svg>`,
  copy: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>`,
  camEmpty: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="2.5" y="5.5" width="13.5" height="13" rx="3"/><path d="M16 10l5.5-3v10L16 14"/></svg>`,
};

function toast(msg, isErr = false) {
  const host = document.getElementById('toast-host');
  const el = document.createElement('div');
  el.className = 'toast' + (isErr ? ' err' : '');
  el.textContent = msg;
  host.appendChild(el);
  setTimeout(() => el.remove(), 3800);
}

async function api(path, opts = {}) {
  const res = await fetch(path, {
    headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
    ...opts,
  });
  if (!res.ok) {
    let err = `HTTP ${res.status}`;
    try { const j = await res.json(); if (j.error) err = j.error; } catch {}
    throw new Error(err);
  }
  const ct = res.headers.get('content-type') || '';
  return ct.includes('application/json') ? res.json() : res.text();
}

function fmtBytes(b) {
  if (!b) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0, n = b;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i >= 2 ? 2 : 0)} ${units[i]}`;
}

function fmtDuration(sec) {
  const s = Math.max(0, Math.round(sec || 0));
  const m = Math.floor(s / 60), r = s % 60;
  if (m >= 60) return `${Math.floor(m / 60)}h ${m % 60}m`;
  return m > 0 ? `${m}m ${String(r).padStart(2, '0')}s` : `${r}s`;
}

function fmtDate(iso) {
  if (!iso) return '--';
  const d = new Date(iso);
  return isNaN(d) ? iso : d.toLocaleString('pt-BR');
}

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[c]));
}

// Live wall clock
function tickClock() {
  document.getElementById('live-clock').textContent = new Date().toLocaleTimeString('pt-BR');
}
tickClock();
setInterval(tickClock, 1000);

// Navigation
function switchTab(tab) {
  if (state.maximizedCamId && tab !== 'live') toggleMaximizeCamera(null);
  state.activeTab = tab;
  document.getElementById('page-title').textContent = TAB_TITLES[tab] || 'Sentinela';
  document.querySelectorAll('#main-tabs .nav-item').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
  document.querySelectorAll('.panel').forEach((p) => p.classList.toggle('active', p.id === `panel-${tab}`));
  const isLive = tab === 'live';
  document.getElementById('live-controls-bar').classList.toggle('hidden', !isLive);
  document.getElementById('stream-mode-bar').classList.toggle('hidden', !isLive);
  if (tab === 'recordings') loadRecordings();
  if (tab === 'events') loadEvents();
  if (tab === 'settings') loadSettingsAndDiag();
}
document.querySelectorAll('#main-tabs .nav-item').forEach((btn) => {
  btn.addEventListener('click', () => switchTab(btn.dataset.tab));
});

// Grid & stream mode
function setGrid(g) {
  state.grid = g;
  document.querySelectorAll('[data-grid]').forEach((b) => b.classList.toggle('active', b.dataset.grid === g));
  document.getElementById('camera-grid').className = `camera-grid grid-${g}`;
}
document.querySelectorAll('[data-grid]').forEach((btn) => {
  btn.addEventListener('click', () => setGrid(btn.dataset.grid));
});

document.querySelectorAll('[data-mode]').forEach((btn) => {
  btn.addEventListener('click', () => {
    state.streamMode = btn.dataset.mode;
    document.querySelectorAll('[data-mode]').forEach((b) => b.classList.toggle('active', b === btn));
    rebuildPlayers();
  });
});

// Sidebar collapse (persisted)
function applySidebarCollapsed(collapsed) {
  const shell = document.querySelector('.app-shell');
  const btn = document.getElementById('btn-toggle-sidebar');
  shell.classList.toggle('sidebar-collapsed', collapsed);
  btn.title = collapsed ? 'Expandir menu ([)' : 'Minimizar menu ([)';
  btn.setAttribute('aria-label', btn.title);
  try { localStorage.setItem('vms_sidebar_collapsed', collapsed ? '1' : '0'); } catch {}
}
document.getElementById('btn-toggle-sidebar').addEventListener('click', () => {
  const collapsed = !document.querySelector('.app-shell').classList.contains('sidebar-collapsed');
  applySidebarCollapsed(collapsed);
});
try {
  if (localStorage.getItem('vms_sidebar_collapsed') === '1') applySidebarCollapsed(true);
} catch {}

// Dual-lens helpers (auto-detected when stream height > width, e.g. 2304x2592 stacked)
try {
  state.lensModes = JSON.parse(localStorage.getItem('vms_lens_modes') || '{}') || {};
} catch {}

function isDualCamera(cam) {
  const st = cam?.status || {};
  return st.width > 0 && st.height > 0 && st.height > st.width * 1.05;
}

function getLensMode(cam) {
  if (!isDualCamera(cam)) return 'normal';
  return state.lensModes[cam.id] || 'split';
}

function setLensMode(camId, mode) {
  state.lensModes[camId] = mode;
  try { localStorage.setItem('vms_lens_modes', JSON.stringify(state.lensModes)); } catch {}
  updateCameraTiles();
}

function applyTileLensClass(tile, cam) {
  const dual = isDualCamera(cam);
  const mode = getLensMode(cam);
  tile.classList.toggle('is-dual', dual);
  tile.classList.toggle('dual-split', dual && mode === 'split');
  tile.classList.toggle('lens-full', dual && mode === 'full');
  tile.classList.toggle('lens-top', dual && mode === 'top');
  tile.classList.toggle('lens-bottom', dual && mode === 'bottom');
  tile.querySelectorAll('.lens-btn').forEach((b) => {
    b.classList.toggle('active', b.dataset.lens === mode);
  });
}

// Dual-split renderer loop (draws top/bottom halves only when source frame changes — saves GPU/CPU!)
let dualRafRunning = false;
function ensureDualLoop() {
  if (dualRafRunning) return;
  dualRafRunning = true;
  const lastDrawKey = new WeakMap();
  const tick = () => {
    let anyActive = false;
    document.querySelectorAll('.cam-tile.dual-split').forEach((tile) => {
      anyActive = true;
      const v = tile.querySelector('[data-role="video"]');
      const im = tile.querySelector('[data-role="mjpeg"]');
      const isVideo = !v.classList.contains('hidden') && v.videoWidth > 0;
      const src = isVideo
        ? v
        : ((!im.classList.contains('hidden') && im.naturalWidth > 0) ? im : null);
      if (!src) return;
      if (isVideo) {
        const key = v.currentTime;
        if (lastDrawKey.get(tile) === key) return;
        lastDrawKey.set(tile, key);
      }
      const sw = src.videoWidth || src.naturalWidth;
      const sh = src.videoHeight || src.naturalHeight;
      if (!sw || !sh) return;
      const halfH = Math.floor(sh / 2);
      const c1 = tile.querySelector('[data-role="canvas-top"]');
      const c2 = tile.querySelector('[data-role="canvas-bottom"]');
      if (c1 && (c1.width !== sw || c1.height !== halfH)) { c1.width = sw; c1.height = halfH; }
      if (c2 && (c2.width !== sw || c2.height !== halfH)) { c2.width = sw; c2.height = halfH; }
      try {
        if (c1) c1.getContext('2d').drawImage(src, 0, 0, sw, halfH, 0, 0, sw, halfH);
        if (c2) c2.getContext('2d').drawImage(src, 0, halfH, sw, sh - halfH, 0, 0, sw, halfH);
      } catch {}
    });
    if (anyActive) requestAnimationFrame(tick);
    else dualRafRunning = false;
  };
  requestAnimationFrame(tick);
}

// Double-click theater maximize (pure CSS, zero stream reconnect!)
function toggleMaximizeCamera(camId) {
  const next = state.maximizedCamId === camId ? null : camId;
  state.maximizedCamId = next;
  document.querySelectorAll('.cam-tile').forEach((t) => {
    t.classList.toggle('maximized', t.dataset.id === next);
  });
  document.getElementById('ptz-drawer').classList.toggle('over-max', !!next);
}

// Keyboard shortcuts
document.addEventListener('keydown', (e) => {
  if (['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName)) return;
  if (e.key === '1' || e.key === '2' || e.key === '3') {
    if (state.maximizedCamId) toggleMaximizeCamera(null);
    setGrid(e.key);
  }
  else if (e.key === '[') {
    const collapsed = !document.querySelector('.app-shell').classList.contains('sidebar-collapsed');
    applySidebarCollapsed(collapsed);
  }
  else if (e.key.toLowerCase() === 'n') openCameraModal(null);
  else if (e.key === 'Escape') {
    const modalOpen = !document.getElementById('camera-modal').classList.contains('hidden');
    if (modalOpen) {
      closeCameraModal();
    } else if (!document.getElementById('ptz-drawer').classList.contains('hidden')) {
      document.getElementById('ptz-drawer').classList.add('hidden');
      state.activePtzCamId = null;
    } else if (state.maximizedCamId) {
      toggleMaximizeCamera(null);
    }
  }
});

// Cameras & Sidebar
async function loadCameras(rebuild = false) {
  try {
    state.cameras = await api('/api/cameras');
    syncFilterDropdowns();
    renderSidebarCams();
    if (rebuild || gridNeedsRebuild()) renderCameraGrid();
    else updateCameraTiles();
  } catch (e) {
    console.warn('Erro carregando câmeras', e);
  }
}

function renderSidebarCams() {
  const host = document.getElementById('sidebar-cams');
  if (!state.cameras.length) {
    host.innerHTML = `<div class="muted-note" style="padding:4px 8px;font-size:11.5px;">Sem câmeras</div>`;
    return;
  }
  host.innerHTML = state.cameras.map((c) => {
    const st = c.status || {};
    const active = state.focusedCamId === c.id;
    return `
      <button class="sidebar-cam-item ${active ? 'active' : ''}" data-cam-focus="${esc(c.id)}" title="${esc(c.name)}">
        <span class="dot ${esc(st.state || 'offline')}"></span>
        <span class="sidebar-cam-name">${esc(c.name)}</span>
        ${st.recording ? `<span class="sidebar-cam-rec" title="Gravando"></span>` : `<span class="sidebar-cam-meta">${st.height ? `${st.height}p` : ''}</span>`}
      </button>`;
  }).join('');

  host.querySelectorAll('[data-cam-focus]').forEach((b) => {
    b.addEventListener('click', () => {
      const id = b.dataset.camFocus;
      state.focusedCamId = id;
      switchTab('live');
      const tile = document.querySelector(`.cam-tile[data-id="${CSS.escape(id)}"]`);
      document.querySelectorAll('.cam-tile').forEach((t) => t.classList.toggle('focused', t === tile));
      if (tile) tile.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      renderSidebarCams();
    });
  });
}

function gridNeedsRebuild() {
  const existing = [...document.querySelectorAll('#camera-grid .cam-tile')].map((el) => el.dataset.id);
  const next = state.cameras.map((c) => c.id);
  return existing.length !== next.length || existing.some((id, idx) => id !== next[idx]);
}

function syncFilterDropdowns() {
  for (const id of ['rec-filter-cam', 'evt-filter-cam']) {
    const sel = document.getElementById(id);
    const prev = sel.value;
    sel.innerHTML = `<option value="">Todas as câmeras</option>` +
      state.cameras.map((c) => `<option value="${esc(c.id)}">${esc(c.name)}</option>`).join('');
    sel.value = prev;
  }
}

function disposePlayer(id) {
  const p = state.players.get(id);
  if (!p) return;
  p.alive = false;
  if (p.retryTimer) clearTimeout(p.retryTimer);
  try { if (p.ws) p.ws.close(); } catch {}
  if (p.img) p.img.src = '';
  if (p.video) { try { p.video.pause(); p.video.src = ''; } catch {} }
  state.players.delete(id);
}

function rebuildPlayers() {
  for (const id of [...state.players.keys()]) disposePlayer(id);
  renderCameraGrid();
}

function renderCameraGrid() {
  const grid = document.getElementById('camera-grid');
  for (const id of [...state.players.keys()]) disposePlayer(id);

  if (!state.cameras.length) {
    grid.innerHTML = `<div class="empty-state">
      ${ICONS.camEmpty}
      <strong>Nenhuma câmera conectada ainda</strong>
      <span>Adicione sua câmera RTSP/ONVIF/DVRIP ou busque automaticamente na rede local.</span>
      <div class="empty-actions">
        <button class="btn btn-primary" onclick="openCameraModal(null)">+ Nova Câmera</button>
        <button class="btn btn-secondary" onclick="switchTab('discover')">Procurar na Rede</button>
      </div>
    </div>`;
    return;
  }

  grid.innerHTML = state.cameras.map((c) => {
    const st = c.status || {};
    return `
      <div class="cam-tile ${st.motion_active ? 'motion' : ''} ${state.focusedCamId === c.id ? 'focused' : ''} ${state.maximizedCamId === c.id ? 'maximized' : ''}" data-id="${esc(c.id)}">
        <div class="cam-viewport" title="Duplo clique para ampliar / restaurar">
          <div class="reticle tl"></div><div class="reticle tr"></div>
          <div class="reticle bl"></div><div class="reticle br"></div>
          <video muted autoplay playsinline data-role="video"></video>
          <img data-role="mjpeg" class="hidden" alt="${esc(c.name)}" />
          <div class="dual-split-layer" aria-hidden="true">
            <div class="dual-pane">
              <canvas data-role="canvas-top"></canvas>
              <span class="dual-pane-tag">Lente 1</span>
            </div>
            <div class="dual-pane">
              <canvas data-role="canvas-bottom"></canvas>
              <span class="dual-pane-tag">Lente 2</span>
            </div>
          </div>
          <div class="cam-fallback-msg hidden" data-role="msg"></div>

          <div class="cam-overlay-top">
            <div class="badge-row">
              <span class="cam-pill">
                <span class="dot ${esc(st.state || 'offline')}" data-role="dot"></span>
                <span>${esc(c.name)}</span>
              </span>
              <span class="cam-pill badge-rec ${st.recording ? '' : 'hidden'}" data-role="rec">REC</span>
              <span class="cam-pill badge-motion ${st.motion_active ? '' : 'hidden'}" data-role="mot">MOVIMENTO</span>
            </div>
            <div class="badge-row">
              <div class="lens-switcher" title="Modo de visualização da câmera dupla">
                <button type="button" class="lens-btn" data-lens="split">L1|L2</button>
                <button type="button" class="lens-btn" data-lens="full">Inteira</button>
                <button type="button" class="lens-btn" data-lens="top">L1</button>
                <button type="button" class="lens-btn" data-lens="bottom">L2</button>
              </div>
              <button type="button" class="max-exit-pill" data-action="unmax">Voltar à grade (Esc)</button>
              <span class="cam-pill proto" data-role="proto">${esc(c.protocol.toUpperCase())}</span>
            </div>
          </div>

          <div class="cam-hud-bottom">
            <div class="cam-telemetry" data-role="meta">Aguardando stream...</div>
            <div class="cam-dock">
              <button class="dock-btn" data-action="audio" title="Ativar/silenciar áudio">${ICONS.volOff}</button>
              <button class="dock-btn" data-action="record" title="Gravar manualmente">${ICONS.rec}</button>
              <button class="dock-btn" data-action="snap" title="Baixar snapshot">${ICONS.snap}</button>
              <button class="dock-btn" data-action="ptz" title="Controle PTZ">${ICONS.ptz}</button>
              <button class="dock-btn" data-action="full" title="Tela cheia">${ICONS.full}</button>
              <button class="dock-btn" data-action="edit" title="Configurações da câmera">${ICONS.edit}</button>
            </div>
          </div>
        </div>
      </div>`;
  }).join('');

  grid.querySelectorAll('.cam-tile').forEach((tile) => {
    const id = tile.dataset.id;
    const cam = state.cameras.find((x) => x.id === id);
    tile.querySelector('[data-action="audio"]').addEventListener('click', (e) => toggleAudio(id, e.currentTarget));
    tile.querySelector('[data-action="record"]').addEventListener('click', () => toggleManualRecord(id));
    tile.querySelector('[data-action="snap"]').addEventListener('click', () => downloadSnapshot(id));
    tile.querySelector('[data-action="ptz"]').addEventListener('click', () => openPtzDrawer(id));
    tile.querySelector('[data-action="full"]').addEventListener('click', () => {
      const vp = tile.querySelector('.cam-viewport');
      if (vp.requestFullscreen) vp.requestFullscreen();
    });
    tile.querySelector('[data-action="edit"]').addEventListener('click', () => openCameraModal(cam));
    tile.querySelector('[data-action="unmax"]').addEventListener('click', () => toggleMaximizeCamera(null));
    tile.querySelectorAll('.lens-btn').forEach((b) => {
      b.addEventListener('click', (e) => {
        e.stopPropagation();
        setLensMode(id, b.dataset.lens);
      });
    });
    tile.querySelector('.cam-viewport').addEventListener('dblclick', (e) => {
      if (e.target.closest('.cam-dock') || e.target.closest('.max-exit-pill') || e.target.closest('.lens-switcher')) return;
      toggleMaximizeCamera(id);
    });
    if (cam && cam.enabled) startPlayer(id, tile);
    else showTileMessage(tile, 'Câmera desativada.', true);
  });

  updateCameraTiles();
}

function updateCameraTiles() {
  for (const c of state.cameras) {
    const tile = document.querySelector(`.cam-tile[data-id="${CSS.escape(c.id)}"]`);
    if (!tile) continue;
    const st = c.status || {};
    applyTileLensClass(tile, c);
    if (isDualCamera(c) && getLensMode(c) === 'split') ensureDualLoop();
    tile.classList.toggle('motion', !!st.motion_active);
    tile.querySelector('[data-role="dot"]').className = `dot ${st.state || 'offline'}`;
    tile.querySelector('[data-role="rec"]').classList.toggle('hidden', !st.recording);
    tile.querySelector('[data-role="mot"]').classList.toggle('hidden', !st.motion_active);
    tile.querySelector('[data-action="record"]').classList.toggle('rec', !!st.recording);

    const res = st.width && st.height ? `${st.width}×${st.height}` : '--';
    const br = st.bitrate_kbps ? `${st.bitrate_kbps} kbps` : '--';
    const codec = st.video_codec ? st.video_codec.split('.')[0].toUpperCase() : '--';
    const metaText = st.state === 'online'
      ? `${res} · ${codec} · ${br}${st.has_audio ? ' · AAC' : ''}`
      : st.state === 'error'
        ? `Erro: ${(st.last_error || 'falha de conexão').slice(0, 56)}`
        : st.state === 'connecting' ? 'Conectando...' : 'Offline';
    tile.querySelector('[data-role="meta"]').textContent = metaText;

    const vp = st.virtual_ptz;
    const videoEl = tile.querySelector('[data-role="video"]');
    const imgEl = tile.querySelector('[data-role="mjpeg"]');
    if (vp && st.ptz_mode === 'virtual') {
      const tx = (-vp.pan * 25).toFixed(1), ty = (vp.tilt * 25).toFixed(1);
      const tf = `scale(${vp.zoom.toFixed(2)}) translate(${tx}%, ${ty}%)`;
      videoEl.style.transform = tf;
      imgEl.style.transform = tf;
      if (state.activePtzCamId === c.id) {
        document.getElementById('ptz-coords').textContent = `${vp.zoom.toFixed(2)}×`;
      }
    } else {
      videoEl.style.transform = '';
      imgEl.style.transform = '';
    }
    if (state.activePtzCamId === c.id) {
      document.getElementById('btn-ptz-rec-label').textContent = st.recording ? 'Parar REC' : 'Gravar';
    }
  }
}

function showTileMessage(tile, msg, isErr = false) {
  const el = tile.querySelector('[data-role="msg"]');
  if (!el) return;
  if (!msg) {
    el.classList.add('hidden');
    el.innerHTML = '';
    return;
  }
  el.classList.remove('hidden');
  el.classList.toggle('error', isErr);
  el.innerHTML = isErr
    ? `<span>${esc(msg)}</span>`
    : `<div class="spinner"></div><span>${esc(msg)}</span>`;
}

function startPlayer(camId, tile) {
  const video = tile.querySelector('[data-role="video"]');
  const img = tile.querySelector('[data-role="mjpeg"]');

  if (state.streamMode === 'mjpeg') {
    video.classList.add('hidden');
    img.classList.remove('hidden');
    showTileMessage(tile, '');
    img.src = `/api/cameras/${camId}/live/mjpeg?t=${Date.now()}`;
    img.onerror = () => showTileMessage(tile, 'Stream MJPEG indisponível ainda — reconectando...', true);
    state.players.set(camId, { alive: true, video, img });
    return;
  }

  video.classList.remove('hidden');
  img.classList.add('hidden');
  if (!('MediaSource' in window)) {
    startMjpegFallback(camId, tile);
    return;
  }

  const p = { alive: true, video, img, ws: null, ms: null, sb: null, queue: [], retryTimer: null, useH264: false };
  state.players.set(camId, p);
  connectMseWs(camId, tile, p, false);
}

function startMjpegFallback(camId, tile) {
  const video = tile.querySelector('[data-role="video"]');
  const img = tile.querySelector('[data-role="mjpeg"]');
  video.classList.add('hidden');
  img.classList.remove('hidden');
  showTileMessage(tile, '');
  img.src = `/api/cameras/${camId}/live/mjpeg?t=${Date.now()}`;
}

function connectMseWs(camId, tile, p, forceH264 = false) {
  if (!p.alive) return;
  p.useH264 = forceH264;
  showTileMessage(tile, forceH264 ? 'Ativando H.264 compatível...' : 'Conectando transmissão...');
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const ep = forceH264 ? 'live/h264/ws' : 'live/ws';
  const ws = new WebSocket(`${proto}://${location.host}/api/cameras/${camId}/${ep}`);
  ws.binaryType = 'arraybuffer';
  p.ws = ws;
  p.queue = [];
  p.sb = null;
  let switchedProtocol = false;

  const scheduleRetry = (ms = 2500) => {
    if (!p.alive || switchedProtocol) return;
    if (p.retryTimer) clearTimeout(p.retryTimer);
    p.retryTimer = setTimeout(() => connectMseWs(camId, tile, p, p.useH264), ms);
  };

  ws.onmessage = (ev) => {
    if (!p.alive) return;
    if (typeof ev.data === 'string') {
      try {
        const msg = JSON.parse(ev.data);
        if (msg.type === 'error') {
          if (forceH264) {
            switchedProtocol = true;
            ws.close();
            p.alive = false;
            startMjpegFallback(camId, tile);
            return;
          }
          showTileMessage(tile, msg.message || 'Aguardando stream da câmera...', true);
          ws.close();
          return;
        }
        if (msg.type === 'init') {
          const mime = msg.mime || 'video/mp4; codecs="avc1.42e01e"';
          const isHevc = /hvc1|hev1/i.test(mime);
          const supported = MediaSource.isTypeSupported(mime);
          if (!supported || (state.streamMode === 'auto' && isHevc && !forceH264 && !supportsHevcReliably(mime))) {
            if (!forceH264) {
              switchedProtocol = true;
              ws.close();
              connectMseWs(camId, tile, p, true);
              return;
            }
            switchedProtocol = true;
            showTileMessage(tile, '');
            ws.close();
            p.alive = false;
            startMjpegFallback(camId, tile);
            return;
          }
          const ms = new MediaSource();
          p.ms = ms;
          p.video.src = URL.createObjectURL(ms);
          ms.addEventListener('sourceopen', () => {
            if (!p.alive) return;
            try {
              const sb = ms.addSourceBuffer(mime);
              sb.mode = 'segments';
              p.sb = sb;
              sb.addEventListener('updateend', () => flushQueue(p));
              flushQueue(p);
              showTileMessage(tile, '');
              p.video.play().catch(() => {});
            } catch {
              if (!forceH264) {
                switchedProtocol = true;
                ws.close();
                connectMseWs(camId, tile, p, true);
              } else {
                startMjpegFallback(camId, tile);
              }
            }
          });
        }
      } catch {}
      return;
    }

    p.queue.push(new Uint8Array(ev.data));
    if (p.queue.length > 150) p.queue.splice(0, p.queue.length - 30);
    flushQueue(p);
  };

  ws.onerror = () => { if (!switchedProtocol) showTileMessage(tile, 'Reconectando stream...'); };
  ws.onclose = () => { if (p.alive && !switchedProtocol) scheduleRetry(2500); };
}

function supportsHevcReliably(mime) {
  try {
    return MediaSource.isTypeSupported(mime) && MediaSource.isTypeSupported(mime.replace('hev1', 'hvc1'));
  } catch {
    return false;
  }
}

function flushQueue(p) {
  if (!p.alive || !p.sb || p.sb.updating || !p.ms || p.ms.readyState !== 'open') return;
  if (p.video.buffered.length > 0) {
    const start = p.video.buffered.start(0);
    const end = p.video.buffered.end(p.video.buffered.length - 1);
    const lag = end - p.video.currentTime;
    if (lag > 4.0) {
      p.video.currentTime = Math.max(start, end - 0.8);
      p.video.playbackRate = 1.0;
    } else if (lag > 1.8) {
      p.video.playbackRate = 1.08;
    } else {
      p.video.playbackRate = 1.0;
    }
    if (end - start > 10 && !p.sb.updating) {
      try { p.sb.remove(start, end - 4); return; } catch {}
    }
  }
  const chunk = p.queue.shift();
  if (!chunk) return;
  try { p.sb.appendBuffer(chunk); } catch {}
}

function toggleAudio(camId, btn) {
  const tile = document.querySelector(`.cam-tile[data-id="${CSS.escape(camId)}"]`);
  if (!tile) return;
  const video = tile.querySelector('[data-role="video"]');
  video.muted = !video.muted;
  btn.innerHTML = video.muted ? ICONS.volOff : ICONS.volOn;
  btn.classList.toggle('active', !video.muted);
  if (!video.muted) video.play().catch(() => {});
}

async function toggleManualRecord(camId) {
  const cam = state.cameras.find((c) => c.id === camId);
  const active = cam?.status?.recording;
  try {
    await api(`/api/cameras/${camId}/record/${active ? 'stop' : 'start'}`, { method: 'POST' });
    toast(active ? 'Parada da gravação manual solicitada.' : 'Gravação manual iniciada!');
    await loadCameras(false);
  } catch (e) { toast(e.message, true); }
}

function downloadSnapshot(camId) {
  const a = document.createElement('a');
  a.href = `/api/cameras/${camId}/snapshot.jpg?t=${Date.now()}`;
  a.download = `snapshot_${camId.slice(0, 6)}.jpg`;
  a.click();
}

// PTZ Drawer
async function openPtzDrawer(camId) {
  state.activePtzCamId = camId;
  const cam = state.cameras.find((c) => c.id === camId);
  document.getElementById('ptz-drawer').classList.remove('hidden');
  document.getElementById('ptz-cam-name').textContent = cam ? cam.name : camId;
  document.getElementById('ptz-mode-badge').textContent = `modo: ${cam?.status?.ptz_mode || 'none'}`;
  document.getElementById('ptz-coords').textContent = `${(cam?.status?.virtual_ptz?.zoom ?? 1).toFixed(2)}×`;
  document.getElementById('talk-status').textContent = '';
  await loadPresets(camId);
}
// PTZ Speed & Pulse duration (persisted in localStorage, gentle defaults)
function initPtzControls() {
  const sp = document.getElementById('ptz-speed');
  const du = document.getElementById('ptz-duration');
  try {
    const savedSp = Number(localStorage.getItem('vms_ptz_speed'));
    const savedDu = Number(localStorage.getItem('vms_ptz_duration'));
    if (savedSp >= 1 && savedSp <= 8) sp.value = savedSp;
    if (savedDu >= 100 && savedDu <= 1200) du.value = savedDu;
  } catch {}
  const sync = () => {
    document.getElementById('ptz-speed-val').textContent = sp.value;
    document.getElementById('ptz-duration-val').textContent = `${du.value} ms`;
    try {
      localStorage.setItem('vms_ptz_speed', sp.value);
      localStorage.setItem('vms_ptz_duration', du.value);
    } catch {}
  };
  sp.addEventListener('input', sync);
  du.addEventListener('input', sync);
  sync();
}
initPtzControls();

function getPtzTuning() {
  const speed = Number(document.getElementById('ptz-speed').value) || 2;
  const duration_ms = Number(document.getElementById('ptz-duration').value) || 200;
  return { scale: speed / 8.0, duration_ms };
}

document.getElementById('btn-close-ptz').addEventListener('click', () => {
  document.getElementById('ptz-drawer').classList.add('hidden');
  state.activePtzCamId = null;
});
document.querySelectorAll('.ptz-compass [data-pan]').forEach((btn) => {
  btn.addEventListener('click', async () => {
    if (!state.activePtzCamId) return;
    const { scale, duration_ms } = getPtzTuning();
    const dx = Math.sign(Number(btn.dataset.pan));
    const dy = Math.sign(Number(btn.dataset.tilt));
    try {
      await api(`/api/cameras/${state.activePtzCamId}/ptz`, {
        method: 'POST',
        body: JSON.stringify({
          action: 'move',
          pan: dx * scale,
          tilt: dy * scale,
          zoom: 0,
          duration_ms,
        }),
      });
      await loadCameras(false);
    } catch (e) { toast(e.message, true); }
  });
});
document.getElementById('btn-ptz-home').addEventListener('click', async () => {
  if (!state.activePtzCamId) return;
  try { await api(`/api/cameras/${state.activePtzCamId}/ptz`, { method: 'POST', body: JSON.stringify({ action: 'home' }) }); await loadCameras(false); }
  catch (e) { toast(e.message, true); }
});
document.getElementById('btn-ptz-stop').addEventListener('click', async () => {
  if (!state.activePtzCamId) return;
  try { await api(`/api/cameras/${state.activePtzCamId}/ptz`, { method: 'POST', body: JSON.stringify({ action: 'stop' }) }); }
  catch (e) { toast(e.message, true); }
});
for (const [btnId, z] of [['btn-zoom-in', 1], ['btn-zoom-out', -1]]) {
  document.getElementById(btnId).addEventListener('click', async () => {
    if (!state.activePtzCamId) return;
    const { scale, duration_ms } = getPtzTuning();
    try {
      await api(`/api/cameras/${state.activePtzCamId}/ptz`, {
        method: 'POST',
        body: JSON.stringify({ action: 'move', pan: 0, tilt: 0, zoom: z * scale, duration_ms }),
      });
      await loadCameras(false);
    } catch (e) { toast(e.message, true); }
  });
}
document.getElementById('btn-ptz-rec').addEventListener('click', () => { if (state.activePtzCamId) toggleManualRecord(state.activePtzCamId); });
document.getElementById('btn-ptz-talk').addEventListener('click', async () => {
  if (!state.activePtzCamId) return;
  try {
    const res = await fetch(`/api/cameras/${state.activePtzCamId}/talk`, { method: 'POST', body: new Uint8Array([0, 0, 0, 0]) });
    const j = await res.json();
    document.getElementById('talk-status').textContent = j.message || 'Pronto';
  } catch (e) { toast(e.message, true); }
});

async function loadPresets(camId) {
  const host = document.getElementById('preset-list');
  host.innerHTML = `<div class="muted-note">Carregando presets...</div>`;
  try {
    const data = await api(`/api/cameras/${camId}/ptz/presets`);
    const list = data.presets || [];
    if (!list.length) { host.innerHTML = `<div class="muted-note">Nenhum preset salvo.</div>`; return; }
    host.innerHTML = list.map((p) => `
      <div class="preset-item">
        <span>${esc(p.name)}</span>
        <div style="display:flex;gap:4px;">
          <button class="micro-btn" data-goto="${esc(p.token)}">Ir</button>
          <button class="micro-btn" data-del="${esc(p.token)}" title="Remover">✕</button>
        </div>
      </div>`).join('');
    host.querySelectorAll('[data-goto]').forEach((b) => b.addEventListener('click', async () => {
      try { await api(`/api/cameras/${camId}/ptz`, { method: 'POST', body: JSON.stringify({ action: 'goto_preset', token: b.dataset.goto }) }); await loadCameras(false); }
      catch (e) { toast(e.message, true); }
    }));
    host.querySelectorAll('[data-del]').forEach((b) => b.addEventListener('click', async () => {
      try { await api(`/api/cameras/${camId}/ptz`, { method: 'POST', body: JSON.stringify({ action: 'remove_preset', token: b.dataset.del }) }); await loadPresets(camId); }
      catch (e) { toast(e.message, true); }
    }));
  } catch (e) { host.innerHTML = `<div class="muted-note">${esc(e.message)}</div>`; }
}
document.getElementById('btn-save-preset').addEventListener('click', async () => {
  if (!state.activePtzCamId) return;
  const input = document.getElementById('preset-name-input');
  const name = input.value.trim();
  if (!name) return toast('Digite um nome para o preset.', true);
  try {
    await api(`/api/cameras/${state.activePtzCamId}/ptz`, { method: 'POST', body: JSON.stringify({ action: 'set_preset', name }) });
    input.value = '';
    toast('Preset salvo!');
    await loadPresets(state.activePtzCamId);
  } catch (e) { toast(e.message, true); }
});

// Recordings
document.getElementById('btn-refresh-recs').addEventListener('click', loadRecordings);
document.getElementById('rec-filter-cam').addEventListener('change', loadRecordings);
document.querySelectorAll('#rec-trigger-filter .seg-btn').forEach((btn) => {
  btn.addEventListener('click', () => {
    state.recTriggerFilter = btn.dataset.trigger;
    document.querySelectorAll('#rec-trigger-filter .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
    loadRecordings();
  });
});

function updateBulkDeleteUi() {
  const n = state.selectedRecIds.size;
  const btn = document.getElementById('btn-rec-bulk-delete');
  btn.classList.toggle('hidden', n === 0);
  document.getElementById('rec-selected-count').textContent = n;
  const allBtn = document.getElementById('btn-rec-select-all');
  const allSelected = state.lastRecList.length > 0 && state.lastRecList.every((r) => state.selectedRecIds.has(r.id));
  allBtn.textContent = allSelected ? 'Limpar seleção' : 'Selecionar todas';
}

document.getElementById('btn-rec-select-all').addEventListener('click', () => {
  const allSelected = state.lastRecList.length > 0 && state.lastRecList.every((r) => state.selectedRecIds.has(r.id));
  if (allSelected) state.selectedRecIds.clear();
  else state.lastRecList.forEach((r) => state.selectedRecIds.add(r.id));
  document.querySelectorAll('.rec-check').forEach((chk) => {
    chk.checked = state.selectedRecIds.has(chk.dataset.id);
  });
  updateBulkDeleteUi();
});

document.getElementById('btn-rec-bulk-delete').addEventListener('click', async () => {
  const ids = [...state.selectedRecIds];
  if (!ids.length) return;
  if (!confirm(`Excluir ${ids.length} gravação(ões) do disco?`)) return;
  try {
    const res = await api('/api/recordings/bulk-delete', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
    state.selectedRecIds.clear();
    toast(`${res.deleted} gravação(ões) removida(s)!`);
    await loadRecordings();
    refreshStats();
  } catch (e) { toast(e.message, true); }
});

async function loadRecordings() {
  const cid = document.getElementById('rec-filter-cam').value;
  const q = cid ? `?camera_id=${encodeURIComponent(cid)}&limit=120` : '?limit=120';
  try {
    const raw = await api(`/api/recordings${q}`);
    const list = state.recTriggerFilter ? raw.filter((r) => r.trigger === state.recTriggerFilter) : raw;
    state.lastRecList = list;
    const validIds = new Set(list.map((r) => r.id));
    for (const id of [...state.selectedRecIds]) {
      if (!validIds.has(id)) state.selectedRecIds.delete(id);
    }
    updateBulkDeleteUi();
    document.getElementById('rec-summary').textContent = `${list.length} gravações`;
    const host = document.getElementById('rec-list');
    if (!list.length) {
      host.innerHTML = `<div class="empty-state">${ICONS.camEmpty}<strong>Nenhuma gravação encontrada</strong><span>Use o botão REC no vídeo ao vivo ou ative gravação por movimento/contínua.</span></div>`;
      return;
    }
    host.innerHTML = list.map((r) => `
      <div class="rec-item ${esc(r.trigger)} ${state.activeRecId === r.id ? 'active' : ''}" data-id="${esc(r.id)}">
        <div style="display:flex;align-items:center;gap:10px;min-width:0;flex:1;">
          <input type="checkbox" class="rec-check" data-id="${esc(r.id)}" ${state.selectedRecIds.has(r.id) ? 'checked' : ''} onclick="event.stopPropagation()" aria-label="Selecionar gravação" />
          <div style="min-width:0;">
            <div class="rec-title">
              <span>${esc(r.camera_name)}</span>
              <span class="tag ${esc(r.trigger)}">${esc(r.trigger)}</span>
              ${r.status === 'recording' ? '<span class="tag manual">gravando</span>' : ''}
            </div>
            <div class="rec-sub">${esc(fmtDate(r.started_at))} · ${fmtDuration(r.duration_secs)} · ${fmtBytes(r.size_bytes)}</div>
          </div>
        </div>
        <div style="display:flex;gap:4px;flex-shrink:0;">
          <a class="icon-btn" href="/api/recordings/${esc(r.id)}/file" download="${esc(r.filename)}" onclick="event.stopPropagation()" title="Baixar MP4">${ICONS.download}</a>
          <button class="icon-btn" data-del-rec="${esc(r.id)}" title="Excluir">${ICONS.trash}</button>
        </div>
      </div>`).join('');

    host.querySelectorAll('.rec-check').forEach((chk) => {
      chk.addEventListener('change', () => {
        if (chk.checked) state.selectedRecIds.add(chk.dataset.id);
        else state.selectedRecIds.delete(chk.dataset.id);
        updateBulkDeleteUi();
      });
    });
    host.querySelectorAll('.rec-item').forEach((el) => {
      el.addEventListener('click', () => {
        const r = list.find((x) => x.id === el.dataset.id);
        playRecording(r);
        host.querySelectorAll('.rec-item').forEach((x) => x.classList.toggle('active', x === el));
      });
    });
    host.querySelectorAll('[data-del-rec]').forEach((b) => {
      b.addEventListener('click', async (ev) => {
        ev.stopPropagation();
        if (!confirm('Excluir esta gravação do disco?')) return;
        try { await api(`/api/recordings/${b.dataset.delRec}`, { method: 'DELETE' }); toast('Gravação e evento vinculados removidos.'); loadRecordings(); refreshStats(); }
        catch (e) { toast(e.message, true); }
      });
    });
    return list;
  } catch (e) { toast(e.message, true); return []; }
}

function playRecording(r) {
  if (!r) return;
  state.activeRecId = r.id;
  document.getElementById('rec-player-empty').classList.add('hidden');
  const video = document.getElementById('rec-player');
  video.src = `/api/recordings/${r.id}/file`;
  video.play().catch(() => {});
  document.getElementById('rec-player-meta').innerHTML =
    `<div><strong>${esc(r.camera_name)}</strong> <span class="tag ${esc(r.trigger)}">${esc(r.trigger)}</span></div>` +
    `<div class="mono muted">${esc(fmtDate(r.started_at))} · ${fmtDuration(r.duration_secs)} · ${fmtBytes(r.size_bytes)}</div>`;
}

// Events
document.getElementById('btn-refresh-events').addEventListener('click', loadEvents);
document.getElementById('evt-filter-cam').addEventListener('change', loadEvents);

function updateEventBulkUi() {
  const n = state.selectedEvtIds.size;
  const btn = document.getElementById('btn-evt-bulk-delete');
  btn.classList.toggle('hidden', n === 0);
  document.getElementById('evt-selected-count').textContent = n;
  const allBtn = document.getElementById('btn-evt-select-all');
  const allSelected = state.lastEvtList.length > 0 && state.lastEvtList.every((e) => state.selectedEvtIds.has(e.id));
  allBtn.textContent = allSelected ? 'Limpar seleção' : 'Selecionar todos';
}

document.getElementById('btn-evt-select-all').addEventListener('click', () => {
  const allSelected = state.lastEvtList.length > 0 && state.lastEvtList.every((e) => state.selectedEvtIds.has(e.id));
  if (allSelected) state.selectedEvtIds.clear();
  else state.lastEvtList.forEach((e) => state.selectedEvtIds.add(e.id));
  document.querySelectorAll('.evt-check').forEach((chk) => {
    chk.checked = state.selectedEvtIds.has(chk.dataset.id);
  });
  updateEventBulkUi();
});

document.getElementById('btn-evt-bulk-delete').addEventListener('click', async () => {
  const ids = [...state.selectedEvtIds];
  if (!ids.length) return;
  if (!confirm(`Excluir ${ids.length} evento(s) e seus snapshots?`)) return;
  try {
    const res = await api('/api/events/bulk-delete', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });
    state.selectedEvtIds.clear();
    toast(`${res.deleted} evento(s) removido(s)!`);
    await loadEvents();
    refreshStats();
  } catch (e) { toast(e.message, true); }
});

document.getElementById('btn-evt-clear-all').addEventListener('click', async () => {
  const cid = document.getElementById('evt-filter-cam').value || null;
  const msg = cid ? 'Limpar todos os eventos desta câmera?' : 'Limpar TODOS os eventos e snapshots?';
  if (!confirm(msg)) return;
  try {
    const res = await api('/api/events/clear', {
      method: 'POST',
      body: JSON.stringify({ camera_id: cid }),
    });
    state.selectedEvtIds.clear();
    toast(`${res.deleted} evento(s) removido(s)!`);
    await loadEvents();
    refreshStats();
  } catch (e) { toast(e.message, true); }
});

async function loadEvents() {
  const cid = document.getElementById('evt-filter-cam').value;
  const q = cid ? `?camera_id=${encodeURIComponent(cid)}&limit=120` : '?limit=120';
  try {
    const list = await api(`/api/events${q}`);
    state.lastEvtList = list;
    const validIds = new Set(list.map((e) => e.id));
    for (const id of [...state.selectedEvtIds]) {
      if (!validIds.has(id)) state.selectedEvtIds.delete(id);
    }
    updateEventBulkUi();
    document.getElementById('evt-summary').textContent = `${list.length} eventos`;
    const host = document.getElementById('events-grid');
    if (!list.length) {
      host.innerHTML = `<div class="empty-state">${ICONS.camEmpty}<strong>Nenhum movimento detectado</strong><span>Quando o detector identificar movimento nas câmeras ativas, os eventos aparecerão aqui com snapshot.</span></div>`;
      return;
    }
    host.innerHTML = list.map((e) => `
      <div class="event-card">
        <div class="event-thumb">
          ${e.snapshot_file
            ? `<img src="/api/events/${encodeURIComponent(e.snapshot_file)}/snapshot" alt="Snapshot do evento" loading="lazy" />`
            : `<div style="width:100%;height:100%;display:grid;place-items:center;color:#556">Sem snapshot</div>`}
          <label class="evt-check-wrap" title="Selecionar evento">
            <input type="checkbox" class="rec-check evt-check" data-id="${esc(e.id)}" ${state.selectedEvtIds.has(e.id) ? 'checked' : ''} />
          </label>
          <span class="event-score-badge">score ${Math.round(e.score)}</span>
        </div>
        <div class="event-body">
          <div class="event-title">${esc(e.camera_name)}</div>
          <div class="event-meta">${esc(fmtDate(e.detected_at))} · área ${e.area_percent}%</div>
          ${(e.labels || []).length ? `<div class="event-labels">${e.labels.map((l) => `<span class="evt-label-pill">${esc(l)}</span>`).join('')}</div>` : ''}
          <div class="score-bar"><span style="width:${Math.min(100, Math.max(8, e.score))}%"></span></div>
          <div class="event-actions">
            ${e.recording_id
              ? `<button class="btn btn-secondary btn-sm" data-open-rec="${esc(e.recording_id)}">${ICONS.play}<span>Assistir clipe</span></button>`
              : `<span class="muted-note">Sem vídeo vinculado</span>`}
            <button class="icon-btn" data-del-evt="${esc(e.id)}" title="Excluir evento">${ICONS.trash}</button>
          </div>
        </div>
      </div>`).join('');
    host.querySelectorAll('.evt-check').forEach((chk) => {
      chk.addEventListener('change', () => {
        if (chk.checked) state.selectedEvtIds.add(chk.dataset.id);
        else state.selectedEvtIds.delete(chk.dataset.id);
        updateEventBulkUi();
      });
    });
    host.querySelectorAll('[data-del-evt]').forEach((b) => {
      b.addEventListener('click', async () => {
        if (!confirm('Excluir este evento e o snapshot dele?')) return;
        try {
          await api(`/api/events/${b.dataset.delEvt}`, { method: 'DELETE' });
          state.selectedEvtIds.delete(b.dataset.delEvt);
          toast('Evento removido.');
          await loadEvents();
          refreshStats();
        } catch (e) { toast(e.message, true); }
      });
    });
    host.querySelectorAll('[data-open-rec]').forEach((b) => {
      b.addEventListener('click', async () => {
        switchTab('recordings');
        const listRecs = await loadRecordings();
        const found = listRecs.find((x) => x.id === b.dataset.openRec);
        playRecording(found || { id: b.dataset.openRec, camera_name: 'Evento', trigger: 'motion', started_at: '', duration_secs: 0, size_bytes: 0 });
      });
    });
  } catch (e) { toast(e.message, true); }
}

// Discover
document.getElementById('btn-run-discover').addEventListener('click', async () => {
  const statusEl = document.getElementById('discover-status');
  const host = document.getElementById('discover-list');
  const orb = document.getElementById('radar-orb');
  const scanLan = document.getElementById('chk-scan-lan').checked;
  orb.classList.add('scanning');
  statusEl.textContent = 'Varrendo a rede local (WS-Discovery + TCP)...';
  host.innerHTML = '';
  try {
    const res = await api('/api/discover', { method: 'POST', body: JSON.stringify({ scan_lan: scanLan }) });
    const devs = res.devices || [];
    statusEl.textContent = devs.length
      ? `${devs.length} dispositivo(s) encontrado(s).`
      : 'Nenhuma câmera respondeu na LAN. Verifique se estão na mesma sub-rede ou adicione manualmente.';
    host.innerHTML = devs.map((d, i) => `
      <div class="discover-card">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
          <div>
            <strong>${esc(d.name || d.model || d.ip)}</strong>
            <div class="muted-note mono" style="font-size:11px;">${esc(d.ip)} · portas ${(d.ports || []).join(', ')}</div>
          </div>
          <button class="btn btn-primary btn-sm" data-add-idx="${i}">Adicionar</button>
        </div>
        ${(d.onvif_xaddrs || [])[0] ? `<code>${esc(d.onvif_xaddrs[0])}</code>` : ''}
        ${(d.suggested_rtsp_urls || [])[0] ? `<code style="cursor:pointer" title="Clique para copiar" data-copy="${esc(d.suggested_rtsp_urls[0])}">${esc(d.suggested_rtsp_urls[0])}</code>` : ''}
      </div>`).join('');
    host.querySelectorAll('[data-copy]').forEach((el) => el.addEventListener('click', () => {
      navigator.clipboard?.writeText(el.dataset.copy).then(() => toast('URL copiada!'));
    }));
    host.querySelectorAll('[data-add-idx]').forEach((b) => b.addEventListener('click', () => {
      const d = devs[Number(b.dataset.addIdx)];
      const proto = (d.protocols || []).includes('onvif') ? 'onvif' : ((d.protocols || []).includes('dvrip') ? 'dvrip' : 'rtsp');
      const suggested = (d.suggested_rtsp_urls || [])[0] || '';
      openCameraModal(null, {
        name: d.name || d.model || `Câmera ${d.ip}`,
        protocol: proto,
        host: d.ip,
        port: proto === 'dvrip' ? 34567 : ((d.ports || []).includes(554) ? 554 : 80),
        onvif_xaddr: (d.onvif_xaddrs || [])[0] || '',
        rtsp_url: proto === 'rtsp' && !suggested.includes('SENHA') ? suggested : '',
      });
    }));
  } catch (e) {
    statusEl.textContent = `Erro: ${e.message}`;
  } finally {
    orb.classList.remove('scanning');
  }
});

// Settings & Diagnostics
async function loadSettingsAndDiag() {
  try {
    const [settings, stats] = await Promise.all([api('/api/settings'), api('/api/system/stats')]);
    document.getElementById('set-max-gb').value = settings.max_storage_gb;
    document.getElementById('set-retention-days').value = settings.retention_days;
    document.getElementById('set-segment-secs').value = settings.default_segment_secs;
    document.getElementById('set-compression').value = settings.recording_compression || 'max_av1';
    const quotaPct = Math.min(100, Math.round((stats.recordings_bytes / (settings.max_storage_gb * 1024 * 1024 * 1024)) * 100));
    const diskPct = stats.disk_total_gb ? Math.round((stats.disk_used_gb / stats.disk_total_gb) * 100) : 0;
    document.getElementById('settings-kpis').innerHTML = `
      <div class="kpi-card">
        <div class="kpi-label">Memória do VMS (Rust)</div>
        <div class="kpi-value">${stats.process_memory_mb} MB</div>
        <div class="kpi-sub">Sistema: ${stats.memory_used_mb} / ${stats.memory_total_mb} MB</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Uso de CPU</div>
        <div class="kpi-value">${stats.cpu_percent}%</div>
        <div class="kpi-sub">Uptime: ${fmtDuration(stats.app_uptime_secs)}</div>
        <div class="kpi-bar"><span style="width:${Math.min(100, stats.cpu_percent)}%"></span></div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Gravações vs Cota</div>
        <div class="kpi-value">${fmtBytes(stats.recordings_bytes)}</div>
        <div class="kpi-sub">${stats.recordings_count} clipes · limite ${settings.max_storage_gb} GB</div>
        <div class="kpi-bar"><span style="width:${Math.max(quotaPct, stats.recordings_count ? 2 : 0)}%"></span></div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Disco Local</div>
        <div class="kpi-value">${diskPct}%</div>
        <div class="kpi-sub">${stats.disk_used_gb} / ${stats.disk_total_gb} GB · FFmpeg ${stats.ffmpeg_available ? 'OK' : 'ausente'} · ${esc(stats.live_h264_encoder || 'libx264')} · IA ${stats.ai_available ? 'ONNX OK' : 'off'}</div>
        <div class="kpi-bar"><span style="width:${diskPct}%"></span></div>
      </div>`;
  } catch (e) { toast(e.message, true); }
}

document.getElementById('settings-form').addEventListener('submit', async (ev) => {
  ev.preventDefault();
  try {
    await api('/api/settings', {
      method: 'PUT',
      body: JSON.stringify({
        max_storage_gb: Number(document.getElementById('set-max-gb').value),
        retention_days: Number(document.getElementById('set-retention-days').value),
        default_segment_secs: Number(document.getElementById('set-segment-secs').value),
        motion_check_fps: 2.0,
        ffmpeg_hwaccel: 'none',
        recording_compression: document.getElementById('set-compression').value,
      }),
    });
    toast('Configurações salvas!');
    loadSettingsAndDiag();
  } catch (e) { toast(e.message, true); }
});

document.getElementById('btn-compact-now').addEventListener('click', async () => {
  try {
    // Save current selector first so batch compact uses what is displayed
    await api('/api/settings', {
      method: 'PUT',
      body: JSON.stringify({
        max_storage_gb: Number(document.getElementById('set-max-gb').value),
        retention_days: Number(document.getElementById('set-retention-days').value),
        default_segment_secs: Number(document.getElementById('set-segment-secs').value),
        motion_check_fps: 2.0,
        ffmpeg_hwaccel: 'none',
        recording_compression: document.getElementById('set-compression').value,
      }),
    });
    const res = await api('/api/recordings/compact', { method: 'POST' });
    toast(`${res.queued} gravação(ões) na fila de compactação (${res.preset}).`);
    setTimeout(loadSettingsAndDiag, 6000);
  } catch (e) { toast(e.message, true); }
});

// Camera Modal & Visual ROI Zone Picker
document.getElementById('btn-add-camera').addEventListener('click', () => openCameraModal(null));
document.getElementById('btn-sidebar-add').addEventListener('click', () => openCameraModal(null));
document.getElementById('btn-close-modal').addEventListener('click', closeCameraModal);
document.getElementById('btn-cancel-modal').addEventListener('click', closeCameraModal);
document.getElementById('cam-protocol').addEventListener('change', syncModalFields);
document.getElementById('cam-mot-sens').addEventListener('input', (e) => {
  document.getElementById('sens-val').textContent = e.target.value;
});
document.getElementById('cam-ai-conf').addEventListener('input', (e) => {
  document.getElementById('ai-conf-val').textContent = `${e.target.value}%`;
});
document.querySelectorAll('#roi-draw-mode .seg-btn').forEach((b) => {
  b.addEventListener('click', () => {
    state.roiDrawMode = b.dataset.draw;
    document.querySelectorAll('#roi-draw-mode .seg-btn').forEach((x) => x.classList.toggle('active', x === b));
  });
});

function syncModalFields() {
  const p = document.getElementById('cam-protocol').value;
  document.getElementById('row-host-port').classList.toggle('hidden', p === 'test_pattern');
  document.getElementById('row-creds').classList.toggle('hidden', p === 'test_pattern');
  document.getElementById('row-rtsp').classList.toggle('hidden', p === 'test_pattern');
  document.getElementById('row-onvif').classList.toggle('hidden', p !== 'onvif' && p !== 'rtsp');
  document.getElementById('row-dvrip').classList.toggle('hidden', p !== 'dvrip');
  document.getElementById('row-p2p').classList.toggle('hidden', p !== 'p2p_bridge');
}

function renderRoiRect() {
  const rect = document.getElementById('roi-rect');
  if (!state.roiDraft) { rect.classList.add('hidden'); }
  else {
    const z = state.roiDraft;
    rect.classList.remove('hidden');
    rect.style.left = `${(z.x * 100).toFixed(2)}%`;
    rect.style.top = `${(z.y * 100).toFixed(2)}%`;
    rect.style.width = `${(z.w * 100).toFixed(2)}%`;
    rect.style.height = `${(z.h * 100).toFixed(2)}%`;
  }
  const exLayer = document.getElementById('roi-excludes-layer');
  exLayer.innerHTML = (state.excludeDraft || []).map((z) =>
    `<div class="roi-exclude-rect" style="left:${(z.x*100).toFixed(2)}%;top:${(z.y*100).toFixed(2)}%;width:${(z.w*100).toFixed(2)}%;height:${(z.h*100).toFixed(2)}%;"></div>`
  ).join('');
}

(() => {
  const canvas = document.getElementById('roi-canvas');
  let start = null;
  let activeExcludeIdx = -1;
  const rel = (ev) => {
    const r = canvas.getBoundingClientRect();
    return {
      x: Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width)),
      y: Math.max(0, Math.min(1, (ev.clientY - r.top) / r.height)),
    };
  };
  canvas.addEventListener('pointerdown', (ev) => {
    start = rel(ev);
    canvas.setPointerCapture(ev.pointerId);
    if (state.roiDrawMode === 'exclude') {
      state.excludeDraft.push({ x: start.x, y: start.y, w: 0.02, h: 0.02 });
      activeExcludeIdx = state.excludeDraft.length - 1;
    } else {
      activeExcludeIdx = -1;
    }
  });
  canvas.addEventListener('pointermove', (ev) => {
    if (!start) return;
    const cur = rel(ev);
    const box = {
      x: Math.min(start.x, cur.x),
      y: Math.min(start.y, cur.y),
      w: Math.max(0.02, Math.abs(cur.x - start.x)),
      h: Math.max(0.02, Math.abs(cur.y - start.y)),
    };
    if (activeExcludeIdx >= 0) state.excludeDraft[activeExcludeIdx] = box;
    else state.roiDraft = box;
    renderRoiRect();
  });
  canvas.addEventListener('pointerup', () => { start = null; activeExcludeIdx = -1; });
  document.getElementById('btn-clear-roi').addEventListener('click', () => {
    state.roiDraft = null;
    renderRoiRect();
  });
  document.getElementById('btn-clear-exclude').addEventListener('click', () => {
    state.excludeDraft = [];
    renderRoiRect();
  });
})();

function openCameraModal(cam = null, prefill = null) {
  const m = cam?.motion || {};
  document.getElementById('modal-title').textContent = cam ? 'Editar Câmera' : 'Nova Câmera';
  document.getElementById('cam-id').value = cam?.id || '';
  document.getElementById('cam-name').value = cam?.name || prefill?.name || '';
  document.getElementById('cam-protocol').value = cam?.protocol || prefill?.protocol || 'rtsp';
  document.getElementById('cam-host').value = cam?.host || prefill?.host || '';
  document.getElementById('cam-port').value = cam?.port || prefill?.port || 554;
  document.getElementById('cam-channel').value = cam?.channel || 1;
  document.getElementById('cam-user').value = cam?.username || 'admin';
  document.getElementById('cam-pass').value = '';
  document.getElementById('cam-pass-hint').textContent = cam?.has_password ? '(salva)' : '';
  document.getElementById('cam-rtsp').value = cam?.rtsp_url_masked?.includes('****') ? '' : (cam?.rtsp_url_masked || prefill?.rtsp_url || '');
  document.getElementById('cam-substream').value = cam?.substream_url_masked?.includes('****') ? '' : (cam?.substream_url_masked || '');
  document.getElementById('cam-onvif-xaddr').value = cam?.onvif_xaddr || prefill?.onvif_xaddr || '';
  document.getElementById('cam-onvif-profile').value = cam?.onvif_profile_token || '';
  document.getElementById('cam-p2p-id').value = cam?.p2p_cloud_id || '';
  document.getElementById('cam-record-mode').value = cam?.record_mode || 'motion';
  document.getElementById('cam-transport').value = cam?.rtsp_transport || 'tcp';
  document.getElementById('cam-segment').value = cam?.segment_secs || 60;
  document.getElementById('cam-enabled').checked = cam ? !!cam.enabled : true;
  document.getElementById('cam-audio').checked = cam ? !!cam.audio_enabled : true;
  document.getElementById('cam-ptz').checked = cam ? !!cam.ptz_enabled : false;
  document.getElementById('cam-mot-enabled').checked = m.enabled !== false;
  const sens = m.sensitivity ?? 60;
  document.getElementById('cam-mot-sens').value = sens;
  document.getElementById('sens-val').textContent = sens;
  document.getElementById('cam-mot-area').value = m.min_area_percent ?? 4.0;
  document.getElementById('cam-mot-max-area').value = m.max_area_percent ?? 65;
  document.getElementById('cam-mot-frames').value = m.min_consecutive_frames ?? 2;
  document.getElementById('cam-mot-cooldown').value = m.cooldown_secs ?? 15;
  document.getElementById('cam-mot-pre').value = m.pre_buffer_secs ?? 6;
  document.getElementById('cam-mot-post').value = m.post_record_secs ?? 12;
  document.getElementById('cam-sched-enabled').checked = !!m.schedule_enabled;
  document.getElementById('cam-sched-start').value = m.schedule_start || '00:00';
  document.getElementById('cam-sched-end').value = m.schedule_end || '23:59';
  document.getElementById('cam-ai-enabled').checked = !!m.ai_enabled;
  const confPct = Math.round((m.ai_confidence ?? 0.40) * 100);
  document.getElementById('cam-ai-conf').value = confPct;
  document.getElementById('ai-conf-val').textContent = `${confPct}%`;
  const aiClasses = new Set(m.ai_classes || ['person']);
  document.querySelectorAll('#ai-class-grid input[type="checkbox"]').forEach((chk) => {
    chk.checked = aiClasses.has(chk.value);
  });
  document.getElementById('probe-onvif-msg').textContent = '';
  document.getElementById('probe-dvrip-msg').textContent = '';
  document.getElementById('btn-delete-cam').classList.toggle('hidden', !cam);

  state.roiDraft = m.zone ? { ...m.zone } : null;
  state.excludeDraft = Array.isArray(m.exclude_zones) ? m.exclude_zones.map((z) => ({ ...z })) : [];
  const roiBox = document.getElementById('roi-editor');
  if (cam && cam.status?.has_snapshot) {
    roiBox.classList.remove('hidden');
    document.getElementById('roi-img').src = `/api/cameras/${cam.id}/snapshot.jpg?t=${Date.now()}`;
    renderRoiRect();
  } else {
    roiBox.classList.add('hidden');
  }

  syncModalFields();
  document.getElementById('camera-modal').classList.remove('hidden');
}

function closeCameraModal() {
  document.getElementById('camera-modal').classList.add('hidden');
}

document.getElementById('btn-probe-onvif').addEventListener('click', async () => {
  const msg = document.getElementById('probe-onvif-msg');
  msg.textContent = 'Testando ONVIF...';
  try {
    const xaddr = document.getElementById('cam-onvif-xaddr').value.trim() ||
      `http://${document.getElementById('cam-host').value.trim()}:${document.getElementById('cam-port').value || 80}/onvif/device_service`;
    const res = await api('/api/probe/onvif', {
      method: 'POST',
      body: JSON.stringify({
        xaddr,
        username: document.getElementById('cam-user').value.trim(),
        password: document.getElementById('cam-pass').value,
        profile_token: document.getElementById('cam-onvif-profile').value.trim(),
      }),
    });
    document.getElementById('cam-onvif-xaddr').value = res.xaddr;
    if (res.profiles?.length && !document.getElementById('cam-onvif-profile').value.trim()) {
      document.getElementById('cam-onvif-profile').value = res.profiles[0].token;
    }
    if (res.ptz_supported) document.getElementById('cam-ptz').checked = true;
    msg.textContent = `OK! ${res.profiles.length} perfil(is) · PTZ: ${res.ptz_supported ? 'Sim' : 'Não'}`;
  } catch (e) { msg.textContent = `Falha: ${e.message}`; }
});

document.getElementById('btn-probe-dvrip').addEventListener('click', async () => {
  const msg = document.getElementById('probe-dvrip-msg');
  msg.textContent = 'Conectando na porta 34567...';
  try {
    const res = await api('/api/probe/dvrip', {
      method: 'POST',
      body: JSON.stringify({
        host: document.getElementById('cam-host').value.trim(),
        port: Number(document.getElementById('cam-port').value) || 34567,
        username: document.getElementById('cam-user').value.trim(),
        password: document.getElementById('cam-pass').value,
      }),
    });
    msg.textContent = `OK! Porta RTSP detectada: ${res.rtsp_port}`;
  } catch (e) { msg.textContent = `Falha: ${e.message}`; }
});

document.getElementById('btn-delete-cam').addEventListener('click', async () => {
  const id = document.getElementById('cam-id').value;
  if (!id || !confirm('Remover esta câmera e suas gravações do índice?')) return;
  try { await api(`/api/cameras/${id}`, { method: 'DELETE' }); closeCameraModal(); toast('Câmera removida.'); await loadCameras(true); }
  catch (e) { toast(e.message, true); }
});

document.getElementById('camera-form').addEventListener('submit', async (ev) => {
  ev.preventDefault();
  const id = document.getElementById('cam-id').value;
  const passRaw = document.getElementById('cam-pass').value;
  const existing = id ? state.cameras.find((c) => c.id === id) : null;

  const payload = {
    name: document.getElementById('cam-name').value.trim(),
    protocol: document.getElementById('cam-protocol').value,
    host: document.getElementById('cam-host').value.trim(),
    port: Number(document.getElementById('cam-port').value) || 554,
    channel: Number(document.getElementById('cam-channel').value) || 1,
    username: document.getElementById('cam-user').value.trim(),
    password: passRaw ? passRaw : (id ? null : ''),
    rtsp_url: document.getElementById('cam-rtsp').value.trim() || (existing?.rtsp_url_masked?.includes('****') ? '__KEEP__' : ''),
    substream_url: document.getElementById('cam-substream').value.trim() || (existing?.substream_url_masked?.includes('****') ? '__KEEP__' : ''),
    onvif_xaddr: document.getElementById('cam-onvif-xaddr').value.trim(),
    onvif_profile_token: document.getElementById('cam-onvif-profile').value.trim(),
    p2p_cloud_id: document.getElementById('cam-p2p-id').value.trim(),
    rtsp_transport: document.getElementById('cam-transport').value,
    audio_enabled: document.getElementById('cam-audio').checked,
    record_mode: document.getElementById('cam-record-mode').value,
    segment_secs: Number(document.getElementById('cam-segment').value) || 60,
    ptz_enabled: document.getElementById('cam-ptz').checked,
    enabled: document.getElementById('cam-enabled').checked,
    sort_order: existing?.sort_order ?? state.cameras.length,
    motion: {
      enabled: document.getElementById('cam-mot-enabled').checked,
      sensitivity: Number(document.getElementById('cam-mot-sens').value) || 50,
      min_area_percent: Number(document.getElementById('cam-mot-area').value) || 4.0,
      max_area_percent: Number(document.getElementById('cam-mot-max-area').value) || 65.0,
      min_consecutive_frames: Number(document.getElementById('cam-mot-frames').value) || 2,
      cooldown_secs: Number(document.getElementById('cam-mot-cooldown').value) || 15,
      pre_buffer_secs: Number(document.getElementById('cam-mot-pre').value) || 6,
      post_record_secs: Number(document.getElementById('cam-mot-post').value) || 12,
      zone: state.roiDraft,
      exclude_zones: state.excludeDraft || [],
      schedule_enabled: document.getElementById('cam-sched-enabled').checked,
      schedule_start: document.getElementById('cam-sched-start').value || '00:00',
      schedule_end: document.getElementById('cam-sched-end').value || '23:59',
      ai_enabled: document.getElementById('cam-ai-enabled').checked,
      ai_classes: [...document.querySelectorAll('#ai-class-grid input[type="checkbox"]:checked')].map((c) => c.value),
      ai_confidence: (Number(document.getElementById('cam-ai-conf').value) || 40) / 100,
    },
  };

  try {
    await api(id ? `/api/cameras/${id}` : '/api/cameras', {
      method: id ? 'PUT' : 'POST',
      body: JSON.stringify(payload),
    });
    closeCameraModal();
    toast(id ? 'Câmera atualizada!' : 'Câmera adicionada!');
    await loadCameras(true);
  } catch (e) { toast(e.message, true); }
});

// Stats & Sidebar Health Meters
async function refreshStats() {
  try {
    const s = await api('/api/system/stats');
    state.stats = s;
    const pill = document.getElementById('live-pill');
    pill.classList.toggle('ok', s.cameras_online > 0);
    document.getElementById('stat-cams').textContent = `${s.cameras_online}/${s.cameras_total} online`;
    const recPill = document.getElementById('stat-rec-pill');
    recPill.classList.toggle('hidden', s.cameras_recording === 0);
    document.getElementById('stat-rec-text').textContent = `${s.cameras_recording} gravando`;

    document.getElementById('nav-count-live').textContent = s.cameras_online;
    document.getElementById('nav-count-recs').textContent = s.recordings_count;
    document.getElementById('nav-count-events').textContent = s.events_count;
    document.getElementById('health-ram').textContent = `${s.process_memory_mb} MB`;

    const cpuFill = document.getElementById('meter-cpu');
    cpuFill.style.width = `${Math.min(100, s.cpu_percent)}%`;
    cpuFill.className = `meter-fill ${s.cpu_percent > 85 ? 'danger' : s.cpu_percent > 60 ? 'warn' : 'accent'}`;
    document.getElementById('meter-cpu-val').textContent = `${Math.round(s.cpu_percent)}%`;

    const diskPct = s.disk_total_gb ? Math.round((s.disk_used_gb / s.disk_total_gb) * 100) : 0;
    const diskFill = document.getElementById('meter-disk');
    diskFill.style.width = `${diskPct}%`;
    diskFill.className = `meter-fill ${diskPct > 90 ? 'danger' : diskPct > 75 ? 'warn' : ''}`;
    document.getElementById('meter-disk-val').textContent = `${diskPct}%`;
  } catch {}
}

// Init
(async function init() {
  await loadCameras(true);
  await refreshStats();
  setInterval(() => loadCameras(false), 2000);
  setInterval(refreshStats, 3000);
})();
