/* Solana Cockpit Trader — frontend logic.
 * Talks to the Rust/Tauri backend via `invoke`. When no Tauri backend is
 * present (e.g. opened directly in a browser), a built-in mock keeps the
 * cockpit fully interactive for design preview. */

// ---------------------------------------------------------------------------
// invoke bridge (Tauri v2) with mock fallback
// ---------------------------------------------------------------------------
const TAURI = window.__TAURI__ && window.__TAURI__.core;
const IS_MOCK = !TAURI;

async function invoke(cmd, args) {
  if (TAURI) return window.__TAURI__.core.invoke(cmd, args);
  return Mock.invoke(cmd, args || {});
}

/* Escape untrusted strings before inserting into innerHTML. Token names and
 * symbols come from external APIs (pump.fun) and are attacker-controlled —
 * without this, a token named "<img onerror=…>" would execute in the WebView
 * and could drive the Tauri IPC bridge. */
function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
}

const eur = new Intl.NumberFormat("de-DE", { style: "currency", currency: "EUR" });
const num = (v, d = 2) => (v == null || isNaN(v) ? "–" : Number(v).toLocaleString("de-DE", { minimumFractionDigits: d, maximumFractionDigits: d }));
const $ = (id) => document.getElementById(id);

let CONFIG = null;
let MARKET = null;
let ACTIVE_MINT = null; // currently selected token mint (for search highlight)
let LAST_POSITIONS = []; // cache for the detail modal

// Anthropic models offered in the settings dropdown.
const AI_MODELS = [
  ["claude-opus-4-8", "Claude Opus 4.8 (stärkste Analyse)"],
  ["claude-sonnet-5", "Claude Sonnet 5 (schnell & günstiger)"],
  ["claude-haiku-4-5", "Claude Haiku 4.5 (am günstigsten)"],
];

// ---------------------------------------------------------------------------
// boot
// ---------------------------------------------------------------------------
async function boot() {
  if (IS_MOCK) $("mockBanner").classList.remove("hidden");
  CONFIG = await invoke("get_config");
  populateAiModels();
  applyConfigToUI(CONFIG);
  wireEvents();
  await refreshAiStatus();
  await refreshAutoStatus();
  await refreshKrakenStatus();
  // Seed a demo series so the cockpit is never empty on first launch.
  await invoke("demo_series", { opts: { points: 140, start: 0.00012, trend: 0.0012, volatility: 0.03 } });
  await refreshAll();
  // Reflect the tracked token in the setup fields.
  if (MARKET) {
    $("cfgTokenMint").value = MARKET.mint || "";
    $("cfgTokenSym").value = MARKET.symbol || "";
    ACTIVE_MINT = MARKET.mint || null;
    $("activeTokenLabel").textContent = MARKET.symbol || "SOL";
  }
  // Gentle live loop (only meaningful with a backend; harmless in mock).
  setInterval(tick, 4000);
}

async function tick() {
  if (document.hidden) return;
  // In preview (mock) mode there is no backend loop, so drive one auto step
  // per tick here. With a real backend the Rust background loop owns this.
  if (IS_MOCK && AUTO_ON) { try { await invoke("auto_step"); } catch (e) { /* logged in status */ } }
  await refreshSignalAndMarket();
  // Keep open-position P/L live as the price moves, and reflect any auto-trades.
  await refreshPositions();
  await refreshStats();
  await refreshAutoStatus();
}

async function refreshAll() {
  await refreshSignalAndMarket();
  await refreshStats();
  await refreshPositions();
}

async function refreshSignalAndMarket() {
  MARKET = await invoke("get_market");
  drawChart(MARKET);
  updatePriceHead(MARKET);
  const sig = await invoke("evaluate_signal");
  updateSignal(sig);
}

async function refreshStats() {
  const s = await invoke("get_stats");
  const pnl = s.realized_pnl_eur || 0;
  setMetric($("mPnl"), eur.format(pnl), pnl);
  $("mFees").textContent = eur.format(s.total_fees_eur || 0);
  $("mOpen").textContent = s.open_positions || 0;
  $("mWL").textContent = `${s.wins || 0} / ${s.losses || 0}`;
  drawGauge($("gWin"), (s.win_rate || 0) * 100, "#34e07a");
  $("vWin").textContent = `${num((s.win_rate || 0) * 100, 0)} %`;
}

async function refreshPositions() {
  const list = await invoke("list_positions", { status: null, limit: 100 });
  renderPositions(list);
}

// ---------------------------------------------------------------------------
// UI update helpers
// ---------------------------------------------------------------------------
function setMetric(el, text, value) {
  el.textContent = text;
  el.classList.remove("pos", "neg", "neutral");
  el.classList.add(value > 0 ? "pos" : value < 0 ? "neg" : "neutral");
}

function updatePriceHead(m) {
  $("tokSym").textContent = m.symbol || "—";
  $("priceSol").textContent = m.last_price_sol ? m.last_price_sol.toPrecision(6) : "–";
  const eurPrice = m.last_price_sol * m.sol_usd * m.usd_eur;
  $("priceEur").textContent = eurPrice ? `≈ ${eur.format(eurPrice)}` : "≈ – €";
  $("solUsd").textContent = `SOL/USD ${num(m.sol_usd, 2)}`;
}

function updateSignal(sig) {
  const a = (sig.action || "hold").toLowerCase();
  const el = $("sigAction");
  el.textContent = a.toUpperCase();
  el.className = "signal-action " + a;
  const ul = $("sigReasons");
  ul.innerHTML = "";
  (sig.reasons || []).forEach((r) => {
    const li = document.createElement("li");
    li.textContent = r;
    ul.appendChild(li);
  });

  const ind = sig.indicators || {};
  drawGauge($("gRsi"), ind.rsi ?? 50, "#4a9bff");
  $("vRsi").textContent = ind.rsi != null ? num(ind.rsi, 0) : "–";
  drawGauge($("gConf"), (sig.confidence || 0) * 100, a === "buy" ? "#34e07a" : a === "sell" ? "#ff5470" : "#ffb454");
  $("vConf").textContent = `${num((sig.confidence || 0) * 100, 0)} %`;

  $("vEma").textContent = `${fmtSmall(ind.ema_fast)} / ${fmtSmall(ind.ema_slow)}`;
  $("vMacd").textContent = fmtSmall(ind.macd_hist);
  $("vBb").textContent = `${fmtSmall(ind.bb_lower)} / ${fmtSmall(ind.bb_upper)}`;
  $("vVwap").textContent = `${fmtSmall(ind.vwap)} · ${fmtSmall(ind.atr)}`;
  // Extended indicators (present when the backend/strategy provides them).
  if ($("vStoch")) $("vStoch").textContent = `${num(ind.stoch_k, 0)} / ${num(ind.stoch_d, 0)}`;
  if ($("vAdx")) $("vAdx").textContent = ind.adx == null ? "–" : `${num(ind.adx, 0)} (${num(ind.plus_di, 0)} / ${num(ind.minus_di, 0)})`;
  if ($("vCci")) $("vCci").textContent = `${num(ind.cci, 0)} · ${num(ind.williams_r, 0)}`;
  if ($("vObv")) $("vObv").textContent = `${fmtSmall(ind.obv)} · ${num(ind.roc, 1)}`;
}

function fmtSmall(v) {
  if (v == null || isNaN(v)) return "–";
  const a = Math.abs(v);
  if (a !== 0 && a < 0.001) return v.toExponential(2);
  return num(v, a < 1 ? 6 : 2);
}

function renderPositions(list) {
  LAST_POSITIONS = list || [];
  const body = $("posBody");
  body.innerHTML = "";
  if (!list.length) {
    body.innerHTML = `<tr><td colspan="8" style="color:var(--muted);text-align:center">Noch keine Trades aufgezeichnet.</td></tr>`;
    return;
  }
  list.forEach((p) => {
    const tr = document.createElement("tr");
    tr.className = "pos-row";
    tr.title = "Klicken für Details (Ein-/Ausstieg, Gebühren, Tx)";
    const time = new Date(p.opened_ts * 1000).toLocaleString("de-DE", { hour: "2-digit", minute: "2-digit", day: "2-digit", month: "2-digit" });
    let pnlCell;
    if (p.status === "open") {
      // Live, unrealized P/L from the current market price of this token.
      const u = unrealizedEur(p, MARKET);
      if (u == null) {
        pnlCell = `<span style="color:var(--muted)">offen</span>`;
      } else {
        const pct = p.entry_value_eur ? (u / p.entry_value_eur) * 100 : 0;
        pnlCell = `<span class="live-pnl" style="color:${u >= 0 ? "var(--green)" : "var(--red)"}">${u >= 0 ? "▲" : "▼"} ${eur.format(u)} <small>(${num(pct, 1)} %)</small></span>`;
      }
    } else {
      const pnl = p.pnl_eur;
      pnlCell = pnl == null ? "–" : `<span style="color:${pnl >= 0 ? "var(--green)" : "var(--red)"}">${eur.format(pnl)}</span>`;
    }
    const fee = (p.entry_fee_eur || 0) + (p.exit_fee_eur || 0);
    const close = p.status === "open" ? `<button class="btn sell" style="padding:5px 10px;font-size:11px" data-close="${p.id}" data-env="${esc(p.env)}" data-qty="${num(p.qty_token, 0)}" data-sym="${esc(p.token_symbol)}">Schließen</button>` : "";
    tr.innerHTML = `
      <td>${time}</td>
      <td>${esc(p.token_symbol)}</td>
      <td><span class="tag ${p.status}">${p.status === "open" ? "OFFEN" : "ZU"}</span></td>
      <td>${num(p.qty_token, 2)}</td>
      <td>${eur.format(p.entry_value_eur)}</td>
      <td>${eur.format(fee)}</td>
      <td>${pnlCell}</td>
      <td>${close}</td>`;
    tr.addEventListener("click", () => openPosModal(p.id));
    body.appendChild(tr);
  });
  body.querySelectorAll("[data-close]").forEach((b) =>
    b.addEventListener("click", async (ev) => {
      ev.stopPropagation(); // don't also open the detail modal
      if (b.dataset.env === "live" && !confirmLive("VERKAUF", `${b.dataset.qty} ${b.dataset.sym}`)) return;
      b.disabled = true;
      try {
        await invoke("close_position", { id: Number(b.dataset.close) });
        toast("Position geschlossen");
        await refreshAll();
      } catch (e) {
        toast(String(e), true);
        b.disabled = false;
      }
    })
  );
}

/* Live, unrealized P/L in EUR for an open position, priced at the current
 * market price. Only computable when the position's token is the one currently
 * tracked (we only have a live price for the active token). Returns null otherwise. */
function unrealizedEur(p, m) {
  if (!p || p.status !== "open") return null;
  if (!m || !m.last_price_sol || p.token_mint !== m.mint) return null;
  const grossNow = p.qty_token * m.last_price_sol * (m.sol_usd || 0) * (m.usd_eur || 0);
  return grossNow - p.entry_value_eur - (p.entry_fee_eur || 0);
}

// ---------------------------------------------------------------------------
// position detail modal
// ---------------------------------------------------------------------------
function dcell(k, v, cls = "") {
  return `<div class="dcell"><div class="k">${k}</div><div class="v ${cls}">${v}</div></div>`;
}

// Live P/L labels for the detail modal (open positions have no realized value yet).
function livePctLabel(p) {
  const u = unrealizedEur(p, MARKET);
  if (u == null || !p.entry_value_eur) return "– (offen)";
  return `${num((u / p.entry_value_eur) * 100, 2)} % (live)`;
}
function pnlDetailLabel(p) {
  if (p.pnl_eur != null) return eur.format(p.pnl_eur);
  const u = unrealizedEur(p, MARKET);
  return u == null ? "– (offen)" : `${eur.format(u)} (unrealisiert)`;
}
function liveCls(p) {
  const u = unrealizedEur(p, MARKET);
  return u == null ? "" : u >= 0 ? "pos" : "neg";
}

function openPosModal(id) {
  const p = LAST_POSITIONS.find((x) => x.id === id);
  if (!p) return;
  const solEur = (p.sol_usd_entry || 0) * (p.usd_eur || 0);
  const fmtSol = (v) => (v == null ? "–" : `${fmtSmall(v)} SOL`);
  const openTime = new Date(p.opened_ts * 1000).toLocaleString("de-DE");
  const closeTime = p.closed_ts ? new Date(p.closed_ts * 1000).toLocaleString("de-DE") : "– (noch offen)";
  const feeTotal = (p.entry_fee_eur || 0) + (p.exit_fee_eur || 0);
  const pnlCls = p.pnl_eur == null ? "" : p.pnl_eur >= 0 ? "pos" : "neg";
  const txLink = (sig) =>
    sig ? `<a href="https://solscan.io/tx/${esc(sig)}" target="_blank" rel="noopener">${esc(sig.slice(0, 16))}…</a>` : "–";

  $("pmTitle").textContent = `${p.token_symbol} · ${p.status === "open" ? "offen" : "geschlossen"}`;
  $("pmBody").innerHTML = `
    <div class="detail-grid">
      ${dcell("Umgebung", esc(String(p.env).toUpperCase()))}
      ${dcell("Stil", esc(String(p.style)))}
      ${dcell("Eröffnet", esc(openTime))}
      ${dcell("Geschlossen", esc(closeTime))}
      ${dcell("Menge", `${num(p.qty_token, 4)} ${esc(p.token_symbol)}`)}
      ${dcell("SOL/USD (Einstieg)", num(p.sol_usd_entry, 2))}
      ${dcell("Einstiegspreis", fmtSol(p.entry_price_sol))}
      ${dcell("Ausstiegspreis", fmtSol(p.exit_price_sol))}
      ${dcell("Einstiegswert", eur.format(p.entry_value_eur))}
      ${dcell("Ausstiegswert", p.exit_value_eur == null ? "–" : eur.format(p.exit_value_eur))}
      ${dcell("Einstiegsgebühr", eur.format(p.entry_fee_eur || 0))}
      ${dcell("Ausstiegsgebühr", p.exit_fee_eur == null ? "–" : eur.format(p.exit_fee_eur))}
      ${dcell("Gebühren gesamt", eur.format(feeTotal))}
      ${dcell("P/L %", p.pnl_pct == null ? livePctLabel(p) : `${num(p.pnl_pct * 100, 2)} %`, p.pnl_pct == null ? liveCls(p) : pnlCls)}
      ${dcell(p.status === "open" ? "Aktueller P/L (live)" : "Realisierter P/L", pnlDetailLabel(p), p.pnl_eur == null ? liveCls(p) : pnlCls)}
      ${dcell("Mint", esc(p.token_mint), "")}
      ${dcell("Einstiegs-Tx", txLink(p.entry_tx), "")}
      ${dcell("Ausstiegs-Tx", txLink(p.exit_tx), "")}
    </div>`;

  const actions = $("pmActions");
  actions.innerHTML = "";
  if (p.status === "open") {
    const b = document.createElement("button");
    b.className = "btn sell";
    b.textContent = "▼ Position schließen";
    b.addEventListener("click", async () => {
      if (p.env === "live" && !confirmLive("VERKAUF", `${num(p.qty_token, 0)} ${p.token_symbol}`)) return;
      b.disabled = true;
      try {
        await invoke("close_position", { id: p.id });
        toast("Position geschlossen");
        closePosModal();
        await refreshAll();
      } catch (e) { toast(String(e), true); b.disabled = false; }
    });
    actions.appendChild(b);
  }
  $("posModal").classList.remove("hidden");
}

function closePosModal() {
  $("posModal").classList.add("hidden");
}

// ---------------------------------------------------------------------------
// canvas drawing
// ---------------------------------------------------------------------------
function drawChart(m) {
  const cv = $("chart");
  const ctx = cv.getContext("2d");
  const W = (cv.width = cv.clientWidth * devicePixelRatio);
  const H = (cv.height = 260 * devicePixelRatio);
  ctx.clearRect(0, 0, W, H);
  const candles = (m.candles || []).slice(-120);
  if (candles.length < 2) return;

  const pad = 12 * devicePixelRatio;
  const lows = candles.map((c) => c.low);
  const highs = candles.map((c) => c.high);
  let min = Math.min(...lows), max = Math.max(...highs);
  if (min === max) { min *= 0.99; max *= 1.01; }
  const y = (v) => H - pad - ((v - min) / (max - min)) * (H - 2 * pad);
  const cw = (W - 2 * pad) / candles.length;

  // grid
  ctx.strokeStyle = "rgba(90,120,190,0.12)";
  ctx.lineWidth = 1;
  for (let i = 0; i <= 4; i++) {
    const gy = pad + (i / 4) * (H - 2 * pad);
    ctx.beginPath(); ctx.moveTo(pad, gy); ctx.lineTo(W - pad, gy); ctx.stroke();
  }

  // candles
  candles.forEach((c, i) => {
    const x = pad + i * cw + cw / 2;
    const up = c.close >= c.open;
    ctx.strokeStyle = up ? "#34e07a" : "#ff5470";
    ctx.fillStyle = up ? "rgba(52,224,122,0.85)" : "rgba(255,84,112,0.85)";
    ctx.beginPath(); ctx.moveTo(x, y(c.high)); ctx.lineTo(x, y(c.low)); ctx.stroke();
    const bw = Math.max(1, cw * 0.6);
    const yo = y(c.open), yc = y(c.close);
    ctx.fillRect(x - bw / 2, Math.min(yo, yc), bw, Math.max(1, Math.abs(yc - yo)));
  });

  // EMA overlays
  const closes = candles.map((c) => c.close);
  drawLine(ctx, emaJS(closes, 9), y, pad, cw, "rgba(53,224,200,0.9)");
  drawLine(ctx, emaJS(closes, 21), y, pad, cw, "rgba(255,92,200,0.8)");
}

function drawLine(ctx, series, y, pad, cw, color) {
  ctx.strokeStyle = color; ctx.lineWidth = 1.6 * devicePixelRatio;
  ctx.beginPath(); let started = false;
  series.forEach((v, i) => {
    if (v == null) return;
    const x = pad + i * cw + cw / 2;
    if (!started) { ctx.moveTo(x, y(v)); started = true; } else ctx.lineTo(x, y(v));
  });
  ctx.stroke();
}

function drawGauge(cv, value, color) {
  const ctx = cv.getContext("2d");
  const W = (cv.width = 150 * devicePixelRatio);
  const H = (cv.height = 110 * devicePixelRatio);
  ctx.clearRect(0, 0, W, H);
  const cx = W / 2, cy = H * 0.82, r = W * 0.36;
  const start = Math.PI, end = 2 * Math.PI;
  const v = Math.max(0, Math.min(100, value)) / 100;

  ctx.lineWidth = 10 * devicePixelRatio; ctx.lineCap = "round";
  ctx.strokeStyle = "rgba(90,120,190,0.18)";
  ctx.beginPath(); ctx.arc(cx, cy, r, start, end); ctx.stroke();

  ctx.strokeStyle = color; ctx.shadowColor = color; ctx.shadowBlur = 12 * devicePixelRatio;
  ctx.beginPath(); ctx.arc(cx, cy, r, start, start + v * (end - start)); ctx.stroke();
  ctx.shadowBlur = 0;

  // needle
  const ang = start + v * (end - start);
  ctx.strokeStyle = "#e6edf7"; ctx.lineWidth = 2.2 * devicePixelRatio;
  ctx.beginPath(); ctx.moveTo(cx, cy);
  ctx.lineTo(cx + Math.cos(ang) * r * 0.9, cy + Math.sin(ang) * r * 0.9); ctx.stroke();
  ctx.fillStyle = "#e6edf7"; ctx.beginPath(); ctx.arc(cx, cy, 3.2 * devicePixelRatio, 0, 7); ctx.fill();
}

// ---------------------------------------------------------------------------
// config <-> UI
// ---------------------------------------------------------------------------
function populateAiModels() {
  const sel = $("cfgAiModel");
  sel.innerHTML = "";
  AI_MODELS.forEach(([id, label]) => {
    const o = document.createElement("option");
    o.value = id; o.textContent = label;
    sel.appendChild(o);
  });
}

async function refreshAiStatus() {
  try {
    const s = await invoke("ai_status");
    $("cfgAiModel").value = s.model;
    $("cfgAiEnabled").value = String(s.enabled);
    $("aiKeyStatus").innerHTML = s.has_key
      ? '<span style="color:var(--green)">✔ Key gesetzt</span>'
      : '<span style="color:var(--red)">✘ kein Key</span>';
    $("aiState").textContent = s.has_key
      ? 'Bereit — „Claude fragen" klicken.'
      : 'Claude-API-Key im Setup eintragen, dann „Claude fragen".';
  } catch (e) { /* ignore */ }
}

function applyConfigToUI(c) {
  $("cfgRpc").value = c.dex.rpc_url;
  $("cfgJup").value = c.dex.jupiter_url;
  $("cfgPump").value = c.dex.pumpfun_url;
  $("cfgWallet").value = c.dex.wallet_path || "";
  $("cfgEnv").value = c.env;
  $("cfgSize").value = c.risk.trade_size_sol;
  $("cfgSlip").value = c.risk.slippage_bps;
  $("cfgConf").value = c.risk.min_auto_confidence;
  $("cfgMaxLive").value = c.risk.max_live_trade_sol ?? 0.5;
  $("cfgMaxImpact").value = c.risk.max_price_impact_pct ?? 0.15;
  setSeg("styleSeg", "style", c.style);
  setSeg("modeSeg", "mode", c.mode);
  setSeg("envSeg", "env", c.env);
  updateEnvBadge(c.env);
  applyAutoToUI(c.auto || {});
  applyKrakenToUI(c.kraken || {});
}

// Kraken prefs appear both in the settings drawer and the trading panel.
function applyKrakenToUI(k) {
  const coin = k.coin ?? "BTC", demo = k.demo ?? true, lev = k.leverage ?? 3, size = k.order_size ?? 1;
  if ($("cfgKrakenCoin")) $("cfgKrakenCoin").value = coin;
  if ($("cfgKrakenDemo")) $("cfgKrakenDemo").value = String(demo);
  if ($("cfgKrakenLev")) $("cfgKrakenLev").value = lev;
  if ($("cfgKrakenSize")) $("cfgKrakenSize").value = size;
  if ($("krakenCoin")) $("krakenCoin").value = coin;
  if ($("krakenSize")) $("krakenSize").value = size;
  if ($("krakenLevLabel")) $("krakenLevLabel").textContent = `${lev}×`;
}

// Auto-pilot rules use percent inputs; config stores fractions.
function applyAutoToUI(a) {
  $("cfgSl").value = Math.round((a.stop_loss_pct ?? 0.1) * 100);
  $("cfgTp").value = Math.round((a.take_profit_pct ?? 0.2) * 100);
  $("cfgTs").value = Math.round((a.trailing_stop_pct ?? 0.08) * 100);
  $("cfgMaxPos").value = a.max_open_positions ?? 3;
  $("cfgAutoConf").value = a.min_confidence ?? 0.7;
  $("cfgCooldown").value = a.cooldown_secs ?? 15;
  $("cfgMaxHold").value = a.max_hold_secs ?? 0;
  $("cfgDailyLoss").value = a.daily_loss_limit_eur ?? 0;
  $("cfgInterval").value = a.interval_secs ?? 3;
  $("cfgReverse").value = String(a.exit_on_reverse ?? true);
  if ($("cfgUseAi")) $("cfgUseAi").value = String(a.use_ai ?? false);
}

function collectConfig() {
  CONFIG.dex.rpc_url = $("cfgRpc").value.trim();
  CONFIG.dex.jupiter_url = $("cfgJup").value.trim();
  CONFIG.dex.pumpfun_url = $("cfgPump").value.trim();
  CONFIG.dex.wallet_path = $("cfgWallet").value.trim() || null;
  CONFIG.env = $("cfgEnv").value;
  CONFIG.risk.trade_size_sol = parseFloat($("cfgSize").value) || 0.1;
  CONFIG.risk.slippage_bps = parseInt($("cfgSlip").value) || 100;
  CONFIG.risk.min_auto_confidence = parseFloat($("cfgConf").value) || 0.7;
  CONFIG.risk.max_live_trade_sol = parseFloat($("cfgMaxLive").value) || 0.5;
  CONFIG.risk.max_price_impact_pct = parseFloat($("cfgMaxImpact").value) || 0.15;
  if (!CONFIG.ai) CONFIG.ai = {};
  CONFIG.ai.model = $("cfgAiModel").value;
  CONFIG.ai.enabled = $("cfgAiEnabled").value === "true";
  collectAutoConfig();
  return CONFIG;
}

// Read the auto-pilot rules from the UI into CONFIG.auto (percent → fraction).
function collectAutoConfig() {
  if (!CONFIG.auto) CONFIG.auto = {};
  const a = CONFIG.auto;
  a.stop_loss_pct = (parseFloat($("cfgSl").value) || 0) / 100;
  a.take_profit_pct = (parseFloat($("cfgTp").value) || 0) / 100;
  a.trailing_stop_pct = (parseFloat($("cfgTs").value) || 0) / 100;
  a.max_open_positions = parseInt($("cfgMaxPos").value) || 1;
  a.min_confidence = parseFloat($("cfgAutoConf").value) || 0.7;
  a.cooldown_secs = parseInt($("cfgCooldown").value) || 0;
  a.max_hold_secs = parseInt($("cfgMaxHold").value) || 0;
  a.daily_loss_limit_eur = parseFloat($("cfgDailyLoss").value) || 0;
  a.interval_secs = Math.min(60, Math.max(1, parseInt($("cfgInterval").value) || 3));
  a.exit_on_reverse = $("cfgReverse").value === "true";
  a.use_ai = $("cfgUseAi") ? $("cfgUseAi").value === "true" : false;
  // `enabled` is owned by the start/stop button, not the rules form.
  if (a.enabled == null) a.enabled = false;
  collectKrakenConfig();
}

// Read Kraken prefs (from settings, with trading-panel overrides) into CONFIG.kraken.
function collectKrakenConfig() {
  if (!CONFIG.kraken) CONFIG.kraken = {};
  const k = CONFIG.kraken;
  // Trading panel wins for coin/size if present (it's the active control).
  k.coin = ($("krakenCoin") && $("krakenCoin").value) || ($("cfgKrakenCoin") && $("cfgKrakenCoin").value) || "BTC";
  k.demo = $("cfgKrakenDemo") ? $("cfgKrakenDemo").value === "true" : true;
  k.leverage = parseFloat($("cfgKrakenLev") && $("cfgKrakenLev").value) || 3;
  k.order_size = parseFloat(($("krakenSize") && $("krakenSize").value) || ($("cfgKrakenSize") && $("cfgKrakenSize").value)) || 1;
}

function updateEnvBadge(env) {
  const b = $("envBadge");
  b.textContent = env.toUpperCase();
  b.className = "badge " + env;
  $("liveBanner").classList.toggle("hidden", env !== "live");
  setSeg("envSeg", "env", env);
}

const isLive = () => CONFIG && CONFIG.env === "live";

/* Ask for explicit confirmation before any real on-chain trade. */
function confirmLive(action, detail) {
  if (!isLive()) return true;
  return confirm(`🔴 LIVE ${action}: ${detail}\n\nDies führt einen ECHTEN On-Chain-Swap mit echtem Geld aus.\n\nWirklich ausführen?`);
}

function setSeg(segId, attr, value) {
  document.querySelectorAll(`#${segId} button`).forEach((btn) => {
    btn.classList.toggle("active", btn.dataset[attr] === value);
  });
}

// ---------------------------------------------------------------------------
// events
// ---------------------------------------------------------------------------
function wireEvents() {
  document.querySelectorAll("#styleSeg button").forEach((b) =>
    b.addEventListener("click", async () => {
      CONFIG.style = b.dataset.style; setSeg("styleSeg", "style", CONFIG.style);
      await invoke("save_config", { config: collectConfig() });
      await refreshSignalAndMarket();
    })
  );
  document.querySelectorAll("#modeSeg button").forEach((b) =>
    b.addEventListener("click", async () => {
      CONFIG.mode = b.dataset.mode; setSeg("modeSeg", "mode", CONFIG.mode);
      await invoke("save_config", { config: collectConfig() });
      toast(`Modus: ${CONFIG.mode === "auto" ? "Automatisch" : "Empfehlung"}`);
    })
  );
  document.querySelectorAll("#envSeg button").forEach((b) =>
    b.addEventListener("click", async () => {
      const target = b.dataset.env;
      if (target === CONFIG.env) return;
      if (target === "live") {
        const ok = confirm(
          "LIVE-MODUS aktivieren?\n\nTrades verwenden dann ECHTES Geld auf der Solana-Blockchain. " +
          "Voraussetzung: Wallet-Keypair und aktives Token im Setup gesetzt. Jede Order wird zusätzlich einzeln bestätigt.\n\nFortfahren?"
        );
        if (!ok) { setSeg("envSeg", "env", CONFIG.env); return; }
      }
      CONFIG.env = target;
      $("cfgEnv").value = target;
      updateEnvBadge(target);
      await invoke("save_config", { config: collectConfig() });
      toast(target === "live" ? "🔴 LIVE-Modus aktiv" : "Demo-Modus aktiv");
    })
  );
  $("btnSetToken").addEventListener("click", async () => {
    const mint = $("cfgTokenMint").value.trim();
    const symbol = $("cfgTokenSym").value.trim() || "TOKEN";
    const decimals = parseInt($("cfgTokenDec").value) || 6;
    if (!mint) { toast("Bitte Token-Mint eintragen", true); return; }
    await selectToken({ mint, symbol, decimals });
  });

  // Live token search — find ANY Solana token by symbol, name, or mint.
  let searchTimer = null, searchSeq = 0;
  $("tokenSearch").addEventListener("input", () => {
    const q = $("tokenSearch").value.trim();
    clearTimeout(searchTimer);
    if (q.length < 2) {
      $("searchResults").innerHTML = `<div class="hint">Tippe mind. 2 Zeichen, um jedes Token auf Solana zu finden.</div>`;
      return;
    }
    $("searchResults").innerHTML = `<div class="hint">Suche „${esc(q)}" …</div>`;
    searchTimer = setTimeout(async () => {
      const seq = ++searchSeq;
      try {
        const results = await invoke("search_tokens", { query: q });
        if (seq !== searchSeq) return; // a newer query already superseded this
        renderSearchResults(results);
      } catch (e) {
        if (seq === searchSeq) $("searchResults").innerHTML = `<div class="hint" style="color:var(--red)">${esc(String(e))}</div>`;
      }
    }, 300);
  });

  // Modal close handlers.
  $("pmClose").addEventListener("click", closePosModal);
  $("posModal").addEventListener("click", (ev) => { if (ev.target === $("posModal")) closePosModal(); });
  document.addEventListener("keydown", (ev) => { if (ev.key === "Escape") { closePosModal(); closeSettings(); } });

  // Settings drawer.
  $("btnSettings").addEventListener("click", openSettings);
  $("btnSettingsClose").addEventListener("click", closeSettings);
  $("settingsBackdrop").addEventListener("click", closeSettings);
  $("btnAutoRules").addEventListener("click", () => { openSettings(); $("cfgSl").scrollIntoView({ behavior: "smooth", block: "center" }); });

  // News.
  $("btnNews").addEventListener("click", loadNews);

  // Kraken Futures.
  $("btnKrakenLong").addEventListener("click", () => krakenTrade("long"));
  $("btnKrakenShort").addEventListener("click", () => krakenTrade("short"));
  $("btnKrakenRefresh").addEventListener("click", refreshKrakenMarket);
  $("krakenCoin").addEventListener("change", async () => {
    if ($("cfgKrakenCoin")) $("cfgKrakenCoin").value = $("krakenCoin").value; // keep settings in sync
    await invoke("save_config", { config: collectConfig() });
    await refreshKrakenStatus(); await refreshKrakenMarket();
  });
  $("btnKrakenSave").addEventListener("click", async () => {
    // Settings are the source of truth on save — mirror into the trading panel
    // so collectKrakenConfig (which prefers the panel) picks them up.
    if ($("cfgKrakenCoin")) $("krakenCoin").value = $("cfgKrakenCoin").value;
    if ($("cfgKrakenSize")) $("krakenSize").value = $("cfgKrakenSize").value;
    await invoke("save_config", { config: collectConfig() });
    const key = $("cfgKrakenKey").value.trim(), secret = $("cfgKrakenSecret").value.trim();
    if (key && secret) {
      try { await invoke("set_kraken_creds", { apiKey: key, apiSecret: secret }); $("cfgKrakenKey").value = ""; $("cfgKrakenSecret").value = ""; }
      catch (e) { toast(String(e), true); return; }
    }
    applyKrakenToUI(CONFIG.kraken);
    await refreshKrakenStatus();
    toast("Kraken-Einstellungen gespeichert");
  });
  $("btnKrakenClear").addEventListener("click", async () => {
    await invoke("clear_kraken_creds");
    await refreshKrakenStatus();
    toast("Kraken-Key gelöscht");
  });

  // CSV export (Finanzamt / import into other tools).
  $("btnExportCsv").addEventListener("click", async () => {
    try {
      const res = await invoke("export_trades_csv");
      const csv = res && res.csv ? res.csv : "";
      if (!csv || csv.trim().split("\n").length <= 1) { toast("Keine Trades zum Exportieren", true); return; }
      downloadText(csv, "trades_export.csv");
      toast(res.path ? `${res.rows} Trades exportiert → ${res.path}` : `${(res.rows ?? "")} Trades exportiert`);
    } catch (e) { toast(String(e), true); }
  });

  $("btnDemo").addEventListener("click", async () => {
    await invoke("demo_series", { opts: { points: 140, start: 0.00012, trend: 0.001, volatility: 0.035 } });
    await refreshAll(); toast("Demo-Daten geladen");
  });
  $("btnPoll").addEventListener("click", async () => {
    try { await invoke("poll_price"); await refreshSignalAndMarket(); toast("Preis aktualisiert"); }
    catch (e) { toast(String(e), true); }
  });
  $("btnBuy").addEventListener("click", async () => {
    if (!confirmLive("KAUF", `${CONFIG.risk.trade_size_sol} SOL`)) return;
    const btn = $("btnBuy"); btn.disabled = true;
    try { const p = await invoke("paper_buy"); toast(`Gekauft: ${num(p.qty_token, 0)} ${esc(p.token_symbol)}`); await refreshAll(); }
    catch (e) { toast(String(e), true); }
    finally { btn.disabled = false; }
  });
  $("btnSellLast").addEventListener("click", async () => {
    const open = (await invoke("list_positions", { status: "open", limit: 1 }))[0];
    if (!open) { toast("Keine offene Position", true); return; }
    if (open.env === "live" && !confirmLive("VERKAUF", `${num(open.qty_token, 0)} ${open.token_symbol}`)) return;
    try { await invoke("close_position", { id: open.id }); toast("Letzte Position geschlossen"); await refreshAll(); }
    catch (e) { toast(String(e), true); }
  });
  $("btnSave").addEventListener("click", async () => {
    await invoke("save_config", { config: collectConfig() });
    updateEnvBadge(CONFIG.env); toast("Konfiguration gespeichert");
  });
  $("btnConnect").addEventListener("click", async () => {
    await invoke("save_config", { config: collectConfig() });
    try {
      const st = await invoke("dex_status");
      setConn(st.connected, st.message);
      $("walletAddr").textContent = st.wallet_address || "– (kein Wallet gesetzt)";
      $("walletBal").textContent = st.sol_balance != null ? `${num(st.sol_balance, 4)} SOL` : "–";
      if (st.connected) { MARKET = await invoke("get_market"); updatePriceHead(MARKET); }
    } catch (e) { setConn(false, String(e)); }
  });
  $("btnAiSave").addEventListener("click", async () => {
    await invoke("save_config", { config: collectConfig() });
    const key = $("cfgAiKey").value.trim();
    if (key) {
      try { await invoke("set_claude_key", { key }); $("cfgAiKey").value = ""; }
      catch (e) { toast(String(e), true); return; }
    }
    await refreshAiStatus();
    toast("KI-Einstellungen gespeichert");
  });
  $("btnAiClear").addEventListener("click", async () => {
    await invoke("clear_claude_key");
    await refreshAiStatus();
    toast("Claude-Key gelöscht");
  });
  $("btnAskClaude").addEventListener("click", async () => {
    const btn = $("btnAskClaude");
    btn.disabled = true; btn.textContent = "⏳ Claude denkt…";
    try {
      const rec = await invoke("ai_recommend");
      renderAiRecommendation(rec);
    } catch (e) {
      $("aiState").textContent = String(e);
      toast(String(e), true);
    } finally {
      btn.disabled = false; btn.textContent = "🧠 Claude fragen";
    }
  });

  $("btnAutoSave").addEventListener("click", async () => {
    await invoke("save_config", { config: collectConfig() });
    toast("Auto-Regeln gespeichert");
    await refreshAutoStatus();
  });
  $("btnAutoToggle").addEventListener("click", async () => {
    const turningOn = !AUTO_ON;
    if (turningOn) {
      // Persist the current rules first so the engine runs with what's on screen.
      await invoke("save_config", { config: collectConfig() });
      const envWarn = isLive()
        ? "🔴 LIVE-Auto-Pilot: Der Bot handelt AUTOMATISCH mit ECHTEM Geld nach deinen Regeln.\n\n"
        : "Auto-Pilot im DEMO-Modus (simuliert).\n\n";
      if (!confirm(envWarn + "Jetzt starten?")) return;
    }
    try {
      await invoke("set_auto_enabled", { enabled: turningOn });
      await refreshAutoStatus();
      toast(turningOn ? "🤖 Auto-Pilot aktiv" : "Auto-Pilot gestoppt");
    } catch (e) { toast(String(e), true); }
  });

  $("btnWatch").addEventListener("click", async () => {
    try {
      const tokens = await invoke("pumpfun_newest", { limit: 15 });
      renderWatchlist(tokens); toast(`${tokens.length} Tokens geladen`);
    } catch (e) { toast(String(e), true); }
  });
}

// ---------------------------------------------------------------------------
// auto-pilot
// ---------------------------------------------------------------------------
let AUTO_ON = false;

async function refreshAutoStatus() {
  let s;
  try { s = await invoke("auto_status"); } catch (e) { return; }
  AUTO_ON = !!s.enabled;
  $("autoLed").classList.toggle("on", AUTO_ON);
  $("autoStateText").textContent = AUTO_ON ? `aktiv · alle ${s.interval_secs}s` : "gestoppt";
  $("btnAutoToggle").textContent = AUTO_ON ? "⏸ Auto-Pilot stoppen" : "▶ Auto-Pilot starten";
  $("btnAutoToggle").className = "btn" + (AUTO_ON ? " sell" : "");
  $("autoManaged").textContent = s.managed_positions;
  const today = s.realized_today_eur || 0;
  setMetric($("autoToday"), eur.format(today), today);
  if (MARKET) { $("autoTokenLabel").textContent = MARKET.symbol || "aktive Token"; }
  if (CONFIG) $("autoEnvLabel").textContent = (CONFIG.env || "paper").toUpperCase();
  renderAutoLog(s.log || []);
}

function renderAutoLog(log) {
  const box = $("autoLog");
  if (!log.length) { box.innerHTML = `<div class="hint">Noch keine Auto-Aktivität.</div>`; return; }
  box.innerHTML = "";
  log.forEach((e) => {
    const row = document.createElement("div");
    row.className = "row " + esc(e.kind || "info");
    const t = new Date((e.ts || 0) * 1000).toLocaleTimeString("de-DE");
    row.innerHTML = `<span class="t">${t}</span><span class="m">${esc(e.message)}</span>`;
    box.appendChild(row);
  });
}

/* Trigger a client-side download of text (CSV). Works in a normal browser and
 * in the Tauri WebView; in the hosted artifact sandbox downloads are blocked,
 * but the native app also saves the file to disk and shows its path. */
function downloadText(text, filename) {
  try {
    const blob = new Blob([text], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url; a.download = filename;
    document.body.appendChild(a); a.click();
    setTimeout(() => { URL.revokeObjectURL(url); a.remove(); }, 0);
  } catch (e) { /* ignore — native app already saved to disk */ }
}

function openSettings() {
  $("settingsDrawer").classList.remove("hidden");
  $("settingsBackdrop").classList.remove("hidden");
}
function closeSettings() {
  $("settingsDrawer").classList.add("hidden");
  $("settingsBackdrop").classList.add("hidden");
}

async function loadNews() {
  const box = $("newsList");
  box.innerHTML = `<div class="hint">Lade News …</div>`;
  try {
    const items = await invoke("news_headlines", { perSource: 5 });
    if (!items || !items.length) { box.innerHTML = `<div class="hint">Keine News erhalten.</div>`; return; }
    box.innerHTML = "";
    items.forEach((n) => {
      const row = document.createElement("div");
      row.className = "news-item";
      row.innerHTML = `<div class="src">${esc(n.source)}</div><div class="hl">${esc(n.title)}</div>`;
      box.appendChild(row);
    });
  } catch (e) {
    box.innerHTML = `<div class="hint" style="color:var(--red)">${esc(String(e))}</div>`;
  }
}

// ---------------------------------------------------------------------------
// Kraken Futures (leveraged long/short)
// ---------------------------------------------------------------------------
let KRAKEN_LIVE = false;

async function refreshKrakenStatus() {
  let s;
  try { s = await invoke("kraken_status"); } catch (e) { return; }
  KRAKEN_LIVE = !s.demo;
  const badge = $("krakenEnvBadge");
  if (badge) { badge.textContent = s.demo ? "DEMO" : "LIVE"; badge.className = "badge" + (s.demo ? "" : " live"); }
  if ($("krakenSymbol")) $("krakenSymbol").textContent = s.symbol;
  if ($("krakenLevLabel")) $("krakenLevLabel").textContent = `${s.leverage}×`;
  if ($("krakenEnvHint")) $("krakenEnvHint").textContent = s.demo ? "Demo/Testnet" : "LIVE (echtes Geld)";
  if ($("krakenKeyStatus")) $("krakenKeyStatus").innerHTML = s.has_creds
    ? `<span style="color:var(--green)">✔ Key gesetzt</span> · ${s.demo ? "Demo" : "LIVE"}`
    : '<span style="color:var(--red)">✘ kein Key</span>';
}

async function refreshKrakenMarket() {
  try {
    const price = await invoke("kraken_price");
    if ($("krakenPrice")) $("krakenPrice").textContent = num(price, 2);
  } catch (e) { if ($("krakenPrice")) $("krakenPrice").textContent = "–"; }
  try {
    const pos = await invoke("kraken_positions");
    renderKrakenPositions(pos);
  } catch (e) {
    $("krakenPositions").innerHTML = `<div class="hint">${esc(String(e))}</div>`;
  }
}

function renderKrakenPositions(list) {
  const box = $("krakenPositions");
  if (!list || !list.length) { box.innerHTML = `<div class="hint">Keine offenen Kraken-Positionen.</div>`; return; }
  box.innerHTML = "";
  list.forEach((p) => {
    const row = document.createElement("div");
    row.className = "pos-ex";
    const pnl = p.unrealized_pnl != null ? ` · uPnL ${num(p.unrealized_pnl, 2)}` : "";
    row.innerHTML = `<span class="${esc(p.side)}">${esc((p.side || "").toUpperCase())}</span>
      <span>${esc(p.symbol)}</span><span>${num(p.size, 4)} @ ${num(p.entry_price, 2)}${pnl}</span>
      <button class="btn sell ex-close" style="padding:4px 9px;font-size:11px" data-side="${esc(p.side)}" data-size="${num(p.size, 6)}" data-sym="${esc(p.symbol)}">Schließen</button>`;
    box.appendChild(row);
  });
  box.querySelectorAll(".ex-close").forEach((b) =>
    b.addEventListener("click", async () => {
      if (KRAKEN_LIVE && !confirm(`🔴 LIVE Kraken: Position ${b.dataset.sym} (${b.dataset.side}) schließen?\n\nECHTES Geld. Fortfahren?`)) return;
      b.disabled = true;
      try { await invoke("kraken_close", { side: b.dataset.side, size: Number(b.dataset.size) }); toast("Kraken-Position geschlossen"); await refreshKrakenMarket(); }
      catch (e) { toast(String(e), true); b.disabled = false; }
    })
  );
}

async function krakenTrade(side) {
  await invoke("save_config", { config: collectConfig() }); // persist coin/size/leverage
  await refreshKrakenStatus();
  const size = parseFloat($("krakenSize").value) || CONFIG.kraken.order_size || 1;
  const coin = CONFIG.kraken.coin || "BTC";
  const envWord = KRAKEN_LIVE ? "🔴 LIVE (ECHTES Geld)" : "Demo (simuliert)";
  if (!confirm(`${side.toUpperCase()} ${size} ${coin} mit ${CONFIG.kraken.leverage}× Hebel\n\nKraken Futures · ${envWord}\n\nAusführen?`)) return;
  const btn = side === "long" ? $("btnKrakenLong") : $("btnKrakenShort");
  btn.disabled = true;
  try {
    const res = await invoke("kraken_open", { side, size });
    toast(`Kraken ${side.toUpperCase()}: ${res.status || "gesendet"}`);
    await refreshKrakenMarket();
  } catch (e) { toast(String(e), true); }
  finally { btn.disabled = false; }
}

function setConn(ok, msg) {
  $("connLed").classList.toggle("on", ok);
  $("connText").textContent = ok ? "verbunden" : "getrennt";
  if (msg) toast(msg, !ok);
}

function renderAiRecommendation(rec) {
  $("aiState").classList.add("hidden");
  $("aiResult").classList.remove("hidden");
  const a = (rec.action || "hold").toLowerCase();
  const el = $("aiAction");
  el.textContent = `${a.toUpperCase()}  ·  ${num((rec.confidence || 0) * 100, 0)} %`;
  el.className = "signal-action " + a;
  el.style.fontSize = "30px";
  $("aiReasoning").textContent = rec.reasoning || "–";
  $("aiRisk").textContent = rec.risk_note || "–";
  $("aiMeta").textContent = `Modell: ${rec.model || "?"}`;
}

/* Set the active token everywhere (setup fields, backend, active label) and
 * refresh the cockpit. Shared by search results, the watchlist and manual entry. */
async function selectToken({ mint, symbol, decimals }) {
  if (!mint) { toast("Keine Mint-Adresse", true); return; }
  symbol = symbol || "TOKEN";
  decimals = Number.isFinite(decimals) ? decimals : 6;
  $("cfgTokenMint").value = mint;
  $("cfgTokenSym").value = symbol;
  $("cfgTokenDec").value = decimals;
  await invoke("set_token", { mint, symbol, decimals });
  ACTIVE_MINT = mint;
  $("activeTokenLabel").textContent = symbol;
  toast(`Aktives Token: ${symbol}`);
  await refreshAll();
}

function renderSearchResults(tokens) {
  const box = $("searchResults");
  box.innerHTML = "";
  if (!tokens || !tokens.length) {
    box.innerHTML = `<div class="hint">Kein Token gefunden. Tipp: ganze Mint-Adresse einfügen.</div>`;
    return;
  }
  tokens.forEach((t) => {
    const row = document.createElement("div");
    row.className = "token-row" + (t.mint === ACTIVE_MINT ? " active-tok" : "");
    row.title = "Klicken, um dieses Token zu handeln";
    const badge = t.verified
      ? `<span class="vpill yes">✔ verifiziert</span>`
      : `<span class="vpill no">? unbestätigt</span>`;
    const price = t.price_usd != null ? `$${fmtSmall(t.price_usd)}` : "";
    row.innerHTML = `<div><div class="name">${esc(t.symbol) || "?"} · ${esc(t.name)}${badge}</div>
      <div class="mint">${esc((t.mint || "").slice(0, 14))}… · ${t.decimals} dec</div></div>
      <div class="mc">${price}</div>`;
    row.addEventListener("click", () =>
      selectToken({ mint: t.mint, symbol: t.symbol || "TOKEN", decimals: t.decimals ?? 6 })
    );
    box.appendChild(row);
  });
}

function renderWatchlist(tokens) {
  const box = $("watchlist");
  box.innerHTML = "";
  if (!tokens.length) { box.innerHTML = `<div class="hint">Keine Tokens gefunden.</div>`; return; }
  tokens.forEach((t) => {
    const row = document.createElement("div");
    row.className = "token-row" + (t.mint === ACTIVE_MINT ? " active-tok" : "");
    row.title = "Klicken, um als aktives Token zu übernehmen";
    row.innerHTML = `<div><div class="name">${esc(t.symbol) || "?"} · ${esc(t.name)}</div>
      <div class="mint">${esc((t.mint || "").slice(0, 10))}…</div></div>
      <div class="mc">$${num(t.usd_market_cap, 0)}</div>`;
    row.addEventListener("click", () =>
      selectToken({ mint: t.mint || "", symbol: t.symbol || "TOKEN", decimals: 6 })
    );
    box.appendChild(row);
  });
}

function toast(msg, err = false) {
  const t = $("toast");
  t.textContent = msg;
  t.className = "toast show" + (err ? " err" : "");
  clearTimeout(t._t);
  t._t = setTimeout(() => (t.className = "toast"), 3200);
}

// ---------------------------------------------------------------------------
// tiny JS indicators (chart overlay + mock backend)
// ---------------------------------------------------------------------------
function emaJS(values, period) {
  const out = new Array(values.length).fill(null);
  if (values.length < period) return out;
  const k = 2 / (period + 1);
  let prev = values.slice(0, period).reduce((a, b) => a + b, 0) / period;
  out[period - 1] = prev;
  for (let i = period; i < values.length; i++) { prev = (values[i] - prev) * k + prev; out[i] = prev; }
  return out;
}
function rsiJS(values, period) {
  if (values.length <= period) return null;
  let gain = 0, loss = 0;
  for (let i = 1; i <= period; i++) { const d = values[i] - values[i - 1]; d >= 0 ? (gain += d) : (loss -= d); }
  let ag = gain / period, al = loss / period;
  for (let i = period + 1; i < values.length; i++) {
    const d = values[i] - values[i - 1];
    ag = (ag * (period - 1) + Math.max(d, 0)) / period;
    al = (al * (period - 1) + Math.max(-d, 0)) / period;
  }
  if (al === 0) return 100;
  return 100 - 100 / (1 + ag / al);
}

// ---------------------------------------------------------------------------
// Mock backend (only used when no Tauri runtime is present)
// ---------------------------------------------------------------------------
const Mock = (() => {
  const state = {
    config: {
      env: "paper", mode: "advisory", style: "scalping",
      dex: { rpc_url: "https://api.mainnet-beta.solana.com", jupiter_url: "https://lite-api.jup.ag", pumpfun_url: "https://frontend-api-v3.pump.fun", wallet_path: null },
      risk: { trade_size_sol: 0.1, slippage_bps: 100, priority_fee_micro_lamports: 100000, take_profit_pct: 0.2, stop_loss_pct: 0.1, max_open_positions: 3, min_auto_confidence: 0.7, max_live_trade_sol: 0.5, max_price_impact_pct: 0.15, max_priority_lamports: 2000000 },
      ai: { model: "claude-opus-4-8", enabled: false },
      auto: { enabled: false, stop_loss_pct: 0.1, take_profit_pct: 0.2, trailing_stop_pct: 0.08, exit_on_reverse: true, max_open_positions: 3, min_confidence: 0.7, cooldown_secs: 15, max_hold_secs: 0, daily_loss_limit_eur: 0, interval_secs: 3, use_ai: false },
      kraken: { demo: true, coin: "BTC", leverage: 3, order_size: 1 },
      fx_fallback_usd_eur: 0.92,
    },
    aiKey: null,
    candles: [], positions: [], nextId: 1,
    mint: "So11111111111111111111111111111111111111112", symbol: "DEMO", decimals: 9,
    sol_usd: 152.4, usd_eur: 0.92,
    auto: { peaks: {}, lastEntry: null, lastTick: 0, log: [] },
    kraken: { hasCreds: false, positions: [] },
  };
  const perp = (coin) => ({ BTC: "PF_XBTUSD", ETH: "PF_ETHUSD", SOL: "PF_SOLUSD" }[(coin || "BTC").toUpperCase()] || (coin || "BTC").toUpperCase());
  const krakenMark = (coin) => { const base = { BTC: 95000, ETH: 3500, SOL: 150 }[(coin || "BTC").toUpperCase()] || 100; return base * (1 + (Math.random() - 0.5) * 0.01); };
  const last = () => (state.candles.length ? state.candles[state.candles.length - 1].close : 0);

  function gen(opts) {
    let price = opts.start || 0.0001, out = [];
    const now = Math.floor(Date.now() / 1000) - opts.points;
    for (let i = 0; i < opts.points; i++) {
      const shock = (Math.random() - 0.5) * 2 * (opts.volatility || 0.02);
      const open = price; price = Math.max(1e-12, price * (1 + (opts.trend || 0) + shock));
      out.push({ ts: now + i, open, high: Math.max(open, price) * 1.004, low: Math.min(open, price) * 0.996, close: price, volume: 1000 + Math.random() * 4000 });
    }
    return out;
  }

  function evaluate() {
    const closes = state.candles.map((c) => c.close);
    const price = last();
    const snap = { price };
    if (closes.length < 25) return { action: "hold", confidence: 0, reasons: ["Zu wenig Daten – Demo laden."], indicators: snap };
    const rsi = rsiJS(closes, 14), ef = emaJS(closes, 9).at(-1), es = emaJS(closes, 21).at(-1);
    const ema12 = emaJS(closes, 12), ema26 = emaJS(closes, 26);
    const macdArr = ema12.map((v, i) => (v != null && ema26[i] != null ? v - ema26[i] : null));
    const macdLine = macdArr.at(-1);
    const sigLine = emaJS(macdArr.filter((v) => v != null), 9).at(-1);
    const hist = macdLine != null && sigLine != null ? macdLine - sigLine : 0;
    const vwap = state.candles.reduce((a, c) => a + ((c.high + c.low + c.close) / 3) * c.volume, 0) / state.candles.reduce((a, c) => a + c.volume, 0);
    // Lightweight extended indicators so the preview mirrors the Rust strategy.
    const win = closes.slice(-14), hi = Math.max(...win), lo = Math.min(...win);
    const range = hi - lo;
    const stochK = range > 0 ? ((price - lo) / range) * 100 : 50;
    const prev10 = closes.at(-11) ?? closes[0];
    const rocVal = prev10 ? ((price - prev10) / prev10) * 100 : 0;
    Object.assign(snap, {
      rsi, ema_fast: ef, ema_slow: es, macd: macdLine, macd_hist: hist, vwap,
      bb_lower: price * 0.97, bb_upper: price * 1.03, atr: price * 0.02,
      stoch_k: stochK, stoch_d: stochK, adx: 20 + Math.abs(rocVal),
      plus_di: ef > es ? 28 : 15, minus_di: ef > es ? 15 : 28,
      cci: (price - vwap) / (0.015 * (price * 0.02 || 1)),
      williams_r: range > 0 ? ((hi - price) / range) * -100 : -50,
      obv: state.candles.reduce((a, c, i) => a + (i > 0 && c.close >= state.candles[i - 1].close ? c.volume : -c.volume), 0),
      roc: rocVal,
    });

    const reasons = [];
    let votes = [0, 0, 0, 0, 0];
    votes[0] = Math.max(-1, Math.min(1, (50 - rsi) / 20));
    if (rsi <= 30) reasons.push(`RSI ${rsi.toFixed(0)} → überverkauft (Kaufzone)`);
    else if (rsi >= 70) reasons.push(`RSI ${rsi.toFixed(0)} → überkauft (Verkaufszone)`);
    votes[1] = Math.max(-1, Math.min(1, ((ef - es) / es) * 50));
    reasons.push(ef > es ? "EMA-fast über EMA-slow → Aufwärtstrend" : "EMA-fast unter EMA-slow → Abwärtstrend");
    votes[2] = Math.max(-1, Math.min(1, hist / (price * 0.002)));
    if (hist > 0) reasons.push("MACD-Histogramm positiv → bullishes Momentum");
    else if (hist < 0) reasons.push("MACD-Histogramm negativ → bearishes Momentum");
    votes[4] = Math.max(-1, Math.min(1, ((price - vwap) / vwap) * 100));
    reasons.push(price > vwap ? "Preis über VWAP → Käufer im Vorteil" : "Preis unter VWAP → Verkäufer im Vorteil");
    const w = [1.3, 1.0, 1.0, 1.2, 0.7], net = votes.reduce((a, v, i) => a + v * w[i], 0) / w.reduce((a, b) => a + b, 0);
    const action = net >= 0.25 ? "buy" : net <= -0.25 ? "sell" : "hold";
    return { action, confidence: Math.min(1, Math.abs(net)), reasons, indicators: snap };
  }

  function openPos() {
    const price = last();
    if (!price) throw "Noch keine Preisdaten – erst Demo/Preis laden.";
    const size = state.config.risk.trade_size_sol, slip = state.config.risk.slippage_bps / 1e4;
    const fee = size * 0.01, eff = price * (1 + slip), qty = (size - fee) / eff;
    const rate = state.sol_usd * state.usd_eur;
    const pos = { id: state.nextId++, opened_ts: Math.floor(Date.now() / 1000), closed_ts: null, env: state.config.env, style: state.config.style, token_mint: state.mint, token_symbol: state.symbol, token_decimals: state.decimals, qty_token: qty, entry_price_sol: eff, entry_value_eur: size * rate, entry_fee_eur: fee * rate, exit_price_sol: null, exit_value_eur: null, exit_fee_eur: null, sol_usd_entry: state.sol_usd, sol_usd_exit: null, usd_eur: state.usd_eur, status: "open", pnl_eur: null, pnl_pct: null, entry_tx: state.config.env === "live" ? "MockEntryTx" + Math.random().toString(36).slice(2, 10) : null, exit_tx: null };
    state.positions.unshift(pos); return pos;
  }
  function closePos(id) {
    const p = state.positions.find((x) => x.id === id); if (!p) throw "Position nicht gefunden";
    const price = last(), slip = state.config.risk.slippage_bps / 1e4, eff = price * (1 - slip);
    const gross = p.qty_token * eff, fee = gross * 0.01, net = gross - fee, rate = state.sol_usd * state.usd_eur;
    p.exit_price_sol = eff; p.exit_value_eur = net * rate; p.exit_fee_eur = fee * rate; p.status = "closed"; p.closed_ts = Math.floor(Date.now() / 1000);
    p.sol_usd_exit = state.sol_usd;
    p.exit_tx = p.env === "live" ? "MockExitTx" + Math.random().toString(36).slice(2, 10) : null;
    p.pnl_eur = p.exit_value_eur - p.entry_value_eur - p.entry_fee_eur - p.exit_fee_eur;
    p.pnl_pct = p.pnl_eur / p.entry_value_eur; return p;
  }
  function stats() {
    const closed = state.positions.filter((p) => p.status === "closed");
    const wins = closed.filter((p) => p.pnl_eur > 0).length, losses = closed.length - wins;
    return {
      realized_pnl_eur: closed.reduce((a, p) => a + p.pnl_eur, 0),
      total_fees_eur: state.positions.reduce((a, p) => a + (p.entry_fee_eur || 0) + (p.exit_fee_eur || 0), 0),
      open_positions: state.positions.filter((p) => p.status === "open").length,
      closed_positions: closed.length, wins, losses, win_rate: closed.length ? wins / closed.length : 0,
    };
  }
  const view = () => ({ candles: state.candles, mint: state.mint, symbol: state.symbol, sol_usd: state.sol_usd, usd_eur: state.usd_eur, last_price_sol: last() });

  const fakeTokens = () => Array.from({ length: 12 }, (_, i) => ({ mint: "Fk" + Math.random().toString(36).slice(2, 12), name: ["Doge", "Pepe", "Wif", "Bonk", "Cat", "Moon"][i % 6] + " " + (i + 1), symbol: ["DOGE", "PEPE", "WIF", "BONK", "CAT", "MOON"][i % 6], usd_market_cap: Math.random() * 500000, created_timestamp: Date.now(), complete: false }));

  // --- mock auto-pilot: mirrors core/src/autotrader.rs decide() ---
  function autoLog(kind, message) {
    state.auto.log.unshift({ ts: Math.floor(Date.now() / 1000), kind, message });
    if (state.auto.log.length > 200) state.auto.log.length = 200;
  }
  function startOfDay() { const t = Math.floor(Date.now() / 1000); return t - (t % 86400); }
  function realizedToday() {
    const s = startOfDay();
    return state.positions.filter((p) => p.status === "closed" && (p.closed_ts || 0) >= s).reduce((a, p) => a + (p.pnl_eur || 0), 0);
  }
  function autoStep() {
    const a = state.config.auto;
    if (!a.enabled) return null;
    // drift the price so the demo actually trades
    const price = Math.max(1e-12, last() * (1 + (Math.random() - 0.46) * 0.05));
    state.candles.push({ ts: Math.floor(Date.now() / 1000), open: last(), high: Math.max(last(), price), low: Math.min(last(), price), close: price, volume: 1000 });
    const sig = evaluate();
    const now = Math.floor(Date.now() / 1000);
    const open = state.positions.filter((p) => p.status === "open" && p.token_mint === state.mint && p.env === state.config.env);
    // exits
    open.forEach((p) => {
      const peak = state.auto.peaks[p.id] = Math.max(state.auto.peaks[p.id] || p.entry_price_sol, price);
      const change = (price - p.entry_price_sol) / p.entry_price_sol;
      let reason = null;
      if (change <= -a.stop_loss_pct) reason = `Stop-Loss: ${(change * 100).toFixed(1)} %`;
      else if (a.take_profit_pct > 0 && change >= a.take_profit_pct) reason = `Take-Profit: +${(change * 100).toFixed(1)} %`;
      else if (a.trailing_stop_pct > 0 && price > p.entry_price_sol && (peak - price) / peak >= a.trailing_stop_pct) reason = `Trailing-Stop: −${(((peak - price) / peak) * 100).toFixed(1)} % vom Hoch`;
      else if (a.max_hold_secs > 0 && now - p.opened_ts >= a.max_hold_secs) reason = `Zeit-Exit`;
      else if (a.exit_on_reverse && sig.action === "sell" && sig.confidence >= a.min_confidence) reason = `Gegensignal VERKAUF`;
      if (reason) {
        const closed = closePos(p.id); delete state.auto.peaks[p.id];
        autoLog("exit", `${closed.token_symbol} · ${reason} · P/L ${(closed.pnl_eur || 0) >= 0 ? "+" : ""}${(closed.pnl_eur || 0).toFixed(2)} €`);
      }
    });
    // entry
    const stillOpen = state.positions.filter((p) => p.status === "open" && p.token_mint === state.mint && p.env === state.config.env).length;
    const killSwitch = a.daily_loss_limit_eur > 0 && realizedToday() <= -a.daily_loss_limit_eur;
    const cooldownOk = !state.auto.lastEntry || now - state.auto.lastEntry >= a.cooldown_secs;
    if (!killSwitch && sig.action === "buy" && sig.confidence >= a.min_confidence && stillOpen < a.max_open_positions && cooldownOk) {
      try { const pos = openPos(); state.auto.lastEntry = now; state.auto.peaks[pos.id] = pos.entry_price_sol; autoLog("entry", `${pos.token_symbol} · Auto-Kauf ${(sig.confidence * 100).toFixed(0)} % · ${pos.qty_token.toFixed(4)} Stück`); }
      catch (e) { autoLog("error", "Kauf: " + e); }
    }
    state.auto.lastTick = now;
    return null;
  }
  function autoStatus() {
    return {
      enabled: state.config.auto.enabled, interval_secs: state.config.auto.interval_secs,
      last_tick_ts: state.auto.lastTick, managed_positions: Object.keys(state.auto.peaks).length,
      realized_today_eur: realizedToday(), last_error: null, log: state.auto.log.slice(0, 200),
    };
  }

  return {
    async invoke(cmd, args) {
      switch (cmd) {
        case "get_config": return JSON.parse(JSON.stringify(state.config));
        case "save_config": state.config = args.config; return null;
        case "get_market": return view();
        case "set_candles": state.candles = args.candles; return null;
        case "demo_series": state.candles = gen(args.opts); return state.candles;
        case "evaluate_signal": return evaluate();
        case "get_stats": return stats();
        case "list_positions": {
          let l = state.positions;
          if (args.status === "open") l = l.filter((p) => p.status === "open");
          if (args.status === "closed") l = l.filter((p) => p.status === "closed");
          return l.slice(0, args.limit || 100);
        }
        case "paper_buy": return openPos();
        case "close_position": return closePos(args.id);
        case "poll_price": {
          const price = Math.max(1e-12, last() * (1 + (Math.random() - 0.48) * 0.04));
          state.candles.push({ ts: Math.floor(Date.now() / 1000), open: last(), high: Math.max(last(), price), low: Math.min(last(), price), close: price, volume: 1000 });
          return view();
        }
        case "dex_status": return { connected: true, wallet_address: state.config.dex.wallet_path ? "MockWa11et1111111111111111111111111111111111" : null, sol_balance: state.config.dex.wallet_path ? 2.345 : null, sol_usd: state.sol_usd, usd_eur: state.usd_eur, env: state.config.env, message: "Vorschau-Modus: simulierte Verbindung." };
        case "set_token": state.mint = args.mint; state.symbol = args.symbol; state.decimals = args.decimals; state.candles = []; return null;
        case "search_tokens": {
          const q = (args.query || "").trim().toLowerCase();
          if (q.length < 2) return [];
          const base = [
            { symbol: "SOL", name: "Wrapped SOL", mint: "So11111111111111111111111111111111111111112", decimals: 9, price_usd: state.sol_usd, verified: true },
            { symbol: "BONK", name: "Bonk", mint: "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263", decimals: 5, price_usd: 0.0000234, verified: true },
            { symbol: "WIF", name: "dogwifhat", mint: "EKpQGSJtjMFqKZ9KQanSqYXRcF8fBopzLHYxdM65zcjm", decimals: 6, price_usd: 1.82, verified: true },
            { symbol: "JUP", name: "Jupiter", mint: "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN", decimals: 6, price_usd: 0.64, verified: true },
            { symbol: "USDC", name: "USD Coin", mint: "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", decimals: 6, price_usd: 1.0, verified: true },
          ];
          const hits = base.filter((t) => t.symbol.toLowerCase().includes(q) || t.name.toLowerCase().includes(q) || t.mint.toLowerCase().includes(q));
          if (hits.length) return hits;
          // Looks like a raw mint address the user pasted — echo it back tradeable.
          if (q.length >= 32) return [{ symbol: "TOKEN", name: "(Suchergebnis)", mint: args.query.trim(), decimals: 6, price_usd: null, verified: false }];
          return [{ symbol: q.toUpperCase().slice(0, 6), name: "(Vorschau-Treffer)", mint: "Fk" + Math.random().toString(36).slice(2, 12), decimals: 6, price_usd: Math.random() * 0.01, verified: false }];
        }
        case "wallet_balance": if (!state.config.dex.wallet_path) throw "Kein Wallet gesetzt."; return 2.345;
        case "pumpfun_newest": return fakeTokens().slice(0, args.limit || 12);
        case "export_trades_csv": {
          const header = "id,opened_utc,closed_utc,env,style,symbol,mint,side,qty_token,entry_price_sol,exit_price_sol,entry_value_eur,exit_value_eur,entry_fee_eur,exit_fee_eur,fees_total_eur,pnl_eur,pnl_pct,sol_usd_entry,sol_usd_exit,usd_eur,status,entry_tx,exit_tx";
          const iso = (t) => (t ? new Date(t * 1000).toISOString().replace(/\.\d+Z$/, "Z") : "");
          const esc = (v) => { const s = v == null ? "" : String(v); return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s; };
          const rows = state.positions.map((p) => [
            p.id, iso(p.opened_ts), iso(p.closed_ts), p.env, p.style, p.token_symbol, p.token_mint, "long",
            p.qty_token, p.entry_price_sol, p.exit_price_sol ?? "", p.entry_value_eur, p.exit_value_eur ?? "",
            p.entry_fee_eur, p.exit_fee_eur ?? "", (p.entry_fee_eur || 0) + (p.exit_fee_eur || 0),
            p.pnl_eur ?? "", p.pnl_pct ?? "", p.sol_usd_entry, p.sol_usd_exit ?? "", p.usd_eur, p.status,
            p.entry_tx ?? "", p.exit_tx ?? "",
          ].map(esc).join(","));
          const csv = [header, ...rows].join("\n") + "\n";
          return { csv, path: "", rows: rows.length };
        }
        case "kraken_status": {
          const k = state.config.kraken;
          return { has_creds: state.kraken.hasCreds, demo: k.demo, coin: k.coin, symbol: perp(k.coin), leverage: k.leverage, order_size: k.order_size };
        }
        case "set_kraken_creds": state.kraken.hasCreds = !!(args.apiKey && args.apiSecret); return null;
        case "clear_kraken_creds": state.kraken.hasCreds = false; return null;
        case "kraken_price": return krakenMark(state.config.kraken.coin);
        case "kraken_open": {
          if (!state.kraken.hasCreds) throw "Kein Kraken-API-Key gesetzt.";
          const coin = state.config.kraken.coin, sym = perp(coin), side = args.side === "short" ? "short" : "long";
          state.kraken.positions.push({ symbol: sym, side, size: args.size, entry_price: krakenMark(coin), unrealized_pnl: 0 });
          return { status: "placed", order_id: "mock-" + Math.random().toString(36).slice(2, 10), raw: {} };
        }
        case "kraken_close": {
          if (!state.kraken.hasCreds) throw "Kein Kraken-API-Key gesetzt.";
          const i = state.kraken.positions.findIndex((p) => p.side === args.side);
          if (i >= 0) state.kraken.positions.splice(i, 1);
          return { status: "placed", order_id: "mock-" + Math.random().toString(36).slice(2, 10), raw: {} };
        }
        case "kraken_positions": {
          if (!state.kraken.hasCreds) return [];
          const mark = krakenMark(state.config.kraken.coin);
          return state.kraken.positions.map((p) => ({ ...p, unrealized_pnl: (p.side === "long" ? 1 : -1) * (mark - p.entry_price) * p.size }));
        }
        case "news_headlines": {
          const src = ["CoinDesk", "Cointelegraph", "Decrypt"];
          const heads = [
            "Bitcoin hält sich über wichtiger Unterstützung, Analysten erwarten Ausbruch",
            "Ethereum-Staking-Zuflüsse steigen trotz volatiler Woche",
            "Solana-Ökosystem verzeichnet Rekord an aktiven Wallets",
            "SEC-Entscheidung zu weiteren Krypto-ETFs rückt näher",
            "Memecoin-Hype flaut ab — Trader rotieren in Large Caps",
          ];
          const per = args.perSource || 5;
          const out = [];
          src.forEach((s) => heads.slice(0, per).forEach((h) => out.push({ source: s, title: `(Vorschau) ${h}`, published: null })));
          return out;
        }
        case "auto_status": return autoStatus();
        case "set_auto_enabled": state.config.auto.enabled = !!args.enabled; autoLog("info", args.enabled ? "Auto-Pilot gestartet." : "Auto-Pilot gestoppt."); return null;
        case "auto_step": return autoStep();
        case "set_claude_key": state.aiKey = (args.key || "").trim() || null; return null;
        case "clear_claude_key": state.aiKey = null; return null;
        case "ai_status": return { has_key: !!state.aiKey, model: state.config.ai.model, enabled: state.config.ai.enabled };
        case "ai_recommend": {
          if (!state.aiKey) throw "Kein Claude-API-Key gesetzt.";
          const sig = evaluate();
          const acts = ["buy", "sell", "hold"];
          const action = acts.includes(sig.action) ? sig.action : "hold";
          return {
            action,
            confidence: Math.min(1, (sig.confidence || 0.3) + 0.1),
            reasoning: `(Vorschau) Auf Basis von ${sig.reasons[0] || "der Indikatoren"} und dem Momentum wirkt die Lage ${action === "buy" ? "leicht bullisch" : action === "sell" ? "eher bearish" : "neutral"}. In echt analysiert hier Claude die Momentaufnahme.`,
            risk_note: "Memecoin-/DEX-Handel ist hochriskant; Position klein halten und Stop-Loss setzen.",
            model: state.config.ai.model,
          };
        }
        default: throw "unbekannter Befehl: " + cmd;
      }
    },
  };
})();

window.addEventListener("DOMContentLoaded", boot);
