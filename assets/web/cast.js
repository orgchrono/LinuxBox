window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const { api, core, store, toast, t, byId } = ctx;
  const qrCache = { lastSrc: "" };

  async function sendInput(payload) {
    try {
      const res = await api.postJson("/api/input", payload);
      if (!res.ok) toast.show((res.data && res.data.error) || t("op_failed"), true);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  async function postCast(payload, okToast) {
    try {
      const res = await api.postJson("/api/cast", payload);
      if (!res.ok) {
        toast.show((res.data && res.data.error) || t("op_failed"), true);
        return;
      }
      store.set(res.data);
      if (res.data.message) toast.show(res.data.message, false, 4000);
      else if (okToast) toast.show(okToast, false);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  function renderCast(st) {
    const ports = st.ports || {};
    byId("bCastMode").textContent = "mode: " + (st.session_mode || "linuxtv") + (st.x11_active ? " (X11)" : "");
    byId("bCastUinput").textContent = "/dev/uinput: " + (st.uinput_available ? "OK" : "MISSING");
    byId("bCastAdb").textContent = "ADB: " + (st.adb_lan_enabled ? "0.0.0.0:" : "127.0.0.1:") + String(ports.adb_tcp || "--");

    const setPill = function (id, on, avail) {
      const el = byId(id);
      if (!el) return;
      el.className = "pill " + (on ? "pill-on" : (avail ? "pill-na" : "pill-off"));
      el.textContent = on ? "ACTIVE" : (avail ? "READY" : "N/A");
    };
    setPill("pAirplay", !!st.airplay_running, !!st.has_uxplay);
    setPill("pVnc", !!st.vnc_running, !!st.has_x11vnc);
    setPill("pScrcpy", !!st.scrcpy_running, !!st.has_scrcpy && !!st.has_adb);

    byId("btnAirplayStart").disabled = !st.has_uxplay;
    byId("btnVncStart").disabled = !st.has_x11vnc;
    byId("btnScrcpyStart").disabled = !st.has_scrcpy || !st.has_adb;

    byId("vncInfo").textContent = st.vnc_running
      ? ((st.vnc_uri || "") + " | PIN: " + (st.vnc_pin || "------"))
      : (st.vnc_uri || "vnc://--");

    if (st.pair_uri && window.LinuxBoxQr) {
      window.LinuxBoxQr.setQrImage(byId("pairQrImg"), byId("pairUriTxt"), st.pair_uri, qrCache);
    }
    byId("pairPortsTxt").textContent =
      "UDP :" + String(ports.input_udp || "--") +
      " | ADB :" + String(ports.adb_tcp || "--") +
      " | VNC :" + String(ports.vnc || "--") +
      " | Kodi :" + String(ports.kodi_rpc || "--");

    const devs = Array.isArray(st.adb_devices) ? st.adb_devices : [];
    const targetInput = byId("txtAdbTarget");
    if (devs.length > 0 && targetInput && !targetInput.value) {
      targetInput.value = devs[0].serial || "";
    }
  }

  let accX = 0;
  let accY = 0;
  let lastPt = null;
  let padTimer = null;

  function flushMove() {
    padTimer = null;
    const dx = Math.trunc(core.clamp(accX, -127, 127));
    const dy = Math.trunc(core.clamp(accY, -127, 127));
    accX = 0;
    accY = 0;
    if (dx !== 0 || dy !== 0) sendInput({ kind: "move", dx: dx, dy: dy });
  }

  const pad = byId("touchPad");
  pad.addEventListener("pointerdown", function (ev) {
    lastPt = { x: ev.clientX, y: ev.clientY, t: Date.now(), moved: false };
    if (pad.setPointerCapture) pad.setPointerCapture(ev.pointerId);
  });
  pad.addEventListener("pointermove", function (ev) {
    if (!lastPt) return;
    const dx = (ev.clientX - lastPt.x) * 1.8;
    const dy = (ev.clientY - lastPt.y) * 1.8;
    if (Math.abs(dx) + Math.abs(dy) > 1.5) lastPt.moved = true;
    lastPt.x = ev.clientX;
    lastPt.y = ev.clientY;
    accX += dx;
    accY += dy;
    if (!padTimer) padTimer = setTimeout(flushMove, 22);
  });
  pad.addEventListener("pointerup", function () {
    if (lastPt && !lastPt.moved && (Date.now() - lastPt.t) < 260) {
      sendInput({ kind: "click", button: "left", action: "tap" });
    }
    lastPt = null;
    if (accX || accY) flushMove();
  });
  const heldArrows = new Set();
  let keySpeed = 140;
  let keyRemX = 0;
  let keyRemY = 0;
  let keyTimer = null;

  function stepHeldArrows() {
    let ax = 0;
    let ay = 0;
    if (heldArrows.has("ArrowLeft")) ax -= 1;
    if (heldArrows.has("ArrowRight")) ax += 1;
    if (heldArrows.has("ArrowUp")) ay -= 1;
    if (heldArrows.has("ArrowDown")) ay += 1;
    if (ax === 0 && ay === 0) {
      clearInterval(keyTimer);
      keyTimer = null;
      keySpeed = 140;
      keyRemX = 0;
      keyRemY = 0;
      return;
    }
    const len = (ax !== 0 && ay !== 0) ? Math.SQRT2 : 1;
    keySpeed = Math.min(920, keySpeed + 28);
    keyRemX += (ax / len) * keySpeed * 0.02;
    keyRemY += (ay / len) * keySpeed * 0.02;
    const dx = Math.trunc(keyRemX);
    const dy = Math.trunc(keyRemY);
    keyRemX -= dx;
    keyRemY -= dy;
    if (dx !== 0 || dy !== 0) sendInput({ kind: "move", dx: dx, dy: dy });
  }

  pad.addEventListener("keydown", function (ev) {
    if (ev.key === "ArrowUp" || ev.key === "ArrowDown" || ev.key === "ArrowLeft" || ev.key === "ArrowRight") {
      ev.preventDefault();
      if (!heldArrows.has(ev.key)) {
        heldArrows.add(ev.key);
        if (!keyTimer) {
          keySpeed = 140;
          keyTimer = setInterval(stepHeldArrows, 20);
        }
        stepHeldArrows();
      }
    } else if (ev.key === "Enter" || ev.key === " ") {
      ev.preventDefault();
      sendInput({ kind: "click", button: "left", action: "tap" });
    }
  });
  pad.addEventListener("keyup", function (ev) { heldArrows.delete(ev.key); });
  pad.addEventListener("blur", function () { heldArrows.clear(); });

  byId("btnPadLeft").addEventListener("click", function () { sendInput({ kind: "click", button: "left", action: "tap" }); });
  byId("btnPadRight").addEventListener("click", function () { sendInput({ kind: "click", button: "right", action: "tap" }); });
  byId("btnWheelUp").addEventListener("click", function () { sendInput({ kind: "wheel", delta: 2 }); });
  byId("btnWheelDown").addEventListener("click", function () { sendInput({ kind: "wheel", delta: -2 }); });
  byId("btnCastEnter").addEventListener("click", function () { sendInput({ kind: "key", key: "enter", action: "tap" }); });
  document.querySelectorAll("[data-cast-key]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      sendInput({ kind: "key", key: btn.getAttribute("data-cast-key"), action: "tap" });
    });
  });

  byId("frmCastText").addEventListener("submit", function (ev) {
    ev.preventDefault();
    const inp = byId("txtCastInput");
    const val = inp.value || "";
    if (val) {
      sendInput({ kind: "text", text: val });
      inp.value = "";
    }
  });

  byId("gamepadBox").querySelectorAll("[data-gp]").forEach(function (btn) {
    const gname = btn.getAttribute("data-gp");
    const setBtn = function (pressed) {
      btn.classList.toggle("active", pressed);
      sendInput({ kind: "gamepad", button: gname, pressed: pressed });
    };
    btn.addEventListener("pointerdown", function (ev) { ev.preventDefault(); setBtn(true); });
    btn.addEventListener("pointerup", function () { setBtn(false); });
    btn.addEventListener("pointercancel", function () { setBtn(false); });
    btn.addEventListener("keydown", function (ev) {
      if ((ev.key === "Enter" || ev.key === " ") && !ev.repeat) { ev.preventDefault(); setBtn(true); }
    });
    btn.addEventListener("keyup", function (ev) {
      if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); setBtn(false); }
    });
  });

  document.querySelectorAll("[data-cast-op]").forEach(function (btn) {
    btn.addEventListener("click", function () { postCast({ action: btn.getAttribute("data-cast-op") }, t("ok_msg")); });
  });
  byId("btnRotateToken").addEventListener("click", function () { postCast({ action: "rotate_input_token" }, t("ok_msg")); });
  byId("frmAdbPair").addEventListener("submit", function (ev) {
    ev.preventDefault();
    postCast({ action: "adb_pair", addr: byId("txtPairAddr").value.trim(), code: byId("txtPairCode").value.trim() });
  });
  byId("btnAdbConnect").addEventListener("click", function () {
    postCast({ action: "adb_connect", addr: byId("txtAdbTarget").value.trim() });
  });
  byId("frmScrcpy").addEventListener("submit", function (ev) {
    ev.preventDefault();
    postCast({ action: "scrcpy_start", serial: byId("txtAdbTarget").value.trim() }, t("ok_msg"));
  });

  store.subscribe(renderCast);
  renderCast(store.get());
});
