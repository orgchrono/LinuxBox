(function (root) {
  "use strict";
  const Core = root.LinuxBoxCore;

  function setQrImage(imgEl, urlEl, targetUrl, cacheRef) {
    if (!targetUrl || !Core) return;
    const nextSrc = Core.buildQrImageSrc(targetUrl);
    if (imgEl && (!cacheRef || cacheRef.lastSrc !== nextSrc)) {
      imgEl.src = nextSrc;
      if (cacheRef) cacheRef.lastSrc = nextSrc;
    }
    if (urlEl) {
      urlEl.textContent = String(targetUrl);
    }
  }

  function openDialog(dlg) {
    if (!dlg) return;
    if (dlg.showModal) dlg.showModal();
    else dlg.setAttribute("open", "open");
  }

  function closeDialog(dlg) {
    if (!dlg) return;
    if (dlg.close) dlg.close();
    else dlg.removeAttribute("open");
  }

  function mountPhoneQrModal(ctx) {
    const triggers = document.querySelectorAll("[data-open-phone-qr]");
    if (!ctx.boot.lanUrl || !triggers.length || !document.body || !Core) return;
    let dlg = ctx.byId("phoneQrDialog");
    if (!dlg) {
      const t = ctx.t;
      const initUrl = Core.buildHubTargetUrl(ctx.boot.lanUrl, window.location.pathname);
      dlg = document.createElement("dialog");
      dlg.id = "phoneQrDialog";
      dlg.className = "qr-dialog";
      dlg.setAttribute("aria-labelledby", "phoneQrTitle");
      dlg.innerHTML =
        '<div class="qr-modal-box">' +
          '<h2 id="phoneQrTitle" data-i18n="phone_qr_title">' + Core.escH(t("phone_qr_title")) + "</h2>" +
          '<p class="sub m-0" data-i18n="phone_qr_sub">' + Core.escH(t("phone_qr_sub")) + "</p>" +
          '<div class="qr-box"><img id="modalQrImg" src="' + Core.escH(Core.buildQrImageSrc(initUrl)) + '" alt="' + Core.escH(t("phone_qr_title")) + '" width="168" height="168"></div>' +
          '<code id="modalQrUrl">' + Core.escH(initUrl) + "</code>" +
          '<div class="row hidden" id="modalPinRow">' +
            '<button type="button" class="btn" id="btnModalPin" data-i18n="phone_qr_pin_btn">' + Core.escH(t("phone_qr_pin_btn")) + "</button>" +
            '<code id="modalPinVal" aria-live="polite">------</code>' +
          "</div>" +
          '<p class="sub m-0 hidden" id="modalPinHint" data-i18n="phone_qr_pin_hint">' + Core.escH(t("phone_qr_pin_hint")) + "</p>" +
          '<button type="button" class="btn btn-mut" id="btnClosePhoneQr" data-i18n="phone_qr_close">' + Core.escH(t("phone_qr_close")) + "</button>" +
        "</div>";
      document.body.appendChild(dlg);
      ctx.bindPinGenerator(ctx.byId("btnModalPin"), ctx.byId("modalPinVal"), [ctx.byId("modalPinRow"), ctx.byId("modalPinHint")]);
      ctx.byId("btnClosePhoneQr").addEventListener("click", function () { closeDialog(dlg); });
      dlg.addEventListener("click", function (ev) {
        if (ev.target === dlg) closeDialog(dlg);
      });
    }
    triggers.forEach(function (btn) {
      btn.addEventListener("click", function () {
        const targetUrl = Core.buildHubTargetUrl(ctx.boot.lanUrl, window.location.pathname);
        setQrImage(ctx.byId("modalQrImg"), ctx.byId("modalQrUrl"), targetUrl, null);
        openDialog(dlg);
      });
    });
  }

  function mountQrCard(ctx, opts) {
    if (!Core || !opts) return;
    if (opts.targetsEl && ctx.boot.lanUrl) {
      opts.targetsEl.addEventListener("click", function (ev) {
        const btn = ev.target && ev.target.closest ? ev.target.closest("[data-qr-path]") : null;
        if (!btn) return;
        const url = Core.buildHubTargetUrl(ctx.boot.lanUrl, btn.getAttribute("data-qr-path") || "/");
        setQrImage(opts.imgEl, opts.urlEl, url, null);
        opts.targetsEl.querySelectorAll("[data-qr-path]").forEach(function (el) {
          el.setAttribute("aria-pressed", el === btn ? "true" : "false");
        });
      });
    }
    ctx.bindPinGenerator(opts.pinBtnEl, opts.pinValEl, opts.revealEls);
  }

  root.LinuxBoxQr = Object.freeze({
    setQrImage: setQrImage,
    mountPhoneQrModal: mountPhoneQrModal,
    mountQrCard: mountQrCard
  });
}(window));
