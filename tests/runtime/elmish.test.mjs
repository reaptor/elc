import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";
import { installReact, textOf, findAll } from "./fakereact.mjs";
import * as $ from "../../runtime/core.js";
import { Html, prop } from "../../runtime/feliz.js";
import { Cmd, Program, currentProgram } from "../../runtime/elmish.js";

const roots = installReact();
const L = $.listOfArray;
const tick = () => new Promise(r => setTimeout(r, 5));
const lastRoot = () => roots[roots.length - 1];
const text = () => textOf(lastRoot().tree);
const buttons = () => findAll(lastRoot().tree, e => e.type === "button");

// Counter: Msg = Inc | Dec (tags 0, 1)
const Inc = { $: 0 }, Dec = { $: 1 };
const counter = () => {
  const log = [];
  const init = () => [0, Cmd.none];
  const update = msg => n => {
    log.push(msg.$);
    return msg.$ === 0 ? [n + 1, Cmd.none] : [n - 1, Cmd.none];
  };
  const view = n => dispatch => Html.div(L([
    Html.button(L([prop.onClick(() => dispatch(Dec)), prop.text("-")])),
    Html.span(String(n)),
    Html.button(L([prop.onClick(() => dispatch(Inc)), prop.text("+")])),
  ]));
  return { init, update, view, log };
};

test("counter: clicks dispatch and the view is rendered into a React root", () => {
  const doc = installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const root = lastRoot();
  assert.strictEqual(root.container, doc.root);
  assert.equal(typeof root.options.onUncaughtError, "function");
  assert.equal(text(), "-0+");
  const [dec, inc] = buttons();
  inc.props.onClick({}); inc.props.onClick({}); dec.props.onClick({});
  assert.equal(text(), "-1+");
  assert.equal(root.renders, 4);
  assert.equal(currentProgram().getModel(), 1);
  assert.deepEqual(c.log, [0, 0, 1]);
});

test("mounts into the withReact id, else #root, else a new div", () => {
  const doc = installDom();
  const holder = doc.createElement("section");
  holder.id = "app";
  doc.body.appendChild(holder);
  const c = counter();
  Program.run(Program.withReactSynchronous("app", Program.mkProgram(c.init, c.update, c.view)));
  assert.strictEqual(lastRoot().container, holder);
  Program.run(Program.withReactSynchronous("missing", Program.mkProgram(c.init, c.update, c.view)));
  assert.strictEqual(lastRoot().container, doc.root);
  doc.root.remove();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const div = lastRoot().container;
  assert.equal(div.tagName.toLowerCase(), "div");
  assert.strictEqual(div.parentNode, doc.body);
});

test("mkSimple", () => {
  installDom();
  Program.run(Program.mkSimple(() => 5, msg => n => n + msg, n => d => Html.p(String(n))));
  assert.equal(text(), "5");
  currentProgram().dispatch(2);
  assert.equal(text(), "7");
});

test("cmds run (init, update), Cmd.ofMsg / batch / map", () => {
  installDom();
  const init = () => [L([]), Cmd.ofMsg("start")];
  const update = msg => log => [
    $.cons(msg, log),
    msg === "start" ? Cmd.batch(L([Cmd.ofMsg("a"), Cmd.map(s => s + "!", Cmd.ofMsg("b")), Cmd.none])) : Cmd.none,
  ];
  Program.run(Program.mkProgram(init, update, log => d => Html.p(String($.List.length(log)))));
  assert.deepEqual($.listToArray(currentProgram().getModel()).reverse(), ["start", "a", "b!"]);
  assert.equal(text(), "3");
});

test("dispatch during update is queued, not re-entrant", () => {
  installDom();
  const order = [];
  let d;
  Program.run(Program.mkProgram(
    () => [0, L([dispatch => { d = dispatch; }])],
    msg => n => {
      order.push("start:" + msg);
      if (msg === "x") d("y");
      order.push("end:" + msg);
      return [n + 1, Cmd.none];
    },
    n => dispatch => Html.p(String(n))));
  d("x");
  assert.deepEqual(order, ["start:x", "end:x", "start:y", "end:y"]);
});

test("errors in update and view are logged and do not kill the loop", () => {
  installDom();
  const errs = [];
  const orig = console.error;
  console.error = (...a) => errs.push(a);
  try {
    Program.run(Program.mkProgram(
      () => [0, Cmd.none],
      msg => n => { if (msg === "bad") throw new Error("boom"); return [n + 1, Cmd.none]; },
      n => d => { if (n === 2) throw new Error("view boom"); return Html.p(String(n)); }));
    const p = currentProgram();
    p.dispatch("bad");
    assert.equal(p.getModel(), 0);
    p.dispatch("ok");
    assert.equal(p.getModel(), 1);
    p.dispatch("ok"); // view throws, model still advances
    p.dispatch("ok");
    assert.equal(p.getModel(), 3);
    assert.equal(errs.length, 2);
    lastRoot().options.onUncaughtError(new Error("from a component"));
    assert.equal(errs.length, 3);
  } finally { console.error = orig; }
  assert.equal(text(), "3");
});

test("batched rendering coalesces renders", async () => {
  installDom();
  let renders = 0;
  Program.run(Program.withReactBatched("root", Program.mkProgram(
    () => [0, Cmd.none],
    msg => n => [n + 1, Cmd.none],
    n => d => { renders++; return Html.p(String(n)); })));
  assert.equal(renders, 1);
  const d = currentProgram().dispatch;
  d(1); d(1); d(1);
  assert.equal(renders, 1);
  assert.equal(text(), "0");
  await tick();
  assert.equal(renders, 2);
  assert.equal(text(), "3");
});

test("Cmd.OfFunc either/perform/attempt", () => {
  const dispatched = [];
  const run = cmd => $.listToArray(cmd).forEach(sub => sub(m => dispatched.push(m)));
  const ok = x => x * 2, boom = () => { throw new Error("bad"); };
  run(Cmd.OfFunc.either(x => x + 1, 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfFunc.either(boom, 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfFunc.perform(ok, 4, r => ["perf", r]));
  run(Cmd.OfFunc.perform(boom, 4, r => ["perf", r])); // swallowed
  run(Cmd.OfFunc.attempt(ok, 4, e => ["att", e.message])); // nothing on success
  run(Cmd.OfFunc.attempt(boom, 4, e => ["att", e.message]));
  assert.deepEqual(dispatched, [["ok", 2], ["err", "bad"], ["perf", 8], ["att", "bad"]]);
});

test("Cmd.OfPromise and Cmd.OfAsync", async () => {
  const dispatched = [];
  const run = cmd => $.listToArray(cmd).forEach(sub => sub(m => dispatched.push(m)));
  run(Cmd.OfPromise.either(x => Promise.resolve(x + 1), 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfPromise.either(() => Promise.reject(new Error("nope")), 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfPromise.perform(x => Promise.resolve(x), 5, r => ["perf", r]));
  run(Cmd.OfPromise.attempt(() => Promise.reject(new Error("pa")), 0, e => ["att", e.message]));
  run(Cmd.OfPromise.either(() => { throw new Error("sync"); }, 0, r => r, e => ["err", e.message]));
  const asyncTask = x => $.asyncCold(async () => x * 3);
  run(Cmd.OfAsync.either(asyncTask, 2, r => ["aok", r], e => ["aerr", e.message]));
  run(Cmd.OfAsync.perform(asyncTask, 3, r => ["aperf", r]));
  run(Cmd.OfAsync.attempt(() => () => Promise.reject(new Error("ae")), 0, e => ["aatt", e.message]));
  await tick();
  const key = m => JSON.stringify(m);
  assert.deepEqual(dispatched.map(key).sort(), [["ok", 2], ["err", "nope"], ["perf", 5], ["att", "pa"], ["err", "sync"],
    ["aok", 6], ["aperf", 9], ["aatt", "ae"]].map(key).sort());
});

test("async cmd results flow back into the model", async () => {
  installDom();
  Program.run(Program.mkProgram(
    () => ["loading", Cmd.OfPromise.perform(() => Promise.resolve("done"), undefined, s => s)],
    msg => m => [msg, Cmd.none],
    m => d => Html.p(m)));
  assert.equal(text(), "loading");
  await tick();
  assert.equal(text(), "done");
});

test("Program.run twice unmounts the old root; the old program stops", () => {
  installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const first = currentProgram();
  const firstRoot = lastRoot();
  const [, oldInc] = buttons();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  assert.ok(firstRoot.unmounted);
  assert.notStrictEqual(lastRoot(), firstRoot);
  assert.notStrictEqual(currentProgram(), first);
  first.dispatch(Inc); // dead program ignores messages
  assert.equal(first.getModel(), 0);
  oldInc.props.onClick({}); // handlers of the old view belong to the dead program
  assert.equal(text(), "-0+");
  buttons()[1].props.onClick({});
  assert.equal(text(), "-1+");
});

test("hot swap keeps the model and re-renders into the same root", () => {
  installDom();
  Program.run(Program.mkSimple(() => 1, m => n => n + 1, n => d => Html.p("v1:" + n)));
  const root = lastRoot();
  currentProgram().dispatch(0);
  assert.equal(text(), "v1:2");
  // what a hot update does: the new entry module runs Program.run again with __elc_hot = "swap"
  globalThis.__elc_hot = "swap";
  Program.run(Program.mkSimple(() => 100, m => n => n + 10, n => d => Html.p("v2:" + n)));
  assert.strictEqual(lastRoot(), root);
  assert.equal(text(), "v2:2");
  currentProgram().dispatch(0);
  assert.equal(text(), "v2:12");
  assert.ok(!root.unmounted);
});
