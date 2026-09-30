// elc dev client: live reload + compile error overlay. Plain script, no dependencies.
(function () {
  "use strict";
  const loaded = window.__elc_version; // version the page was served at (may be undefined)
  let base = loaded === undefined ? null : loaded;
  let hadError = false, overlay = null, badge = null, es = null;

  const root = () => document.body || document.documentElement;
  const el = (tag, css, text) => {
    const e = document.createElement(tag);
    e.style.cssText = css;
    if (text !== undefined) e.textContent = text; // textContent: no HTML injection
    return e;
  };

  function hideOverlay() {
    if (overlay) { overlay.remove(); overlay = null; }
  }

  function showOverlay(diagnostics) {
    hideOverlay();
    overlay = el("div", "position:fixed;inset:0;z-index:2147483647;overflow:auto;background:rgba(18,18,22,.97);color:#e6e6e6;" +
      "font:14px/1.5 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;padding:32px;box-sizing:border-box");
    overlay.appendChild(el("div", "font-size:18px;font-weight:bold;color:#ff6b6b;margin-bottom:20px",
      "elc: " + diagnostics.length + (diagnostics.length === 1 ? " error" : " errors")));
    for (const d of diagnostics) {
      const card = el("div", "background:#1e1e26;border:1px solid #3a3a48;border-left:4px solid #ff6b6b;border-radius:6px;padding:16px;margin-bottom:16px");
      const head = el("div", "display:flex;justify-content:space-between;gap:16px;flex-wrap:wrap;margin-bottom:10px");
      head.appendChild(el("span", "color:#ff9d9d;font-weight:bold", d.title || "Error"));
      head.appendChild(el("span", "color:#8fb8ff", d.file + ":" + d.line + ":" + d.col));
      card.appendChild(head);
      card.appendChild(el("pre", "margin:0;white-space:pre-wrap;word-break:break-word;font:inherit", d.body || d.rendered || d.message || ""));
      overlay.appendChild(card);
    }
    root().appendChild(overlay);
  }

  function setBadge(on) {
    if (on && !badge) {
      badge = el("div", "position:fixed;right:12px;bottom:12px;z-index:2147483647;background:#333;color:#ffd166;" +
        "font:12px ui-monospace,Menlo,monospace;padding:4px 10px;border-radius:12px;opacity:.9", "elc: reconnecting…");
      root().appendChild(badge);
    } else if (!on && badge) { badge.remove(); badge = null; }
  }

  function handle(msg) {
    if (!msg) return;
    if (msg.type === "error") {
      hadError = true;
      showOverlay(msg.diagnostics || []);
    } else if (msg.type === "ok") {
      hideOverlay();
      if (base === null && !hadError) { base = msg.version; return; } // first message: adopt as the loaded version
      if (msg.version === base) { hadError = false; return; }
      base = msg.version;
      hadError = false;
      if (msg.reload || !msg.entryUrl) { location.reload(); return; }
      // Hot update: re-run the (re-versioned) module graph; Program.run swaps update/view and keeps the model
      // unless the type declarations changed, in which case the program restarts in place.
      window.__elc_hot = msg.hot ? "swap" : "restart";
      import(msg.entryUrl).catch(err => { console.error("elc: hot update failed, reloading", err); location.reload(); });
    }
  }

  function connect() {
    es = new EventSource("/_elc/events");
    es.onopen = () => setBadge(false);
    es.onmessage = e => {
      setBadge(false);
      try { handle(JSON.parse(e.data)); } catch (err) { console.error("elc: bad message", err); }
    };
    es.onerror = () => {
      setBadge(true);
      if (es.readyState === 2) { es.close(); setTimeout(connect, 1000); } // closed by the browser: retry manually
    };
  }

  fetch("/_elc/status").then(r => r.json()).then(handle).catch(() => {});
  connect();
})();
