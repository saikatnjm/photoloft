/* Shows the right download and one-line installer for this computer, and adds Copy buttons to commands.
   Without JavaScript every download stays visible. */
(function () {
  var ua = navigator.userAgent || "";
  var all = ((navigator.userAgentData && navigator.userAgentData.platform) || "") + " " + ua;
  var os = "";
  // Phones, tablets (iPads pose as Macs), ChromeOS and ARM Linux have no build: they see all three.
  if (/android|iphone|ipad|ipod|mobile|cros|chrome ?os/i.test(all) || (/mac/i.test(all) && navigator.maxTouchPoints > 1)) os = "";
  else if (/windows|win32|win64/i.test(all)) os = "win";
  else if (/mac/i.test(all)) os = "mac";
  else if (/linux/i.test(all) && !/aarch64|armv|arm64/i.test(ua)) os = "linux";

  if (os) {
    document.querySelectorAll(".dl").forEach(function (d) {
      var m = d.querySelector('[data-os="' + os + '"]');
      if (m) { m.classList.add("me"); d.classList.add("one"); }
    });
    var alt = document.getElementById("alt");
    if (alt) {
      alt.hidden = false;
      alt.querySelector('[data-os="' + os + '"]').hidden = true;
    }
    var line = document.getElementById("oneliner");
    if (line) {
      line.querySelector("span").textContent = os === "win" ? "Or paste in PowerShell:" : "Or paste in a terminal:";
      line.querySelector("code").textContent = os === "win"
        ? "irm https://photoloft.pages.dev/install.ps1 | iex"
        : "curl -fsSL https://photoloft.pages.dev/install.sh | sh";
      line.hidden = false;
    }
  }

  if (!navigator.clipboard) return;
  document.querySelectorAll("pre.cmd").forEach(function (pre) {
    var box = document.createElement("div"), b = document.createElement("button");
    box.className = "cmdw";
    b.type = "button";
    b.className = "cpy";
    b.textContent = "Copy";
    b.setAttribute("aria-live", "polite");
    pre.parentNode.insertBefore(box, pre);
    box.append(pre, b);
    b.addEventListener("click", function () {
      function say(t) { b.textContent = t; setTimeout(function () { b.textContent = "Copy"; }, 1600); }
      navigator.clipboard.writeText(pre.textContent).then(function () { say("Copied"); }, function () { say("Failed"); });
    });
  });
})();
