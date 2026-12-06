(function (root) {
  "use strict";
  const Core = root.LinuxBoxCore;

  function byId(id) { return document.getElementById(id); }

  function createToast(elId) {
    let timer = null;
    return {
      show: function (msg, isErr, ms) {
        const targetId = elId || "toast";
        let el = byId(targetId);
        if (!el && document.body) {
          el = document.createElement("div");
          el.id = targetId;
          el.className = "toast";
          document.body.appendChild(el);
        }
        if (!el) return;
        el.textContent = String(msg || "");
        el.className = "toast show" + (isErr ? " err" : "");
        clearTimeout(timer);
        timer = setTimeout(function () { el.className = "toast"; }, ms || 2600);
      }
    };
  }

  function renderHubNav(scope) {
    const links = [
      ["/", "back_hub", "btn-mut", "Back to Hub"],
      ["/cast", "nav_cast", "btn-sec", "Remote & Cast"],
      ["/accounts", "nav_accounts", "btn-sec", "Streaming Accounts"],
      ["/settings", "nav_settings", "btn-sec", "Settings"],
      ["/leds", "nav_leds", "btn-sec", "Configure LEDs"],
      ["/dev", "nav_dev", "btn-sec", "Dev Mode"],
      ["/clock", "nav_clock", "btn-sec", "Nixie Clock"]
    ];
    (scope || document).querySelectorAll("[data-hub-nav]").forEach(function (el) {
      const current = el.getAttribute("data-hub-nav") || "";
      const skip = (el.getAttribute("data-hub-nav-skip") || "").split(",").filter(Boolean);
      const navLinks = links
        .filter(function (item) { return item[0] !== current && skip.indexOf(item[0]) === -1; })
        .map(function (item) {
          return '<a class="btn ' + item[2] + '" href="' + item[0] + '" data-i18n="' + item[1] + '">' + Core.escH(item[3]) + "</a>";
        })
        .join("");
      el.innerHTML = navLinks + '<button class="btn btn-sec" type="button" data-open-phone-qr="1" data-i18n="nav_phone_qr">Phone QR</button>';
    });
  }

  function createApiClient(csrfToken) {
    return {
      getJson: async function (url) {
        const r = await fetch(url, { cache: "no-store" });
        const data = await r.json();
        if (r.status === 401 && data && data.login_url && window.location.pathname !== "/login") {
          window.location.href = data.login_url;
        }
        return data;
      },
      getText: async function (url) {
        const r = await fetch(url, { cache: "no-store" });
        return await r.text();
      },
      postJson: async function (url, payload) {
        const r = await fetch(url, {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-CSRF-Token": csrfToken },
          body: JSON.stringify(payload)
        });
        const data = await r.json();
        return { ok: r.ok && data.ok !== false, status: r.status, data: data };
      }
    };
  }

  function applyDomI18n(map, container) {
    const scope = container || document;
    const tKey = document.documentElement.getAttribute("data-title-key");
    if (tKey && Object.prototype.hasOwnProperty.call(map, tKey)) {
      document.title = map[tKey];
    }
    scope.querySelectorAll("[data-i18n]").forEach(function (el) {
      const key = el.getAttribute("data-i18n");
      if (key && Object.prototype.hasOwnProperty.call(map, key)) {
        el.textContent = map[key];
      }
    });
    scope.querySelectorAll("[data-i18n-ph]").forEach(function (el) {
      const key = el.getAttribute("data-i18n-ph");
      if (key && Object.prototype.hasOwnProperty.call(map, key)) {
        el.setAttribute("placeholder", map[key]);
      }
    });
  }

  function bindDynamicPorts(scope) {
    (scope || document).querySelectorAll("a[data-port]").forEach(function (el) {
      const port = el.getAttribute("data-port");
      const path = el.getAttribute("data-path") || "/";
      el.href = window.location.protocol + "//" + window.location.hostname + ":" + port + path;
      el.target = "_blank";
    });
  }

  function initPage(opts) {
    const boot = root.LB_BOOT || {};
    const i18n = Core.createTranslator(boot.i18n || {});
    const store = Core.createStore(boot.state || {});
    const api = createApiClient(boot.csrf || "");
    const toast = createToast("toast");
    renderHubNav(document);
    applyDomI18n(i18n.map, document);
    bindDynamicPorts(document);

    const requestPin = async function () {
      try {
        const res = await api.postJson("/api/auth/request-pin", {});
        if (!res.ok) {
          toast.show((res.data && res.data.error) || i18n.t("op_failed"), true);
          return null;
        }
        toast.show(i18n.t("auth_pin_sent"), false);
        return res.data;
      } catch (err) {
        toast.show(String(err), true);
        return null;
      }
    };

    const bindPinGenerator = function (btnEl, valEl, revealEls) {
      if (!btnEl || !Core.isLoopbackHostName(window.location.hostname)) return;
      (revealEls || []).forEach(function (el) {
        if (el) el.classList.remove("hidden");
      });
      btnEl.addEventListener("click", async function () {
        const data = await requestPin();
        if (data && data.pin && valEl) {
          valEl.textContent = String(data.pin);
        }
      });
    };

    const ctx = {
      boot: boot,
      core: Core,
      i18n: i18n,
      t: i18n.t,
      escH: Core.escH,
      byId: byId,
      store: store,
      api: api,
      toast: toast,
      requestPin: requestPin,
      bindPinGenerator: bindPinGenerator
    };
    if (root.LinuxBoxQr) {
      root.LinuxBoxQr.mountPhoneQrModal(ctx);
    }
    if (opts && opts.onReady) {
      opts.onReady(ctx);
    }
    return ctx;
  }

  function onReady(handler) {
    window.addEventListener("DOMContentLoaded", function () {
      initPage({ onReady: handler });
    });
  }

  root.LinuxBox = Object.freeze({
    initPage: initPage,
    onReady: onReady
  });
}(window));
