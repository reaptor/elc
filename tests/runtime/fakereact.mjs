// A stand-in for react / react-dom/client, installed into the runtime with setReact / setCreateRoot, so the Feliz DSL and
// the Elmish loop can be tested with plain node and no npm packages. Elements have React's shape: {type, key, props}
// with the children in props.children (a single child is not wrapped in an array).
import { setReact } from "../../runtime/feliz.js";
import { setCreateRoot } from "../../runtime/elmish.js";

export const Fragment = Symbol.for("react.fragment");

export function createElement(type, config, ...children) {
  const props = {};
  let key = null;
  for (const k in config || {}) {
    if (k === "key") key = String(config[k]);
    else props[k] = config[k];
  }
  if (children.length === 1) props.children = children[0];
  else if (children.length > 1) props.children = children;
  return { $$typeof: Symbol.for("react.transitional.element"), type, key, props };
}

/** Install the fake React; returns the list of roots created by Program.run. */
export function installReact() {
  const roots = [];
  setReact({ createElement, Fragment });
  setCreateRoot((container, options) => {
    const root = {
      container, options, tree: undefined, renders: 0, unmounted: false,
      render(el) { if (this.unmounted) throw new Error("render after unmount"); this.tree = el; this.renders++; },
      unmount() { this.unmounted = true; this.tree = undefined; },
    };
    roots.push(root);
    return root;
  });
  return roots;
}

/** Rendered text of an element tree (like textContent). */
export function textOf(el) {
  if (el == null || typeof el === "boolean") return "";
  if (typeof el === "string" || typeof el === "number") return String(el);
  if (Array.isArray(el)) return el.map(textOf).join("");
  return textOf(el.props.children);
}

/** Elements in document order that satisfy `pred`. */
export function findAll(el, pred, out = []) {
  if (el == null || typeof el !== "object") return out;
  if (Array.isArray(el)) { for (const c of el) findAll(c, pred, out); return out; }
  if (pred(el)) out.push(el);
  findAll(el.props.children, pred, out);
  return out;
}
