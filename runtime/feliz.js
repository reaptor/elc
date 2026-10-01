// elc's Feliz-style DSL (Html / prop / style / length) producing React elements, like Feliz 3 does.
// React is injected with setReact (runtime/react.js does it with the pre-bundled npm react), so this module has no imports
// that need node_modules. ReactElement = a React element (or string/number/null); IReactProperty = [key, value].
import { listToArray, listOfArray, round } from "./core.js";
import { PROP_KEY, PROP_JOIN, PROP_NESTED, STYLE_KEY, STYLE_NESTED } from "./feliz_tables.js";

let R = null;
/** Install React: {createElement, Fragment}. */
export function setReact(react) { R = react; }
function h(type, props, children) {
  if (R === null) throw new Error("elc: React is not loaded (runtime/react.js was not imported)");
  return children && children.length ? R.createElement(type, props, ...children) : R.createElement(type, props);
}
/** `[<ReactComponent("X", "pkg")>]` call sites: createElement(Imported, props). An array `children` prop is passed as
 *  createElement's child arguments, like Feliz passes element children, so React does not ask for keys. */
export function component(type, props) {
  const c = props.children;
  if (!Array.isArray(c)) return h(type, props, null);
  const { children, ...rest } = props;
  return h(type, rest, children);
}

// F# lists are `null` | {h, t}; React elements carry `$$typeof`.
const isCons = a => typeof a === "object" && a !== null && !Array.isArray(a) && a.$$typeof === undefined && "h" in a && "t" in a;
const isList = a => a === null || a === undefined || isCons(a);

// Flatten a list/array/single child into `out` (React renders strings and numbers; null/undefined render nothing).
function pushChildren(out, c) {
  if (isList(c)) c = listToArray(c);
  if (!Array.isArray(c)) { if (c != null) out.push(c); return; }
  for (const v of c) if (v != null) out.push(v);
}

// Void elements must not get children (React throws); Feliz never passes any either.
const VOID = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"]);

function element(tag, arg) {
  const props = {}, children = [];
  const addProp = p => {
    const k = p[0], v = p[1];
    switch (k) {
      case "children": pushChildren(children, v); break;
      case "text": if (v != null) children.push(v); break;
      case "key": props.key = String(v); break;
      case "style": props.style = props.style ? { ...props.style, ...v } : v; break;
      default: props[k] = v;
    }
  };
  if (isList(arg)) {
    for (let l = arg; l != null; l = l.t) Array.isArray(l.h) ? addProp(l.h) : pushChildren(children, l.h);
  } else pushChildren(children, arg);
  return h(tag, props, VOID.has(tag) ? null : children);
}

// ---------------------------------------------------------------- Html
const make = tag => arg => element(tag, arg);
const HTML_ALIASES = { anchor: "a", paragraph: "p", listItem: "li", orderedList: "ol", unorderedList: "ul", tableBody: "tbody", tableCell: "td", tableHeader: "th", tableRow: "tr", fieldSet: "fieldset" };
const htmlBase = {
  // `Html.text "s"` is a text node; `Html.text [ props ]` is the SVG <text> element
  text: v => (isCons(v) ? element("text", v) : v == null ? null : v),
  none: null,
  fragment: children => { const out = []; pushChildren(out, children); return h(R && R.Fragment, null, out); },
};
for (const [alias, tag] of Object.entries(HTML_ALIASES)) htmlBase[alias] = make(tag);
// every other `Html.xxx` is the element named xxx
export const Html = new Proxy(htmlBase, { get: (t, k) => (k in t ? t[k] : typeof k === "string" ? (t[k] = make(k)) : undefined) });

// ---------------------------------------------------------------- prop
const toArray = v => (isList(v) ? listToArray(v) : v);
const onValue = (f, h) => ["onChange", ev => h(f(ev.target))];
const numberHandler = conv => h => ["onChange", ev => { const v = ev.target.valueAsNumber; if (v != null && !Number.isNaN(v)) h(conv(v)); }];

const propBase = {
  children: v => ["children", v],
  text: v => ["text", v],
  key: v => ["key", v],
  style: styles => ["style", Object.fromEntries(toArray(styles))],
  custom: (k, v) => [k, v],
  dangerouslySetInnerHTML: s => ["dangerouslySetInnerHTML", { __html: s }],
  innerHtml: s => ["dangerouslySetInnerHTML", { __html: s }],
  spellCheck: v => ["spellCheck", String(v)],
  defaultValue: v => ["defaultValue", toArray(v)],
  value: v => ["value", toArray(v)],
  valueOrDefault: v => { v = toArray(v); return ["ref", e => { if (e != null && e.value !== v) e.value = v; }]; },
  onChangeEvent: h => ["onChange", h],
  onChangeString: h => onValue(t => t.value, h),
  onChangeBool: h => onValue(t => t.checked, h),
  onChangeFloat: numberHandler(v => v),
  onChangeInt: numberHandler(v => round(v)),
  onChangeFile: h => ["onChange", ev => { const fs = ev.target.files; if (fs != null && fs.length > 0) h(fs.item(0)); }],
  onChangeFileList: h => ["onChange", ev => { const fs = ev.target.files; if (fs != null) h(listOfArray(Array.from(fs))); }],
  onCheckedChange: h => onValue(t => t.checked, h),
  onTextChange: h => onValue(t => t.value, h),
};

// `prop.x v`: [key, v] with Feliz's key renames and list joins; nested keyword types (`prop.role.button`) are
// properties of the same function.
function withKeywords(fn, nested, key) {
  if (!nested) return fn;
  const [nkey, vals, plain] = nested, k = nkey || key;
  // defineProperty: keyword members may be called `name`/`length`, which are read-only on functions
  const set = (m, v) => Object.defineProperty(fn, m, { value: v, enumerable: true, configurable: true });
  for (const m of plain) set(m, [k, kebab(m.replace(/'$/, ""))]);
  for (const [m, v] of Object.entries(vals)) set(m, Array.isArray(v) ? v : [k, v]);
  return fn;
}
const kebab = k => k.replace(/([A-Z])/g, "-$1").toLowerCase();

export const prop = new Proxy(propBase, {
  get(t, k) {
    if (typeof k !== "string") return undefined;
    if (Object.prototype.hasOwnProperty.call(t, k)) return t[k];
    const key = PROP_KEY[k] || k.replace(/'$/, ""), sep = PROP_JOIN[k];
    const fn = sep === undefined ? v => [key, v] : v => [key, isList(v) || Array.isArray(v) ? toArray(v).join(sep) : v];
    return (t[k] = withKeywords(fn, PROP_NESTED[k], key));
  },
});
for (const k of ["style", "value", "defaultValue"]) withKeywords(propBase[k], PROP_NESTED[k], k);

// ---------------------------------------------------------------- style / length
// Numbers are left to React (it appends px where CSS needs a unit), exactly like Feliz; several arguments are joined with
// spaces and whole numbers get px, like Feliz's multi-value overloads (`style.margin (10, 20)`).
const cssValue = (args) => (args.length === 1 ? args[0] : args.map(v => (typeof v === "number" ? v + "px" : v)).join(" "));

const styleProp = name => {
  const key = STYLE_KEY[name] || name;
  const f = withKeywords((...args) => [key, cssValue(args)], STYLE_NESTED[name], key);
  // keyword values without a table entry: `style.cursor.pointer` -> ["cursor", "pointer"]
  return new Proxy(f, { get: (t, k) => (k in t || typeof k !== "string" ? t[k] : [key, kebab(k)]) });
};
export const style = new Proxy({ custom: (k, v) => [k, v] }, {
  get: (t, k) => (k in t ? t[k] : typeof k === "string" ? (t[k] = styleProp(k)) : undefined),
});

const UNITS = { px: "px", em: "em", rem: "rem", percent: "%", vh: "vh", vw: "vw", vmin: "vmin", vmax: "vmax", cm: "cm", mm: "mm", inch: "in", pt: "pt", pc: "pc", ch: "ch", ex: "ex", fr: "fr" };
export const length = new Proxy({}, {
  get: (t, k) => (k in UNITS ? v => v + UNITS[k] : k === "auto" ? "auto" : k === "zero" ? "0" : undefined),
});
