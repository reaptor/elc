// Minimal fake DOM, just enough for runtime/vdom.js and elmish.js.
export class FNode {
  constructor() { this.parentNode = null; this.childNodes = []; }
  get firstChild() { return this.childNodes[0] || null; }
  get nextSibling() {
    const p = this.parentNode;
    return p ? p.childNodes[p.childNodes.indexOf(this) + 1] || null : null;
  }
  _detach(n) { if (n.parentNode) n.parentNode.removeChild(n); }
  appendChild(n) { return this.insertBefore(n, null); }
  insertBefore(n, ref) {
    this._detach(n);
    n.parentNode = this;
    if (ref === null || ref === undefined) this.childNodes.push(n);
    else {
      const i = this.childNodes.indexOf(ref);
      if (i < 0) throw new Error("insertBefore: ref is not a child");
      this.childNodes.splice(i, 0, n);
    }
    this.ops = (this.ops || 0) + 1;
    return n;
  }
  removeChild(n) {
    const i = this.childNodes.indexOf(n);
    if (i < 0) throw new Error("removeChild: not a child");
    this.childNodes.splice(i, 1);
    n.parentNode = null;
    return n;
  }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
}

export class FText extends FNode {
  constructor(t) { super(); this.nodeValue = t; }
  get textContent() { return this.nodeValue; }
}

export class FElement extends FNode {
  constructor(tag, doc) {
    super();
    this.tagName = tag.toUpperCase();
    this.ownerDocument = doc;
    this.attrs = {};
    this.listeners = {};
    const store = {};
    this.style = new Proxy(store, {
      get: (t, k) => (k === "setProperty" ? (n, v) => { t[n] = v; } : k === "removeProperty" ? n => { delete t[n]; } : k === "_all" ? t : t[k]),
      set: (t, k, v) => { if (v === "" || v == null) delete t[k]; else t[k] = v; return true; },
    });
    this.className = "";
    this.focused = false;
  }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  removeAttribute(k) { delete this.attrs[k]; }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }
  removeEventListener(t, f) { this.listeners[t] = (this.listeners[t] || []).filter(g => g !== f); }
  focus() { this.focused = true; }
  /** Fire an event; `props` are merged into the event object. target defaults to this element. */
  fire(type, props = {}) {
    const ev = { type, target: this, ...props };
    for (const f of this.listeners[type] || []) f(ev);
    return ev;
  }
  get textContent() { return this.childNodes.map(c => c.textContent).join(""); }
  find(pred) {
    if (pred(this)) return this;
    for (const c of this.childNodes) if (c instanceof FElement) { const r = c.find(pred); if (r) return r; }
    return null;
  }
}

export class FDocument {
  constructor() {
    this.body = new FElement("body", this);
    this.root = new FElement("div", this);
    this.root.attrs.id = "root";
    this.body.appendChild(this.root);
  }
  createElement(t) { return new FElement(t, this); }
  createTextNode(t) { return new FText(t); }
  getElementById(id) {
    return this.body.find(e => e.attrs.id === id || e.id === id);
  }
}

/** Serialize to a compact HTML-ish string for assertions. */
export function html(n) {
  if (n instanceof FText) return n.nodeValue;
  const attrs = Object.entries(n.attrs).map(([k, v]) => ` ${k}="${v}"`).join("");
  const cls = n.className ? ` class="${n.className}"` : "";
  const st = Object.entries(n.style._all).map(([k, v]) => `${k}:${v}`).join(";");
  return `<${n.tagName.toLowerCase()}${cls}${attrs}${st ? ` style="${st}"` : ""}>${n.childNodes.map(html).join("")}</${n.tagName.toLowerCase()}>`;
}

export function installDom() {
  const doc = new FDocument();
  globalThis.document = doc;
  return doc;
}
