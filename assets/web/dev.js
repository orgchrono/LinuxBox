window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const { api, store, toast, t, escH, byId } = ctx;
  let liveIrTmr = null;

      async function postDev(payload) {
        try {
          const res = await api.postJson("/api/dev", payload);
          if (!res.ok) { toast.show(res.data.error || ("HTTP " + res.status), true, 4000); return null; }
          store.set(res.data);
          return res.data;
        } catch (err) {
          toast.show(String(err), true, 4000);
          return null;
        }
      }

      async function refreshDev(forceProbe) {
        try {
          store.set(await api.getJson("/api/dev" + (forceProbe ? "?refresh=1" : "")));
        } catch {
          /* ignore background poll failure */
        }
      }

      async function loadDevLog(src) {
        const pre = byId("logOut");
        if (pre) pre.textContent = src + "...";
        try {
          const txt = await api.getText("/api/dev/logs?source=" + encodeURIComponent(src));
          if (pre) pre.textContent = txt || "(empty)";
        } catch (err) {
          if (pre) pre.textContent = String(err);
        }
      }

      function renderAll(st) {
        const dm = st.dev_mode || {};
        const adbPort = st.adb_port || 5555;
        const adbOn = !!(dm.enabled && dm.adb_enabled);
        const p = st.probe || {};

        const bDev = byId("bDev");
        bDev.textContent = dm.enabled ? t("dev_enabled") : t("dev_disabled");
        bDev.className = "badge " + (dm.enabled ? "ok" : "");
        const bAdb = byId("bAdb");
        const adbCmd = "adb connect " + window.location.hostname + ":" + adbPort;
        bAdb.textContent = adbOn ? ("ADB TCP :" + adbPort + " ON") : "ADB TCP: OFF";
        bAdb.title = adbOn ? adbCmd : "";
        bAdb.className = "badge " + (adbOn ? "ok" : "");
        byId("bSoc").textContent = "SoC: " + (p.soc || "?") + " (" + (p.arch || "?") + ")";
        const bG = byId("bGuard");
        bG.textContent = "Power Guard: " + (p.elogind_power_guard ? "OK" : "MISSING");
        bG.className = "badge " + (p.elogind_power_guard ? "ok" : "warn");
        byId("bRam").textContent = "RAM: " + (p.ram_mb || 0) + " MiB";

        byId("btnToggleDev").textContent = dm.enabled ? t("dev_toggle_disable") : t("dev_toggle_enable");
        byId("btnToggleOsd").textContent = "Kodi Debug OSD: " + (dm.kodi_debug_osd ? "ON" : "OFF");
        byId("btnToggleAdb").textContent = "ADB TCP (:" + adbPort + "): " + (adbOn ? "ON" : "OFF");

        const rows = [
          ["Model", p.model || "unknown"],
          ["SoC / Family", (p.soc || "?") + " / " + (p.soc_family || "?") + " (" + (p.arch || "?") + ")"],
          ["GPU / VPU", (p.gpu_driver || "?") + " | " + (p.vpu_driver || "?")],
          ["Storage", (p.storage_kind || "?") + " | " + ((p.blocks || []).join(", ") || "-")],
          ["Network / Wi-Fi", ((p.net_ifaces || []).join(", ") || "-") + " | Wi-Fi: " + ((p.wifi_hints || []).join(", ") || "-")],
          ["ALSA Audio", (p.alsa_cards || []).join(" | ") || "-"],
          ["IR / LIRC", ((p.rc_devices || []).map(function (x) { return x.rc + "(" + (x.driver || x.name) + ")"; }).join(", ") || "-")]
        ];
        byId("probeBody").innerHTML = rows.map(function (r) {
          return "<tr><th style='width:140px'>" + escH(r[0]) + "</th><td>" + escH(r[1]) + "</td></tr>";
        }).join("");

        const irBody = byId("irBody");
        irBody.innerHTML = "";
        (st.ir_bindings || []).forEach(function (b) {
          const tr = document.createElement("tr");
          const scTxt = b.scancode ? ("<code>" + escH(b.scancode) + "</code>" + (b.key_name ? " <small>(" + escH(b.key_name) + ")</small>" : "")) : "-";
          tr.innerHTML = "<td><code>" + escH(b.scope) + "</code></td><td>" + escH(b.label) + "</td><td>" + scTxt + "</td><td>" + escH(b.source) + "</td><td></td>";
          const tdOps = tr.lastElementChild;
          const bCap = document.createElement("button");
          bCap.type = "button";
          bCap.className = "btn btn-sec";
          bCap.textContent = t("dev_cap_btn");
          bCap.addEventListener("click", async function () {
            toast.show(b.label + " (10s)...", false, 4500);
            const out = await postDev({ action: "capture_assign", scope: b.scope, target_action: b.action });
            if (out && out.assigned) toast.show(b.label + " -> " + out.assigned.scancode, false, 4000);
          });
          tdOps.appendChild(bCap);
          if (b.source === "custom") {
            const bClr = document.createElement("button");
            bClr.type = "button";
            bClr.className = "btn btn-mut";
            bClr.style.marginLeft = "6px";
            bClr.textContent = t("dev_clear_btn");
            bClr.addEventListener("click", function () { postDev({ action: "unbind", scope: b.scope, target_action: b.action }); });
            tdOps.appendChild(bClr);
          }
          irBody.appendChild(tr);
        });

        const evs = ctx.core.reverseCopy(st.ir_last_events || []);
        byId("evBody").innerHTML = evs.length ? evs.map(function (e) {
          return "<tr><td><code>" + escH(e.scancode) + "</code></td><td>" + escH(e.key) + "</td><td>" + escH(e.mode) + "</td><td>" + escH(e.action || "-") + "</td><td>" + escH(e.disposition) + "</td></tr>";
        }).join("") : "<tr><td colspan='5' style='color:var(--muted)'>" + escH(t("dev_ir_empty")) + "</td></tr>";
      }

      byId("btnToggleDev").addEventListener("click", function () {
        const cur = !!((store.get().dev_mode || {}).enabled);
        const dm = store.get().dev_mode || {};
        postDev({ action: "set_dev", enabled: !cur, kodi_debug_osd: cur ? false : !!dm.kodi_debug_osd, adb_enabled: cur ? false : !!dm.adb_enabled });
      });
      byId("btnToggleOsd").addEventListener("click", function () {
        const cur = !!((store.get().dev_mode || {}).kodi_debug_osd);
        postDev({ action: "set_dev", enabled: true, kodi_debug_osd: !cur });
      });
      byId("btnToggleAdb").addEventListener("click", async function () {
        const cur = !!((store.get().dev_mode || {}).adb_enabled);
        const out = await postDev({ action: "set_dev", enabled: true, adb_enabled: !cur });
        if (out && out.dev_mode && out.dev_mode.adb_enabled) {
          toast.show("adb connect " + window.location.hostname + ":" + (out.adb_port || 5555), false, 5000);
        }
      });
      byId("btnRefreshProbe").addEventListener("click", function () { refreshDev(true); });
      byId("btnResetIr").addEventListener("click", function () {
        if (window.confirm(t("dev_ir_reset_confirm"))) postDev({ action: "reset_ir" });
      });
      byId("btnLiveIr").addEventListener("click", function () {
        if (liveIrTmr) {
          clearInterval(liveIrTmr);
          liveIrTmr = null;
          this.textContent = t("dev_ev_live_off");
          this.className = "btn btn-sec";
        } else {
          refreshDev(false);
          liveIrTmr = setInterval(function () { refreshDev(false); }, 2000);
          this.textContent = t("dev_ev_live_on");
          this.className = "btn";
        }
      });
      byId("logBtns").addEventListener("click", function (ev) {
        const el = ev.target && ev.target.closest ? ev.target.closest("[data-log-src]") : null;
        if (el) loadDevLog(el.getAttribute("data-log-src"));
      });

      store.subscribe(renderAll);
      renderAll(store.get());
});
