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

  /* ---- icons: the app's line icons (src/icons.rs), 16px grid, 1.6px round strokes ---- */
  var ICONS = {
    back: '<path d="M13 8H3M7.5 3.5 3 8l4.5 4.5"/>',
    prev: '<path d="M10 3.5 5.5 8l4.5 4.5"/>',
    next: '<path d="M6 3.5 10.5 8 6 12.5"/>',
    star: '<path d="M8 2.2 9.77 6.17 14.09 6.62 10.86 9.53 11.76 13.78 8 11.61 4.24 13.78 5.14 9.53 1.91 6.62 6.23 6.17Z"/>',
    rotl: '<path d="M3 8.8A5 5 0 1 0 8.87 3.88M11.1 1.9 8.87 3.88 10.3 6.5"/>',
    rotr: '<path d="M13 8.8A5 5 0 1 1 7.13 3.88M4.9 1.9 7.13 3.88 5.7 6.5"/>',
    undo: '<path d="M3.5 6H10a3.5 3.5 0 0 1 0 7H5.5M6 3.5 3.5 6 6 8.5"/>',
    trash: '<path d="M2.8 4.5h10.4M6.2 4.5V2.7h3.6v1.8M4.3 4.5 5 13.3h6l.7-8.8M6.9 7.2v3.6M9.1 7.2v3.6"/>',
    exp: '<path d="M5.5 6.5h-2v7h9v-7h-2M8 10V2.5M5.5 5 8 2.5 10.5 5"/>',
    info: '<circle cx="8" cy="8" r="6.2"/><path d="M8 7.6v3.6M8 5.1h.01"/>',
    full: '<path d="M2.8 6.2V2.8h3.4M9.8 2.8h3.4v3.4M13.2 9.8v3.4H9.8M6.2 13.2H2.8V9.8"/>',
    play: '<path fill="currentColor" d="M5.2 3.3 12.8 8l-7.6 4.7Z"/>',
    pause: '<path d="M5.6 4v8M10.4 4v8"/>',
    backup: '<path d="M4.5 12.5h7a2.75 2.75 0 0 0 0-5.5A3.75 3.75 0 0 0 4.1 7.5a2.5 2.5 0 0 0 .4 5ZM8 12.5V8.4M6.3 10.1 8 8.4l1.7 1.7"/>',
    dupes: '<path d="M5.6 10.4h-3V2.6h7.8v3"/><rect x="5.6" y="5.6" width="7.8" height="7.8" rx="1.6"/>',
    folder: '<path d="M2.3 3.7h4l1.6 1.8h5.8v7.3H2.3Z"/>',
    photos: '<rect x="2" y="5" width="10" height="8.5" rx="1.5"/><path d="M4.5 2.8H13a1 1 0 0 1 1 1V11M3 12.5l3-3 2 2 1.5-1.5 2 2"/>',
    search: '<circle cx="7" cy="7" r="4.4"/><path d="m10.3 10.3 3.2 3.2"/>',
    sort: '<path d="M2.8 4.5h10.4M2.8 8h7.4M2.8 11.5h4.4"/>',
    close: '<path d="m4 4 8 8M12 4l-8 8"/>',
    crop: '<path d="M4.5 1.8v9.7h9.7M1.8 4.5h9.7v9.7"/>',
    more: '<path stroke-width="2.4" d="M3.4 8h.01M8 8h.01M12.6 8h.01"/>',
    spark: '<path d="M6.5 3 7.9 7.1 12 8.5 7.9 9.9 6.5 14 5.1 9.9 1 8.5 5.1 7.1ZM12.5 1.8v3.4M10.8 3.5h3.4"/>',
    sun: '<circle cx="8" cy="8" r="2.8"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"/>',
    photo: '<rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.6"/><path d="m3 11.5 3.5-3.5 2.5 2.5 1.5-1.5 2.5 2.5M10.6 5.6h.01"/>'
  };
  function ic(n) { return '<svg class="ic ic-' + n + '" viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">' + ICONS[n] + '</svg>'; }
  // a button: icon only (label becomes its accessible name) or icon + word
  function btn(id, icon, tip, word, cls, attr) {
    return '<button type="button" class="pl-b ' + (cls || "") + (word ? "" : " io") + '" id="' + id + '" title="' + tip + '"' +
      (word ? ' aria-label="' + word + '"' : ' aria-label="' + tip.replace(/ \(.*\)$/, "") + '"') + (attr || "") + '>' +
      ic(icon) + (word ? '<span class="lb">' + word + '</span>' : "") + '</button>';
  }

  root.innerHTML =
    '<div class="pl-win"><div class="pl-title"><span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>Photoloft</div>' +
    '<div class="pl-app"><div class="pl-lib" id="pl-lib">' +
    '<div class="pl-top"><span class="pl-word">Photoloft</span>' +
    '<span class="pl-search">' + ic("search") + '<input type="search" id="pl-q" placeholder="Search names and folders" aria-label="Search photos by name or folder"></span>' +
    btn("pl-sort", "sort", "Sort photos", "Date taken", "gh opt", ' aria-haspopup="dialog"') +
    btn("pl-starred", "star", "Show starred photos only", "", "gh", ' aria-pressed="false"') +
    btn("pl-slide", "play", "Play these photos as a slideshow", "Slideshow", "pri") +
    '<label class="pl-size" title="Thumbnail size (Ctrl + mouse wheel)">' + ic("photo") + '<input type="range" id="pl-size" min="90" max="260" value="150" aria-label="Thumbnail size">' + ic("photo") + '</label>' +
    '<i class="pl-sep"></i>' +
    btn("pl-backup", "backup", "Copy your photos to a drive or folder", "Backup", "opt", ' aria-haspopup="dialog"') +
    btn("pl-dupes", "dupes", "Find copies and near-copies", "Duplicates", "opt", ' aria-haspopup="dialog"') +
    '<i class="pl-sep"></i>' +
    btn("pl-ib", "info", "Photo details (I)", "", "gh", ' aria-pressed="false"') +
    btn("pl-more", "more", "More", "", "gh", ' aria-haspopup="dialog"') +
    '</div>' +
    '<div class="pl-body"><nav class="pl-side" aria-label="Library"><p class="pl-h">LIBRARY</p>' +
    '<button type="button" id="pl-all">' + ic("photos") + '<span>All photos</span><em id="pl-nall">0</em></button>' +
    '<button type="button" id="pl-nst">' + ic("star") + '<span>Starred</span><em id="pl-nstar">0</em></button>' +
    '<p class="pl-h">FOLDERS</p><div id="pl-folders"></div></nav>' +
    '<div class="pl-main" id="pl-main" tabindex="-1"><div class="pl-skg" aria-label="Loading photos"></div></div>' +
    '<aside class="pl-info" id="pl-info" aria-label="Photo details" hidden><div><b>Info</b>' + btn("pl-ix", "close", "Close details (I)", "", "gh") + '</div><dl id="pl-dl"></dl></aside></div>' +
    '<div class="pl-status"><span id="pl-s1" aria-live="polite"></span><span class="pl-toast" role="status"><span id="pl-toast"></span>' +
    '<button type="button" class="pl-b gh" id="pl-undo" title="Put it back (Ctrl+Z)" hidden>' + ic("undo") + '<span>Undo</span></button></span><span id="pl-s2"></span></div></div>' +
    '<div class="pl-view" id="pl-view" role="dialog" aria-label="Photo viewer" tabindex="-1" hidden>' +
    '<div class="pl-vtop">' + btn("v-back", "back", "Back to library (Esc)", "", "gh") +
    '<span class="pl-vname"><b id="v-name"></b><small id="v-date"></small></span>' +
    '<span class="pl-acts">' + btn("v-star", "star", "Star your favourites (S)", "", "gh", ' aria-pressed="false"') +
    btn("f-l", "rotl", "Rotate left", "", "gh") + btn("f-r", "rotr", "Rotate right", "", "gh") +
    btn("v-full", "full", "Fullscreen: photo only (F)", "", "gh", ' aria-pressed="false"') +
    '<i class="pl-sep"></i>' + btn("v-slide", "play", "Play these photos full screen", "Slideshow", "opt") +
    btn("v-export", "exp", "Save a copy", "Export", "pri opt", ' aria-haspopup="dialog"') +
    btn("v-trash", "trash", "Move to Trash (Delete) · Undo with Ctrl+Z", "Trash", "opt") +
    '<i class="pl-sep"></i>' + btn("v-prev", "prev", "Previous photo (←)", "", "gh") +
    '<span class="pl-vcount" id="v-count"></span>' + btn("v-next", "next", "Next photo (→)", "", "gh") + '</span></div>' +
    '<div class="pl-vbody"><div class="pl-stage" id="v-stage"><img id="v-img" alt=""><span class="pl-zm" id="v-zm" hidden></span>' +
    '<button type="button" class="pl-ba" id="v-ba" title="Hold to see the original" aria-label="Hold to see the original">Hold: before / after</button></div>' +
    '<aside class="pl-fix" aria-label="Basic fixes"><p class="t">Basic fixes</p>' +
    '<button type="button" class="pl-b" id="f-lucky" aria-pressed="false">' + ic("spark") + 'I\'m Feeling Lucky</button>' +
    '<button type="button" class="pl-b" id="f-crop" aria-pressed="false">' + ic("crop") + 'Crop</button>' +
    '<p class="pl-h">' + ic("sun") + 'FILL LIGHT</p><input type="range" id="f-fill" min="0" max="100" value="0" aria-label="Fill light">' +
    '<p class="pl-h">EFFECTS</p><div class="r3" id="f-fx" role="group" aria-label="Effects">' +
    '<button type="button" class="pl-b" data-fx="" aria-pressed="true">Colour</button>' +
    '<button type="button" class="pl-b" data-fx="bw" aria-pressed="false" title="Black and white">B &amp; W</button>' +
    '<button type="button" class="pl-b" data-fx="sepia" aria-pressed="false">Sepia</button></div>' +
    '<button type="button" class="pl-b undo" id="f-undo">' + ic("undo") + 'Undo all edits</button>' +
    '<p class="pl-note">Edits live in Photoloft. Your original file is never changed.</p></aside></div></div>' +
    '<div class="pl-show" id="pl-show" role="dialog" aria-label="Slideshow" tabindex="-1" hidden><img alt=""><img alt=""><div>' +
    btn("s-play", "pause", "Pause (Space)", "", "gh") + btn("s-exit", "close", "Exit slideshow (Esc)", "", "gh") + '</div></div>' +
    '</div><div class="pl-pop" id="pl-pop" role="dialog" tabindex="-1" hidden></div></div>';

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
    return out;
  }

  var sortBy = "new"; // new, old (date taken) or name
  function byName(a, b) { return a.name.localeCompare(b.name); }
  function render() {
    main.textContent = "";
    photos = [];
    folders.sort(function (a, b) {
      if (a.own || b.own) return a.own ? -1 : 1;
      if (sortBy === "name") return byName(a, b);
      return (a.iso < b.iso ? 1 : a.iso > b.iso ? -1 : 0) * (sortBy === "old" ? -1 : 1);
    });
    folders.forEach(function (f) {
      var sec = el("section"), h = el("div", "pl-gh"), g = el("div", "pl-grid");
      h.appendChild(el("h3", null, f.name)); f.meta = el("span"); h.appendChild(f.meta);
      f.items.slice().sort(sortBy === "name" ? byName : function () { return 0; }).forEach(function (p, i) {
        var b = el("button", "pl-cell"), im = new Image();
        b.style.setProperty("--i", Math.min(i, 14));
        b.type = "button"; b.tabIndex = -1; p.k = photos.push(p) - 1; b.dataset.k = p.k;
        im.alt = ""; im.loading = "lazy"; im.decoding = "async";
        im.width = 360; im.height = Math.round(360 * p.h / p.w); im.src = p.thumb;
        if (p.own) im.onload = function () { p.w = im.naturalWidth; p.h = im.naturalHeight; };
        p.st = el("span", "st"); p.st.innerHTML = ic("star");
        b.appendChild(im); b.appendChild(p.st); g.appendChild(b); p.cell = b; p.img = im;
        applyThumb(p);
      });
      sec.appendChild(h); sec.appendChild(g); f.sec = sec; main.appendChild(sec);
    });
    var fl = $("pl-folders"); fl.textContent = "";
    pill = el("div", "pl-pill"); pill.setAttribute("aria-hidden", "true"); fl.appendChild(pill); curF = null;
    folders.forEach(function (f) {
      var b = el("button"); b.type = "button"; f.btn = b; b.innerHTML = ic("folder");
      b.appendChild(el("span", null, f.name)); f.num = el("em"); b.appendChild(f.num);
      b.onclick = function () { goFolder(f); };
      fl.appendChild(b);
    });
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
    var q = qEl.value.trim().toLowerCase(), n = 0, stars = 0, all = 0;
    folders.forEach(function (f) {
      var c = 0, left = 0;
      f.items.forEach(function (p) {
        p.ok = !p.gone && (!starOnly || p.star) && (!q || (p.name + " " + f.name).toLowerCase().indexOf(q) > -1);
        p.cell.hidden = !p.ok; if (p.ok) c++; if (!p.gone) { left++; if (p.star) stars++; }
      });
      f.sec.hidden = !c; n += c; all += left; f.num.textContent = left;
      f.meta.textContent = (f.dl || (f.iso ? fmt(f.iso) : "")) + (f.dl || f.iso ? " · " : "") + plural(c, "photo");
    });
    var old = main.querySelector(".pl-msg"); if (old) old.remove();
    if (!n && photos.length) main.appendChild(el("p", "pl-msg", "No photos match."));
    $("pl-nstar").textContent = stars; $("pl-nall").textContent = all;
    $("pl-s1").textContent = plural(n, "photo") + " · " + plural(folders.length, "folder");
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
    details();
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
    else if (e.key === "i" || e.key === "I") { e.preventDefault(); toggleInfo(); }
    else if (e.key === "Delete") { e.preventDefault(); trash(sel); if (sel) select(sel, true); }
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
    closePop(); vp = p; lib.inert = true; view.hidden = false; show(); view.focus({ preventScroll: true });
  }
  function close() {
    if (!vp) return;
    closePop(); full(false); var p = vp; vp = null; view.hidden = true; lib.inert = false; vimg.removeAttribute("src");
    select(p.ok ? p : sel, true);
  }
  function show() {
    var p = vp, l = vis(), i = l.indexOf(p), thumbOnly = p.thumb === p.full;
    $("v-name").textContent = p.name;
    $("v-date").textContent = (p.f.dl || (p.f.iso ? fmt(p.f.iso) : "")) + (p.f.dl || p.f.iso ? " · " : "") + p.f.name;
    $("v-count").textContent = (i + 1) + " of " + l.length;
    $("v-prev").disabled = i <= 0; $("v-next").disabled = i >= l.length - 1;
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
    $("v-star").title = p.star ? "Starred: click to remove the star (S)" : "Star your favourites (S)";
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
    if (e.key === "Escape") { e.preventDefault(); if (view.classList.contains("full")) full(false); else close(); }
    else if (!typing && (e.key === "f" || e.key === "F")) { e.preventDefault(); full(!view.classList.contains("full")); }
    else if (!typing && e.key === "Delete") { e.preventDefault(); trashShown(); }
    else if (!typing && e.key === "ArrowLeft") { e.preventDefault(); step(-1); }
    else if (!typing && e.key === "ArrowRight") { e.preventDefault(); step(1); }
    else if (!typing && (e.key === "s" || e.key === "S")) { e.preventDefault(); toggleStar(vp); }
  });
  var rt; window.addEventListener("resize", function () { clearTimeout(rt); rt = setTimeout(paint, 80); });

  /* ---- fullscreen (photo only, inside the demo window) ---- */
  function full(v) { view.classList.toggle("full", v); $("v-full").setAttribute("aria-pressed", v ? "true" : "false"); if (vp) paint(); }
  $("v-full").onclick = function () { full(!view.classList.contains("full")); view.focus({ preventScroll: true }); };

  /* ---- Trash and Undo (only hides the photo in this demo) ---- */
  var bin = [];
  function toast(t) { $("pl-toast").textContent = t; $("pl-undo").hidden = !bin.length; }
  function trash(p) {
    if (!p) return;
    var l = vis(), i = l.indexOf(p);
    p.gone = true; bin.push(p); if (sel === p) sel = l[i + 1] || l[i - 1] || null;
    refresh(); toast("Moved to Trash");
  }
  function trashShown() {
    var p = vp, l = vis(), i = l.indexOf(p), nx = l[i + 1] || l[i - 1];
    trash(p);
    if (nx) { vp = nx; show(); view.focus({ preventScroll: true }); } else close();
  }
  function undo() {
    var p = bin.pop(); if (!p) return;
    p.gone = false; sel = p; refresh(); toast("Put back");
    if (vp) { vp = p.ok ? p : vp; show(); }
  }
  $("v-trash").onclick = trashShown;
  $("pl-undo").onclick = function () { undo(); if (!vp && sel) select(sel, true); };
  var win = root.querySelector(".pl-win");
  win.addEventListener("keydown", function (e) {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && (e.key === "z" || e.key === "Z") && e.target.tagName !== "INPUT" && bin.length) { e.preventDefault(); undo(); }
  });

  /* ---- Info panel ---- */
  function details() {
    var box = $("pl-info"), dl = $("pl-dl"), p = sel;
    if (box.hidden) return;
    dl.textContent = "";
    if (!p) return;
    var w = p.img && p.img.naturalWidth, rows = [["Name", p.name], ["Folder", p.f.name], ["Date", p.f.dl || (p.f.iso ? fmt(p.f.iso) : "")]];
    if (!p.own) rows.push(["Size", p.w + " × " + p.h + " px"]); else if (w) rows.push(["Preview", w + " × " + p.img.naturalHeight + " px"]);
    rows.concat([["In the app", "Camera, lens and exposure from EXIF"]]).forEach(function (r) { dl.appendChild(el("dt", null, r[0])); dl.appendChild(el("dd", null, r[1])); });
  }
  function toggleInfo() {
    var box = $("pl-info"); box.hidden = !box.hidden;
    $("pl-ib").setAttribute("aria-pressed", box.hidden ? "false" : "true"); details();
  }
  $("pl-ib").onclick = $("pl-ix").onclick = toggleInfo;

  /* ---- popovers: sort menu and "In the app" notes ---- */
  var pop = $("pl-pop"), popFrom = null;
  function closePop(back) { if (!popFrom) return; pop.hidden = true; if (back) popFrom.focus(); popFrom = null; }
  function openPop(from, title, fill) {
    if (popFrom === from) { closePop(true); return; }
    popFrom = from; pop.textContent = ""; pop.setAttribute("aria-label", title);
    pop.appendChild(el("b", null, title)); fill(pop); pop.hidden = false;
    var w = win.getBoundingClientRect(), r = from.getBoundingClientRect();
    pop.style.left = Math.max(8, Math.min(r.right - w.left - pop.offsetWidth, w.width - pop.offsetWidth - 8)) + "px";
    pop.style.top = (r.bottom - w.top + 6) + "px";
    (pop.querySelector("button") || pop).focus({ preventScroll: true });
  }
  function note(id, title, text) { $(id).onclick = function () { openPop(this, title, function (box) { box.appendChild(el("p", null, "In the app: " + text)); }); }; }
  note("pl-backup", "Backup", "pick a USB drive, NAS or any folder. Only new and changed photos are copied, nothing there is ever deleted, and it can run by itself when the drive is connected.");
  note("pl-dupes", "Duplicates", "finds exact copies and similar shots, suggests the best one to keep, and moves the rest to Trash to free space.");
  note("pl-more", "More", "add folders, select many photos at once, and export them together with resize, quality and rename.");
  note("v-export", "Export", "saves a new JPEG copy with your edits. Batch export can resize, set quality and rename. Originals are never changed.");
  $("pl-sort").onclick = function () {
    openPop(this, "Sort by", function (box) {
      [["new", "Date taken, newest first"], ["old", "Date taken, oldest first"], ["name", "Name"]].forEach(function (o) {
        var b = el("button", "pl-b gh", o[1]); b.type = "button"; b.setAttribute("aria-pressed", sortBy === o[0] ? "true" : "false");
        b.onclick = function () {
          sortBy = o[0]; var t = sortBy === "name" ? "Name" : "Date taken";
          $("pl-sort").querySelector(".lb").textContent = t; $("pl-sort").setAttribute("aria-label", "Sort by " + t);
          closePop(true); render(); main.scrollTo({ top: 0 });
        };
        box.appendChild(b);
      });
      box.appendChild(el("p", null, "The app also sorts by date created, date modified and size."));
    });
  };
  document.addEventListener("pointerdown", function (e) { if (popFrom && !pop.contains(e.target) && !popFrom.contains(e.target)) closePop(); });
  win.addEventListener("keydown", function (e) { if (e.key === "Escape" && popFrom) { e.preventDefault(); e.stopPropagation(); closePop(true); } }, true);

  /* ---- slideshow with crossfade ---- */
  var showEl = $("pl-show"), slides = showEl.querySelectorAll("img"), sList = [], sAt = 0, sTop = 0, sTimer = 0, sBack = null;
  function slide() {
    var p = sList[sAt]; sTop = 1 - sTop;
    var im = slides[sTop];
    im.onload = function () { im.classList.add("on"); slides[1 - sTop].classList.remove("on"); };
    im.alt = p.name; im.style.filter = filt(p.e); im.style.rotate = p.e.deg + "deg"; im.style.scale = Math.abs(p.e.deg / 90) % 2 ? ".66" : "1"; im.src = p.full;
  }
  function playing(v) {
    clearInterval(sTimer); sTimer = v ? setInterval(function () { sAt = (sAt + 1) % sList.length; slide(); }, 3200) : 0;
    var b = $("s-play"), t = v ? "Pause (Space)" : "Play (Space)";
    b.innerHTML = ic(v ? "pause" : "play"); b.title = t; b.setAttribute("aria-label", v ? "Pause" : "Play");
  }
  function startShow() {
    sList = vis(); if (!sList.length) return;
    closePop(); sBack = document.activeElement; sAt = Math.max(0, sList.indexOf(vp || sel));
    lib.inert = view.inert = true; showEl.hidden = false; showEl.focus({ preventScroll: true }); slide(); playing(true);
  }
  function endShow() {
    playing(false); showEl.hidden = true; view.inert = false; lib.inert = !!vp;
    [].forEach.call(slides, function (im) { im.onload = null; im.removeAttribute("src"); im.classList.remove("on"); });
    if (sBack && sBack.focus) sBack.focus({ preventScroll: true });
  }
  $("pl-slide").onclick = $("v-slide").onclick = startShow;
  $("s-exit").onclick = endShow;
  $("s-play").onclick = function () { playing(!sTimer); };
  showEl.addEventListener("keydown", function (e) {
    if (e.key === "Escape") { e.preventDefault(); endShow(); }
    else if (e.key === " " && e.target === showEl) { e.preventDefault(); playing(!sTimer); }
    else if (e.key === "ArrowLeft" || e.key === "ArrowRight") { e.preventDefault(); sAt = (sAt + (e.key === "ArrowRight" ? 1 : sList.length - 1)) % sList.length; slide(); }
  });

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
    if (!showEl.hidden) endShow();
    bin = []; toast(""); dropOwn();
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
    bin = []; toast(""); dropOwn(); this.hidden = true; qEl.value = ""; starOnly = false; stBtn.setAttribute("aria-pressed", "false");
    folders.forEach(function (g) { g.items.forEach(function (p) { p.e = newEdit(); p.gone = false; }); });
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
      if (i === 3) { var s = el("span", "st"); s.innerHTML = ic("star"); d.appendChild(s); }
      sp.appendChild(d);
    });
  }
  fetch("demo/demo.json").then(function (r) { if (!r.ok) throw 0; return r.json(); })
    .then(function (l) { if (!Array.isArray(l) || !l.length) throw 0; done(l); }).catch(fail);
})();
