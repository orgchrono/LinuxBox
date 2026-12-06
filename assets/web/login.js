window.LinuxBox.onReady(function (ctx) {
  "use strict";
  const { api, core, toast, t } = ctx;
  const sec = ctx.boot.state || {};

  const sum = document.getElementById("authSecSummary");
  if (sum) {
    sum.textContent = core.formatSecSummary(sec, false);
  }

  document.getElementById("btnReqPin").addEventListener("click", async function () {
    const data = await ctx.requestPin();
    if (data) {
      const pinInput = document.getElementById("txtPin");
      if (pinInput) pinInput.focus();
    }
  });

  async function submitLogin(payload) {
    try {
      const res = await api.postJson("/api/auth/login", payload);
      if (!res.ok) {
        toast.show((res.data && res.data.error) || t("op_failed"), true);
        return;
      }
      window.location.href = core.sanitizeNextPath(window.location.search);
    } catch (err) {
      toast.show(String(err), true);
    }
  }

  document.getElementById("frmPin").addEventListener("submit", function (ev) {
    ev.preventDefault();
    const pin = (document.getElementById("txtPin").value || "").trim();
    if (pin) submitLogin({ pin: pin });
  });

  document.getElementById("frmPw").addEventListener("submit", function (ev) {
    ev.preventDefault();
    const password = document.getElementById("txtLoginPw").value || "";
    if (password) submitLogin({ password: password });
  });
});
