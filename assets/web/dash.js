function setTxt(id, val) {
  const el = document.getElementById(id);
  if (el) el.textContent = String(val);
}

function setBar(core, id, pct) {
  const el = document.getElementById(id);
  if (el) el.style.width = core.clamp(pct, 0, 100) + "%";
}

window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const { api, core, i18n, byId } = ctx;

  async function sendRemote(act) {
    setTxt("remoteStatus", i18n.t("dash_sending", { action: act }));
    try {
      const res = await api.postJson("/api/remote", { action: act });
      if (res.ok) {
        setTxt("remoteStatus", "OK: " + act);
      } else {
        setTxt("remoteStatus", i18n.t("dash_err_prefix") + " " + (res.data.error || i18n.t("op_failed")));
      }
    } catch {
      setTxt("remoteStatus", i18n.t("dash_comm_fail"));
    }
  }

  async function refreshTelemetry() {
    try {
      const t = await api.getJson("/api/telemetry");
      setTxt("tMem", t.mem_used + " MB / " + t.mem_total + " MB");
      setTxt("tMemAvail", String(t.mem_avail));
      setBar(core, "bMem", core.calcPct(t.mem_used, t.mem_total));
      setTxt("tCma", String(t.cma_free_mb));
      setTxt("tCmaTot", String(t.cma_total_mb));
      setTxt("tZramAlgo", String(t.zram_algo));
      setTxt("tSwap", t.swap_used + " MB / " + t.swap_total + " MB");
      setBar(core, "bSwap", core.calcPct(t.swap_used, t.swap_total));
      setTxt("tSwappiness", String(t.swappiness));
      setTxt("tDisk", Number(t.disk_used_gb || 0).toFixed(2) + " / " + Number(t.disk_total_gb || 0).toFixed(2) + " GB (" + t.disk_pct + "%)");
      setBar(core, "bDisk", t.disk_pct);
      setTxt("tSoc", String(t.soc_temp));
      setTxt("tSocSub", String(t.soc_temp));
      setTxt("tCpu", t.cpu_freq_mhz ? (t.cpu_freq_mhz + " MHz") : "--");
      setTxt("tGpu", t.gpu_freq_mhz ? (t.gpu_freq_mhz + " MHz") : "--");
      setTxt("tGov", String(t.gpu_gov || "--"));
      setTxt("tLoad", String(t.load_avg || "--"));
      setTxt("tUptime", String(t.uptime || "--"));
      setTxt("tMode", String(t.session_mode || "linuxtv"));
      setTxt("tNow", t.now_playing ? t.now_playing : (t.kodi_alive ? i18n.t("kodi_ready_idle") : i18n.t("desktop_standby")));
    } catch {
      /* silent background telemetry poll */
    }
  }

  document.querySelectorAll("[data-pct]").forEach(function (el) {
    el.style.width = core.clamp(el.getAttribute("data-pct") || 0, 0, 100) + "%";
  });

  const remoteCard = byId("remoteCard");
  if (remoteCard) {
    remoteCard.addEventListener("click", function (ev) {
      const btn = ev.target && ev.target.closest ? ev.target.closest("[data-remote]") : null;
      if (btn) sendRemote(btn.getAttribute("data-remote"));
    });
  }

  if (window.LinuxBoxQr) {
    window.LinuxBoxQr.mountQrCard(ctx, {
      targetsEl: byId("dashQrTargets"),
      imgEl: byId("dashQrImg"),
      urlEl: byId("dashQrUrl"),
      pinBtnEl: byId("btnDashPin"),
      pinValEl: byId("dashPinVal"),
      revealEls: [byId("dashPinRow"), byId("dashPinHint")]
    });
  }

  setInterval(refreshTelemetry, 3000);
});
