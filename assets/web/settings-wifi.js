window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const { api, toast, t, escH, byId } = ctx;
  let latestWifi = null;

  function renderWifiState(w) {
    latestWifi = w || {};
    const badge = byId("bWifi");
    const box = byId("wifiStatusBox");
    const sel = byId("selWifiSsid");
    const btnConn = byId("btnWifiConn");
    const btnDisc = byId("btnWifiDisc");
    const btnForget = byId("btnWifiForget");
    if (!badge || !box || !sel) return;

    const ethTxt = latestWifi.ethernet_connected
      ? (latestWifi.ethernet_device || "eth0") + ": " + (latestWifi.ethernet_ip || "OK")
      : "eth: off";
    if (!latestWifi.wifi_hw_present) {
      badge.textContent = "Wi-Fi: N/A | " + ethTxt;
      const hint = latestWifi.hint_code === "ssv6051_kernel_unsupported" ? t("set_wifi_ssv_hint") : t("set_wifi_no_adapter");
      box.textContent = ethTxt + " — " + hint;
      sel.innerHTML = '<option value="">--</option>';
      if (btnConn) btnConn.disabled = true;
      if (btnDisc) btnDisc.disabled = true;
      if (btnForget) btnForget.disabled = true;
      return;
    }

    const active = latestWifi.active_ssid || "";
    badge.textContent = active ? ("Wi-Fi: " + active + " (" + (latestWifi.wifi_ip || "") + ")") : ("Wi-Fi: " + (latestWifi.wifi_device || "ready"));
    box.textContent = ethTxt + (active ? (" | Wi-Fi: " + active + " (" + (latestWifi.wifi_ip || "--") + ")") : "");
    const nets = Array.isArray(latestWifi.networks) ? latestWifi.networks : [];
    sel.innerHTML = nets.length
      ? nets.map(function (n) {
          const tag = (n.in_use ? "* " : "") + n.ssid + " (" + String(n.signal || 0) + "% " + (n.open ? "Open" : (n.security || "WPA")) + ")";
          return '<option value="' + escH(n.ssid) + '" data-open="' + (n.open ? "1" : "0") + '"' + (n.in_use ? " selected" : "") + ">" + escH(tag) + "</option>";
        }).join("")
      : '<option value="">' + escH(t("set_wifi_none")) + "</option>";
    if (btnConn) btnConn.disabled = nets.length === 0;
    if (btnDisc) btnDisc.disabled = !active;
    if (btnForget) btnForget.disabled = !active && nets.length === 0;
  }

  async function refreshWifi(rescan) {
    try {
      const data = await api.getJson(rescan ? "/api/wifi?rescan=1" : "/api/wifi");
      renderWifiState(data);
      if (rescan) toast.show(t("ok_msg"), false);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  async function postWifi(payload) {
    try {
      const res = await api.postJson("/api/wifi", payload);
      if (!res.ok) {
        toast.show((res.data && res.data.error) || t("op_failed"), true);
        return;
      }
      renderWifiState(res.data);
      const pwEl = byId("txtWifiPass");
      if (pwEl) pwEl.value = "";
      toast.show(t("ok_msg"), false);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  if (byId("btnWifiScan")) {
    byId("btnWifiScan").addEventListener("click", function () { refreshWifi(true); });
  }
  if (byId("btnWifiDisc")) {
    byId("btnWifiDisc").addEventListener("click", function () { postWifi({ action: "disconnect" }); });
  }
  if (byId("btnWifiForget")) {
    byId("btnWifiForget").addEventListener("click", function () {
      const ssid = (byId("selWifiSsid") && byId("selWifiSsid").value) || (latestWifi && latestWifi.active_ssid) || "";
      if (ssid) postWifi({ action: "forget", ssid: ssid });
    });
  }
  const frmWifi = byId("frmWifiConnect");
  if (frmWifi) {
    frmWifi.addEventListener("submit", function (ev) {
      ev.preventDefault();
      const sel = byId("selWifiSsid");
      const ssid = sel ? sel.value : "";
      if (!ssid) return;
      const opt = sel.options[sel.selectedIndex];
      const pw = (byId("txtWifiPass") && byId("txtWifiPass").value) || "";
      const isOpen = (opt && opt.getAttribute("data-open") === "1") && !pw;
      postWifi({ action: "connect", ssid: ssid, password: pw, open: isOpen });
    });
  }
  refreshWifi(false);
});
