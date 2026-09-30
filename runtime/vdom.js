// elc virtual DOM + Feliz-style DSL (Html / prop / style). Standard DOM APIs only.
// vnode = {tag, props, children, key} | {text} | {fragment: vnode[]} (fragments are flattened into their parent).
import { listToArray } from "./core.js";

const isList = a => a === null || a === undefined || (typeof a === "object" && !Array.isArray(a) && "h" in a && "t" in a);
const isVNode = a => typeof a === "object" && a !== null && ("tag" in a || "text" in a || "fragment" in a);
const textV = v => ({ text: String(v) });

// Flatten a list/array/single vnode of children into `out`, dropping fragments.
function pushChildren(out, c) {
  if (isList(c)) c = listToArray(c);
  if (!Array.isArray(c)) c = [c];
  for (const v of c) {
    if (v == null) continue;
    if (v.fragment) pushChildren(out, v.fragment);
    else out.push(isVNode(v) ? v : textV(v));
  }
}

const VOID = new Set(["input", "img", "br", "hr", "area", "base", "col", "embed", "link", "meta", "source", "track", "wbr"]);

function element(tag, arg) {
  const props = {}, children = [];
  let key;
  const addProp = p => {
    const k = p[0], v = p[1];
    switch (k) {
      case "children": pushChildren(children, v); break;
      case "text": children.push(textV(v)); break;
      case "key": key = String(v); break;
      case "style": props.style = props.style ? { ...props.style, ...v } : v; break;
      default: props[k] = v;
    }
  };
  if (isList(arg)) {
    for (let l = arg; l != null; l = l.t) Array.isArray(l.h) ? addProp(l.h) : pushChildren(children, l.h);
  } else if (isVNode(arg)) pushChildren(children, arg);
  else children.push(textV(arg));
  return { tag, props, children: VOID.has(tag) ? [] : children, key };
}

// ---------------------------------------------------------------- DOM patching
const PROP_KEYS = new Set(["value", "checked", "disabled", "selected", "className", "id", "multiple", "readOnly"]);
const isHandler = (k, v) => typeof v === "function" && k.length > 2 && k[0] === "o" && k[1] === "n" && k[2] === k[2].toUpperCase();
let pendingFocus = [];

function eventType(el, props, key) {
  if (key !== "onChange") return key.slice(2).toLowerCase();
  const tag = (el.tagName || "").toLowerCase();
  if (tag === "textarea") return "input";
  if (tag === "input") return /^(checkbox|radio|file|range)$/.test(props.type || "") ? "change" : "input";
  return "change";
}

function setStyle(el, prev, next) {
  const st = el.style;
  for (const k in prev) if (!(k in next)) k.includes("-") ? st.removeProperty(k) : (st[k] = "");
  for (const k in next) if (prev[k] !== next[k]) k.includes("-") ? st.setProperty(k, next[k]) : (st[k] = next[k]);
}

function setProp(el, k, v, old, all) {
  if (k === "style") return setStyle(el, old || {}, v);
  if (el.__svg && !isHandler(k, v)) return setSvgProp(el, k, v, old);
  if (isHandler(k, v)) {
    const ev = el.__ev || (el.__ev = {}), type = eventType(el, all, k), cur = ev[k];
    if (cur && cur.type === type) { cur.fn = v; return; }
    if (cur) el.removeEventListener(cur.type, cur.listener);
    const entry = { type, fn: v, listener: e => entry.fn(e) };
    ev[k] = entry;
    el.addEventListener(type, entry.listener);
    return;
  }
  if (k === "autoFocus") { if (v) pendingFocus.push(el); return; }
  if (k === "value") { const s = v == null ? "" : String(v); if (el.value !== s) el.value = s; return; }
  if (k === "checked" || k === "disabled" || k === "selected") { if (el[k] !== !!v) el[k] = !!v; return; }
  if (k === "className") { const s = v == null ? "" : String(v); if (el.className !== s) el.className = s; return; }
  if (PROP_KEYS.has(k)) { el[k] = v; return; }
  const name = k === "htmlFor" ? "for" : k;
  if (v === false || v == null) el.removeAttribute(name);
  else el.setAttribute(name, v === true ? "" : String(v));
}

function removeProp(el, k, old) {
  if (k === "style") return setStyle(el, old, {});
  if (isHandler(k, old)) { const e = el.__ev[k]; el.removeEventListener(e.type, e.listener); delete el.__ev[k]; return; }
  if (k === "autoFocus") return;
  if (k === "value") el.value = "";
  else if (k === "checked" || k === "disabled" || k === "selected") el[k] = false;
  else if (el.__svg) setSvgProp(el, k, null);
  else if (k === "className") el.className = "";
  else el.removeAttribute(k === "htmlFor" ? "for" : k);
}

function patchProps(el, old, next) {
  for (const k in old) if (!(k in next)) removeProp(el, k, old[k]);
  for (const k in next) {
    const v = next[k];
    // value/checked are compared against live DOM state inside setProp
    if (old[k] !== v || k === "value" || k === "checked") setProp(el, k, v, old[k], next);
  }
}

const docOf = parent => parent.ownerDocument || globalThis.document;
const SVGNS = "http://www.w3.org/2000/svg";
const SVG_KEEP = new Set(["viewBox", "preserveAspectRatio", "gradientUnits", "gradientTransform", "patternUnits", "patternTransform", "patternContentUnits",
  "clipPathUnits", "maskUnits", "maskContentUnits", "markerUnits", "markerWidth", "markerHeight", "refX", "refY", "textLength", "lengthAdjust",
  "startOffset", "baseFrequency", "numOctaves", "stdDeviation", "tableValues", "targetX", "targetY", "xChannelSelector", "yChannelSelector"]);
const inSvg = el => el.namespaceURI === SVGNS && el.localName !== "foreignObject";

function setSvgProp(el, k, v, old) {
  const name = k === "className" ? "class" : SVG_KEEP.has(k) ? k : k.replace(/([A-Z])/g, "-$1").toLowerCase();
  if (v === false || v == null) el.removeAttribute(name);
  else el.setAttribute(name, v === true ? "" : String(v));
}

function create(doc, v, svg) {
  if (v.text !== undefined) return doc.createTextNode(v.text);
  svg = svg || v.tag === "svg";
  const el = svg ? doc.createElementNS(SVGNS, v.tag) : doc.createElement(v.tag), ds = [];
  if (svg) el.__svg = true;
  const childSvg = svg && v.tag !== "foreignObject";
  for (const c of v.children) { const d = create(doc, c, childSvg); el.appendChild(d); ds.push(d); }
  el.__v = v.children; el.__d = ds; el.__p = v.props;
  patchProps(el, {}, v.props); // after children so <select value> finds its options
  return el;
}

const same = (o, n) => (o.text !== undefined ? n.text !== undefined : n.tag === o.tag);

function patchNode(dom, o, n) {
  if (o === n) return;
  if (n.text !== undefined) { if (o.text !== n.text) dom.nodeValue = n.text; return; }
  patchChildren(dom, n.children);
  patchProps(dom, dom.__p, n.props);
  dom.__p = n.props;
}

function patchChildren(parent, nv) {
  const ov = parent.__v || [], od = parent.__d || [];
  const nd = new Array(nv.length), used = new Array(ov.length);
  let keyMap = null;
  for (let j = 0; j < ov.length; j++) if (ov[j].key != null) (keyMap || (keyMap = new Map())).set(ov[j].key, j);
  const doc = docOf(parent);
  for (let i = 0; i < nv.length; i++) {
    const v = nv[i];
    let j = -1;
    if (v.key != null) j = keyMap && keyMap.has(v.key) ? keyMap.get(v.key) : -1;
    else if (i < ov.length && ov[i].key == null) j = i;
    if (j >= 0 && (used[j] || !same(ov[j], v))) j = -1;
    if (j >= 0) { used[j] = true; nd[i] = od[j]; patchNode(od[j], ov[j], v); }
    else nd[i] = create(doc, v, inSvg(parent));
  }
  for (let j = 0; j < ov.length; j++) if (!used[j]) parent.removeChild(od[j]);
  let ref = null; // place nodes back to front; already well-placed nodes are not touched
  for (let i = nd.length - 1; i >= 0; i--) {
    const d = nd[i];
    if (d.parentNode !== parent || d.nextSibling !== ref) parent.insertBefore(d, ref);
    ref = d;
  }
  parent.__v = nv; parent.__d = nd;
}

function flushFocus() {
  const fs = pendingFocus;
  pendingFocus = [];
  for (const el of fs) if (el.focus) el.focus();
}

/** Patch `vnode` into `container` (first call creates the DOM, later calls diff against the previous render). */
export function render(container, vnode) {
  const kids = [];
  pushChildren(kids, vnode);
  patchChildren(container, kids);
  flushFocus();
}

/** Clear `container` and return a handle: {render(vnode), unmount()}. Optional initial vnode is rendered at once. */
export function mount(container, initial) {
  while (container.firstChild) container.removeChild(container.firstChild);
  container.__v = []; container.__d = [];
  const handle = { render: vnode => render(container, vnode), unmount() { render(container, null); } };
  if (initial !== undefined) handle.render(initial);
  return handle;
}

// ---------------------------------------------------------------- Html
const make = tag => arg => element(tag, arg);
const TAGS = ("div span p h1 h2 h3 h4 h5 h6 button a label ul ol li form input textarea img br hr nav header footer section main " +
  "strong em pre code table thead tbody tfoot tr td th caption colgroup col article aside select option optgroup canvas i b u s small " +
  "sub sup mark kbd abbr time q cite del ins blockquote dl dt dd figure figcaption details summary dialog fieldset legend progress meter " +
  "video audio source iframe address menu output datalist picture").split(" ");

const HTML_ALIASES = { anchor: "a", paragraph: "p", listItem: "li", orderedList: "ol", unorderedList: "ul", tableBody: "tbody", tableCell: "td", tableHeader: "th", tableRow: "tr", fieldSet: "fieldset" };
const htmlBase = {
  text: v => textV(v),
  none: { text: "" },
  fragment: children => { const out = []; pushChildren(out, children); return { fragment: out }; },
  ...Object.fromEntries(TAGS.map(t => [t, make(t)])),
};
for (const [alias, tag] of Object.entries(HTML_ALIASES)) htmlBase[alias] = make(tag);
// any other element name behaves like a plain tag
export const Html = new Proxy(htmlBase, { get: (t, k) => (k in t ? t[k] : typeof k === "string" ? (t[k] = make(k)) : undefined) });

// ---------------------------------------------------------------- prop / style
const fromStr = v => (isList(v) ? listToArray(v).filter(Boolean).join(" ") : v);
const evTarget = f => ev => f(ev.target);

const propBase = {
  className: v => ["className", fromStr(v)],
  children: v => ["children", v],
  text: v => ["text", v],
  id: v => ["id", v],
  key: v => ["key", v],
  href: v => ["href", v],
  src: v => ["src", v],
  alt: v => ["alt", v],
  placeholder: v => ["placeholder", v],
  name: v => ["name", v],
  value: v => ["value", v],
  disabled: v => ["disabled", v],
  isChecked: v => ["checked", v],
  autoFocus: v => ["autoFocus", v],
  style: styles => ["style", Object.fromEntries(listToArray(styles))],
  custom: (k, v) => [k, v],
  onClick: h => ["onClick", h],
  onChangeString: h => ["onChange", evTarget(t => h(t.value))],
  onChangeBool: h => ["onChange", evTarget(t => h(t.checked))],
  onChangeFloat: h => ["onChange", evTarget(t => h(parseFloat(t.value)))],
  onChangeEvent: h => ["onChange", h],
  onTextChange: h => ["onChange", evTarget(t => h(t.value))],
  onKeyDown: h => ["onKeyDown", h],
  onKeyUp: h => ["onKeyUp", h],
  onBlur: h => ["onBlur", h],
  onFocus: h => ["onFocus", h],
  onSubmit: h => ["onSubmit", h],
};

const ARIA = /^aria([A-Z])(.*)$/;
const kebab = k => k.replace(/([A-Z])/g, "-$1").toLowerCase();
// Any other `prop.xxx v` is a plain attribute/property pair, exactly like Feliz's Interop.mkAttr.
export const prop = new Proxy(propBase, {
  get(t, k) {
    if (k in t) return t[k];
    if (typeof k !== "string") return undefined;
    const m = ARIA.exec(k);
    const key = m ? "aria-" + kebab(m[1].toLowerCase() + m[2]) : k;
    return (t[k] = v => [key, v]);
  },
});

const TYPE_NAMES = ["button", "checkbox", "color", "date", "dateTimeLocal", "email", "file", "hidden", "image", "month", "number", "password", "radio", "range", "reset", "search", "submit", "tel", "text", "time", "url", "week"];
propBase["type'"] = Object.assign(v => ["type", v], Object.fromEntries(TYPE_NAMES.map(n => [n, ["type", n === "dateTimeLocal" ? "datetime-local" : n]])));

const LENGTH = /^(padding|margin|width|height|fontSize|top|left|right|bottom|gap|borderRadius|minWidth|minHeight|maxWidth|maxHeight|letterSpacing|borderWidth)|(Top|Left|Right|Bottom|Width|Height|Radius)$/;
const css = (k, v) => [k, typeof v === "number" && LENGTH.test(k) ? v + "px" : v];
const lengthStyle = k => v => css(k, v);

const styleBase = {
  padding: lengthStyle("padding"),
  margin: lengthStyle("margin"),
  fontSize: lengthStyle("fontSize"),
  width: lengthStyle("width"),
  height: lengthStyle("height"),
  backgroundColor: v => ["backgroundColor", v],
  custom: (k, v) => css(k, v),
};

// `style.color "red"` / `style.color.red`: a callable that also exposes CSS keyword values as properties.
const styleProp = name => {
  const f = v => css(name, v);
  return new Proxy(f, { get: (t, k) => (typeof k === "string" && k !== "name" && k !== "length" && k !== "call" && k !== "apply" && k !== "bind" ? [name, kebab(k)] : t[k]) });
};
export const style = new Proxy(styleBase, { get: (t, k) => (k in t ? t[k] : typeof k === "string" ? (t[k] = styleProp(k)) : undefined) });

const UNITS = { px: "px", em: "em", rem: "rem", percent: "%", vh: "vh", vw: "vw", vmin: "vmin", vmax: "vmax", cm: "cm", mm: "mm", inch: "in", pt: "pt", pc: "pc", ch: "ch", ex: "ex", fr: "fr" };
export const length = new Proxy({}, {
  get: (t, k) => (k in UNITS ? v => v + UNITS[k] : k === "auto" ? "auto" : k === "zero" ? "0" : undefined),
});
