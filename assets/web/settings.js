window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const api = ctx.api;
  const { store, toast, t, escH, byId } = ctx;

  async function applySettings(patch) {
    try {
      const res = await api.postJson("/api/settings", patch);
      if (!res.ok) {
        toast.show(res.data.error || t("op_failed"), true);
        return;
      }
      store.set(res.data);
      toast.show(t("ok_msg"), false);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  function renderSettings(st) {
    if (!st) return;

    const lc = st.locale || {};
    byId("bLoc").textContent = (lc.locale || "en_US.UTF-8") + " | " + (lc.keymap || "us");
    byId("selLocale").innerHTML = (lc.locales || []).map(function (o) {
      return '<option value="' + escH(o.id) + '"' + (o.id === lc.locale ? " selected" : "") + ">" + escH(o.label) + " (" + escH(o.id) + ")</option>";
    }).join("");
    byId("selKeymap").innerHTML = (lc.keymaps || []).map(function (o) {
      return '<option value="' + escH(o.id) + '"' + (o.id === lc.keymap ? " selected" : "") + ">" + escH(o.label) + "</option>";
    }).join("");
    byId("selTz").innerHTML = (lc.timezones || []).map(function (tz) {
      return '<option value="' + escH(tz) + '"' + (tz === lc.timezone ? " selected" : "") + ">" + escH(tz) + "</option>";
    }).join("");

    const dp = st.display || {};
    const br = dp.brightness != null ? dp.brightness : 50;
    const ct = dp.contrast != null ? dp.contrast : 50;
    const dm = dp.dim_pct != null ? dp.dim_pct : 0;
    const nm = dp.night_mode || "off";
    byId("bDisp").textContent = br + "% / " + ct + "% | " + nm + (dm > 0 ? " (-" + dm + "%)" : "");
    byId("rngBright").value = br;
    byId("lblBright").textContent = br + "%";
    byId("rngContrast").value = ct;
    byId("lblContrast").textContent = ct + "%";
    byId("rngDim").value = dm;
    byId("lblDim").textContent = dm + "%";
    byId("nmOff").className = "opt" + (nm === "off" ? " active" : "");
    byId("nmWarm").className = "opt" + (nm === "warm" ? " active" : "");
    byId("nmNight").className = "opt" + (nm === "night" ? " active" : "");

    const ms = st.mouse || {};
    if (byId("selMouseSens")) byId("selMouseSens").value = ms.sensitivity || "normal";
    if (byId("chkOkRight")) byId("chkOkRight").checked = ms.ok_hold_right_click !== false;
  }

  document.body.addEventListener("click", function (ev) {
    const el = ev.target && ev.target.closest ? ev.target.closest("[data-set-patch]") : null;
    if (!el) return;
    try { applySettings(JSON.parse(el.getAttribute("data-set-patch"))); } catch { /* ignore invalid JSON */ }
  });
  byId("btnSaveLoc").addEventListener("click", function () {
    applySettings({
      locale: {
        locale: byId("selLocale").value,
        keymap: byId("selKeymap").value,
        timezone: byId("selTz").value
      }
    });
  });
  byId("rngBright").addEventListener("input", function () { byId("lblBright").textContent = this.value + "%"; });
  byId("rngBright").addEventListener("change", function () { applySettings({ display: { brightness: Number(this.value) } }); });
  byId("rngContrast").addEventListener("input", function () { byId("lblContrast").textContent = this.value + "%"; });
  byId("rngContrast").addEventListener("change", function () { applySettings({ display: { contrast: Number(this.value) } }); });
  byId("rngDim").addEventListener("input", function () { byId("lblDim").textContent = this.value + "%"; });
  byId("rngDim").addEventListener("change", function () { applySettings({ display: { dim_pct: Number(this.value) } }); });

  const btnSaveMouse = byId("btnSaveMouse");
  if (btnSaveMouse) {
    btnSaveMouse.addEventListener("click", function () {
      applySettings({
        mouse: {
          sensitivity: byId("selMouseSens").value,
          ok_hold_right_click: !!byId("chkOkRight").checked
        }
      });
    });
  }

  function renderSecStatus(sec) {
    const s = sec || {};
    const el = byId("secSummary");
    if (el) {
      el.textContent = ctx.core.formatSecSummary(s, true);
    }
    const fldCur = byId("fldCurPw");
    if (fldCur) {
      fldCur.className = s.user_has_password ? "field" : "field hidden";
    }
  }

  api.getJson("/api/auth/status")
    .then(function (d) { if (d && d.security) renderSecStatus(d.security); })
    .catch(function () {});

  const frmPw = byId("frmRotatePw");
  if (frmPw) {
    frmPw.addEventListener("submit", async function (ev) {
      ev.preventDefault();
      const cur = byId("txtCurPw").value || "";
      const pw1 = byId("txtNewPw").value || "";
      const pw2 = byId("txtConfPw").value || "";
      if (pw1 !== pw2) {
        toast.show(t("set_sec_pw_mismatch"), true);
        return;
      }
      try {
        const res = await api.postJson("/api/auth/password", {
          current_password: cur,
          new_password: pw1,
          confirm_password: pw2
        });
        if (!res.ok) {
          toast.show((res.data && res.data.error) || t("op_failed"), true);
          return;
        }
        byId("txtCurPw").value = "";
        byId("txtNewPw").value = "";
        byId("txtConfPw").value = "";
        if (res.data && res.data.security) renderSecStatus(res.data.security);
        toast.show(t("set_sec_pw_updated"), false);
      } catch (err) {
        toast.show(String(err), true);
      }
    });
  }

  const btnLogout = byId("btnLogout");
  if (btnLogout) {
    btnLogout.addEventListener("click", async function () {
      try { await api.postJson("/api/auth/logout", {}); } catch { /* ignore */ }
      window.location.href = "/login";
    });
  }

  store.subscribe(renderSettings);
  renderSettings(store.get());
});
