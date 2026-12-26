'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = s => document.querySelector(s);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

function load0(k, d) { try { return JSON.parse(localStorage.getItem(k)) ?? d } catch { return d } }
const st = { info: null, rows: [], q: '', sel: load0('sel', ''), view: 'game', busy: {}, prog: {}, logs: {}, eng: {}, vers: {}, pick: {} };

/* per-game choices, kept on this computer */
const load = (k, d) => { try { return JSON.parse(localStorage.getItem(k)) ?? d } catch { return d } };
const save = (k, v) => { try { localStorage.setItem(k, JSON.stringify(v)) } catch {} };
/* the selected engine of a game: DOSBox, a remake, or another remake */
const engineOf = r => r.engines.find(v => v.id === load('engine.' + r.key, null)) || r.engines.find(v => v.id === r.default_engine) || r.engines[0];
function opts(r, v) {
  const o = {};
  for (const x of v.options) o[x.id] = x.default;
  return Object.assign(o, load('opt.' + r.game_id + '.' + v.id, {}));
}
/* screen size in pixels, for engines that take a resolution */
const screenSize = () => [Math.round(screen.width * devicePixelRatio), Math.round(screen.height * devicePixelRatio)];
const fill = s => String(s).replace('{screen_width}', screenSize()[0]).replace('{screen_height}', screenSize()[1]);
const speedOf = row => load('speed.' + (row.game_id || row.key), 'fast');
const programOf = row => load('prog.' + row.key, row.dos);

/* ---------- logs ---------- */
listen('log', e => {
  const { key, line } = e.payload;
  if (line.startsWith('@progress ')) {
    st.prog[key] = +line.slice(10);
    const b = document.querySelector(`[data-busy="${CSS.escape(key)}"]`);
    if (b) setBusyButton(b, key);
    return;
  }
  st.logs[key] = ((st.logs[key] || '') + line.replace(/\r(?!\n)/g, '\n') + '\n').split('\n').slice(-80).join('\n');
  const el = document.querySelector(`[data-log="${CSS.escape(key)}"]`);
  if (el) { el.textContent = st.logs[key]; el.scrollTop = 1e9 } else paint();
});

/* ---------- actions ---------- */
async function scan() {
  const root = $('#dir').value.trim();
  if (!root) return;
  $('#detail').innerHTML = '<p class="big">Scanning…</p>';
  try { st.rows = await invoke('scan', { root }); st.view = 'game'; paint() }
  catch (e) { $('#detail').innerHTML = `<p class="empty">${esc(e)}</p>` }
}

function setBusyButton(b, key) {
  const p = st.prog[key];
  b.textContent = (st.busy[key] === 'install' ? 'Installing' : 'Working') + (p >= 0 ? ` ${p}%` : '') + ' ';
  b.style.setProperty('--p', p >= 0 ? p + '%' : '0%');
  b.classList.toggle('prog', p >= 0);
}

async function busy(key, fn, what) {
  if (st.busy[key]) return;
  st.busy[key] = what || 'work'; delete st.prog[key]; paint();
  try { await fn() } catch (e) { st.logs[key] = (st.logs[key] || '') + 'Failed: ' + e + '\n' }
  st.busy[key] = false; delete st.prog[key];
  st.rows = await invoke('refresh');
  paint();
}

const row = key => st.rows.find(r => r.key === key);
const install = key => {
  const r = row(key), id = engineOf(r).id, c = st.vers[id];
  // not installed yet: the version in the selector is the one to install
  if ((c?.versions?.length > 1 || betaOn(id)) && c?.versions?.length && c.installed == null) return updateEngine(key, id, pickOf(id));
  st.logs[key] = ''; return busy(key, () => invoke('install', { key, engine: id }), 'install').then(() => { delete st.vers[id]; paint() });
};
const play = (key, index) => {
  const r = row(key), v = engineOf(r);
  st.logs[key] = '';
  return busy(key, () => invoke('play', { key, engine: v.id, index, options: opts(r, v), screen: screenSize() }));
};
const playDos = key => { const r = row(key); st.logs[key] = ''; return busy(key, () => invoke('play_dos', { key, program: programOf(r), speed: speedOf(r) })) };

/* engines whose pre-releases are wanted too: a choice per engine */
const betaOn = id => load('beta.' + id, false) === true;

/* newer versions of a game's engines, from the projects' own release pages */
async function checkEngines(key) {
  if (st.eng[key]?.busy) return;
  st.eng[key] = { busy: true }; paint();
  try {
    const list = await invoke('check_engines', { key, beta: (row(key)?.engines ?? []).map(v => v.id).filter(betaOn) });
    for (const x of list) st.vers[x.id] = x;
    st.eng[key] = { list };
  }
  catch (e) { st.eng[key] = { error: String(e) } }
  paint();
}
/* the versions of an engine: asked once, when the engine is first shown */
async function loadVersions(key, id) {
  if (st.vers[id]) return;
  const mine = st.vers[id] = { busy: true };
  let c;
  try { c = await invoke('engine_versions', { key, engine: id, beta: betaOn(id) }) } catch (e) { c = { state: 'error', message: String(e) } }
  if (st.vers[id] === mine) { st.vers[id] = c; paint() }
}
/* Beta on or off: another list. The old one stays on screen until it is there */
async function setBeta(key, id, on) {
  save('beta.' + id, on);
  const mine = st.vers[id] = { ...st.vers[id], loading: true };
  paint();
  let c;
  try { c = await invoke('engine_versions', { key, engine: id, beta: on }) } catch (e) { c = { state: 'error', message: String(e) } }
  if (st.vers[id] !== mine) return;
  if (c.state === 'error') { save('beta.' + id, !on); st.vers[id] = { ...mine, loading: false, failed: true } }
  else { st.vers[id] = c; delete st.pick[id]; st.eng = {} }
  paint();
  $('#beta')?.focus();
}
/* the version chosen in the selector: the installed one until another is chosen */
function pickOf(id) {
  const c = st.vers[id], p = st.pick[id];
  return c.versions.includes(p) ? p : c.installed ?? c.latest;
}
async function updateEngine(key, id, version) {
  if (st.busy[key]) return;
  st.logs[key] = '';
  await busy(key, () => invoke('update_engine', { key, engine: id, version: version ?? null, beta: betaOn(id) }), 'install');
  // An engine can serve several games: what was found out before no longer holds
  const checked = st.eng[key];
  st.eng = {}; st.vers = {}; delete st.pick[id];
  if (checked) checkEngines(key); else paint();
}

/* ---------- render ---------- */
const LABEL = { play: 'Ready', install: 'Not installed', manual: 'Get it from the project page', bad: 'Data incomplete' };

function actions(r) {
  if (st.busy[r.key]) {
    const p = st.prog[r.key];
    return `<button disabled class="spin${p >= 0 ? ' prog' : ''}" data-busy="${esc(r.key)}" style="--p:${p >= 0 ? p : 0}%">${st.busy[r.key] === 'install' ? 'Installing' : 'Working'}${p >= 0 ? ' ' + p + '%' : ''} </button>`;
  }
  const k = esc(r.key), v = engineOf(r);
  if (!v) return '';
  if (v.state === 'install') return `<button data-a="install" data-k="${k}">Install</button>`;
  if (v.state === 'manual') return `<a class="btn ghost" data-url="${esc(v.page)}" href="#">Project page</a>`;
  if (v.state !== 'play') return '';
  if (v.dosbox) {
    if (!r.executables.length) return '';
    const progs = `<select data-prog="${k}" aria-label="Program to start in DOSBox">${r.executables.map(x => `<option${x === programOf(r) ? ' selected' : ''}>${esc(x)}</option>`).join('')}</select>`;
    return `${progs}<button class="play" data-a="dos" data-k="${k}">Play</button>`;
  }
  return v.launches.map((l, i) => `<button class="play" data-a="play" data-i="${i}" data-k="${k}">${esc(l === 'Play' ? 'Play' : 'Play ' + l)}</button>`).join('');
}

function options(r) {
  const v = engineOf(r);
  if (!v || v.state !== 'play') return '';
  if (v.dosbox) {
    if (!r.executables.length) return '';
    const s = speedOf(r);
    return `<div class="opts"><label>Speed <select data-speed="${esc(r.key)}" aria-label="DOSBox speed">${st.info.speeds.map(([val, l]) => `<option value="${val}"${val === s ? ' selected' : ''}>${esc(l)}</option>`).join('')}</select></label><span>Raise it if the game is laggy; lower it if it runs too fast.</span></div>`;
  }
  if (!v.options.length) return '';
  const o = opts(r, v);
  const parts = v.options.map(x => {
    const at = `data-g="${esc(r.game_id)}" data-e="${esc(v.id)}" data-o="${esc(x.id)}"`;
    if (x.type === 'bool') return `<label><input type="checkbox" ${at}${o[x.id] ? ' checked' : ''}> ${esc(x.label)}</label>`;
    const cur = x.choices.find(c => c.value === o[x.id]) || x.choices[0];
    return `<label>${esc(x.label)} <select ${at}>${x.choices.map(c => `<option value="${esc(c.value)}"${c === cur ? ' selected' : ''}>${esc(fill(c.label))}</option>`).join('')}</select></label>${cur.hint ? `<span>${esc(cur.hint)}</span>` : ''}`;
  });
  return `<div class="opts">${parts.join('')}</div>`;
}

function engineUpdates(r) {
  const c = st.eng[r.key], k = esc(r.key), off = st.busy[r.key] ? ' disabled' : '';
  const btn = `<button type="button" class="ghost" data-a="engcheck" data-k="${k}"${c?.busy || off ? ' disabled' : ''}>${c?.busy ? 'Checking…' : 'Check for engine updates'}</button>`;
  const text = x => {
    const have = x.installed ? `you have ${esc(x.installed)}` : 'installed version unknown';
    switch (x.state) {
      case 'update': return `<b>${esc(x.latest)} is available</b>, ${have}`;
      case 'latest': return `Up to date (${esc(x.installed || x.latest)})`;
      case 'new': return `Not installed. Newest version: ${esc(x.latest)}`;
      case 'own': return 'Your own copy, not installed by DOSlib';
      case 'manual': return 'No direct download for this system';
      default: return `Couldn't check: ${esc(x.message)}`;
    }
  };
  const act = x => x.state === 'update' || x.state === 'new'
    ? `<button type="button" class="${x.state === 'update' ? 'upbtn' : 'ghost'}" data-a="engup" data-k="${k}" data-id="${esc(x.id)}"${off}>${x.state === 'update' ? 'Update' : 'Install'}</button>` : '';
  const list = c?.list ? `<ul class="eus">${c.list.map(x => `<li class="${x.state}"><span class="n">${esc(x.name)}</span><span class="t">${text(x)}</span>${act(x)}</li>`).join('')}</ul>` : '';
  return `<div class="engup" aria-live="polite">${btn}${c?.error ? `<span class="t">Couldn't check: ${esc(c.error)}</span>` : ''}${list}</div>`;
}

const ICONS = {
  dos: '<rect x="2.5" y="4" width="19" height="16" rx="2"/><path d="M6.5 9.5l3 2.5-3 2.5M12 15h5"/>',
  car: '<path d="M3 15l1.6-5A2 2 0 016.5 8.6h11a2 2 0 011.9 1.4L21 15v3h-3M3 15v3h3M3 15h18"/><circle cx="7.5" cy="18" r="1.6"/><circle cx="16.5" cy="18" r="1.6"/>',
  wide: '<path d="M5 14l1.2-3.4A1.6 1.6 0 017.7 9.5h8.6a1.6 1.6 0 011.5 1.1L19 14v2.5M5 14v2.5M5 14h14"/><circle cx="8" cy="17" r="1.3"/><circle cx="16" cy="17" r="1.3"/><path d="M2 5.5h4M2 5.5l1.5-1.5M2 5.5l1.5 1.5M22 5.5h-4M22 5.5l-1.5-1.5M22 5.5l-1.5 1.5"/>',
  cube: '<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3zM4 7.5l8 4.5 8-4.5M12 12v9"/>',
  home: '<path d="M3.5 11L12 4l8.5 7M6 9.5V20h12V9.5M10 20v-5h4v5"/>',
};
const iconOf = x => x.dosbox ? 'dos' : x.id === 'dethrace' ? 'car' : x.id === 'dethrace_wide' ? 'wide' : /freeserf|settlers/i.test(x.id) ? 'home' : 'cube';
const svg = k => `<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[k]}</svg>`;
const STATE = { play: 'Installed', install: 'Install', manual: 'Project page', bad: 'Data incomplete' };

function engineCell(r) {
  const v = engineOf(r);
  if (!v) return '';
  const name = x => x.dosbox ? (r.game_id ? 'DOSBox' : 'DOSBox (unknown game)') : x.name;
  if (r.engines.length < 2) return v.dosbox ? esc(name(v)) + (r.game_id ? ' <span class="f">(no remake yet)</span>' : '') : `<a data-url="${esc(v.page)}">${esc(v.name)}</a>`;
  const btns = r.engines.map(x => `<button type="button" class="eb${x === v ? ' on' : ''}" data-engine-btn="${esc(r.key)}" data-id="${esc(x.id)}" aria-pressed="${x === v}"><span class="ico">${svg(iconOf(x))}</span><span class="en"><b>${esc(name(x))}</b><i class="${x.state}">${x === v ? 'Selected · ' : ''}${STATE[x.state] || ''}</i></span></button>`).join('');
  return `<div class="ebs">${btns}</div> <a class="page" data-url="${esc(v.page)}" title="Project page">↗</a>`;
}

/* which version of the selected engine to use */
function versionCell(r) {
  const v = engineOf(r), c = v && st.vers[v.id];
  if (!v || !(c?.versions?.length > 1 || (c?.versions?.length && c.can_beta))) return '';
  const k = esc(r.key), id = esc(v.id), off = st.busy[r.key] || c.loading ? ' disabled' : '', beta = betaOn(v.id), final = c.versions.find(x => !c.betas.includes(x)), cur = pickOf(v.id), have = c.installed;
  const opt = x => `<option value="${esc(x)}"${x === cur ? ' selected' : ''}>${esc(x || 'unknown')}${c.betas.includes(x) ? ' (beta)' : x === final ? ' (latest)' : ''}</option>`;
  // an installed version that is no longer on the release page
  const own = have != null && !c.versions.includes(have) ? opt(have) : '';
  const note = c.loading ? 'Checking…' : c.failed ? 'Couldn\'t reach the release page' : beta && !c.betas.length ? 'No beta version right now' : '';
  const sw = c.can_beta ? `<label class="beta" title="Also list pre-releases: new features early, less tested"><input type="checkbox" id="beta" data-beta="${id}" data-k="${k}"${beta ? ' checked' : ''}${off}> Beta</label>${note ? `<span class="f">${note}</span>` : ''}` : '';
  const go = have != null && cur !== have ? `<button type="button" class="upbtn" data-a="setver" data-k="${k}" data-id="${id}"${off}>Install ${esc(cur)}</button><span class="f">You have ${esc(have || 'an unknown version')}</span>` : '';
  return `<div class="ctl"><label class="lbl" for="ver">Version</label><div class="eng"><select id="ver" data-ver="${id}"${off}>${own}${c.versions.map(opt).join('')}</select>${go}${sw}</div></div>`;
}

const remake = r => r.engines.some(v => !v.dosbox);

function paint() {
  const ready = r => engineOf(r)?.state === 'play';
  const all = st.rows.slice().sort((a, b) => a.title.localeCompare(b.title));
  const shown = all.filter(r => !st.q || r.title.toLowerCase().includes(st.q));
  const hue = r => [...r.title].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7);
  const item = r => `<button type="button" class="gi${r.key === st.sel && st.view === 'game' ? ' on' : ''}${ready(r) ? '' : ' dim'}" data-sel="${esc(r.key)}"><span class="gic" style="--h:${hue(r)}">${esc(r.title[0] || '?')}</span><span class="gt">${esc(r.title)}</span></button>`;
  const rd = shown.filter(ready), nr = shown.filter(r => !ready(r));
  $('#glist').innerHTML = (rd.length ? `<div class="gh"><span>READY TO PLAY</span><span>${rd.length}</span></div>${rd.map(item).join('')}` : '')
    + (nr.length ? `<div class="gh"><span>NOT INSTALLED</span><span>${nr.length}</span></div>${nr.map(item).join('')}` : '')
    + (!shown.length && st.rows.length ? '<p class="empty small">Nothing matches.</p>' : '');
  $('#settings').hidden = st.view !== 'settings';
  $('#detail').hidden = st.view === 'settings';
  $('#settingsbtn').classList.toggle('on', st.view === 'settings');
  if (st.view === 'settings') return;
  let r = row(st.sel);
  if (!r) { r = (shown.find(ready) || shown[0] || all[0]); if (r) st.sel = r.key }
  if (!r) { $('#detail').innerHTML = st.rows.length ? '' : '<p class="empty">No games found yet. Open <b>Folder</b> to choose where your DOS games are.</p>'; return }
  const v = engineOf(r), t = esc(r.title), s = v?.state || '';
  $('#detail').innerHTML = `<section class="game ${s}">
    <div class="hero" style="--h:${hue(r)}" aria-hidden="true"><span>${t}</span></div>
    <div class="gbody">
      <div class="gtop">${actions(r)}<span class="chip ${s}">${v ? LABEL[s] : ''}</span><span class="meta">${esc(r.folder)}${r.sub ? ' / ' + esc(r.sub) : ''} · ${r.game_id ? r.engines.length + ' way' + (r.engines.length > 1 ? 's' : '') + ' to play' : 'Unknown game'}</span></div>
      <div class="ctl"><span class="lbl">Play with</span><div class="eng">${engineCell(r)}</div></div>
      ${versionCell(r)}
      ${options(r)}
      ${engineUpdates(r)}
      ${v?.notes.length ? `<p class="desc">${v.notes.map(esc).join(' ')}</p>` : ''}
      ${st.logs[r.key] ? `<div class="log" data-log="${esc(r.key)}">${esc(st.logs[r.key])}</div>` : ''}
    </div></section>`;
  if (v && !st.busy[r.key]) loadVersions(r.key, v.id);
}

/* ---------- events ---------- */
$('#scan').onclick = scan;
$('#settingsbtn').onclick = () => { st.view = st.view === 'settings' ? 'game' : 'settings'; paint() };
$('#q').oninput = e => { st.q = e.target.value.trim().toLowerCase(); paint() };
$('#dir').onkeydown = e => { if (e.key === 'Enter') scan() };
$('#found').onchange = e => { $('#dir').value = e.target.value; scan() };
$('#browse').onclick = async () => {
  const dir = await window.__TAURI__.dialog.open({ directory: true, title: 'Choose your DOS games folder', defaultPath: $('#dir').value || undefined });
  if (dir) { $('#dir').value = dir; scan() }
};
document.body.addEventListener('click', e => {
  const u = e.target.closest('[data-url]');
  if (u) { e.preventDefault(); openPage(u.dataset.url); return }
  const g = e.target.closest('[data-sel]');
  if (g) { st.sel = g.dataset.sel; st.view = 'game'; save('sel', st.sel); paint(); return }
  const eb = e.target.closest('[data-engine-btn]');
  if (eb) { save('engine.' + eb.dataset.engineBtn, eb.dataset.id); paint(); return }
  const b = e.target.closest('button[data-a]');
  if (!b) return;
  const k = b.dataset.k;
  if (b.dataset.a === 'install') install(k);
  else if (b.dataset.a === 'play') play(k, +b.dataset.i);
  else if (b.dataset.a === 'dos') playDos(k);
  else if (b.dataset.a === 'engcheck') checkEngines(k);
  else if (b.dataset.a === 'engup') updateEngine(k, b.dataset.id);
  else if (b.dataset.a === 'setver') updateEngine(k, b.dataset.id, pickOf(b.dataset.id));
});
document.body.addEventListener('change', e => {
  const t = e.target;
  if (t.dataset.engine) { save('engine.' + t.dataset.engine, t.value); paint(); return }
  if (t.dataset.ver) { st.pick[t.dataset.ver] = t.value; paint(); $('#ver')?.focus(); return }
  if (t.dataset.beta) { setBeta(t.dataset.k, t.dataset.beta, t.checked); return }
  if (t.dataset.prog) { save('prog.' + t.dataset.prog, t.value); return }
  if (t.dataset.speed) { const r = row(t.dataset.speed); save('speed.' + (r.game_id || r.key), t.value); return }
  if (t.dataset.o) {
    const k = 'opt.' + t.dataset.g + '.' + t.dataset.e, o = load(k, {});
    o[t.dataset.o] = t.type === 'checkbox' ? t.checked : t.value;
    save(k, o);
    paint();
  }
});

/* ---------- updates ---------- */
let upd = null, ver = '', checked = null;
const US = { state: 'idle' }; // idle | checking | update | latest | error
const DOWN = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 4v11M7 11l5 5 5-5M5 20h14"/></svg>';
const TICK = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>';
const selfUpdate = () => st.info && (st.info.platform === 'windows' || (st.info.platform === 'macos' && upd && upd.app_url));
/* A click must never go unanswered: what the browser is not opened for is shown, with the address to copy */
async function openPage(url) {
  try { await window.__TAURI__.opener.openUrl(url); return true }
  catch (e) { notice(`The browser could not be opened (${e}). The address is: ${url}`); return false }
}
function notice(text) {
  let n = $('#notice');
  if (!n) { n = document.createElement('div'); n.id = 'notice'; n.setAttribute('role', 'alert'); document.body.append(n); n.onclick = () => { if (!String(getSelection())) n.hidden = true } }
  n.textContent = text; n.hidden = false;
}
window.addEventListener('unhandledrejection', e => notice(`Something went wrong: ${e.reason}`));
function ago() {
  if (!checked) return 'Not checked yet';
  const m = Math.round((Date.now() - checked) / 60000);
  return m < 1 ? 'Checked just now' : m < 60 ? `Checked ${m} min ago` : `Checked ${Math.round(m / 60)} h ago`;
}
function renderUpdate() {
  const rail = $('#updrail'), chip = $('#vchip'), set = $('#updset'), s = US.state;
  const btn = US.busy ? `<button type="button" class="upbtn" disabled>${esc(US.busy)}</button>`
    : `<button type="button" class="doupd upbtn">${DOWN}${selfUpdate() ? 'Update now' : 'Download'}</button>`;
  const note = US.note ? `<div class="unote" role="alert">${esc(US.note)}</div>` : '';
  const byhand = US.failed ? '<button type="button" class="ghost byhand">Download in the browser</button>' : '';
  if (s === 'update') {
    rail.hidden = false;
    rail.innerHTML = `<div class="ut"><span class="dot"></span>Update available</div><div class="us2">DOSlib ${esc(upd.version)} · you have ${esc(ver)}</div>${note}${btn}${byhand}`;
  } else rail.hidden = true;
  chip.innerHTML = s === 'latest' ? `<span class="okchip">${TICK}Up to date</span>`
    : s === 'checking' ? '<span class="dim">Checking…</span>'
    : `<span class="dim">DOSlib ${esc(ver)}</span>`;
  const chk = '<button type="button" class="ghost chkbtn">';
  set.innerHTML = s === 'update'
    ? `<div class="ucard up"><div class="ub"><b>Version ${esc(upd.version)} is available</b><span>You have ${esc(ver)}. <a href="#" data-url="${esc(upd.page)}">What's new</a></span>${note}</div>${btn}${byhand}</div>`
    : s === 'latest'
    ? `<div class="ucard ok"><span class="tk">${TICK}</span><div class="ub"><b>DOSlib is up to date</b><span>Version ${esc(ver)} · ${ago().toLowerCase()}</span></div>${chk}Check again</button></div>`
    : s === 'error'
    ? `<div class="ucard"><div class="ub"><b>Couldn't check for updates</b><span>${esc(US.msg || '')}</span></div>${chk}Try again</button></div>`
    : `<div class="ucard"><div class="ub"><b>DOSlib ${esc(ver)}</b><span>${s === 'checking' ? 'Checking…' : esc(ago())}</span></div>${chk}Check for updates</button></div>`;
}
async function checkUpdate(manual) {
  if (manual) { US.state = 'checking'; renderUpdate(); }
  try {
    upd = await invoke('check_update');
    checked = Date.now();
    US.state = upd ? 'update' : 'latest';
  } catch (e) {
    US.state = manual ? 'error' : 'idle'; US.msg = String(e);
  }
  renderUpdate();
  if (US.state === 'latest') setTimeout(() => { if (US.state === 'latest') { US.state = 'idle'; renderUpdate() } }, 8000);
}
$('#chk').onclick = () => checkUpdate(true);
document.addEventListener('click', async e => {
  if (e.target.closest('.chkbtn')) { checkUpdate(true); return }
  const hand = e.target.closest('.byhand');
  const b = hand || e.target.closest('.doupd');
  if (!b || !upd || US.busy) return;
  e.preventDefault();
  US.note = ''; US.failed = false;
  if (selfUpdate() && !hand) {
    US.busy = 'Downloading…'; renderUpdate();
    try { await invoke('apply_update', { update: upd }); US.busy = 'Restarting…' }
    catch (err) { US.busy = ''; US.failed = true; US.note = `The update did not work: ${err}.` }
  } else if (await openPage(upd.asset_url)) {
    US.note = `Your browser downloads it. ${st.info.platform === 'macos' ? 'Quit DOSlib, open the file and drag DOSlib into Applications.' : 'Quit DOSlib and start the new file.'}`;
  }
  renderUpdate();
});

/* ---------- start ---------- */
(async () => {
  st.info = await invoke('info');
  ver = await window.__TAURI__.app.getVersion();
  renderUpdate();
  checkUpdate(false);
  $('#engdir').textContent = st.info.engines_dir;
  $('#gamedir').textContent = st.info.games_dir;
  const found = await invoke('discover').catch(() => []);
  if (found.length) {
    $('#found').hidden = false;
    $('#found').innerHTML = found.map(c => `<option value="${esc(c.path)}" title="${esc(c.source)}">${esc(c.path)} — ${c.known} known of ${c.folders}</option>`).join('');
  }
  const start = st.info.last_root || (found[0] && found[0].known > 0 ? found[0].path : '');
  if (start) {
    $('#dir').value = start;
    if ($('#found').querySelector(`option[value="${CSS.escape(start)}"]`)) $('#found').value = start;
    scan();
  } else {
    st.view = 'settings';
    $('#hint').hidden = false;
    $('#hint').textContent = `No DOS games folder found automatically. Choose one with Browse…: the folder with one sub-folder per game. ${st.info.remakes} games have a remake or source port.`;
    paint();
  }
})();
