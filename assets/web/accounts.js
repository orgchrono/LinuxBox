window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const api = ctx.api;
  const store = ctx.store;
  const toast = ctx.toast;
  const { t, escH, byId } = ctx;
  const qrCache = { lastSrc: "" };

  async function postAccounts(payload, toastOk) {
    try {
      const res = await api.postJson("/api/accounts", payload);
      if (!res.ok) {
        toast.show(res.data.error || t("op_failed"), true);
        return;
      }
      store.set(res.data);
      if (toastOk) toast.show(toastOk, false);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  async function refreshAccounts() {
    try {
      store.set(await api.getJson("/api/accounts"));
    } catch {
      /* ignore background poll error */
    }
  }

  function renderServiceCards(containerId, items) {
    const grid = byId(containerId);
    grid.innerHTML = "";
    const statusMap = {
      connected: ["pill-on", t("acc_status_on")],
      partial: ["pill-warn", t("acc_status_partial")],
      ready_for_oauth: ["pill-warn", t("acc_status_partial")],
      api_missing: ["pill-off", t("acc_status_no_api")],
      free: ["pill-free", t("acc_status_free")],
      not_installed: ["pill-na", t("acc_status_na")]
    };
    items.forEach(function (s) {
      const stPair = statusMap[s.status] || ["pill-off", t("acc_status_off")];
      const card = document.createElement("div");
      card.className = "svc-card";
      const meta = s.account_label ? escH(s.account_label) : (s.detail ? escH(s.detail) : escH(s.addon_id));
      card.innerHTML =
        '<div class="svc-top"><strong>' + escH(s.name) + '</strong><span class="pill ' + stPair[0] + '">' + escH(stPair[1]) + "</span></div>" +
        '<div class="sub svc-meta">' + meta + "</div>";
      const actions = document.createElement("div");
      actions.className = "row";
      if (s.installed && s.auth_kind !== "free") {
        const bConn = document.createElement("button");
        bConn.type = "button";
        bConn.className = "btn btn-sec";
        bConn.textContent = t("acc_connect_tv");
        bConn.addEventListener("click", function () {
          postAccounts({ action: "connect_service", service_id: s.id }, s.name);
        });
        actions.appendChild(bConn);
      }
      if (s.installed) {
        const bOpen = document.createElement("button");
        bOpen.type = "button";
        bOpen.className = "btn btn-mut";
        bOpen.textContent = t("acc_open_btn");
        bOpen.addEventListener("click", function () {
          postAccounts({ action: "open_service", service_id: s.id }, s.name);
        });
        actions.appendChild(bOpen);
      }
      card.appendChild(actions);
      grid.appendChild(card);
    });
  }

  function renderAccounts(st) {
    const qr = st.active_qr || null;
    const banner = byId("qrBanner");
    if (qr && qr.active && qr.qr_url) {
      banner.className = "qr-banner active";
      byId("qrHeading").textContent = qr.heading || "";
      byId("qrCode").textContent = qr.code || "Link";
      byId("qrHint").textContent = qr.hint || "";
      const linkEl = byId("qrOpenLink");
      linkEl.href = qr.qr_url;
      linkEl.target = "_blank";
      linkEl.rel = "noopener noreferrer";
      if (window.LinuxBoxQr) {
        window.LinuxBoxQr.setQrImage(byId("qrImg"), byId("qrUrl"), qr.qr_url, qrCache);
      }
    } else {
      banner.className = "qr-banner";
      qrCache.lastSrc = "";
    }

    const services = st.services || [];
    const connCount = services.filter(function (s) { return s.connected; }).length;
    const yt = st.youtube_state || {};
    const ytSlots = yt.slots || {};

    byId("bKodi").textContent = st.kodi_alive ? (t("acc_kodi_active") + " (:8085)") : t("acc_kodi_inactive");
    byId("bConn").textContent = t("acc_conn_prefix") + " " + connCount;

    const ytBadges = [
      ["API v3", !!yt.api_v3_ready],
      ["YouTube TV", !!ytSlots.tv],
      ["OAuth User", !!ytSlots.user],
      ["YouTube VR", !!ytSlots.vr]
    ];
    byId("ytSlotBadges").innerHTML = ytBadges.map(function (b) {
      return '<span class="pill ' + (b[1] ? "pill-on" : "pill-off") + '">' + b[0] + ": " + (b[1] ? "OK" : "--") + "</span>";
    }).join("");
    byId("ytSummary").textContent = yt.summary || "API v3";

    renderServiceCards("svcGrid", services.filter(function (s) { return s.category === "streaming"; }));
    renderServiceCards("freeGrid", services.filter(function (s) { return s.category === "free"; }));
  }

  byId("btnCopyQr").addEventListener("click", function () {
    const qr = store.get().active_qr || {};
    if (qr.code && navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(qr.code);
    }
    if (qr.code) toast.show(qr.code, false);
  });
  byId("btnYtFreePlay").addEventListener("click", function () {
    postAccounts({ action: "play_youtube_free", query_or_url: byId("ytFreeQuery").value.trim() }, t("ok_msg"));
  });
  byId("btnYtFreeOpen").addEventListener("click", function () {
    postAccounts({ action: "open_service", service_id: "ytfree" }, "YouTube Free");
  });
  byId("btnYtNativeLogin").addEventListener("click", function () {
    postAccounts({ action: "connect_service", service_id: "youtube" }, "YouTube");
  });
  byId("btnYtOfficialOpen").addEventListener("click", function () {
    postAccounts({ action: "open_service", service_id: "youtube" }, "YouTube");
  });
  byId("btnRefreshAcc").addEventListener("click", refreshAccounts);
  byId("btnKbdEnter").addEventListener("click", function () {
    const val = byId("txtKodiCustom").value;
    postAccounts({ action: "send_kodi_text", text: val, done: true }, t("ok_msg"));
    byId("txtKodiCustom").value = "";
  });
  byId("btnKbdType").addEventListener("click", function () {
    const val = byId("txtKodiCustom").value;
    postAccounts({ action: "send_kodi_text", text: val, done: false }, t("ok_msg"));
    byId("txtKodiCustom").value = "";
  });

  store.subscribe(renderAccounts);
  renderAccounts(store.get());
  setInterval(refreshAccounts, 3000);
});
