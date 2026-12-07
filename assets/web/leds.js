window.addEventListener("DOMContentLoaded", function () {
  "use strict";
  const LB = window.LinuxBox;
  if (!LB) return;

  const SEM_ROLES = [
    ["booting", false], ["online", false], ["busy", false], ["warning", false], ["standby", false], ["shutdown", false],
    ["net_eth_idle", true], ["net_eth_txrx", true], ["net_wifi_idle", true], ["net_wifi_txrx", true], ["net_degraded", true], ["net_down", true]
  ];
  const POWER_OPTS = ["green", "lime", "orange", "red_weak", "red_strong", "power_off", "off"];
  const NET_OPTS = ["net_green", "net_lime", "net_yellow", "net_orange", "net_red_weak", "net_red_strong", "net_off", "off"];
  const COLOR_MAP = {
    green_pure: "#22c55e", green: "#22c55e", light_green_mix: "#4ade80",
    lime: "#a3e635", net_lime: "#a3e635", solid_lime: "#a3e635",
    net_yellow: "#facc15", solid_yellow: "#facc15",
    orange: "#fb923c", net_orange: "#fb923c", solid_orange: "#fb923c", activity_orange: "#fb923c",
    red_weak: "#991b1b", solid_red_weak: "#991b1b", net_red_weak: "#991b1b",
    red_strong: "#ef4444", red_standby: "#ef4444", net_red_strong: "#ef4444", solid_red_strong: "#ef4444", solid_red: "#ef4444",
    power_off: "#1e293b", off: "#1e293b", net_off: "#1e293b", net_green: "#22c55e", solid_green: "#22c55e", breathe: "#38bdf8"
  };

  function resolvePreviewColor(st, isNet) {
    const mode = st.state || "wake";
    const sem = st.semantics || {};
    if (!isNet) {
      if (mode === "standby") return COLOR_MAP[(sem.standby || "red_weak").replace("blink:", "")] || "#991b1b";
      if (mode === "shutdown") return COLOR_MAP[(sem.shutdown || "red_strong").replace("blink:", "")] || "#ef4444";
      if (mode === "night") return "#1e293b";
      if (mode === "busy") return COLOR_MAP[(sem.busy || "lime").replace("blink:", "")] || "#a3e635";
      if (mode === "warning") return COLOR_MAP[(sem.warning || "orange").replace("blink:", "")] || "#fb923c";
      if (st.power_mode === "green_pure") return COLOR_MAP[(sem.online || "green").replace("blink:", "")] || "#22c55e";
      return COLOR_MAP[st.power_mode] || "#22c55e";
    }
    if (mode === "standby" || mode === "shutdown" || mode === "night") return "#1e293b";
    if (st.net_mode === "activity") {
      const nl = st.net_live || {};
      if (nl.status === "down") return COLOR_MAP[(sem.net_down || "net_red_strong").replace("blink:", "")] || "#ef4444";
      if (nl.status === "degraded") return COLOR_MAP[(sem.net_degraded || "net_orange").replace("blink:", "")] || "#fb923c";
      if (nl.transport === "wifi") return COLOR_MAP[(sem.net_wifi_idle || "net_lime").replace("blink:", "")] || "#a3e635";
      return COLOR_MAP[(sem.net_eth_idle || "net_green").replace("blink:", "")] || "#22c55e";
    }
    return COLOR_MAP[st.net_mode] || "#22c55e";
  }

  LB.initPage({
    onReady: function (ctx) {
      const api = ctx.api;
      const store = ctx.store;
      const toast = ctx.toast;
      const t = ctx.i18n.t;
      const byId = ctx.byId;
      let simTimer = null;

      function tickSim() {
        const st = store.get();
        const eff = st.effect || "solid";
        const mode = st.state || "wake";
        const p = byId("simPower"), n = byId("simNet");
        if (!p || !n) return;
        if (mode !== "wake" && mode !== "online") { p.style.opacity = "1"; n.style.opacity = "1"; return; }
        const sec = Date.now() / 1000.0;
        if (eff === "dual_wave") { const w = 0.5 + 0.5 * Math.cos(sec * 2.2); p.style.opacity = (0.25 + 0.75 * w).toFixed(2); n.style.opacity = (0.25 + 0.75 * (1 - w)).toFixed(2); }
        else if (eff === "semaphore" || eff === "tricolor_wave" || eff === "mali") { const c = ["#22c55e", "#facc15", "#ef4444", "#facc15"]; const i = Math.floor(sec * 0.9); const cp = c[i % 4]; const cn = c[(i + 1) % 4]; p.style.background = cp; p.style.boxShadow = "0 0 14px " + cp; p.style.opacity = "1"; n.style.background = cn; n.style.boxShadow = "0 0 14px " + cn; n.style.opacity = "1"; }
        else if (eff === "xmas" || eff === "christmas" || eff === "natal") { const pal = ["#22c55e", "#ef4444", "#facc15", "#fb923c", "#a3e635"]; const i = Math.floor(sec * 1.6); const cp = pal[i % pal.length]; const cn = pal[(i + 2) % pal.length]; p.style.background = cp; p.style.boxShadow = "0 0 14px " + cp; p.style.opacity = "1"; n.style.background = cn; n.style.boxShadow = "0 0 14px " + cn; n.style.opacity = "1"; }
        else if (eff === "warm_shift") { const w = ["#22c55e", "#a3e635", "#fb923c", "#ef4444"]; const i = Math.floor(sec * 0.65); const cp = w[i % 4]; const cn = w[(i + 1) % 4]; p.style.background = cp; p.style.boxShadow = "0 0 14px " + cp; p.style.opacity = "1"; n.style.background = cn; n.style.boxShadow = "0 0 14px " + cn; n.style.opacity = "1"; }
        else if (eff === "breathe" || eff === "heartbeat") { const op = eff === "heartbeat" ? (0.18 + 0.82 * Math.pow(Math.abs(Math.sin(sec * 2.4)), 2)) : (0.15 + 0.85 * Math.pow(0.5 * (1 - Math.cos(sec * 1.8)), 2)); p.style.opacity = op.toFixed(2); n.style.opacity = op.toFixed(2); }
        else if (eff === "candle") { const fl = 0.5 + 0.5 * Math.sin(sec * 4.5); p.style.background = fl > 0.5 ? "#facc15" : "#dc2626"; p.style.boxShadow = "0 0 14px " + p.style.background; p.style.opacity = (0.72 + 0.28 * fl).toFixed(2); n.style.background = fl <= 0.5 ? "#f59e0b" : "#ef4444"; n.style.boxShadow = "0 0 14px " + n.style.background; n.style.opacity = (0.98 - 0.24 * fl).toFixed(2); }
        else { p.style.opacity = "1"; n.style.opacity = "1"; }
      }

      function syncSimTimer(st) {
        const eff = (st && st.effect) || "solid";
        const mode = (st && st.state) || "wake";
        const active = (mode === "wake" || mode === "online") && eff !== "solid" && eff !== "mali_flag";
        if (active) {
          tickSim();
          if (!simTimer) simTimer = setInterval(tickSim, 140);
          return;
        }
        if (simTimer) {
          clearInterval(simTimer);
          simTimer = null;
        }
        const p = byId("simPower"), n = byId("simNet");
        if (p) p.style.opacity = "1";
        if (n) n.style.opacity = "1";
      }

      function buildSemGrid(st) {
        const box = byId("semGrid");
        box.innerHTML = "";
        SEM_ROLES.forEach(function (item) {
          const role = item[0], isNet = item[1];
          const cur = (st.semantics || {})[role] || "";
          const isBlink = cur.indexOf("blink:") === 0;
          const base = isBlink ? cur.slice(6) : cur;
          const row = document.createElement("div");
          row.className = "sem-row";
          const opts = (isNet ? NET_OPTS : POWER_OPTS).map(function (o) {
            return '<option value="' + o + '"' + (o === base ? " selected" : "") + ">" + o + "</option>";
          }).join("");
          row.innerHTML = "<strong>" + role + '</strong><select aria-label="' + role + '" data-sem-role="' + role + '">' + opts + '</select><label style="display:flex;gap:6px;align-items:center"><input type="checkbox" data-sem-blink="' + role + '"' + (isBlink ? " checked" : "") + "> blink</label>";
          box.appendChild(row);
        });
      }

      function renderState(st) {
        byId("bState").textContent = "state: " + (st.state || "wake");
        byId("bPreset").textContent = "preset: " + (st.preset || "standard");
        byId("bEffect").textContent = "effect: " + (st.effect || "solid") + " (" + (st.effect_speed || "normal") + ")";
        const nl = st.net_live || {};
        byId("bNet").textContent = "net: " + (nl.transport || "none") + ":" + (nl.status || "?") + (nl.active_iface ? " (" + nl.active_iface + ")" : "");
        byId("bTemp").textContent = st.thermal_c != null ? ("SoC: " + st.thermal_c + " C") : "SoC: --";

        const ipct = st.intensity_pct || 100;
        byId("rngInt").value = ipct;
        byId("lblInt").textContent = ipct + "%";
        byId("fInt").value = ipct;

        const si = st.standby_intensity_pct;
        byId("chkStandbyCustom").checked = si != null;
        byId("rngStb").disabled = si == null;
        byId("rngStb").value = si != null ? si : 100;
        byId("lblStb").textContent = si != null ? (si + "%") : "auto";

        document.querySelectorAll("[data-effect]").forEach(function (b) { b.classList.toggle("active", b.getAttribute("data-effect") === st.effect); });
        document.querySelectorAll("[data-speed]").forEach(function (b) { b.classList.toggle("active", b.getAttribute("data-speed") === st.effect_speed); });
        document.querySelectorAll("[data-pm]").forEach(function (b) { b.classList.toggle("active", b.getAttribute("data-pm") === st.power_mode); });
        document.querySelectorAll("[data-nm]").forEach(function (b) { b.classList.toggle("active", b.getAttribute("data-nm") === st.net_mode); });
        document.querySelectorAll("[data-preset]").forEach(function (b) { b.classList.toggle("active", b.getAttribute("data-preset") === st.preset); });
        buildSemGrid(st);

        const pc = resolvePreviewColor(st, false);
        const nc = resolvePreviewColor(st, true);
        byId("simPower").style.background = pc;
        byId("simPower").style.boxShadow = pc === "#1e293b" ? "none" : "0 0 14px " + pc;
        byId("simNet").style.background = nc;
        byId("simNet").style.boxShadow = nc === "#1e293b" ? "none" : "0 0 14px " + nc;
        syncSimTimer(st);
      }

      async function applyPatch(patch) {
        try {
          const res = await api.postJson("/api/leds", patch);
          if (!res.ok) { toast.show((res.data && res.data.error) || t("op_failed"), true); return; }
          const st = (res.data && res.data.status) || res.data || {};
          store.set(st);
          toast.show((st.preset || "standard") + " | " + (st.effect || "solid") + " | " + (st.intensity_pct ?? 100) + "%", false);
        } catch (err) {
          toast.show(String(err), true);
        }
      }

      document.body.addEventListener("click", function (ev) {
        const el = ev.target && ev.target.closest ? ev.target.closest("[data-patch]") : null;
        if (!el) return;
        try { applyPatch(JSON.parse(el.getAttribute("data-patch"))); } catch { /* ignore invalid JSON */ }
      });
      byId("rngInt").addEventListener("input", function () { byId("lblInt").textContent = this.value + "%"; });
      byId("rngInt").addEventListener("change", function () { applyPatch({ intensity_pct: Number(this.value) }); });
      byId("chkStandbyCustom").addEventListener("change", function () {
        applyPatch({ standby_intensity_pct: this.checked ? Number(byId("rngStb").value || 80) : null });
      });
      byId("rngStb").addEventListener("input", function () { byId("lblStb").textContent = this.value + "%"; });
      byId("rngStb").addEventListener("change", function () {
        if (byId("chkStandbyCustom").checked) applyPatch({ standby_intensity_pct: Number(this.value) });
      });
      byId("btnSaveSem").addEventListener("click", function () {
        const sem = {};
        SEM_ROLES.forEach(function (item) {
          const sel = document.querySelector('[data-sem-role="' + item[0] + '"]');
          const chk = document.querySelector('[data-sem-blink="' + item[0] + '"]');
          if (sel) sem[item[0]] = (chk && chk.checked ? "blink:" : "") + sel.value;
        });
        applyPatch({ semantics: sem });
      });

      store.subscribe(renderState);
      renderState(store.get());
    }
  });
});
