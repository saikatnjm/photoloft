/* Photoloft live demo: mirrors the real app's library + viewer. Photos load from demo/demo.json; edits are CSS only. */
(function () {
  "use strict";
  var root = document.getElementById("pl-root");
  if (!root) return;
  var $ = function (id) { return document.getElementById(id); };
  var MON = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  var DATES = { "Family": "2025-12-25", "Kitchen and cafe": "2025-11-22", "Countryside weekend": "2025-10-04",
    "Santorini 2025": "2025-08-14", "Garden": "2025-05-18", "Pets": "2025-03-09", "City walks": "2024-12-28" };
  var calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  function fmt(iso) { var d = iso.split("-"); return +d[2] + " " + MON[d[1] - 1] + " " + d[0]; }
  function el(t, c, x) { var e = document.createElement(t); if (c) e.className = c; if (x != null) e.textContent = x; return e; }
  function plural(n, w) { return n + " " + w + (n === 1 ? "" : "s"); }
  function newEdit() { return { deg: 0, lucky: 0, fill: 0, fx: "", crop: 0 }; }
  function filt(e) {
    var f = [];
    if (e.lucky) f.push("contrast(1.15) saturate(1.2) brightness(1.04)");
    if (e.fill > 0) f.push("brightness(" + (1 + .35 * e.fill).toFixed(3) + ") contrast(" + (1 - .08 * e.fill).toFixed(3) + ")");
    if (e.fx === "bw") f.push("grayscale(1)");
    if (e.fx === "sepia") f.push("sepia(.85)");
    return f.join(" ") || "none";
  }

  root.innerHTML =
    '<div class="pl-win"><div class="pl-title"><span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>Photoloft</div>' +
    '<div class="pl-app"><div class="pl-lib" id="pl-lib">' +
    '<div class="pl-top"><span class="pl-word">Photoloft</span>' +
    '<input type="search" id="pl-q" placeholder="Search photos" aria-label="Search photos by name or folder">' +
    '<button type="button" class="pl-b" id="pl-starred" aria-pressed="false">★ Starred</button>' +
    '<label class="pl-size">Size <input type="range" id="pl-size" min="90" max="260" value="150" aria-label="Thumbnail size"></label></div>' +
    '<div class="pl-body"><nav class="pl-side" aria-label="Library"><p class="pl-h">LIBRARY</p>' +
    '<button type="button" id="pl-all"><span>All photos</span><em id="pl-nall">0</em></button>' +
    '<button type="button" id="pl-nst"><span>Starred</span><em id="pl-nstar">0</em></button>' +
    '<p class="pl-h">FOLDERS</p><div id="pl-folders"></div></nav>' +
    '<div class="pl-main" id="pl-main" tabindex="-1"><div class="pl-skg" aria-label="Loading photos"></div></div></div>' +
    '<div class="pl-status" aria-live="polite"><span id="pl-s1"></span><span id="pl-s2"></span></div></div>' +
    '<div class="pl-view" id="pl-view" role="dialog" aria-label="Photo viewer" tabindex="-1" hidden>' +
    '<div class="pl-vtop"><button type="button" class="pl-b" id="v-back">← Back to library</button>' +
    '<span class="pl-vname"><b id="v-name"></b><small id="v-date"></small></span>' +
    '<button type="button" class="pl-b" id="v-star" aria-pressed="false">☆ Star</button>' +
    '<button type="button" class="pl-b" id="v-prev" aria-label="Previous photo">‹ Previous</button>' +
    '<span class="pl-vcount" id="v-count"></span>' +
    '<button type="button" class="pl-b" id="v-next" aria-label="Next photo">Next ›</button></div>' +
    '<div class="pl-vbody"><div class="pl-stage" id="v-stage"><img id="v-img" alt=""><span class="pl-zm" id="v-zm" hidden></span>' +
    '<button type="button" class="pl-ba" id="v-ba" aria-label="Hold to see the original">Hold: before / after</button></div>' +
    '<aside class="pl-fix" aria-label="Basic fixes"><p class="pl-h t">Basic fixes</p>' +
    '<div class="r"><button type="button" class="pl-b" id="f-l">↺ Rotate left</button><button type="button" class="pl-b" id="f-r">↻ Rotate right</button></div>' +
    '<button type="button" class="pl-b" id="f-lucky" aria-pressed="false">I\'m Feeling Lucky</button>' +
    '<button type="button" class="pl-b" id="f-crop" aria-pressed="false">Crop</button>' +
    '<p class="pl-h">FILL LIGHT</p><input type="range" id="f-fill" min="0" max="100" value="0" aria-label="Fill light">' +
    '<p class="pl-h">EFFECTS</p><div class="r r3" id="f-fx" role="group" aria-label="Effects">' +
    '<button type="button" class="pl-b" data-fx="" aria-pressed="true">Colour</button>' +
    '<button type="button" class="pl-b" data-fx="bw" aria-pressed="false">Black &amp; white</button>' +
    '<button type="button" class="pl-b" data-fx="sepia" aria-pressed="false">Sepia</button></div>' +
    '<button type="button" class="pl-b" id="f-undo">Undo all edits</button>' +
    '<p class="pl-note">Edits live in Photoloft. Your original file is never changed.</p></aside></div></div></div></div>';

  var lib = $("pl-lib"), main = $("pl-main"), view = $("pl-view"), vimg = $("v-img"), stage = $("v-stage");
  var qEl = $("pl-q"), stBtn = $("pl-starred");
  var folders = [], photos = [], sel = null, vp = null, starOnly = false, ownUrls = [], touch = false, ba = false;
  for (var s = 0; s < 12; s++) main.firstChild.appendChild(el("div", "sk"));

  function vis() { return photos.filter(function (p) { return p.ok; }); }

  function build(list) {
    var map = {}, out = [];
    list.forEach(function (r) {
      var f = map[r.folder];
      if (!f) { f = map[r.folder] = { name: r.folder, iso: DATES[r.folder] || "", items: [] }; out.push(f); }
      var id = String(r.id);
      f.items.push({ id: id, name: "IMG_" + ("0000" + id).slice(-4) + ".jpg", w: r.w || 1200, h: r.h || 800,
        thumb: "demo/" + id + "-t.jpg", full: "demo/" + id + ".jpg", author: r.author, url: r.url,
        star: f.items.length % 6 === 2, e: newEdit(), f: f });
    });
    out.sort(function (a, b) { return a.iso < b.iso ? 1 : a.iso > b.iso ? -1 : 0; });
    return out;
  }

  function render() {
    main.textContent = "";
    photos = [];
    folders.forEach(function (f) {
      var sec = el("section"), h = el("div", "pl-gh"), g = el("div", "pl-grid");
      h.appendChild(el("h3", null, f.name)); f.meta = el("span"); h.appendChild(f.meta);
      f.items.forEach(function (p, i) {
        var b = el("button", "pl-cell"), im = new Image();
        b.style.setProperty("--i", Math.min(i, 14));
        b.type = "button"; b.tabIndex = -1; p.k = photos.push(p) - 1; b.dataset.k = p.k;
        im.alt = ""; im.loading = "lazy"; im.decoding = "async";
        im.width = 360; im.height = Math.round(360 * p.h / p.w); im.src = p.thumb;
        if (p.own) im.onload = function () { p.w = im.naturalWidth; p.h = im.naturalHeight; };
        p.st = el("span", "st", "★"); p.st.setAttribute("aria-hidden", "true");
        b.appendChild(im); b.appendChild(p.st); g.appendChild(b); p.cell = b; p.img = im;
        applyThumb(p);
      });
      sec.appendChild(h); sec.appendChild(g); f.sec = sec; main.appendChild(sec);
    });
    var fl = $("pl-folders"); fl.textContent = "";
    pill = el("div", "pl-pill"); pill.setAttribute("aria-hidden", "true"); fl.appendChild(pill); curF = null;
    folders.forEach(function (f) {
      var b = el("button"); b.type = "button"; f.btn = b;
      b.appendChild(el("span", null, f.name)); b.appendChild(el("em", null, String(f.items.length)));
      b.onclick = function () { goFolder(f); };
      fl.appendChild(b);
    });
    $("pl-nall").textContent = photos.length;
    if (!sel || photos.indexOf(sel) < 0) sel = photos[0] || null;
    refresh();
  }

  function applyThumb(p) {
    var e = p.e, s = p.img.style;
    s.filter = filt(e); s.transform = e.deg ? "rotate(" + e.deg + "deg)" : ""; s.objectFit = e.crop ? "cover" : "";
    p.cell.setAttribute("aria-label", p.name + (p.star ? ", starred" : ""));
    p.st.hidden = !p.star;
  }

  function refresh() {
    var q = qEl.value.trim().toLowerCase(), n = 0, stars = 0;
    folders.forEach(function (f) {
      var c = 0;
      f.items.forEach(function (p) {
        p.ok = (!starOnly || p.star) && (!q || (p.name + " " + f.name).toLowerCase().indexOf(q) > -1);
        p.cell.hidden = !p.ok; if (p.ok) c++; if (p.star) stars++;
      });
      f.sec.hidden = !c; n += c;
      f.meta.textContent = (f.dl || (f.iso ? fmt(f.iso) : "")) + (f.dl || f.iso ? " · " : "") + plural(c, "photo");
    });
    var old = main.querySelector(".pl-msg"); if (old) old.remove();
    if (!n && photos.length) main.appendChild(el("p", "pl-msg", "No photos match."));
    $("pl-nstar").textContent = stars;
    $("pl-s1").textContent = plural(n, "photo") + " · " + stars + " starred";
    if (sel && !sel.ok) sel = vis()[0] || null;
    mark();
    $("pl-all").classList.toggle("on", !starOnly); $("pl-nst").classList.toggle("on", starOnly);
    if (typeof spy === "function" && pill) { curF = null; requestAnimationFrame(spy); }
  }

  function mark() {
    photos.forEach(function (p) {
      var on = p === sel;
      if (on) { p.cell.setAttribute("aria-current", "true"); p.cell.tabIndex = 0; }
      else { p.cell.removeAttribute("aria-current"); p.cell.tabIndex = -1; }
    });
    $("pl-s2").textContent = sel ? sel.name : "";
  }

  function select(p, focus) {
    sel = p; mark();
    if (p && focus) { p.cell.focus({ preventScroll: true });
      // scroll only the demo's own grid, never the page
      const m = p.cell.closest(".pl-main");
      if (m) {
        const r = p.cell.getBoundingClientRect(), b = m.getBoundingClientRect();
        const dy = r.top < b.top ? r.top - b.top - 8 : r.bottom > b.bottom ? r.bottom - b.bottom + 8 : 0;
        if (dy) m.scrollBy({ top: dy, behavior: calm ? "auto" : "smooth" });
      } }
  }

  // ---- which folder you are in: a pill that glides in the sidebar (a chip on phones),
  // kept in step with scrolling, and a Mac-style glide from folder to folder.
  var pill = null, curF = null, spyLock = false, glideId = 0, narrow = matchMedia("(max-width:700px)");

  function setActive(f) {
    if (curF === f) return;
    curF = f;
    folders.forEach(function (g) { if (g.btn) { g.btn.classList.toggle("on", g === f); g.btn.setAttribute("aria-current", g === f ? "true" : "false"); } });
    if (!pill) return;
    if (!f || !f.btn) { pill.style.opacity = 0; return; }
    var first = pill.style.opacity !== "1";
    if (first) pill.style.transition = "none";
    pill.style.transform = "translateY(" + f.btn.offsetTop + "px)";
    pill.style.height = f.btn.offsetHeight + "px";
    pill.style.opacity = 1;
    if (first) { void pill.offsetWidth; pill.style.transition = ""; }
    if (narrow.matches) {
      var side = f.btn.closest(".pl-side");
      if (side) side.scrollTo({ left: f.btn.offsetLeft - (side.clientWidth - f.btn.offsetWidth) / 2, behavior: calm ? "auto" : "smooth" });
    }
  }

  function spy() {
    var shown = folders.filter(function (f) { return f.sec && !f.sec.hidden; }), at = main.scrollTop + 24, cur = shown[0] || null;
    if (main.scrollTop + main.clientHeight >= main.scrollHeight - 2) cur = shown[shown.length - 1] || cur;
    else shown.forEach(function (f) { if (f.sec.offsetTop <= at) cur = f; });
    setActive(cur);
  }
  var spyQueued = false;
  main.addEventListener("scroll", function () {
    if (spyLock || spyQueued) return;
    spyQueued = true; requestAnimationFrame(function () { spyQueued = false; if (!spyLock) spy(); });
  }, { passive: true });

  function ease(t) { return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2; }

  function glide(to, done) {
    var from = main.scrollTop, d = to - from, id = ++glideId;
    to = Math.max(0, Math.min(to, main.scrollHeight - main.clientHeight)); d = to - from;
    if (calm || Math.abs(d) < 2) { main.scrollTop = to; done(); return; }
    var dur = Math.min(760, 420 + Math.abs(d) * 0.12), t0 = performance.now();
    var stop = function () { glideId++; };
    main.addEventListener("wheel", stop, { once: true, passive: true });
    main.addEventListener("touchstart", stop, { once: true, passive: true });
    (function step(now) {
      if (id !== glideId) { done(); return; }
      var t = Math.min(1, (now - t0) / dur);
      main.scrollTop = from + d * ease(t);
      if (t < 1) requestAnimationFrame(step); else { main.removeEventListener("wheel", stop); main.removeEventListener("touchstart", stop); done(); }
    })(t0);
  }

  function arrive(f) {
    if (calm) return;
    f.sec.classList.remove("arrive"); void f.sec.offsetWidth; f.sec.classList.add("arrive");
    clearTimeout(f.arriveT); f.arriveT = setTimeout(function () { f.sec.classList.remove("arrive"); }, 1100);
  }

  function goFolder(f) {
    if (f.sec.hidden) { qEl.value = ""; starOnly = false; stBtn.setAttribute("aria-pressed", "false"); refresh(); }
    var first = f.items.filter(function (p) { return p.ok; })[0]; if (first) select(first, false);
    spyLock = true; setActive(f);
    glide(f.sec.offsetTop - 4, function () { spyLock = false; arrive(f); });
  }

  function toggleStar(p) { p.star = !p.star; applyThumb(p); refresh(); if (vp === p) sync(); }

  function move(dir) {
    var l = vis(), i = l.indexOf(sel); if (!l.length) return;
    var cur = sel.cell.getBoundingClientRect(), best = null, bd;
    if (dir === "ArrowLeft" || dir === "ArrowRight") { best = l[Math.max(0, Math.min(l.length - 1, i + (dir === "ArrowRight" ? 1 : -1)))]; }
    else if (dir === "Home") best = l[0]; else if (dir === "End") best = l[l.length - 1];
    else {
      var down = dir === "ArrowDown";
      l.forEach(function (p) {
        var r = p.cell.getBoundingClientRect(), dy = r.top - cur.top, dx = Math.abs(r.left - cur.left);
        if (down ? dy < 5 : dy > -5) return;
        var d = Math.abs(dy) * 1e4 + dx; if (bd == null || d < bd) { bd = d; best = p; }
      });
    }
    if (best) select(best, true);
  }

  main.addEventListener("pointerdown", function (e) { touch = e.pointerType === "touch"; });
  main.addEventListener("click", function (e) {
    var c = e.target.closest(".pl-cell"); if (!c) return;
    var p = photos[+c.dataset.k], was = sel === p; select(p, true);
    if (was && touch) open(p);
  });
  main.addEventListener("dblclick", function (e) { var c = e.target.closest(".pl-cell"); if (c) open(photos[+c.dataset.k]); });
  main.addEventListener("keydown", function (e) {
    if (e.altKey || e.ctrlKey || e.metaKey || !e.target.closest(".pl-cell") || !sel) return;
    if (/^(Arrow(Left|Right|Up|Down)|Home|End)$/.test(e.key)) { e.preventDefault(); move(e.key); }
    else if (e.key === "Enter") { e.preventDefault(); open(sel); }
    else if (e.key === "s" || e.key === "S") { e.preventDefault(); toggleStar(sel); }
  });
  qEl.addEventListener("input", refresh);
  stBtn.onclick = function () { starOnly = !starOnly; stBtn.setAttribute("aria-pressed", starOnly); refresh(); };
  $("pl-all").onclick = function () { starOnly = false; qEl.value = ""; stBtn.setAttribute("aria-pressed", "false"); refresh(); main.scrollTo({ top: 0 }); };
  $("pl-nst").onclick = function () { starOnly = true; stBtn.setAttribute("aria-pressed", "true"); refresh(); main.scrollTo({ top: 0 }); };
  $("pl-size").addEventListener("input", function () { main.style.setProperty("--cell", this.value + "px"); });
  // Ctrl + wheel (or a trackpad pinch) resizes the thumbnails, like the Size slider.
  main.addEventListener("wheel", function (e) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    var sz = $("pl-size"), v = Math.max(90, Math.min(260, Math.round(+sz.value * Math.exp(-e.deltaY * 0.01))));
    sz.value = v; main.style.setProperty("--cell", v + "px");
  }, { passive: false });

  /* ---- viewer ---- */
  function open(p) {
    if (!p) return;
    vp = p; lib.inert = true; view.hidden = false; show(); view.focus({ preventScroll: true });
  }
  function close() {
    if (!vp) return;
    var p = vp; vp = null; view.hidden = true; lib.inert = false; vimg.removeAttribute("src");
    select(p, true);
  }
  function show() {
    var p = vp, l = vis(), i = l.indexOf(p), thumbOnly = p.thumb === p.full;
    $("v-name").textContent = p.name;
    $("v-date").textContent = (p.f.dl || (p.f.iso ? fmt(p.f.iso) : "")) + (p.f.dl || p.f.iso ? " · " : "") + p.f.name;
    $("v-count").textContent = (i + 1) + " of " + l.length;
    vimg.alt = p.name + " in " + p.f.name;
    vimg.classList.toggle("blur", !thumbOnly);
    zoom = 1; panX = panY = 0;
    vimg.src = p.thumb; sync();
    if (!thumbOnly) {
      var im = new Image();
      im.onload = im.onerror = function () { if (vp === p) { if (im.naturalWidth) vimg.src = p.full; vimg.classList.remove("blur"); } };
      im.src = p.full;
    }
    vimg.onload = function () { if (p.own) { p.w = vimg.naturalWidth; p.h = vimg.naturalHeight; } paint(); };
    select(p, false);
  }
  function paint() {
    if (!vp) return;
    var p = vp, e = p.e, odd = Math.abs(e.deg / 90) % 2 === 1, W = stage.clientWidth - 24, H = stage.clientHeight - 24;
    var sc = Math.min(2, Math.min((odd ? H : W) / p.w, (odd ? W : H) / p.h)), st = vimg.style;
    st.width = p.w * sc + "px"; st.height = p.h * sc + "px";
    vw = (odd ? p.h : p.w) * sc; vh = (odd ? p.w : p.h) * sc; clampPan();
    st.transform = "translate(-50%,-50%) translate(" + panX + "px," + panY + "px) scale(" + zoom + ") rotate(" + e.deg + "deg)";
    var zm = $("v-zm"); zm.hidden = zoom <= 1.001; zm.textContent = zoom.toFixed(1) + "×  ·  double-click to fit";
    stage.classList.toggle("zoomed", zoom > 1.001);
    st.filter = ba ? "none" : filt(e);
    var cp = "none";
    if (e.crop && !ba) {
      var a = p.w / p.h, k = 4 / 3;
      cp = a > k ? "inset(0 " + ((1 - k / a) * 50).toFixed(2) + "% 0 " + ((1 - k / a) * 50).toFixed(2) + "%)"
                 : "inset(" + ((1 - a / k) * 50).toFixed(2) + "% 0 " + ((1 - a / k) * 50).toFixed(2) + "% 0)";
    }
    st.clipPath = cp;
  }
  function sync() {
    var p = vp, e = p.e, on = function (id, v) { $(id).setAttribute("aria-pressed", v ? "true" : "false"); };
    on("f-lucky", e.lucky); on("f-crop", e.crop); on("v-star", p.star);
    $("v-star").textContent = p.star ? "★ Starred" : "☆ Star";
    $("f-fill").value = Math.round(e.fill * 100);
    [].forEach.call($("f-fx").children, function (b) { b.setAttribute("aria-pressed", b.dataset.fx === e.fx ? "true" : "false"); });
    paint();
  }
  function edit(fn) { fn(vp.e); applyThumb(vp); sync(); }
  function step(d) {
    var l = vis(), i = l.indexOf(vp) + d;
    if (i >= 0 && i < l.length) { vp = l[i]; show(); }
  }
  $("v-back").onclick = close;
  $("v-prev").onclick = function () { step(-1); };
  $("v-next").onclick = function () { step(1); };
  $("v-star").onclick = function () { toggleStar(vp); };
  $("f-l").onclick = function () { edit(function (e) { e.deg -= 90; }); };
  $("f-r").onclick = function () { edit(function (e) { e.deg += 90; }); };
  $("f-lucky").onclick = function () { edit(function (e) { e.lucky = e.lucky ? 0 : 1; }); };
  $("f-crop").onclick = function () { edit(function (e) { e.crop = e.crop ? 0 : 1; }); };
  $("f-fill").addEventListener("input", function () { var v = this.value / 100; edit(function (e) { e.fill = v; }); });
  $("f-fx").addEventListener("click", function (ev) { var b = ev.target.closest("button"); if (b) edit(function (e) { e.fx = b.dataset.fx; }); });
  $("f-undo").onclick = function () { vp.e = newEdit(); applyThumb(vp); sync(); };
  // ---- zoom: mouse wheel or trackpad pinch zooms around the pointer, drag pans, double-click toggles
  var zoom = 1, panX = 0, panY = 0, vw = 0, vh = 0, drag = null;
  function clampPan() {
    var lx = Math.max(0, (vw * zoom - stage.clientWidth) / 2), ly = Math.max(0, (vh * zoom - stage.clientHeight) / 2);
    panX = Math.max(-lx, Math.min(lx, panX)); panY = Math.max(-ly, Math.min(ly, panY));
    if (zoom <= 1.001) { zoom = 1; panX = panY = 0; }
  }
  function zoomAt(nz, x, y, smooth) {
    nz = Math.max(1, Math.min(4, nz));
    var r = stage.getBoundingClientRect(), rx = x - (r.left + r.width / 2 + panX), ry = y - (r.top + r.height / 2 + panY);
    panX += rx - rx * nz / zoom; panY += ry - ry * nz / zoom; zoom = nz;
    stage.classList.toggle("live", !smooth); paint();
  }
  stage.addEventListener("wheel", function (e) {
    if (!vp) return;
    var dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    if (zoom <= 1.001 && dy > 0) return; // zooming out at fit: let the page scroll
    e.preventDefault();
    zoomAt(zoom * Math.exp(-dy * (e.ctrlKey ? 0.01 : 0.0015)), e.clientX, e.clientY, false);
  }, { passive: false });
  stage.addEventListener("dblclick", function (e) {
    if (!vp) return;
    if (zoom > 1.01) { zoom = 1; panX = panY = 0; stage.classList.remove("live"); paint(); }
    else zoomAt(2.5, e.clientX, e.clientY, true);
  });
  stage.addEventListener("pointerdown", function (e) {
    if (zoom <= 1.001 || e.button !== 0) return;
    drag = { x: e.clientX, y: e.clientY, px: panX, py: panY }; stage.setPointerCapture(e.pointerId); stage.classList.add("live", "grabbing");
  });
  stage.addEventListener("pointermove", function (e) {
    if (!drag) return;
    panX = drag.px + e.clientX - drag.x; panY = drag.py + e.clientY - drag.y; paint();
  });
  ["pointerup", "pointercancel"].forEach(function (t) { stage.addEventListener(t, function () { drag = null; stage.classList.remove("grabbing"); }); });

  var bab = $("v-ba");
  function hold(v) { if (ba !== v) { ba = v; paint(); } }
  bab.addEventListener("pointerdown", function (e) { e.preventDefault(); hold(true); });
  ["pointerup", "pointerleave", "pointercancel", "blur"].forEach(function (t) { bab.addEventListener(t, function () { hold(false); }); });
  bab.addEventListener("keydown", function (e) { if (e.key === " " || e.key === "Enter") { e.preventDefault(); hold(true); } });
  bab.addEventListener("keyup", function () { hold(false); });
  view.addEventListener("keydown", function (e) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    var t = e.target, typing = t.tagName === "INPUT";
    if (e.key === "Escape") { e.preventDefault(); close(); }
    else if (!typing && e.key === "ArrowLeft") { e.preventDefault(); step(-1); }
    else if (!typing && e.key === "ArrowRight") { e.preventDefault(); step(1); }
    else if (!typing && (e.key === "s" || e.key === "S")) { e.preventDefault(); toggleStar(vp); }
  });
  var rt; window.addEventListener("resize", function () { clearTimeout(rt); rt = setTimeout(paint, 80); });

  /* ---- own photos ---- */
  var fileEl = $("pl-file");
  function dropOwn() {
    ownUrls.forEach(function (u) { URL.revokeObjectURL(u); }); ownUrls = [];
    folders = folders.filter(function (f) { return !f.own; });
  }
  $("pl-own").onclick = function () { fileEl.click(); };
  fileEl.addEventListener("change", function () {
    var files = [].filter.call(fileEl.files, function (f) { return /^image\//.test(f.type); });
    fileEl.value = ""; if (!files.length) return;
    if (vp) close();
    dropOwn();
    var f = { name: "Your photos", iso: "", dl: "Just now", own: true, items: [] };
    files.forEach(function (file, i) {
      var u = URL.createObjectURL(file); ownUrls.push(u);
      f.items.push({ id: "own" + i, name: file.name, w: 4, h: 3, thumb: u, full: u, star: false, own: true, e: newEdit(), f: f });
    });
    folders.unshift(f); sel = f.items[0]; render(); $("pl-reset").hidden = false;
    main.scrollTo({ top: 0 });
  });
  $("pl-reset").onclick = function () {
    if (vp) close();
    dropOwn(); this.hidden = true; qEl.value = ""; starOnly = false; stBtn.setAttribute("aria-pressed", "false");
    folders.forEach(function (g) { g.items.forEach(function (p) { p.e = newEdit(); }); });
    sel = null; render();
  };
  window.addEventListener("pagehide", dropOwn);

  /* ---- loading ---- */
  function fail() {
    main.textContent = "";
    main.appendChild(el("p", "pl-msg", "The demo photos can't load here. Open the website to try the live demo, or add your own photos below."));
    $("pl-s1").textContent = "No photos loaded";
  }
  function done(list) {
    folders = build(list);
    var keep = folders; render();
    $("pl-cbtn").onclick = function () {
      var u = $("pl-clist"), o = u.hidden; u.hidden = !o; this.setAttribute("aria-expanded", o);
    };
    var seen = {}, cl = $("pl-clist"); cl.appendChild(el("li", null, "Demo photos from Unsplash:"));
    list.forEach(function (r) {
      if (!r.author || seen[r.author] || !/^https:\/\/unsplash\.com\//.test(r.url || "")) return;
      seen[r.author] = 1;
      var li = el("li"), a = el("a", null, r.author); a.href = r.url; a.target = "_blank"; a.rel = "noopener noreferrer";
      li.appendChild(a); cl.appendChild(li);
    });
    features(keep);
  }
  function features(fs) {
    var all = []; fs.forEach(function (f) { all = all.concat(f.items); });
    var cm = $("cmp");
    if (cm && all.length) {
      var p = (fs.filter(function (f) { return f.name === "Santorini 2025"; })[0] || fs[0]).items[0];
      cm.style.aspectRatio = "3/2";
      [].forEach.call(cm.querySelectorAll("img"), function (im) { im.loading = "lazy"; im.src = p.full; });
      cm.querySelector(".a").alt = ""; cm.querySelector("input").addEventListener("input", function () { cm.style.setProperty("--p", this.value + "%"); });
    }
    var sp = $("strip");
    if (sp) fs.slice(0, 6).forEach(function (f, i) {
      var d = el("div", i === 1 ? "on" : ""), im = new Image(), p = f.items[0];
      im.alt = ""; im.loading = "lazy"; im.decoding = "async"; im.width = 360; im.height = 360; im.src = p.thumb; d.appendChild(im);
      if (i === 3) { var s = el("span", "st", "★"); d.appendChild(s); }
      sp.appendChild(d);
    });
  }
  fetch("demo/demo.json").then(function (r) { if (!r.ok) throw 0; return r.json(); })
    .then(function (l) { if (!Array.isArray(l) || !l.length) throw 0; done(l); }).catch(fail);
})();
