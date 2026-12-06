window.addEventListener("DOMContentLoaded", function () {
  "use strict";
  const boot = window.LB_BOOT || {};
  const loc = boot.lang || "en-US";
  const clk = document.getElementById("clk");
  const dt = document.getElementById("dt");
  function tick() {
    const now = new Date();
    if (clk) clk.textContent = now.toLocaleTimeString(loc);
    if (dt) {
      dt.textContent = now.toLocaleDateString(loc, {
        weekday: "long",
        day: "2-digit",
        month: "long",
        year: "numeric"
      });
    }
  }
  setInterval(tick, 1000);
  tick();
});
