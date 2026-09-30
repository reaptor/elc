import test from "node:test";
import assert from "node:assert/strict";
import { installDom, html, FElement } from "./fakedom.mjs";
import * as $ from "../../runtime/runtime.js";

const L = $.listOfArray;
const { Html, prop, style } = $;
const setup = () => { const doc = installDom(); return { doc, h: $.mount(doc.root) }; };
const kids = el => el.childNodes;
const inner = el => kids(el).map(html).join("");

test("element DSL: props list, children list, text, single vnode", () => {
  assert.deepEqual(Html.div(L([prop.className("a")])).props, { className: "a" });
  const d = Html.div(L([Html.span("x"), Html.text(3)]));
  assert.equal(d.tag, "div");
  assert.deepEqual(d.children.map(c => c.text ?? c.tag), ["span", "3"]);
  assert.deepEqual(Html.p("hi").children, [{ text: "hi" }]);
  assert.deepEqual(Html.p(42).children, [{ text: "42" }]);
  assert.deepEqual(Html.p(1.5).children, [{ text: "1.5" }]);
  assert.equal(Html.div(Html.span("s")).children[0].tag, "span");
  assert.deepEqual(Html.div(null).children, []);
  assert.deepEqual(Html.div(null).props, {});
  assert.equal(Html.text("t").text, "t");
  assert.equal(Html.none.text, "");
  assert.equal(Html.input(L([prop.value("v")])).children.length, 0);
});

test("prop.children / prop.text / prop.key / className list / style", () => {
  const v = Html.div(L([prop.key("k1"), prop.className(L(["a", "b"])), prop.children(L([Html.span("c")])), prop.text("t")]));
  assert.equal(v.key, "k1");
  assert.equal(v.props.className, "a b");
  assert.deepEqual(v.children.map(c => c.tag ?? c.text), ["span", "t"]);
  assert.equal(Html.div(L([prop.children(Html.b("z"))])).children[0].tag, "b");
  assert.equal(Html.div(L([prop.key(7)])).key, "7");
  const s = Html.div(L([prop.style(L([style.padding(8), style.margin("0 auto"), style.fontSize(14), style.width(100), style.height("50%"),
    style.backgroundColor("red"), style.custom("opacity", 0.5), style.custom("zIndex", 3), style.custom("marginTop", 4)]))]));
  assert.deepEqual(s.props.style, { padding: "8px", margin: "0 auto", fontSize: "14px", width: "100px", height: "50%",
    backgroundColor: "red", opacity: 0.5, zIndex: 3, marginTop: "4px" });
  assert.equal(prop.isChecked(true)[0], "checked");
  assert.deepEqual(prop.custom("data-x", 1), ["data-x", 1]);
});

test("fragment flattens into parent", () => {
  const { doc, h } = setup();
  h.render(Html.div(L([Html.text("a"), Html.fragment(L([Html.text("b"), Html.fragment(L([Html.text("c")]))])), Html.text("d")])));
  assert.equal(inner(doc.root), "<div>abcd</div>");
  h.render(Html.fragment(L([Html.p("x"), Html.p("y")])));
  assert.equal(inner(doc.root), "<p>x</p><p>y</p>");
});

test("create and patch text / attributes / className / disabled / checked / value", () => {
  const { doc, h } = setup();
  const view = n => Html.div(L([prop.className(L(["box", n % 2 ? "odd" : "even"])), prop.id("main"), prop.custom("data-n", n), Html.text(String(n))]));
  h.render(view(1));
  const div = kids(doc.root)[0];
  assert.equal(html(div), '<div class="box odd" data-n="1">1</div>');
  assert.equal(div.id, "main");
  h.render(view(2));
  assert.strictEqual(kids(doc.root)[0], div, "element reused");
  assert.equal(html(div), '<div class="box even" data-n="2">2</div>');

  h.render(Html.input(L([prop.value("abc"), prop.isChecked(true), prop.disabled(true), prop.placeholder("p")])));
  const inp = kids(doc.root)[0];
  assert.equal(inp.value, "abc");
  assert.equal(inp.checked, true);
  assert.equal(inp.disabled, true);
  assert.equal(inp.attrs.placeholder, "p");
  h.render(Html.input(L([prop.value("xyz"), prop.isChecked(false)])));
  assert.strictEqual(kids(doc.root)[0], inp);
  assert.equal(inp.value, "xyz");
  assert.equal(inp.checked, false);
  assert.equal(inp.disabled, false);
  assert.equal(inp.attrs.placeholder, undefined, "removed attr cleared");
});

test("controlled value is re-synced after user typing", () => {
  const { doc, h } = setup();
  const v = Html.input(L([prop.value("fixed")]));
  h.render(v);
  const inp = kids(doc.root)[0];
  inp.value = "typed";
  h.render(Html.input(L([prop.value("fixed")])));
  assert.equal(inp.value, "fixed");
});

test("style patching adds, changes and removes", () => {
  const { doc, h } = setup();
  h.render(Html.div(L([prop.style(L([style.padding(4), style.backgroundColor("red")]))])));
  const d = kids(doc.root)[0];
  assert.deepEqual({ ...d.style._all }, { padding: "4px", backgroundColor: "red" });
  h.render(Html.div(L([prop.style(L([style.padding(8), style.custom("--x", "1")]))])));
  assert.deepEqual({ ...d.style._all }, { padding: "8px", "--x": "1" });
  h.render(Html.div(L([])));
  assert.deepEqual({ ...d.style._all }, {});
});

test("events: click, change variants, handler replaced without re-adding listeners", () => {
  const { doc, h } = setup();
  const log = [];
  const view = tag => Html.div(L([
    Html.button(L([prop.onClick(ev => log.push(["click", tag, ev.type]))])),
    Html.input(L([prop.onChangeString(s => log.push(["str", tag, s]))])),
    Html.input(L([prop.custom("type", "checkbox"), prop.onChangeBool(b => log.push(["bool", tag, b]))])),
    Html.input(L([prop.onChangeFloat(f => log.push(["float", tag, f]))])),
    Html.select(L([prop.onChangeEvent(ev => log.push(["evt", tag, ev.type]))])),
    Html.input(L([prop.onTextChange(s => log.push(["txt", tag, s])), prop.onKeyDown(ev => log.push(["key", tag, ev.key]))])),
  ]));
  h.render(view("a"));
  const [btn, str, chk, flt, sel, txt] = kids(kids(doc.root)[0]);
  btn.fire("click");
  str.value = "hey"; str.fire("input");
  chk.checked = true; chk.fire("change");
  flt.value = "2.5"; flt.fire("input");
  sel.fire("change");
  txt.value = "t"; txt.fire("input"); txt.fire("keydown", { key: "Enter" });
  str.fire("change"); // input text fields listen to `input`, not `change`
  assert.deepEqual(log, [["click", "a", "click"], ["str", "a", "hey"], ["bool", "a", true], ["float", "a", 2.5],
    ["evt", "a", "change"], ["txt", "a", "t"], ["key", "a", "Enter"]]);
  log.length = 0;
  h.render(view("b"));
  btn.fire("click");
  str.value = "x"; str.fire("input");
  assert.deepEqual(log, [["click", "b", "click"], ["str", "b", "x"]]);
  assert.equal(btn.listeners.click.length, 1, "no duplicate listeners");
  // removing the handler removes the listener
  h.render(Html.div(L([Html.button(L([])), Html.input(L([])), Html.input(L([])), Html.input(L([])), Html.select(L([])), Html.input(L([]))])));
  assert.equal(btn.listeners.click.length, 0);
});

test("textarea onChange uses the input event", () => {
  const { doc, h } = setup();
  const log = [];
  h.render(Html.textarea(L([prop.onChangeString(s => log.push(s))])));
  const ta = kids(doc.root)[0];
  ta.value = "abc"; ta.fire("input");
  assert.deepEqual(log, ["abc"]);
});

test("children: append, remove, replace tag", () => {
  const { doc, h } = setup();
  const ul = items => Html.ul(L(items.map(t => Html.li(t))));
  h.render(ul(["a", "b"]));
  const list = kids(doc.root)[0];
  const [a, b] = kids(list);
  h.render(ul(["a", "b", "c"]));
  assert.equal(html(list), "<ul><li>a</li><li>b</li><li>c</li></ul>");
  assert.strictEqual(kids(list)[0], a);
  h.render(ul(["a"]));
  assert.equal(html(list), "<ul><li>a</li></ul>");
  h.render(Html.ol(L([Html.li("a")])));
  assert.equal(kids(doc.root)[0].tagName, "OL");
  assert.notStrictEqual(kids(doc.root)[0], list);
  assert.equal(kids(doc.root).length, 1);
});

test("keyed children: reorder preserves DOM identity and state", () => {
  const { doc, h } = setup();
  const item = k => Html.li(L([prop.key(k), prop.text("item " + k)]));
  const view = keys => Html.ul(L(keys.map(item)));
  h.render(view(["a", "b", "c", "d"]));
  const ul = kids(doc.root)[0];
  const node = Object.fromEntries(kids(ul).map((n, i) => ["abcd"[i], n]));
  node.b.custom = "state-b";
  h.render(view(["d", "b", "a", "c"]));
  assert.equal(ul.textContent, "item ditem bitem aitem c");
  assert.deepEqual(kids(ul), [node.d, node.b, node.a, node.c]);
  assert.equal(kids(ul)[1].custom, "state-b");
  // insert in the middle + remove
  h.render(view(["d", "x", "b", "c"]));
  assert.equal(ul.textContent, "item ditem xitem bitem c");
  assert.strictEqual(kids(ul)[2], node.b);
  assert.strictEqual(kids(ul)[3], node.c);
  assert.equal(kids(ul).length, 4);
  // reverse
  h.render(view(["c", "b", "x", "d"]));
  assert.equal(ul.textContent, "item citem bitem xitem d");
  // duplicate keys do not crash
  h.render(view(["z", "z", "b"]));
  assert.equal(ul.textContent, "item zitem zitem b");
  h.render(view([]));
  assert.equal(kids(ul).length, 0);
});

test("keyed reorder of a single move touches few nodes", () => {
  const { doc, h } = setup();
  const view = keys => Html.ul(L(keys.map(k => Html.li(L([prop.key(k), prop.text(k)])))));
  const keys = Array.from({ length: 200 }, (_, i) => "k" + i);
  h.render(view(keys));
  const ul = kids(doc.root)[0];
  const before = ul.ops;
  h.render(view([keys[199], ...keys.slice(0, 199)]));
  assert.ok(ul.ops - before <= 200);
  assert.equal(kids(ul)[0].textContent, "k199");
});

test("autoFocus focuses after mount; same vnode object is skipped", () => {
  const { doc, h } = setup();
  h.render(Html.input(L([prop.autoFocus(true)])));
  assert.equal(kids(doc.root)[0].focused, true);
  const v = Html.div("same");
  h.render(v);
  const d = kids(doc.root)[0];
  h.render(v);
  assert.strictEqual(kids(doc.root)[0], d);
});

test("mount clears the container and unmount empties it", () => {
  const doc = installDom();
  doc.root.appendChild(doc.createTextNode("old"));
  const h = $.mount(doc.root, Html.p("new"));
  assert.equal(inner(doc.root), "<p>new</p>");
  h.unmount();
  assert.equal(kids(doc.root).length, 0);
  $.mount(doc.root, Html.p("again"));
  assert.equal(inner(doc.root), "<p>again</p>");
});

test("every Html element in the model exists", () => {
  const names = ("div span p h1 h2 h3 button a label ul ol li form input textarea img br hr nav header footer section main strong em " +
    "pre code table thead tbody tr td th article aside select option canvas i b small").split(" ");
  for (const n of names) assert.equal(typeof Html[n], "function", n);
});
