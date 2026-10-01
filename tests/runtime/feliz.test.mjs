import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { installReact, Fragment, textOf } from "./fakereact.mjs";
import * as $ from "../../runtime/core.js";
import { Html, prop, style, length, component } from "../../runtime/feliz.js";

installReact();
const L = $.listOfArray;

test("element DSL: props list, children list, text, single element", () => {
  const a = Html.div(L([prop.className("a")]));
  assert.equal(a.type, "div");
  assert.deepEqual(a.props, { className: "a" });
  const d = Html.div(L([Html.span("x"), Html.text(3)]));
  assert.deepEqual(d.props.children.map(c => c.type ?? c), ["span", 3]);
  assert.equal(Html.p("hi").props.children, "hi");
  assert.equal(Html.p(42).props.children, 42);
  assert.equal(Html.div(Html.span("s")).props.children.type, "span");
  assert.deepEqual(Html.div(null).props, {});
  assert.equal(Html.text("t"), "t");
  assert.equal(Html.none, null);
  assert.deepEqual(Html.div(L([Html.none, Html.b("b")])).props.children.type, "b", "null children are dropped");
  assert.equal(Html.anchor(L([prop.href("#")])).type, "a");
});

test("void elements never get children; SVG <text> takes props", () => {
  assert.equal(Html.input(L([prop.value("v"), prop.children(L([Html.span("x")]))])).props.children, undefined);
  assert.equal(Html.br(L([])).props.children, undefined);
  const t = Html.text(L([prop.x(5), prop.text("label")]));
  assert.equal(t.type, "text");
  assert.equal(t.props.x, 5);
  assert.equal(t.props.children, "label");
});

test("prop.children / prop.text / prop.key / className list / style", () => {
  const v = Html.div(L([prop.key("k1"), prop.className(L(["a", "b"])), prop.children(L([Html.span("c")])), prop.text("t")]));
  assert.equal(v.key, "k1");
  assert.equal(v.props.className, "a b");
  assert.deepEqual(v.props.children.map(c => c.type ?? c), ["span", "t"]);
  assert.equal(Html.div(L([prop.children(Html.b("z"))])).props.children.type, "b");
  assert.equal(Html.div(L([prop.key(7)])).key, "7");
  const s = Html.div(L([prop.style(L([style.padding(8), style.margin("0 auto"), style.width(100), style.backgroundColor("red"),
    style.custom("--gap", 4)])), prop.style(L([style.opacity(0.5)]))]));
  // numbers are left to React (it adds px where CSS needs a unit), like Feliz
  assert.deepEqual(s.props.style, { padding: 8, margin: "0 auto", width: 100, backgroundColor: "red", "--gap": 4, opacity: 0.5 });
  assert.equal(textOf(Html.ul(L([Html.li("a"), Html.li(L([Html.b("b"), Html.text("c")]))]))), "abc");
});

test("prop keys and values follow Feliz (generated tables)", () => {
  assert.deepEqual(prop.isChecked(true), ["checked", true]);
  assert.deepEqual(prop.ariaLabel("x"), ["aria-label", "x"]);
  assert.deepEqual(prop.ariaActiveDescendant("i"), ["aria-activedescendant", "i"]);
  assert.deepEqual(prop.ariaDescribedBy(L(["a", "b"])), ["aria-describedby", "a b"]);
  assert.deepEqual(prop.testId("t"), ["data-testid", "t"]);
  assert.deepEqual(prop.onDblClick(1), ["onDoubleClick", 1]);
  assert.deepEqual(prop.role.button, ["role", "button"]);
  assert.deepEqual(prop.role.alertDialog, ["role", "alertdialog"]);
  assert.deepEqual(prop.role("tab"), ["role", "tab"]);
  assert.deepEqual(prop["type'"].email, ["type", "email"]);
  assert.deepEqual(prop["type'"].dateTimeLocal, ["type", "datetime-local"]);
  assert.deepEqual(prop["type'"]("text"), ["type", "text"]);
  assert.deepEqual(prop.dangerouslySetInnerHTML("<b>x</b>"), ["dangerouslySetInnerHTML", { __html: "<b>x</b>" }]);
  assert.deepEqual(prop.spellCheck(true), ["spellCheck", "true"]);
  assert.deepEqual(prop.value(L(["a", "b"])), ["value", ["a", "b"]]);
  assert.deepEqual(prop.custom("data-x", 1), ["data-x", 1]);
  assert.deepEqual(prop.onClick(2), ["onClick", 2]);
});

test("style keywords and multi-value overloads", () => {
  assert.deepEqual(style.display.flex, ["display", "flex"]);
  assert.deepEqual(style.display.inlineElement, ["display", "inline"]);
  assert.deepEqual(style.justifyContent.spaceBetween, ["justifyContent", "space-between"]);
  assert.deepEqual(style.cursor.pointer, ["cursor", "pointer"]);
  assert.deepEqual(style.margin(10, 20), ["margin", "10px 20px"]);
  assert.deepEqual(style.margin(length.em(1), 0), ["margin", "1em 0px"]);
  assert.deepEqual(style.width(length.percent(50)), ["width", "50%"]);
  assert.deepEqual(style.paddingBlock(4), ["marginBlock", 4], "Feliz 3.3.3 maps paddingBlock to marginBlock");
});

test("onChange variants read the event like Feliz", () => {
  const got = [];
  const fire = (p, target) => p[1]({ target });
  fire(prop.onChangeString(v => got.push(v)), { value: "s" });
  fire(prop.onChangeBool(v => got.push(v)), { checked: true });
  fire(prop.onChangeFloat(v => got.push(v)), { valueAsNumber: 1.5 });
  fire(prop.onChangeFloat(v => got.push("nan!")), { valueAsNumber: NaN });
  fire(prop.onChangeInt(v => got.push(v)), { valueAsNumber: 2.5 });
  fire(prop.onCheckedChange(v => got.push(v)), { checked: false });
  fire(prop.onTextChange(v => got.push(v)), { value: "t" });
  const files = { length: 2, item: i => "f" + i, [Symbol.iterator]: function* () { yield "f0"; yield "f1"; } };
  fire(prop.onChangeFile(v => got.push(v)), { files });
  fire(prop.onChangeFileList(v => got.push($.listToArray(v).join(","))), { files });
  assert.deepEqual(got, ["s", true, 1.5, 2, false, "t", "f0", "f0,f1"]);
  assert.equal(prop.onChangeEvent(got.push)[0], "onChange");
});

test("imported components and fragments", () => {
  const C = () => null;
  const a = component(C, { color: "red", onChange: 1 });
  assert.equal(a.type, C);
  assert.deepEqual(a.props, { color: "red", onChange: 1 });
  const b = component(C, { children: [Html.b("x"), "y"], key: "k" });
  assert.equal(b.key, "k");
  assert.deepEqual(b.props.children.map(c => c.type ?? c), ["b", "y"], "array children become createElement arguments");
  const f = Html.fragment(L([Html.p("x"), Html.p("y")]));
  assert.equal(f.type, Fragment);
  assert.equal(textOf(f), "xy");
});

test("every prop/style keyword member of the model exists at runtime", () => {
  // models/Feliz.fs: `module prop =` / `module style =` hold `type <name> =` with `static member <kw> : ...` keywords
  const model = readFileSync(new URL("../../models/Feliz.fs", import.meta.url), "utf8");
  const missing = [];
  let rt = null, typ = null;
  for (const line of model.split("\n")) {
    const mod = /^module (prop|style) =/.exec(line);
    if (mod) { rt = mod[1] === "prop" ? prop : style; typ = null; continue; }
    if (!rt) continue;
    const t = /^    type (\S+) =/.exec(line);
    if (t) { typ = t[1]; continue; }
    const m = /^        static member (\S+) : (IReactProperty|IStyleAttribute) = jsNative/.exec(line);
    if (m && typ) {
      const name = m[1].replace(/``/g, "");
      const v = rt[typ][name];
      if (!Array.isArray(v) || v.length !== 2 || typeof v[1] !== "string") missing.push(`${typ}.${name}`);
    }
  }
  assert.deepEqual(missing, []);
});

test("every onChange CompiledName in the model has a handler", () => {
  const model = readFileSync(new URL("../../models/Feliz.fs", import.meta.url), "utf8");
  const names = [...model.matchAll(/CompiledName\("(on\w+)"\)/g)].map(m => m[1]);
  assert.ok(names.length >= 7);
  for (const n of names) {
    const [key, handler] = prop[n](() => {});
    assert.equal(key, "onChange", n);
    assert.equal(typeof handler, "function", n);
  }
});
