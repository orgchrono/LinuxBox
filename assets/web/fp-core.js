(function (root) {
  "use strict";

  function escH(s) {
    return String(s == null ? "" : s)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function clamp(val, min, max) {
    const num = Number(val);
    if (!Number.isFinite(num)) return min;
    return Math.max(min, Math.min(max, num));
  }

  function calcPct(used, total) {
    const den = Math.max(1, Number(total || 1));
    return clamp(Math.round((Number(used || 0) * 100) / den), 0, 100);
  }

  function isLoopbackHostName(host) {
    const h = String(host || "");
    return h === "127.0.0.1" || h === "localhost" || h === "[::1]";
  }

  function sanitizeNextPath(searchStr) {
    const raw = new URLSearchParams(String(searchStr || "")).get("next") || "";
    return raw.startsWith("/") && !raw.startsWith("//") && raw.indexOf("\\") === -1 ? raw : "/";
  }

  function formatTemplate(tpl, vars) {
    let txt = String(tpl == null ? "" : tpl);
    if (vars) {
      Object.keys(vars).forEach(function (k) {
        txt = txt.replace(new RegExp("\\{" + k + "\\}", "g"), String(vars[k]));
      });
    }
    return txt;
  }

  function buildHubTargetUrl(baseUrl, path) {
    const cleanBase = String(baseUrl || "").replace(/\/+$/, "");
    const p = path && String(path).startsWith("/") ? String(path) : "/";
    return p === "/" ? (cleanBase + "/") : (cleanBase + p);
  }

  function buildQrImageSrc(dataText) {
    return "/api/qr.png?data=" + encodeURIComponent(String(dataText || ""));
  }

  function reverseCopy(list) {
    const src = Array.isArray(list) ? list : [];
    const out = [];
    for (let i = src.length - 1; i >= 0; i -= 1) {
      out.push(src[i]);
    }
    return out;
  }

  function formatSecSummary(sec, includeKeys) {
    const s = sec || {};
    const parts = [
      s.user || "box",
      "root: " + (s.root_locked ? "locked" : "unlocked"),
      "SSH: " + (s.ssh_password_auth ? "password+key" : "pubkey-only"),
      "sudo: " + (s.sudo_mode || "standard")
    ];
    if (includeKeys) {
      parts.push("keys: " + String(s.authorized_keys_count || 0));
    }
    return parts.join(" | ");
  }

  function createStore(initialState) {
    let state = initialState;
    const listeners = [];
    return Object.freeze({
      get: function () { return state; },
      set: function (nextState) {
        state = nextState;
        listeners.forEach(function (fn) { fn(state); });
      },
      subscribe: function (fn) { listeners.push(fn); }
    });
  }

  function createTranslator(dict) {
    const map = dict || {};
    function t(key, vars) {
      const txt = Object.prototype.hasOwnProperty.call(map, key) ? String(map[key]) : String(key);
      return formatTemplate(txt, vars);
    }
    return Object.freeze({ t: t, map: map });
  }

  root.LinuxBoxCore = Object.freeze({
    escH: escH,
    clamp: clamp,
    calcPct: calcPct,
    isLoopbackHostName: isLoopbackHostName,
    sanitizeNextPath: sanitizeNextPath,
    formatTemplate: formatTemplate,
    buildHubTargetUrl: buildHubTargetUrl,
    buildQrImageSrc: buildQrImageSrc,
    reverseCopy: reverseCopy,
    formatSecSummary: formatSecSummary,
    createStore: createStore,
    createTranslator: createTranslator
  });
}(window));
